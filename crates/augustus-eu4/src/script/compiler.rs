// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use augustus_core::{Money, script::*};
use jomini::text::{ObjectReader, Operator, TextToken};
use std::{collections::BTreeMap, path::PathBuf};

const MAX_MACRO_DEPTH: usize = 8;
const MAX_MACRO_NODES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownContext {
    EventModifier,
    Trigger,
    Effect,
    CustomGui,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptDiagnostic {
    File {
        path: PathBuf,
        message: String,
    },
    UnknownStatement {
        context: UnknownContext,
        path: PathBuf,
        key: String,
    },
    InvalidValue {
        path: PathBuf,
        key: String,
        value: String,
    },
    UnsupportedParameterizedMacro {
        path: PathBuf,
        name: String,
    },
    MacroCycleOrDepthExceeded {
        path: PathBuf,
        name: String,
    },
    DepthExceeded {
        path: PathBuf,
        key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FieldKind {
    Normal,
    IfParam(String),
    IfNotParam(String),
    Statement,
}

// Preserve duplicate fields, source order and operators across macro calls.
#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub key: String,
    pub op: Operator,
    pub value: Option<String>,
    pub fields: Vec<Field>,
    pub items: Vec<String>,
    pub non_object: bool,
    pub(super) kind: FieldKind,
}

impl Field {
    pub(super) fn without_children(&self) -> Self {
        Self {
            key: self.key.clone(),
            op: self.op,
            value: self.value.clone(),
            fields: Vec::new(),
            items: self.items.clone(),
            non_object: self.non_object,
            kind: self.kind.clone(),
        }
    }

    pub fn read(
        object: ObjectReader<'_, '_, Utf8OrWindows1252>,
        depth: u8,
    ) -> Result<Vec<Self>, String> {
        if depth > 64 {
            return Err("script nesting exceeds 64".into());
        }
        object
            .fields()
            .map(|(k, op, v)| {
                let key = k.read_string();
                let value = v.read_string().ok();
                // ObjectReader exposes arrays as empty objects. Only {} is a valid empty gate.
                let non_object = value.is_some()
                    || match v.token() {
                        TextToken::Array { .. } => v.read_array().is_ok_and(|a| !a.is_empty()),
                        TextToken::Object { mixed, .. } => *mixed,
                        _ => true,
                    };
                let fields = if let Ok(child) = v.read_object() {
                    Self::read(child, depth + 1)?
                } else {
                    vec![]
                };
                // jomini exposes the bare name for both [[X] ...] and [[!X] ...].
                let kind = match k.token() {
                    TextToken::Parameter(_) => FieldKind::IfParam(key.clone()),
                    TextToken::UndefinedParameter(_) => FieldKind::IfNotParam(key.clone()),
                    _ => FieldKind::Normal,
                };
                let key_is_list = matches!(
                    key.as_str(),
                    "required_missions"
                        | "events"
                        | "monthly_events"
                        | "peace_options"
                        | "attacker_disabled_po"
                        | "required_treaty_to_take_provinces"
                        | "privileges"
                        | "mechanics"
                        | "agendas"
                        | "color"
                        | "reforms"
                        | "exclusive_reforms"
                        | "government_abilities"
                        | "legacy_government"
                        | "factions"
                        | "disallowed_trade_goods"
                        | "bonus_manufactory"
                );
                Ok(Self {
                    key,
                    op: op.unwrap_or(Operator::Equal),
                    value,
                    fields,
                    items: if key_is_list {
                        v.read_array()
                            .map(|a| a.values().filter_map(|v| v.read_string().ok()).collect())
                            .unwrap_or_default()
                    } else {
                        vec![]
                    },
                    non_object,
                    kind,
                })
            })
            .collect()
    }
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.fields.iter().find(|f| f.key == key)
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key)?.value.as_deref()
    }
    pub(super) fn opinion_object(&self) -> Option<(ScopeRef, &str, Option<&Self>)> {
        if self.non_object || self.op != Operator::Equal {
            return None;
        }
        let (mut who, mut modifier, mut extra) = (None, None, None);
        for field in &self.fields {
            let scalar = field.value.as_deref().filter(|value| !value.is_empty())?;
            match field.key.as_str() {
                "who" if who.is_none() && field.op == Operator::Equal => {
                    who = Some(scope(scalar)?);
                }
                "modifier" if modifier.is_none() && field.op == Operator::Equal => {
                    modifier = Some(scalar);
                }
                "who" | "modifier" => return None,
                _ if extra.is_none() => extra = Some(field),
                _ => return None,
            }
        }
        Some((who?, modifier?, extra))
    }
    pub fn yes(&self, key: &str) -> bool {
        matches!(self.text(key), Some("yes" | "true"))
    }
    pub fn named<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Field> {
        self.fields.iter().filter(move |f| f.key == key)
    }
    pub fn variable(&self) -> Option<(String, augustus_core::script::VariableOperand, Operator)> {
        use augustus_core::script::VariableOperand;
        let [left, right] = self.fields.as_slice() else {
            return None;
        };
        let (left, right) = if left.key == "value" && right.key == "which" {
            (right, left)
        } else {
            (left, right)
        };
        if self.non_object
            || left.key != "which"
            || left.op != Operator::Equal
            || !matches!(right.key.as_str(), "which" | "value")
        {
            return None;
        }
        let name = |field: &Field| {
            field.value.clone().filter(|v| {
                !v.is_empty()
                    && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !v.as_bytes()[0].is_ascii_digit()
            })
        };
        let rhs = if right.key == "value"
            && let Some(n) = right.number(1000)
        {
            VariableOperand::Literal(n)
        } else {
            VariableOperand::Named(name(right)?)
        };
        Some((name(left)?, rhs, right.op))
    }
    pub fn number<T: TryFrom<i64>>(&self, scale: i64) -> Option<T> {
        let n = self
            .value
            .as_ref()?
            .parse::<Money>()
            .ok()?
            .checked_mul(scale.into())?;
        n.round()
            .try_into()
            .ok()
            .and_then(|i: i64| i.try_into().ok())
    }
    pub fn invalid(&self, path: PathBuf) -> ScriptDiagnostic {
        ScriptDiagnostic::InvalidValue {
            path,
            key: self.key.clone(),
            value: self.value.clone().unwrap_or_else(|| "{...}".into()),
        }
    }
}

