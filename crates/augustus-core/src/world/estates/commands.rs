// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    Command, CommandError,
    compute::{BatchSize, per_owner},
    script::{ScriptError, TriggerExpr},
};
use EstateError as E;

impl World {
    pub(crate) fn estate_command(
        &mut self,
        cmd: Command,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
        mut ledger: Option<&mut crate::world::TradeLedger>,
    ) -> Result<(), CommandError> {
        let rules = self.estate_rules.clone();
        let grant = matches!(cmd, Command::GrantEstatePrivilege { .. });
        match cmd {
            Command::GrantEstatePrivilege {
                country,
                estate_id,
                privilege_id,
            }
            | Command::RevokeEstatePrivilege {
                country,
                estate_id,
                privilege_id,
            } => {
                let tag = &country;
                let state = self.estates.countries.get(tag).ok_or(E::UnknownCountry)?;
                let def = rules
                    .definitions
                    .iter()
                    .find(|d| d.id == estate_id)
                    .ok_or(E::UnknownEstate)?;
                let slot = state.slots.get(&estate_id).ok_or(E::EstateInactive)?;
                let p = rules
                    .privileges
                    .get(&privilege_id)
                    .ok_or(E::UnknownPrivilege)?;
                if p.estate_id != estate_id || !def.privileges.contains(&privilege_id) {
                    return Err(E::PrivilegeNotAllowed.into());
                }
                let held = slot.privileges.iter().find(|h| h.id == privilege_id);
                let eval = Evaluator::new(self, date, humans);
                let scope = ScopeContext::country(tag);
                if grant {
                    if held.is_some() {
                        return Err(E::PrivilegeAlreadyGranted.into());
                    }
                    if slot.privileges.len() >= rules.max_concurrent_privileges {
                        return Err(E::PrivilegeSlotsFull.into());
                    }
                    if p.land_share_milli > state.crown_land_milli as i32 {
                        return Err(E::InsufficientCrownLand.into());
                    }
                    if !eval.eval_bool(&scope, &p.is_valid)
                        || !eval.eval_bool(&scope, &p.can_select)
                    {
                        return Err(E::PrivilegeNotAllowed.into());
                    }
                    let cooldown_until = if p.cooldown_years == 0 {
                        None
                    } else {
                        Some(
                            date.checked_add_months(12 * u32::from(p.cooldown_years))
                                .ok_or(ScriptError::InvalidDate)?,
                        )
                    };
                    self.country_effects(
                        tag,
                        &p.on_granted,
                        date,
                        humans,
                        sink.as_deref_mut(),
                        |w| {
                            let s = w.estates.countries.get_mut(tag).unwrap();
                            s.transfer_land(&rules, &estate_id, p.land_share_milli);
                            s.slots.get_mut(&estate_id).unwrap().privileges.push(
                                GrantedPrivilege {
                                    id: privilege_id.clone(),
                                    granted_on: date,
                                    cooldown_until,
                                },
                            );
                        },
                    )?;
                } else {
                    if held
                        .ok_or(E::PrivilegeNotGranted)?
                        .cooldown_until
                        .is_some_and(|d| d > date)
                    {
                        return Err(E::PrivilegeOnCooldown.into());
                    }
                    if !eval.eval_bool(&scope, &p.can_revoke) {
                        return Err(E::CannotRevoke.into());
                    }
                    if slot.loyalty_milli
                        < self.estate_influence_milli(tag, &estate_id, date).unwrap()
                    {
                        return Err(E::LoyaltyBelowInfluence.into());
                    }
                    self.country_effects(
                        tag,
                        &p.on_revoked,
                        date,
                        humans,
                        sink.as_deref_mut(),
                        |w| {
                            let s = w
                                .estates
                                .countries
                                .get_mut(tag)
                                .unwrap()
                                .slots
                                .get_mut(&estate_id)
                                .unwrap();
                            s.privileges.retain(|h| h.id != privilege_id);
                            s.loyalty_milli = s
                                .loyalty_milli
                                .saturating_sub(rules.lost_privilege_loyalty_milli.unsigned_abs());
                        },
                    )?;
                }
                self.change_log.country(D::ESTATES | D::MODIFIERS, tag);
                emit(sink, date, || {
                    if grant {
                        EventKind::EstatePrivilegeGranted {
                            country,
                            estate_id,
                            privilege_id,
                        }
                    } else {
                        EventKind::EstatePrivilegeRevoked {
                            country,
                            estate_id,
                            privilege_id,
                        }
                    }
                });
            }
            Command::TriggerCrownLandInteraction {
                country,
                interaction_id,
            } => {
                let tag = &country;
                let state = self.estates.countries.get(tag).ok_or(E::UnknownCountry)?;
                let def = rules
                    .crown_land
                    .interactions
                    .iter()
                    .find(|d| d.id == interaction_id)
                    .ok_or(E::UnknownInteraction)?;
                if state
                    .interaction_cooldowns
                    .get(&interaction_id)
                    .is_some_and(|&d| d > date)
                {
                    return Err(E::InteractionOnCooldown.into());
                }
                let diet = interaction_id == "summon_the_diet";
                if diet && (state.active_agenda.is_some() || !state.pending_diet_offers.is_empty())
                {
                    return Err(E::AgendaAlreadyActive.into());
                }
                if state.slots.is_empty()
                    || !Evaluator::new(self, date, humans)
                        .eval_bool(&ScopeContext::country(tag), &def.trigger)
                {
                    return Err(E::InteractionNotAllowed.into());
                }
                let until = date
                    .checked_add_months(def.cooldown_months.into())
                    .ok_or(ScriptError::InvalidDate)?;
                let seize = interaction_id == "seize_land";
                if seize && (state.crown_land_milli >= FULL || self.wars_of(tag).next().is_some()) {
                    return Err(E::InteractionNotAllowed.into());
                }
                let effects = if seize {
                    &[][..]
                } else {
                    def.effect.as_slice()
                };
                self.apply_estate_change(tag, effects, ledger.as_deref_mut(), |world| {
                    if seize {
                        world.seize_land(tag, date);
                    } else {
                        world.country_effects(
                            tag,
                            effects,
                            date,
                            humans,
                            sink.as_deref_mut(),
                            |_| {},
                        )?;
                    }
                    let s = world.estates.countries.get_mut(tag).unwrap();
                    s.interaction_cooldowns
                        .insert(interaction_id.clone(), until);
                    Ok(())
                })?;
                let crown_land_milli = self.estates.countries[tag].crown_land_milli;
                emit(sink.as_deref_mut(), date, || {
                    EventKind::CrownLandInteractionUsed {
                        country: country.clone(),
                        interaction_id,
                        crown_land_milli,
                    }
                });
                if diet {
                    self.offer_agendas(tag, date, humans, sink, ledger);
                }
            }
            Command::SelectEstateAgenda {
                country,
                estate_id,
                agenda_id,
            } => {
                let state = self
                    .estates
                    .countries
                    .get(&country)
                    .ok_or(E::UnknownCountry)?;
                if state.active_agenda.is_some() {
                    return Err(E::AgendaAlreadyActive.into());
                }
                if state.pending_diet_offers.is_empty() {
                    return Err(E::NoPendingDiet.into());
                }
                let offer = state
                    .pending_diet_offers
                    .iter()
                    .find(|o| o.estate_id == estate_id && o.agenda_id == agenda_id)
                    .ok_or(E::AgendaNotOffered)?;
                let d = rules.agendas.get(&agenda_id).ok_or(E::AgendaNotOffered)?;
                let days = if d.max_days_active == 0 {
                    rules.agenda_default_days
                } else {
                    d.max_days_active
                };
                let active = ActiveEstateAgenda {
                    estate_id: estate_id.clone(),
                    agenda_id: agenda_id.clone(),
                    started_on: date,
                    expires_on: date
                        .checked_add_days(days)
                        .ok_or(ScriptError::InvalidDate)?,
                    target_province: offer.target_province,
                };
                let mut effects = d.pre_effect.clone();
                effects.extend_from_slice(&d.immediate_effect);
                self.apply_estate_change(&country, &effects, ledger, |world| {
                    world.country_effects(
                        &country,
                        &effects,
                        date,
                        humans,
                        sink.as_deref_mut(),
                        |w| {
                            let s = w.estates.countries.get_mut(&country).unwrap();
                            s.pending_diet_offers.clear();
                            s.active_agenda = Some(active);
                        },
                    )
                })?;
                emit(sink, date, || EventKind::EstateAgendaStarted {
                    country,
                    estate_id,
                    agenda_id,
                });
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    /// 批量执行王领和议程操作时，把复核信仰、政策等产生的跨国写入一并交给贸易账本。
    /// 操作失败时脚本已回滚，恢复此前的日结记录并返回原错误。
    fn apply_estate_change(
        &mut self,
        tag: &str,
        effects: &[crate::script::EffectStmt],
        ledger: Option<&mut crate::world::TradeLedger>,
        apply: impl FnOnce(&mut World) -> Result<(), ScriptError>,
    ) -> Result<(), ScriptError> {
        let tracked = ledger.map(|ledger| (ledger, self.take_change_log()));
        let result = apply(self);
        if result.is_ok() {
            self.change_log.country(D::ESTATES | D::MODIFIERS, tag);
        }
        if let Some((ledger, earlier)) = tracked {
            if result.is_ok() {
                ledger.transaction_committed(self, earlier.revision, tag, effects);
            }
            self.commit_change_log(earlier, Some(ledger));
        }
        result
    }

    fn offer_agendas(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
        ledger: Option<&mut crate::world::TradeLedger>,
    ) {
        let prices = ledger.as_deref();
        let discovery = std::cell::OnceCell::new();
        let rank = std::sync::OnceLock::new();
        let mut eval = Evaluator::new(self, date, humans);
        eval.discovery = Some(&discovery);
        eval.trade_rank = Some(&rank);
        let scope = ScopeContext::country(tag);
        let auto =
            eval.is_ai(tag) || eval.eval_bool(&scope, &TriggerExpr::HasEstateAgendaAutoCompletion);
        let rules = &self.estate_rules;
        let definitions: Vec<_> = self.estates.countries[tag]
            .slots
            .keys()
            .filter_map(|id| rules.definitions.iter().find(|d| d.id == *id))
            .filter(|d| !d.agendas.is_empty())
            .collect();
        let assess = |d: &EstateDef, eval: Evaluator<'_>| {
            d.agendas
                .iter()
                .filter_map(|id| rules.agendas.get(id))
                .filter(|a| {
                    a.selection_weight.base_milli > 0 && eval.eval_bool(&scope, &a.can_select)
                })
                .filter_map(|a| {
                    let weight = eval.eval_weight_milli(&scope, &a.selection_weight);
                    (weight > 0).then_some((weight, &a.id))
                })
                .collect::<Vec<_>>()
        };
        // 议程条件只读同一世界。分组和组内候选按原顺序返回，抽签留在提交线程。
        let choices = if definitions.len() > 1
            && definitions.iter().map(|d| d.agendas.len()).sum::<usize>() >= 96
        {
            let world = &*self;
            per_owner(
                &definitions,
                2,
                BatchSize::Ordinary,
                |d| d.agendas.len(),
                |d| {
                    let discovery = std::cell::OnceCell::new();
                    let mut eval = Evaluator::new(world, date, humans);
                    eval.discovery = Some(&discovery);
                    eval.trade_rank = Some(&rank);
                    eval.with_trade_ledger(prices, |eval| assess(d, eval))
                },
            )
        } else {
            eval.with_trade_ledger(prices, |eval| {
                definitions.iter().map(|d| assess(d, eval)).collect()
            })
        };
        let mut groups: Vec<_> = definitions
            .into_iter()
            .zip(choices)
            .filter_map(|(d, choices)| (!choices.is_empty()).then_some((&d.id, choices)))
            .collect();
        let mut selected = Vec::new();
        while !groups.is_empty() && selected.len() < 3 {
            let index = self.estates.rng.next_bounded(groups.len() as u64) as usize;
            let (estate_id, choices) = groups.remove(index);
            let mut roll = self
                .estates
                .rng
                .next_bounded(choices.iter().map(|(w, _)| w).sum());
            for (weight, agenda_id) in choices {
                if roll < weight {
                    selected.push((
                        weight,
                        DietAgendaOffer {
                            estate_id: estate_id.clone(),
                            agenda_id: agenda_id.clone(),
                            target_province: None,
                        },
                    ));
                    break;
                }
                roll -= weight;
            }
        }
        selected.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.agenda_id.cmp(&b.1.agenda_id))
        });
        let s = self.estates.countries.get_mut(tag).unwrap();
        s.pending_diet_offers = selected.into_iter().map(|(_, o)| o).collect();
        if auto && let Some(o) = s.pending_diet_offers.first().cloned() {
            let _ = self.estate_command(
                Command::SelectEstateAgenda {
                    country: tag.into(),
                    estate_id: o.estate_id,
                    agenda_id: o.agenda_id,
                },
                date,
                humans,
                sink,
                ledger,
            );
        }
    }

    fn seize_land(&mut self, tag: &str, date: GameDate) {
        let rules = &self.estate_rules;
        let s = self.estates.countries.get_mut(tag).unwrap();
        s.transfer_land(rules, "all", -5000);
        let mut angry = Vec::new();
        for (id, slot) in &mut s.slots {
            if slot.exempt(rules) {
                continue;
            }
            slot.loyalty_milli = slot.loyalty_milli.saturating_sub(20_000);
            if slot.loyalty_milli < rules.angry_threshold_milli {
                angry.push((id.clone(), slot.land_share_milli));
            }
        }
        for (id, share) in angry {
            self.estate_revolt(tag, &id, share, date);
        }
    }
}

