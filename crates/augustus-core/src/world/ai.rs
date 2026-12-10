// SPDX-License-Identifier: GPL-3.0-only

//! 非玩家国家在已经发生的战争中下达命令。
//!
//! 招募、行军和和谈都调用玩家使用的报价与执行接口，不直接改国库、人力或军队。
//! 战力用 1.37.5 的泰勒乘积。优先级、30 日增援、每天一次和主动撤回是项目取舍。
//! -25 战争分数也是项目取舍。条款能否成立只看已有的 `accepts_terms`。
//! 这里不选择宣战对象。
//!
//! [`World::direct_war_ai`] 返回当天的决定，供调试读取。
//! 这些记录不写入世界。跨日任务写在 `MilitaryState::war_plans` 里。

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::json;

use crate::combat::{UnitPips, enemy_strength_blocks_retreat};
use crate::military::ArmyPlan;
use crate::{
    Command, CommandError, CommandOutcome, GameDate, Money, PeaceTerms, REGIMENT_STRENGTH,
    UnitKind, WarRole,
};

use crate::EventSink;

use super::{World, economy::RecruitBudget};

/// 从本国视角低于这个战争分数时提出白和平。-25 点，单位是千分点。
const LOSING_WARSCORE_MILLI: i64 = -25_000;

/// 项目取舍：只把行军天数不超过这个值的军队派去增援。原版没有这个天数。
const REINFORCE_WITHIN_DAYS: u32 = 30;

const P_RELIEVE: u8 = 0;
const P_REINFORCE: u8 = 1;
const P_SIEGE: u8 = 2;
const P_ASSEMBLE: u8 = 3;
const P_OCCUPY: u8 = 4;
const P_RECOVER: u8 = 5;

/// `MORALE_STRENGTH_FACTOR_*`。原点 4，系数 6.233 / 2.057 / 0.082，千分定点。
const MORALE_ORIGIN_MILLI: i64 = 4_000;
const MORALE_POW0_MILLI: i64 = 6_233;
const MORALE_POW1_MILLI: i64 = 2_057;
const MORALE_POW2_MILLI: i64 = 82;

/// `COMBAT_PIP_IMPORTANCE` 1.04573，按十万分之一保存，连乘时向零截断。
const PIP_IMPORTANCE_NUM: u128 = 104_573;
const PIP_IMPORTANCE_DEN: u128 = 100_000;
const FIRE_PIP_MULT: u32 = 3;
const SHOCK_PIP_MULT: u32 = 3;
const MORALE_PIP_MULT: u32 = 2;

const ROLE_RELIEVE: &str = "relieve";
const ROLE_REINFORCE: &str = "reinforce";
const ROLE_SIEGE: &str = "siege";
const ROLE_ASSEMBLE: &str = "assemble";
const ROLE_OCCUPY: &str = "occupy";
const ROLE_RECOVER: &str = "recover";

/// 一个非玩家交战国在某个游戏日作出的和谈、招募和行军决定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WarAiDecision {
    pub date: GameDate,
    pub country: String,
    pub peace: Vec<PeaceChoice>,
    pub diplomacy: Vec<WarDiplomacyChoice>,
    pub recruit: RecruitChoice,
    pub armies: Vec<ArmyChoice>,
}

/// A deterministic wartime diplomatic action selected from public treaty quotes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WarDiplomacyChoice {
    pub action: String,
    pub target: String,
    pub reason: String,
}

/// 对该敌人的和谈选择。`action` 为 `cede`、`white_peace`、`skip` 或 `failed`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeaceChoice {
    pub enemy: String,
    pub action: String,
    pub provinces: Vec<u32>,
    pub ducats_loans: u32,
    pub reason: String,
}

/// 当天的招募选择。`action` 为 `order`、`skip` 或 `failed`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecruitChoice {
    pub action: String,
    pub province: Option<u32>,
    pub reason: String,
}

/// 一支军队当天的去向。`action` 为 `move`、`stay` 或 `failed`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArmyChoice {
    pub id: u32,
    pub action: String,
    pub destination: Option<u32>,
    pub rank: Option<u8>,
    /// `relieve`、`reinforce`、`siege`、`assemble`、`occupy`、`recover`。没有任务时为空。
    pub role: Option<String>,
    pub reason: String,
}

impl World {
    pub fn ai_trace_enabled(&self) -> bool {
        self.ai_trace_enabled
    }

    pub(crate) fn set_ai_trace_enabled(&mut self, enabled: bool) {
        self.ai_trace_enabled = enabled;
    }

    pub(crate) fn diplomacy_report(&self, country: &str) -> Option<serde_json::Value> {
        self.country(country)?;
        let alliances: Vec<_> = self
            .diplomacy
            .alliances
            .iter()
            .filter(|(left, right)| left == country || right == country)
            .map(|(left, right)| json!([left, right]))
            .collect();
        let opinions: Vec<_> = self.countries().keys()
            .filter(|target| target.as_str() != country)
            .map(|target| json!({
                "target": target,
                "opinion_milli": self.opinion_milli(country, target),
                "aggressive_expansion_milli": self.diplomacy.aggressive_expansion_milli(country, target),
            })).collect();
        let pool = self.diplomacy.diplomat_pool(country);
        Some(json!({
            "country": country,
            "yesman": self.yesman_enabled(),
            "alliances": alliances,
            "military_access": self.diplomacy.military_access.iter()
                .filter(|(from, _)| from == country)
                .map(|(from, to)| json!({"from": from, "to": to})).collect::<Vec<_>>(),
            "subject": self.diplomacy.subject(country),
            "diplomats": pool.tasks(),
            "claims": self.diplomacy.claims(country).cloned().unwrap_or_default(),
            "coalitions": self.diplomacy.coalitions.iter()
                .filter(|(_, members)| members.contains(country))
                .map(|(target, members)| json!({"target": target, "members": members})).collect::<Vec<_>>(),
            "opinions": opinions,
        }))
    }

    /// 每个新游戏日调用一次。`player` 为空、或该国不在战争中时什么都不做。
    #[cfg(test)]
    pub(crate) fn direct_war_ai(
        &mut self,
        player: Option<&str>,
        date: GameDate,
    ) -> Vec<WarAiDecision> {
        match player.filter(|tag| self.country(tag).is_some()) {
            Some(player) => self.direct_war_ai_observed(&[player], date, None),
            None => Vec::new(),
        }
    }

