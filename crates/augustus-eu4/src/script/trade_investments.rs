// SPDX-License-Identifier: GPL-3.0-only

//! Read-only trade declarations. Keep script order and exact decimals until
//! a consumer can evaluate the corresponding scope.

use super::{Field, parse};
use crate::{
    Error,
    content::{ContentFile, ContentStack, ordered_files},
    encoding::{Eu4Tape, Utf8OrWindows1252},
};
use augustus_core::Money;
use jomini::text::{Operator, ValueReader};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Debug)]
pub struct TradeFile {
    pub layer: String,
    pub path: PathBuf,
    pub empty: bool,
    pub roots: usize,
}

#[derive(Debug)]
pub struct TradeCatalog<T> {
    pub files: Vec<TradeFile>,
    /// Effective layer, VFS path, then script order. Duplicate winners stay visible.
    pub declarations: Vec<TradeDeclaration<T>>,
}

#[derive(Debug)]
pub struct TradeDeclaration<T> {
    pub id: String,
    pub layer: String,
    pub path: PathBuf,
    /// One-based position among all top-level keys in this file.
    pub ordinal: usize,
    pub data: T,
    pub report: TradeSupport,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TradeIssue {
    Invalid(String),
    UnknownKey(String),
    DuplicateId,
    UnknownProvince(u32),
    MissingNode(u32),
    MultipleNodes(BTreeSet<String>),
    OverlappingLand(u32),
    MissingUpgrade(String),
    UpgradeCycle,
    BlockedUpgrade(String),
}

/// Parse failures prevent static resolution. The remaining columns list
/// pending runtime bindings, never a claim that a declaration is executable.
#[derive(Debug, Default)]
pub struct TradeSupport {
    pub parse: Vec<TradeIssue>,
    pub scopes: Vec<String>,
    pub consumers: Vec<String>,
    pub conditions: Vec<String>,
    pub hooks: Vec<String>,
}

impl TradeSupport {
    /// Only structural and reference errors block static lookup.
    pub fn blocked(&self) -> bool {
        !self.parse.is_empty()
    }

    pub(crate) fn invalid(&mut self, key: &str) {
        self.parse.push(TradeIssue::Invalid(key.into()));
    }

