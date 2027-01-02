// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::OnceCell,
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use serde::Serialize;

use crate::script::{Evaluator, ScopeContext, TriBool, WeightSpec};
use crate::{
    CasusBelli, Command, CommandError, GameDate, GovernmentReformAction, Money, MonthlyBudget,
    UnitKind, economy::AnnualBudget,
};

use crate::EventSink;
use crate::compute::{BatchSize, per_owner};
use crate::estate::EstatePrivilegeDef;

use super::{TradeLedger, World, estates::estate_weight_upper_bound};

mod celestial;

const ESTATE_GRANT_MIN_WEIGHT_MILLI: u64 = 10_000;

/// Domestic and fiscal orders applied for one country on a game date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct PeaceAiTrace {
    pub evaluated_targets: Vec<String>,
    pub skipped: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub government: Option<GovernmentAiTrace>,
}

/// Monthly AI government progress evaluation trace; codes are stable identifiers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct GovernmentAiTrace {
    pub tier_index: Option<usize>,
    pub tier_key: Option<String>,
    pub balance_before_milli: Option<i64>,
    pub cost_milli: Option<i64>,
    pub action_kind: Option<GovernmentReformAction>,
    pub candidates: Vec<GovernmentAiCandidateTrace>,
    pub selected: Option<String>,
    pub charged_milli: Option<i64>,
    pub balance_after_milli: Option<i64>,
    pub skipped: Vec<String>,
}

/// One visible candidate considered for the next missing reform tier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct GovernmentAiCandidateTrace {
    pub id: String,
    pub weight_milli: Option<u64>,
    pub eligible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeaceAiDecision {
    pub date: GameDate,
    pub country: String,
    pub actions: Vec<PeaceAiAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<PeaceAiTrace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PeaceAiAction {
    ArmyMaintenance {
        ratio_permille: u32,
    },
    FortMothballed {
        province: u32,
        mothballed: bool,
    },
    RepayLoan {
        loan_id: u32,
    },
    StartCoring {
        province: u32,
    },
    BoostStability,
    UnlockAgeAbility {
        ability_id: String,
    },
    StartGoldenAge,
    SetMerchant {
        node: String,
        assignment: Option<crate::MerchantAssignment>,
    },
    StartCultureConversion {
        province: u32,
    },
    StartConversion {
        province: u32,
    },
    SelectIdeaGroup {
        group: String,
    },
    BuyIdea {
        group: String,
        idea: String,
        quoted_cost: u32,
    },
    SendColonist {
        province: u32,
    },
    CompleteMission {
        mission_id: String,
    },
    EmbraceInstitution {
        institution: String,
    },
    AdvanceTechnology {
        branch: crate::MonarchPowerKind,
        level: u32,
        quoted_cost: u32,
    },
    StartConstruction {
        province: u32,
        building: String,
    },
    SelectLandUnit {
        unit_kind: UnitKind,
        unit: String,
    },
    StartRecruitment {
        class: super::revolution::guard::RegimentClass,
        province: u32,
        unit_kind: UnitKind,
    },
    DeclareWar {
        defender: String,
    },
    DeclareWarWithAllies {
        defender: String,
        allies: Vec<String>,
    },
    DeclareMandateWar {
        defender: String,
        allies: Vec<String>,
        reign: u64,
    },
    OfferAlliance {
        target: String,
    },
    BreakAlliance {
        target: String,
    },
    SendImproveRelations {
        target: String,
    },
    StartAnnexation {
        target: String,
    },
    RecallDiplomat {
        target: String,
    },
    FabricateClaim {
        target: String,
        province: u32,
    },
    JoinCoalition {
        target: String,
    },
    EnactGovernmentReform {
        reform_id: String,
        tier_index: usize,
        expected_government: Option<String>,
        expected_current: Option<String>,
        expected_cost_milli: Option<i64>,
    },
    SetNativePolicy {
        policy: crate::NativePolicy,
    },
}

fn modifier_utility(key: crate::ModifierKey, value: crate::ModifierValue) -> i64 {
    let amount = match value {
        crate::ModifierValue::Flat(n) => {
            i64::try_from((n * crate::Money::from(100)).round()).unwrap_or_default()
        }
        crate::ModifierValue::Permille(n) => n,
    };
    if key.lower_is_better() {
        -amount
    } else {
        amount
    }
}

/// 按现有 `WeightSpec` 定点规则求权；未知零权条件保守标记跳过。
fn government_ai_weight(
    eval: &Evaluator<'_>,
    scope: &ScopeContext,
    ai: &WeightSpec,
) -> (u64, bool) {
    let mut weight = u128::from(ai.base_milli);
    if weight == 0 {
        return (0, false);
    }
    let mut conservative = false;
    for modifier in &ai.modifiers {
        match eval.eval_tri(scope, &modifier.trigger) {
            TriBool::True => {
                if modifier.factor_milli == 0 {
                    return (0, false);
                }
                weight = weight.saturating_mul(u128::from(modifier.factor_milli)) / 1000;
                weight = weight.max(1);
            }
            TriBool::False => {}
            TriBool::Unknown => {
                if modifier.factor_milli == 0 {
                    conservative = true;
                }
            }
        }
    }
    (u64::try_from(weight).unwrap_or(u64::MAX), conservative)
}

impl PeaceAiDecision {
    fn new(country: String, date: GameDate) -> Self {
        Self {
            date,
            country,
            actions: Vec::new(),
            trace: None,
        }
    }

    fn order(&mut self, world: &mut World, action: PeaceAiAction, sink: Option<&mut EventSink>) {
        self.order_with_seats(world, action, sink, None);
    }
    fn order_with_seats(
        &mut self,
        world: &mut World,
        action: PeaceAiAction,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
    ) {
        if let Ok(action) = self.commit_order(world, action, sink, humans) {
            self.actions.push(action);
        }
    }

    fn commit_order(
        &mut self,
        world: &mut World,
        action: PeaceAiAction,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
    ) -> Result<PeaceAiAction, CommandError> {
        let country = self.country.clone();
        if let PeaceAiAction::DeclareWarWithAllies { defender, allies } = &action {
            return world
                .declare_war_with_allies(&country, defender, allies, self.date, humans, sink)
                .ok_or(CommandError::Unavailable);
        }
        let command = match &action {
            PeaceAiAction::ArmyMaintenance { ratio_permille } => Command::SetArmyMaintenance {
                country,
                ratio_permille: *ratio_permille,
            },
            PeaceAiAction::FortMothballed {
                province,
                mothballed,
            } => Command::SetFortMothballed {
                country,
                province: *province,
                mothballed: *mothballed,
            },
            PeaceAiAction::RepayLoan { loan_id } => Command::RepayLoan {
                country,
                loan_id: *loan_id,
            },
            PeaceAiAction::StartCoring { province } => Command::StartCoring {
                country,
                province: *province,
            },
            PeaceAiAction::SelectIdeaGroup { group } => Command::SelectIdeaGroup {
                country,
                group: group.clone(),
            },
            PeaceAiAction::BuyIdea {
                group,
                idea,
                quoted_cost,
            } => Command::BuyIdea {
                country,
                group: group.clone(),
                idea: idea.clone(),
                quoted_cost: *quoted_cost,
            },
            PeaceAiAction::SetNativePolicy { policy } => Command::SetNativePolicy {
                country,
                policy: *policy,
            },
            PeaceAiAction::SendColonist { province } => Command::SendColonist {
                country,
                province: *province,
            },
            PeaceAiAction::CompleteMission { mission_id } => Command::CompleteMission {
                country,
                mission_id: mission_id.clone(),
            },
            PeaceAiAction::EmbraceInstitution { institution } => Command::EmbraceInstitution {
                country,
                institution: institution.clone(),
            },
            PeaceAiAction::AdvanceTechnology {
                branch,
                level,
                quoted_cost,
            } => Command::AdvanceTechnology {
                country,
                branch: *branch,
                level: *level,
                quoted_cost: *quoted_cost,
            },
            PeaceAiAction::UnlockAgeAbility { ability_id } => Command::UnlockAgeAbility {
                country,
                ability_id: ability_id.clone(),
            },
            PeaceAiAction::StartGoldenAge => Command::StartGoldenAge { country },
            PeaceAiAction::BoostStability => Command::BoostStability { country },
            PeaceAiAction::SetMerchant { node, assignment } => Command::SetMerchant {
                country,
                node: node.clone(),
                assignment: assignment.clone(),
            },
            PeaceAiAction::StartCultureConversion { province } => Command::StartCultureConversion {
                country,
                province: *province,
            },
            PeaceAiAction::StartConversion { province } => Command::StartConversion {
                country,
                province: *province,
            },
            PeaceAiAction::StartConstruction { province, building } => Command::StartConstruction {
                country,
                province: *province,
                building: building.clone(),
            },
            PeaceAiAction::SelectLandUnit { unit_kind, unit } => Command::SelectLandUnit {
                country,
                kind: *unit_kind,
                unit: unit.clone(),
            },
            PeaceAiAction::StartRecruitment {
                class: super::revolution::guard::RegimentClass::Regular,
                province,
                unit_kind,
            } => Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country,
                province: *province,
                kind: *unit_kind,
            },
            PeaceAiAction::StartRecruitment {
                class,
                province,
                unit_kind,
            } => {
                let quote = world
                    .quote_regiment(&country, *province, *unit_kind, *class, self.date)
                    .map_err(CommandError::Recruitment)?;
                world
                    .start_quoted_regiment(&country, &quote, self.date)
                    .map_err(CommandError::Recruitment)?;
                return Ok(action);
            }
            PeaceAiAction::DeclareMandateWar {
                defender,
                allies,
                reign,
            } => Command::DeclareWarWithOptions {
                attacker: country,
                defender: defender.clone(),
                cb: Some(CasusBelli::TakeMandate { reign: *reign }),
                call_allies: allies.clone(),
            },
            PeaceAiAction::DeclareWar { defender } => Command::DeclareWar {
                attacker: country,
                defender: defender.clone(),
            },
            PeaceAiAction::DeclareWarWithAllies { .. } => unreachable!("handled above"),
            PeaceAiAction::OfferAlliance { target } => Command::OfferAlliance {
                actor: country,
                target: target.clone(),
            },
            PeaceAiAction::BreakAlliance { target } => Command::BreakAlliance {
                actor: country,
                target: target.clone(),
            },
            PeaceAiAction::SendImproveRelations { target } => Command::SendImproveRelations {
                actor: country,
                target: target.clone(),
            },
            PeaceAiAction::StartAnnexation { target } => Command::StartAnnexation {
                actor: country,
                target: target.clone(),
            },
            PeaceAiAction::RecallDiplomat { target } => Command::RecallDiplomat {
                actor: country,
                target: target.clone(),
            },
            PeaceAiAction::FabricateClaim { target, province } => Command::FabricateClaim {
                country,
                target: target.clone(),
                province: *province,
            },
            PeaceAiAction::JoinCoalition { target } => Command::JoinCoalition {
                country,
                target: target.clone(),
            },
            PeaceAiAction::EnactGovernmentReform {
                reform_id,
                expected_government,
                expected_current,
                expected_cost_milli,
                ..
            } => Command::EnactGovernmentReform {
                country,
                reform_id: reform_id.clone(),
                expected_government: expected_government.clone(),
                expected_current: expected_current.clone(),
                expected_cost_milli: *expected_cost_milli,
            },
        };
        world
            .execute_with_seats(command, self.date, sink, humans)
            .map(|_| action)
    }
}