    pub(crate) fn direct_war_ai_observed(
        &mut self,
        humans: &[&str],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Vec<WarAiDecision> {
        let tags: Vec<_> = self
            .war_state
            .by_country
            .keys()
            .map(String::as_str)
            .filter(|tag| !humans.contains(tag))
            .map(str::to_owned)
            .collect();
        let mut decisions = Vec::new();
        let mut powers = None;
        let mut budgets = BTreeMap::new();
        for (index, tag) in tags.iter().enumerate() {
            if self.wars_of(tag).next().is_none() {
                continue;
            }
            let diplomacy =
                self.plan_wartime_diplomacy(tag, date, sink.as_deref_mut(), &mut budgets);
            let peace = self.offer_peace(tag, date, sink.as_deref_mut(), &mut budgets);
            // Peace can end battles or bankrupt the payer. Recruitment and moves only issue orders.
            if !diplomacy.is_empty()
                || peace
                    .iter()
                    .any(|choice| matches!(choice.action.as_str(), "cede" | "white_peace"))
            {
                powers = None;
            }
            if self.wars_of(tag).next().is_none() {
                decisions.push(WarAiDecision {
                    date,
                    country: tag.clone(),
                    peace,
                    diplomacy,
                    recruit: RecruitChoice {
                        action: "skip".to_owned(),
                        province: None,
                        reason: "war_ended".to_owned(),
                    },
                    armies: Vec::new(),
                });
                continue;
            }
            if !budgets.contains_key(tag) {
                let missing = tags[index..].iter().filter(|&other| {
                    !budgets.contains_key(other) && self.wars_of(other).next().is_some()
                });
                let fresh = self.recruit_budgets(missing.map(String::as_str));
                budgets.extend(fresh);
            }
            self.commission_wartime_general(tag, date);
            let recruit = self.recruit_for_war(tag, date, budgets.remove(tag).unwrap());
            let powers = powers.get_or_insert_with(|| self.army_powers());
            let armies = self.order_armies(tag, humans, date, powers);
            decisions.push(WarAiDecision {
                date,
                country: tag.clone(),
                peace,
                diplomacy,
                recruit,
                armies,
            });
        }
        self.prune_war_plans(humans);
        decisions
    }

    /// Selects separate peace with a secondary enemy before negotiating with the war leader.
    /// Targets are collected from all active wars in sorted order, then quoted and executed through
    /// the same public treaty command used by player diplomacy.
    fn plan_wartime_diplomacy(
        &mut self,
        country: &str,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
        budgets: &mut BTreeMap<String, RecruitBudget>,
    ) -> Vec<WarDiplomacyChoice> {
        let mut candidates = BTreeSet::new();
        for war in self.wars_of(country) {
            let Some(side) = war.side_of(country) else {
                continue;
            };
            if war.leader(side) != country {
                continue;
            };
            let enemy_side = side.opposite();
            let enemy_leader = war.leader(enemy_side);
            for (target, participant) in war.participants(enemy_side) {
                if target != enemy_leader && participant.role != WarRole::Subject {
                    candidates.insert((war.id(), target.clone()));
                }
            }
        }
        let mut choices = Vec::new();
        for (war_id, target) in candidates {
            let Ok(quote) = self.quote_peace_order_in_war(
                war_id,
                country,
                &target,
                PeaceTerms::default(),
                date,
            ) else {
                continue;
            };
            if !quote.accepted || quote.score_milli > LOSING_WARSCORE_MILLI {
                continue;
            };
            let command = Command::NegotiatePeace {
                war_id,
                proposer: country.to_owned(),
                target: target.clone(),
                offer: false,
                provinces: Vec::new(),
                ducats_loans: 0,
                annul_alliances: Vec::new(),
                return_cores: Vec::new(),
            };
            if self
                .execute_ai_peace(command, date, sink.as_deref_mut(), budgets)
                .is_ok()
            {
                choices.push(WarDiplomacyChoice {
                    action: "separate_peace".to_owned(),
                    target,
                    reason: "secondary_enemy_high_warscore".to_owned(),
                });
                break;
            }
        }
        choices
    }

    /// 先按接受判定割让已控制的省份；分数明显不利时才提出白和平。
    fn offer_peace(
        &mut self,
        country: &str,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
        budgets: &mut BTreeMap<String, RecruitBudget>,
    ) -> Vec<PeaceChoice> {
        let enemies: Vec<String> = self
            .wars_of(country)
            .filter_map(|war| {
                let side = war.side_of(country)?;
                (war.leader(side) == country).then(|| war.leader(side.opposite()).to_owned())
            })
            .collect();
        let mut choices = Vec::new();
        for enemy in enemies {
            if self.war_between(country, &enemy).is_none() {
                choices.push(PeaceChoice {
                    enemy,
                    action: "skip".to_owned(),
                    provinces: Vec::new(),
                    ducats_loans: 0,
                    reason: "no_active_war".to_owned(),
                });
                continue;
            }
            if self.peace_has_coalition_risk(country, &enemy, date) {
                choices.push(
                    match self.execute_ai_peace(
                        Command::MakePeace {
                            proposer: country.to_owned(),
                            target: enemy.clone(),
                            provinces: Vec::new(),
                        },
                        date,
                        sink.as_deref_mut(),
                        budgets,
                    ) {
                        Ok(_) => PeaceChoice {
                            enemy,
                            action: "white_peace".to_owned(),
                            provinces: Vec::new(),
                            ducats_loans: 0,
                            reason: "coalition_risk".to_owned(),
                        },
                        Err(error) => PeaceChoice {
                            enemy,
                            action: "failed".to_owned(),
                            provinces: Vec::new(),
                            ducats_loans: 0,
                            reason: error.error_code().to_owned(),
                        },
                    },
                );
                continue;
            }
            if let Some((provinces, spare_score)) = self.affordable_demands(country, &enemy, date) {
                let allowed = (spare_score / 5_000).clamp(0, 5) as u32;
                let ducats_loans = (1..=allowed)
                    .rev()
                    .find(|&loans| {
                        self.quote_peace_with_ducats(country, &enemy, &provinces, loans, date)
                            .is_ok_and(|quote| quote.accepted && quote.ducats > Money::ZERO)
                    })
                    .unwrap_or(0);
                let proposer = country.to_owned();
                let target = enemy.clone();
                let command = if ducats_loans == 0 {
                    Command::MakePeace {
                        proposer,
                        target,
                        provinces: provinces.clone(),
                    }
                } else {
                    Command::MakePeaceWithDucats {
                        proposer,
                        target,
                        provinces: provinces.clone(),
                        ducats_loans,
                    }
                };
                let (action, reason) =
                    match self.execute_ai_peace(command, date, sink.as_deref_mut(), budgets) {
                        Ok(_) => ("cede", "demands_accepted".to_owned()),
                        Err(error) => ("failed", error.error_code().to_owned()),
                    };
                choices.push(PeaceChoice {
                    enemy,
                    action: action.to_owned(),
                    provinces,
                    ducats_loans,
                    reason,
                });
                continue;
            }
            let (offer, reason) = self.white_peace_choice(country, &enemy, date);
            if offer {
                choices.push(
                    match self.execute_ai_peace(
                        Command::MakePeace {
                            proposer: country.to_owned(),
                            target: enemy.clone(),
                            provinces: Vec::new(),
                        },
                        date,
                        sink.as_deref_mut(),
                        budgets,
                    ) {
                        Ok(_) => PeaceChoice {
                            enemy,
                            action: "white_peace".to_owned(),
                            provinces: Vec::new(),
                            ducats_loans: 0,
                            reason,
                        },
                        Err(error) => PeaceChoice {
                            enemy,
                            action: "failed".to_owned(),
                            provinces: Vec::new(),
                            ducats_loans: 0,
                            reason: error.error_code().to_owned(),
                        },
                    },
                );
            } else {
                choices.push(PeaceChoice {
                    enemy,
                    action: "skip".to_owned(),
                    provinces: Vec::new(),
                    ducats_loans: 0,
                    reason,
                });
            }
        }
        choices
    }

    /// 和约可能归还税源、改变陆军上限或导致破产。只丢弃本次命令影响的国家预算。
    fn execute_ai_peace(
        &mut self,
        command: Command,
        date: GameDate,
        sink: Option<&mut EventSink>,
        budgets: &mut BTreeMap<String, RecruitBudget>,
    ) -> Result<CommandOutcome, CommandError> {
        let mut earlier = self.take_change_log();
        let result = self.execute_with_events(command, date, sink);
        for tag in &self.change_log.countries {
            budgets.remove(tag);
            // 新首都的自治度归零；它若还被第三国占领，增收也归第三国。
            if let Some(controller) = self.countries[tag]
                .capital
                .and_then(|id| self.province_tax_country(id))
            {
                budgets.remove(controller);
            }
        }
        let delta = &mut self.change_log;
        delta.domains.insert(earlier.domains);
        delta.countries.append(&mut earlier.countries);
        delta.provinces.append(&mut earlier.provinces);
        delta.armies.append(&mut earlier.armies);
        delta.month_ticked |= earlier.month_ticked;
        result
    }

    fn peace_has_coalition_risk(&self, country: &str, enemy: &str, date: GameDate) -> bool {
        let Ok(sheet) = self.peace_sheet(country, enemy, date) else {
            return false;
        };
        let provinces: Vec<_> = sheet
            .provinces
            .into_iter()
            .filter(|demand| demand.controlled_by_offerer)
            .map(|demand| demand.province)
            .collect();
        !provinces.is_empty()
            && self
                .quote_peace(country, enemy, &provinces, date)
                .is_ok_and(|quote| !quote.coalition_risk_countries.is_empty())
    }

    /// 只考虑提出方已经控制的省份，按费用从低到高装进当前战争分数。
    fn affordable_demands(
        &self,
        country: &str,
        enemy: &str,
        date: GameDate,
    ) -> Option<(Vec<u32>, i64)> {
        let sheet = self.peace_sheet(country, enemy, date).ok()?;
        let mut demands = sheet.provinces;
        demands.retain(|demand| demand.controlled_by_offerer);
        demands.sort_by(|left, right| {
            left.cost_milli
                .cmp(&right.cost_milli)
                .then(left.province.cmp(&right.province))
        });
        let mut chosen = Vec::new();
        let mut cost = 0_i64;
        for demand in demands {
            let next = cost.saturating_add(demand.cost_milli);
            if next <= sheet.score.total_milli {
                cost = next;
                chosen.push(demand.province);
            }
        }
        if chosen.is_empty() {
            return None;
        }
        self.quote_peace(country, enemy, &chosen, date)
            .ok()
            .filter(|quote| quote.accepted && quote.coalition_risk_countries.is_empty())
            .map(|quote| (chosen, quote.score_milli - quote.cost_milli))
    }

    /// 与原先的白和平门槛相同，并带回提出或跳过的原因。
    fn white_peace_choice(&self, country: &str, enemy: &str, date: GameDate) -> (bool, String) {
        let quote = match self.quote_peace(country, enemy, &[], date) {
            Ok(quote) => quote,
            Err(error) => return (false, error.error_code().to_owned()),
        };
        if !quote.coalition_risk_countries.is_empty() {
            return (true, "coalition_risk".to_owned());
        }
        if quote.score_milli >= 0 {
            return (false, "nonnegative_warscore".to_owned());
        }
        if quote.score_milli <= LOSING_WARSCORE_MILLI {
            return (true, "warscore_below_threshold".to_owned());
        }
        let fielded = self
            .armies()
            .values()
            .filter(|army| army.country == country)
            .map(crate::Army::strength)
            .sum::<u64>();
        let recruiting = self
            .recruitments()
            .values()
            .flatten()
            .any(|order| order.country == country);
        if fielded == 0 && !recruiting {
            return (true, "no_army_or_recruitment".to_owned());
        }
        (false, "can_continue_war".to_owned())
    }

    /// 战争期间在陆军上限内最多保持一笔步兵招募。维护费已经超过税收时不再下单。
    fn recruit_for_war(
        &mut self,
        country: &str,
        date: GameDate,
        budget: RecruitBudget,
    ) -> RecruitChoice {
        if budget.queued {
            return skip_recruit("recruitment_pending");
        }
        if budget.fielded >= budget.limit {
            return skip_recruit("force_limit_reached");
        }
        if budget.monthly_maintenance > budget.monthly_tax {
            return skip_recruit("maintenance_exceeds_tax");
        }
        let extra = self.military_rules.annual_maintenance(UnitKind::Infantry) / Money::from(12);
        let treasury = self
            .country(country)
            .map(|state| state.finances.treasury())
            .unwrap_or(Money::ZERO);
        if budget.monthly_maintenance + extra > budget.monthly_tax
            && treasury < extra * Money::from(12)
        {
            return skip_recruit("insufficient_recruitment_reserves");
        }
        let provinces = || self.owned_land.get(country).into_iter().flatten().copied();
        let mut artillery = None;
        if self
            .country_military(country)
            .is_some_and(|m| m.artillery.is_some())
        {
            // Train guns where they will join a screened army, not in a detached battery.
            let screened: BTreeSet<_> = self
                .armies()
                .values()
                .filter(|army| {
                    army.country == country
                        && army.movement.is_none()
                        && !army.is_retreating()
                        && !army.is_exiled()
                        && army.battle_id().is_none()
                })
                .map(|army| {
                    let guns = army.composition(UnitKind::Artillery).0;
                    (army.province, army.regiments.len() - guns > (guns + 1) * 2)
                })
                .fold(BTreeMap::new(), |mut first, (province, screened)| {
                    first.entry(province).or_insert(screened);
                    first
                })
                .into_iter()
                .filter_map(|(province, screened)| screened.then_some(province))
                .collect();
            let annual = self.military_rules.annual_maintenance(UnitKind::Artillery);
            artillery = provinces().filter(|id| screened.contains(id)).find(|&id| {
                self.quote_recruitment(country, id, UnitKind::Artillery, date)
                    .is_ok_and(|quote| {
                        budget.monthly_maintenance + annual / Money::from(12) <= budget.monthly_tax
                            || treasury - quote.cost >= annual
                    })
            });
        }
        let order = artillery.map(|id| (id, UnitKind::Artillery)).or_else(|| {
            provinces()
                .find(|&id| {
                    self.quote_recruitment(country, id, UnitKind::Infantry, date)
                        .is_ok()
                })
                .map(|id| (id, UnitKind::Infantry))
        });
        if let Some((province, kind)) = order {
            return match self.execute(
                Command::StartRecruitment {
                    country: country.to_owned(),
                    province,
                    kind,
                },
                date,
            ) {
                Ok(_) => RecruitChoice {
                    action: "order".to_owned(),
                    province: Some(province),
                    reason: "recruitment_ordered".to_owned(),
                },
                Err(error) => RecruitChoice {
                    action: "failed".to_owned(),
                    province: Some(province),
                    reason: error.error_code().to_owned(),
                },
            };
        }
        skip_recruit("no_eligible_recruitment")
    }

    fn order_armies(
        &mut self,
        country: &str,
        humans: &[&str],
        date: GameDate,
        powers: &BTreeMap<u32, u64>,
    ) -> Vec<ArmyChoice> {
        let snaps = self.own_snaps(country, powers, date);
        let old = self.military.war_plans.clone();
        let enemies: BTreeSet<_> = self
            .wars_of(country)
            .flat_map(|war| {
                war.participants(war.side_of(country).unwrap().opposite())
                    .keys()
                    .map(String::as_str)
            })
            .collect();
        let enemy_land: BTreeSet<_> = enemies
            .iter()
            .flat_map(|&tag| self.owned_land.get(tag).into_iter().flatten().copied())
            .collect();
        let picture = self.war_picture(humans, &enemies, powers);
        let siege_targets: Vec<_> = enemy_land
            .iter()
            .copied()
            .filter(|&id| {
                self.provinces[&id].controller.as_deref() != Some(country)
                    && self.siege_required_men(id).is_some()
            })
            .collect();
        let relieve = self.relieve_provinces(country, &picture);
        let relieve_at: BTreeSet<u32> = relieve.iter().copied().collect();
        let blocked = standing_hostiles(&picture);
        let mut assignments = BTreeMap::new();
        {
            let mut plan = Plan {
                country,
                snaps: &snaps,
                old: &old,
                picture: &picture,
                assignments: &mut assignments,
            };
            self.assign_relief(&mut plan, &relieve);
            let reserved = self.reserve_sieges(&plan, &siege_targets);
            self.assign_reinforce(&mut plan, powers, &reserved);
            let abandoned = self.assign_sieges(&mut plan, siege_targets);
            self.assign_assembly(&mut plan, &relieve_at, &blocked);
            self.assign_occupation(&mut plan, &enemy_land);
            self.assign_recovery(&mut plan);
            self.assign_withdrawal(&mut plan, &abandoned);
        }
        self.apply_orders(country, date, &snaps, &assignments, &blocked)
    }

    /// 军队消失、属于玩家，或国家已经不在战争中时，计划不再保留。
    fn prune_war_plans(&mut self, humans: &[&str]) {
        let ids: Vec<u32> = self.military.war_plans.keys().copied().collect();
        let mut keep = BTreeSet::new();
        for id in ids {
            let Some(country) = self
                .military
                .armies
                .get(&id)
                .map(|army| army.country.clone())
            else {
                continue;
            };
            if !humans.contains(&country.as_str()) && self.wars_of(&country).next().is_some() {
                keep.insert(id);
            }
        }
        self.military.war_plans.retain(|id, _| keep.contains(id));
    }

    fn army_powers(&self) -> BTreeMap<u32, u64> {
        self.military
            .armies
            .iter()
            .map(|(&id, army)| (id, self.army_power(army)))
            .collect()
    }

    pub(super) fn army_power(&self, army: &crate::Army) -> u64 {
        let max = self.country_morale_milli(&army.country);
        army.regiments.iter().fold(0, |total, regiment| {
            let pips = self.regiment_pips(army, regiment);
            total.saturating_add(regiment_power(
                regiment.strength,
                regiment.effective_morale(max),
                &pips,
            ))
        })
    }

    /// 团上没有点数时用国家当前兵种，再没有就是 0。
    fn regiment_pips(&self, army: &crate::Army, regiment: &crate::Regiment) -> UnitPips {
        if let Some(pips) = regiment.pips {
            return pips;
        }
        self.country_military(&army.country)
            .and_then(|military| military.unit(regiment.kind))
            .map(UnitPips::from_unit)
            .unwrap_or_else(zero_pips)
    }

    fn own_snaps(
        &self,
        country: &str,
        powers: &BTreeMap<u32, u64>,
        date: GameDate,
    ) -> Vec<OwnArmy> {
        let max = self.country_morale_milli(country);
        let mut snaps = Vec::new();
        let mut routes = Vec::new();
        for (&id, army) in &self.military.armies {
            if army.country != country || self.expedition_army(country, id) {
                continue;
            }
            let men = army.strength();
            let zero = men == 0 || army.regiments.is_empty();
            // 流放和没有兵力的军队不会被派出去。
            let speed = if army.is_exiled() || zero {
                Money::ZERO
            } else {
                army.march_speed(&self.military_rules)
            };
            routes.push(
                self.command_route_start(army)
                    .map_or((army.into(), Money::ZERO), |position| (position, speed)),
            );
            let morale_ready =
                !zero && u64::from(army.average_morale(max)).saturating_mul(2) >= u64::from(max);
            let (guns, artillery) = army.composition(UnitKind::Artillery);
            snaps.push(OwnArmy {
                id,
                province: army.province,
                dest: army.movement.as_ref().map(crate::ArmyMovement::destination),
                power: powers.get(&id).copied().unwrap_or(0),
                men,
                artillery,
                guns: guns as u32,
                siege_pips: self.army_general(id).map_or(0, |leader| leader.siege),
                regiments: u32::try_from(army.regiments.len()).unwrap_or(u32::MAX),
                moving: army.movement.is_some(),
                in_battle: army.battle_id().is_some(),
                retreating: army.is_retreating(),
                exiled: army.is_exiled(),
                zero,
                morale_ready,
                travel: BTreeMap::new(),
            });
        }
        // 当前国家的和谈结束后才取通行条件；本批所有军令在寻路完成后按编号提交。
        for (army, mut travel) in
            snaps
                .iter_mut()
                .zip(self.land_travel_batch(country, &routes, &BTreeSet::new()))
        {
            if let Some(movement) = &self.armies()[&army.id].movement {
                let current = movement.current_leg();
                let remaining = u32::try_from(date.days_until(current.arrives_on)).unwrap_or(0);
                for days in travel.values_mut() {
                    *days = days.saturating_add(remaining);
                }
                if date == current.started_on {
                    travel.insert(army.province, 0);
                }
            }
            army.travel = travel;
        }
        snaps
    }

    fn war_picture(
        &self,
        humans: &[&str],
        enemies: &BTreeSet<&str>,
        powers: &BTreeMap<u32, u64>,
    ) -> WarPicture {
        let mut picture = WarPicture {
            hostile_power: BTreeMap::new(),
            hostile_men: BTreeMap::new(),
            incoming_power: BTreeMap::new(),
            player_power: BTreeMap::new(),
            battles: self
                .military
                .battles
                .values()
                .map(crate::Battle::province)
                .collect(),
        };
        for (&id, army) in &self.military.armies {
            if army.is_retreating() || army.is_exiled() || army.strength() == 0 {
                continue;
            }
            let power = powers.get(&id).copied().unwrap_or(0);
            let is_enemy = enemies.contains(army.country.as_str());
            if !is_enemy && humans.contains(&army.country.as_str()) {
                *picture.player_power.entry(army.province).or_default() += power;
            }
            if is_enemy {
                *picture.hostile_power.entry(army.province).or_default() += power;
                *picture.hostile_men.entry(army.province).or_default() += army.strength();
                if let Some(movement) = &army.movement {
                    let dest = movement.destination();
                    if dest != army.province {
                        *picture.incoming_power.entry(dest).or_default() += power;
                    }
                }
            }
        }
        picture
    }

    /// 本国省份上的敌方围城，或敌军正停在我国要塞。没有敌军时不列任务。
    fn relieve_provinces(&self, country: &str, picture: &WarPicture) -> Vec<u32> {
        self.owned_land
            .get(country)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| {
                if value_at(&picture.hostile_power, id) == 0 {
                    return false;
                }
                let enemy_siege = self.province_siege(id).is_some_and(|siege| {
                    siege.besieger != country && self.at_war(country, &siege.besieger)
                });
                enemy_siege || self.province_fort_level(id) > 0
            })
            .collect()
    }

