// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Money, script::*};
use jomini::{
    Windows1252Encoding,
    text::{ObjectReader, Operator, TextToken},
};
use std::{collections::BTreeMap, path::PathBuf};

pub(super) const MAX_MACRO_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptDiagnostic {
    File {
        path: PathBuf,
        message: String,
    },
    UnknownStatement {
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

// Preserve duplicate fields, source order and operators across macro calls.
pub(super) struct Field {
    pub key: String,
    pub op: Operator,
    pub value: Option<String>,
    pub fields: Vec<Field>,
    pub non_object: bool,
    parameterized: bool,
}

impl Field {
    pub fn read(
        object: ObjectReader<'_, '_, Windows1252Encoding>,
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
                let parameterized = matches!(
                    k.token(),
                    TextToken::Parameter(_) | TextToken::UndefinedParameter(_)
                ) || key.contains('$')
                    || value.as_ref().is_some_and(|s| s.contains('$'))
                    || fields.iter().any(|f| f.parameterized);
                Ok(Self {
                    key,
                    op: op.unwrap_or(Operator::Equal),
                    value,
                    fields,
                    non_object,
                    parameterized,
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
    pub fn yes(&self, key: &str) -> bool {
        matches!(self.text(key), Some("yes" | "true"))
    }
    pub fn named<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Field> {
        self.fields.iter().filter(move |f| f.key == key)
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

#[derive(Default)]
pub(super) struct Macros {
    pub triggers: BTreeMap<String, Field>,
    pub effects: BTreeMap<String, Field>,
}

pub(super) struct Compiler<'a> {
    pub path: PathBuf,
    pub diagnostics: &'a mut Vec<ScriptDiagnostic>,
    pub macros: &'a Macros,
    pub calls: Vec<&'a str>,
    pub depth: u8,
}

impl<'a> Compiler<'a> {
    pub fn unknown(&mut self, f: &Field) {
        self.diagnostics.push(ScriptDiagnostic::UnknownStatement {
            path: self.path.clone(),
            key: f.key.clone(),
        })
    }
    pub fn invalid(&mut self, f: &Field) {
        self.diagnostics.push(f.invalid(self.path.clone()))
    }
    pub fn expand<T>(
        &mut self,
        f: &Field,
        def: &'a Field,
        compile: impl FnOnce(&mut Self, &Field) -> T,
    ) -> Option<T> {
        if f.value.as_deref() != Some("yes") || f.op != Operator::Equal || def.parameterized {
            self.diagnostics
                .push(ScriptDiagnostic::UnsupportedParameterizedMacro {
                    path: self.path.clone(),
                    name: f.key.clone(),
                });
        } else if self.calls.len() >= MAX_MACRO_DEPTH || self.calls.contains(&def.key.as_str()) {
            self.diagnostics
                .push(ScriptDiagnostic::MacroCycleOrDepthExceeded {
                    path: self.path.clone(),
                    name: f.key.clone(),
                });
        } else {
            self.calls.push(&def.key);
            let result = compile(self, def);
            self.calls.pop();
            return Some(result);
        }
        None
    }
    pub fn nested<T>(&mut self, f: &Field, compile: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.depth >= MAX_SCOPE_DEPTH {
            self.diagnostics.push(ScriptDiagnostic::DepthExceeded {
                path: self.path.clone(),
                key: f.key.clone(),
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
    Some(match s {
        "ROOT" | "root" => Root,
        "FROM" | "from" => From,
        "PREV" | "prev" => Prev,
        "owner" => Owner,
        "controller" => Controller,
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
