// SPDX-License-Identifier: GPL-3.0-only
use super::{
    CasusBelli, MAX_OPTION_DIP, PeaceError, ProvinceCost, War, WarSide, World, development_cost,
};
use crate::ModifierKey;

impl War {
    pub(super) fn leaders_match(&self, a: &str, b: &str) -> bool {
        (self.attacker() == a && self.defender() == b)
            || (self.attacker() == b && self.defender() == a)
    }
}

impl World {
    /// 基数以千分点表示。战争分、首都和非共同参战方加价不改变发展度。
    pub(super) fn unjustified_power(&self, recipient: &str, payer: &str, base: i64) -> u32 {
        let institutions = self.institution_rules();
        let primitive = institutions
            .technology_groups
            .get(payer)
            .is_some_and(|id| institutions.primitive_technology_groups.contains(id));
        let rules = &self.diplomacy_rules.peace;
        let rate = if primitive {
            rules.primitive_power_permille
        } else {
            rules.non_goal_power_permille
        };
        let factor =
            (1000 + self.power_cost_rate(recipient, ModifierKey::UnjustifiedDemands)).max(0);
        let cost = i128::from(base)
            .saturating_mul(rate.into())
            .saturating_mul(factor.into())
            / 1_000_000_000;
        u32::try_from(cost).unwrap_or(u32::MAX)
    }

    pub(super) fn cession_power(
        &self,
        war: &War,
        recipient: &str,
        payer: &str,
        id: u32,
        dev: u64,
    ) -> u32 {
        if self.provinces[&id].cores.contains(recipient) {
            return 0;
        }
        let leaders = war.leaders_match(recipient, payer);
        let attacking = war.attacker() == recipient;
        let covered = leaders
            && match war.casus_belli() {
                CasusBelli::Conquest { .. } if attacking => self.diplomacy.has_claim(recipient, id),
                CasusBelli::Reconquest { .. } if attacking => false,
                // 密谋战争的专属条款已逐侧检查允许项、禁用项和必选项。
                CasusBelli::Covert(_) => true,
                CasusBelli::NoCb if war.historical_goal().is_none() => false,
                _ => self
                    .diplomacy_rules
                    .war_goals
                    .option_factors(war, attacking, "po_demand_provinces")
                    .is_some(),
            };
        if covered {
            0
        } else {
            self.unjustified_power(recipient, payer, development_cost(dev, 1000))
        }
    }

    pub(super) fn treaty_power(
        &self,
        war: &War,
        (recipient, payer): (&str, &str),
        demands: &[ProvinceCost],
        returns: &[(u32, String)],
        special: u32,
    ) -> Result<u32, PeaceError> {
        let covered = war.leaders_match(recipient, payer)
            && self
                .diplomacy_rules
                .war_goals
                .option_factors(
                    war,
                    war.side_of(recipient) == Some(WarSide::Attacker),
                    "po_return_cores",
                )
                .is_some();
        let core_costs = returns.iter().filter(|_| !covered).map(|(id, _)| {
            let dev = self.provinces[id].development.total().unwrap_or(0);
            self.unjustified_power(recipient, payer, development_cost(dev, 1000))
        });
        demands
            .iter()
            .map(|d| d.diplomatic_power)
            .chain(core_costs)
            .try_fold(special, |sum, cost| {
                if cost > MAX_OPTION_DIP {
                    return Err(PeaceError::PowerOverLimit);
                }
                sum.checked_add(cost).ok_or(PeaceError::PowerOverLimit)
            })
    }
}