    fn assign_relief(&self, plan: &mut Plan, targets: &[u32]) {
        let mut targets = targets.to_vec();
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_RELIEVE);
        for target in targets {
            let enemy = value_at(&plan.picture.hostile_power, target);
            let base = present_battle_power(plan.snaps, target)
                + value_at(&plan.picture.player_power, target);
            let chosen = {
                let mut candidates = reachable(plan, P_RELIEVE, target, &BTreeSet::new());
                sort_by_travel(&mut candidates, plan.old, ROLE_RELIEVE, target);
                pick_until(&candidates, base, enemy)
            };
            for id in chosen {
                put(
                    plan.assignments,
                    id,
                    Assignment {
                        priority: P_RELIEVE,
                        role: ROLE_RELIEVE,
                        target,
                        muster: None,
                        destination: target,
                        avoid_hostile: false,
                        reason: "pursue_enemy".to_owned(),
                    },
                );
            }
        }
    }

    /// 已经在打的围城先占住刚好够人数的军队。凑不齐就不占，避免挡住增援。
    fn reserve_sieges(&self, plan: &Plan, targets: &[u32]) -> BTreeSet<u32> {
        let mut reserved = BTreeSet::new();
        for &target in targets {
            if self.siege_committed(plan, target)
                && let Some(pick) = self.choose_siege(plan, target)
            {
                reserved.extend(pick.ids);
            }
        }
        reserved
    }

    fn assign_reinforce(
        &self,
        plan: &mut Plan,
        powers: &BTreeMap<u32, u64>,
        reserved: &BTreeSet<u32>,
    ) {
        let battles: Vec<(u32, [Vec<u32>; 2])> = self
            .military
            .battles
            .values()
            .map(|battle| {
                (
                    battle.province(),
                    [
                        battle.side_armies(0).to_vec(),
                        battle.side_armies(1).to_vec(),
                    ],
                )
            })
            .collect();
        let mut needs = Vec::new();
        for (province, sides) in &battles {
            let our = (0..2).find(|&side| {
                sides[side].iter().any(|id| {
                    self.military
                        .armies
                        .get(id)
                        .is_some_and(|army| army.country == plan.country)
                })
            });
            let Some(our) = our else {
                continue;
            };
            let our_power = side_power(&sides[our], powers);
            let enemy_power = side_power(&sides[1 - our], powers);
            if our_power > enemy_power {
                continue;
            }
            needs.push((*province, our_power, enemy_power));
        }
        let mut targets: Vec<u32> = needs.iter().map(|(province, _, _)| *province).collect();
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_REINFORCE);
        for target in targets {
            let Some((_, our_power, enemy_power)) =
                needs.iter().find(|(province, _, _)| *province == target)
            else {
                continue;
            };
            let chosen = {
                let mut candidates: Vec<&OwnArmy> = reachable(plan, P_REINFORCE, target, reserved)
                    .into_iter()
                    .filter(|army| {
                        army.travel
                            .get(&target)
                            .is_some_and(|days| *days <= REINFORCE_WITHIN_DAYS)
                    })
                    .collect();
                sort_by_travel(&mut candidates, plan.old, ROLE_REINFORCE, target);
                pick_until(&candidates, *our_power, *enemy_power)
            };
            for id in chosen {
                put(
                    plan.assignments,
                    id,
                    Assignment {
                        priority: P_REINFORCE,
                        role: ROLE_REINFORCE,
                        target,
                        muster: None,
                        destination: target,
                        avoid_hostile: false,
                        reason: "hold_target".to_owned(),
                    },
                );
            }
        }
    }

    fn assign_sieges(&self, plan: &mut Plan, mut targets: Vec<u32>) -> BTreeSet<u32> {
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_SIEGE);
        let mut abandoned = BTreeSet::new();
        for target in targets {
            let committed = self.siege_committed(plan, target);
            let Some(pick) = self.choose_siege(plan, target) else {
                if committed {
                    abandoned.insert(target);
                }
                continue;
            };
            let reason = if pick.threat_added {
                "advance_with_reinforcements".to_owned()
            } else if pick.short_supply {
                "advance_despite_low_supply".to_owned()
            } else {
                "advance_on_target".to_owned()
            };
            for id in pick.ids {
                put(
                    plan.assignments,
                    id,
                    Assignment {
                        priority: P_SIEGE,
                        role: ROLE_SIEGE,
                        target,
                        muster: None,
                        destination: target,
                        avoid_hostile: false,
                        reason: reason.clone(),
                    },
                );
            }
        }
        abandoned
    }

    /// 围城进度、已经站在要塞上，或昨天的围城计划，都算已经承诺。
    fn siege_committed(&self, plan: &Plan, target: u32) -> bool {
        let underway = self
            .province_siege(target)
            .is_some_and(|siege| siege.besieger == plan.country);
        let present = plan.snaps.iter().any(|army| {
            army.province == target
                && army.morale_ready
                && !army.in_battle
                && !army.retreating
                && !army.exiled
                && army.men > 0
        });
        let planned = plan.snaps.iter().any(|army| {
            plan.old
                .get(&army.id)
                .is_some_and(|saved| saved.role == ROLE_SIEGE && saved.target == target)
        });
        underway || present || planned
    }

    /// 先按补给挑最少的军队。放不进上限时仍留下满足人数的一组，并在原因里说明。
    /// 来援战力已经超过围城军时，只再补一支；补不上就放弃。相等时不撤。
    fn choose_siege(&self, plan: &Plan, target: u32) -> Option<SiegePick> {
        if value_at(&plan.picture.hostile_power, target) > 0 {
            return None;
        }
        let required = self.siege_required_men(target)?;
        if required == 0 {
            return None;
        }
        let supply = self.province_supply_limit(target);
        let mut candidates = reachable(plan, P_SIEGE, target, &BTreeSet::new());
        candidates.sort_by_key(|army| {
            let (sticky, present, travel, men, id) = siege_key(army, plan.old, target);
            let bonus = self.artillery_bonus_at_siege(target, army.artillery);
            (
                sticky,
                present,
                Reverse(bonus),
                Reverse(army.siege_pips),
                travel,
                men,
                id,
            )
        });
        let (mut ids, short_supply) =
            if let Some(ids) = gather(&candidates, required, supply, false) {
                (ids, false)
            } else {
                (gather(&candidates, required, supply, true)?, true)
            };
        let threat = value_at(&plan.picture.incoming_power, target);
        let stack = ids
            .iter()
            .map(|id| snap(plan.snaps, *id).power)
            .fold(0, u64::saturating_add);
        let mut threat_added = false;
        if threat > stack {
            let mut extras: Vec<&OwnArmy> = candidates
                .iter()
                .copied()
                .filter(|army| !ids.contains(&army.id))
                .collect();
            extras.sort_by_key(|army| (army.travel[&target], army.id));
            let extra = extras
                .into_iter()
                .find(|army| stack.saturating_add(army.power) > threat)?;
            ids.push(extra.id);
            threat_added = true;
        }
        // An established screen can take a nearby battery without exceeding local supply.
        if let Some(supply) = supply.filter(|_| !short_supply) {
            let assigned = ids.iter().map(|id| snap(plan.snaps, *id));
            let (strength, guns, regiments) =
                assigned.fold((0_u64, 0_u32, 0_u32), |totals, army| {
                    (
                        totals.0 + army.artillery,
                        totals.1 + army.guns,
                        totals.2 + army.regiments,
                    )
                });
            let bonus = self.artillery_bonus_at_siege(target, strength);
            if let Some(extra) = candidates
                .iter()
                .filter(|army| {
                    !ids.contains(&army.id)
                        && army.guns > 0
                        && regiments + army.regiments <= supply
                        && (guns + army.guns) * 2 <= regiments + army.regiments
                        && self.artillery_bonus_at_siege(target, strength + army.artillery) > bonus
                })
                .min_by_key(|army| {
                    (
                        Reverse(self.artillery_bonus_at_siege(target, strength + army.artillery)),
                        army.travel[&target],
                        army.id,
                    )
                })
            {
                ids.push(extra.id);
            }
        }
        Some(SiegePick {
            ids,
            short_supply,
            threat_added,
        })
    }

    fn assign_assembly(&self, plan: &mut Plan, relieve: &BTreeSet<u32>, blocked: &BTreeSet<u32>) {
        let mut targets: Vec<u32> = plan
            .picture
            .hostile_power
            .iter()
            .filter(|&(&province, &power)| {
                power > 0
                    && !relieve.contains(&province)
                    && !plan.picture.battles.contains(&province)
            })
            .map(|(&province, _)| province)
            .collect();
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_ASSEMBLE);
        if targets.is_empty() {
            return;
        }
        // 敌军已经站着的本国省不能当集合点，否则先到的一军会单独接战。没有安全集合点就不出发。
        let musters: Vec<u32> = self
            .owned_provinces(plan.country)
            .into_iter()
            .filter(|&province| value_at(&plan.picture.hostile_power, province) == 0)
            .collect();
        // 到齐前的天数也要避开这些省。普通最短路会抄近路穿过敌军，先到的一军会单独接战。
        let safe = self.safe_assembly_days(plan.country, plan.snaps, blocked);
        for target in targets {
            let enemy = value_at(&plan.picture.hostile_power, target);
            let solo = {
                let candidates = reachable(plan, P_ASSEMBLE, target, &BTreeSet::new());
                if candidates.is_empty() {
                    None
                } else {
                    self.pick_solo(plan, target, &candidates, enemy)
                }
            };
            if let Some(id) = solo {
                put(
                    plan.assignments,
                    id,
                    Assignment {
                        priority: P_ASSEMBLE,
                        role: ROLE_ASSEMBLE,
                        target,
                        muster: None,
                        destination: target,
                        avoid_hostile: false,
                        reason: "hold_mustered_force".to_owned(),
                    },
                );
                continue;
            }
            let Some(group) = ({
                let candidates = reachable(plan, P_ASSEMBLE, target, &BTreeSet::new());
                self.pick_group(plan, target, &candidates, &musters, enemy, &safe)
            }) else {
                continue;
            };
            let reason = if group.destination == target {
                "advance_as_group".to_owned()
            } else {
                "muster_for_group_attack".to_owned()
            };
            // 全员到齐后目的地改成目标省，这时必须进入敌军所在省，不再绕开。
            let avoid_hostile = group.destination != target;
            for id in group.ids {
                put(
                    plan.assignments,
                    id,
                    Assignment {
                        priority: P_ASSEMBLE,
                        role: ROLE_ASSEMBLE,
                        target,
                        muster: Some(group.muster),
                        destination: group.destination,
                        avoid_hostile,
                        reason: reason.clone(),
                    },
                );
            }
        }
    }

    /// 每支还能出动的军队，到齐前不进入 `blocked` 的最短天数。起点本身仍算 0 天。
    fn safe_assembly_days(
        &self,
        country: &str,
        snaps: &[OwnArmy],
        blocked: &BTreeSet<u32>,
    ) -> BTreeMap<u32, BTreeMap<u32, u32>> {
        let (ids, routes): (Vec<_>, Vec<_>) = snaps
            .iter()
            .filter(|army| army.morale_ready && !army.locked() && army.men > 0)
            .filter_map(|army| {
                let unit = self.military.armies.get(&army.id)?;
                let speed = unit.march_speed(&self.military_rules);
                Some((army.id, (self.command_route_start(unit).ok()?, speed)))
            })
            .unzip();
        ids.into_iter()
            .zip(self.land_travel_batch(country, &routes, blocked))
            .collect()
    }

    fn pick_solo(
        &self,
        plan: &Plan,
        target: u32,
        candidates: &[&OwnArmy],
        enemy: u64,
    ) -> Option<u32> {
        let mut solos: Vec<&OwnArmy> = candidates
            .iter()
            .copied()
            .filter(|army| {
                army.power > enemy
                    && self.retreat_allows(plan.country, target, army.men, plan.picture)
            })
            .collect();
        solos.sort_by_key(|army| {
            let sticky = u8::from(!plan.old.get(&army.id).is_some_and(|saved| {
                saved.role == ROLE_ASSEMBLE && saved.target == target && saved.muster.is_none()
            }));
            (sticky, army.travel[&target], army.id)
        });
        solos.first().map(|army| army.id)
    }

    fn pick_group(
        &self,
        plan: &Plan,
        target: u32,
        candidates: &[&OwnArmy],
        musters: &[u32],
        enemy: u64,
        safe: &BTreeMap<u32, BTreeMap<u32, u32>>,
    ) -> Option<GroupPick> {
        let mut selected: Option<GroupAt> = None;
        if let Some(muster) = common_muster(candidates, plan.old, target)
            && musters.contains(&muster)
            && let Some(group) = self.group_at(plan, target, muster, candidates, enemy, safe)
        {
            selected = Some(group);
        }
        if selected.is_none() {
            for &muster in musters {
                let Some(group) = self.group_at(plan, target, muster, candidates, enemy, safe)
                else {
                    continue;
                };
                let better = selected.as_ref().is_none_or(|current| {
                    (group.max_days, group.muster) < (current.max_days, current.muster)
                });
                if better {
                    selected = Some(group);
                }
            }
        }
        let group = selected?;
        let destination = self.group_destination(plan, target, group.muster, &group.ids, group.men);
        Some(GroupPick {
            muster: group.muster,
            destination,
            ids: group.ids,
        })
    }

    fn group_at(
        &self,
        plan: &Plan,
        target: u32,
        muster: u32,
        candidates: &[&OwnArmy],
        enemy: u64,
        safe: &BTreeMap<u32, BTreeMap<u32, u32>>,
    ) -> Option<GroupAt> {
        let days_of = |army: &OwnArmy| safe_days(safe, army.id, muster);
        let mut pool: Vec<&OwnArmy> = candidates
            .iter()
            .copied()
            .filter(|army| days_of(army).is_some())
            .collect();
        pool.sort_by_key(|army| {
            let sticky = u8::from(!plan.old.get(&army.id).is_some_and(|saved| {
                saved.role == ROLE_ASSEMBLE
                    && saved.target == target
                    && saved.muster == Some(muster)
            }));
            (sticky, days_of(army).unwrap_or(u32::MAX), army.id)
        });
        let mut ids = Vec::new();
        let mut power = present_battle_power(plan.snaps, target);
        let mut men = 0_u64;
        let mut max_days = 0_u32;
        for army in pool {
            let ready = power > enemy
                && !ids.is_empty()
                && self.retreat_allows(plan.country, target, men, plan.picture);
            if ready {
                break;
            }
            ids.push(army.id);
            power = power.saturating_add(army.power);
            men = men.saturating_add(army.men);
            max_days = max_days.max(days_of(army).unwrap_or(u32::MAX));
        }
        if power > enemy && self.retreat_allows(plan.country, target, men, plan.picture) {
            Some(GroupAt {
                muster,
                max_days,
                ids,
                men,
            })
        } else {
            None
        }
    }

    /// 全员还没在集合省停稳时，目的地保持集合省。已经一起出发后不再拉回去。
    fn group_destination(
        &self,
        plan: &Plan,
        target: u32,
        muster: u32,
        ids: &[u32],
        men: u64,
    ) -> u32 {
        let ready = ids.iter().all(|id| {
            let army = snap(plan.snaps, *id);
            !army.moving && !army.in_battle && army.province == muster
        });
        let en_route = ids.iter().all(|id| {
            let army = snap(plan.snaps, *id);
            army.province == target || (army.moving && army.dest == Some(target))
        });
        if (ready || en_route) && self.retreat_allows(plan.country, target, men, plan.picture) {
            target
        } else {
            muster
        }
    }

    fn owned_provinces(&self, country: &str) -> Vec<u32> {
        self.owned_land
            .get(country)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| self.can_enter(country, id))
            .collect()
    }

    /// 从拟定目标看相邻土地。能进入，且敌军人数不触发退路封锁，才可以进攻。
    fn retreat_allows(
        &self,
        country: &str,
        target: u32,
        our_men: u64,
        picture: &WarPicture,
    ) -> bool {
        self.land_neighbors(target).is_some_and(|neighbors| {
            neighbors.keys().any(|&next| {
                next != target
                    && self.can_enter(country, next)
                    && !enemy_strength_blocks_retreat(our_men, value_at(&picture.hostile_men, next))
            })
        })
    }

    fn assign_occupation(&self, plan: &mut Plan, enemy_land: &BTreeSet<u32>) {
        let mut targets: Vec<u32> = enemy_land
            .iter()
            .copied()
            .filter(|&id| self.can_occupy(plan.country, id, plan.picture))
            .collect();
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_OCCUPY);
        for target in targets {
            let chosen = {
                let mut candidates: Vec<&OwnArmy> =
                    reachable(plan, P_OCCUPY, target, &BTreeSet::new())
                        .into_iter()
                        .filter(|army| army.men >= u64::from(REGIMENT_STRENGTH))
                        .collect();
                candidates.sort_by_key(|army| {
                    let present = u8::from(army.province != target);
                    let sticky = u8::from(!has_plan(plan.old, army.id, ROLE_OCCUPY, target));
                    (present, sticky, army.travel[&target], army.id)
                });
                candidates.first().map(|army| army.id)
            };
            if let Some(id) = chosen {
                put(
                    plan.assignments,
                    id,
                    Assignment {
                        priority: P_OCCUPY,
                        role: ROLE_OCCUPY,
                        target,
                        muster: None,
                        destination: target,
                        avoid_hostile: false,
                        reason: "hold_siege".to_owned(),
                    },
                );
            }
        }
    }

    fn can_occupy(&self, country: &str, province: u32, picture: &WarPicture) -> bool {
        if self.province_fort_level(province) > 0 || value_at(&picture.hostile_men, province) > 0 {
            return false;
        }
        self.provinces[&province].controller.as_deref() != Some(country)
    }

    fn assign_recovery(&self, plan: &mut Plan) {
        for army in plan.snaps {
            if army.locked() || army.morale_ready || plan.assignments.contains_key(&army.id) {
                continue;
            }
            let saved = plan
                .old
                .get(&army.id)
                .filter(|saved| saved.role == ROLE_RECOVER)
                .map(|saved| saved.target)
                .filter(|&province| {
                    self.is_safe_home(plan.country, province) && army.travel.contains_key(&province)
                });
            let Some(destination) = saved.or_else(|| self.nearest_home(plan.country, &army.travel))
            else {
                continue;
            };
            put(
                plan.assignments,
                army.id,
                Assignment {
                    priority: P_RECOVER,
                    role: ROLE_RECOVER,
                    target: destination,
                    muster: None,
                    destination,
                    avoid_hostile: false,
                    reason: "move_to_siege".to_owned(),
                },
            );
        }
    }

    /// 没有任务、却正走向打不赢或打平的省份，围城已经放弃，或定额之外仍停在围城、占领目标上时，改回本国控制的省份。
    fn assign_withdrawal(&self, plan: &mut Plan, abandoned: &BTreeSet<u32>) {
        let crowded_siege: BTreeSet<u32> = plan
            .assignments
            .values()
            .filter(|task| task.role == ROLE_SIEGE)
            .map(|task| task.target)
            .collect();
        let crowded_occupy: BTreeSet<u32> = plan
            .assignments
            .values()
            .filter(|task| task.role == ROLE_OCCUPY)
            .map(|task| task.target)
            .collect();
        for army in plan.snaps {
            if army.locked() || !army.morale_ready || plan.assignments.contains_key(&army.id) {
                continue;
            }
            let heading = if army.moving {
                army.dest
            } else {
                Some(army.province)
            };
            let Some(province) = heading else {
                continue;
            };
            // 持平不算超过。已经在走的单军不能继续进入。
            let into_lost =
                army.moving && value_at(&plan.picture.hostile_power, province) >= army.power;
            let leave_siege = abandoned.contains(&province);
            let spare_siege = crowded_siege.contains(&province);
            let spare_occupy = crowded_occupy.contains(&province);
            if !into_lost && !leave_siege && !spare_siege && !spare_occupy {
                continue;
            }
            let home = if army.travel.contains_key(&army.province)
                && self.is_safe_home(plan.country, army.province)
            {
                Some(army.province)
            } else {
                self.nearest_home(plan.country, &army.travel)
            };
            let Some(home) = home else {
                continue;
            };
            if !army.moving && home == army.province {
                continue;
            }
            let reason = if spare_siege {
                format!("spare army from siege province {province}")
            } else if spare_occupy {
                format!("spare army from occupied province {province}")
            } else if leave_siege {
                format!("leave siege province {province}")
            } else {
                format!("stay near province {province}")
            };
            put(
                plan.assignments,
                army.id,
                Assignment {
                    priority: P_RECOVER,
                    role: ROLE_RECOVER,
                    target: home,
                    muster: None,
                    destination: home,
                    avoid_hostile: false,
                    reason,
                },
            );
        }
    }

    fn nearest_home(&self, country: &str, travel: &BTreeMap<u32, u32>) -> Option<u32> {
        let mut best: Option<(u32, u32)> = None;
        for (&province, &days) in travel {
            if !self.is_safe_home(country, province) {
                continue;
            }
            let candidate = (days, province);
            if best.is_none_or(|current| candidate < current) {
                best = Some(candidate);
            }
        }
        best.map(|(_, province)| province)
    }

    fn is_safe_home(&self, country: &str, province: u32) -> bool {
        self.province(province).is_some_and(|state| {
            state.owner.as_deref() == Some(country) && state.controller.as_deref() == Some(country)
        })
    }

    fn apply_orders(
        &mut self,
        country: &str,
        date: GameDate,
        snaps: &[OwnArmy],
        assignments: &BTreeMap<u32, Assignment>,
        blocked: &BTreeSet<u32>,
    ) -> Vec<ArmyChoice> {
        let mut choices = Vec::new();
        for army in snaps {
            if army.locked() {
                self.military.war_plans.remove(&army.id);
                let reason = if army.in_battle {
                    "army is in battle"
                } else if army.retreating {
                    "army is retreating"
                } else if army.exiled {
                    "army is exiled"
                } else {
                    "army is locked"
                };
                choices.push(stay(army.id, reason));
                continue;
            }
            let Some(task) = assignments.get(&army.id) else {
                self.military.war_plans.remove(&army.id);
                let reason = if army.morale_ready {
                    "no_legal_target"
                } else {
                    "recover_morale"
                };
                choices.push(stay(army.id, reason));
                continue;
            };
            let choice = self.issue_order(country, army, task, date, blocked);
            self.store_plan(army.id, task, date);
            choices.push(choice);
        }
        choices
    }

    fn issue_order(
        &mut self,
        country: &str,
        army: &OwnArmy,
        task: &Assignment,
        date: GameDate,
        blocked: &BTreeSet<u32>,
    ) -> ArmyChoice {
        let same = if army.moving {
            army.dest == Some(task.destination)
        } else {
            army.province == task.destination
        };
        // 目的地没变、且剩下的路段不再进入敌军省时，不重复下令。
        // 已经在走的当前路段会保留；只重算后面的路。
        let crosses = task.avoid_hostile && self.remaining_legs_enter(army.id, blocked);
        if same && !crosses {
            return task_choice(army.id, "stay", task);
        }
        if !task.avoid_hostile {
            return match self.execute(
                Command::MoveArmy {
                    country: country.to_owned(),
                    army_id: army.id,
                    destination: task.destination,
                },
                date,
            ) {
                Ok(_) => task_choice(army.id, "move", task),
                Err(error) => ArmyChoice {
                    id: army.id,
                    action: "failed".to_owned(),
                    destination: Some(task.destination),
                    rank: Some(task.priority),
                    role: Some(task.role.to_owned()),
                    reason: error.error_code().to_owned(),
                },
            };
        }
        let moved = self.move_army_avoiding(country, army.id, task.destination, date, blocked);
        match moved {
            Ok(()) => task_choice(army.id, "move", task),
            Err(error) => ArmyChoice {
                id: army.id,
                action: "failed".to_owned(),
                destination: Some(task.destination),
                rank: Some(task.priority),
                role: Some(task.role.to_owned()),
                reason: error.error_code().to_owned(),
            },
        }
    }

    /// 从当前路段起，是否还会进入已经有敌军的省。
    fn remaining_legs_enter(&self, id: u32, blocked: &BTreeSet<u32>) -> bool {
        self.military.armies.get(&id).is_some_and(|army| {
            army.movement.as_ref().is_some_and(|movement| {
                movement.legs()[movement.leg_index()..]
                    .iter()
                    .any(|leg| blocked.contains(&leg.to))
            })
        })
    }

    fn store_plan(&mut self, id: u32, task: &Assignment, date: GameDate) {
        let unchanged = self.military.war_plans.get(&id).is_some_and(|saved| {
            saved.role == task.role && saved.target == task.target && saved.muster == task.muster
        });
        if unchanged {
            return;
        }
        self.military.war_plans.insert(
            id,
            ArmyPlan {
                role: task.role.to_owned(),
                target: task.target,
                muster: task.muster,
                since: date,
            },
        );
    }
}

