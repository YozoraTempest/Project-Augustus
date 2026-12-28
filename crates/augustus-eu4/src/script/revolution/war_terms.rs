// SPDX-License-Identifier: GPL-3.0-only

use super::{
    BTreeMap, Compiler, Condition, ContentStack, Domain, Field, Macros, Money, Operator, Report,
    ScriptDiagnostic, decimal,
};
use crate::{
    Error,
    content::ordered_files,
    encoding::{Eu4Tape, Utf8OrWindows1252},
    script::parse,
};
use jomini::text::{ObjectReader, TextToken, ValueReader};

const CBS: [&str; 2] = ["cb_spread_the_revolution", "cb_crush_the_revolution"];
const EXTINGUISH: &str = "po_extinguish_the_revolution";

#[derive(Debug, Default)]
pub struct WarTerms {
    pub casus_belli: BTreeMap<String, CasusBelli>,
    pub goals: BTreeMap<String, WarGoal>,
    pub extinguish: Option<Extinguish>,
}

#[derive(Debug)]
pub struct CasusBelli {
    pub war_goal: String,
    pub valid_for_subject: bool,
    pub prerequisites_self: Condition,
    pub prerequisites: Condition,
}

#[derive(Debug)]
pub struct WarGoal {
    pub kind: String,
    pub attacker: Side,
    pub defender: Side,
}

#[derive(Debug)]
pub struct Side {
    pub badboy_factor: Money,
    pub prestige_factor: Money,
    pub peace_cost_factor: Money,
    pub peace_options: Vec<String>,
    pub required_treaty_to_take_provinces: Vec<String>,
}

#[derive(Debug)]
pub struct Extinguish {
    pub prestige_base: Option<Money>,
    pub power_cost_base: Option<Money>,
    pub ae_base: Option<Money>,
    pub warscore_cost: BTreeMap<String, Money>,
    pub warscore_cap: Money,
    pub requires_demand_independence: bool,
    pub is_make_subject: bool,
    pub requires_is_allowed: bool,
    pub is_visible: Condition,
    pub is_allowed: Condition,
    /// Only the literal FROM-owned, already-spread, direct clear qualifies.
    pub bare_clear: bool,
    pub add_adm_power: Money,
    pub add_dip_power: Money,
    pub add_mil_power: Money,
}

fn one<'a>(block: &'a Field, key: &str) -> Option<&'a Field> {
    let mut fields = block.fields.iter().filter(|f| f.key == key);
    let field = fields.next()?;
    (field.op == Operator::Equal && fields.next().is_none()).then_some(field)
}