impl World {
    pub(crate) fn apply_aggressive_expansion_debug(
        &mut self,
        observer: &str,
        target: &str,
        amount: i32,
    ) {
        self.apply_aggressive_expansion(observer, target, amount);
    }

    /// Wartime readiness applies before the day's combat and monthly expenses.
    pub(crate) fn mobilize_war_economies(
        &mut self,
        humans: &[&str],
        date: GameDate,
    ) -> Vec<PeaceAiDecision> {
        let participants: BTreeSet<_> = self
            .war_state
            .by_country
            .keys()
            .map(String::as_str)
            .filter(|tag| *tag != crate::REBEL_TAG && !humans.contains(tag))
            .map(str::to_owned)
            .collect();
        participants
            .into_iter()
            .filter_map(|tag| {
                let mut decision = PeaceAiDecision::new(tag, date);
                self.set_fiscal_posture(&mut decision, false);
                (!decision.actions.is_empty()).then_some(decision)
            })
            .collect()
    }

    pub(crate) fn direct_peace_ai(
        &mut self,
        humans: &[&str],
        date: GameDate,
        opening: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Vec<PeaceAiDecision> {
        self.dynastic_ai(humans, date, sink.as_deref_mut());
        self.direct_imperial_and_curia_ai(humans, date, sink.as_deref_mut());
        let limits = self.land_force_limits();
        let budgets = self.annual_budgets(&limits);
        // Each country has a single recurring assessment month, giving it a twelve-month cooldown.
        // Start with the first full month after the opening month. Bilateral truces gate rematches.
        let assessment_month = opening.month() % 12 + 1;
        let strategic_armies = (date.month() == assessment_month).then(|| self.strategic_armies());
        let regiments = self.committed_regiments();
        let artillery: BTreeSet<_> = self
            .army_rows()
            .values()
            .chain(self.naval.cargo.values().flat_map(|armies| armies.values()))
            .filter(|army| {
                army.regiments
                    .iter()
                    .any(|regiment| regiment.kind == UnitKind::Artillery)
            })
            .map(|army| army.country.clone())
            .chain(
                self.recruitments()
                    .values()
                    .flatten()
                    .filter(|order| order.kind == UnitKind::Artillery)
                    .map(|order| order.country.clone()),
            )
            .collect();
        // Plan against one monthly state so all countries share the trade ranking.
        // The command re-evaluates its own node after earlier rewards have landed.
        let mut rewards = if date.day() == 1 && self.mission_catalog.series.iter().any(|s| s.ai) {
            let owners: Vec<_> = budgets
                .keys()
                .map(String::as_str)
                .filter(|tag| !humans.contains(tag) && self.is_playable_country(tag))
                .collect();
            let plan = super::missions::MissionSeriesPlan::new(self);
            let rank = std::sync::OnceLock::new();
            let world = &*self;
            let parallel_at = 32;
            let eligible = per_owner(
                &owners,
                parallel_at,
                BatchSize::Ordinary,
                |_| 1,
                |&tag| {
                    let mut eval = Evaluator::new(world, date, Some(humans));
                    eval.trade_rank = Some(&rank);
                    (tag, eval.ai_mission_nodes(tag, &plan))
                },
            );
            // Outside a worker, trade input preparation can use the whole pool.
            if rank.get().is_none()
                && eligible.iter().any(|(tag, nodes)| {
                    nodes
                        .iter()
                        .any(|m| super::missions::starts_with_trade_rank(self, tag, m))
                })
            {
                rank.get_or_init(|| self.highest_trade_node());
            }
            per_owner(
                &eligible,
                parallel_at,
                BatchSize::Ordinary,
                |_| 1,
                |&(tag, ref nodes)| {
                    let discovery = OnceCell::new();
                    let mut eval = Evaluator::new(world, date, Some(humans));
                    eval.trade_rank = Some(&rank);
                    eval.discovery = Some(&discovery);
                    let missions = eval.ai_mission_candidates(tag, nodes);
                    (!missions.is_empty()).then(|| (tag.to_owned(), missions))
                },
            )
            .into_iter()
            .flatten()
            .collect::<BTreeMap<_, _>>()
        } else {
            BTreeMap::new()
        };
        let mut decisions = Vec::new();
        for (tag, mut budget) in budgets {
            if humans.contains(&tag.as_str()) || !self.is_playable_country(&tag) {
                continue;
            }
            let at_war = self.wars_of(&tag).next().is_some() || self.rebel_threats().contains(&tag);
            let limit = limits[&tag];
            let target = limit.saturating_mul(3).div_ceil(5);
            let count = regiments.get(&tag).copied().unwrap_or(0);
            let mut decision = PeaceAiDecision::new(tag.clone(), date);
            let government_trace = if date.day() == 1 {
                Some(self.manage_government_reform(
                    &tag,
                    date,
                    humans,
                    &mut decision,
                    sink.as_deref_mut(),
                ))
            } else {
                None
            };
            if date.day() == 1 {
                if let Some(cmd) = self.ai_militarization(&tag, date, humans) {
                    let _ = self.execute_with_seats(cmd, date, sink.as_deref_mut(), Some(humans));
                }
                if let Some(cmd) = self.ai_free_policy(&tag, date, humans) {
                    let _ = self.execute_with_seats(cmd, date, sink.as_deref_mut(), Some(humans));
                }
                if !at_war {
                    self.manage_cultures_and_trade(&tag, date, humans, sink.as_deref_mut());
                }
                let threatened = self.disasters.active.contains_key(&tag)
                    || self
                        .disasters
                        .progress
                        .get(&tag)
                        .is_some_and(|p| p.values().any(|&v| v >= 50_000));
                if threatened
                    && self.countries[&tag].stability < 1
                    && self
                        .quote_stability(&tag)
                        .is_ok_and(|cost| cost <= self.countries[&tag].monarch_power.adm)
                {
                    decision.order(self, PeaceAiAction::BoostStability, sink.as_deref_mut());
                }
                self.choose_age_rewards(&mut decision, humans, sink.as_deref_mut());
                self.manage_parliament(&tag, date, humans, sink.as_deref_mut());
                self.manage_celestial(&tag, date, humans, at_war, sink.as_deref_mut());
                if !at_war
                    && !threatened
                    && let Some(order) = self.celestial_reform_order(&tag, date, humans)
                {
                    let _ = self.execute_with_seats(order, date, sink.as_deref_mut(), Some(humans));
                }
            }
            for mission_id in rewards.remove(&tag).unwrap_or_default() {
                decision.order_with_seats(
                    self,
                    PeaceAiAction::CompleteMission { mission_id },
                    sink.as_deref_mut(),
                    Some(humans),
                );
            }
            self.manage_domestic_affairs(
                &mut decision,
                at_war,
                limit,
                &mut budget,
                sink.as_deref_mut(),
            );
            if !at_war && self.countries[&tag].finances.bankrupt_until().is_none() {
                if date.day() == 1 {
                    if date.month() == assessment_month
                        && let Some(cmd) = self
                            .ai_centralize_state(&tag, date, humans)
                            .or_else(|| self.ai_infrastructure(&tag, humans))
                    {
                        let _ =
                            self.execute_with_seats(cmd, date, sink.as_deref_mut(), Some(humans));
                    }
                    if let Some(province) = self.ai_colony_target(&tag, date) {
                        if self.native_policy(&tag).is_none()
                            && let Some(policy) = crate::NativePolicy::ALL
                                .into_iter()
                                .find(|&p| self.native_policy_cost(&tag, p) == Ok(0))
                        {
                            decision.order(
                                self,
                                PeaceAiAction::SetNativePolicy { policy },
                                sink.as_deref_mut(),
                            );
                        }
                        decision.order(
                            self,
                            PeaceAiAction::SendColonist { province },
                            sink.as_deref_mut(),
                        );
                    }
                    let reserve = (-budget.monthly().balance()).max(Money::ZERO);
                    let rules = self.institution_rules.clone();
                    for def in &rules.definitions {
                        if let Ok(cost) = self.quote_embrace_institution(&tag, &def.id, date)
                            && self.countries[&tag].finances.treasury() >= cost + reserve
                        {
                            decision.order(
                                self,
                                PeaceAiAction::EmbraceInstitution {
                                    institution: def.id.clone(),
                                },
                                sink.as_deref_mut(),
                            );
                        }
                    }
                }
                for branch in crate::TECHNOLOGY_BRANCHES {
                    if let Ok(quote) = self.quote_technology(&tag, branch, date)
                        && quote.shortfall() == 0
                        // Paying early is useful for near-term MIL strength, or when
                        // a country's pool is almost full and future income would be lost.
                        && (quote.ahead_years == 0
                            || (branch == crate::MonarchPowerKind::Mil && quote.ahead_years <= 2)
                            || quote.available + 12 >= self.countries[&tag].monarch_power.cap)
                    {
                        decision.order(
                            self,
                            PeaceAiAction::AdvanceTechnology {
                                branch,
                                level: quote.next_level,
                                quoted_cost: quote.cost,
                            },
                            sink.as_deref_mut(),
                        );
                    }
                }
                self.invest_in_ideas(&mut decision, sink.as_deref_mut());
                let budget = budget.monthly();
                self.invest_in_production(&mut decision, &budget);
                let declared_war = if let Some(armies) = &strategic_armies
                    && let Some(action) = self
                        .choose_war_target_with_allies(&tag, humans, date, opening, target, armies)
                {
                    let before = decision.actions.len();
                    decision.order_with_seats(self, action, sink.as_deref_mut(), Some(humans));
                    decision.actions.len() > before
                } else {
                    false
                };
                // The annual power sample predates refits. If we actually declare,
                // keep those regiments ready and reconsider the models in peacetime.
                if !declared_war {
                    self.choose_land_models(&mut decision);
                }
                // Add one siege gun to an existing army when the budget can sustain it.
                let mut forecast = std::cell::OnceCell::new();
                let bought_gun = count > 0
                    && count < limit
                    && !artillery.contains(&tag)
                    && self
                        .country_military(&tag)
                        .and_then(|military| military.unit(UnitKind::Artillery))
                        .is_some()
                    && self.recruit_standing_army(
                        &mut decision,
                        UnitKind::Artillery,
                        &budget,
                        &mut forecast,
                    );
                if !bought_gun && count < target {
                    self.recruit_standing_army(
                        &mut decision,
                        UnitKind::Infantry,
                        &budget,
                        &mut forecast,
                    );
                }
                if declared_war {
                    self.set_fiscal_posture(&mut decision, false);
                }
            }
            if date.day() == 1 {
                let months = (12 + u32::from(assessment_month) - u32::from(date.month())) % 12;
                let preparing = months <= self.military.guard_rules.stop_months
                    && self.owned_land.get(&tag).is_some_and(|ids| {
                        ids.iter().any(|&id| self.has_foreign_neighbor(id, &tag))
                    });
                self.ai_army_drill(
                    &tag,
                    date,
                    at_war || preparing || self.wars_of(&tag).next().is_some(),
                );
            }
            if !at_war
                && date.day() == 1
                && date.month() == assessment_month
                && (!self.diplomacy.alliances.is_empty()
                    || !self.diplomacy.opinions.is_empty()
                    || !self.diplomacy.diplomats.is_empty()
                    || !self.diplomacy.claims.is_empty()
                    || !self.diplomacy.coalitions.is_empty()
                    || !self.diplomacy.subjects.is_empty())
                && decision.actions.iter().all(|action| {
                    matches!(
                        action,
                        PeaceAiAction::ArmyMaintenance { .. }
                            | PeaceAiAction::FortMothballed { .. }
                            | PeaceAiAction::RepayLoan { .. }
                            | PeaceAiAction::StartCoring { .. }
                            | PeaceAiAction::StartConversion { .. }
                            | PeaceAiAction::StartCultureConversion { .. }
                            | PeaceAiAction::SetMerchant { .. }
                            | PeaceAiAction::SetNativePolicy { .. }
                            | PeaceAiAction::SendColonist { .. }
                            | PeaceAiAction::CompleteMission { .. }
                            | PeaceAiAction::EmbraceInstitution { .. }
                            | PeaceAiAction::AdvanceTechnology { .. }
                            | PeaceAiAction::SelectIdeaGroup { .. }
                            | PeaceAiAction::BuyIdea { .. }
                            | PeaceAiAction::BoostStability
                            | PeaceAiAction::UnlockAgeAbility { .. }
                            | PeaceAiAction::StartGoldenAge
                            | PeaceAiAction::StartConstruction { .. }
                            | PeaceAiAction::StartRecruitment { .. }
                            | PeaceAiAction::SelectLandUnit { .. }
                    )
                })
            {
                let trace = self.plan_diplomacy(&mut decision, date, sink.as_deref_mut());
                if self.ai_trace_enabled() {
                    decision.trace = Some(trace);
                }
            }
            if self.ai_trace_enabled() {
                let trace = decision.trace.get_or_insert_with(PeaceAiTrace::default);
                trace.government = government_trace;
            }
            if !decision.actions.is_empty() || decision.trace.is_some() {
                decisions.push(decision);
            }
        }
        decisions
    }

    /// 月度改革 AI：只在最早缺失层内从可负担候选中按权重确定性选择并提交一层。
    pub fn ai_militarization(&self, tag: &str, date: GameDate, humans: &[&str]) -> Option<Command> {
        let country = self.country(tag)?;
        let mechanic = "militarization_mechanic";
        let action = "boost_militarization";
        if humans.contains(&tag)
            || self.has_government_mechanic_at(tag, mechanic, date, Some(humans)) != Some(true)
        {
            return None;
        }
        let ai = self
            .government_rules()
            .mechanic(mechanic)?
            .interaction(action)?
            .ai_chance
            .as_ref()?;
        let (weight, uncertain) = government_ai_weight(
            &Evaluator::new(self, date, Some(humans)),
            &ScopeContext::country(tag),
            ai,
        );
        if weight == 0
            || uncertain
            || self
                .owned_land_provinces(tag)
                .flat_map(|id| self.foreign_neighbors(id, tag))
                .any(|other| {
                    self.country(other)
                        .and_then(|c| c.mil_tech)
                        .zip(country.mil_tech)
                        .is_some_and(|(other, ours)| other > ours)
                })
        {
            return None;
        }
        let quote = self
            .quote_government_interaction(tag, mechanic, action, date, Some(humans))
            .ok()?;
        if !quote.available {
            return None;
        }
        Some(Command::UseGovernmentInteraction {
            country: tag.into(),
            mechanic_id: mechanic.into(),
            interaction_id: action.into(),
            expected: quote.expected?,
        })
    }

    fn ai_free_policy(&self, tag: &str, date: GameDate, humans: &[&str]) -> Option<Command> {
        if self.country(tag)?.idea_groups().len() < 2 {
            return None;
        }
        let facts = self.policy_gate_facts(tag);
        self.script_catalog
            .policy_rules
            .definitions
            .values()
            .filter(|def| {
                def.is_executable() && def.evaluate_allow(&facts) == crate::script::TriBool::True
            })
            .filter_map(|def| {
                let score = def
                    .modifiers
                    .iter()
                    .filter_map(|m| Some(modifier_utility(m.target?, m.value?)))
                    .sum::<i64>();
                if score <= 0 {
                    return None;
                }
                let q = self.quote_policy(tag, &def.id, true, date, Some(humans));
                let expected = q.expected?;
                (q.available && expected.charge_now == 0 && expected.used < expected.free)
                    .then_some((
                        score,
                        Command::SetPolicy {
                            country: tag.into(),
                            policy_id: def.id.clone(),
                            active: true,
                            expected,
                        },
                    ))
            })
            .max_by_key(|(score, _)| *score)
            .map(|(_, cmd)| cmd)
    }

    fn manage_government_reform(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
        decision: &mut PeaceAiDecision,
        sink: Option<&mut EventSink>,
    ) -> GovernmentAiTrace {
        let mut trace = GovernmentAiTrace::default();
        let trace_enabled = self.ai_trace_enabled();
        if !self.has_government_content() {
            trace.skipped.push("no_content".to_owned());
            return trace;
        }
        let Some(country) = self.country(tag) else {
            trace.skipped.push("no_country".to_owned());
            return trace;
        };
        trace.balance_before_milli = Some(country.reform_progress_milli);
        let Some(government) = country.government.clone() else {
            trace.skipped.push("no_government".to_owned());
            return trace;
        };
        if self.owned_land_provinces(tag).next().is_none() {
            trace.skipped.push("no_land".to_owned());
            return trace;
        }
        let (tier_index, tier_key, tier_reforms) = {
            let rules = self.government_rules();
            let Some(def) = rules.government(&government.kind) else {
                trace.skipped.push("unknown_government".to_owned());
                return trace;
            };
            let Some(tier_index) =
                (0..def.tiers.len()).find(|&index| government.tier_occupant(index).is_none())
            else {
                trace.skipped.push("no_next_tier".to_owned());
                return trace;
            };
            let tier = &def.tiers[tier_index];
            (tier_index, tier.name.clone(), tier.reforms.clone())
        };
        trace.tier_index = Some(tier_index);
        trace.tier_key = Some(tier_key.clone());
        let Some(next) = self.quote_government_next_tier(tag, date) else {
            trace.skipped.push("next_tier_unavailable".to_owned());
            return trace;
        };
        trace.cost_milli = next.cost_milli;
        trace.action_kind = next.action;
        if let Some(block) = next.reason {
            trace
                .skipped
                .push(format!("next_tier:{}", block.error_code()));
            return trace;
        }
        let Some(next_cost) = next.cost_milli else {
            trace.skipped.push("next_tier_cost_missing".to_owned());
            return trace;
        };
        if !next.affordable {
            trace.skipped.push("not_affordable".to_owned());
            return trace;
        }
        let mut evaluated: Vec<(u64, usize, String, crate::GovernmentReformQuote)> = Vec::new();
        let mut visible = 0usize;
        let mut available_count = 0usize;
        let mut positive_count = 0usize;
        {
            let eval = Evaluator::new(self, date, Some(humans));
            let scope = ScopeContext::country(tag);
            let rules = self.government_rules();
            let mut seen = BTreeSet::new();
            for (declaration_index, reform_id) in tier_reforms.iter().enumerate() {
                if !seen.insert(reform_id.as_str()) {
                    continue;
                }
                let Some(reform) = rules.reform(reform_id) else {
                    continue;
                };
                if eval.eval_tri(&scope, &reform.potential) != TriBool::True {
                    continue;
                }
                let quote = self.quote_government_reform(tag, reform_id, date, Some(humans));
                if quote.hidden {
                    continue;
                }
                visible += 1;
                let mut candidate = GovernmentAiCandidateTrace {
                    id: reform_id.clone(),
                    weight_milli: None,
                    eligible: false,
                    error_code: quote.error_code().map(str::to_owned),
                };
                let actionable = quote.available
                    && matches!(
                        quote.action,
                        Some(GovernmentReformAction::Select | GovernmentReformAction::Advance)
                    )
                    && quote.tier_index == Some(tier_index);
                if actionable {
                    available_count += 1;
                    let (weight, conservative) = government_ai_weight(&eval, &scope, &reform.ai);
                    candidate.weight_milli = Some(weight);
                    if conservative {
                        candidate.error_code = Some("government.ai_unknown_zero_weight".to_owned());
                    } else if weight == 0 {
                        candidate.error_code = Some("government.ai_zero_weight".to_owned());
                    } else {
                        candidate.eligible = true;
                        candidate.error_code = None;
                        positive_count += 1;
                        evaluated.push((weight, declaration_index, reform_id.clone(), quote));
                    }
                } else if quote.available {
                    candidate.error_code = Some("government.ai_unexpected_action".to_owned());
                }
                if trace_enabled {
                    trace.candidates.push(candidate);
                }
            }
        }
        evaluated.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| left.2.cmp(&right.2))
        });
        if let Some((_, _, selected_id, quote)) = evaluated.into_iter().next() {
            trace.selected = Some(selected_id.clone());
            let action = PeaceAiAction::EnactGovernmentReform {
                reform_id: selected_id.clone(),
                tier_index,
                expected_government: quote.expected_government.clone(),
                expected_current: quote.expected_current.clone(),
                expected_cost_milli: quote.expected_cost_milli,
            };
            match decision.commit_order(self, action, sink, Some(humans)) {
                Ok(committed) => {
                    trace.charged_milli = quote.cost_milli;
                    trace.balance_after_milli = self
                        .country(tag)
                        .map(|country| country.reform_progress_milli);
                    decision.actions.push(committed);
                }
                Err(error) => {
                    trace.skipped.push(format!("apply:{}", error.error_code()));
                    self.push_government_diagnostic(
                        tag,
                        date,
                        "government.ai_apply_failed",
                        format!(
                            "tier={tier_index} tier_key={tier_key} reform={selected_id} error={}",
                            error.error_code()
                        ),
                    );
                }
            }
            return trace;
        }
        let code = if visible == 0 {
            "government.ai_no_visible_candidate"
        } else if available_count == 0 {
            "government.ai_all_candidates_unavailable"
        } else {
            "government.ai_no_positive_weight"
        };
        trace.skipped.push(code.to_owned());
        self.push_government_diagnostic(
            tag,
            date,
            code,
            format!(
                "tier={tier_index} tier_key={tier_key} balance_milli={} cost_milli={next_cost} visible={visible} available={available_count} positive={positive_count}",
                trace.balance_before_milli.unwrap_or(0),
            ),
        );
        trace
    }

    fn choose_age_rewards(
        &mut self,
        decision: &mut PeaceAiDecision,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
    ) {
        use crate::script::{Evaluator, ScopeContext};
        let tag = decision.country.as_str();
        let Some(age) = self.current_age_def() else {
            return;
        };
        let state = self.ages.countries.get(tag);
        if state.map_or(0, |s| s.splendor) >= self.age_rules.ability_cost {
            let eval = Evaluator::new(self, decision.date, Some(humans));
            let scope = ScopeContext::country(tag);
            // max_by_key returns the last maximum, so visit declarations backwards.
            let choice = age
                .abilities
                .iter()
                .rev()
                .filter(|a| {
                    !state.is_some_and(|s| s.abilities.contains(&a.id))
                        && eval.eval_bool(&scope, &a.allow)
                })
                .map(|a| (eval.eval_weight_milli(&scope, &a.ai_will_do), &a.id))
                .filter(|(weight, _)| *weight > 0)
                .max_by_key(|(weight, _)| *weight)
                .map(|(_, id)| id.clone());
            if let Some(ability_id) = choice {
                decision.order_with_seats(
                    self,
                    PeaceAiAction::UnlockAgeAbility { ability_id },
                    sink.as_deref_mut(),
                    Some(humans),
                );
            }
        }
        let tag = decision.country.as_str();
        if self
            .ages
            .countries
            .get(tag)
            .is_some_and(|s| !s.has_had_golden_age && s.completed_objectives.len() >= 3)
            && (self.age_rules.definitions[0].id != self.ages.current_age
                || self.wars_of(tag).next().is_some()
                || self
                    .owned_land_provinces(tag)
                    .map(|id| self.provinces[&id].development.total().unwrap_or(0))
                    .sum::<u64>()
                    >= 200)
        {
            decision.order(self, PeaceAiAction::StartGoldenAge, sink);
        }
    }

    fn preferred_casus_belli(&self, attacker: &str, defender: &str) -> Option<CasusBelli> {
        let available = self.available_casus_belli(attacker, defender);
        available
            .iter()
            .find(|cb| {
                matches!(
                    cb,
                    CasusBelli::ClaimThrone
                        | CasusBelli::RestoreUnion
                        | CasusBelli::Reconquest { .. }
                )
            })
            .copied()
            .or_else(|| {
                available
                    .iter()
                    .find(|cb| matches!(cb, CasusBelli::Conquest { .. }))
                    .copied()
            })
            .or_else(|| {
                available.into_iter().find(|cb| {
                    matches!(
                        cb,
                        CasusBelli::ImperialBan { .. }
                            | CasusBelli::Excommunication
                            | CasusBelli::Crusade
                            | CasusBelli::ColonialIndependence
                            | CasusBelli::NoCb
                    )
                })
            })
    }

    fn declare_war_with_allies(
        &mut self,
        attacker: &str,
        defender: &str,
        allies: &[String],
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Option<PeaceAiAction> {
        let cb = self.preferred_casus_belli(attacker, defender)?;
        self.execute_with_seats(
            Command::DeclareWarWithOptions {
                attacker: attacker.to_owned(),
                defender: defender.to_owned(),
                cb: Some(cb),
                call_allies: Vec::new(),
            },
            date,
            sink.as_deref_mut(),
            humans,
        )
        .ok()?;
        let war_id = self.war_between(attacker, defender)?.id();
        let mut accepted = Vec::new();
        for ally in allies {
            let quote = self.quote_call_to_arms(war_id, attacker, ally, date);
            if quote.accepted
                && self
                    .execute_with_events(
                        Command::CallToArms {
                            war_id,
                            caller: attacker.to_owned(),
                            ally: ally.clone(),
                        },
                        date,
                        sink.as_deref_mut(),
                    )
                    .is_ok()
            {
                accepted.push(ally.clone());
            }
        }
        Some(if accepted.is_empty() {
            PeaceAiAction::DeclareWar {
                defender: defender.to_owned(),
            }
        } else {
            PeaceAiAction::DeclareWarWithAllies {
                defender: defender.to_owned(),
                allies: accepted,
            }
        })
    }

    fn group_power(&self, root: &str, armies: &BTreeMap<String, (u64, u64)>) -> u64 {
        armies
            .iter()
            .filter(|(country, _)| {
                country.as_str() == root || self.diplomacy.subject_group_contains(country, root)
            })
            .map(|(_, (_, power))| *power)
            .sum()
    }

    fn plan_diplomacy(
        &mut self,
        decision: &mut PeaceAiDecision,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> PeaceAiTrace {
        let tag = decision.country.clone();
        let mut trace = PeaceAiTrace::default();
        let rules = self.diplomacy_rules.clone();
        let vassals: Vec<String> = self
            .diplomacy
            .subjects
            .iter()
            .filter(|(_, tie)| tie.overlord == tag && self.annexation_subject_years(tie).is_some())
            .map(|(subject, _)| subject.clone())
            .collect();
        let penalty_active = self
            .diplomacy
            .annexed_subject_penalties
            .get(&tag)
            .is_some_and(|&until| date < until);
        let can_start_annexation_base = self.wars_of(&tag).next().is_none()
            && !penalty_active
            && self
                .country(&tag)
                .is_some_and(|country| country.monarch_power.dip >= 200);
        if can_start_annexation_base {
            let mut remaining = vassals.clone();
            loop {
                let candidate = remaining
                    .iter()
                    .filter_map(|vassal| {
                        let quote = self.quote_diplomatic_action(
                            &tag,
                            vassal,
                            crate::DiplomaticAction::StartAnnexation,
                            date,
                        );
                        (quote.allowed && quote.accepted).then(|| {
                            (
                                self.liberty_desire(vassal).unwrap_or(u8::MAX),
                                vassal.clone(),
                            )
                        })
                    })
                    .min();
                let Some((_, target)) = candidate else {
                    break;
                };
                decision.order(
                    self,
                    PeaceAiAction::StartAnnexation {
                        target: target.clone(),
                    },
                    sink.as_deref_mut(),
                );
                let started = matches!(
                    decision.actions.last(),
                    Some(PeaceAiAction::StartAnnexation { target: started }) if *started == target
                );
                remaining.retain(|vassal| vassal != &target);
                if !started {
                    continue;
                }
                let improving = self
                    .diplomacy
                    .diplomat_pool(&tag)
                    .tasks()
                    .iter()
                    .any(|task| {
                        matches!(
                            task,
                            crate::DiplomatTask::ImprovingRelations { target: assigned }
                                if assigned == &target
                        )
                    });
                if improving {
                    decision.order(
                        self,
                        PeaceAiAction::RecallDiplomat { target },
                        sink.as_deref_mut(),
                    );
                }
            }
            let blocked: Vec<String> = vassals
                .iter()
                .filter(|vassal| {
                    self.annexation_start_error(&tag, vassal, date).is_ok()
                        && !self.diplomacy.annexations.contains_key(*vassal)
                })
                .cloned()
                .collect();
            if !blocked.is_empty() {
                let pool = self.diplomacy.diplomat_pool(&tag);
                let mut improving_targets: Vec<String> = pool
                    .tasks()
                    .iter()
                    .filter_map(|task| match task {
                        crate::DiplomatTask::ImprovingRelations { target } => Some(target.clone()),
                        _ => None,
                    })
                    .collect();
                improving_targets.sort();
                let recall_target = improving_targets
                    .iter()
                    .find(|target| blocked.contains(target))
                    .cloned()
                    .or_else(|| improving_targets.first().cloned());
                if let Some(target) = recall_target {
                    decision.order(
                        self,
                        PeaceAiAction::RecallDiplomat { target },
                        sink.as_deref_mut(),
                    );
                }
            }
        }
        let mut mature_targets: Vec<(i32, String)> = vassals
            .iter()
            .filter_map(|vassal| {
                let tie = self.diplomacy.subject(vassal)?;
                let years = self.annexation_subject_years(tie)?;
                let prep_months = u32::from(years.saturating_sub(2)) * 12;
                let mature = tie.established_on.is_none_or(|since| {
                    since
                        .checked_add_months(prep_months)
                        .is_some_and(|ready| date >= ready)
                });
                if !mature {
                    return None;
                }
                let opinion = self.opinion_milli(vassal, &tag)?;
                (opinion < rules.annex_min_opinion.saturating_mul(1000))
                    .then(|| (opinion, vassal.clone()))
            })
            .collect();
        mature_targets.sort();
        for (_, vassal) in mature_targets {
            let quote = self.quote_diplomatic_action(
                &tag,
                &vassal,
                crate::DiplomaticAction::SendImproveRelations,
                date,
            );
            if quote.allowed && quote.accepted {
                decision.order(
                    self,
                    PeaceAiAction::SendImproveRelations { target: vassal },
                    sink.as_deref_mut(),
                );
                break;
            }
        }
        let neighbors: BTreeSet<String> = self
            .owned_land
            .get(&tag)
            .into_iter()
            .flatten()
            .flat_map(|id| self.foreign_neighbors(*id, &tag))
            .map(str::to_owned)
            .collect();
        let mut candidates: Vec<_> = neighbors.into_iter().collect();
        candidates.sort();
        if self.diplomacy.used_relation_slots(&tag) > self.relation_slots(&tag) {
            let weakest_alliance = self
                .countries
                .keys()
                .filter(|target| target.as_str() != tag)
                .filter(|target| self.diplomacy.allied(&tag, target))
                .min_by_key(|target| {
                    (
                        self.opinion_milli(&tag, target).unwrap_or(i32::MAX),
                        (*target).clone(),
                    )
                })
                .cloned();
            if let Some(target) = weakest_alliance {
                let quote = self.quote_diplomatic_action(
                    &tag,
                    &target,
                    crate::DiplomaticAction::BreakAlliance,
                    date,
                );
                if quote.allowed && quote.accepted {
                    decision.order(
                        self,
                        PeaceAiAction::BreakAlliance { target },
                        sink.as_deref_mut(),
                    );
                } else {
                    trace
                        .skipped
                        .push(format!("{target}:break_alliance_refused"));
                }
            }
        }
        for target in &candidates {
            trace.evaluated_targets.push(target.clone());
            if self.diplomacy.allied(&tag, target) {
                trace.skipped.push(format!("{target}:already_allied"));
                continue;
            }
            let quote = self.quote_diplomatic_action(
                &tag,
                target,
                crate::DiplomaticAction::OfferAlliance,
                date,
            );
            if quote.allowed
                && quote.accepted
                && self.diplomacy.used_relation_slots(&tag) < self.relation_slots(&tag)
            {
                decision.order(
                    self,
                    PeaceAiAction::OfferAlliance {
                        target: target.clone(),
                    },
                    sink.as_deref_mut(),
                );
                break;
            } else {
                trace.skipped.push(format!("{target}:alliance_refused"));
            }
        }
        if !decision
            .actions
            .iter()
            .any(|action| matches!(action, PeaceAiAction::OfferAlliance { .. }))
        {
            for target in &candidates {
                let quote = self.quote_diplomatic_action(
                    &tag,
                    target,
                    crate::DiplomaticAction::SendImproveRelations,
                    date,
                );
                if quote.allowed && quote.accepted {
                    decision.order(
                        self,
                        PeaceAiAction::SendImproveRelations {
                            target: target.clone(),
                        },
                        sink.as_deref_mut(),
                    );
                    break;
                }
            }
        }
        if !decision
            .actions
            .iter()
            .any(|action| matches!(action, PeaceAiAction::SendImproveRelations { .. }))
        {
            'outer: for target in &candidates {
                let target_land: Vec<u32> = self
                    .owned_land
                    .get(target)
                    .into_iter()
                    .flatten()
                    .copied()
                    .collect();
                for id in target_land {
                    if self.land_neighbors(id).is_some_and(|neighbors| {
                        neighbors.keys().any(|neighbor| {
                            self.province(*neighbor).and_then(|p| p.owner.as_deref())
                                == Some(tag.as_str())
                        })
                    }) && self
                        .execute_with_events(
                            Command::FabricateClaim {
                                country: tag.clone(),
                                target: target.clone(),
                                province: id,
                            },
                            date,
                            sink.as_deref_mut(),
                        )
                        .is_ok()
                    {
                        decision.actions.push(PeaceAiAction::FabricateClaim {
                            target: target.clone(),
                            province: id,
                        });
                        break 'outer;
                    }
                }
            }
        }
        for target in candidates {
            if self.diplomacy.aggressive_expansion_milli(&tag, &target)
                >= crate::diplomacy::COALITION_JOIN_AE_MILLI
                && self
                    .opinion_milli(&tag, &target)
                    .is_some_and(|opinion| opinion < 0)
                && self
                    .execute_with_events(
                        Command::JoinCoalition {
                            country: tag.clone(),
                            target: target.clone(),
                        },
                        date,
                        sink.as_deref_mut(),
                    )
                    .is_ok()
            {
                decision
                    .actions
                    .push(PeaceAiAction::JoinCoalition { target });
                break;
            }
        }
        trace
    }

    fn invest_in_ideas(
        &mut self,
        decision: &mut PeaceAiDecision,
        mut sink: Option<&mut EventSink>,
    ) {
        let tag = decision.country.clone();
        let score = |idea: &crate::Idea| -> i64 {
            idea.effects
                .iter()
                .map(|effect| modifier_utility(effect.key, effect.value))
                .sum()
        };
        let reserve = |world: &World, branch, date| {
            world
                .quote_technology(&tag, branch, date)
                .ok()
                .filter(|quote| quote.ahead_years <= 1)
                .map_or(0, |quote| quote.cost)
        };
        if self.idea_group_slots(&tag).unwrap_or(0) as usize
            > self.countries[&tag].idea_groups().len()
        {
            let power = &self.countries[&tag].monarch_power;
            let candidate = self
                .idea_rules()
                .groups
                .iter()
                .filter_map(|(id, group)| {
                    self.quote_idea_group(&tag, id).ok()?;
                    let utility = group.ideas.iter().map(score).sum::<i64>() + score(&group.bonus);
                    let available = match group.branch {
                        crate::MonarchPowerKind::Adm => power.adm,
                        crate::MonarchPowerKind::Dip => power.dip,
                        crate::MonarchPowerKind::Mil => power.mil,
                    };
                    (utility > 0
                        && available
                            >= self.idea_cost(&tag).saturating_add(reserve(
                                self,
                                group.branch,
                                decision.date,
                            )))
                    .then_some((utility, Reverse(id)))
                })
                .max();
            if let Some((_, Reverse(group))) = candidate {
                decision.order(
                    self,
                    PeaceAiAction::SelectIdeaGroup {
                        group: group.clone(),
                    },
                    sink.as_deref_mut(),
                );
            }
        }
        let purchase = self.countries[&tag].idea_groups().iter().find_map(|slot| {
            let idea = self
                .idea_rules()
                .groups
                .get(&slot.group)?
                .ideas
                .get(slot.purchased)?;
            let quote = self.quote_idea(&tag, &slot.group, &idea.id).ok()?;
            (quote.available
                >= quote
                    .cost
                    .saturating_add(reserve(self, quote.branch, decision.date)))
            .then(|| PeaceAiAction::BuyIdea {
                group: slot.group.clone(),
                idea: idea.id.clone(),
                quoted_cost: quote.cost,
            })
        });
        if let Some(action) = purchase {
            decision.order(self, action, sink);
        }
    }

    fn manage_domestic_affairs(
        &mut self,
        decision: &mut PeaceAiDecision,
        at_war: bool,
        limit: u64,
        budget: &mut AnnualBudget,
        mut sink: Option<&mut EventSink>,
    ) {
        let tag = decision.country.clone();
        if !at_war
            && (budget.monthly().balance() < Money::ZERO
                || !self.countries[&tag].finances.loans().is_empty())
        {
            self.set_fiscal_posture(decision, true);
            self.refresh_operating_costs(&tag, limit, budget);
        }
        let finances = &self.countries[&tag].finances;
        if let Some(loan) = finances
            .loans()
            .iter()
            .min_by_key(|loan| (loan.due_on, loan.id))
            && finances.treasury() >= loan.principal + expenses(&budget.monthly()) * Money::from(3)
        {
            decision.order(
                self,
                PeaceAiAction::RepayLoan { loan_id: loan.id },
                sink.as_deref_mut(),
            );
            self.refresh_operating_costs(&tag, limit, budget);
        }

        let mut non_core: Vec<_> = self.owned_land[&tag]
            .iter()
            .copied()
            .filter(|id| {
                let p = &self.provinces[id];
                p.controller.as_deref() == Some(&tag)
                    && p.coring.is_none()
                    && !p.cores.contains(&tag)
            })
            .collect();
        non_core.sort_by_key(|id| (Reverse(self.provinces[id].development.total()), *id));
        for province in non_core {
            if self
                .quote_coring(&tag, province, decision.date)
                .is_ok_and(|quote| quote.paid_adm <= self.countries[&tag].monarch_power.adm)
            {
                decision.order(self, PeaceAiAction::StartCoring { province }, None);
            }
        }
        if let Some(province) = self.best_conversion(
            &tag,
            decision.date,
            expenses(&budget.monthly()) * Money::from(3),
        ) {
            decision.order(
                self,
                PeaceAiAction::StartConversion { province },
                sink.as_deref_mut(),
            );
            self.refresh_operating_costs(&tag, limit, budget);
        }
        if let Some(province) = self.best_culture_conversion(&tag, decision.date) {
            decision.order(
                self,
                PeaceAiAction::StartCultureConversion { province },
                sink.as_deref_mut(),
            );
        }
        let country = &self.countries[&tag];
        if country.stability < 0
            && self
                .quote_stability(&tag)
                .is_ok_and(|cost| cost <= country.monarch_power.adm)
        {
            decision.order(self, PeaceAiAction::BoostStability, sink);
        }
    }

    fn set_fiscal_posture(&mut self, decision: &mut PeaceAiDecision, economize: bool) {
        let tag = &decision.country;
        let ratio_permille = if economize { 500 } else { 1_000 };
        let change_ratio =
            self.countries[tag].finances.army_maintenance_permille() != ratio_permille;
        let forts: Vec<_> = self
            .owned_land
            .get(tag)
            .into_iter()
            .flatten()
            .copied()
            .filter(|id| {
                let province = &self.provinces[id];
                province.controller.as_deref() == Some(tag)
                    && province.fort_mothballed != economize
                    && self.building_fort_levels(*id) > 0
                    && (!economize || !self.has_foreign_neighbor(*id, tag))
            })
            .collect();
        if change_ratio {
            decision.order(
                self,
                PeaceAiAction::ArmyMaintenance { ratio_permille },
                None,
            );
        }
        for province in forts {
            decision.order(
                self,
                PeaceAiAction::FortMothballed {
                    province,
                    mothballed: economize,
                },
                None,
            );
        }
    }

    fn foreign_neighbors<'a>(&'a self, id: u32, tag: &'a str) -> impl Iterator<Item = &'a str> {
        self.land_routes
            .get(&id)
            .into_iter()
            .flat_map(|routes| routes.keys())
            .filter_map(|neighbor| self.provinces[neighbor].owner.as_deref())
            .filter(move |&owner| owner != tag)
    }

    fn has_foreign_neighbor(&self, id: u32, tag: &str) -> bool {
        self.foreign_neighbors(id, tag).next().is_some()
    }

    fn invest_in_production(&mut self, decision: &mut PeaceAiDecision, budget: &MonthlyBudget) {
        let tag = &decision.country;
        let finances = &self.countries[tag].finances;
        if !finances.loans().is_empty() {
            return;
        }
        let cash = finances.treasury();
        let reserve = expenses(budget) * Money::from(6);
        let mut best = None;
        for &province in &self.owned_land[tag] {
            for building in ["temple", "workshop"] {
                if self
                    .quote_construction(tag, province, building, decision.date)
                    .is_ok_and(|quote| cash > quote.cost + reserve)
                {
                    let gain = self.annual_income_gain(province, building, tag);
                    if gain > Money::ZERO && best.is_none_or(|(largest, _, _)| gain > largest) {
                        best = Some((gain, province, building));
                    }
                }
            }
        }
        if let Some((_, province, building)) = best {
            decision.order(
                self,
                PeaceAiAction::StartConstruction {
                    province,
                    building: building.to_owned(),
                },
                None,
            );
        }
    }

    fn committed_regiments(&self) -> BTreeMap<String, u64> {
        let mut counts = BTreeMap::new();
        for army in self.army_rows().values() {
            *counts.entry(army.country.clone()).or_default() += army.regiments.len() as u64;
        }
        for recruitment in self.recruitments().values().flatten() {
            *counts.entry(recruitment.country.clone()).or_default() += 1;
        }
        counts
    }

    fn choose_land_models(&mut self, decision: &mut PeaceAiDecision) {
        let score = |unit: &crate::UnitCombat| {
            unit.offensive_fire
                + unit.defensive_fire
                + unit.offensive_shock
                + unit.defensive_shock
                + unit.offensive_morale
                + unit.defensive_morale
        };
        for kind in UnitKind::ALL {
            let Some(current) = self
                .country_military(&decision.country)
                .and_then(|m| m.unit(kind))
            else {
                continue;
            };
            let best = self
                .unit_models(&decision.country, kind)
                .filter(|model| score(&model.combat) > score(current))
                .max_by_key(|model| (score(&model.combat), model.level))
                .map(|model| model.name.clone());
            if let Some(unit) = best {
                decision.order(
                    self,
                    PeaceAiAction::SelectLandUnit {
                        unit_kind: kind,
                        unit,
                    },
                    None,
                );
            }
        }
    }

    fn recruit_standing_army(
        &mut self,
        decision: &mut PeaceAiDecision,
        kind: UnitKind,
        budget: &MonthlyBudget,
        forecast: &mut std::cell::OnceCell<MonthlyBudget>,
    ) -> bool {
        let tag = &decision.country;
        let country = &self.countries[tag];
        if !country.finances.loans().is_empty() || budget.balance() <= Money::ZERO {
            return false;
        }
        let best = self.owned_land[tag]
            .iter()
            .copied()
            .filter_map(self.ai_regiment(
                tag,
                kind,
                decision.date,
                || {
                    forecast.get_or_init(|| {
                        self.forecast_with_trade(tag, decision.date, self.trade_income(tag))
                    })
                },
                false,
            ))
            .min_by_key(|q| {
                (
                    q.class == super::revolution::guard::RegimentClass::Regular,
                    q.completes_on,
                    q.cost,
                    q.province,
                )
            });
        if let Some(quote) = best {
            // 一旦尝试下单，即使命令失败，后续步兵决策也重新读取世界。
            forecast.take();
            let previous = decision.actions.len();
            decision.order(
                self,
                PeaceAiAction::StartRecruitment {
                    class: quote.class,
                    province: quote.province,
                    unit_kind: kind,
                },
                None,
            );
            return decision.actions.len() > previous;
        }
        false
    }

    fn strategic_armies(&self) -> BTreeMap<String, (u64, u64)> {
        let mut armies = BTreeMap::<String, (u64, u64)>::new();
        for army in self.army_rows().values() {
            let stats = armies.entry(army.country.clone()).or_default();
            stats.0 += army.regiments.len() as u64;
            stats.1 = stats.1.saturating_add(self.army_power(army));
        }
        armies
    }

    fn choose_war_target_with_allies(
        &self,
        tag: &str,
        humans: &[&str],
        date: GameDate,
        opening: GameDate,
        target: u64,
        armies: &BTreeMap<String, (u64, u64)>,
    ) -> Option<PeaceAiAction> {
        let country = &self.countries[tag];
        if let Some(tie) = self.diplomacy.subject(tag) {
            let parent = &tie.overlord;
            if tie.kind != crate::SubjectKind::Colony
                || self.wars_of(parent).next().is_some()
                || self.liberty_desire(tag)? < self.diplomacy_rules.high_liberty_desire
                || self.declaration_error(tag, parent, date).is_err()
            {
                return None;
            }
            let power = self.group_power(tag, armies);
            return (power > 0 && power >= self.group_power(parent, armies).saturating_sub(power))
                .then(|| PeaceAiAction::DeclareWar {
                    defender: parent.clone(),
                });
        }
        let (regiments, _) = armies.get(tag).copied().unwrap_or_default();
        if regiments < target
            || country.stability < 0
            || !country.finances.loans().is_empty()
            || self.country_overextension_permille(tag) != Some(0)
        {
            return None;
        }
        let protect_humans = opening
            .checked_add_months(12)
            .is_none_or(|until| date < until);
        let neighbors: BTreeSet<_> = self.owned_land[tag]
            .iter()
            .flat_map(|&id| self.foreign_neighbors(id, tag))
            .collect();
        neighbors
            .into_iter()
            .filter_map(|enemy| {
                if (protect_humans && humans.contains(&enemy))
                    || self.declaration_error(tag, enemy, date).is_err()
                {
                    return None;
                }
                let cb = self
                    .ai_mandate_cb(tag, enemy, date, humans)
                    .or_else(|| self.preferred_casus_belli(tag, enemy))?;
                // 沿用宣战预演的实际参战名单。护教、保障与属国重叠时每国只计一次。
                let allies: Vec<_> = self.diplomacy.allies_of(tag).map(str::to_owned).collect();
                let war = self
                    .quote_declaration_with_humans(
                        tag,
                        enemy,
                        Some(cb),
                        &allies,
                        date,
                        Some(humans),
                    )
                    .ok()?
                    .war;
                let willing_allies: Vec<_> = allies
                    .into_iter()
                    .filter(|ally| {
                        war.attackers()
                            .get(ally)
                            .is_some_and(|p| p.role == crate::WarRole::Ally)
                    })
                    .collect();
                let power = |side| {
                    war.participants(side)
                        .keys()
                        .filter_map(|id| armies.get(id))
                        .map(|(_, p)| u128::from(*p))
                        .sum::<u128>()
                };
                let offensive_power = power(crate::WarSide::Attacker);
                let defensive_power = power(crate::WarSide::Defender);
                if offensive_power * 5 < defensive_power * 8 {
                    return None;
                }
                let defender = enemy.to_owned();
                let action = if let CasusBelli::TakeMandate { reign } = cb {
                    // 仅对实力达标的在位目标试算，避免为普通邻国复制世界。
                    if offensive_power == 0
                        || self
                            .plan_mandate_transfer(enemy, tag, date, Some(humans))
                            .is_err()
                    {
                        return None;
                    }
                    PeaceAiAction::DeclareMandateWar {
                        defender,
                        allies: willing_allies,
                        reign,
                    }
                } else if willing_allies.is_empty() {
                    PeaceAiAction::DeclareWar { defender }
                } else {
                    PeaceAiAction::DeclareWarWithAllies {
                        defender,
                        allies: willing_allies,
                    }
                };
                Some((
                    self.personality_war_score(tag, enemy, date, offensive_power, defensive_power),
                    enemy,
                    action,
                ))
            })
            .min_by_key(|(power, enemy, _)| (*power, *enemy))
            .map(|(_, _, action)| action)
    }
}