/// 训练度和伤害修正在仓库里还没有，因子保持 1，不乘进战力。
/// 士气多项式是 `6.233 + 2.057*(M-4) + 0.082*(M-4)^2`，千分定点，负值当作 0。
fn morale_factor_milli(morale_milli: u32) -> u64 {
    let delta = i64::from(morale_milli) - MORALE_ORIGIN_MILLI;
    let linear = MORALE_POW1_MILLI * delta / 1_000;
    let square = MORALE_POW2_MILLI * delta * delta / 1_000_000;
    let factor = MORALE_POW0_MILLI + linear + square;
    if factor > 0 {
        u64::try_from(factor).unwrap_or(0)
    } else {
        0
    }
}

/// `COMBAT_PIP_IMPORTANCE` 连乘。指数 0 是 1000，指数 1 截成 1045。
fn pip_factor_milli(exponent: u32) -> u64 {
    let mut factor: u128 = 1_000;
    for _ in 0..exponent {
        factor = factor * PIP_IMPORTANCE_NUM / PIP_IMPORTANCE_DEN;
    }
    u64::try_from(factor).unwrap_or(u64::MAX)
}

fn regiment_power(men: u32, morale_milli: u32, pips: &UnitPips) -> u64 {
    let exponent = FIRE_PIP_MULT * (pips.offensive_fire + pips.defensive_fire)
        + SHOCK_PIP_MULT * (pips.offensive_shock + pips.defensive_shock)
        + MORALE_PIP_MULT * (pips.offensive_morale + pips.defensive_morale);
    let mut power = u128::from(men);
    power = power * u128::from(morale_factor_milli(morale_milli)) / 1_000;
    power = power * u128::from(pip_factor_milli(exponent)) / 1_000;
    u64::try_from(power).unwrap_or(u64::MAX)
}

