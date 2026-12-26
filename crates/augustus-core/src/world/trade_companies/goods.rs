// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey as K, ModifierScope, ModifierSource as S,
    ModifierValue as V, Money,
};

impl World {
    /// Non-member cities in the same declared region receive each company's
    /// share times its owner's highest embraced institution efficiency.
    pub(in crate::world) fn collect_company_modifiers(
        &self,
        id: u32,
        key: K,
        out: &mut ModifierAccumulator,
        cache: Option<&RegionCache>,
    ) {
        if self.companies.rows.is_empty() {
            return;
        }
        self.collect_investment_province(id, key, out);
        let rules = self.trade_company_rules();
        let mut push = |source, value| {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source,
                value,
            })
        };
        if let Some(row) = self.trade_company_province(id) {
            if key == K::GoodsProducedModifier
                && let Some(until) = row.penalty_until
            {
                push(
                    S::LeftTradeCompany { until },
                    V::Permille(rules.left_permille),
                );
            }
            if row.member {
                if let Some(&value) = rules.member_modifiers.get(&key) {
                    push(
                        S::TradeCompany {
                            region: row.region.clone(),
                        },
                        value,
                    );
                }
                return;
            }
        }
        if key != K::GoodsProducedModifier
            || self.colonies.active_colonies.contains_key(&id)
            || self.provinces[&id].owner.is_none()
        {
            return;
        }
        let Some(region) = self.trade_company_region(id) else {
            return;
        };
        if !self.companies.members.contains_key(region) {
            return;
        }
        let uncached;
        let inputs = match cache.and_then(|c| c.inputs(self, region)) {
            Some(inputs) => inputs,
            None => {
                uncached = self.region_inputs(region);
                &uncached
            }
        };
        if inputs.total == 0 {
            return;
        }
        for (owner, &weight) in &inputs.companies {
            let efficiency = self
                .institution_rules
                .definitions
                .iter()
                .filter(|def| self.institutions.embraced(owner, &def.id))
                .filter_map(|def| def.trade_company_efficiency)
                .max()
                .unwrap_or_default();
            let rate = Money::from(rules.bonus_permille) * efficiency * Money::from(weight)
                / Money::from(inputs.total);
            let rate = i64::try_from(rate.trunc()).unwrap_or_default();
            if rate != 0 {
                push(
                    S::TradeCompanyBonus {
                        region: region.into(),
                        owner: owner.clone(),
                    },
                    V::Permille(rate),
                );
            }
        }
    }
}
