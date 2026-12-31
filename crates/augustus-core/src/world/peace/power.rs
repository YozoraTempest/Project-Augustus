// SPDX-License-Identifier: GPL-3.0-only
use super::{
    CasusBelli, GameDate, PeaceError, ProvinceCost, War, WarSide, World, development_cost,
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
        let rival = if self.is_rival(recipient, payer) {
            i64::from(rules.rival_power_reduction_permille)
        } else {
            0
        };
        let factor =
            (1000 + rival + self.power_cost_rate(recipient, ModifierKey::UnjustifiedDemands))
                .max(0);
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
        date: GameDate,
    ) -> u32 {
        if self.provinces[&id].cores.contains(recipient) {
            return 0;
        }
        let leaders = war.leaders_match(recipient, payer);
        let attacking = war.attacker() == recipient;
        let covered = leaders
            && if matches!(war.casus_belli(), CasusBelli::Covert(_)) {
                // 密谋战争的专属条款已逐侧检查允许项、禁用项和必选项。
                true
            } else if let Some(side) = self.diplomacy_rules.war_goals.war_side(war, attacking) {
                side.peace_options
                    .iter()
                    .any(|id| id == "po_demand_provinces")
                    && side.allowed_provinces.as_ref().is_none_or(|condition| {
                        use crate::script::{Evaluator, ScopeContext, ScopeTarget};
                        let mut ctx = ScopeContext::country(war.attacker());
                        ctx.from = ScopeTarget::Country(war.defender().into());
                        let province = ctx.enter(ScopeTarget::Province(id)).unwrap();
                        Evaluator::new(self, date, None).eval_bool(&province, condition)
                    })
            } else {
                war.historical_goal().is_none()
                    && attacking
                    && matches!(war.casus_belli(), CasusBelli::Conquest { .. })
                    && self.diplomacy.has_claim(recipient, id)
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
                if cost > self.diplomacy_rules.peace.max_option_dip {
                    return Err(PeaceError::PowerOverLimit);
                }
                sum.checked_add(cost).ok_or(PeaceError::PowerOverLimit)
            })
    }
}