fn flag(block: &Field, key: &str) -> Option<bool> {
    match one(block, key)?.value.as_deref()? {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn cb(c: &mut Compiler<'_>, root: &Field) -> Option<CasusBelli> {
    Some(CasusBelli {
        war_goal: one(root, "war_goal")?.value.clone()?,
        valid_for_subject: flag(root, "valid_for_subject")?,
        prerequisites_self: Condition::compile(c, one(root, "prerequisites_self")?, &[]),
        prerequisites: Condition::compile(c, one(root, "prerequisites")?, &[]),
    })
}

fn bare_clear(effect: &Field) -> Option<bool> {
    let from = one(effect, "FROM")?;
    let provinces = one(from, "every_owned_province")?;
    let limit = one(provinces, "limit")?;
    Some(
        !effect.non_object
            && !from.non_object
            && !provinces.non_object
            && !limit.non_object
            && effect.fields.len() == 4
            && from.fields.len() == 1
            && provinces.fields.len() == 2
            && limit.fields.len() == 1
            && flag(limit, "has_revolution_in_province")?
            && !flag(provinces, "set_revolution_in_province")?,
    )
}

fn treaty(c: &mut Compiler<'_>, root: &Field) -> Option<Extinguish> {
    let mut warscore_cost = BTreeMap::new();
    let costs = one(root, "warscore_cost")?;
    for field in &costs.fields {
        if warscore_cost
            .insert(field.key.clone(), decimal(field)?)
            .is_some()
        {
            return None;
        }
    }
    if costs.non_object || !warscore_cost.contains_key("no_provinces") {
        return None;
    }
    let effect = one(root, "effect")?;
    let bare_clear = bare_clear(effect) == Some(true);
    if !bare_clear {
        c.invalid(effect);
    }
    let mut optional_amount = |key: &str| {
        let field = root.get(key)?;
        let amount = one(root, key).and_then(decimal);
        if amount.is_none() {
            c.invalid(field);
        }
        amount
    };
    Some(Extinguish {
        prestige_base: optional_amount("prestige_base"),
        power_cost_base: optional_amount("power_cost_base"),
        ae_base: optional_amount("ae_base"),
        warscore_cost,
        warscore_cap: decimal(one(root, "warscore_cap")?)?,
        requires_demand_independence: flag(root, "requires_demand_independence")?,
        is_make_subject: flag(root, "is_make_subject")?,
        requires_is_allowed: flag(root, "requires_is_allowed")?,
        is_visible: Condition::compile(c, one(root, "is_visible")?, &[]),
        is_allowed: Condition::compile(c, one(root, "is_allowed")?, &[]),
        bare_clear,
        add_adm_power: decimal(one(effect, "add_adm_power")?)?,
        add_dip_power: decimal(one(effect, "add_dip_power")?)?,
        add_mil_power: decimal(one(effect, "add_mil_power")?)?,
    })
}

type Object<'a, 'b> = ObjectReader<'a, 'b, Utf8OrWindows1252>;
type Value<'a, 'b> = ValueReader<'a, 'b, Utf8OrWindows1252>;

// The shared Field reader retains peace_options but not the bare list in
// required_treaty_to_take_provinces. Read both from the same token stream.
fn list(value: &Value<'_, '_>) -> Option<Vec<String>> {
    if !matches!(value.token(), TextToken::Array { .. }) {
        return None;
    }
    value
        .read_array()
        .ok()?
        .values()
        .map(|v| v.read_string().ok())
        .collect()
}

fn side(body: Object<'_, '_>) -> Option<Side> {
    let mut fields = BTreeMap::new();
    for (key, op, value) in body.fields() {
        if op.is_some_and(|o| o != Operator::Equal)
            || fields.insert(key.read_string(), value).is_some()
        {
            return None;
        }
    }
    let number = |name: &str| fields.get(name)?.read_string().ok()?.parse().ok();
    Some(Side {
        badboy_factor: number("badboy_factor")?,
        prestige_factor: number("prestige_factor")?,
        peace_cost_factor: number("peace_cost_factor")?,
        peace_options: list(fields.get("peace_options")?)?,
        required_treaty_to_take_provinces: match fields.get("required_treaty_to_take_provinces") {
            Some(value) => list(value)?,
            None => vec![],
        },
    })
}

fn goal(body: Object<'_, '_>) -> Option<WarGoal> {
    let mut kind = None;
    let mut attacker = None;
    let mut defender = None;
    for (name, op, value) in body.fields() {
        if op.is_some_and(|o| o != Operator::Equal) {
            return None;
        }
        match name.read_string().as_str() {
            "type" if kind.is_none() => kind = Some(value.read_string().ok()?),
            "attacker" if attacker.is_none() => attacker = Some(side(value.read_object().ok()?)?),
            "defender" if defender.is_none() => defender = Some(side(value.read_object().ok()?)?),
            "war_name" => {}
            _ => return None,
        }
    }
    Some(WarGoal {
        kind: kind?,
        attacker: attacker?,
        defender: defender?,
    })
}

fn goals(stack: &ContentStack, report: &mut Report, war: &mut WarTerms) {
    let dir = Domain::WarGoal.directory();
    let names: std::collections::BTreeSet<_> = war
        .casus_belli
        .values()
        .map(|cb| cb.war_goal.as_str())
        .collect();
    for file in ordered_files(stack, dir, "txt", false) {
        let read = file.and_then(|file| {
            let tape = parse(&file)?;
            for (key, op, value) in tape.eu4_reader().fields() {
                let name = key.read_string();
                if !names.contains(name.as_str()) {
                    continue;
                }
                report.record(Domain::WarGoal, &name, file.path.clone());
                war.goals.remove(&name);
                if op.is_none_or(|o| o == Operator::Equal)
                    && let Ok(body) = value.read_object()
                    && let Some(parsed) = goal(body)
                {
                    war.goals.insert(name, parsed);
                } else {
                    report.diagnostics.push(ScriptDiagnostic::InvalidValue {
                        path: file.path.clone(),
                        key: name,
                        value: "{...}".into(),
                    });
                }
            }
            Ok(())
        });
        if let Err(error) = read {
            let path = match &error {
                Error::Read { path, .. } | Error::InvalidData { path, .. } => path.clone(),
                Error::OutOfBounds { .. } => dir.into(),
            };
            report.diagnostics.push(ScriptDiagnostic::File {
                path,
                message: error.to_string(),
            });
        }
    }
    for name in names {
        if !war.goals.contains_key(name) {
            report.missing.push(name.into());
        }
    }
}

pub(super) fn compile(stack: &ContentStack, macros: &Macros, report: &mut Report) -> WarTerms {
    let mut war = WarTerms::default();
    let blocks = report.blocks(stack, Domain::CasusBelli, &CBS);
    for key in CBS {
        let Some(root) = blocks.get(key) else {
            report.missing.push(key.into());
            continue;
        };
        let mut c = report.compiler(Domain::CasusBelli, key, macros);
        if let Some(parsed) = cb(&mut c, root) {
            war.casus_belli.insert(key.into(), parsed);
        } else {
            c.invalid(root);
        }
    }
    goals(stack, report, &mut war);
    if let Some(root) = report
        .blocks(stack, Domain::PeaceTreaty, &[EXTINGUISH])
        .get(EXTINGUISH)
    {
        let mut c = report.compiler(Domain::PeaceTreaty, EXTINGUISH, macros);
        war.extinguish = treaty(&mut c, root);
        if war.extinguish.is_none() {
            c.invalid(root);
        }
    } else {
        report.missing.push(EXTINGUISH.into());
    }
    war
}

#[cfg(test)]
#[path = "../../../tests/unit/script/revolution/war_terms/f07_terms.rs"]
mod f07_terms;
