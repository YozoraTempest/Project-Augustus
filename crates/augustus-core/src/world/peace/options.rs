// SPDX-License-Identifier: GPL-3.0-only

use super::{
    D, EventKind, EventSink, GameDate, Money, PeaceTerms, TreatyError, War, WarSide, World, emit,
    scale_cost,
};
use crate::{
    CasusBelli, MonarchPowerKind,
    diplomacy::MAX_AE_MILLI,
    peace::{PeaceQuote, development_cost},
    script::{EffectStmt, Evaluator, ScopeContext, ScopeRef, ScopeTarget, ScriptedWarscoreCost},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct SpecialPrice {
    pub(super) cost_milli: i64,
    pub(super) prestige_milli: i32,
    pub(super) loss_milli: i32,
    pub(super) ae_milli: i32,
    pub(super) dip: u32,
    makes_subject: bool,
}

const NATIVE: [&str; 4] = [
    "po_concede_defeat",
    "po_become_vassal",
    "po_humiliate_rival",
    "po_give_up_claim",
];

fn context(recipient: &str, payer: &str) -> ScopeContext {
    let mut ctx = ScopeContext::country(recipient);
    ctx.from = ScopeTarget::Country(payer.into());
    ctx
}

fn scaled(amount: i64, coefficient: Money) -> Option<i64> {
    i64::try_from(Money::from(amount).checked_mul(coefficient)?.round()).ok()
}

impl World {
    /// 列出当前战争的候选项。双方对调时按新的受领国和付出国重新求值。
    pub(super) fn special_choices(
        &self,
        war: &War,
        parties: (&str, &str),
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Vec<(String, i64, u32)> {
        let (_, payer) = parties;
        let mut ids = NATIVE.into_iter().map(String::from).collect::<Vec<_>>();
        ids.extend(
            self.diplomacy
                .rivals_of(payer)
                .map(|tag| format!("po_end_rivalry:{tag}")),
        );
        ids.extend(
            self.diplomacy
                .subjects
                .iter()
                .filter(|(_, tie)| tie.overlord == payer)
                .map(|(tag, _)| format!("po_release_vassals:{tag}")),
        );
        ids.extend(
            self.script_catalog
                .scripted_peace_treaties
                .keys()
                .filter(|id| !NATIVE.contains(&id.as_str()))
                .cloned(),
        );
        ids.into_iter()
            .filter_map(|id| {
                let price =
                    self.special_price(war, parties, &id, PeaceTerms::default(), date, humans)?;
                Some((id, price.cost_milli, price.dip))
            })
            .collect()
    }

    pub(super) fn price_special_terms(
        &self,
        war: &War,
        parties: (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<SpecialPrice, TreatyError> {
        let mut price = SpecialPrice::default();
        let mut seen = BTreeSet::new();
        for id in terms.special_terms {
            if !seen.insert(id)
                || terms.take_mandate
                || (id == "po_concede_defeat"
                    && (terms.independence
                        || terms.ducats_loans != 0
                        || !terms.provinces.is_empty()
                        || !terms.annul_alliances.is_empty()
                        || !terms.return_cores.is_empty()
                        || terms.special_terms.len() != 1))
            {
                return Err(TreatyError::InvalidSpecialTerm);
            }
            let row = self
                .special_price(war, parties, id, terms, date, humans)
                .ok_or(TreatyError::InvalidSpecialTerm)?;
            if row.makes_subject && price.makes_subject {
                return Err(TreatyError::InvalidSpecialTerm);
            }
            price.makes_subject |= row.makes_subject;
            price.cost_milli = price.cost_milli.saturating_add(row.cost_milli);
            price.dip = price
                .dip
                .checked_add(row.dip)
                .ok_or(TreatyError::InvalidSpecialTerm)?;
            price.prestige_milli = price.prestige_milli.saturating_add(row.prestige_milli);
            price.loss_milli = price.loss_milli.saturating_add(row.loss_milli);
            price.ae_milli = price.ae_milli.saturating_add(row.ae_milli);
        }
        if price.dip > self.countries[parties.0].monarch_power.dip {
            return Err(TreatyError::InsufficientDiplomaticPower);
        }
        Ok(price)
    }

    /// 目录、预览、发送与签字共用此项检查；未知目标、脚本写入或无效组合没有报价。
    fn special_price(
        &self,
        war: &War,
        (recipient, payer): (&str, &str),
        key: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Option<SpecialPrice> {
        let (id, target) = key
            .split_once(':')
            .map_or((key, None), |(id, tag)| (id, Some(tag)));
        let rules = &self.diplomacy_rules.peace;
        let goals = &self.diplomacy_rules.war_goals;
        let attacking = war.side_of(recipient)? == WarSide::Attacker;
        let cb = war.casus_belli();
        if matches!(
            cb,
            crate::CasusBelli::Covert(_) | crate::CasusBelli::Revolution(_)
        ) {
            return None;
        }
        let factors = goals.option_factors(war, attacking, id);
        let allowed = factors.is_some();
        let factors = factors.unwrap_or_default();
        let mut result = SpecialPrice::default();
        let remaining = || {
            self.owned_land_provinces(payer).filter(|p| {
                !terms.provinces.contains(p) && !terms.return_cores.iter().any(|(id, _)| p == id)
            })
        };
        let mut loss = None;
        let (cost, prestige, ae) = match (id, target) {
            ("po_concede_defeat", None) => (
                rules.concede_cost_milli.into(),
                rules.concede_prestige_milli.into(),
                0,
            ),
            ("po_humiliate_rival", None) if self.diplomacy.rival(recipient, payer) => {
                loss = Some(i64::from(rules.humiliate_loss_milli));
                (
                    rules.humiliate_cost_milli.into(),
                    rules.humiliate_prestige_milli.into(),
                    0,
                )
            }
            ("po_give_up_claim", None)
                if self
                    .owned_land_provinces(recipient)
                    .any(|id| self.diplomacy.has_claim(payer, id)) =>
            {
                (rules.renounce_claims_cost_milli.into(), 0, 0)
            }
            ("po_end_rivalry", Some(tag)) if self.diplomacy.rival(payer, tag) => (
                rules.end_rivalry_cost_milli.into(),
                rules.end_rivalry_prestige_milli.into(),
                0,
            ),
            ("po_release_vassals", Some(tag))
                if self
                    .diplomacy
                    .subject(tag)
                    .is_some_and(|tie| tie.overlord == payer)
                    && war.side_of(tag) == war.side_of(payer) =>
            {
                let dev = self
                    .owned_land_provinces(tag)
                    .filter_map(|id| self.provinces[&id].development.total())
                    .sum();
                (
                    development_cost(dev, rules.release_cost_permille),
                    development_cost(dev, rules.release_prestige_milli),
                    0,
                )
            }
            ("po_become_vassal", None)
                if self.subject_tie(recipient).is_none()
                    && self.subject_tie(payer).is_none()
                    && remaining().next().is_some() =>
            {
                result.makes_subject = true;
                let dev = remaining()
                    .filter_map(|id| self.provinces[&id].development.total())
                    .sum();
                let raw = development_cost(dev, rules.vassal_cost_permille);
                (
                    scale_cost(raw, self.territorial_peace_factor(war, payer).into()),
                    development_cost(dev, rules.vassal_prestige_milli),
                    development_cost(dev, rules.vassal_ae_milli),
                )
            }
            (_, None) if !NATIVE.contains(&id) => {
                let rule = self.script_catalog.scripted_peace_treaties.get(id)?;
                if (rule.requires_is_allowed && !allowed)
                    || (rule.applies_to_war_target && payer != war.defender())
                    || (rule.requires_demand_independence
                        && !terms.independence
                        && cb == CasusBelli::ColonialIndependence
                        && attacking)
                    || (rule.is_make_subject && remaining().next().is_none())
                {
                    return None;
                }
                let evaluator = Evaluator::new(self, date, humans);
                let ctx = context(recipient, payer);
                if !evaluator.eval_bool(&ctx, &rule.is_visible)
                    || !evaluator.eval_bool(&ctx, &rule.is_allowed)
                {
                    return None;
                }
                let mut unknown = Vec::new();
                for effect in &rule.effect {
                    if !effect.has_scoped_body() {
                        effect.unsupported_writes(&mut unknown);
                    }
                }
                if !unknown.is_empty() {
                    return None;
                }
                result.makes_subject = rule.is_make_subject;
                let mut cost = self.scripted_option_cost(payer, &rule.warscore_cost, terms)?;
                if let Some(cap) = rule.warscore_cap {
                    cost = cost.min(scaled(1000, cap)?);
                }
                if !allowed && rule.power_cost_base > Money::ZERO {
                    let institutions = self.institution_rules();
                    let primitive = institutions
                        .technology_groups
                        .get(payer)
                        .is_some_and(|id| institutions.primitive_technology_groups.contains(id));
                    let rate = if primitive {
                        rules.primitive_power_permille
                    } else {
                        rules.non_goal_power_permille
                    };
                    let milli = scale_cost(scaled(cost, rule.power_cost_base)?, rate.into());
                    result.dip = u32::try_from(milli / 1000).ok()?;
                }
                (
                    cost,
                    scaled(cost, rule.prestige_base)?,
                    scaled(cost, rule.ae_base)?,
                )
            }
            _ => return None,
        };
        result.cost_milli = scale_cost(cost, factors.peace_cost_permille.into());
        if cost < 0 || result.cost_milli < 0 {
            return None;
        }
        result.prestige_milli =
            i32::try_from(scale_cost(prestige, factors.prestige_permille.into())).ok()?;
        result.loss_milli = i32::try_from(loss.unwrap_or(i64::from(result.prestige_milli))).ok()?;
        result.ae_milli = i32::try_from(scale_cost(ae, factors.badboy_permille.into())).ok()?;
        Some(result)
    }

    fn scripted_option_cost(
        &self,
        payer: &str,
        rates: &ScriptedWarscoreCost,
        terms: PeaceTerms<'_>,
    ) -> Option<i64> {
        let mut total = scaled(1000, rates.no_provinces)?;
        let capital = self.country(payer)?.capital;
        for id in self.owned_land_provinces(payer) {
            let group = if terms.provinces.contains(&id) {
                rates.conquered
            } else if terms.return_cores.iter().any(|entry| entry.0 == id) {
                rates.returned_core
            } else {
                rates.owner_keeps
            };
            let dev = self.provinces[&id].development.total()?;
            let base = self
                .diplomacy_rules
                .peace
                .province_cost(dev, Some(id) == capital, true)
                .total;
            total = total.checked_add(scaled(base, rates.all_provinces.checked_add(group)?)?)?;
        }
        if !rates.cancelled_subject.is_zero() {
            for tag in terms
                .special_terms
                .iter()
                .filter_map(|id| id.strip_prefix("po_release_vassals:"))
            {
                total = total.checked_add(scaled(
                    self.country_province_cost_milli(tag)?,
                    rates.cancelled_subject,
                )?)?;
            }
        }
        Some(total)
    }

    pub(super) fn add_special_ae(
        &self,
        impacts: &mut BTreeMap<String, i32>,
        recipient: &str,
        payer: &str,
        ae: i32,
    ) {
        if ae <= 0 {
            return;
        }
        let Some(id) = self.countries[payer]
            .capital
            .or_else(|| self.owned_land_provinces(payer).next())
        else {
            return;
        };
        let factor = i128::from(self.country_factor(recipient, crate::ModifierKey::AeImpact));
        for (observer, percent) in self.ae_neighbours(id, recipient, payer) {
            let amount = (i128::from(ae) * percent * factor / 100_000)
                .clamp(0, i128::from(MAX_AE_MILLI)) as i32;
            let capacity = MAX_AE_MILLI
                - self
                    .diplomacy
                    .aggressive_expansion_milli(observer, recipient);
            if amount > 0 && capacity > 0 {
                let entry = impacts.entry(observer.into()).or_default();
                *entry = entry.saturating_add(amount).min(capacity);
            }
        }
    }

    pub(super) fn apply_special_terms(
        &mut self,
        (recipient, payer): (&str, &str),
        ids: &[String],
        quote: &PeaceQuote,
        (date, humans): (GameDate, Option<&[&str]>),
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), TreatyError> {
        if quote.diplomatic_power > 0 {
            self.country_mut(recipient)
                .unwrap()
                .monarch_power
                .spend(MonarchPowerKind::Dip, quote.diplomatic_power)
                .map_err(|_| TreatyError::InsufficientDiplomaticPower)?;
            self.change_log.country(D::MONARCH_PWR, recipient);
        }
        if quote.prestige_lost_milli > 0 {
            self.country_mut(payer)
                .unwrap()
                .add_prestige_milli(-quote.prestige_lost_milli);
            self.change_log.country(
                D::MODIFIERS | D::SCRIPT | D::MILITARY | D::DIPLOMACY | D::TREASURY,
                payer,
            );
        }
        let catalog = self.script_catalog.clone();
        for key in ids {
            let mut ctx = context(recipient, payer);
            let effects: &[EffectStmt] = if key.starts_with("po_end_rivalry:") {
                // 已在交割领土和附属关系前执行，禁期从同一个签约日算起。
                continue;
            } else if let Some(tag) = key.strip_prefix("po_release_vassals:") {
                ctx = context(tag, payer);
                &[EffectStmt::GrantIndependence]
            } else {
                match key.as_str() {
                    "po_concede_defeat" | "po_humiliate_rival" => continue,
                    "po_become_vassal" => &[EffectStmt::CreateVassal(ScopeRef::From)],
                    "po_give_up_claim" => {
                        let owned = self
                            .owned_land
                            .get(recipient)
                            .ok_or(TreatyError::InvalidSpecialTerm)?;
                        let diplomacy = &mut *self.diplomacy;
                        for claims in [&mut diplomacy.claims, &mut diplomacy.permanent_claims] {
                            if let Some(set) = claims.get_mut(payer) {
                                set.retain(|p| !owned.contains(p));
                                if set.is_empty() {
                                    claims.remove(payer);
                                }
                            }
                        }
                        self.change_log.country(D::DIPLOMACY | D::SCRIPT, payer);
                        continue;
                    }
                    _ => {
                        &catalog
                            .scripted_peace_treaties
                            .get(key)
                            .ok_or(TreatyError::InvalidSpecialTerm)?
                            .effect
                    }
                }
            };
            self.diplomatic_script_effects(&mut ctx, effects, date, humans, sink.as_deref_mut())
                .map_err(|_| TreatyError::InvalidSpecialTerm)?;
            if key == "po_become_vassal" {
                if self.subject_tie(payer) != Some((recipient, "vassal")) {
                    return Err(TreatyError::InvalidSpecialTerm);
                }
                emit(sink.as_deref_mut(), date, || EventKind::SubjectChanged {
                    overlord: recipient.into(),
                    subject: payer.into(),
                    kind: Some(crate::SubjectKind::Vassal),
                });
            } else if let Some(tag) = key.strip_prefix("po_release_vassals:") {
                if self.subject_tie(tag).is_some() {
                    return Err(TreatyError::InvalidSpecialTerm);
                }
                emit(sink.as_deref_mut(), date, || EventKind::SubjectChanged {
                    overlord: payer.into(),
                    subject: tag.into(),
                    kind: None,
                });
            }
        }
        Ok(())
    }
}