fn expenses(budget: &MonthlyBudget) -> Money {
    budget.army_maintenance
        + budget.advisor_salaries
        + budget.fort_maintenance
        + budget.state_maintenance
        + budget.loan_interest
        + budget.colony_maintenance
        + budget.missionary_maintenance
}

impl World {
    /// Evaluate the day's AI countries in tag order. Each country reads the
    /// latest grants and trade orders; merchant reassessment stays annual.
    pub(crate) fn direct_domestic_batch(
        &mut self,
        tags: &[String],
        humans: &[&str],
        date: GameDate,
        opening: GameDate,
        mut ledger: TradeLedger,
        mut sink: Option<&mut EventSink>,
    ) -> Vec<PeaceAiDecision> {
        let mut decisions = Vec::new();
        let rules = self.estate_rules.clone();
        let mut candidates = BTreeMap::new();
        for def in &rules.definitions {
            candidates.entry(def.id.as_str()).or_insert_with(|| {
                def.privileges
                    .iter()
                    .filter_map(|id| rules.privileges.get(id))
                    .filter(|p| {
                        p.estate_id == def.id
                            && estate_weight_upper_bound(&p.ai_will_do)
                                >= ESTATE_GRANT_MIN_WEIGHT_MILLI
                    })
                    .collect::<Vec<_>>()
            });
        }
        let reassess_merchants = date.month() == opening.month() % 12 + 1;
        for tag in tags {
            if humans.contains(&tag.as_str()) || !self.is_playable_country(tag) {
                continue;
            }
            self.fill_ai_rivals(tag, date);
            self.manage_estates(
                tag,
                date,
                humans,
                &candidates,
                &mut ledger,
                sink.as_deref_mut(),
            );
            if let Some(command) = self.company_order(tag, date, &mut ledger) {
                let _ = self.execute_in_batch(
                    command,
                    date,
                    sink.as_deref_mut(),
                    Some(humans),
                    Some(&mut ledger),
                );
                continue;
            } else if !self.companies.members.is_empty()
                && !self.trade_company_rules().investments.is_empty()
                && self
                    .companies
                    .members
                    .values()
                    .any(|owners| owners.contains_key(tag))
                && let Some(budget) = self.country_monthly_budget(tag)
                && let Some(order) = self.best_company_investment(
                    tag,
                    humans,
                    expenses(&budget) * Money::from(6),
                    date,
                )
                && self
                    .commit_investments(tag, &order, date, &mut ledger)
                    .is_ok()
            {
                continue;
            } else if let Some((node, id)) = self.best_trading_policy(tag, date) {
                let previous = self.change_log.revision;
                if self
                    .set_trading_policy(tag, &node, &id, date, false)
                    .is_ok()
                {
                    ledger.local_committed(self, previous, &[&node], &[], &[]);
                    continue;
                }
            }
            if reassess_merchants
                && let Some((node, assignment)) = self.best_merchant_order(tag, &mut ledger)
            {
                let previous = self.change_log.revision;
                let mut decision = PeaceAiDecision::new(tag.clone(), date);
                decision.order(
                    self,
                    PeaceAiAction::SetMerchant { node, assignment },
                    sink.as_deref_mut(),
                );
                if let Some(PeaceAiAction::SetMerchant { node, .. }) = decision.actions.first() {
                    ledger.merchant_committed(self, previous, tag, node);
                    decisions.push(decision);
                }
            }
        }
        decisions
    }

