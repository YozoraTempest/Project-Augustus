// SPDX-License-Identifier: GPL-3.0-only
use crate::{Money, script::TriggerExpr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub templates: BTreeMap<String, Template>,
    pub rules: Rules,
    #[serde(default)]
    pub discontent: Option<Discontent>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discontent {
    pub months: u32,
    pub home: TriggerExpr,
    pub location: TriggerExpr,
    pub alternative: TriggerExpr,
    pub manpower: Money,
    pub kill: bool,
}
impl Catalog {
    pub fn is_empty(&self) -> bool {
        self.templates.is_empty() && self.discontent.is_none()
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    pub min: u32,
    pub max: u32,
    pub reserve: Money,
    pub recovery: Money,
    pub hired: Money,
    pub low: Money,
    pub morale: Money,
    pub tradition: u8,
    pub months: Money,
    pub floor: Money,
    pub local: Money,
    pub time: Money,
    pub range: Money,
    pub reinforce: Money,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub home_province: Option<u32>,
    pub trigger: Option<TriggerExpr>,
    pub modifiers: BTreeMap<String, Money>,
    pub regiments_per_development: Money,
    pub min_size: u32,
    pub max_size: u32,
    pub cavalry_weight: Money,
    pub artillery_weight: Money,
    pub cavalry_cap: u32,
    pub counts_towards_force_limit: bool,
    pub manpower_pool: Option<Money>,
    pub no_additional_manpower_from_max_size: bool,
    pub cost_modifier: Money,
}