type Params<'a> = BTreeMap<&'a str, &'a str>;

fn arguments(call: &Field) -> Result<Params<'_>, ExpansionError> {
    if call.op != Operator::Equal {
        return Err(ExpansionError::Unsupported);
    }
    if call.value.as_deref() == Some("yes") {
        return Ok(Params::new());
    }
    if call.non_object {
        return Err(ExpansionError::Unsupported);
    }
    let mut params = Params::new();
    for arg in &call.fields {
        if arg.op != Operator::Equal || arg.kind != FieldKind::Normal {
            return Err(ExpansionError::Unsupported);
        }
        let Some(value) = arg.value.as_deref() else {
            return Err(ExpansionError::NonScalarArgument(arg.key.clone()));
        };
        if params.insert(arg.key.as_str(), value).is_some() {
            return Err(ExpansionError::DuplicateArgument(arg.key.clone()));
        }
    }
    Ok(params)
}

enum ExpansionError {
    Unbound(String),
    MalformedDollar,
    DuplicateArgument(String),
    NonScalarArgument(String),
    Limit,
    Budget,
    Unsupported,
}

fn substitute(mut text: &str, params: &Params) -> Result<String, ExpansionError> {
    let mut out = String::new();
    while let Some((prefix, tail)) = text.split_once('$') {
        let Some((name, rest)) = tail.split_once('$') else {
            return Err(ExpansionError::MalformedDollar);
        };
        if name.is_empty() {
            return Err(ExpansionError::MalformedDollar);
        };
        out.push_str(prefix);
        out.push_str(
            params
                .get(name)
                .ok_or_else(|| ExpansionError::Unbound(name.to_owned()))?,
        );
        text = rest;
    }
    out.push_str(text);
    Ok(out)
}

// jomini exposes bare placeholders in arrays or mixed objects. Keep the
// ordinary fields for scalar consumers and a marked copy for script bodies.
const SLOT: &str = "__augustus_parliament_statement";
fn mark_slots(node: &mut Field) {
    for child in &mut node.fields {
        if child.key == SLOT {
            child.kind = FieldKind::Statement
        } else {
            mark_slots(child)
        }
    }
}