    /// Compare the marginal value of a change with keeping the current order.
    /// The BTree iteration order breaks ties only between strict improvements.
    fn best_trading_policy(&self, actor: &str, date: GameDate) -> Option<(String, String)> {
        let rules = self.trading_policy_rules();
        if rules.policies.is_empty() {
            return None;
        }
        let scores = rules.scores;
        let country = self.country(actor)?;
        let can_spread = country
            .religion
            .as_deref()
            .and_then(|faith| self.script_faith_group(faith))
            .and_then(|group| self.script_catalog.faith_rules.group(group))
            .and_then(|g| g.ai_will_propagate_through_trade)
            == Some(true);
        let mut best = None;
        let mut gain = (0, 0);
        for node in country.merchants.keys() {
            let Some(slots) = self.trading_policies.slots.get(node) else {
                continue;
            };
            let targets = slots
                .keys()
                .filter(|&other| {
                    other != actor
                        && self.is_playable_country(other)
                        && self.countries[other].merchants.contains_key(node)
                })
                .count() as i64;
            let preparing = self.diplomacy.diplomat_pool(actor);
            let siege=self.trade_graph.nodes()[node].members.iter()
                .filter_map(|&id| self.province(id)?.owner.as_deref())
                .map(|owner| {
                    if self.at_war(actor,owner) {
                        scores.at_war
                    } else if preparing.tasks().iter().any(|task| {
                        matches!(task,crate::DiplomatTask::FabricatingClaim{target_country,..} if target_country==owner)
                    }) {
                        scores.preparing
                    } else {0}
                }).sum::<i64>();
            let propagation = OnceCell::new();
            let score = |p: &crate::TradingPolicyDef| {
                if p.propagation {
                    if can_spread
                        && *propagation.get_or_init(|| {
                            !self.quote_trade_propagation(actor, node, date).is_empty()
                        })
                    {
                        (scores.propagation, 0)
                    } else {
                        (0, 0)
                    }
                } else if p.spy_permille > 0 {
                    (scores.spy * targets, i64::from(p.spy_permille))
                } else if p.relations_permille > 0 {
                    (scores.relations * targets, i64::from(p.relations_permille))
                } else if p.siege.siege_ability_permille > 0 {
                    (siege, i64::from(p.siege.siege_ability_permille))
                } else {
                    (scores.profit, p.power_permille)
                }
            };
            let current = self.trading_policy(actor, node);
            let (base, strength) = current
                .and_then(|id| rules.policies.get(id))
                .map_or((0, 0), score);
            for (id, def) in &rules.policies {
                let (value, bonus) = score(def);
                let upgrade = current.and_then(|old| rules.upgrades.get(old)) == Some(id);
                let delta = (value - base, if upgrade { bonus - strength } else { 0 });
                if value > 0
                    && delta > gain
                    && self.quote_trading_policy(actor, node, id, date).is_ok()
                {
                    best = Some((node.clone(), id.clone()));
                    gain = delta;
                }
            }
        }
        best
    }

