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

use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::json;

use crate::combat::{UNSET_MORALE, UnitPips, enemy_strength_blocks_retreat};
use crate::compute::{BatchSize, per_owner};
use crate::military::ArmyPlan;
use crate::{
    Command, CommandError, CommandOutcome, GameDate, Money, PeaceTerms, REGIMENT_STRENGTH,
    UnitKind, WarRole,
};

use crate::EventSink;

use super::{
    World,
    diplomacy::SubjectArmyStrengths,
    economy::RecruitBudget,
    movement::{LandPosition, Transit, TravelDays},
};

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

/// 对该敌人的和谈选择，包含普通和约、独立与夺位。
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

/// 同国、同起点上下文、同速度的军队共用一张行军天数表。
#[derive(Default)]
struct ArmyTravel {
    // 军号来自有序的陆军索引；同一起点的军队共享 maps 中同一行。
    by_army: Vec<(u32, Option<usize>)>,
    maps: Vec<TravelDays>,
    transit: Option<Transit>,
}

impl ArmyTravel {
    /// 只重排请求，不改变军号遍历顺序。分组键和原先有序表一致，含来路、返回点与速度。
    fn group_routes(
        &mut self,
        requests: &mut [((LandPosition, Money), usize)],
        mut submit: impl FnMut(LandPosition, Money),
    ) {
        requests.sort_by_key(|&(route, _)| route);
        for (index, group) in requests.chunk_by(|a, b| a.0 == b.0).enumerate() {
            let ((position, speed), _) = group[0];
            submit(position, speed);
            for &(_, slot) in group {
                self.by_army[slot].1 = Some(index);
            }
        }
    }
}

/// 非属国共用本次首个下令国的行军视图，直到下一次和谈尝试。
/// 只保留一批已算好的路表。有后续批次时才持有写时复制的原始输入。
#[derive(Default)]
struct WarTravel<'a> {
    ready: BTreeMap<&'a str, ArmyTravel>,
    origin: Option<Box<World>>,
}

impl<'a> WarTravel<'a> {
    fn take(
        &mut self,
        world: &World,
        remaining: &'a [String],
        uprisings: &BTreeSet<String>,
        army_index: &WarArmyIndex,
        width: usize,
    ) -> ArmyTravel {
        let country = remaining[0].as_str();
        if let Some(travel) = self.ready.remove(country) {
            return travel;
        }
        // 后续国家可能已经委任了新将领。规划仍用首批的速度，实际下令另取当时的报价。
        let view = self.origin.as_deref().unwrap_or(world);
        let mut tags = remaining.iter().map(String::as_str).filter(|tag| {
            view.diplomacy.subject(tag).is_none()
                && (view.wars_of(tag).next().is_some() || uprisings.contains(*tag))
        });
        self.ready = view.prepare_war_travel(tags.by_ref().take(width), army_index);
        if tags.next().is_none() {
            self.origin = None;
        } else if self.origin.is_none() {
            self.origin = Some(Box::new(world.clone()));
        }
        self.ready.remove(country).unwrap()
    }
}

#[derive(Default)]
struct WarAiCache<'a> {
    budgets: BTreeMap<String, RecruitBudget>,
    travel: Option<WarTravel<'a>>,
    armies: Option<WarArmyIndex>,
    // 仅保留本次战时调度内的空分组，停训和委任仍在索引缺席时读实时军号。
    empty_rosters: BTreeMap<String, Vec<u32>>,
}

impl WarAiCache<'_> {
    // 首次委任将领可能触发脚本。保留委任后才建立整批索引的时点。
    fn army_ids(&self, world: &World, country: &str) -> Cow<'_, [u32]> {
        if let Some(index) = &self.armies
            && !index.leader_hook_ran
        {
            return Cow::Borrowed(index.owned_by(country));
        }
        Cow::Owned(
            world
                .army_rows()
                .values()
                .filter(|army| army.country == country)
                .map(crate::Army::id)
                .collect(),
        )
    }
}

/// 保存战争 AI 阶段内的军队编号及外交所用的人数，行军目的地仍在各国轮次读取。
/// 下令使用首国委任后的名单，执行和约前丢弃。征将脚本可能改属，停训与选将须读实时名单。
#[derive(Default)]
struct WarArmyIndex {
    leader_hook_ran: bool,
    army_count: usize,
    by_country: BTreeMap<String, Vec<u32>>,
    rebels_by_province: BTreeMap<u32, Vec<u32>>,
    subject_strengths: OnceCell<SubjectArmyStrengths<String>>,
}

impl WarArmyIndex {
    fn from_world(world: &World, by_country: BTreeMap<String, Vec<u32>>) -> Self {
        let reused = !by_country.is_empty();
        let mut index = Self {
            by_country,
            army_count: world.army_rows().len(),
            ..Self::default()
        };
        for (&id, army) in world.military.armies.iter() {
            if let Some(ids) = index.by_country.get_mut(army.country.as_str()) {
                ids.push(id);
            } else {
                index.by_country.insert(army.country.clone(), vec![id]);
            }
            if army.country == crate::REBEL_TAG {
                index
                    .rebels_by_province
                    .entry(army.province)
                    .or_default()
                    .push(id);
            }
        }
        if reused {
            index.by_country.retain(|_, ids| !ids.is_empty());
        }
        index
    }

    // 沿用自由渴望首次查询的取数时点，只合计直属关系两端，舰上陆军不在军号索引内。
    fn diplomatic_strengths(&self, world: &World) -> SubjectArmyStrengths<String> {
        // 继承可只改变归属而军数不变，立即征召则可能新建军号。只在首次查询时读实际兵力。
        if self.leader_hook_ran || self.army_count != world.army_rows().len() {
            return world
                .diplomatic_army_strength()
                .into_iter()
                .map(|(tag, strength)| (tag.to_owned(), strength))
                .collect();
        }
        let mut totals = BTreeMap::new();
        for (subject, tie) in &world.diplomacy.subjects {
            for tag in [subject.as_str(), tie.overlord.as_str()] {
                totals.entry(tag).or_insert_with(|| {
                    self.owned_by(tag)
                        .iter()
                        .map(|id| i128::from(world.military.armies[id].strength()))
                        .sum::<i128>()
                });
            }
        }
        for army in world.naval.cargo.values().flat_map(|cargo| cargo.values()) {
            if let Some(total) = totals.get_mut(army.country.as_str()) {
                *total += i128::from(army.strength());
            }
        }
        world.subject_strengths_from_totals(&totals)
    }

    fn owned_by(&self, tag: &str) -> &[u32] {
        self.by_country.get(tag).map_or(&[], Vec::as_slice)
    }
}

impl World {
    /// Rank viable wars. Fair-minded rulers prefer a closer contest.
    pub(super) fn personality_war_score(
        &self,
        tag: &str,
        enemy: &str,
        date: GameDate,
        offense: u128,
        defense: u128,
    ) -> u128 {
        let fair = self
            .ruler_ai_parameters(tag, "fair_fights")
            .any(|v| v == "yes");
        let danger = if fair {
            offense.abs_diff(defense)
        } else {
            defense
        };
        let danger = self
            .ruler_traits(tag)
            .filter_map(|(_, d)| d.war_priority.as_ref())
            .fold(danger, |score, weight| {
                let priority = crate::script::Evaluator::new(self, date, None)
                    .eval_weight_milli(&crate::script::ScopeContext::country(enemy), weight);
                score
                    .saturating_mul(1000)
                    .checked_div(u128::from(priority))
                    .unwrap_or(u128::MAX)
            });
        if offense < defense.saturating_mul(2) {
            return danger;
        }
        self.ruler_ai_parameters(tag, "easy_war_chance_multiplier")
            .filter_map(|v| v.parse::<crate::Money>().ok())
            .fold(danger, |score, m| {
                let scale = u128::try_from(m * crate::Money::from(1000)).unwrap_or_default();
                score
                    .saturating_mul(1000)
                    .checked_div(scale)
                    .unwrap_or(u128::MAX)
            })
    }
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