fn zero_pips() -> UnitPips {
    UnitPips {
        offensive_fire: 0,
        defensive_fire: 0,
        offensive_shock: 0,
        defensive_shock: 0,
        offensive_morale: 0,
        defensive_morale: 0,
        maneuver: 0,
    }
}

fn skip_recruit(reason: &str) -> RecruitChoice {
    RecruitChoice {
        action: "skip".to_owned(),
        province: None,
        reason: reason.to_owned(),
    }
}

fn stay(id: u32, reason: &str) -> ArmyChoice {
    ArmyChoice {
        id,
        action: "stay".to_owned(),
        destination: None,
        rank: None,
        role: None,
        reason: reason.to_owned(),
    }
}

fn task_choice(id: u32, action: &str, task: &Assignment) -> ArmyChoice {
    ArmyChoice {
        id,
        action: action.to_owned(),
        destination: Some(task.destination),
        rank: Some(task.priority),
        role: Some(task.role.to_owned()),
        reason: task.reason.clone(),
    }
}

fn value_at(map: &BTreeMap<u32, u64>, province: u32) -> u64 {
    map.get(&province).copied().unwrap_or(0)
}

fn standing_hostiles(picture: &WarPicture) -> BTreeSet<u32> {
    picture
        .hostile_power
        .iter()
        .filter(|&(_, &power)| power > 0)
        .map(|(&province, _)| province)
        .collect()
}

fn safe_days(safe: &BTreeMap<u32, BTreeMap<u32, u32>>, id: u32, province: u32) -> Option<u32> {
    safe.get(&id).and_then(|days| days.get(&province).copied())
}

fn present_battle_power(snaps: &[OwnArmy], province: u32) -> u64 {
    snaps
        .iter()
        .filter(|army| army.province == province && army.in_battle && army.men > 0)
        .map(|army| army.power)
        .sum()
}

fn side_power(ids: &[u32], powers: &BTreeMap<u32, u64>) -> u64 {
    ids.iter()
        .map(|id| powers.get(id).copied().unwrap_or(0))
        .sum()
}

fn snap(snaps: &[OwnArmy], id: u32) -> &OwnArmy {
    snaps
        .iter()
        .find(|army| army.id == id)
        .expect("assigned army must be in the planning inputs")
}

fn has_plan(old: &BTreeMap<u32, ArmyPlan>, id: u32, role: &str, target: u32) -> bool {
    old.get(&id)
        .is_some_and(|saved| saved.role == role && saved.target == target)
}

fn order_targets(
    targets: &mut [u32],
    snaps: &[OwnArmy],
    old: &BTreeMap<u32, ArmyPlan>,
    role: &str,
) {
    targets.sort_by_key(|target| {
        let sticky = snaps
            .iter()
            .any(|army| has_plan(old, army.id, role, *target));
        (u8::from(!sticky), *target)
    });
}

fn reachable<'a>(
    plan: &'a Plan,
    priority: u8,
    target: u32,
    reserved: &BTreeSet<u32>,
) -> Vec<&'a OwnArmy> {
    plan.snaps
        .iter()
        .filter(|army| {
            army.morale_ready
                && !army.locked()
                && army.men > 0
                && army.travel.contains_key(&target)
                && !reserved.contains(&army.id)
                && plan
                    .assignments
                    .get(&army.id)
                    .is_none_or(|task| task.priority > priority)
        })
        .collect()
}

fn sort_by_travel(
    candidates: &mut [&OwnArmy],
    old: &BTreeMap<u32, ArmyPlan>,
    role: &str,
    target: u32,
) {
    candidates.sort_by_key(|army| {
        let sticky = u8::from(!has_plan(old, army.id, role, target));
        (sticky, army.travel[&target], army.id)
    });
}

fn siege_key(
    army: &OwnArmy,
    old: &BTreeMap<u32, ArmyPlan>,
    target: u32,
) -> (u8, u8, u32, Reverse<u64>, u32) {
    let sticky = u8::from(!has_plan(old, army.id, ROLE_SIEGE, target));
    let present = u8::from(army.province != target);
    (
        sticky,
        present,
        army.travel[&target],
        Reverse(army.men),
        army.id,
    )
}

fn gather(
    candidates: &[&OwnArmy],
    required: u64,
    supply: Option<u32>,
    ignore_supply: bool,
) -> Option<Vec<u32>> {
    let mut ids = Vec::new();
    let mut men = 0_u64;
    let mut regiments = 0_u32;
    for army in candidates {
        if men >= required {
            break;
        }
        let next = regiments.saturating_add(army.regiments);
        if !ignore_supply && supply.is_some_and(|limit| next > limit) {
            continue;
        }
        ids.push(army.id);
        men = men.saturating_add(army.men);
        regiments = next;
    }
    (men >= required).then_some(ids)
}

/// 已经超过敌方就不再加人。加完仍然不超过时一个人都不派。
fn pick_until(candidates: &[&OwnArmy], base: u64, enemy: u64) -> Vec<u32> {
    if base > enemy {
        return Vec::new();
    }
    let mut total = base;
    let mut chosen = Vec::new();
    for army in candidates {
        if total > enemy {
            break;
        }
        chosen.push(army.id);
        total = total.saturating_add(army.power);
    }
    if total > enemy { chosen } else { Vec::new() }
}

fn put(assignments: &mut BTreeMap<u32, Assignment>, id: u32, task: Assignment) {
    if assignments
        .get(&id)
        .is_some_and(|current| current.priority <= task.priority)
    {
        return;
    }
    assignments.insert(id, task);
}

fn common_muster(
    candidates: &[&OwnArmy],
    old: &BTreeMap<u32, ArmyPlan>,
    target: u32,
) -> Option<u32> {
    let mut found: Option<u32> = None;
    for army in candidates {
        let Some(saved) = old.get(&army.id) else {
            continue;
        };
        if saved.role != ROLE_ASSEMBLE || saved.target != target {
            continue;
        }
        let Some(muster) = saved.muster else {
            continue;
        };
        match found {
            Some(current) if current != muster => return None,
            Some(_) => {}
            None => found = Some(muster),
        }
    }
    found
}

struct Plan<'a> {
    country: &'a str,
    snaps: &'a [OwnArmy],
    old: &'a BTreeMap<u32, ArmyPlan>,
    picture: &'a WarPicture,
    assignments: &'a mut BTreeMap<u32, Assignment>,
}

struct OwnArmy {
    id: u32,
    province: u32,
    dest: Option<u32>,
    power: u64,
    men: u64,
    artillery: u64,
    guns: u32,
    siege_pips: u8,
    regiments: u32,
    moving: bool,
    in_battle: bool,
    retreating: bool,
    exiled: bool,
    zero: bool,
    morale_ready: bool,
    travel: BTreeMap<u32, u32>,
}

impl OwnArmy {
    fn locked(&self) -> bool {
        self.in_battle || self.retreating || self.exiled || self.zero
    }
}

struct Assignment {
    priority: u8,
    role: &'static str,
    target: u32,
    muster: Option<u32>,
    destination: u32,
    /// 集结还没到齐时，去集合点的路不能进入已经有敌军的省。
    avoid_hostile: bool,
    reason: String,
}

struct WarPicture {
    hostile_power: BTreeMap<u32, u64>,
    hostile_men: BTreeMap<u32, u64>,
    incoming_power: BTreeMap<u32, u64>,
    player_power: BTreeMap<u32, u64>,
    battles: BTreeSet<u32>,
}

struct SiegePick {
    ids: Vec<u32>,
    short_supply: bool,
    threat_added: bool,
}

struct GroupAt {
    muster: u32,
    max_days: u32,
    ids: Vec<u32>,
    men: u64,
}