pub(super) fn statement_templates(bytes: &[u8]) -> Result<Vec<Field>, String> {
    if !bytes.contains(&b'$') {
        return Ok(vec![]);
    }
    let tape = jomini::TextTape::from_slice(bytes).map_err(|e| e.to_string())?;
    if tape.tokens().iter().any(|t| {
        t.as_scalar()
            .is_some_and(|v| v.as_bytes() == SLOT.as_bytes())
    }) {
        return Err("reserved script statement token".into());
    }
    let mut marked = Vec::new();
    let mut cursor = 0;
    for token in tape.tokens() {
        let TextToken::Unquoted(s) = token else {
            continue;
        };
        let word = s.as_bytes();
        if word.len() < 3
            || !word.starts_with(b"$")
            || !word.ends_with(b"$")
            || word[1..word.len() - 1].contains(&b'$')
        {
            continue;
        }
        // TextTape 的未加引号标量借用文件切片，位置来自词法器，重复同名参数不会混淆。
        let start = word.as_ptr() as usize - bytes.as_ptr() as usize;
        let end = start + word.len();
        let prev = bytes[..start]
            .iter()
            .rev()
            .find(|c| !c.is_ascii_whitespace());
        let next = bytes[end..].iter().find(|c| !c.is_ascii_whitespace());
        if matches!(prev, Some(b'=' | b'<' | b'>')) || matches!(next, Some(b'=' | b'<' | b'>')) {
            continue;
        }
        marked.extend_from_slice(&bytes[cursor..start]);
        marked.extend_from_slice(SLOT.as_bytes());
        marked.extend_from_slice(b" = ");
        cursor = start;
    }
    if cursor == 0 {
        return Ok(vec![]);
    }
    marked.extend_from_slice(&bytes[cursor..]);
    let marked = jomini::TextTape::from_slice(&marked).map_err(|e| e.to_string())?;
    let mut defs = Field::read(marked.eu4_reader(), 0)?;
    for f in &mut defs {
        mark_slots(f);
    }
    Ok(defs)
}

// A script argument has already been substituted by the caller. Charge its
// parsed nodes to the enclosing expansion before compiling any of them.
fn parse_statements(value: &str, budget: &mut usize) -> Result<Vec<Field>, ExpansionError> {
    fn charge(fields: &[Field], budget: &mut usize) -> Result<(), ExpansionError> {
        *budget = budget
            .checked_sub(fields.len())
            .ok_or(ExpansionError::Budget)?;
        for field in fields {
            charge(&field.fields, budget)?;
        }
        Ok(())
    }
    let tape =
        jomini::TextTape::from_slice(value.as_bytes()).map_err(|_| ExpansionError::Unsupported)?;
    let nodes = Field::read(tape.eu4_reader(), 0).map_err(|_| ExpansionError::Unsupported)?;
    if nodes.is_empty() && !value.trim().is_empty() {
        return Err(ExpansionError::Unsupported);
    }
    charge(&nodes, budget)?;
    Ok(nodes)
}

fn instantiate_field(
    f: &Field,
    params: &Params,
    budget: &mut usize,
    splice: bool,
) -> Result<Field, ExpansionError> {
    fn append(
        children: &[Field],
        params: &Params,
        budget: &mut usize,
        out: &mut Vec<Field>,
        splice: bool,
    ) -> Result<(), ExpansionError> {
        for child in children {
            *budget = budget.checked_sub(1).ok_or(ExpansionError::Budget)?;
            match &child.kind {
                FieldKind::Statement if splice => {
                    let argument = child.value.as_deref().ok_or(ExpansionError::Unsupported)?;
                    out.extend(parse_statements(&substitute(argument, params)?, budget)?);
                }
                FieldKind::Normal | FieldKind::Statement => {
                    out.push(instantiate_field(child, params, budget, splice)?)
                }
                FieldKind::IfParam(name) if !params.contains_key(name.as_str()) => continue,
                FieldKind::IfNotParam(name) if params.contains_key(name.as_str()) => continue,
                FieldKind::IfParam(_) | FieldKind::IfNotParam(_) => {
                    // A bare script fragment is not a list of key/value pairs.
                    if child.non_object {
                        return Err(ExpansionError::Unsupported);
                    }
                    append(&child.fields, params, budget, out, splice)?;
                }
            }
        }
        Ok(())
    }

    let mut fields = Vec::new();
    append(&f.fields, params, budget, &mut fields, splice)?;
    Ok(Field {
        kind: f.kind.clone(),
        key: substitute(&f.key, params)?,
        op: f.op,
        value: f
            .value
            .as_deref()
            .map(|v| substitute(v, params))
            .transpose()?,
        fields,
        non_object: f.non_object,
        items: f.items.clone(),
    })
}