    /// 每个新游戏日为参战的非玩家国家执行战争 AI。
    pub(crate) fn direct_war_ai_observed(
        &mut self,
        humans: &[&str],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Vec<WarAiDecision> {
        let uprisings = self.rebel_threats();
        self.release_peacetime_companies(humans);
        let tags: Vec<_> = self
            .war_state
            .by_country
            .keys()
            .chain(uprisings.iter())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(String::as_str)
            .filter(|tag| *tag != crate::REBEL_TAG && !humans.contains(tag))
            .map(str::to_owned)
            .collect();
        let mut decisions = Vec::new();
        let mut powers = None;
        let mut cache = WarAiCache::default();
        // 一批最多预取一轮并行任务，减少和谈作废的路表。批宽不影响取数时点。
        let travel_width = std::thread::available_parallelism().map_or(1, usize::from);
        for (index, tag) in tags.iter().enumerate() {
            if self.wars_of(tag).next().is_none() && !uprisings.contains(tag) {
                continue;
            }
            // 战时只停训，沿用陆军表的军号顺序。和约执行前会清掉索引。
            if !self.military.armies.drilling.is_empty() {
                for &id in cache.army_ids(self, tag).iter() {
                    if self.army_drill(id).drilling() {
                        self.stop_drilling(id);
                    }
                }
            }
            let diplomacy =
                self.plan_wartime_diplomacy(tag, date, humans, sink.as_deref_mut(), &mut cache);
            let peace = self.offer_peace(tag, date, humans, sink.as_deref_mut(), &mut cache);
            // Peace can end battles or bankrupt the payer. Recruitment and moves only issue orders.
            if diplomacy
                .iter()
                .any(|choice| choice.action == "separate_peace")
                || peace.iter().any(|choice| {
                    matches!(
                        choice.action.as_str(),
                        "cede" | "white_peace" | "independence" | "take_mandate" | "form_union"
                    )
                })
            {
                powers = None;
            }
            if self.wars_of(tag).next().is_none() && !uprisings.contains(tag) {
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
            if !cache.budgets.contains_key(tag) {
                let missing = tags[index..].iter().filter(|&other| {
                    !cache.budgets.contains_key(other)
                        && (self.wars_of(other).next().is_some() || uprisings.contains(other))
                });
                let fresh = self.recruit_budgets(missing.map(String::as_str));
                cache.budgets.extend(fresh);
            }

            let leader_hook_ran =
                self.commission_wartime_general(tag, date, &cache.army_ids(self, tag));
            if leader_hook_ran && let Some(index) = &mut cache.armies {
                index.leader_hook_ran = true;
            }
            let army_index = cache.armies.get_or_insert_with(|| {
                WarArmyIndex::from_world(self, std::mem::take(&mut cache.empty_rosters))
            });
            self.direct_assault(tag, date, army_index.owned_by(tag));
            let recruit = self.recruit_for_war(
                tag,
                date,
                cache.budgets.remove(tag).unwrap(),
                army_index.owned_by(tag),
            );
            let powers =
                powers.get_or_insert_with(|| self.army_powers(humans, &uprisings, army_index));
            // 属国的自由渴望可受脚本修正影响，按下令时的状态计算通行权。
            let travel = if self.diplomacy.subject(tag).is_some() {
                self.prepare_war_travel(std::iter::once(tag.as_str()), army_index)
                    .remove(tag.as_str())
                    .unwrap()
            } else {
                cache.travel.get_or_insert_with(WarTravel::default).take(
                    self,
                    &tags[index..],
                    &uprisings,
                    army_index,
                    travel_width,
                )
            };
            let armies = self.order_armies(tag, humans, date, powers, travel, army_index);
            decisions.push(WarAiDecision {
                date,
                country: tag.clone(),
                peace,
                diplomacy,
                recruit,
                armies,
            });
        }
        self.prune_war_plans(humans, &uprisings);
        decisions
    }

    /// 同一对国家的和议等待玩家答复，拒绝后从答复日起按外交冷却期重新计时。
    fn defer_peace_offer(&self, proposer: &str, target: &str, date: GameDate) -> bool {
        let months = self
            .script_catalog
            .tributary_rules
            .cooldown_months
            .unwrap_or(1)
            .max(1);
        self.peace_inbox(target)
            .any(|(_, offer)| offer.proposer == proposer)
            || self.war_state.peace_rejections.iter().any(|row| {
                row.proposer == proposer
                    && row.target == target
                    && row
                        .rejected_on
                        .checked_add_months(months)
                        .is_none_or(|until| date < until)
            })
    }

    /// 领战国可与敌方盟友单独议和，参战盟友只能向敌方领战国为自己求和。
    /// 同一战争中优先处理可直接签约的 AI，再向玩家提议。每日最多发出一项。
    fn plan_wartime_diplomacy(
        &mut self,
        country: &str,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
        cache: &mut WarAiCache<'_>,
    ) -> Vec<WarDiplomacyChoice> {
        let mut candidates = BTreeSet::new();
        for war in self.wars_of(country) {
            let Some(side) = war.side_of(country) else {
                continue;
            };
            let enemy_side = side.opposite();
            let enemy_leader = war.leader(enemy_side);
            if war.leader(side) != country {
                if war.participants(side)[country].role != WarRole::Subject {
                    candidates.insert((
                        war.id(),
                        humans.contains(&enemy_leader),
                        enemy_leader.to_owned(),
                        "enemy_leader_high_warscore",
                    ));
                }
                continue;
            }
            for (target, participant) in war.participants(enemy_side) {
                if target != enemy_leader && participant.role != WarRole::Subject {
                    candidates.insert((
                        war.id(),
                        humans.contains(&target.as_str()),
                        target.clone(),
                        "secondary_enemy_high_warscore",
                    ));
                }
            }
        }
        let mut choices = Vec::new();
        for (war_id, player, target, reason) in candidates {
            if player && self.defer_peace_offer(country, &target, date) {
                continue;
            }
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
                special_terms: Vec::new(),
            };
            if self
                .execute_ai_peace(command, date, sink.as_deref_mut(), cache, humans)
                .is_ok()
            {
                choices.push(WarDiplomacyChoice {
                    action: if player {
                        "separate_peace_offer"
                    } else {
                        "separate_peace"
                    }
                    .into(),
                    target,
                    reason: reason.to_owned(),
                });
                break;
            }
        }
        choices
    }

    /// 有效的专属战争目标先于普通割让。目标失效后仍可正常议和。
    fn offer_peace(
        &mut self,
        country: &str,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
        cache: &mut WarAiCache<'_>,
    ) -> Vec<PeaceChoice> {
        let enemies: Vec<String> = self
            .wars_of(country)
            .filter_map(|war| {
                let side = war.side_of(country)?;
                let opponent = war.leader(side.opposite());
                // 全面和约由两边的领战国决定，参战盟友没有额外的签字权。
                (war.leader(side) == country).then(|| opponent.to_owned())
            })
            .collect();
        let mut choices = Vec::new();
        for enemy in enemies {
            let player = humans.contains(&enemy.as_str());
            if player && self.defer_peace_offer(country, &enemy, date) {
                continue;
            }
            let peace_action = |signed| if player { "peace_offer" } else { signed };
            let Some(war) = self.war_between(country, &enemy) else {
                choices.push(PeaceChoice {
                    enemy,
                    action: "skip".to_owned(),
                    provinces: Vec::new(),
                    ducats_loans: 0,
                    reason: "no_active_war".to_owned(),
                });
                continue;
            };
            if self
                .union_treaty_target(war.id(), country, &enemy)
                .is_some()
            {
                let war_id = war.id();
                let terms = PeaceTerms {
                    form_union: true,
                    ..Default::default()
                };
                if self
                    .quote_treaty_for_seats(war_id, country, &enemy, terms, date, Some(humans))
                    .is_ok_and(|q| q.accepted)
                {
                    let result = self.execute_ai_peace(
                        Command::DemandUnion {
                            war_id,
                            proposer: country.into(),
                            target: enemy.clone(),
                        },
                        date,
                        sink.as_deref_mut(),
                        cache,
                        humans,
                    );
                    choices.push(PeaceChoice {
                        enemy,
                        action: if result.is_ok() {
                            peace_action("form_union")
                        } else {
                            "failed"
                        }
                        .into(),
                        provinces: vec![],
                        ducats_loans: 0,
                        reason: "throne".into(),
                    });
                    continue;
                }
            }
            if matches!(
                war.casus_belli(),
                crate::CasusBelli::Covert(_) | crate::CasusBelli::Revolution(_)
            ) {
                let revolution = matches!(war.casus_belli(), crate::CasusBelli::Revolution(_));
                if let Some(order) = self.special_peace_choice(country, &enemy, war.id(), date) {
                    let result =
                        self.execute_ai_peace(order, date, sink.as_deref_mut(), cache, humans);
                    choices.push(PeaceChoice {
                        enemy,
                        action: if result.is_ok() {
                            peace_action(if revolution {
                                "revolution_treaty"
                            } else {
                                "covert_treaty"
                            })
                        } else {
                            "failed"
                        }
                        .into(),
                        provinces: vec![],
                        ducats_loans: 0,
                        reason: result.err().map_or("war_goal", |e| e.error_code()).into(),
                    });
                    continue;
                }
                if self
                    .war_score(war.attacker(), war.id())
                    .is_some_and(|score| score.total_milli > 0)
                    && self
                        .covert_peace_options(war.id(), war.attacker(), war.defender(), false)
                        .unwrap_or_default()
                        .into_iter()
                        .any(|term| {
                            self.quote_peace_treaty_in_war(
                                war.id(),
                                war.attacker(),
                                war.defender(),
                                crate::PeaceTerms {
                                    covert: &[term],
                                    ..Default::default()
                                },
                                date,
                            )
                            .is_ok()
                        })
                {
                    continue;
                }
            }
            if matches!(war.casus_belli(), crate::CasusBelli::TakeMandate { .. })
                && let Some(rules) = self.mandate_terms(war, war.attacker(), war.defender())
                && rules.cost_milli <= self.peace_cost_cap_milli()
                && rules.ai_prefers_mandate
            {
                let war_id = war.id();
                let score = self.war_score(country, war_id).unwrap().total_milli;
                if war.defender() == country && score < 0 {
                    // 防方不能按国家遍历顺序抢先用白和平抹掉胜方的夺位机会。
                    continue;
                }
                if war.attacker() == country && score >= 0 {
                    // 战分不足或没有外交官时不试跑脚本，也不把已占首都提前换成割地。
                    if score < rules.cost_milli
                        || self
                            .check_peace_dispatch_in_war(war_id, country, &enemy, date)
                            .is_err()
                    {
                        continue;
                    }
                    let terms = PeaceTerms {
                        take_mandate: true,
                        ..Default::default()
                    };
                    if self
                        .quote_treaty_for_seats(war_id, country, &enemy, terms, date, Some(humans))
                        .is_ok_and(|quote| quote.accepted)
                    {
                        let result = self.execute_ai_peace(
                            Command::DemandMandate {
                                war_id,
                                proposer: country.into(),
                                target: enemy.clone(),
                            },
                            date,
                            sink.as_deref_mut(),
                            cache,
                            humans,
                        );
                        choices.push(PeaceChoice {
                            enemy,
                            action: if result.is_ok() {
                                peace_action("take_mandate")
                            } else {
                                "failed"
                            }
                            .into(),
                            provinces: vec![],
                            ducats_loans: 0,
                            reason: result
                                .err()
                                .map_or("mandate_claim", |e| e.error_code())
                                .into(),
                        });
                        continue;
                    }
                    // 政府或脚本条件已变化，未发出夺位命令，可重新比较普通条款。
                }
            }
            if war.casus_belli() == crate::CasusBelli::ColonialIndependence {
                let score = self.war_score(country, war.id()).unwrap().total_milli;
                if war.attacker() == country && score >= 0 {
                    let terms = crate::PeaceTerms {
                        independence: true,
                        ..Default::default()
                    };
                    if self
                        .quote_peace_order(country, &enemy, terms, date)
                        .is_ok_and(|q| q.accepted)
                    {
                        let result = self.execute_ai_peace(
                            Command::DemandIndependence {
                                proposer: country.into(),
                                target: enemy.clone(),
                            },
                            date,
                            sink.as_deref_mut(),
                            cache,
                            humans,
                        );
                        choices.push(PeaceChoice {
                            enemy,
                            action: if result.is_ok() {
                                peace_action("independence")
                            } else {
                                "failed"
                            }
                            .into(),
                            provinces: vec![],
                            ducats_loans: 0,
                            reason: result
                                .err()
                                .map_or("capital_defended", |e| e.error_code())
                                .into(),
                        });
                    }
                    continue;
                }
                if war.defender() == country && score < 0 {
                    continue;
                }
            }
            // 只有白和平报价成功才有可用和谈页。直接取其同一视角的战争分数。
            let white_peace = self.quote_peace(country, &enemy, &[], date);
            let demands = white_peace.as_ref().ok().and_then(|quote| {
                let costs = self.controlled_demands(country, &enemy, date).ok()?;
                (!costs.is_empty()).then_some((quote.score_milli, costs))
            });
            if demands.as_ref().is_some_and(|(_, costs)| {
                let provinces: Vec<_> = costs.iter().map(|demand| demand.province).collect();
                self.quote_peace(country, &enemy, &provinces, date)
                    .is_ok_and(|quote| !quote.coalition_risk_countries.is_empty())
            }) {
                choices.push(
                    match self.execute_ai_peace(
                        Command::MakePeace {
                            proposer: country.to_owned(),
                            target: enemy.clone(),
                            provinces: Vec::new(),
                        },
                        date,
                        sink.as_deref_mut(),
                        cache,
                        humans,
                    ) {
                        Ok(_) => PeaceChoice {
                            enemy,
                            action: peace_action("white_peace").to_owned(),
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
            if let Some((provinces, spare_score)) = demands.and_then(|(score, costs)| {
                self.affordable_demands(country, &enemy, date, score, costs)
            }) {
                let allowed = self
                    .diplomacy_rules
                    .peace
                    .affordable_ducats_loans(spare_score);
                let ducats_loans = if allowed > 0
                    && self
                        .quote_peace_with_ducats(country, &enemy, &provinces, allowed, date)
                        .is_ok_and(|quote| quote.accepted && quote.ducats > Money::ZERO)
                {
                    allowed
                } else {
                    0
                };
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
                let (action, reason) = match self.execute_ai_peace(
                    command,
                    date,
                    sink.as_deref_mut(),
                    cache,
                    humans,
                ) {
                    Ok(_) if player => ("peace_offer", "demands_sent".to_owned()),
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
            let (offer, reason) = self.white_peace_choice(country, white_peace, cache);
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
                        cache,
                        humans,
                    ) {
                        Ok(_) => PeaceChoice {
                            enemy,
                            action: peace_action("white_peace").to_owned(),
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
        cache: &mut WarAiCache<'_>,
        humans: &[&str],
    ) -> Result<CommandOutcome, CommandError> {
        // 发令前丢弃行军视图和名册，即使和谈失败也须在下一次委任后按实时军号重建。
        cache.travel = None;
        if let Some(mut index) = cache.armies.take() {
            for ids in index.by_country.values_mut() {
                ids.clear();
            }
            cache.empty_rosters = index.by_country;
        }
        let mut earlier = self.take_change_log();
        let result = self.execute_order(command, date, sink, Some(humans), None, humans);
        for tag in &self.change_log.countries {
            cache.budgets.remove(tag);
            // 新首都的自治度归零；它若还被第三国占领，增收也归第三国。
            if let Some(controller) = self.countries[tag]
                .capital
                .and_then(|id| self.province_tax_country(id))
            {
                cache.budgets.remove(controller);
            }
        }
        let delta = &mut self.change_log;
        delta.domains.insert(earlier.domains);
        delta.countries.append(&mut earlier.countries);
        delta.provinces.append(&mut earlier.provinces);
        delta
            .map_control_provinces
            .append(&mut earlier.map_control_provinces);
        delta.map_ownership_changed |= earlier.map_ownership_changed;
        delta.armies.append(&mut earlier.armies);
        delta.month_ticked |= earlier.month_ticked;
        result
    }

    /// 只考虑提出方已经控制的省份，按费用从低到高装进当前战争分数。
    fn affordable_demands(
        &self,
        country: &str,
        enemy: &str,
        date: GameDate,
        score_milli: i64,
        mut demands: Vec<crate::ProvinceCost>,
    ) -> Option<(Vec<u32>, i64)> {
        demands.sort_by(|left, right| {
            left.cost_milli
                .cmp(&right.cost_milli)
                .then(left.province.cmp(&right.province))
        });
        let mut chosen = Vec::new();
        let mut cost = 0_i64;
        let mut dip = self.countries[country].monarch_power.dip;
        for demand in demands {
            let next = cost.saturating_add(demand.cost_milli);
            if next <= score_milli
                && demand.diplomatic_power <= dip
                && demand.diplomatic_power <= self.diplomacy_rules.peace.max_option_dip
            {
                dip -= demand.diplomatic_power;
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
    fn white_peace_choice(
        &self,
        country: &str,
        quote: Result<crate::PeaceQuote, crate::PeaceError>,
        cache: &WarAiCache<'_>,
    ) -> (bool, String) {
        let quote = match quote {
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
        let fielded = cache
            .army_ids(self, country)
            .iter()
            .any(|id| self.army_rows()[id].strength() > 0);
        if !fielded
            && !self
                .recruitments()
                .values()
                .flatten()
                .any(|order| order.country == country)
        {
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
        army_ids: &[u32],
    ) -> RecruitChoice {
        match budget {
            RecruitBudget::Pending => return skip_recruit("recruitment_pending"),
            RecruitBudget::AtLimit => return skip_recruit("force_limit_reached"),
            RecruitBudget::MaintenanceExceedsTax => return skip_recruit("maintenance_exceeds_tax"),
            RecruitBudget::Available => {}
        }
        // 先取得合法报价再查贸易与补员，炮兵和步兵共同读取本次决策的预算。
        let forecast = std::cell::OnceCell::new();
        let Some(state) = self.country(country) else {
            return skip_recruit("no_eligible_recruitment");
        };
        let manpower = state.manpower.as_ref().map_or(0, |pool| pool.available);
        if manpower < 1000
            && let Some(province) = self.ai_company(country, date, |world| {
                forecast
                    .get_or_init(|| {
                        world.forecast_with_trade(country, date, world.trade_income(country))
                    })
                    .balance()
            })
        {
            return RecruitChoice {
                action: "hire_mercenary".into(),
                province: Some(province),
                reason: "low_manpower".into(),
            };
        }
        let forecast = || {
            forecast
                .get_or_init(|| self.forecast_with_trade(country, date, self.trade_income(country)))
        };
        let state = self.country(country).unwrap();
        let military = state.military.as_ref();
        let provinces = || {
            self.owned_land
                .get(country)
                .into_iter()
                .flatten()
                .copied()
                .filter(|&id| self.is_safe_home(country, id))
        };
        let mut artillery = None;
        if military.is_some_and(|m| m.artillery.is_some())
            && manpower >= self.military_rules.manpower_cost(UnitKind::Artillery)
        {
            // 同一省份只看编号最小且可用的军队，保持炮兵不会独自入列。
            let screened = army_ids
                .iter()
                .map(|id| &self.military.armies[id])
                .filter(|army| {
                    army.movement.is_none()
                        && !army.is_retreating()
                        && !army.is_exiled()
                        && army.battle_id().is_none()
                })
                .fold(BTreeMap::new(), |mut first, army| {
                    first.entry(army.province).or_insert_with(|| {
                        let guns = army.composition(UnitKind::Artillery).0;
                        army.regiments.len() - guns > (guns + 1) * 2
                    });
                    first
                });
            artillery = provinces()
                .filter(|id| screened.get(id) == Some(&true))
                .find_map(self.ai_regiment(country, UnitKind::Artillery, date, forecast, true));
        }
        let order = artillery.or_else(|| {
            provinces().find_map(self.ai_regiment(
                country,
                UnitKind::Infantry,
                date,
                forecast,
                true,
            ))
        });
        if let Some(quote) = order {
            let province = quote.province;
            let committed = if quote.class == super::revolution::guard::RegimentClass::Regular {
                self.execute(
                    Command::StartRecruitment {
                        class: Default::default(),
                        expected: None,
                        country: country.into(),
                        province,
                        kind: quote.kind,
                    },
                    date,
                )
                .map(|_| ())
            } else {
                self.start_quoted_regiment(country, &quote, date)
                    .map_err(CommandError::Recruitment)
            };
            return match committed {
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
        travel: ArmyTravel,
        army_index: &WarArmyIndex,
    ) -> Vec<ArmyChoice> {
        let snaps = self.own_snaps(country, powers, date, &travel);
        let mut assignments = BTreeMap::new();
        if !snaps.iter().any(|army| !army.locked() && army.morale_ready) {
            // 其余任务均要求有可出动的军队。休整只读旧任务、行军表和本国控制区。
            self.assign_recovery(country, &snaps, &mut assignments);
            return self.apply_orders(country, date, &snaps, &assignments, &BTreeSet::new());
        }
        let old = &self.military.war_plans;
        let enemies: BTreeSet<_> = self
            .wars_of(country)
            .flat_map(|war| {
                war.participants(war.side_of(country).unwrap().opposite())
                    .keys()
                    .map(String::as_str)
            })
            .collect();
        let picture = self.war_picture(country, humans, &enemies, powers, army_index);
        // 省份只属于一个国家，敌国与本国叛军占地互斥。只查询一次要塞等级。
        let mut siege_targets = Vec::new();
        let mut occupation_targets = Vec::new();
        for id in enemies
            .iter()
            .flat_map(|tag| self.owned_land_provinces(tag))
            .chain(
                self.owned_land_provinces(country)
                    .filter(|id| self.rebels.province_occupiers.contains_key(id)),
            )
        {
            if self.provinces[&id].controller.as_deref() == Some(country) {
                continue;
            }
            if self.province_fort_level(id) > 0 {
                siege_targets.push(id);
            } else if value_at(&picture.hostile_men, id) == 0 {
                occupation_targets.push(id);
            }
        }
        let relieve = self.relieve_provinces(country, &picture, army_index);
        let relieve_at: BTreeSet<u32> = relieve.iter().copied().collect();
        let blocked = standing_hostiles(&picture);
        {
            let mut plan = Plan {
                country,
                transit: travel.transit.expect("an unlocked army has a transit mode"),
                snaps: &snaps,
                old,
                picture: &picture,
                assignments: &mut assignments,
            };
            self.assign_relief(&mut plan, &relieve);
            // 登陆远征军也可能参战，不能只检查可下令的军队。
            if !self.military.battles.is_empty()
                && army_index
                    .owned_by(country)
                    .iter()
                    .any(|id| self.army_rows()[id].battle_id().is_some())
            {
                // 预留围城兵力沿用原省号顺序，正式分配按旧任务和省号排序。
                siege_targets.sort_unstable();
                let reserved = self.reserve_sieges(&plan, &siege_targets);
                self.assign_reinforce(&mut plan, powers, &reserved);
            }
            let abandoned = self.assign_sieges(&mut plan, siege_targets);
            self.assign_assembly(&mut plan, &relieve_at, &blocked);
            self.assign_occupation(&mut plan, occupation_targets);
            self.assign_recovery(country, &snaps, plan.assignments);
            self.assign_withdrawal(&mut plan, &abandoned);
        }
        self.apply_orders(country, date, &snaps, &assignments, &blocked)
    }

    /// 军队消失、属于玩家，或国家已经不在战争中时，计划不再保留。
    fn prune_war_plans(&mut self, humans: &[&str], uprisings: &BTreeSet<String>) {
        let mut expired = Vec::new();
        for &id in self.military.war_plans.keys() {
            if self.military.armies.get(&id).is_none_or(|army| {
                let country = army.country.as_str();
                humans.contains(&country)
                    || (self.wars_of(country).next().is_none() && !uprisings.contains(country))
            }) {
                expired.push(id);
            }
        }
        for id in expired {
            self.military.war_plans.remove(&id);
        }
    }

    pub(super) fn rebel_threats(&self) -> BTreeSet<String> {
        self.rebels
            .province_occupiers
            .keys()
            .filter_map(|p| self.provinces[p].owner.clone())
            .chain(self.rebels.army_factions.keys().filter_map(|id| {
                let tag = self.provinces[&self.army_rows()[id].province]
                    .owner
                    .as_ref()?;
                self.hostile_to_state(*id, tag).then(|| tag.clone())
            }))
            .collect()
    }
    /// 计算本轮下令、战场图和交战增援会读取的战力，保留和约前后的取数边界。
    fn army_powers(
        &self,
        humans: &[&str],
        uprisings: &BTreeSet<String>,
        army_index: &WarArmyIndex,
    ) -> BTreeMap<u32, u64> {
        let mut ids: Vec<_> = army_index
            .by_country
            .iter()
            .filter(|(tag, _)| {
                let tag = tag.as_str();
                self.war_state.by_country.contains_key(tag)
                    || uprisings.contains(tag)
                    || humans.contains(&tag)
                    || tag == crate::REBEL_TAG
            })
            .flat_map(|(_, ids)| ids.iter().copied())
            .chain(self.military.battles.values().flat_map(|battle| {
                // 反叛军交战的两侧可能含有不在正式战争中的国家。
                [battle.side_armies(0), battle.side_armies(1)]
                    .into_iter()
                    .flatten()
                    .copied()
            }))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let mut morale_by_country = BTreeMap::new();
        let armies: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let army = self.military.armies.get(&id)?;
                let max = if !uses_default_morale(army) {
                    0
                } else if self
                    .rebels
                    .army_factions
                    .get(&id)
                    .is_some_and(|faction| self.rebels.factions.contains_key(faction))
                {
                    self.army_morale_milli(id)
                } else {
                    *morale_by_country
                        .entry(army.country.as_str())
                        .or_insert_with(|| self.country_morale_milli(&army.country))
                };
                Some((id, army, max))
            })
            .collect();
        per_owner(
            &armies,
            64,
            BatchSize::Ordinary,
            |(_, army, _)| army.regiments.len(),
            |&(id, army, max)| (id, self.army_power_at_morale(army, max)),
        )
        .into_iter()
        .collect()
    }

    pub(super) fn army_power(&self, army: &crate::Army) -> u64 {
        let max = if uses_default_morale(army) {
            self.army_morale_milli(army.id())
        } else {
            0
        };
        self.army_power_at_morale(army, max)
    }

    fn army_power_at_morale(&self, army: &crate::Army, max: u32) -> u64 {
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

    /// 按活动国家汇总起点和速度相同的陆路查询，返回各军队的行军天数。
    /// 本批只读取未下令国家；军力、将领与其他国家的进军意图仍按轮次读取。
    fn prepare_war_travel<'a>(
        &self,
        tags: impl Iterator<Item = &'a str>,
        army_index: &WarArmyIndex,
    ) -> BTreeMap<&'a str, ArmyTravel> {
        let mut by_country: BTreeMap<_, ArmyTravel> =
            tags.map(|tag| (tag, ArmyTravel::default())).collect();
        let mut routes = Vec::new();
        let mut requests = Vec::new();
        let single = by_country.len() == 1;
        for (&tag, travel) in &mut by_country {
            requests.clear();
            let ids = army_index.owned_by(tag);
            travel.by_army.reserve_exact(ids.len());
            // 同一只读批内共享国家修正，将领、操练与最慢兵种仍按军队取值。
            let mut speed_factor = None;
            for &id in ids {
                if self.expedition_army(tag, id) {
                    continue;
                }
                let army = &self.military.armies[&id];
                let slot = travel.by_army.len();
                travel.by_army.push((id, None));
                if army.battle_id().is_none()
                    && !army.is_retreating()
                    && !army.is_exiled()
                    && army.strength() > 0
                {
                    let transit = *travel.transit.get_or_insert_with(|| {
                        if self.diplomacy.subject(tag).is_none() {
                            return Transit::Diplomatic;
                        }
                        let strengths = army_index
                            .subject_strengths
                            .get_or_init(|| army_index.diplomatic_strengths(self));
                        Transit::from_liberty_desire(
                            self.liberty_desire_with_strengths(tag, strengths),
                        )
                    });
                    let Ok(position) = self.command_route_start(army, || transit) else {
                        continue;
                    };
                    let speed = if army.country == tag {
                        let factor = *speed_factor.get_or_insert_with(|| {
                            self.country_factor(tag, crate::ModifierKey::MovementSpeed)
                        });
                        self.army_march_speed_with_factor(army, factor)
                    } else {
                        // 继承后旧名单内的军队仍按实际所属国计算速度。
                        self.army_march_speed(army)
                    };
                    requests.push(((position, speed), slot));
                }
            }
            if let Some(transit) = travel.transit {
                let start = routes.len();
                travel.group_routes(&mut requests, |position, speed| {
                    routes.push((tag, position, speed, transit));
                });
                if !single {
                    travel.maps.reserve_exact(routes.len() - start);
                }
            }
        }
        let results = self.land_travel_by_country(&routes);
        if single {
            // 单国批次直接接管按组返回的路表，避免再分配一个相同的数组。
            by_country.values_mut().next().unwrap().maps = results;
        } else {
            for ((tag, _, _, _), map) in routes.into_iter().zip(results) {
                by_country.get_mut(tag).unwrap().maps.push(map);
            }
        }
        by_country
    }

    fn own_snaps<'a>(
        &self,
        country: &str,
        powers: &BTreeMap<u32, u64>,
        date: GameDate,
        travel: &'a ArmyTravel,
    ) -> Vec<OwnArmy<'a>> {
        let mut snaps = Vec::with_capacity(travel.by_army.len());
        let mut max_morale = None;
        for &(id, route) in &travel.by_army {
            let army = &self.military.armies[&id];
            let men = army.strength();
            let zero = men == 0 || army.regiments.is_empty();
            let (guns, artillery) = army.composition(UnitKind::Artillery);
            let mut snap = OwnArmy {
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
                morale_ready: false,
                travel: route.map(|index| &travel.maps[index]),
                travel_remaining: 0,
                can_stop: false,
            };
            // 锁定军队仍参与战力汇总，但不会领取任务，不需要为其计算出动士气。
            if !snap.locked() {
                let max = *max_morale.get_or_insert_with(|| self.country_morale_milli(country));
                snap.morale_ready =
                    u64::from(army.average_morale(max)).saturating_mul(2) >= u64::from(max);
                // 尚未走出本省的军队可取消首段，即使之后的路已断开。
                if let Some(movement) = &army.movement {
                    let current = movement.current_leg();
                    snap.travel_remaining =
                        u32::try_from(date.days_until(current.arrives_on)).unwrap_or(0);
                    snap.can_stop = date == current.started_on;
                }
            }
            snaps.push(snap);
        }
        snaps
    }

    fn war_picture(
        &self,
        country: &str,
        humans: &[&str],
        enemies: &BTreeSet<&str>,
        powers: &BTreeMap<u32, u64>,
        army_index: &WarArmyIndex,
    ) -> WarPicture {
        let mut picture = WarPicture {
            hostile_power: BTreeMap::new(),
            hostile_men: BTreeMap::new(),
            incoming_power: BTreeMap::new(),
            player_power: BTreeMap::new(),
        };
        let mut ids: Vec<_> = enemies
            .iter()
            .copied()
            .flat_map(|tag| army_index.owned_by(tag).iter().copied())
            .collect();
        // 正式敌军已在列表内。其余叛军只在当前属主国形成威胁。
        if army_index.leader_hook_ran {
            // 脚本可使原玩家或敌方军号易主。沿用批次候选，按当前所属国重新辨认敌我。
            ids.extend(
                humans
                    .iter()
                    .copied()
                    .chain([crate::REBEL_TAG])
                    .flat_map(|tag| army_index.owned_by(tag).iter().copied()),
            );
        } else if !army_index.rebels_by_province.is_empty()
            && !enemies.contains(crate::REBEL_TAG)
            && let Some(owned) = self.owned_land.get(country)
        {
            // 陆军驻省都是有效陆地。从较小的一侧求交，属主与派系敌意仍按当前局面判断。
            let stationed = &army_index.rebels_by_province;
            let mut add = |rebels: &[u32]| {
                ids.extend(
                    rebels
                        .iter()
                        .copied()
                        .filter(|&id| self.hostile_to_state(id, country)),
                );
            };
            if owned.len() < stationed.len() {
                for province in owned {
                    if let Some(rebels) = stationed.get(province) {
                        add(rebels);
                    }
                }
            } else {
                for (province, rebels) in stationed {
                    if owned.contains(province) {
                        add(rebels);
                    }
                }
            }
        }
        ids.sort_unstable();
        if army_index.leader_hook_ran {
            ids.dedup();
        }
        for id in ids {
            let army = &self.military.armies[&id];
            if army.is_retreating() || army.is_exiled() {
                continue;
            }
            let men = army.strength();
            if men == 0 {
                continue;
            }
            let power = powers.get(&id).copied().unwrap_or(0);
            if army_index.leader_hook_ran {
                let hostile = enemies.contains(army.country.as_str())
                    || (army.country == crate::REBEL_TAG
                        && self.provinces[&army.province].owner.as_deref() == Some(country)
                        && self.hostile_to_state(id, country));
                if !hostile {
                    if humans.contains(&army.country.as_str()) {
                        *picture.player_power.entry(army.province).or_default() += power;
                    }
                    continue;
                }
            }
            *picture.hostile_power.entry(army.province).or_default() += power;
            *picture.hostile_men.entry(army.province).or_default() += men;
            if let Some(movement) = &army.movement {
                let dest = movement.destination();
                if dest != army.province {
                    *picture.incoming_power.entry(dest).or_default() += power;
                }
            }
        }
        // 玩家兵力只参与本国解围。没有本土敌军时免去玩家全军汇总。
        if !army_index.leader_hook_ran
            && picture.hostile_power.iter().any(|(id, power)| {
                *power > 0 && self.provinces[id].owner.as_deref() == Some(country)
            })
        {
            let mut players: Vec<_> = humans
                .iter()
                .copied()
                .filter(|tag| !enemies.contains(tag))
                .flat_map(|tag| army_index.owned_by(tag).iter().copied())
                .collect();
            players.sort_unstable();
            players.dedup();
            for id in players {
                let army = &self.military.armies[&id];
                if army.is_retreating()
                    || army.is_exiled()
                    || army.strength() == 0
                    || (army.country == crate::REBEL_TAG && self.hostile_to_state(id, country))
                {
                    continue;
                }
                *picture.player_power.entry(army.province).or_default() +=
                    powers.get(&id).copied().unwrap_or(0);
            }
        }
        picture
    }

    /// 本国省份上的敌方围城，或敌军正停在我国要塞。没有敌军时不列任务。
    fn relieve_provinces(
        &self,
        country: &str,
        picture: &WarPicture,
        army_index: &WarArmyIndex,
    ) -> Vec<u32> {
        let Some(owned) = self.owned_land.get(country) else {
            return Vec::new();
        };
        picture
            .hostile_power
            .iter()
            .filter_map(|(&id, &power)| {
                if power == 0 || !owned.contains(&id) {
                    return None;
                }
                let enemy_siege = self.province_siege(id).is_some_and(|siege| {
                    siege.besieger != country && self.at_war(country, &siege.besieger)
                });
                (enemy_siege
                    || self.province_fort_level(id) > 0
                    || army_index.rebels_by_province.get(&id).is_some_and(|ids| {
                        ids.iter().any(|&id| self.hostile_to_state(id, country))
                    }))
                .then_some(id)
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
            if base > enemy {
                continue;
            }
            let chosen = {
                let mut candidates: Vec<_> =
                    reachable(plan, P_RELIEVE, target, &BTreeSet::new()).collect();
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
        let mut needs = Vec::new();
        for battle in self.military.battles.values() {
            let sides = [battle.side_armies(0), battle.side_armies(1)];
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
            let our_power = side_power(sides[our], powers);
            let enemy_power = side_power(sides[1 - our], powers);
            if our_power > enemy_power {
                continue;
            }
            needs.push((battle.province(), our_power, enemy_power));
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
                    .filter(|army| {
                        army.days_to(target)
                            .is_some_and(|days| days <= REINFORCE_WITHIN_DAYS)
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
            let Some(pick) = self.choose_siege(plan, target) else {
                if self.siege_committed(plan, target) {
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
        let mut candidates: Vec<_> = reachable(plan, P_SIEGE, target, &BTreeSet::new()).collect();
        if candidates.is_empty() {
            return None;
        }
        let required = self.siege_required_men(target)?;
        if required == 0 {
            return None;
        }
        let supply = self.land_supply_limit(target, self.modifier_date, Some(plan.country));
        // 单军无需比较，且补给不足时可能完全不查炮兵加成。
        let calculator = OnceCell::new();
        let artillery_bonus = |strength| {
            let bonus = calculator
                .get_or_init(|| self.siege_artillery_calculator(target, Some(plan.country)));
            bonus(strength)
        };
        candidates.sort_by_key(|army| {
            let (sticky, present, travel, men, id) = siege_key(army, plan.old, target);
            let bonus = artillery_bonus(army.artillery);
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
            let extra = candidates
                .iter()
                .copied()
                .filter(|army| !ids.contains(&army.id) && stack.saturating_add(army.power) > threat)
                .min_by_key(|army| (army.days_to(target).unwrap(), army.id))?;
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
            let bonus = artillery_bonus(strength);
            if let Some(extra) = candidates
                .iter()
                .filter(|army| {
                    !ids.contains(&army.id)
                        && army.guns > 0
                        && regiments + army.regiments <= supply
                        && (guns + army.guns) * 2 <= regiments + army.regiments
                        && artillery_bonus(strength + army.artillery) > bonus
                })
                .min_by_key(|army| {
                    (
                        Reverse(artillery_bonus(strength + army.artillery)),
                        army.days_to(target).unwrap(),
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
                    && self.battle_in_province(province).is_none()
            })
            .map(|(&province, _)| province)
            .collect();
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_ASSEMBLE);
        if targets.is_empty() {
            return;
        }
        // 到齐前的天数也要避开这些省。普通最短路会抄近路穿过敌军，先到的一军会单独接战。
        let mut musters = None;
        let mut safe = None;
        let mut candidates = Vec::new();
        for target in targets {
            let enemy = value_at(&plan.picture.hostile_power, target);
            candidates.clear();
            candidates.extend(reachable(plan, P_ASSEMBLE, target, &BTreeSet::new()));
            if candidates.is_empty() {
                continue;
            }
            if let Some(id) = self.pick_solo(plan, target, &candidates, enemy) {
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
            let max_power = candidates
                .iter()
                .fold(present_battle_power(plan.snaps, target), |power, army| {
                    power.saturating_add(army.power)
                });
            if max_power <= enemy {
                continue;
            }
            // 敌军所在省不能当集合点，否则先到的一军会单独接战。
            let musters = musters.get_or_insert_with(|| {
                self.owned_land_provinces(plan.country)
                    .filter(|&province| {
                        value_at(&plan.picture.hostile_power, province) == 0
                            && self.may_transit(plan.country, province, plan.transit)
                    })
                    .collect::<Vec<_>>()
            });
            if musters.is_empty() {
                continue;
            }
            let Some(exit) = self.weakest_retreat_exit(plan, target) else {
                continue;
            };
            let safe = safe.get_or_insert_with(|| self.safe_assembly_days(plan, blocked));
            let Some(group) =
                Self::pick_group(plan, target, &candidates, musters, enemy, exit, safe)
            else {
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

    /// 返回计划中仍可参与集结的军队避开 `blocked` 的最短天数，起点为 0 天。
    /// 本次集结只会新增同级任务，已有更高或同级任务的军队不会再次成为候选。
    fn safe_assembly_days(&self, plan: &Plan, blocked: &BTreeSet<u32>) -> ArmyTravel {
        let mut requests = Vec::new();
        let mut travel = ArmyTravel::default();
        for army in plan.snaps.iter().filter(|army| {
            army.morale_ready
                && !army.locked()
                && army.men > 0
                && plan
                    .assignments
                    .get(&army.id)
                    .is_none_or(|task| task.priority > P_ASSEMBLE)
        }) {
            if let Some(unit) = self.military.armies.get(&army.id) {
                let Ok(start) = self.command_route_start(unit, || plan.transit) else {
                    continue;
                };
                let speed = self.army_march_speed(unit);
                requests.push(((start, speed), travel.by_army.len()));
                travel.by_army.push((army.id, None));
            }
        }
        let mut routes = Vec::new();
        travel.group_routes(&mut requests, |start, speed| routes.push((start, speed)));
        travel.maps = self.land_travel_batch(plan.country, &routes, blocked, plan.transit);
        travel
    }

    fn pick_solo(
        &self,
        plan: &Plan,
        target: u32,
        candidates: &[&OwnArmy],
        enemy: u64,
    ) -> Option<u32> {
        candidates
            .iter()
            .copied()
            .filter(|army| army.power > enemy && self.retreat_allows(plan, target, army.men))
            .min_by_key(|army| {
                let sticky = u8::from(!plan.old.get(&army.id).is_some_and(|saved| {
                    saved.role == ROLE_ASSEMBLE && saved.target == target && saved.muster.is_none()
                }));
                (sticky, army.days_to(target).unwrap(), army.id)
            })
            .map(|army| army.id)
    }

    fn pick_group(
        plan: &Plan,
        target: u32,
        candidates: &[&OwnArmy],
        musters: &[u32],
        enemy: u64,
        exit: u64,
        safe: &ArmyTravel,
    ) -> Option<GroupPick> {
        let mut selected: Option<GroupAt> = None;
        if let Some(muster) = common_muster(candidates, plan.old, target)
            && musters.contains(&muster)
            && let Some(group) = Self::group_at(plan, target, muster, candidates, enemy, exit, safe)
        {
            selected = Some(group);
        }
        if selected.is_none() {
            for &muster in musters {
                let Some(group) =
                    Self::group_at(plan, target, muster, candidates, enemy, exit, safe)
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
        let destination = Self::group_destination(plan.snaps, target, group.muster, &group.ids);
        Some(GroupPick {
            muster: group.muster,
            destination,
            ids: group.ids,
        })
    }

    fn group_at(
        plan: &Plan,
        target: u32,
        muster: u32,
        candidates: &[&OwnArmy],
        enemy: u64,
        exit: u64,
        safe: &ArmyTravel,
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
            let ready =
                power > enemy && !ids.is_empty() && !enemy_strength_blocks_retreat(men, exit);
            if ready {
                break;
            }
            ids.push(army.id);
            power = power.saturating_add(army.power);
            men = men.saturating_add(army.men);
            max_days = max_days.max(days_of(army).unwrap_or(u32::MAX));
        }
        if power > enemy && !enemy_strength_blocks_retreat(men, exit) {
            Some(GroupAt {
                muster,
                max_days,
                ids,
            })
        } else {
            None
        }
    }

    /// 全员还没在集合省停稳时，目的地保持集合省。已经一起出发后不再拉回去。
    fn group_destination(snaps: &[OwnArmy], target: u32, muster: u32, ids: &[u32]) -> u32 {
        let ready = ids.iter().all(|id| {
            let army = snap(snaps, *id);
            !army.moving && !army.in_battle && army.province == muster
        });
        let en_route = ids.iter().all(|id| {
            let army = snap(snaps, *id);
            army.province == target || (army.moving && army.dest == Some(target))
        });
        if ready || en_route { target } else { muster }
    }

    /// 退路封锁随敌军人数单调增加，每个集合点都可用目标旁最弱的有效退路验证。
    fn weakest_retreat_exit(&self, plan: &Plan, target: u32) -> Option<u64> {
        self.land_neighbors(target)?
            .keys()
            .filter(|&&next| next != target && self.may_transit(plan.country, next, plan.transit))
            .map(|&next| value_at(&plan.picture.hostile_men, next))
            .min()
    }

    /// 从拟定目标看相邻土地。能进入，且敌军人数不触发退路封锁，才可以进攻。
    fn retreat_allows(&self, plan: &Plan, target: u32, our_men: u64) -> bool {
        self.land_neighbors(target).is_some_and(|neighbors| {
            neighbors.keys().any(|&next| {
                next != target
                    && self.may_transit(plan.country, next, plan.transit)
                    && !enemy_strength_blocks_retreat(
                        our_men,
                        value_at(&plan.picture.hostile_men, next),
                    )
            })
        })
    }

    fn assign_occupation(&self, plan: &mut Plan, mut targets: Vec<u32>) {
        let mut candidates: Vec<_> = plan
            .snaps
            .iter()
            .filter(|army| {
                army.morale_ready
                    && !army.locked()
                    && army.men >= u64::from(REGIMENT_STRENGTH)
                    && plan
                        .assignments
                        .get(&army.id)
                        .is_none_or(|task| task.priority > P_OCCUPY)
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        order_targets(&mut targets, plan.snaps, plan.old, ROLE_OCCUPY);
        for target in targets {
            let chosen = candidates
                .iter()
                .enumerate()
                .filter_map(|(index, army)| {
                    let days = army.days_to(target)?;
                    let present = u8::from(army.province != target);
                    let sticky = u8::from(!has_plan(plan.old, army.id, ROLE_OCCUPY, target));
                    Some(((present, sticky, days, army.id), index))
                })
                .min_by_key(|&(key, _)| key);
            if let Some((_, index)) = chosen {
                let id = candidates.swap_remove(index).id;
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
                if candidates.is_empty() {
                    break;
                }
            }
        }
    }

    fn assign_recovery(
        &self,
        country: &str,
        snaps: &[OwnArmy],
        assignments: &mut BTreeMap<u32, Assignment>,
    ) {
        for army in snaps {
            if army.locked() || army.morale_ready || assignments.contains_key(&army.id) {
                continue;
            }
            let saved = self
                .military
                .war_plans
                .get(&army.id)
                .filter(|saved| saved.role == ROLE_RECOVER)
                .map(|saved| saved.target)
                .filter(|&province| {
                    self.is_safe_home(country, province) && army.days_to(province).is_some()
                });
            let Some(destination) = saved.or_else(|| self.nearest_home(country, army)) else {
                continue;
            };
            put(
                assignments,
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
            let home = if army.days_to(army.province).is_some()
                && self.is_safe_home(plan.country, army.province)
            {
                Some(army.province)
            } else {
                self.nearest_home(plan.country, army)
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

    fn nearest_home(&self, country: &str, army: &OwnArmy) -> Option<u32> {
        let stationary = (army.can_stop && self.is_safe_home(country, army.province))
            .then_some((0, army.province));
        let arrival = |province, days: u32| {
            self.is_safe_home(country, province)
                .then_some((days.saturating_add(army.travel_remaining), province))
        };
        // 路表只有有效陆地；原地停步仍单独比较，不要求出现在路表里。
        let reachable = army.travel.and_then(|travel| {
            let owned = self.owned_land.get(country)?;
            if owned.len() < travel.len() {
                owned
                    .iter()
                    .filter_map(|&province| arrival(province, *travel.get(&province)?))
                    .min()
            } else {
                travel
                    .iter()
                    .filter_map(|(province, days)| arrival(province, days))
                    .min()
            }
        });
        reachable
            .into_iter()
            .chain(stationary)
            .min()
            .map(|(_, province)| province)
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
        if same && (!task.avoid_hostile || !self.remaining_legs_enter(army.id, blocked)) {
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

/// 有实际士气值的团直接使用原值；只有满士气占位需要查询当前上限。
fn uses_default_morale(army: &crate::Army) -> bool {
    army.regiments
        .iter()
        .any(|regiment| regiment.morale == UNSET_MORALE)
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

fn safe_days(safe: &ArmyTravel, id: u32, province: u32) -> Option<u32> {
    let slot = safe
        .by_army
        .binary_search_by_key(&id, |&(army, _)| army)
        .ok()?;
    let index = safe.by_army[slot].1?;
    safe.maps[index].get(&province).copied()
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

fn snap<'a>(snaps: &'a [OwnArmy<'a>], id: u32) -> &'a OwnArmy<'a> {
    &snaps[snaps
        .binary_search_by_key(&id, |army| army.id)
        .expect("assigned army must be in the planning inputs")]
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
    let sticky: BTreeSet<_> = snaps
        .iter()
        .filter_map(|army| {
            let saved = old.get(&army.id)?;
            (saved.role == role).then_some(saved.target)
        })
        .collect();
    targets.sort_by_key(|target| (!sticky.contains(target), *target));
}

fn reachable<'a, 'b>(
    plan: &'b Plan<'a>,
    priority: u8,
    target: u32,
    reserved: &'b BTreeSet<u32>,
) -> impl Iterator<Item = &'a OwnArmy<'a>> + 'b {
    plan.snaps.iter().filter(move |army| {
        army.morale_ready
            && !army.locked()
            && army.men > 0
            && army.days_to(target).is_some()
            && !reserved.contains(&army.id)
            && plan
                .assignments
                .get(&army.id)
                .is_none_or(|task| task.priority > priority)
    })
}

fn sort_by_travel(
    candidates: &mut [&OwnArmy],
    old: &BTreeMap<u32, ArmyPlan>,
    role: &str,
    target: u32,
) {
    candidates.sort_by_key(|army| {
        let sticky = u8::from(!has_plan(old, army.id, role, target));
        (sticky, army.days_to(target).unwrap(), army.id)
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
        army.days_to(target).unwrap(),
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
    transit: Transit,
    snaps: &'a [OwnArmy<'a>],
    old: &'a BTreeMap<u32, ArmyPlan>,
    picture: &'a WarPicture,
    assignments: &'a mut BTreeMap<u32, Assignment>,
}

struct OwnArmy<'a> {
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
    travel: Option<&'a TravelDays>,
    travel_remaining: u32,
    can_stop: bool,
}

impl OwnArmy<'_> {
    fn locked(&self) -> bool {
        self.in_battle || self.retreating || self.exiled || self.zero
    }

    fn days_to(&self, province: u32) -> Option<u32> {
        if self.can_stop && province == self.province {
            return Some(0);
        }
        self.travel?
            .get(&province)
            .map(|days| days.saturating_add(self.travel_remaining))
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
}

struct GroupPick {
    muster: u32,
    destination: u32,
    ids: Vec<u32>,
}

#[cfg(test)]
#[path = "../../tests/unit/world/ai.rs"]
mod tests;