    fn manage_estates(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
        candidates_by_estate: &BTreeMap<&str, Vec<&EstatePrivilegeDef>>,
        ledger: &mut TradeLedger,
        mut sink: Option<&mut EventSink>,
    ) {
        use crate::script::{Evaluator, ScopeContext};
        let Some(s) = self.estates.countries.get(tag) else {
            return;
        };
        if s.slots.is_empty() {
            return;
        }
        let ids: Vec<_> = s.slots.keys().cloned().collect();
        let rules = self.estate_rules.clone();
        let interaction = |id: &str| Command::TriggerCrownLandInteraction {
            country: tag.into(),
            interaction_id: id.into(),
        };
        if s.crown_land_milli < 80_000
            && (s.crown_land_milli < 30_000
                || s.slots.values().all(|slot| {
                    slot.exempt(&rules)
                        || slot.loyalty_milli >= rules.angry_threshold_milli + 20_000
                }))
        {
            let _ = self.execute_in_batch(
                interaction("seize_land"),
                date,
                sink.as_deref_mut(),
                Some(humans),
                Some(ledger),
            );
        }
        let scope = ScopeContext::country(tag);
        let mut rank = OnceLock::new();
        let mut candidates = Vec::new();
        for id in &ids {
            let state = &self.estates.countries[tag];
            let slot = &state.slots[id];
            if self.is_absolutism_active() {
                if self.max_absolutism(tag) >= 85 {
                    break;
                }
                let mut choices: Vec<_> = slot
                    .privileges
                    .iter()
                    .filter_map(|p| rules.privileges.get(&p.id))
                    .filter(|p| p.max_absolutism < 0)
                    .collect();
                choices.sort_by_key(|p| (p.max_absolutism, &p.id));
                for p in choices {
                    if self
                        .execute_with_seats(
                            Command::RevokeEstatePrivilege {
                                country: tag.into(),
                                estate_id: id.clone(),
                                privilege_id: p.id.clone(),
                            },
                            date,
                            sink.as_deref_mut(),
                            Some(humans),
                        )
                        .is_ok()
                    {
                        rank = OnceLock::new();
                        break;
                    }
                }
                continue;
            }
            if state.crown_land_milli < 20_000
                || slot.privileges.len() >= rules.max_concurrent_privileges
            {
                continue;
            }
            let Some(privileges) = candidates_by_estate
                .get(id.as_str())
                .filter(|p| !p.is_empty())
            else {
                continue;
            };
            // 已持有或王领不足的整组候选无需读取动态修正。
            let influence = std::cell::LazyCell::new(|| {
                self.estate_influence_milli(tag, id, date)
                    .unwrap_or_default()
            });
            ledger.sync(self);
            // 只判定候选引用的任务槽。授予可能改变系列资格，下一阶层须重新选槽。
            let assess = |eval: Evaluator<'_>| {
                candidates.extend(
                    privileges
                        .iter()
                        .copied()
                        .filter(|p| {
                            !slot.privileges.iter().any(|h| h.id == p.id)
                                && i64::from(state.crown_land_milli) - i64::from(p.land_share_milli)
                                    >= 15_000
                                && influence.saturating_add_signed(p.influence_milli) < 90_000
                                && eval.eval_bool(&scope, &p.is_valid)
                                && eval.eval_bool(&scope, &p.can_select)
                        })
                        .filter_map(|p| {
                            let score = eval.eval_weight_milli(&scope, &p.ai_will_do);
                            (score >= ESTATE_GRANT_MIN_WEIGHT_MILLI)
                                .then_some((Reverse(score), &p.id))
                        }),
                );
            };
            let mut eval = Evaluator::new(self, date, Some(humans));
            eval.trade_rank = Some(&rank);
            eval.with_trade_ledger(Some(ledger), |eval| {
                eval.with_query_cache(assess);
            });
            candidates.sort_unstable();
            for (_, p) in candidates.drain(..) {
                let Some(mut events) = self.try_estate_grant(tag, id, p, date, humans, ledger)
                else {
                    continue;
                };
                if let Some(out) = sink.as_deref_mut() {
                    for event in events.drain() {
                        out.push(event.date, event.kind);
                    }
                }
                rank = OnceLock::new();
                break;
            }
        }
        let state = &self.estates.countries[tag];
        if state.active_agenda.is_none()
            && state.pending_diet_offers.is_empty()
            && !state.interaction_cooldowns.contains_key("summon_the_diet")
            && ids.iter().all(|id| {
                self.estate_influence_milli(tag, id, date)
                    .is_some_and(|n| n < 80_000)
            })
        {
            let _ = self.execute_in_batch(
                interaction("summon_the_diet"),
                date,
                sink,
                Some(humans),
                Some(ledger),
            );
        }
    }

    fn try_estate_grant(
        &mut self,
        tag: &str,
        id: &str,
        privilege: &str,
        date: GameDate,
        humans: &[&str],
        ledger: &mut TradeLedger,
    ) -> Option<EventSink> {
        let mut events = EventSink::for_commit();
        let mut grant = |world: &mut World| {
            world
                .execute_in_batch(
                    Command::GrantEstatePrivilege {
                        country: tag.into(),
                        estate_id: id.to_owned(),
                        privilege_id: privilege.to_owned(),
                    },
                    date,
                    Some(&mut events),
                    Some(humans),
                    Some(ledger),
                )
                .is_ok()
                && world.estates.countries[tag].crown_land_milli >= 15_000
                && world
                    .estate_influence_milli(tag, id, date)
                    .is_some_and(|n| n < 90_000)
        };
        let changes = self.take_change_log();
        if self
            .estate_rules
            .privileges
            .get(privilege)
            .is_some_and(|d| d.on_granted.is_empty())
        {
            // 原生命令只移动王领、追加特权；"all" 目标才会改动多个阶级。
            let state = &self.estates.countries[tag];
            let crown_land = state.crown_land_milli;
            let slot = &state.slots[id];
            let (land_share, held) = (slot.land_share_milli, slot.privileges.len());
            let all_slots = (id == "all").then(|| state.clone());
            let visibility = self.visibility.clone();
            if !grant(self) {
                let state = self.estates.countries.get_mut(tag).unwrap();
                if let Some(before) = all_slots {
                    *state = before;
                } else {
                    state.crown_land_milli = crown_land;
                    let slot = state.slots.get_mut(id).unwrap();
                    slot.land_share_milli = land_share;
                    slot.privileges.truncate(held);
                }
                self.change_log = changes;
                self.visibility = visibility;
                return None;
            }
        } else {
            let mut proposed = self.clone();
            if !grant(&mut proposed) {
                self.change_log = changes;
                return None;
            }
            *self = proposed;
        }
        ledger.transaction_committed(
            self,
            changes.revision,
            tag,
            &self.estate_rules.privileges[privilege].on_granted,
        );
        self.commit_change_log(changes, Some(ledger));
        Some(events)
    }

    fn manage_cultures_and_trade(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
    ) {
        let c = &self.countries[tag];
        if c.accepted_cultures.len() < self.max_accepted_cultures(tag)
            && c.monarch_power.dip >= self.culture_rank_cost_dip(tag, true).unwrap() + 100
            && let Some((culture, _)) = self
                .cultural_development(tag)
                .into_iter()
                .rev()
                .filter(|(id, dev)| {
                    Some(*id) != c.primary_culture.as_deref()
                        && !c.accepted_cultures.contains(*id)
                        && *dev >= self.culture_rules.min_dev_to_promote.into()
                })
                .max_by_key(|(_, dev)| *dev)
        {
            let _ = self.execute_with_seats(
                Command::PromoteCulture {
                    country: tag.into(),
                    culture: culture.into(),
                },
                date,
                sink.as_deref_mut(),
                Some(humans),
            );
        }
        let idle: Vec<_> = self
            .fleets()
            .iter()
            .filter_map(|(&id, f)| {
                (f.country == tag
                    && f.mission.is_none()
                    && f.movement.is_none()
                    && !f.retreating
                    && !self.fleet_engaged(id)
                    && self.embarked_armies(id).next().is_none()
                    && self.has_light(id))
                .then_some(id)
            })
            .collect();
        for fleet_id in idle {
            if let Some(node_id) = self.best_privateering(fleet_id) {
                let _ = self.execute_with_seats(
                    Command::AssignFleetPrivateer {
                        country: tag.into(),
                        fleet_id,
                        node_id,
                    },
                    date,
                    sink.as_deref_mut(),
                    Some(humans),
                );
            } else if let Some(node_id) = self.best_protection(fleet_id) {
                let _ = self.execute_with_seats(
                    Command::AssignFleetProtectTrade {
                        country: tag.into(),
                        fleet_id,
                        node_id,
                    },
                    date,
                    sink.as_deref_mut(),
                    Some(humans),
                );
            }
        }
    }
}