/// 一次政府变更后的阶级资格台账；`effects` 为失去资格时需按原规则执行的失效效果。
#[derive(Debug, Default)]
pub(crate) struct EstateTransitionPlan {
    pub gained: Vec<String>,
    pub lost: Vec<String>,
    pub effects: Vec<(String, crate::script::EffectStmt)>,
}

impl World {
    fn estate_totals_conserved(&self, tag: &str) -> bool {
        let Some(state) = self.estates.countries.get(tag) else {
            return true;
        };
        let total = state
            .slots
            .values()
            .fold(u64::from(state.crown_land_milli), |sum, slot| {
                sum + u64::from(slot.land_share_milli)
            });
        total == u64::from(FULL)
    }

    /// 以 `probe` 的政府状态评估阶级资格差集；不修改任何状态，供报价与脚本预检使用。
    pub(crate) fn estate_transition_plan(
        &self,
        probe: &World,
        tag: &str,
        date: GameDate,
    ) -> Result<EstateTransitionPlan, crate::GovernmentReformBlock> {
        use crate::GovernmentReformBlock as Block;
        let mut plan = EstateTransitionPlan::default();
        let Some(state) = self.estates.countries.get(tag) else {
            return Ok(plan);
        };
        if self.estate_rules.definitions.is_empty() {
            return Ok(plan);
        }
        if !self.estate_totals_conserved(tag) {
            return Err(Block::EstateLandTransferUnsupported);
        }
        let eval = Evaluator::new(probe, date, None);
        let scope = ScopeContext::country(tag);
        for def in &self.estate_rules.definitions {
            if def.id == "estate_special" {
                continue;
            }
            let present = state.slots.contains_key(&def.id);
            let eligible = match eval.eval_tri(&scope, &def.trigger) {
                TriBool::True => true,
                TriBool::False => false,
                TriBool::Unknown => present,
            };
            if eligible && !present {
                plan.gained.push(def.id.clone());
            } else if !eligible && present {
                let slot = &state.slots[&def.id];
                if state
                    .active_agenda
                    .as_ref()
                    .is_some_and(|agenda| agenda.estate_id == def.id)
                {
                    return Err(Block::EstateAgendaActive);
                }
                for held in &slot.privileges {
                    let Some(privilege) = self.estate_rules.privileges.get(&held.id) else {
                        return Err(Block::EstatePrivilegeUnsupported);
                    };
                    if !privilege.on_revoked.is_empty()
                        || !self
                            .government_rules()
                            .direct_effects_supported(&privilege.on_invalid)
                    {
                        return Err(Block::EstatePrivilegeUnsupported);
                    }
                    for effect in &privilege.on_invalid {
                        plan.effects.push((def.id.clone(), effect.clone()));
                    }
                }
                plan.lost.push(def.id.clone());
            }
        }
        Ok(plan)
    }

    /// 政府事务提交前按最新世界状态收敛阶级资格；失去资格的不可安全处置状态使事务失败。
    pub(crate) fn reconcile_estates_after_government(
        &mut self,
        tag: &str,
        date: GameDate,
    ) -> Result<EstateTransitionPlan, crate::GovernmentReformBlock> {
        let plan = self.estate_transition_plan(self, tag, date)?;
        if plan.gained.is_empty() && plan.lost.is_empty() {
            return Ok(plan);
        }
        let Some(state) = self.estates.countries.get_mut(tag) else {
            return Ok(plan);
        };
        for id in &plan.gained {
            state
                .slots
                .entry(id.clone())
                .or_insert_with(|| CountryEstateSlot {
                    loyalty_milli: 50_000,
                    ..Default::default()
                });
        }
        for id in &plan.lost {
            if let Some(slot) = state.slots.remove(id) {
                state.crown_land_milli =
                    state.crown_land_milli.saturating_add(slot.land_share_milli);
            }
            state
                .pending_diet_offers
                .retain(|offer| offer.estate_id != *id);
        }
        self.change_log.country(D::ESTATES | D::MODIFIERS, tag);
        Ok(plan)
    }
}