#[derive(Default)]
pub(crate) struct Macros {
    pub synthetic: bool,
    pub statement_effects: BTreeMap<String, Field>,
    pub effect_sources: BTreeMap<String, augustus_core::ParliamentSource>,
    pub primitive_groups: Vec<String>,
    pub advisor_types: std::collections::BTreeSet<String>,
    pub idea_groups: std::collections::BTreeSet<String>,
    pub geography: BTreeMap<String, GeoKind>,
    pub institutions: std::collections::BTreeSet<String>,
    pub subject_types: std::collections::BTreeSet<String>,
    pub buildings: std::collections::BTreeSet<String>,
    pub triggers: BTreeMap<String, Field>,
    pub effects: BTreeMap<String, Field>,
}

pub(crate) struct Compiler<'a> {
    pub path: PathBuf,
    pub diagnostics: &'a mut Vec<ScriptDiagnostic>,
    pub macros: &'a Macros,
    pub calls: Vec<&'a str>,
    pub depth: u8,
    pub macro_budget: Option<usize>,
}

impl<'a> Compiler<'a> {
    pub fn unknown(&mut self, f: &Field) {
        self.unknown_in(f, UnknownContext::EventModifier)
    }
    pub fn unknown_in(&mut self, f: &Field, context: UnknownContext) {
        self.diagnostics.push(ScriptDiagnostic::UnknownStatement {
            context,
            path: self.path.clone(),
            key: self.trace_key(&f.key),
        });
    }
    pub fn invalid(&mut self, f: &Field) {
        let diagnostic = f.invalid(self.path.clone());
        let diagnostic = match diagnostic {
            ScriptDiagnostic::InvalidValue { path, key, value } => ScriptDiagnostic::InvalidValue {
                path,
                key: self.trace_key(&key),
                value,
            },
            other => other,
        };
        self.diagnostics.push(diagnostic);
    }
    fn trace_key(&self, key: &str) -> String {
        if self.calls.is_empty() {
            key.to_owned()
        } else {
            format!("{key}@{}", self.calls.join(">"))
        }
    }
    fn trace_macro_name(&self, name: &str) -> String {
        if self.calls.is_empty() {
            name.to_owned()
        } else {
            format!("{name}@{}", self.calls.join(">"))
        }
    }
    pub(super) fn effect_definition(&self, key: &str) -> Option<&'a Field> {
        self.macros
            .statement_effects
            .get(key)
            .filter(|_| self.script_arguments())
            .or_else(|| self.macros.effects.get(key))
    }

    fn script_arguments(&self) -> bool {
        self.path.starts_with("missions") || self.path.starts_with("common/church_aspects")
    }

    pub fn expand<T>(
        &mut self,
        f: &Field,
        def: &'a Field,
        compile: impl FnOnce(&mut Self, &Field) -> T,
    ) -> Option<T> {
        // Nested calls, including sibling branches, spend the same allowance.
        if self.calls.is_empty() {
            self.macro_budget = Some(MAX_MACRO_NODES);
        }
        // A failed budget aborts the entire outer call. Do not emit more
        // diagnostics for siblings or retain a partially expanded effect.
        let splice = self.script_arguments();
        let remaining = self.macro_budget.as_mut()?;
        let result =
            if self.calls.len() >= MAX_MACRO_DEPTH || self.calls.contains(&def.key.as_str()) {
                Err(ExpansionError::Limit)
            } else if def.non_object {
                Err(ExpansionError::Unsupported)
            } else {
                match arguments(f) {
                    Ok(params) => instantiate_field(def, &params, remaining, splice),
                    Err(error) => Err(error),
                }
            };
        let error = match result {
            Ok(expanded) => {
                self.calls.push(&def.key);
                let result = compile(self, &expanded);
                self.calls.pop();
                return self.macro_budget.map(|_| result);
            }
            Err(error) => error,
        };
        // An invalid nested script argument must not leave the caller's
        // sibling writes executable in a partially expanded reward.
        if splice {
            self.macro_budget = None;
        }
        let path = self.path.clone();
        let name = f.key.clone();
        let traced = self.trace_macro_name(&name);
        let diagnostic = match error {
            ExpansionError::Unsupported => {
                ScriptDiagnostic::UnsupportedParameterizedMacro { path, name: traced }
            }
            ExpansionError::Budget => {
                self.macro_budget = None;
                ScriptDiagnostic::MacroCycleOrDepthExceeded {
                    path,
                    name: self.calls.first().copied().unwrap_or(&name).to_owned(),
                }
            }
            ExpansionError::Limit => {
                ScriptDiagnostic::MacroCycleOrDepthExceeded { path, name: traced }
            }
            ExpansionError::Unbound(param) => ScriptDiagnostic::InvalidValue {
                path,
                key: traced,
                value: format!("${param}$"),
            },
            ExpansionError::MalformedDollar => ScriptDiagnostic::UnsupportedParameterizedMacro {
                path,
                name: format!("{traced}[malformed_placeholder]"),
            },
            ExpansionError::DuplicateArgument(arg) => {
                ScriptDiagnostic::UnsupportedParameterizedMacro {
                    path,
                    name: format!("{traced}[duplicate:{arg}]"),
                }
            }
            ExpansionError::NonScalarArgument(arg) => {
                ScriptDiagnostic::UnsupportedParameterizedMacro {
                    path,
                    name: format!("{traced}[non_scalar:{arg}]"),
                }
            }
        };
        self.diagnostics.push(diagnostic);
        None
    }
    pub fn nested<T>(&mut self, f: &Field, compile: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.depth >= MAX_SCOPE_DEPTH {
            self.diagnostics.push(ScriptDiagnostic::DepthExceeded {
                path: self.path.clone(),
                key: self.trace_key(&f.key),
            });
            return None;
        }
        self.depth += 1;
        let result = compile(self);
        self.depth -= 1;
        Some(result)
    }
    pub fn factors(&mut self, f: &Field) -> Vec<Factor> {
        f.named("modifier")
            .filter_map(|m| {
                let Some(factor_milli) = m.get("factor").and_then(|v| v.number(1000)) else {
                    self.invalid(m);
                    return None;
                };
                Some(Factor {
                    factor_milli,
                    trigger: self.conditions(m, &["factor"], false),
                })
            })
            .collect()
    }
    pub fn weight(&mut self, f: Option<&Field>) -> WeightSpec {
        let Some(f) = f else {
            return WeightSpec::default();
        };
        let base_milli = f.get("factor").or_else(|| f.get("base")).map_or(1000, |n| {
            n.number(1000).unwrap_or_else(|| {
                self.invalid(n);
                0
            })
        });
        WeightSpec {
            base_milli,
            modifiers: self.factors(f),
        }
    }
}

pub(super) fn scope(s: &str) -> Option<ScopeRef> {
    use ScopeRef::*;
    if let Some((kind, name)) = s.split_once(':') {
        return match kind {
            "event_target" if !name.is_empty() => Some(EventTarget(name.into())),
            "global_event_target" if !name.is_empty() => Some(GlobalEventTarget(name.into())),
            _ => None,
        };
    }
    Some(match s {
        "THIS" | "this" => This,
        "ROOT" | "root" => Root,
        "FROM" | "from" => From,
        "PREV" | "prev" => Prev,
        "emperor" | "EMPEROR" => Emperor,
        "colonial_parent" => ColonialParent,
        "overlord" => Overlord,
        "owner" => Owner,
        "unit_owner" => EventTarget("unit_owner".into()),
        "controller" => Controller,
        "sea_zone" => SeaZone,
        "home_trade_node" => HomeTradeNode,
        "capital_scope" => Capital,
        s if s.len() == 3
            && s.as_bytes()[0].is_ascii_uppercase()
            && s.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) =>
        {
            CountryTag(s.into())
        }
        _ => ProvinceId(s.parse().ok()?),
    })
}