impl World {
    fn direct_imperial_and_curia_ai(
        &mut self,
        humans: &[&str],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        if self.hre.emperor.is_none() && self.papacy_rules.papal_tag.is_empty() {
            return;
        }
        let tags: Vec<_> = self
            .country_tags()
            .filter(|t| !humans.contains(&t.as_str()) && self.is_playable_country(t))
            .cloned()
            .collect();
        for t in tags {
            if let Some(e) = self.hre.emperor.clone().filter(|_| !self.hre.dissolved) {
                let country = t.clone();
                if self.hre.electors.contains(&t)
                    && self.hre.vote_cooldowns.get(&t).is_none_or(|&d| d <= date)
                    && let Some(candidate) = self.best_vote(&t)
                    && self.hre.elector_votes.get(&t) != Some(&candidate)
                {
                    let _ = self.imperial_order(
                        Command::CastImperialVote {
                            country: country.clone(),
                            candidate,
                        },
                        date,
                        Some(humans),
                        sink.as_deref_mut(),
                    );
                }
                if t == e {
                    self.direct_emperor_ai(&t, date, humans, sink.as_deref_mut());
                } else if !self.is_hre_member(&t)
                    && self.opinion_milli(&t, &e).is_some_and(|v| v >= 100_000)
                {
                    let dev = |tag: &str| {
                        self.owned_land_provinces(tag)
                            .filter_map(|id| self.provinces[&id].development.total())
                            .sum::<u64>()
                    };
                    let size = dev(&t);
                    if size <= 100
                        && self
                            .owned_land_provinces(&t)
                            .flat_map(|id| self.foreign_neighbors(id, &t))
                            .any(|n| n != e && dev(n) > size * 2 && !self.diplomacy.allied(n, &t))
                    {
                        let _ = self.imperial_order(
                            Command::JoinHre { country },
                            date,
                            Some(humans),
                            sink.as_deref_mut(),
                        );
                    }
                }
            }
            if self.catholic(&t) {
                self.direct_curia_ai(&t, date, humans, sink.as_deref_mut());
            }
        }
    }
    fn direct_emperor_ai(
        &mut self,
        t: &str,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
    ) {
        if self.hre.authority_milli >= self.hre_rules.reform_cost_milli {
            let reforms: Vec<_> = self
                .imperial_reforms()
                .iter()
                .filter(|r| !self.hre.enacted_reforms.contains(&r.id))
                .map(|r| r.id.clone())
                .collect();
            for reform_id in reforms {
                if self
                    .imperial_order(
                        Command::EnactImperialReform {
                            country: t.into(),
                            reform_id,
                        },
                        date,
                        Some(humans),
                        sink.as_deref_mut(),
                    )
                    .is_ok()
                {
                    break;
                }
            }
        }
        for city in [false, true] {
            let n = if city {
                self.active_free_cities().count()
            } else {
                self.hre.electors.len()
            };
            if n >= self.office_limit(city) {
                continue;
            }
            let mut candidates: Vec<_> = self
                .hre_members()
                .into_iter()
                .filter(|&p| {
                    p != t && !self.hre.free_cities.contains(p) && !self.hre.electors.contains(p)
                })
                .map(|p| (Reverse(self.opinion_milli(p, t)), p.to_owned()))
                .collect();
            candidates.sort();
            for (_, target) in candidates {
                let country = t.into();
                let cmd = if city {
                    Command::GrantFreeCity { country, target }
                } else {
                    Command::GrantElectorate { country, target }
                };
                if self
                    .imperial_order(cmd, date, Some(humans), sink.as_deref_mut())
                    .is_ok()
                {
                    break;
                }
            }
        }
    }
    fn direct_curia_ai(
        &mut self,
        t: &str,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
    ) {
        use crate::script::{Evaluator, ScopeContext};
        let scope = ScopeContext::country(t);
        let country = t.to_owned();
        let mut order = |w: &mut World, cmd| {
            w.papal_order(cmd, date, Some(humans), sink.as_deref_mut())
                .is_ok()
        };
        if self.papacy.controller.as_deref() == Some(t) {
            if self.papacy.active_golden_bull.is_none()
                && self.papacy.curia_treasury >= self.papacy_rules.pick_golden_bull_cost
            {
                let eval = Evaluator::new(self, date, Some(humans));
                let mut bulls: Vec<_> = self
                    .papacy_rules
                    .golden_bulls
                    .iter()
                    .map(|b| {
                        (
                            Reverse(eval.eval_weight_milli(&scope, &b.ai_will_do)),
                            b.id.clone(),
                        )
                    })
                    .collect();
                bulls.sort();
                for (_, bull_id) in bulls {
                    if order(
                        self,
                        Command::PickGoldenBull {
                            country: country.clone(),
                            bull_id,
                        },
                    ) {
                        break;
                    }
                }
            }
            if t == self.papacy_rules.papal_tag && self.papacy.reform_desire_milli >= 65_000 {
                order(
                    self,
                    Command::TriggerPapalAction {
                        country: country.clone(),
                        action_id: "investigate_heresy".into(),
                    },
                );
            }
            if self
                .papacy
                .excommunicate_cooldown_until
                .is_none_or(|d| date >= d)
            {
                let rivals: Vec<_> = self
                    .country_tags()
                    .filter(|p| {
                        self.catholic(p)
                            && (self.diplomacy.rival(t, p) || self.at_war(t, p))
                            && self
                                .opinion_milli(&self.papacy_rules.papal_tag, p)
                                .is_some_and(|opinion| opinion < 0)
                    })
                    .cloned()
                    .collect();
                for target in rivals {
                    if order(
                        self,
                        Command::ExcommunicateRuler {
                            country: country.clone(),
                            target,
                        },
                    ) {
                        break;
                    }
                }
            }
        }
        let Some(s) = self.papacy.countries.get(t) else {
            return;
        };
        if t == self.papacy_rules.papal_tag {
            return;
        }
        if s.influence_milli < 50_000 {
            if s.invested_influence == 0
                && s.influence_milli >= self.influence_price(t, self.papacy_rules.invest_step)
                && self.cardinal_count(t) > 0
            {
                order(self, Command::InvestPapalInfluence { country });
            }
            return;
        }
        let eval = Evaluator::new(self, date, Some(humans));
        let mut choices: Vec<_> = self
            .papacy_rules
            .actions
            .iter()
            .filter(|a| a.influence_cost > 0)
            .map(|a| {
                let priority = a.id == "local_saint"
                    && s.influence_milli >= 100_000
                    && self.countries[t].stability < 1;
                (
                    Reverse(priority),
                    Reverse(eval.eval_weight_milli(&scope, &a.ai_will_do)),
                    a.id.clone(),
                )
            })
            .collect();
        choices.sort();
        if s.invested_influence == 0
            && self.cardinal_count(t) > 0
            && !choices.first().is_some_and(|v| v.0.0)
            && order(
                self,
                Command::InvestPapalInfluence {
                    country: country.clone(),
                },
            )
        {
            return;
        }
        for (Reverse(priority), Reverse(weight), action_id) in choices {
            if (priority || weight > 0)
                && order(
                    self,
                    Command::TriggerPapalAction {
                        country: country.clone(),
                        action_id,
                    },
                )
            {
                return;
            }
        }
        order(self, Command::InvestPapalInfluence { country });
    }
}

