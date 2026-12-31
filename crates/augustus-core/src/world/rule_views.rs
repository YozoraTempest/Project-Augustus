// SPDX-License-Identifier: GPL-3.0-only

//! 供内容工具核对实际安装的规则，不复制世界或构造新的规则表。
use super::{LandSupplyRules, World, revolution::guard::GuardRules, rivalry};
use crate::{ConstructionRules, ModifierKey, ModifierValue};

impl World {
    /// 已安装的难度和幸运规则，独立于当前控制名单与抽选结果。
    pub fn campaign_rules(&self) -> &super::campaign::CampaignRules {
        &self.campaign_rules
    }

    /// 仅列当前规则已建索引的天朝来源，保留声明所属段和值。
    pub fn indexed_celestial_modifiers(
        &self,
        key: ModifierKey,
    ) -> impl Iterator<Item = (&str, ModifierValue)> {
        self.script_index
            .celestial_modifiers
            .get(&key)
            .into_iter()
            .flatten()
            .map(|&(index, value)| {
                (
                    self.script_catalog.celestial_rules.static_modifiers[index]
                        .id
                        .as_str(),
                    value,
                )
            })
    }

    /// 已装入指定资源索引、且当前国家与日期有非零基数的来源。
    /// 资源本身的资格与冻结状态仍由月度分解判断。
    pub fn country_power_inputs<'a>(
        &'a self,
        tag: &'a str,
        power: &str,
        date: crate::GameDate,
    ) -> impl Iterator<Item = (&'a str, crate::Money, crate::ModifierSource)> + 'a {
        self.script_index
            .country_powers
            .get(power)
            .into_iter()
            .flatten()
            .filter_map(move |id| {
                let (ratio, source) = self.country_power_basis(tag, id, date)?;
                Some((id.as_str(), ratio, source))
            })
    }

    /// 只列当前实际参与分账的私掠舰队，资格沿用贸易结算。
    pub fn active_privateer_missions<'a>(
        &'a self,
        tag: &'a str,
    ) -> impl Iterator<Item = (u32, &'a str)> {
        self.fleets().iter().filter_map(move |(&id, fleet)| {
            let node = fleet.mission.as_ref()?.node_id();
            (fleet.country == tag && self.active_privateer(id, fleet, node)).then_some((id, node))
        })
    }

    pub fn indexed_tradition_power(&self, id: &str, power: &str) -> bool {
        self.script_index
            .tradition_powers
            .get(power)
            .is_some_and(|ids| ids.contains(id))
    }

    pub fn governing_penalty_source(&self) -> Option<&str> {
        self.capacity_penalty_definition()
            .map(|def| def.id.as_str())
    }

    pub fn construction_rules(&self) -> &ConstructionRules {
        &self.buildings.rules
    }

    pub fn naval_rules(&self) -> &crate::NavalRules {
        &self.naval_rules
    }

    pub fn land_supply_rules(&self) -> &LandSupplyRules {
        &self.land_supply_rules
    }

    pub fn guard_rules(&self) -> &GuardRules {
        &self.military.guard_rules
    }

    pub fn rivalry_rules(&self) -> &rivalry::Rules {
        &self.rivalry.rules
    }

    pub fn great_power_modifiers(&self) -> &[(ModifierKey, ModifierValue)] {
        &self.great_powers.modifiers
    }

    pub fn revolution_target_modifiers(&self) -> &[(ModifierKey, ModifierValue)] {
        &self.revolution.target_modifiers
    }
}

impl World {
    /// 与脚本 CompareModifiers 共用全国修正的微点精度和比较方向。
    pub fn compare_modifier_inputs(
        &self,
        tag: &str,
        left: ModifierKey,
        right: ModifierKey,
    ) -> Option<(i64, i64, bool)> {
        use crate::script::{Evaluator, Metric, ScopeContext, TriggerExpr};
        let eval = Evaluator::new(self, self.government_eval_date(), None);
        let scope = ScopeContext::country(tag);
        let read = |key| eval.metric_value(&scope, &Metric::GlobalModifierValue(key));
        Some((
            read(left)?,
            read(right)?,
            eval.eval_bool(&scope, &TriggerExpr::CompareModifiers(left, right)),
        ))
    }
}
