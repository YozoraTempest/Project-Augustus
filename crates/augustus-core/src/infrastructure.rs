// SPDX-License-Identifier: GPL-3.0-only
use crate::{ModifierKey, ModifierValue};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize)]
pub struct InfrastructureRules {
    pub development_per_level: std::num::NonZeroU32,
    pub adm_cost: u32,
    pub effects: BTreeMap<ModifierKey, ModifierValue>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Infrastructure {
    pub levels: u32,
    pub revision: u64,
}
pub(crate) fn present<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<Infrastructure>, D::Error> {
    Infrastructure::deserialize(input).map(Some)
}

impl Infrastructure {
    pub(crate) fn valid(self) -> bool {
        self.revision > 0
            && self.revision < u64::MAX
            && self.revision >= u64::from(self.levels)
            && (self.revision - u64::from(self.levels)).is_multiple_of(2)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InfrastructureQuote {
    pub owner: String,
    pub province: u32,
    pub before: Infrastructure,
    pub development: u64,
    pub limit: u32,
    pub expand: bool,
    pub factor_permille: i64,
    pub cost: u32,
    pub adm: u32,
}

/// Authority only. Removed levels leave their transaction number but no refundable claim.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InfrastructurePayments {
    pub revision: u64,
    pub charges: Vec<InfrastructureCharge>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InfrastructureCharge {
    pub development: u64,
    pub factor_permille: i64,
    pub adm_before: u32,
    pub paid: u32,
}

impl InfrastructureRules {
    pub(crate) fn price(&self, factor: i64) -> u32 {
        (i128::from(self.adm_cost) * i128::from(factor) / 1000).clamp(0, u32::MAX.into()) as u32
    }
}

impl InfrastructurePayments {
    pub(crate) fn matches(&self, state: Infrastructure, rules: &InfrastructureRules) -> bool {
        self.revision == state.revision
            && self.charges.len() == state.levels as usize
            && self.charges.iter().enumerate().all(|(i, c)| {
                c.development <= 3 * u64::from(u32::MAX)
                    && rules.limit(c.development) as usize > i
                    && c.factor_permille >= 0
                    && c.paid == rules.price(c.factor_permille)
                    && c.adm_before >= c.paid
            })
    }
}