impl World {
    /// Legal signed offers and demands share one score calculation. Keep a winning
    /// claimant at war until it can secure its objective, including against a human.
    pub(super) fn special_peace_choice(
        &self,
        actor: &str,
        target: &str,
        war_id: u32,
        date: GameDate,
    ) -> Option<Command> {
        let score = self.war_score(actor, war_id)?.total_milli;
        if matches!(
            self.war(war_id)?.casus_belli(),
            crate::CasusBelli::Revolution(_)
        ) {
            return self
                .revolution_peace_actions(war_id, actor, target, score < 0, date)
                .into_iter()
                .find(|c| {
                    let Command::ConcludeRevolutionPeace { terms, .. } = c else {
                        return false;
                    };
                    self.quote_peace_treaty_in_war(war_id, actor, target, terms.as_terms(), date)
                        .is_ok_and(|q| {
                            q.accepted && (!terms.offer || q.cost_milli <= -score + 5000)
                        })
                });
        }
        if self.war(war_id)?.casus_belli() == CasusBelli::HumiliateRival {
            return self
                .rivalry_peace_actions(war_id, actor, target, date)
                .into_iter()
                .next();
        }
        self.covert_peace_choice(actor, target, war_id, date)
    }
    pub(super) fn covert_peace_choice(
        &self,
        actor: &str,
        target: &str,
        war_id: u32,
        date: GameDate,
    ) -> Option<Command> {
        let war = self.war(war_id)?;
        let offer = actor == war.defender();
        let score = self.war_score(actor, war_id)?.total_milli;
        if (offer && score >= 0) || (!offer && score <= 0) {
            return None;
        }
        let options = self
            .covert_peace_options(war_id, actor, target, offer)
            .ok()?;
        for term in options {
            let terms = crate::query::OwnedPeaceTerms {
                offer,
                covert: vec![term],
                ..Default::default()
            };
            let Ok((quote, expected)) = self.covert_peace_order(war_id, actor, target, terms, date)
            else {
                continue;
            };
            if quote.accepted
                && (!offer || quote.cost_milli <= -score + 5000)
                && self
                    .check_peace_dispatch_in_war(war_id, actor, target, date)
                    .is_ok()
            {
                return Some(Command::ConcludeCovertPeace {
                    proposer: actor.into(),
                    expected: Box::new(expected),
                });
            }
        }
        None
    }
}
