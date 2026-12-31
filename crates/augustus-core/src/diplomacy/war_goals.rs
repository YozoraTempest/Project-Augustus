// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{CasusBelli, War};

/// 某一战争目标对选中条款的乘数，1000 表示原值，0 表示免除。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarGoalFactors {
    pub peace_cost_permille: i32,
    pub prestige_permille: i32,
    pub badboy_permille: i32,
    pub transfer_trade_cost_permille: i32,
}

impl Default for WarGoalFactors {
    fn default() -> Self {
        Self {
            peace_cost_permille: 1000,
            prestige_permille: 1000,
            badboy_permille: 1000,
            transfer_trade_cost_permille: 1000,
        }
    }
}

/// 一方的战争目标声明。条款按源脚本的优先顺序保存。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarGoalSide {
    pub peace_options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_provinces: Option<crate::script::TriggerExpr>,
    pub factors: WarGoalFactors,
    pub allow_annex: bool,
    pub deny_annex: bool,
}

impl WarGoalSide {
    fn factors_for(&self, option: &str) -> Option<WarGoalFactors> {
        self.peace_options
            .iter()
            .any(|id| id == option)
            .then_some(self.factors)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GoalDefinition {
    kind: Option<String>,
    sides: [Option<WarGoalSide>; 2],
}

/// 生效内容中的战争理由与攻守双方的和约规则。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarGoalRules {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    by_cb: BTreeMap<String, [Option<WarGoalSide>; 2]>,
    #[serde(default)]
    links: BTreeMap<String, String>,
    #[serde(default)]
    by_goal: BTreeMap<String, GoalDefinition>,
}

impl WarGoalRules {
    /// 从战争理由 ID 到目标 ID 的映射创建规则表；共享目标只保存一份攻守条款。
    pub fn from_links(links: BTreeMap<String, String>) -> Self {
        Self {
            links,
            ..Default::default()
        }
    }

    /// 按脚本 ID 登记一个战争理由的攻方和守方声明。
    pub fn insert(
        &mut self,
        id: String,
        attacker: Option<WarGoalSide>,
        defender: Option<WarGoalSide>,
    ) {
        self.by_cb.insert(id, [attacker, defender]);
    }

    /// 按目标 ID 登记脚本类型和攻守条款；历史战争可直接引用未绑定宣战理由的目标。
    pub fn insert_goal(
        &mut self,
        id: String,
        kind: Option<String>,
        sides: [Option<WarGoalSide>; 2],
    ) {
        self.by_goal.insert(id, GoalDefinition { kind, sides });
    }

    /// 返回剧本目标 ID 对应的计分类型，未声明时返回 None。
    pub fn historical_kind(&self, goal: &str) -> Option<&str> {
        self.by_goal.get(goal)?.kind.as_deref()
    }

    /// 显式目标只使用自身条款；未指定目标的战争沿用宣战理由。
    pub(crate) fn option_factors(
        &self,
        war: &War,
        attacking: bool,
        option: &str,
    ) -> Option<WarGoalFactors> {
        self.war_side(war, attacking)?.factors_for(option)
    }
    pub(crate) fn war_side(&self, war: &War, attacking: bool) -> Option<&WarGoalSide> {
        match war.historical_goal() {
            Some(history) => {
                self.by_goal.get(&history.goal)?.sides[usize::from(!attacking)].as_ref()
            }
            None => self.side(war.casus_belli(), attacking),
        }
    }

    pub(crate) fn contains_cb(&self, id: &str) -> bool {
        self.by_cb.contains_key(id) || self.links.contains_key(id)
    }

    pub(crate) fn cb_key(cb: CasusBelli) -> &'static str {
        match cb {
            CasusBelli::ImperialBan { .. } => "cb_imperial_ban",
            CasusBelli::Excommunication => "cb_excommunication",
            CasusBelli::Crusade => "cb_crusade",
            CasusBelli::ColonialIndependence => "cb_colonial_independence_war",
            CasusBelli::TakeMandate { .. } => "cb_take_mandate",
            CasusBelli::ClaimThrone => "cb_claim_throne",
            CasusBelli::RestoreUnion => "cb_restore_personal_union",
            CasusBelli::Succession => "succession",
            CasusBelli::NoCb => "fallback_wargoal",
            CasusBelli::Conquest { .. } => "cb_conquest",
            CasusBelli::Reconquest { .. } => "cb_core",
            CasusBelli::Coalition => "cb_super_badboy",
            CasusBelli::Insult => "cb_insult",
            CasusBelli::HumiliateRival => "cb_humiliate_rotw",
            CasusBelli::TradeWar => "cb_trade_war",
            CasusBelli::ForcedBreakAlliance => "cb_forced_break_alliance",
            CasusBelli::Covert(goal) => goal.reason(),
            CasusBelli::Revolution(goal) => goal.id(),
        }
    }

    /// 查找指定战争理由与受益方的规则；`attacking` 为真时取战时攻方。
    pub fn side(&self, cb: CasusBelli, attacking: bool) -> Option<&WarGoalSide> {
        let key = Self::cb_key(cb);
        let sides = self.by_cb.get(key).or_else(|| {
            let goal = self.links.get(key)?;
            Some(&self.by_goal.get(goal)?.sides)
        })?;
        sides[usize::from(!attacking)].as_ref()
    }

    /// `option` 使用 `po_*` 脚本 ID；返回指定战争目标一侧是否明确列出该条款。
    pub fn allows(&self, cb: CasusBelli, attacking: bool, option: &str) -> bool {
        self.side(cb, attacking)
            .is_some_and(|side| side.factors_for(option).is_some())
    }

    /// 读取指定条款的千分制乘数；战争目标未列出它时保留通用条款原价。
    pub fn factors(&self, cb: CasusBelli, attacking: bool, option: &str) -> WarGoalFactors {
        self.side(cb, attacking)
            .and_then(|side| side.factors_for(option))
            .unwrap_or_default()
    }
}
