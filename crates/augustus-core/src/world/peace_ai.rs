// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use serde::Serialize;

use crate::{CasusBelli, Command, GameDate, Money, MonthlyBudget, UnitKind, economy::AnnualBudget};

use crate::EventSink;

use super::World;

/// Domestic and fiscal orders applied for one country on a game date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct PeaceAiTrace {
    pub evaluated_targets: Vec<String>,
    pub skipped: Vec<String>,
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
    OfferAlliance {
        target: String,
    },
    BreakAlliance {
        target: String,
    },
    SendImproveRelations {
        target: String,
    },
    FabricateClaim {
        target: String,
        province: u32,
    },
    JoinCoalition {
        target: String,
    },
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
        let country = self.country.clone();
        if let PeaceAiAction::DeclareWarWithAllies { defender, allies } = &action {
            if let Some(action) =
                world.declare_war_with_allies(&country, defender, allies, self.date, sink)
            {
                self.actions.push(action);
            }
            return;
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
                province,
                unit_kind,
            } => Command::StartRecruitment {
                country,
                province: *province,
                kind: *unit_kind,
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
            PeaceAiAction::FabricateClaim { target, province } => Command::FabricateClaim {
                country,
                target: target.clone(),
                province: *province,
            },
            PeaceAiAction::JoinCoalition { target } => Command::JoinCoalition {
                country,
                target: target.clone(),
            },
        };
        if world.execute_with_events(command, self.date, sink).is_ok() {
            self.actions.push(action);
        }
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
            .filter(|tag| !humans.contains(tag))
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
        let limits = self.land_force_limits();
        let budgets = self.annual_budgets(&limits);
        // Each country has a single recurring assessment month, giving it a twelve-month cooldown.
        // Start with the first full month after the opening month. Bilateral truces gate rematches.
        let assessment_month = opening.month() % 12 + 1;
        let strategic_armies = (date.month() == assessment_month).then(|| self.strategic_armies());
        let regiments = self.committed_regiments();
        let artillery: BTreeSet<_> = self
            .armies()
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
        let mut decisions = Vec::new();
        for (tag, mut budget) in budgets {
            if humans.contains(&tag.as_str()) || !self.owned_land.contains_key(&tag) {
                continue;
            }
            let at_war = self.wars_of(&tag).next().is_some();
            let limit = limits[&tag];
            let target = limit.saturating_mul(3).div_ceil(5);
            let count = regiments.get(&tag).copied().unwrap_or(0);
            let mut decision = PeaceAiDecision::new(tag.clone(), date);
            if date.day() == 1
                && date.month() == assessment_month
                && let Some((node, assignment)) = self.best_merchant_order(&tag)
            {
                decision.order(
                    self,
                    PeaceAiAction::SetMerchant { node, assignment },
                    sink.as_deref_mut(),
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
                    && let Some((defender, allies)) = self
                        .choose_war_target_with_allies(&tag, humans, date, opening, target, armies)
                {
                    let action = if allies.is_empty() {
                        PeaceAiAction::DeclareWar { defender }
                    } else {
                        PeaceAiAction::DeclareWarWithAllies { defender, allies }
                    };
                    decision.order(self, action, sink.as_deref_mut());
                    matches!(
                        decision.actions.last(),
                        Some(PeaceAiAction::DeclareWar { .. })
                            | Some(PeaceAiAction::DeclareWarWithAllies { .. })
                    )
                } else {
                    false
                };
                // The annual power sample predates refits. If we actually declare,
                // keep those regiments ready and reconsider the models in peacetime.
                if !declared_war {
                    self.choose_land_models(&mut decision);
                }
                // Add one siege gun to an existing army when the budget can sustain it.
                let bought_gun = count > 0
                    && count < limit
                    && !artillery.contains(&tag)
                    && self
                        .country_military(&tag)
                        .and_then(|military| military.unit(UnitKind::Artillery))
                        .is_some()
                    && self.recruit_standing_army(&mut decision, UnitKind::Artillery, &budget);
                if !bought_gun && count < target {
                    self.recruit_standing_army(&mut decision, UnitKind::Infantry, &budget);
                }
                if declared_war {
                    self.set_fiscal_posture(&mut decision, false);
                }
            }
            if !at_war
                && date.day() == 1
                && date.month() == assessment_month
                && (!self.diplomacy.alliances.is_empty()
                    || !self.diplomacy.opinions.is_empty()
                    || !self.diplomacy.diplomats.is_empty()
                    || !self.diplomacy.claims.is_empty()
                    || !self.diplomacy.coalitions.is_empty())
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
                            | PeaceAiAction::AdvanceTechnology { .. }
                            | PeaceAiAction::SelectIdeaGroup { .. }
                            | PeaceAiAction::BuyIdea { .. }
                            | PeaceAiAction::BoostStability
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
            if self.ai_trace_enabled() && decision.trace.is_none() {
                decision.trace = Some(PeaceAiTrace::default());
            }
            if !decision.actions.is_empty() || decision.trace.is_some() {
                decisions.push(decision);
            }
        }
        decisions
    }

    fn preferred_casus_belli(&self, attacker: &str, defender: &str) -> Option<CasusBelli> {
        let available = self.available_casus_belli(attacker, defender);
        available
            .iter()
            .find(|cb| matches!(cb, CasusBelli::Reconquest { .. }))
            .copied()
            .or_else(|| {
                available
                    .iter()
                    .find(|cb| matches!(cb, CasusBelli::Conquest { .. }))
                    .copied()
            })
            .or_else(|| available.into_iter().find(|cb| *cb == CasusBelli::NoCb))
    }

    fn declare_war_with_allies(
        &mut self,
        attacker: &str,
        defender: &str,
        allies: &[String],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Option<PeaceAiAction> {
        let cb = self.preferred_casus_belli(attacker, defender)?;
        self.execute_with_events(
            Command::DeclareWarWithOptions {
                attacker: attacker.to_owned(),
                defender: defender.to_owned(),
                cb: Some(cb),
                call_allies: Vec::new(),
            },
            date,
            sink.as_deref_mut(),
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

    fn subject_group_contains(&self, country: &str, root: &str) -> bool {
        let mut current = country;
        while let Some(relation) = self.diplomacy.subject(current) {
            current = &relation.overlord;
            if current == root {
                return true;
            }
        }
        false
    }

    fn group_power(&self, root: &str, armies: &BTreeMap<String, (u64, u64)>) -> u64 {
        armies
            .iter()
            .filter(|(country, _)| {
                country.as_str() == root || self.subject_group_contains(country, root)
            })
            .map(|(_, (_, power))| *power)
            .sum()
    }

    fn prospective_call_allies(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        cb: CasusBelli,
    ) -> Vec<String> {
        let allies: Vec<_> = self
            .diplomacy
            .allies_of(attacker)
            .map(str::to_owned)
            .collect();
        self.quote_declaration(attacker, defender, Some(cb), &allies, date)
            .map_or_else(
                |_| Vec::new(),
                |preview| {
                    allies
                        .into_iter()
                        .filter(|ally| {
                            preview
                                .war
                                .attackers()
                                .get(ally)
                                .is_some_and(|participant| participant.role == crate::WarRole::Ally)
                        })
                        .collect()
                },
            )
    }

    fn plan_diplomacy(
        &mut self,
        decision: &mut PeaceAiDecision,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> PeaceAiTrace {
        let tag = decision.country.clone();
        let mut trace = PeaceAiTrace::default();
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
        if self.diplomacy.used_relation_slots(&tag) > crate::diplomacy::BASE_RELATION_SLOTS {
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
                && self.diplomacy.used_relation_slots(&tag) < crate::diplomacy::BASE_RELATION_SLOTS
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
                .map(|effect| {
                    if effect.key == crate::ModifierKey::CoreCreationCost {
                        -effect.permille
                    } else {
                        effect.permille
                    }
                })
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
                            >= self.idea_rules().cost.saturating_add(reserve(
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
        for army in self.armies().values() {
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
    ) -> bool {
        let tag = &decision.country;
        let country = &self.countries[tag];
        let cash = country.finances.treasury();
        let reserve = expenses(budget) * Money::from(3);
        let upkeep = self.military_rules.annual_maintenance(kind) / Money::from(12);
        if !country.finances.loans().is_empty() || budget.balance() <= upkeep {
            return false;
        }
        let best = self.owned_land[tag]
            .iter()
            .filter_map(|&id| {
                let quote = self.quote_recruitment(tag, id, kind, decision.date).ok()?;
                (cash >= quote.cost + reserve).then_some((quote.completes_on, quote.cost, id))
            })
            .min();
        if let Some((_, _, province)) = best {
            let previous = decision.actions.len();
            decision.order(
                self,
                PeaceAiAction::StartRecruitment {
                    province,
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
        for army in self.armies().values() {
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
    ) -> Option<(String, Vec<String>)> {
        let country = &self.countries[tag];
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
                let cb = self.preferred_casus_belli(tag, enemy)?;
                let willing_allies = self.prospective_call_allies(tag, enemy, date, cb);
                let mut offensive_roots = vec![tag.to_owned()];
                offensive_roots.extend(willing_allies.iter().cloned());
                let offensive_power: u128 = offensive_roots
                    .iter()
                    .map(|root| u128::from(self.group_power(root, armies)))
                    .sum();
                let mut defensive_roots = vec![enemy.to_owned()];
                defensive_roots.extend(
                    self.countries
                        .keys()
                        .filter(|ally| ally.as_str() != enemy)
                        .filter(|ally| self.diplomacy.allied(enemy, ally))
                        .cloned(),
                );
                if let Some(members) = self.diplomacy.coalition_members(enemy) {
                    defensive_roots
                        .extend(members.iter().filter(|member| *member != enemy).cloned());
                }
                defensive_roots.sort();
                defensive_roots.dedup();
                let defensive_power: u128 = defensive_roots
                    .iter()
                    .map(|root| u128::from(self.group_power(root, armies)))
                    .sum();
                (offensive_power * 5 >= defensive_power * 8).then_some((
                    defensive_power,
                    enemy.to_owned(),
                    willing_allies,
                ))
            })
            .min_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)))
            .map(|(_, enemy, allies)| (enemy, allies))
    }
}

fn expenses(budget: &MonthlyBudget) -> Money {
    budget.army_maintenance + budget.fort_maintenance + budget.loan_interest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BuildingDefinition, Country, Development, LandConnection, Province, ProvinceKind,
        SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation,
        save::codec_tests::rules,
    };

    fn day(month: u8, day: u8) -> GameDate {
        GameDate::new(1444, month, day).unwrap()
    }

    fn building(id: &str, tax: Money, production: Money, fort_level: u32) -> BuildingDefinition {
        BuildingDefinition {
            id: id.into(),
            cost: Money::from(30),
            months: 2,
            tax_modifier: tax,
            local_production_efficiency: production,
            land_forcelimit: Money::ZERO,
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level,
            replaces: None,
            constructible: fort_level == 0,
        }
    }

    fn scenario(
        cash: i64,
        setup: impl FnOnce(&mut Country, &mut BTreeMap<u32, Province>),
    ) -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        aaa.finances.refund(Money::from(cash));
        let mut bbb = Country::new("BBB");
        bbb.capital = Some(4);
        let mut ccc = Country::new("CCC");
        ccc.capital = Some(5);
        let mut provinces: BTreeMap<_, _> = ["AAA", "AAA", "AAA", "BBB", "CCC"]
            .into_iter()
            .zip(1..)
            .map(|(tag, id)| {
                let mut province = Province::new(ProvinceKind::Land);
                province.owner = Some(tag.into());
                province.controller = province.owner.clone();
                province.cores.insert(tag.into());
                province.development = Development {
                    tax: Some(6),
                    production: Some(1),
                    manpower: Some(1),
                };
                (id, province)
            })
            .collect();
        setup(&mut aaa, &mut provinces);
        let link = |from, to| LandConnection {
            from,
            to,
            distance: 5,
        };
        World::new(
            [aaa, bbb, ccc],
            provinces,
            1..=5,
            [
                building("temple", Money::new(4, 1), Money::ZERO, 0),
                building("workshop", Money::ZERO, Money::new(5, 1), 0),
                building("fort", Money::ZERO, Money::ZERO, 2),
            ],
            rules(),
            [link(1, 2), link(1, 3), link(3, 4)],
        )
        .unwrap()
    }

    fn next_day(world: &mut World, opening: GameDate) -> Vec<PeaceAiAction> {
        Simulation::new(opening)
            .advance_days(world, 1, Some("BBB"))
            .peace_decisions
            .into_iter()
            .filter(|decision| decision.country == "AAA")
            .flat_map(|decision| decision.actions)
            .collect()
    }

    fn command(world: &mut World, command: Command, date: GameDate) {
        world.execute(command, date).unwrap();
    }

    fn recruit_army(
        world: &mut World,
        tag: &str,
        province: u32,
        regiments: u32,
        opening: GameDate,
        sim: &mut Simulation,
    ) {
        for _ in 0..regiments {
            command(
                world,
                Command::StartRecruitment {
                    country: tag.into(),
                    province,
                    kind: UnitKind::Infantry,
                },
                opening,
            );
        }
        sim.advance_days(world, regiments * 15, None);
    }

    fn advance_to(
        simulation: &mut Simulation,
        world: &mut World,
        date: GameDate,
    ) -> Vec<PeaceAiDecision> {
        let days = simulation.clock().date().days_until(date) as u32;
        simulation
            .advance_days(world, days, Some("BBB"))
            .peace_decisions
    }

    fn has_declaration(decisions: &[PeaceAiDecision], defender: &str) -> bool {
        decisions.iter().any(|decision| {
            decision.country == "AAA"
                && decision.actions.contains(&PeaceAiAction::DeclareWar {
                    defender: defender.into(),
                })
        })
    }

    #[test]
    fn player_and_peace_ai_buy_mil_recruit_guns_and_besiege_a_real_fort() {
        use crate::{
            CountryMilitary, MonarchPowerKind, TechnologyLevel, TechnologyRules, UnitModel,
        };

        let infantry = UnitKind::Infantry;
        let artillery = UnitKind::Artillery;
        let mut initial = CountryMilitary::from_shared(&rules().combat);
        initial.level = 6;
        initial.infantry_unit = "old".into();
        let mut next = initial.clone();
        next.level = 7;
        next.tactics += Money::new(25, 2);
        next.select_unit(artillery, "gun", initial.infantry.clone());
        let mut improved = initial.infantry.clone();
        improved.offensive_shock += 2;
        let models = vec![
            UnitModel {
                name: "old".into(),
                kind: infantry,
                group: None,
                level: 6,
                combat: initial.infantry.clone(),
            },
            UnitModel {
                name: "new".into(),
                kind: infantry,
                group: None,
                level: 7,
                combat: improved,
            },
            UnitModel {
                name: "gun".into(),
                kind: artillery,
                group: None,
                level: 7,
                combat: next.artillery.clone().unwrap(),
            },
        ];
        let mut content = scenario(500, |country, provinces| {
            country.monarch_power.mil = 800;
            country.mil_tech = Some(6);
            country.military = Some(initial.clone());
            provinces.get_mut(&1).unwrap().development.tax = Some(25);
        });
        content.military_rules.base_land_forcelimit = Money::from(10);
        content.military_rules.artillery_days = 15;
        let levels = vec![
            TechnologyLevel {
                year: 1444,
                idea_slots: 0,
                modifiers: BTreeMap::new(),
                expects_institution: BTreeMap::new(),
            };
            8
        ];
        let content = content.with_technology_rules(TechnologyRules {
            base_cost: 600,
            levels: [vec![], vec![], levels],
            unit_models: models,
            military: BTreeMap::from([(
                "AAA".into(),
                [vec![None; 6], vec![Some(initial), Some(next)]]
                    .concat()
                    .into(),
            )]),
            ..Default::default()
        });
        let mut sim = Simulation::new(day(1, 1));
        let mut ready = content.clone();
        recruit_army(&mut ready, "AAA", 1, 7, day(1, 1), &mut sim);
        let at = sim.clock().date();
        assert!(matches!(
            ready.quote_recruitment("AAA", 1, artillery, at),
            Err(crate::RecruitmentError::NoUnit { .. })
        ));
        let selection = Command::SelectLandUnit {
            country: "AAA".into(),
            kind: infantry,
            unit: "new".into(),
        };
        assert_eq!(
            ready.execute(selection.clone(), at),
            Err(crate::UnitSelectionError::NotUnlocked.into())
        );
        for ordinary_ai in [false, true] {
            let mut world = ready.clone();
            let mut simulation = sim.clone();
            let control = ordinary_ai.then_some("BBB");
            let province = if ordinary_ai {
                let advance = simulation.advance_days(&mut world, 29, control);
                let actions: Vec<_> = advance
                    .peace_decisions
                    .iter()
                    .filter(|decision| decision.country == "AAA")
                    .flat_map(|decision| &decision.actions)
                    .collect();
                assert!(actions.iter().any(|action| matches!(
                    action,
                    PeaceAiAction::AdvanceTechnology {
                        branch: MonarchPowerKind::Mil,
                        level: 7,
                        ..
                    }
                )));
                assert!(actions.iter().any(|action| matches!(action, PeaceAiAction::SelectLandUnit { unit, .. } if unit == "new")));
                actions
                    .iter()
                    .find_map(|action| match action {
                        PeaceAiAction::StartRecruitment {
                            province,
                            unit_kind: UnitKind::Artillery,
                        } => Some(*province),
                        _ => None,
                    })
                    .expect("ordinary AI ordered artillery")
            } else {
                command(
                    &mut world,
                    Command::AdvanceTechnology {
                        country: "AAA".into(),
                        branch: MonarchPowerKind::Mil,
                        level: 7,
                        quoted_cost: 600,
                    },
                    at,
                );
                command(&mut world, selection.clone(), at);
                world.start_recruitment("AAA", 1, artillery, at).unwrap();
                1
            };
            assert_eq!(province, 1);
            assert!(world.country("AAA").unwrap().monarch_power.mil < 300);
            assert_eq!(world.country_military("AAA").unwrap().infantry_unit, "new");
            simulation.advance_days(&mut world, 15, control);
            let army_id = world
                .armies()
                .values()
                .find(|army| army.country == "AAA" && army.composition(artillery).0 != 0)
                .unwrap()
                .id();
            let at = simulation.clock().date();
            command(
                &mut world,
                Command::DeclareWar {
                    attacker: "BBB".into(),
                    defender: "AAA".into(),
                },
                at,
            );
            if !ordinary_ai {
                command(
                    &mut world,
                    Command::MoveArmy {
                        country: "AAA".into(),
                        army_id,
                        destination: 4,
                    },
                    at,
                );
            }
            for _ in 0..100 {
                simulation.advance_days(&mut world, 1, control);
                if world
                    .province_siege_for(4, "AAA")
                    .is_some_and(|siege| siege.days > 0)
                {
                    break;
                }
            }
            assert!(
                world
                    .province_siege_for(4, "AAA")
                    .is_some_and(|siege| siege.days > 0),
                "AI={ordinary_ai}"
            );
            let army = &world.armies()[&army_id];
            assert_eq!(army.province, 4);
            assert!(world.artillery_bonus_at_siege(4, army.composition(artillery).1) > 0);
        }
    }

    #[test]
    fn debug_enabled_peace_ai_populates_diagnostic_trace() {
        let mut world = scenario(5, |_, _| {});
        assert!(!world.ai_trace_enabled());
        world.set_ai_trace_enabled(true);
        let decisions = world.direct_peace_ai(&[], day(1, 31), day(11, 25), None);
        let trace = decisions
            .iter()
            .find(|decision| decision.country == "AAA")
            .and_then(|decision| decision.trace.as_ref());
        assert!(trace.is_some());
    }

    #[test]
    fn peacetime_deficit_reduces_army_upkeep_and_keeps_border_fort_enabled() {
        let mut world = scenario(5, |_, provinces| {
            for id in [2, 3] {
                provinces
                    .get_mut(&id)
                    .unwrap()
                    .buildings
                    .insert("fort".into());
            }
        });
        let actions = next_day(&mut world, day(1, 31));
        assert_eq!(
            actions,
            [
                PeaceAiAction::ArmyMaintenance {
                    ratio_permille: 500
                },
                PeaceAiAction::FortMothballed {
                    province: 2,
                    mothballed: true
                }
            ]
        );
        assert!(world.province(2).unwrap().fort_mothballed);
        assert!(!world.province(3).unwrap().fort_mothballed);
    }

    #[test]
    fn wartime_mobilizes_before_the_next_month_and_leaves_the_player_alone() {
        let mut world = scenario(30, |_, provinces| {
            provinces
                .get_mut(&2)
                .unwrap()
                .buildings
                .insert("fort".into());
        });
        let date = day(1, 8);
        command(
            &mut world,
            Command::SetFortMothballed {
                country: "AAA".into(),
                province: 2,
                mothballed: true,
            },
            date,
        );
        for tag in ["AAA", "BBB"] {
            command(
                &mut world,
                Command::SetArmyMaintenance {
                    country: tag.into(),
                    ratio_permille: 500,
                },
                date,
            );
        }
        command(
            &mut world,
            Command::DeclareWar {
                attacker: "BBB".into(),
                defender: "AAA".into(),
            },
            date,
        );
        assert_eq!(
            next_day(&mut world, date),
            [
                PeaceAiAction::ArmyMaintenance {
                    ratio_permille: 1000
                },
                PeaceAiAction::FortMothballed {
                    province: 2,
                    mothballed: false
                }
            ]
        );
        assert!(!world.province(2).unwrap().fort_mothballed);
        assert_eq!(
            world
                .country("BBB")
                .unwrap()
                .finances
                .army_maintenance_permille(),
            500
        );
    }

    #[test]
    fn repayment_picks_the_earliest_due_date_and_only_one_loan() {
        let mut world = scenario(200, |_, _| {});
        for date in [day(1, 30), day(1, 15)] {
            command(
                &mut world,
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date,
            );
        }
        assert!(
            next_day(&mut world, day(1, 31)).contains(&PeaceAiAction::RepayLoan { loan_id: 2 })
        );
        assert_eq!(world.country("AAA").unwrap().finances.loans()[0].id, 1);
        assert_eq!(world.country("AAA").unwrap().finances.loans().len(), 1);
    }

    #[test]
    fn repayment_keeps_three_months_of_expenses() {
        let mut world = scenario(0, |_, provinces| {
            provinces
                .get_mut(&2)
                .unwrap()
                .buildings
                .insert("fort".into());
        });
        let opening = day(1, 31);
        command(
            &mut world,
            Command::TakeLoan {
                country: "AAA".into(),
            },
            opening,
        );
        command(
            &mut world,
            Command::StartRecruitment {
                country: "AAA".into(),
                province: 1,
                kind: UnitKind::Infantry,
            },
            opening,
        );
        let actions = next_day(&mut world, opening);
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, PeaceAiAction::RepayLoan { .. }))
        );
        assert_eq!(world.country("AAA").unwrap().finances.loans().len(), 1);
    }

    #[test]
    fn cores_the_highest_development_first_then_uses_the_province_id() {
        for (higher, expected) in [(false, 2), (true, 3)] {
            let mut world = scenario(0, |country, provinces| {
                country.monarch_power.adm = 100;
                provinces.get_mut(&2).unwrap().cores.clear();
                let third = provinces.get_mut(&3).unwrap();
                third.cores.clear();
                if higher {
                    third.development.tax = Some(8);
                }
            });
            assert!(
                next_day(&mut world, day(1, 31))
                    .contains(&PeaceAiAction::StartCoring { province: expected })
            );
            assert!(world.province(expected).unwrap().coring.is_some());
            assert!(world.province(5 - expected).unwrap().coring.is_none());
        }
    }

    #[test]
    fn stability_uses_adm_only_when_negative_and_affordable() {
        for (adm, expected) in [(25, -1), (200, 0)] {
            let mut world = scenario(0, |country, _| {
                country.stability = -1;
                country.monarch_power.adm = adm;
            });
            let actions = next_day(&mut world, day(1, 31));
            assert_eq!(
                actions.contains(&PeaceAiAction::BoostStability),
                expected == 0
            );
            assert_eq!(world.country("AAA").unwrap().stability, expected);
        }
    }

    #[test]
    fn construction_compares_tax_and_production_and_keeps_a_cash_buffer() {
        for (cash, expected) in [(30, None), (120, Some("workshop"))] {
            let mut world = scenario(cash, |_, provinces| {
                provinces.get_mut(&2).unwrap().development.production = Some(25);
                provinces
                    .get_mut(&3)
                    .unwrap()
                    .buildings
                    .insert("fort".into());
            });
            let actions = next_day(&mut world, day(1, 31));
            if let Some(building) = expected {
                assert!(actions.contains(&PeaceAiAction::StartConstruction {
                    province: 2,
                    building: building.into()
                }));
            } else {
                assert!(
                    !actions
                        .iter()
                        .any(|action| matches!(action, PeaceAiAction::StartConstruction { .. }))
                );
            }
            assert_eq!(
                world
                    .province(2)
                    .unwrap()
                    .construction
                    .as_ref()
                    .map(|project| project.building.as_str()),
                expected
            );
        }
    }

    #[test]
    fn recruitment_orders_at_most_one_infantry_per_month_towards_target() {
        let mut world = scenario(500, |_, _| {});
        let actions = next_day(&mut world, day(1, 31));
        assert_eq!(
            actions
                .iter()
                .filter(|action| matches!(action, PeaceAiAction::StartRecruitment { .. }))
                .count(),
            1
        );
        assert_eq!(
            world
                .recruitments()
                .values()
                .flatten()
                .filter(|order| order.country == "AAA" && order.kind == UnitKind::Infantry)
                .count(),
            1
        );
        let mut world = scenario(500, |_, _| {});
        let opening = day(1, 1);
        let mut simulation = Simulation::new(opening);
        recruit_army(&mut world, "AAA", 1, 3, opening, &mut simulation);
        let decisions = advance_to(&mut simulation, &mut world, day(3, 1));
        assert!(
            !decisions
                .iter()
                .flat_map(|decision| &decision.actions)
                .any(|action| matches!(action, PeaceAiAction::StartRecruitment { .. }))
        );
        assert!(world.recruitments().is_empty());
    }

    #[test]
    fn monthly_orders_wait_for_the_first_and_follow_tag_order() {
        let mut world = scenario(200, |_, _| {});
        world
            .countries
            .get_mut("CCC")
            .unwrap()
            .finances
            .refund(Money::from(200));
        let mut simulation = Simulation::new(day(1, 30));
        assert!(
            simulation
                .advance_days(&mut world, 1, Some("BBB"))
                .peace_decisions
                .is_empty()
        );
        let step = simulation.advance_days(&mut world, 1, Some("BBB"));
        assert_eq!(
            step.peace_decisions
                .into_iter()
                .map(|decision| decision.country)
                .collect::<Vec<_>>(),
            ["AAA", "CCC"]
        );
        assert!(
            simulation
                .advance_days(&mut world, 1, Some("BBB"))
                .peace_decisions
                .is_empty()
        );
    }

    #[test]
    fn protected_player_becomes_eligible_at_the_next_annual_assessment() {
        let mut world = scenario(0, |_, _| {});
        world
            .countries
            .get_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(300));
        let opening = day(1, 1);
        let mut simulation = Simulation::new(opening);
        for _ in 0..3 {
            command(
                &mut world,
                Command::StartRecruitment {
                    country: "AAA".into(),
                    province: 1,
                    kind: UnitKind::Infantry,
                },
                opening,
            );
        }
        simulation.advance_days(&mut world, 15, None);
        assert!(!has_declaration(
            &advance_to(&mut simulation, &mut world, day(2, 1)),
            "BBB"
        ));
        let next = GameDate::new(1445, 2, 1).unwrap();
        let actions = advance_to(&mut simulation, &mut world, next);
        assert!(has_declaration(&actions, "BBB"));
        assert!(world.at_war("AAA", "BBB"));
    }

    #[test]
    fn both_human_countries_are_protected_and_excluded_from_ai_orders() {
        let mut world = scenario(200, |_, _| {});
        world.land_routes.get_mut(&3).unwrap().insert(5, 5);
        world.land_routes.insert(5, BTreeMap::from([(3, 5)]));
        let opening = day(1, 1);
        let assessment = day(2, 1);
        let armies = BTreeMap::from([("AAA".into(), (3, 100_000))]);
        let choose = |humans: &[&str]| {
            world
                .choose_war_target_with_allies("AAA", humans, assessment, opening, 3, &armies)
                .map(|(target, _)| target)
        };
        assert_eq!(choose(&["BBB"]).as_deref(), Some("CCC"));
        assert_eq!(choose(&["CCC"]).as_deref(), Some("BBB"));
        assert_eq!(choose(&["CCC", "BBB"]), None);

        world.set_ai_trace_enabled(true);
        let monthly = world.direct_peace_ai(&["CCC", "BBB"], assessment, opening, None);
        assert_eq!(
            monthly
                .iter()
                .map(|decision| decision.country.as_str())
                .collect::<Vec<_>>(),
            ["AAA"]
        );
        for tag in ["BBB", "CCC"] {
            command(
                &mut world,
                Command::SetArmyMaintenance {
                    country: tag.into(),
                    ratio_permille: 500,
                },
                assessment,
            );
        }
        command(
            &mut world,
            Command::DeclareWar {
                attacker: "BBB".into(),
                defender: "CCC".into(),
            },
            assessment,
        );
        assert!(
            world
                .mobilize_war_economies(&["CCC", "BBB"], assessment)
                .is_empty()
        );
        assert!(
            world
                .direct_war_ai_observed(&["CCC", "BBB"], assessment, None)
                .is_empty()
        );
    }

    #[test]
    fn annual_declaration_defers_refits_but_peaceful_assessment_keeps_them() {
        use crate::{CountryMilitary, TechnologyRules, UnitModel};

        let mut military = CountryMilitary::from_shared(&rules().combat);
        military.infantry_unit = "old".into();
        let mut improved = military.infantry.clone();
        improved.offensive_shock += 2;
        let mut world = scenario(300, |country, _| country.military = Some(military))
            .with_technology_rules(TechnologyRules {
                unit_models: vec![UnitModel {
                    name: "new".into(),
                    group: None,
                    kind: UnitKind::Infantry,
                    level: 0,
                    combat: improved,
                }],
                ..Default::default()
            });
        world
            .country_mut("BBB")
            .unwrap()
            .finances
            .refund(Money::from(50));
        let opening = GameDate::new(1443, 12, 1).unwrap();
        let mut preparation = Simulation::new(opening);
        recruit_army(&mut world, "AAA", 1, 3, opening, &mut preparation);
        let at = preparation.clock().date();
        recruit_army(&mut world, "BBB", 4, 1, at, &mut preparation);
        let opening = day(1, 31);

        // BBB is the only neighbor eligible for declaration unless player protection applies.
        let mut peaceful = world.clone();
        let actions = next_day(&mut peaceful, opening);
        assert!(!peaceful.at_war("AAA", "BBB"));
        assert!(actions.iter().any(
            |action| matches!(action, PeaceAiAction::SelectLandUnit { unit, .. } if unit == "new")
        ));
        let refitted = &peaceful
            .armies()
            .values()
            .find(|army| army.country == "AAA")
            .unwrap()
            .regiments;
        assert!(
            refitted
                .iter()
                .all(|regiment| regiment.unit == "new" && regiment.morale == 0)
        );

        let result = Simulation::new(opening).advance_days(&mut world, 1, Some("CCC"));
        assert!(has_declaration(&result.peace_decisions, "BBB"));
        assert!(world.at_war("AAA", "BBB"));
        let attacker = result
            .peace_decisions
            .iter()
            .find(|decision| decision.country == "AAA")
            .unwrap();
        assert!(
            !attacker
                .actions
                .iter()
                .any(|action| matches!(action, PeaceAiAction::SelectLandUnit { .. }))
        );
        assert_eq!(world.country_military("AAA").unwrap().infantry_unit, "old");
        let regiments = &world
            .armies()
            .values()
            .find(|army| army.country == "AAA")
            .unwrap()
            .regiments;
        assert!(
            regiments
                .iter()
                .all(|regiment| regiment.unit == "old" && regiment.morale > 0)
        );
    }

    #[test]
    fn annual_declaration_uses_allied_call_to_arms_action() {
        let mut world = scenario(0, |_, _| {});
        world
            .countries
            .get_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(300));
        world.diplomacy.add_alliance("AAA", "CCC");
        world
            .provinces
            .get_mut(&4)
            .unwrap()
            .cores
            .insert("AAA".into());
        let opening = day(1, 1);
        let mut simulation = Simulation::new(opening);
        recruit_army(&mut world, "AAA", 1, 3, opening, &mut simulation);
        let actions = advance_to(
            &mut simulation,
            &mut world,
            GameDate::new(1445, 2, 1).unwrap(),
        );
        let declaration = actions.iter().find_map(|decision| {
            decision.actions.iter().find_map(|action| match action {
                PeaceAiAction::DeclareWarWithAllies { defender, allies }
                    if decision.country == "AAA" =>
                {
                    Some((defender, allies))
                }
                _ => None,
            })
        });
        let (defender, allies) = declaration.expect("allied declaration");
        assert_eq!(defender, "BBB");
        assert_eq!(allies, &["CCC".to_owned()]);
        assert_eq!(
            world.wars_of("AAA").next().unwrap().casus_belli(),
            CasusBelli::Reconquest { province: 4 }
        );
        assert!(world.war_allies("AAA", "CCC"));
    }

    #[test]
    fn refused_ally_is_excluded_from_war_power_and_call_list() {
        let mut world = scenario(0, |_, _| {});
        for tag in ["AAA", "BBB", "CCC"] {
            world
                .countries
                .get_mut(tag)
                .unwrap()
                .finances
                .refund(Money::from(1_000));
        }
        world.diplomacy.add_alliance("AAA", "CCC");
        world.diplomacy.add_historical_rival("CCC", "AAA");
        let opening = day(1, 1);
        let mut simulation = Simulation::new(opening);
        recruit_army(&mut world, "AAA", 1, 3, opening, &mut simulation);
        recruit_army(&mut world, "BBB", 4, 10, opening, &mut simulation);
        recruit_army(&mut world, "CCC", 5, 10, opening, &mut simulation);
        let decisions = advance_to(
            &mut simulation,
            &mut world,
            GameDate::new(1445, 2, 1).unwrap(),
        );
        assert!(!has_declaration(&decisions, "BBB"));
        assert!(!world.at_war("AAA", "BBB"));
    }

    #[test]
    fn overextension_bankruptcy_and_truce_prevent_declaration() {
        let opening = day(1, 1);
        for blocker in ["overextension", "bankruptcy", "truce", "debt"] {
            let mut world = scenario(200, |_, provinces| {
                if blocker == "overextension" {
                    provinces.get_mut(&2).unwrap().cores.clear();
                }
            });
            let mut simulation = Simulation::new(opening);
            recruit_army(&mut world, "AAA", 1, 3, opening, &mut simulation);
            let before = GameDate::new(1445, 1, 31).unwrap();
            advance_to(&mut simulation, &mut world, before);
            if blocker == "truce" {
                command(
                    &mut world,
                    Command::DeclareWar {
                        attacker: "AAA".into(),
                        defender: "BBB".into(),
                    },
                    before,
                );
                command(
                    &mut world,
                    Command::MakePeace {
                        proposer: "AAA".into(),
                        target: "BBB".into(),
                        provinces: vec![],
                    },
                    before,
                );
            }
            if blocker == "bankruptcy" {
                command(
                    &mut world,
                    Command::TakeLoan {
                        country: "AAA".into(),
                    },
                    before,
                );
                command(
                    &mut world,
                    Command::DeclareBankruptcy {
                        country: "AAA".into(),
                    },
                    before,
                );
            }
            if blocker == "debt" {
                command(
                    &mut world,
                    Command::TakeLoan {
                        country: "AAA".into(),
                    },
                    before,
                );
                let cash = world.countries["AAA"].finances.treasury();
                world.countries.get_mut("AAA").unwrap().finances.spend(cash);
            }
            assert!(
                !has_declaration(
                    &advance_to(
                        &mut simulation,
                        &mut world,
                        GameDate::new(1445, 2, 1).unwrap()
                    ),
                    "BBB"
                ),
                "{blocker}"
            );
            assert!(!world.at_war("AAA", "BBB"), "{blocker}");
        }
    }

    #[test]
    fn equal_armies_do_not_trigger_a_declaration() {
        let mut world = scenario(0, |_, _| {});
        for country in ["AAA", "BBB"] {
            world
                .countries
                .get_mut(country)
                .unwrap()
                .finances
                .refund(Money::from(40));
        }
        let opening = day(1, 1);
        let mut simulation = Simulation::new(opening);
        for (tag, province) in [("AAA", 1), ("BBB", 4)] {
            for _ in 0..3 {
                command(
                    &mut world,
                    Command::StartRecruitment {
                        country: tag.into(),
                        province,
                        kind: UnitKind::Infantry,
                    },
                    opening,
                );
            }
        }
        advance_to(
            &mut simulation,
            &mut world,
            GameDate::new(1445, 1, 31).unwrap(),
        );
        assert!(!has_declaration(
            &advance_to(
                &mut simulation,
                &mut world,
                GameDate::new(1445, 2, 1).unwrap()
            ),
            "BBB"
        ));
        assert!(!world.at_war("AAA", "BBB"));
    }

    #[test]
    fn year_of_ai_orders_has_identical_saved_bytes_after_reloading() {
        let opening = day(1, 1);
        let content = scenario(200, |country, provinces| {
            country.stability = -1;
            country.monarch_power.adm = 400;
            provinces.get_mut(&2).unwrap().cores.clear();
        });
        let save = |world: &World, simulation: &Simulation| SaveEnvelope {
            debug_tainted: false,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "fixture".into(),
            content_root: "fixture".into(),
            opening_date: opening,
            game: SavedGame::capture(world, simulation, "BBB"),
        };
        let mut left = content.clone();
        let mut left_sim = Simulation::new(opening);
        let first = left_sim.advance_days(&mut left, 180, Some("BBB"));
        assert!(!first.peace_decisions.is_empty());
        let bytes = SaveCodec::encode_json(&save(&left, &left_sim)).unwrap();
        let mut reloaded = SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(&content)
            .unwrap();
        left_sim.advance_days(&mut left, 185, Some("BBB"));
        reloaded
            .simulation
            .advance_days(&mut reloaded.world, 185, Some("BBB"));
        assert_eq!(
            SaveCodec::encode_json(&save(&left, &left_sim)).unwrap(),
            SaveCodec::encode_json(&save(&reloaded.world, &reloaded.simulation)).unwrap()
        );
        let mut same_opening = content;
        let mut simulation = Simulation::new(opening);
        simulation.advance_days(&mut same_opening, 365, Some("BBB"));
        assert_eq!(
            SaveCodec::encode_json(&save(&left, &left_sim)).unwrap(),
            SaveCodec::encode_json(&save(&same_opening, &simulation)).unwrap()
        );
    }
}