    pub(crate) fn unknown(&mut self, key: &str) {
        self.parse.push(TradeIssue::UnknownKey(key.into()));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeClause {
    pub key: String,
    pub operator: Operator,
    pub value: Option<String>,
    pub children: Vec<TradeClause>,
}

impl From<&Field> for TradeClause {
    fn from(field: &Field) -> Self {
        Self {
            key: field.key.clone(),
            operator: field.op,
            value: field.value.clone(),
            children: field.fields.iter().map(Self::from).collect(),
        }
    }
}

pub(crate) fn block(field: &Field, report: &mut TradeSupport) -> Vec<TradeClause> {
    if field.non_object {
        report.invalid(&field.key);
    }
    field.fields.iter().map(TradeClause::from).collect()
}

pub(crate) fn scalar<T: std::str::FromStr>(field: &Field, report: &mut TradeSupport) -> Option<T> {
    let value = field
        .value
        .as_deref()
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse().ok());
    if value.is_none() {
        report.invalid(&field.key);
    }
    value
}

#[derive(Debug, PartialEq, Eq)]
pub struct TradeModifier {
    pub key: String,
    pub amount: Money,
}

pub(crate) fn modifiers(field: &Field, report: &mut TradeSupport) -> Vec<TradeModifier> {
    report.scopes.push(field.key.clone());
    if field.non_object || field.fields.is_empty() {
        report.invalid(&field.key);
    }
    let mut values = vec![];
    for f in &field.fields {
        let key = format!("{}.{}", field.key, f.key);
        report.consumers.push(key.clone());
        if f.op == Operator::Equal
            && let Some(amount) = f.value.as_deref().and_then(|v| v.parse().ok())
        {
            values.push(TradeModifier {
                key: f.key.clone(),
                amount,
            });
        } else {
            report.invalid(&key);
        }
    }
    values
}

pub(crate) type Value<'a, 'b> = ValueReader<'a, 'b, Utf8OrWindows1252>;

/// Resolve file replacements before ID overrides. A later layer supersedes
/// every earlier definition of the same ID, including a damaged one.
pub(crate) fn catalog<T>(
    stack: &ContentStack,
    dir: &str,
    mut read: impl FnMut(&ContentFile, &Value<'_, '_>, &[Field], &mut TradeSupport) -> Option<T>,
) -> Result<TradeCatalog<T>, Error> {
    let mut result = TradeCatalog {
        files: vec![],
        declarations: vec![],
    };
    let mut winners = BTreeMap::new();
    for file in ordered_files(stack, dir, "txt", false) {
        let file = file?;
        let tape = parse(&file)?;
        let mut roots = 0;
        for (key, op, value) in tape.eu4_reader().fields() {
            roots += 1;
            let id = key.read_string();
            let mut report = TradeSupport::default();
            if op.is_some_and(|op| op != Operator::Equal) || id.is_empty() {
                report.invalid(&id);
            }
            if matches!(value.token(), jomini::TextToken::Object { mixed: true, .. })
                || matches!(value.token(), jomini::TextToken::Array { .. })
                    && value.read_array().is_ok_and(|a| !a.is_empty())
            {
                report.invalid(&id);
            }
            let fields = match value.read_object() {
                Ok(obj) => Field::read(obj, 1).map_err(|e| Error::invalid(&file.path, e))?,
                Err(_) => {
                    report.invalid(&id);
                    vec![]
                }
            };
            let mut seen = BTreeSet::new();
            for f in &fields {
                if f.op != Operator::Equal || (f.key != "names" && !seen.insert(&f.key)) {
                    report.invalid(&f.key);
                }
            }
            // A conversion may cease to be a trading policy in a higher layer.
            // Resolve its ID even when the domain reader skips that root.
            let (layer, count) = winners
                .entry(id.clone())
                .or_insert((file.layer_id.clone(), 0));
            if layer != &file.layer_id {
                *layer = file.layer_id.clone();
                *count = 0;
            }
            *count += 1;
            let Some(data) = read(&file, &value, &fields, &mut report) else {
                continue;
            };
            result.declarations.push(TradeDeclaration {
                id,
                layer: file.layer_id.clone(),
                path: file.virtual_path.clone(),
                ordinal: roots,
                data,
                report,
            });
        }
        result.files.push(TradeFile {
            layer: file.layer_id,
            path: file.virtual_path,
            empty: file.bytes.is_empty(),
            roots,
        });
    }
    result.declarations.retain_mut(|d| {
        let (layer, count) = &winners[&d.id];
        if *count > 1 {
            d.report.parse.push(TradeIssue::DuplicateId);
        }
        layer == &d.layer
    });
    Ok(result)
}

#[derive(Debug, Default)]
pub struct TradeInvestment {
    pub category: Option<String>,
    pub sprite: Option<String>,
    pub cost: Option<Money>,
    pub upgrades_to: Option<String>,
    pub allow: Option<Vec<TradeClause>>,
    pub company_province_area_modifier: Vec<TradeModifier>,
    pub area_modifier: Vec<TradeModifier>,
    pub owner_company_region_modifier: Vec<TradeModifier>,
    pub company_region_modifier: Vec<TradeModifier>,
    pub owner_modifier: Vec<TradeModifier>,
    pub ai_global_worth: Option<Vec<TradeClause>>,
    pub ai_area_worth: Option<Vec<TradeClause>>,
    pub ai_region_worth: Option<Vec<TradeClause>>,
}

pub fn compile_trade_investments(
    stack: &ContentStack,
) -> Result<TradeCatalog<TradeInvestment>, Error> {
    let mut result = catalog(
        stack,
        "common/tradecompany_investments",
        |_, _, fields, report| {
            let mut data = TradeInvestment::default();
            report.hooks.push("on_trade_company_investment".into());
            report.consumers.push("cost".into());
            for f in fields {
                match f.key.as_str() {
                    "category" => data.category = scalar(f, report),
                    "sprite" => data.sprite = scalar(f, report),
                    "cost" => data.cost = scalar(f, report),
                    "upgrades_to" => data.upgrades_to = scalar(f, report),
                    "allow" => {
                        report.scopes.push("allow".into());
                        report.conditions.push("allow".into());
                        data.allow = Some(block(f, report));
                    }
                    "company_province_area_modifier" => {
                        data.company_province_area_modifier = modifiers(f, report)
                    }
                    "area_modifier" => data.area_modifier = modifiers(f, report),
                    "owner_company_region_modifier" => {
                        data.owner_company_region_modifier = modifiers(f, report)
                    }
                    "company_region_modifier" => {
                        data.company_region_modifier = modifiers(f, report)
                    }
                    "owner_modifier" => data.owner_modifier = modifiers(f, report),
                    "ai_global_worth" => data.ai_global_worth = Some(block(f, report)),
                    "ai_area_worth" => data.ai_area_worth = Some(block(f, report)),
                    "ai_region_worth" => data.ai_region_worth = Some(block(f, report)),
                    _ => report.unknown(&f.key),
                }
            }
            for key in ["category", "cost"] {
                if !fields.iter().any(|f| f.key == key) {
                    report.invalid(key);
                }
            }
            Some(data)
        },
    )?;
    check_upgrades(&mut result.declarations);
    Ok(result)
}

// One outgoing edge per ID. Walk each chain once, separating the cycle
// from predecessors that merely depend on a broken target.
fn check_upgrades(rows: &mut [TradeDeclaration<TradeInvestment>]) {
    let by_id: BTreeMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, d)| (d.id.clone(), i))
        .collect();
    let mut done = BTreeSet::new();
    for start in 0..rows.len() {
        let mut path = Vec::<usize>::new();
        let mut positions = BTreeMap::<usize, usize>::new();
        let mut current = start;
        while !done.contains(&current) {
            if let Some(&offset) = positions.get(&current) {
                for &index in &path[offset..] {
                    rows[index].report.parse.push(TradeIssue::UpgradeCycle);
                }
                break;
            }
            positions.insert(current, path.len());
            path.push(current);
            let row = &mut rows[current];
            let Some(target) = &row.data.upgrades_to else {
                break;
            };
            let Some(&next) = by_id.get(target) else {
                row.report
                    .parse
                    .push(TradeIssue::MissingUpgrade(target.clone()));
                break;
            };
            if rows[next].report.parse.contains(&TradeIssue::DuplicateId) {
                break;
            }
            current = next;
        }
        for index in path.into_iter().rev() {
            done.insert(index);
            if !rows[index].report.blocked()
                && let Some(target) = rows[index].data.upgrades_to.clone()
                && rows[by_id[&target]].report.blocked()
            {
                rows[index]
                    .report
                    .parse
                    .push(TradeIssue::BlockedUpgrade(target));
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn trade_overlay(
    stack: &ContentStack,
    files: &[(&str, &str)],
) -> (tempfile::TempDir, ContentStack) {
    use crate::content::{ContentLayer, LayerKind, MountSource};
    let dir = tempfile::tempdir().unwrap();
    for (path, data) in files {
        let file = dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, data).unwrap();
    }
    let mut layers = stack.layers().to_vec();
    layers.push(ContentLayer {
        id: format!("overlay-{}", layers.len()),
        kind: LayerKind::Mod,
        source: MountSource::Directory(dir.path().to_owned()),
        replace_paths: vec![],
    });
    (dir, ContentStack::from_layers(layers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trade_investments_keep_parallel_conditions_and_isolate_broken_chains() {
        let path = "common/tradecompany_investments/works.txt";
        let (_base, base) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[(
                path,
                r#"
            pier = { category = coast cost = 9.75 upgrades_to = quay
                allow = {
                    NOT = { flag = a } NOT = { flag = b } NOT = { flag = c }
                    NOT = { flag = d } NOT = { flag = e }
                }
                area_modifier = { yield = -0.075 }
                owner_modifier = { yield = 4 }
                ai_region_worth = { factor = 3 }
            }
            quay = { category = coast cost = 11 }
            start = { category = coast cost = 2 upgrades_to = a }
            a = { category = coast cost = 3 upgrades_to = b }
            b = { category = coast cost = 4 upgrades_to = a }
            orphan = { category = coast cost = 1 upgrades_to = absent }
        "#,
            )],
        );
        let catalog = compile_trade_investments(&base).unwrap();
        let [pier, quay, start, a, b, orphan] = catalog.declarations.as_slice() else {
            panic!()
        };
        assert!(!pier.report.blocked() && !quay.report.blocked());
        assert_eq!(pier.data.cost, Some(Money::new(975, 2)));
        let flags: Vec<_> = pier
            .data
            .allow
            .as_ref()
            .unwrap()
            .iter()
            .filter(|c| c.key == "NOT")
            .map(|c| c.children[0].value.as_deref().unwrap())
            .collect();
        assert_eq!(flags, ["a", "b", "c", "d", "e"]);
        assert_eq!(pier.data.area_modifier[0].amount, Money::new(-75, 3));
        assert_eq!(pier.data.owner_modifier[0].amount, Money::from(4));
        assert_eq!(start.report.parse, [TradeIssue::BlockedUpgrade("a".into())]);
        for cycle in [a, b] {
            assert_eq!(cycle.report.parse, [TradeIssue::UpgradeCycle]);
        }
        assert_eq!(
            orphan.report.parse,
            [TradeIssue::MissingUpgrade("absent".into())]
        );
        let (_mod, stack) = trade_overlay(&base, &[(path, "")]);
        let replaced = compile_trade_investments(&stack).unwrap();
        assert!(replaced.declarations.is_empty());
        assert!(replaced.files[0].empty);
    }
}