struct GroupPick {
    muster: u32,
    destination: u32,
    ids: Vec<u32>,
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, time::Duration};

    use crate::{
        Army, CombatRules, Country, Development, GameDate, GameSpeed, LandConnection,
        ManpowerRules, MilitaryRules, Money, Province, ProvinceKind, Regiment, SavedGame,
        Simulation, UnitKind, military::ArmyPlan,
    };

    use super::World;

    fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn province(owner: &str) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.to_owned());
        province.controller = Some(owner.to_owned());
        province.development = Development {
            tax: Some(3),
            production: Some(3),
            manpower: Some(3),
        };
        province
    }

    fn rules(forcelimit: bool, maintenance: bool) -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 60,
            cavalry_days: 90,
            infantry_speed: Money::from(1),
            cavalry_speed: Money::from(1),
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::from(1),
            recruitment_full_refund_progress: Money::new(1, 1),
            land_maintenance_factor: if maintenance {
                Money::from(100)
            } else {
                Money::ZERO
            },
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 6,
            base_land_forcelimit: Money::ZERO,
            development_land_forcelimit: if forcelimit { Money::ONE } else { Money::ZERO },
            land_forcelimit_extra_cost_factor: Money::from(2),
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 20_000,
                per_development: 0,
                recovery_months: 10,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        }
    }

    fn link(from: u32, to: u32, distance: u32) -> LandConnection {
        LandConnection { from, to, distance }
    }

    fn sample(maintenance: bool, links: Vec<LandConnection>) -> World {
        let mut world = World::new(
            [
                Country::new("AAA"),
                Country::new("BBB"),
                Country::new("CCC"),
            ],
            BTreeMap::from([
                (1, province("AAA")),
                (2, province("BBB")),
                (3, province("CCC")),
            ]),
            [1, 2, 3],
            Vec::<crate::BuildingDefinition>::new(),
            rules(true, maintenance),
            links,
        )
        .unwrap();
        for tag in ["AAA", "BBB", "CCC"] {
            world
                .countries
                .get_mut(tag)
                .unwrap()
                .finances
                .refund(Money::from(1_000));
        }
        world
    }

    fn station(world: &mut World, id: u32, country: &str, province: u32, regiments: usize) {
        world.military.armies.insert(
            id,
            Army {
                id,
                country: country.to_owned(),
                province,
                regiments: (0..regiments)
                    .map(|_| Regiment::fresh(UnitKind::Infantry, 1_000))
                    .collect(),
                movement: None,
                battle_id: None,
                retreating: false,
                retreat_shattered: Some(false),
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general: None,
            },
        );
        world.military.next_army_id = world.military.next_army_id.max(id + 1);
    }

    fn advance(world: &mut World, days: u32, speed: GameSpeed) -> Simulation {
        let mut simulation = Simulation::new(date());
        simulation.set_paused(false);
        simulation.set_speed(speed);
        let elapsed = speed.day_interval() * days;
        assert_eq!(simulation.advance_for(world, elapsed, Some("AAA")), days);
        simulation
    }

    #[test]
    fn neighbor_orders_its_own_army_and_leaves_the_player_alone() {
        let mut world = sample(false, vec![link(1, 2, 10), link(2, 3, 1), link(3, 1, 30)]);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 1);
        station(&mut world, 2, "BBB", 2, 2);
        station(&mut world, 3, "CCC", 3, 1);
        advance(&mut world, 1, GameSpeed::Two);

        assert!(world.armies()[&1].movement.is_none());
        assert!(world.armies()[&3].movement.is_none());
        let movement = world.armies()[&2].movement.as_ref().unwrap();
        assert_eq!(movement.destination(), 1);
        assert!(
            movement
                .legs()
                .iter()
                .all(|leg| leg.from != 3 && leg.to != 3)
        );
        let ongoing = world.armies()[&2].movement.clone();
        advance(&mut world, 2, GameSpeed::Two);
        assert_eq!(world.armies()[&2].province, 2);
        assert_eq!(world.armies()[&2].movement, ongoing);
    }

    #[test]
    fn closed_neutral_border_is_not_crossed_and_weak_or_tired_armies_stay() {
        let mut blocked = sample(false, vec![link(2, 3, 1), link(3, 1, 1)]);
        blocked.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut blocked, 1, "AAA", 1, 1);
        station(&mut blocked, 2, "BBB", 2, 2);
        advance(&mut blocked, 1, GameSpeed::Two);
        assert!(blocked.armies()[&2].movement.is_none());
        assert_eq!(blocked.armies()[&2].province, 2);

        let mut weaker = sample(false, vec![link(1, 2, 1)]);
        weaker.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut weaker, 1, "AAA", 1, 3);
        station(&mut weaker, 2, "BBB", 2, 1);
        advance(&mut weaker, 1, GameSpeed::Two);
        assert!(weaker.armies()[&2].movement.is_none());

        let mut tired = sample(false, vec![link(1, 2, 1)]);
        tired.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut tired, 1, "AAA", 1, 1);
        station(&mut tired, 2, "BBB", 2, 2);
        tired.military.armies.get_mut(&2).unwrap().regiments[0].morale = 100;
        tired.military.armies.get_mut(&2).unwrap().retreating = true;
        tired.military.armies.get_mut(&2).unwrap().retreat_shattered = Some(true);
        advance(&mut tired, 1, GameSpeed::Two);
        assert!(tired.armies()[&2].movement.is_none());
        assert!(tired.armies()[&2].is_retreating());
    }

    #[test]
    fn low_morale_does_not_reenter_the_enemy_province() {
        let mut world = sample(false, vec![link(1, 2, 1)]);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 1, 2);
        for regiment in &mut world.military.armies.get_mut(&2).unwrap().regiments {
            regiment.morale = 100;
        }
        advance(&mut world, 1, GameSpeed::Two);
        let movement = world.armies()[&2].movement.as_ref().unwrap();
        assert_eq!(movement.destination(), 2);
        assert!(
            movement
                .legs()
                .iter()
                .all(|leg| leg.to != 1 || leg.from == 1)
        );
    }

    #[test]
    fn recruitment_uses_the_same_limits_and_is_not_repeated() {
        let mut world = sample(false, vec![link(1, 2, 1)]);
        world.declare_war("AAA", "BBB", date()).unwrap();
        let before = world.country("BBB").unwrap().finances.treasury();
        let simulation = advance(&mut world, 1, GameSpeed::Two);
        assert_eq!(world.recruitment_queue(2).len(), 1);
        assert_eq!(world.recruitment_queue(2)[0].country, "BBB");
        assert_eq!(
            world.country("BBB").unwrap().finances.treasury(),
            before - Money::from(10)
        );
        let spent = world.country("BBB").unwrap().finances.treasury();
        world.direct_war_ai(Some("AAA"), simulation.clock().date());
        assert_eq!(world.recruitment_queue(2).len(), 1);
        assert_eq!(world.country("BBB").unwrap().finances.treasury(), spent);

        let mut paused = Simulation::new(simulation.clock().date());
        paused.set_speed(GameSpeed::Five);
        assert_eq!(
            paused.advance_for(&mut world, Duration::from_secs(3), Some("AAA")),
            0
        );
        assert_eq!(world.country("BBB").unwrap().finances.treasury(), spent);

        let mut broke = sample(false, vec![]);
        broke.declare_war("AAA", "BBB", date()).unwrap();
        broke.countries.get_mut("BBB").unwrap().finances = Default::default();
        advance(&mut broke, 1, GameSpeed::Two);
        assert!(broke.recruitment_queue(2).is_empty());
        assert_eq!(
            broke.country("BBB").unwrap().finances.treasury(),
            Money::ZERO
        );

        let mut no_men = sample(false, vec![]);
        no_men.declare_war("AAA", "BBB", date()).unwrap();
        no_men
            .countries
            .get_mut("BBB")
            .unwrap()
            .manpower
            .as_mut()
            .unwrap()
            .available = 0;
        let rich = no_men.country("BBB").unwrap().finances.treasury();
        advance(&mut no_men, 1, GameSpeed::Two);
        assert!(no_men.recruitment_queue(2).is_empty());
        assert_eq!(no_men.country("BBB").unwrap().finances.treasury(), rich);

        let mut over_budget = sample(true, vec![]);
        over_budget.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut over_budget, 2, "BBB", 2, 1);
        let rich = over_budget.country("BBB").unwrap().finances.treasury();
        advance(&mut over_budget, 1, GameSpeed::Two);
        assert!(over_budget.recruitment_queue(2).is_empty());
        assert_eq!(
            over_budget.country("BBB").unwrap().finances.treasury(),
            rich
        );
    }

    #[test]
    fn speed_and_save_do_not_repeat_the_day() {
        let links = vec![link(1, 2, 10)];
        let mut slow = sample(false, links.clone());
        slow.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut slow, 2, "BBB", 2, 2);
        advance(&mut slow, 1, GameSpeed::Two);

        let mut fast = sample(false, links);
        fast.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut fast, 2, "BBB", 2, 2);
        advance(&mut fast, 1, GameSpeed::Five);

        assert_eq!(
            slow.country("BBB").unwrap().finances.treasury(),
            fast.country("BBB").unwrap().finances.treasury()
        );
        assert_eq!(slow.armies()[&2].movement, fast.armies()[&2].movement);
        assert_eq!(
            slow.recruitment_queue(2).len(),
            fast.recruitment_queue(2).len()
        );

        let saved = SavedGame::capture(
            &slow,
            &Simulation::new(date().checked_add_days(1).unwrap()),
            "AAA",
        );
        let restored = saved.restore(&slow).unwrap();
        assert_eq!(
            restored.world.country("BBB").unwrap().finances.treasury(),
            slow.country("BBB").unwrap().finances.treasury()
        );
        assert_eq!(
            restored.world.armies()[&2].movement,
            slow.armies()[&2].movement
        );
        assert_eq!(restored.world.recruitment_queue(2).len(), 1);
    }

    #[test]
    fn wartime_ai_reports_secondary_peace_choice_in_multilateral_war() {
        let mut world = sample(false, vec![link(1, 2, 1), link(2, 3, 1)]);
        world.diplomacy.add_alliance("BBB", "CCC");
        world.declare_war("AAA", "BBB", date()).unwrap();
        assert!(world.war_between("AAA", "CCC").is_some());
        world.provinces.get_mut(&1).unwrap().controller = Some("CCC".to_owned());
        let decisions = world.direct_war_ai(Some("CCC"), date());
        let aaa = decisions
            .iter()
            .find(|decision| decision.country == "AAA")
            .unwrap();
        assert!(
            aaa.diplomacy
                .iter()
                .all(|choice| choice.action == "separate_peace")
        );
        assert!(aaa.diplomacy.iter().any(|choice| choice.target == "CCC"));
    }

    #[test]
    fn favorable_cession_and_losing_white_peace_follow_the_shared_rule() {
        let mut winning = sample(false, vec![link(1, 2, 1)]);
        winning.declare_war("AAA", "BBB", date()).unwrap();
        let aaa = winning.provinces.get_mut(&1).unwrap();
        aaa.controller = Some("BBB".to_owned());
        advance(&mut winning, 1, GameSpeed::Two);
        assert!(!winning.at_war("AAA", "BBB"));
        assert_eq!(winning.province(1).unwrap().owner.as_deref(), Some("BBB"));
        assert!(winning.recruitment_queue(2).is_empty());

        let mut losing = sample(false, vec![link(1, 2, 1)]);
        losing.declare_war("AAA", "BBB", date()).unwrap();
        losing.provinces.get_mut(&2).unwrap().controller = Some("AAA".to_owned());
        station(&mut losing, 2, "BBB", 2, 2);
        advance(&mut losing, 1, GameSpeed::Two);
        assert!(!losing.at_war("AAA", "BBB"));
        assert_eq!(losing.province(2).unwrap().owner.as_deref(), Some("BBB"));
        assert_eq!(
            losing.province(2).unwrap().controller.as_deref(),
            Some("BBB")
        );
    }

    #[test]
    fn cession_invalidates_affected_recruitment_budgets_and_passage() {
        let mut world = sample(false, vec![link(1, 2, 1)]);
        world.declare_war("AAA", "BBB", date()).unwrap();
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
        let routes = [(1.into(), Money::ONE); 4];
        assert!(world.land_travel_batch("AAA", &routes, &Default::default())[0].contains_key(&2));
        let mut budgets: BTreeMap<_, _> = world
            .recruit_budgets(["AAA", "BBB", "CCC"])
            .into_iter()
            .collect();
        let original_limit = budgets["BBB"].limit;
        world.change_log.mark(crate::DirtyDomains::CLOCK);
        world
            .execute_ai_peace(
                crate::Command::MakePeace {
                    proposer: "BBB".into(),
                    target: "AAA".into(),
                    provinces: vec![1],
                },
                date(),
                None,
                &mut budgets,
            )
            .unwrap();
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("BBB"));
        assert_eq!(
            budgets.keys().map(String::as_str).collect::<Vec<_>>(),
            ["CCC"]
        );
        assert!(world.recruit_budgets(["BBB"])[0].1.limit > original_limit);
        assert!(!world.land_travel_batch("AAA", &routes, &Default::default())[0].contains_key(&2));
        assert!(
            world
                .change_log()
                .domains
                .contains(crate::DirtyDomains::CLOCK)
        );
        assert!(world.change_log().provinces.contains(&1));
    }

    #[test]
    fn cession_recalculates_tax_collected_by_a_third_country_in_the_new_capital() {
        let mut world = build(
            &[(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "AAA")],
            vec![link(1, 2, 1)],
        );
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        world.declare_war("AAA", "BBB", date()).unwrap();
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
        world.provinces.get_mut(&4).unwrap().controller = Some("CCC".into());
        let mut budgets: BTreeMap<_, _> = world
            .recruit_budgets(["AAA", "BBB", "CCC"])
            .into_iter()
            .collect();
        let previous_tax = budgets["CCC"].monthly_tax;
        world
            .execute_ai_peace(
                crate::Command::MakePeace {
                    proposer: "BBB".into(),
                    target: "AAA".into(),
                    provinces: vec![1],
                },
                date(),
                None,
                &mut budgets,
            )
            .unwrap();
        assert_eq!(world.countries["AAA"].capital, Some(4));
        assert!(!budgets.contains_key("CCC"));
        let budget = world.recruit_budgets(["CCC"])[0].1;
        assert!(budget.monthly_tax > previous_tax);
        assert_eq!(
            budget.monthly_tax,
            world.country_monthly_budget("CCC").unwrap().tax
        );
    }

    #[test]
    fn parallel_paths_keep_simulation_decisions_events_and_saved_world_identical() {
        let starting = GameDate::new(1444, 11, 29).unwrap();
        let mut base = build(
            &[(1, "AAA"), (2, "BBB"), (3, "BBB"), (4, "BBB"), (5, "BBB")],
            vec![link(1, 2, 1), link(2, 3, 2), link(3, 4, 3), link(4, 5, 4)],
        );
        base.declare_war("AAA", "BBB", starting).unwrap();
        station(&mut base, 1, "AAA", 1, 5);
        for id in 2..=5 {
            station(&mut base, id, "BBB", id, 2);
        }
        let mut military = crate::CountryMilitary::from_shared(&base.military_rules.combat);
        military.level = 7;
        military.select_unit(UnitKind::Artillery, "houfnice", military.infantry.clone());
        base.countries.get_mut("BBB").unwrap().military = Some(military);
        base.military
            .armies
            .get_mut(&2)
            .unwrap()
            .regiments
            .push(crate::Regiment::fresh(UnitKind::Artillery, 1_000));
        let run = || {
            let mut world = base.clone();
            let mut simulation = Simulation::new(starting);
            let mut sink = crate::EventSink::new(256);
            let step =
                simulation.advance_days_with_events(&mut world, 7, Some("AAA"), Some(&mut sink));
            let save = SavedGame::capture(&world, &simulation, "AAA");
            let bytes = serde_json::to_vec(&save).unwrap();
            let restored = save.restore(&base).unwrap();
            let mut world = restored.world;
            let mut simulation = restored.simulation;
            let resumed =
                simulation.advance_days_with_events(&mut world, 3, Some("AAA"), Some(&mut sink));
            (
                step.decisions,
                step.peace_decisions,
                sink.into_events(),
                bytes,
                resumed.decisions,
                serde_json::to_vec(&SavedGame::capture(&world, &simulation, "AAA")).unwrap(),
            )
        };
        let parallel = run();
        assert!(parallel.0.iter().any(|decision| decision.armies.len() >= 4));
        assert_eq!(parallel, crate::compute::with_serial(run));
    }

    #[test]
    fn cession_spends_surplus_warscore_on_ducats() {
        let mut world = sample(false, vec![link(1, 2, 1)]);
        world
            .execute(
                crate::Command::DeclareWar {
                    attacker: "AAA".into(),
                    defender: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".to_owned());
        let on = date().checked_add_days(1).unwrap();
        let cession = world.quote_peace("BBB", "AAA", &[1], on).unwrap();
        let expected = ((cession.score_milli - cession.cost_milli) / 5_000).min(5) as u32;
        assert!(expected > 0);
        let compensation = world
            .quote_peace_with_ducats("BBB", "AAA", &[1], expected, on)
            .unwrap()
            .ducats;
        let before = world.country("BBB").unwrap().finances.treasury();
        let step = Simulation::new(date()).advance_days(&mut world, 1, Some("AAA"));
        let peace = &step.decisions[0].peace[0];
        assert_eq!(
            (
                peace.action.as_str(),
                peace.provinces.as_slice(),
                peace.ducats_loans
            ),
            ("cede", &[1][..], expected)
        );
        assert_eq!(
            world.country("BBB").unwrap().finances.treasury(),
            before + compensation
        );
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("BBB"));
    }

    #[test]
    fn calendar_advance_ignores_pause_and_records_the_order() {
        let links = vec![link(1, 2, 10), link(2, 3, 1), link(3, 1, 30)];
        let mut paused = sample(false, links.clone());
        paused.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut paused, 2, "BBB", 2, 2);
        let mut simulation = Simulation::new(date());
        assert!(simulation.clock().is_paused());
        let step = simulation.advance_days(&mut paused, 1, Some("AAA"));
        assert!(simulation.clock().is_paused());
        assert_eq!(simulation.clock().speed(), GameSpeed::Two);
        assert_eq!(step.days, 1);
        assert_eq!(
            simulation.clock().date(),
            date().checked_add_days(1).unwrap()
        );
        assert_eq!(step.decisions.len(), 1);
        let decision = &step.decisions[0];
        assert_eq!(decision.country, "BBB");
        assert_eq!(decision.recruit.action, "order");
        assert_eq!(decision.recruit.province, Some(2));
        assert_eq!(decision.armies.len(), 1);
        assert_eq!(decision.armies[0].action, "move");
        assert_eq!(decision.armies[0].destination, Some(1));
        let again = simulation.advance_days(&mut paused, 0, Some("AAA"));
        assert_eq!(again.days, 0);
        assert!(again.decisions.is_empty());

        let mut running = sample(false, links);
        running.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut running, 2, "BBB", 2, 2);
        advance(&mut running, 1, GameSpeed::Two);
        assert_eq!(paused.armies()[&2].movement, running.armies()[&2].movement);
        assert_eq!(
            paused.country("BBB").unwrap().finances.treasury(),
            running.country("BBB").unwrap().finances.treasury()
        );
    }

    fn build(owners: &[(u32, &str)], links: Vec<LandConnection>) -> World {
        let mut provinces = BTreeMap::new();
        let mut ids = Vec::new();
        for &(id, owner) in owners {
            provinces.insert(id, province(owner));
            ids.push(id);
        }
        let mut world = World::new(
            [
                Country::new("AAA"),
                Country::new("BBB"),
                Country::new("CCC"),
            ],
            provinces,
            ids,
            Vec::<crate::BuildingDefinition>::new(),
            rules(true, false),
            links,
        )
        .unwrap();
        for tag in ["AAA", "BBB", "CCC"] {
            world
                .countries
                .get_mut(tag)
                .unwrap()
                .finances
                .refund(Money::from(1_000));
        }
        world
    }

    fn open(world: &mut World) -> Simulation {
        let mut simulation = Simulation::new(date());
        simulation.set_paused(false);
        simulation.advance_days(world, 1, Some("AAA"));
        simulation
    }

    fn fort_front() -> World {
        let mut world = build(
            &[
                (1, "AAA"),
                (2, "BBB"),
                (3, "BBB"),
                (4, "BBB"),
                (5, "BBB"),
                (6, "CCC"),
            ],
            vec![
                link(1, 2, 2),
                link(2, 3, 2),
                link(2, 4, 2),
                link(2, 5, 2),
                link(4, 3, 2),
                link(2, 6, 2),
            ],
        );
        let fort = crate::BuildingDefinition {
            id: "fort_15th".into(),
            cost: Money::from(200),
            months: 30,
            tax_modifier: Money::ZERO,
            local_production_efficiency: Money::ZERO,
            land_forcelimit: Money::ZERO,
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 2,
            replaces: None,
            constructible: false,
        };
        world.buildings.insert(fort.id.clone(), fort);
        for id in [4, 5, 6] {
            world
                .provinces
                .get_mut(&id)
                .unwrap()
                .buildings
                .insert("fort_15th".into());
            world.sync_province_fort(id);
        }
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 8);
        let morale = world.country_morale_milli("AAA");
        for regiment in &mut world.military.armies.get_mut(&1).unwrap().regiments {
            regiment.morale = morale;
        }
        world
    }

    #[test]
    fn fort_zone_quote_and_orders_share_overlap_return_and_exceptions() {
        use crate::{Command, MovementError};
        let mut world = fort_front();
        let order = |destination| Command::MoveArmy {
            country: "AAA".into(),
            army_id: 1,
            destination,
        };
        assert_eq!(
            world.quote_movement("AAA", 1, 3, date()),
            Err(MovementError::FortZone)
        );
        assert_eq!(
            world.execute(order(3), date()).unwrap_err().error_code(),
            "movement.fort_zone"
        );

        world.execute(order(2), date()).unwrap();
        let arrival = world.armies()[&1].movement.as_ref().unwrap().arrives_on();
        world.complete_movements(arrival, None);
        assert!(world.quote_movement("AAA", 1, 1, arrival).is_ok());
        assert!(world.quote_movement("AAA", 1, 4, arrival).is_ok());
        assert!(world.quote_movement("AAA", 1, 5, arrival).is_ok());

        world.set_fort_mothballed(4, true).unwrap();
        assert_eq!(
            world.quote_movement("AAA", 1, 3, arrival),
            Err(MovementError::FortZone)
        );
        world.provinces.get_mut(&5).unwrap().controller = Some("AAA".into());
        assert!(world.quote_movement("AAA", 1, 3, arrival).is_ok());
        world.set_fort_mothballed(4, false).unwrap();
        world.provinces.get_mut(&4).unwrap().controller = Some("AAA".into());
        assert!(world.quote_movement("AAA", 1, 3, arrival).is_ok());

        world.provinces.get_mut(&4).unwrap().controller = Some("BBB".into());
        world.execute(order(4), arrival).unwrap();
        let leg = world.armies()[&1].movement.as_ref().unwrap().arrives_on();
        world.complete_movements(leg, None);
        assert_eq!(
            world.quote_movement("AAA", 1, 3, leg),
            Err(MovementError::FortZone)
        );
        let back = world.quote_movement("AAA", 1, 1, leg).unwrap();
        assert_eq!(
            back.legs().iter().map(|leg| leg.to).collect::<Vec<_>>(),
            [2, 1]
        );
        world.send_army_home(1, leg);
        let home = world.armies()[&1].movement.as_ref().unwrap().arrives_on();
        world.complete_movements(home, None);
        assert_eq!(world.armies()[&1].province, 1);
        assert!(!world.armies()[&1].is_exiled());
    }

    #[test]
    fn fort_zone_rechecks_in_flight_and_restores_v4_return_context() {
        let mut world = fort_front();
        world.set_fort_mothballed(4, true).unwrap();
        world.set_fort_mothballed(5, true).unwrap();
        world.move_army("AAA", 1, 3, date()).unwrap();
        let first = world.armies()[&1]
            .movement
            .as_ref()
            .unwrap()
            .current_leg()
            .arrives_on;
        world.complete_movements(first, None);
        world.set_fort_mothballed(4, false).unwrap();
        let army = &world.armies()[&1];
        let routes = [
            (army.into(), Money::ONE),
            (1.into(), Money::from(2)),
            (3.into(), Money::ONE),
            (army.into(), Money::from(3)),
        ];
        let run = || world.land_travel_batch("AAA", &routes, &Default::default());
        use crate::compute::testing::{Mode, with_plan};
        let travel = with_plan(1, Mode::Serial, run);
        assert_eq!(travel, with_plan(4, Mode::Fixed, run));
        assert_eq!(travel, with_plan(4, Mode::Reversed, run));
        assert_eq!(travel[0].keys().copied().collect::<Vec<_>>(), [1, 2, 4]);

        let save = SavedGame::capture(&world, &Simulation::new(first), "AAA");
        let encoded = serde_json::to_vec(&save).unwrap();
        let mut restored = serde_json::from_slice::<SavedGame>(&encoded)
            .unwrap()
            .restore(&world)
            .unwrap()
            .world;
        let arrival = army.movement.as_ref().unwrap().arrives_on();
        for state in [&mut world, &mut restored] {
            state.complete_movements(arrival, None);
            assert_eq!(state.armies()[&1].province, 2);
            assert!(state.armies()[&1].movement.is_none());
            let route = state.quote_movement("AAA", 1, 1, arrival).unwrap();
            assert_eq!(route.current_leg().to, 1);
        }
        let clock = Simulation::new(arrival);
        let continuous = serde_json::to_vec(&SavedGame::capture(&world, &clock, "AAA")).unwrap();
        let resumed = serde_json::to_vec(&SavedGame::capture(&restored, &clock, "AAA")).unwrap();
        assert!(
            continuous == resumed,
            "resumed game must serialize identically"
        );
    }

    #[test]
    fn fort_zone_ai_enters_a_real_siege_instead_of_marching_through() {
        let mut world = fort_front();
        world.set_fort_mothballed(5, true).unwrap();
        assert_eq!(
            world.quote_movement("AAA", 1, 3, date()),
            Err(crate::MovementError::FortZone)
        );
        Simulation::new(date()).advance_days(&mut world, 10, Some("BBB"));
        let province = world.armies()[&1].province;
        assert_eq!(province, 4);
        assert_eq!(world.province_siege(province).unwrap().besieger, "AAA");
        let date = date().checked_add_days(10).unwrap();
        assert!(world.quote_movement("AAA", 1, 3, date).is_err());
        world.provinces.get_mut(&province).unwrap().garrison = Some(0);
        world.tick_sieges(date, None);
        assert_eq!(
            world.province(province).unwrap().controller.as_deref(),
            Some("AAA")
        );
        assert_eq!(
            world
                .quote_movement("AAA", 1, 3, date)
                .unwrap()
                .current_leg()
                .to,
            3
        );
    }

    #[test]
    fn fort_zone_leaves_allied_passage_and_battle_retreat_intact() {
        let mut world = fort_front();
        world.diplomacy.add_alliance("AAA", "CCC");
        assert!(world.can_enter("AAA", 6));
        station(&mut world, 3, "AAA", 6, 1);
        assert!(world.quote_movement("AAA", 3, 2, date()).is_ok());

        let player = world.military.armies.get_mut(&1).unwrap();
        player.province = 2;
        player.retreat_previous = Some(3);
        player.retreat_return = Some(3);
        assert_eq!(
            world.quote_movement("AAA", 1, 1, date()),
            Err(crate::MovementError::FortZone)
        );
        station(&mut world, 2, "BBB", 2, 3);
        world.engage_province(2, date(), 1, Some(3), None);
        let battle = world.armies()[&1].battle_id().unwrap();
        world
            .military
            .battles
            .get_mut(&battle)
            .unwrap()
            .elapsed_days = 12;
        let withdrawal = date().checked_add_days(12).unwrap();
        world
            .execute(
                crate::Command::RetreatArmy {
                    country: "AAA".into(),
                    army_id: 1,
                },
                withdrawal,
            )
            .unwrap();
        let army = &world.armies()[&1];
        assert!(army.is_retreating());
        let route = army.movement.as_ref().unwrap();
        assert_eq!(route.current_leg().to, 1);
        world.complete_movements(route.arrives_on(), None);
        assert_eq!(world.armies()[&1].province, 1);
        assert!(!world.armies()[&1].is_retreating());
    }

    #[test]
    fn taylor_power_uses_the_morale_polynomial_and_pip_exponent() {
        assert_eq!(super::morale_factor_milli(2_000), 2_447);
        assert_eq!(super::pip_factor_milli(0), 1_000);
        assert_eq!(super::pip_factor_milli(1), 1_045);
        assert_eq!(
            super::regiment_power(1_000, 2_000, &super::zero_pips()),
            2_447
        );
        assert_eq!(super::regiment_power(1_000, 0, &super::zero_pips()), 0);
        // 指数 1 的点子因子是 1045，对应战力 1000×2447/1000×1045/1000 = 2557。
        // 一个火枪点子的权重是 3，因子为 1141，战力是 2792。
        assert_eq!(super::pip_factor_milli(3), 1_141);
        let mut pips = super::zero_pips();
        pips.offensive_fire = 1;
        assert_eq!(super::regiment_power(1_000, 2_000, &pips), 2_792);
    }

    #[test]
    fn two_armies_muster_then_depart_together() {
        let mut world = build(
            &[(1, "AAA"), (2, "BBB"), (4, "BBB")],
            vec![link(1, 2, 5), link(2, 4, 5)],
        );
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 3);
        station(&mut world, 10, "BBB", 2, 2);
        station(&mut world, 11, "BBB", 4, 2);
        let mut simulation = open(&mut world);
        assert!(world.armies()[&10].movement.is_none());
        assert_eq!(world.armies()[&10].province, 2);
        assert_eq!(
            world.armies()[&11].movement.as_ref().unwrap().destination(),
            2
        );
        assert_eq!(world.military.war_plans[&10].muster, Some(2));
        assert_eq!(world.military.war_plans[&11].role, "assemble");
        for _ in 0..12 {
            let waiting = world.armies()[&11]
                .movement
                .as_ref()
                .is_some_and(|movement| movement.destination() == 2);
            if !waiting {
                break;
            }
            assert_ne!(
                world.armies()[&10]
                    .movement
                    .as_ref()
                    .map(crate::ArmyMovement::destination),
                Some(1)
            );
            simulation.advance_days(&mut world, 1, Some("AAA"));
        }
        assert_eq!(world.armies()[&10].province, 2);
        assert_eq!(world.armies()[&11].province, 2);
        assert_eq!(
            world.armies()[&10].movement.as_ref().unwrap().destination(),
            1
        );
        assert_eq!(
            world.armies()[&11].movement.as_ref().unwrap().destination(),
            1
        );
    }

    #[test]
    fn nearby_army_reinforces_within_thirty_days_and_far_army_does_not() {
        let mut world = build(
            &[(1, "AAA"), (2, "BBB"), (4, "BBB")],
            vec![link(1, 2, 1), link(1, 4, 40)],
        );
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 3);
        station(&mut world, 2, "BBB", 1, 2);
        station(&mut world, 3, "BBB", 2, 2);
        station(&mut world, 4, "BBB", 4, 2);
        open(&mut world);
        assert!(world.armies()[&2].battle_id().is_some());
        assert_eq!(
            world.armies()[&3].movement.as_ref().unwrap().destination(),
            1
        );
        assert!(world.armies()[&4].movement.is_none());
        assert_eq!(world.military.war_plans[&3].role, "reinforce");
        assert!(!world.military.war_plans.contains_key(&4));
    }

    #[test]
    fn relief_is_not_pulled_into_a_battle() {
        let mut world = build(
            &[(1, "AAA"), (2, "BBB"), (4, "BBB")],
            vec![link(1, 4, 1), link(2, 4, 1)],
        );
        world.countries.get_mut("BBB").unwrap().capital = Some(2);
        world.provinces.get_mut(&2).unwrap().garrison = Some(1_000);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 2);
        station(&mut world, 2, "BBB", 1, 2);
        station(&mut world, 8, "AAA", 2, 1);
        station(&mut world, 9, "BBB", 4, 2);
        open(&mut world);
        assert!(world.armies()[&2].battle_id().is_some());
        assert_eq!(
            world.armies()[&9].movement.as_ref().unwrap().destination(),
            2
        );
        assert_eq!(world.military.war_plans[&9].role, "relieve");
    }

    #[test]
    fn short_siege_is_not_stripped_for_a_nearby_battle() {
        let mut world = build(
            &[(1, "AAA"), (2, "BBB"), (3, "AAA"), (4, "BBB"), (5, "BBB")],
            vec![link(1, 2, 1), link(1, 3, 5), link(3, 4, 1), link(1, 5, 40)],
        );
        world.countries.get_mut("AAA").unwrap().capital = Some(3);
        world.provinces.get_mut(&3).unwrap().garrison = Some(1_000);
        assert_eq!(world.siege_required_men(3), Some(6_000));
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 3);
        station(&mut world, 2, "BBB", 1, 2);
        station(&mut world, 3, "BBB", 2, 2);
        station(&mut world, 4, "BBB", 3, 3);
        station(&mut world, 5, "BBB", 4, 3);
        station(&mut world, 6, "BBB", 5, 2);
        open(&mut world);
        assert_eq!(
            world.armies()[&3].movement.as_ref().unwrap().destination(),
            1
        );
        assert_eq!(world.military.war_plans[&3].role, "reinforce");
        assert!(world.armies()[&4].movement.is_none());
        assert_eq!(world.armies()[&4].province, 3);
        assert_eq!(world.military.war_plans[&4].role, "siege");
        assert_eq!(
            world.armies()[&5].movement.as_ref().unwrap().destination(),
            3
        );
        assert_eq!(world.military.war_plans[&5].role, "siege");
        assert!(world.armies()[&6].movement.is_none());
    }

    #[test]
    fn wartime_ai_commissions_a_general_and_besieges_with_them() {
        let mut world = build(&[(1, "AAA"), (2, "BBB")], vec![link(1, 2, 1)]);
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        world.countries.get_mut("BBB").unwrap().monarch_power.mil = 50;
        world.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 2, 8);
        advance(&mut world, 10, GameSpeed::Three);
        assert!(world.army_general(2).is_some());
        assert_eq!(world.armies()[&2].province, 1);
        assert_eq!(world.province_siege(1).unwrap().besieger, "BBB");
    }

    #[test]
    fn ai_recruits_screened_artillery_and_besieges_with_a_general() {
        let mut world = build(&[(1, "AAA"), (2, "BBB"), (3, "BBB")], vec![link(1, 2, 1)]);
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        world.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        let country = world.countries.get_mut("BBB").unwrap();
        country.monarch_power.mil = 50;
        let mut military = crate::CountryMilitary::from_shared(&world.military_rules.combat);
        military.level = 7;
        military.select_unit(UnitKind::Artillery, "houfnice", military.infantry.clone());
        country.military = Some(military);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 2, 8);
        let budget = world.recruit_budgets(["BBB"]).remove(0).1;
        assert_eq!(world.recruit_for_war("BBB", date(), budget).action, "order");
        let order = world.recruitment(2).unwrap();
        assert_eq!(order.kind, UnitKind::Artillery);
        let ready = order.completes_on;
        world.complete_recruitments(ready, None);
        assert_eq!(
            world.armies()[&2].composition(UnitKind::Artillery),
            (1, 1_000)
        );
        Simulation::new(ready).advance_days(&mut world, 10, Some("AAA"));
        assert!(world.army_general(2).is_some());
        assert_eq!(world.armies()[&2].province, 1);
        assert_eq!(world.province_siege(1).unwrap().besieger, "BBB");
        assert!(world.armies()[&2].composition(UnitKind::Artillery).1 > 0);
    }

    #[test]
    fn siege_sends_only_the_armies_required_and_names_a_supply_shortfall() {
        let mut world = build(&[(1, "AAA"), (2, "BBB")], vec![link(1, 2, 1)]);
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        world.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        assert_eq!(world.siege_required_men(1), Some(6_000));
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 2, 6);
        station(&mut world, 4, "BBB", 2, 1);
        let choices = world.direct_war_ai(Some("AAA"), date());
        let decision = choices
            .iter()
            .find(|choice| choice.country == "BBB")
            .unwrap();
        let main = decision.armies.iter().find(|army| army.id == 2).unwrap();
        assert_eq!(main.action, "move");
        assert_eq!(main.destination, Some(1));
        assert_eq!(main.role.as_deref(), Some("siege"));
        let spare = decision.armies.iter().find(|army| army.id == 4).unwrap();
        assert_eq!(spare.action, "stay");
        assert!(world.armies()[&4].movement.is_none());

        world.military_rules.supply_base = 0;
        world.military.war_plans.clear();
        world.military.armies.get_mut(&2).unwrap().movement = None;
        let choices = world.direct_war_ai(Some("AAA"), date());
        let decision = choices
            .iter()
            .find(|choice| choice.country == "BBB")
            .unwrap();
        let main = decision.armies.iter().find(|army| army.id == 2).unwrap();
        assert_eq!(main.destination, Some(1));
        assert_eq!(main.reason, "advance_despite_low_supply");
        let spare = decision.armies.iter().find(|army| army.id == 4).unwrap();
        assert_eq!(spare.action, "stay");
    }

    #[test]
    fn occupy_target_does_not_shuttle_for_many_days() {
        let mut world = build(
            &[(1, "BBB"), (2, "AAA"), (3, "AAA")],
            vec![link(1, 2, 1), link(2, 3, 1), link(1, 3, 1)],
        );
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 2, 1);
        let mut simulation = Simulation::new(date());
        simulation.set_paused(false);
        for _ in 0..15 {
            simulation.advance_days(&mut world, 1, Some("AAA"));
            assert!(world.armies()[&2].movement.is_none());
            assert_eq!(world.armies()[&2].province, 2);
        }
    }

    #[test]
    fn save_load_mid_plan_does_not_reissue_the_move_or_recruit() {
        let mut world = build(&[(1, "AAA"), (2, "BBB")], vec![link(1, 2, 10)]);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 2, 2);
        let simulation = open(&mut world);
        let movement = world.armies()[&2].movement.clone();
        let treasury = world.country("BBB").unwrap().finances.treasury();
        let plans = world.military.war_plans.clone();
        assert!(plans.contains_key(&2));
        let saved = SavedGame::capture(&world, &simulation, "AAA");
        let restored = saved.restore(&world).unwrap();
        assert_eq!(restored.world.military.war_plans, plans);
        let mut continued = Simulation::new(simulation.clock().date());
        continued.set_paused(false);
        let mut world = restored.world;
        continued.advance_days(&mut world, 1, Some("AAA"));
        assert_eq!(world.armies()[&2].movement, movement);
        assert_eq!(world.country("BBB").unwrap().finances.treasury(), treasury);
        assert_eq!(world.military.war_plans[&2].since, plans[&2].since);
    }

    #[test]
    fn direct_war_ai_does_not_draw_combat_or_siege_dice() {
        let mut world = build(&[(1, "AAA"), (2, "BBB")], vec![link(1, 2, 1)]);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 1);
        station(&mut world, 2, "BBB", 2, 2);
        let random = world.military.random.count();
        let siege = world.military.siege_random.count();
        world.direct_war_ai(Some("AAA"), date());
        world.direct_war_ai(Some("AAA"), date());
        assert_eq!(world.military.random.count(), random);
        assert_eq!(world.military.siege_random.count(), siege);
    }

    #[test]
    fn assembly_does_not_muster_where_an_enemy_already_stands() {
        // 省 1 有敌军。经省 1 到省 6 只有 2 天，直达要 3 天。到齐前不能抄这条近路。
        let mut world = build(
            &[(1, "BBB"), (2, "BBB"), (4, "BBB"), (6, "BBB")],
            vec![
                link(2, 1, 1),
                link(4, 1, 1),
                link(2, 6, 3),
                link(4, 6, 3),
                link(1, 6, 1),
            ],
        );
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 1, "AAA", 1, 3);
        station(&mut world, 10, "BBB", 2, 2);
        station(&mut world, 11, "BBB", 4, 2);
        let stuck = ArmyPlan {
            role: "assemble".to_owned(),
            target: 1,
            muster: Some(1),
            since: date(),
        };
        world.military.war_plans.insert(10, stuck.clone());
        world.military.war_plans.insert(11, stuck);
        world.direct_war_ai(Some("AAA"), date());
        for id in [10, 11] {
            let movement = world.armies()[&id].movement.as_ref().unwrap();
            assert_eq!(movement.destination(), 6);
            assert!(
                movement
                    .legs()
                    .iter()
                    .all(|leg| leg.to != 1 && leg.from != 1)
            );
            assert_eq!(world.military.war_plans[&id].muster, Some(6));
            assert_eq!(world.military.war_plans[&id].target, 1);
        }

        let mut nowhere = build(&[(1, "BBB"), (2, "BBB")], vec![link(1, 2, 1)]);
        nowhere.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut nowhere, 1, "AAA", 1, 3);
        station(&mut nowhere, 8, "AAA", 2, 3);
        station(&mut nowhere, 10, "BBB", 2, 2);
        station(&mut nowhere, 11, "BBB", 2, 2);
        nowhere.direct_war_ai(Some("AAA"), date());
        assert!(nowhere.armies()[&10].movement.is_none());
        assert!(nowhere.armies()[&11].movement.is_none());
        assert!(nowhere.military.war_plans.is_empty());
    }

    #[test]
    fn spare_armies_leave_a_filled_siege_or_occupation() {
        let mut siege = build(&[(1, "AAA"), (2, "BBB")], vec![link(1, 2, 1)]);
        siege.countries.get_mut("AAA").unwrap().capital = Some(1);
        siege.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        siege.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut siege, 2, "BBB", 1, 6);
        station(&mut siege, 4, "BBB", 1, 1);
        siege.direct_war_ai(Some("AAA"), date());
        assert!(siege.armies()[&2].movement.is_none());
        assert_eq!(siege.military.war_plans[&2].role, "siege");
        assert_eq!(
            siege.armies()[&4].movement.as_ref().unwrap().destination(),
            2
        );
        assert_eq!(siege.military.war_plans[&4].role, "recover");

        let mut occupation = build(&[(1, "AAA"), (2, "BBB")], vec![link(1, 2, 1)]);
        occupation.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut occupation, 2, "BBB", 1, 1);
        station(&mut occupation, 4, "BBB", 1, 1);
        occupation.direct_war_ai(Some("AAA"), date());
        assert!(occupation.armies()[&2].movement.is_none());
        assert_eq!(occupation.military.war_plans[&2].role, "occupy");
        assert_eq!(
            occupation.armies()[&4]
                .movement
                .as_ref()
                .unwrap()
                .destination(),
            2
        );
        assert_eq!(occupation.military.war_plans[&4].role, "recover");
    }

    #[test]
    fn equal_power_does_not_abandon_a_siege_or_keep_marching_in() {
        let mut world = build(
            &[(1, "AAA"), (2, "BBB"), (3, "AAA")],
            vec![link(1, 2, 1), link(1, 3, 5)],
        );
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        world.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        world.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut world, 2, "BBB", 1, 6);
        station(&mut world, 4, "BBB", 2, 1);
        station(&mut world, 8, "AAA", 3, 6);
        world.move_army("AAA", 8, 1, date()).unwrap();
        world.direct_war_ai(Some("AAA"), date());
        assert!(world.armies()[&2].movement.is_none());
        assert_eq!(world.military.war_plans[&2].role, "siege");
        assert!(world.armies()[&4].movement.is_none());

        world
            .military
            .armies
            .get_mut(&8)
            .unwrap()
            .regiments
            .push(Regiment::fresh(UnitKind::Infantry, 1_000));
        world.direct_war_ai(Some("AAA"), date());
        assert_eq!(
            world.armies()[&2].movement.as_ref().unwrap().destination(),
            2
        );
        assert_eq!(world.military.war_plans[&2].role, "recover");

        let mut marching = build(
            &[(1, "AAA"), (2, "BBB"), (4, "BBB")],
            vec![link(2, 4, 2), link(4, 1, 5)],
        );
        marching.declare_war("AAA", "BBB", date()).unwrap();
        station(&mut marching, 1, "AAA", 1, 2);
        station(&mut marching, 2, "BBB", 2, 2);
        marching.move_army("BBB", 2, 1, date()).unwrap();
        assert_eq!(
            marching.armies()[&2]
                .movement
                .as_ref()
                .unwrap()
                .destination(),
            1
        );
        let mut underway = marching.clone();
        marching.direct_war_ai(Some("AAA"), date());
        assert_eq!(marching.armies()[&2].province, 2);
        assert!(marching.armies()[&2].movement.is_none());
        assert_eq!(marching.military.war_plans[&2].role, "recover");

        let current_leg = underway.armies()[&2]
            .movement
            .as_ref()
            .unwrap()
            .current_leg()
            .clone();
        underway.direct_war_ai(Some("AAA"), date().checked_add_days(1).unwrap());
        let reroute = underway.armies()[&2].movement.as_ref().unwrap();
        assert_eq!(reroute.destination(), 2);
        assert_eq!(reroute.current_leg(), &current_leg);
        assert_eq!(underway.military.war_plans[&2].role, "recover");
    }
}
