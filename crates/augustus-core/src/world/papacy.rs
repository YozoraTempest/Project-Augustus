// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Command, DirtyDomains as D, EventKind, EventSink, GameDate, ModifierKey as K, Money,
    PapacyError as E, World,
    events::emit,
    papacy,
    script::{Evaluator, ScopeContext},
};
use std::collections::{BTreeMap, BTreeSet};

impl World {
    pub(super) fn catholic(&self, t: &str) -> bool {
        !self.papacy_rules.papal_tag.is_empty()
            && self.country(t).and_then(|c| c.religion.as_ref())
                == Some(&self.papacy_rules.religion)
            && self.owned_land_provinces(t).next().is_some()
    }
    pub(super) fn active_bull(&self) -> Option<&crate::GoldenBullDef> {
        let id = self.papacy.active_golden_bull.as_ref()?;
        self.papacy_rules.golden_bulls.iter().find(|b| &b.id == id)
    }
    pub(super) fn bull_mechanic(&self, key: &str) -> bool {
        self.active_bull()
            .is_some_and(|b| b.mechanics.contains(key))
    }
    fn papal_draw<T>(&mut self, pool: Vec<(T, u64)>) -> Option<T> {
        let total = pool.iter().map(|x| x.1).sum();
        if total == 0 {
            return None;
        }
        let mut roll = self.papacy.rng.next_bounded(total);
        pool.into_iter().find_map(|(item, weight)| {
            if roll < weight {
                Some(item)
            } else {
                roll -= weight;
                None
            }
        })
    }
    fn curia_provinces(&self, origin: bool) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.active_land().filter_map(move |id| {
            let p = &self.provinces[&id];
            let dev = p.development.total()?;
            let r = &self.papacy_rules;
            let europe = self
                .script_geography
                .get(&id)
                .and_then(|g| g.continent.as_deref())
                == Some("europe");
            if dev < u64::from(r.min_cardinal_dev) || p.religion.as_ref() != Some(&r.religion) {
                return None;
            }
            let ok = if origin {
                (europe || p.hre) && id != r.seat_of_papacy && id != 118
            } else {
                let tag = p.owner.as_ref()?;
                europe
                    && self.catholic(tag)
                    && !self.papacy.cardinal_provinces.contains(&id)
                    && self.cardinal_count(tag) < r.max_cardinals_per_country
            };
            ok.then_some((id, dev))
        })
    }
    pub(super) fn maintain_cardinals(&mut self, annual: bool) {
        if self.papacy_rules.papal_tag.is_empty() {
            return;
        }
        let mut counts = BTreeMap::new();
        let keep: BTreeSet<_> = self
            .papacy
            .cardinal_provinces
            .iter()
            .copied()
            .filter(|id| {
                let Some(p) = self.province(*id) else {
                    return false;
                };
                let Some(t) = p.owner.as_ref() else {
                    return false;
                };
                if !self.catholic(t) || p.religion.as_ref() != Some(&self.papacy_rules.religion) {
                    return false;
                }
                let n = counts.entry(t.clone()).or_insert(0usize);
                *n += 1;
                *n <= self.papacy_rules.max_cardinals_per_country
            })
            .collect();
        let lost = self.papacy.cardinal_provinces.len() - keep.len();
        self.papacy.cardinal_provinces = keep;
        for _ in 0..lost.max(usize::from(annual)) {
            if self.papacy.cardinal_provinces.len() >= self.papacy_rules.max_cardinals {
                break;
            }
            let pool = self.curia_provinces(false).collect();
            if let Some(id) = self.papal_draw(pool) {
                self.papacy.cardinal_provinces.insert(id);
            }
            self.change_log.mark(D::PAPACY | D::MODIFIERS);
        }
    }
    pub(super) fn hold_curia_election(&mut self, date: GameDate, sink: Option<&mut EventSink>) {
        let pool = self
            .papacy
            .countries
            .iter()
            .filter(|(t, _)| self.catholic(t))
            .map(|(t, s)| (t.clone(), u64::from(s.invested_influence)))
            .collect();
        let winner = self
            .papal_draw(pool)
            .or_else(|| {
                self.catholic(&self.papacy_rules.papal_tag)
                    .then(|| self.papacy_rules.papal_tag.clone())
            })
            .or_else(|| self.country_tags().find(|t| self.catholic(t)).cloned());
        for s in self.papacy.countries.values_mut() {
            s.invested_influence = 0;
        }
        self.papacy.active_golden_bull = None;
        let previous = std::mem::replace(&mut self.papacy.controller, winner.clone());
        if let Some(controller) = winner {
            emit(sink, date, || EventKind::CuriaControllerChanged {
                previous,
                controller,
            });
        }
        self.change_log
            .mark(D::PAPACY | D::MODIFIERS | D::DIPLOMACY);
    }
    pub(crate) fn settle_papacy(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let r = self.papacy_rules.clone();
        if r.papal_tag.is_empty() {
            return;
        }
        if self
            .papacy
            .controller
            .as_ref()
            .is_none_or(|t| !self.catholic(t))
        {
            self.hold_curia_election(date, sink.as_deref_mut());
        }
        self.maintain_cardinals(date.month() == 1);
        let tags: Vec<_> = self
            .country_tags()
            .filter(|t| self.catholic(t))
            .cloned()
            .collect();
        for t in tags {
            let influence = papacy::monthly_papal_influence_milli(self, &t).0 as u32;
            let tax = self.countries[&t]
                .finances
                .last_settlement()
                .map_or(Money::ZERO, |b| b.tax);
            let clergy = self
                .estates
                .countries
                .get(&t)
                .and_then(|s| s.slots.get("estate_church"))
                .map_or(Money::ONE, |s| {
                    Money::new(i64::from(s.land_share_milli), 5)
                        .max(r.papal_tithe_minimum_division_of_land)
                });
            let tithe = tax.max(Money::ZERO)
                * clergy
                * Money::new(i64::from(r.papal_tithe_permille), 3)
                * Money::new(self.country_factor(&t, K::CuriaTreasuryContribution), 3);
            let papacy = &mut *self.papacy;
            papacy.curia_treasury += tithe;
            let s = papacy.countries.entry(t.clone()).or_default();
            if t == r.papal_tag {
                if date.month() == 1 {
                    let weight = r.yearly_pope_invest_per_cardinal_milli.max(0) as usize
                        * papacy.cardinal_provinces.len();
                    s.invested_influence =
                        s.invested_influence.saturating_add((weight / 1000) as u32);
                }
            } else {
                s.influence_milli = s
                    .influence_milli
                    .saturating_add(influence)
                    .min(r.max_papal_influence_milli);
            }
            self.change_log.country(D::PAPACY, &t);
        }
        self.papacy.reform_desire_milli = self
            .papacy
            .reform_desire_milli
            .saturating_add_signed(papacy::monthly_reform_desire_milli(self));
        self.spread_reformation();
        if self.papacy.reform_desire_milli >= 100_000 && self.papacy.protestant_enabled_on.is_none()
        {
            self.papacy.protestant_enabled_on = Some(date);
        }
        if self.papacy.protestant_enabled_on.is_some() {
            let faith = self.reformation_faith().to_owned();
            self.start_reformation(&faith, date, sink.as_deref_mut());
        }
        if self.papacy.protestant_enabled_on.is_some_and(|d| {
            self.enabled_religions.contains("reformed")
                || self.papacy.reform_desire_milli >= 120_000
                || d.checked_add_months(180).is_some_and(|until| date >= until)
        }) {
            self.start_reformation("reformed", date, sink);
        }
        self.change_log.mark(D::PAPACY);
    }
    pub(super) fn expire_papal_actions(&mut self, date: GameDate) {
        if self.papacy.crusade_until.is_some_and(|d| d <= date) {
            self.papacy.crusade_target = None;
            self.papacy.crusade_until = None;
            self.change_log
                .mark(D::PAPACY | D::DIPLOMACY | D::MODIFIERS);
        }
        for (t, s) in &mut self.papacy.countries {
            if s.bought_indulgence_until.is_some_and(|d| d <= date) {
                s.bought_indulgence_until = None;
                self.change_log.country(D::PAPACY | D::MODIFIERS, t);
            }
        }
    }
    fn start_reformation(&mut self, faith: &str, date: GameDate, sink: Option<&mut EventSink>) {
        if self.enabled_religions.insert(faith.into()) {
            self.change_log.mark(D::AGES | D::PAPACY);
        }
        if self.papacy.reformation_centers.values().any(|f| f == faith) {
            return;
        }
        let pool = self.curia_provinces(true).collect();
        if let Some(id) = self.papal_draw(pool) {
            self.convert_by_center(id, faith);
            self.papacy.reformation_centers.insert(id, faith.into());
            emit(sink, date, || EventKind::ReformationStarted {
                religion: faith.into(),
                origin_province: id,
            });
        }
    }
    fn convert_by_center(&mut self, id: u32, faith: &str) {
        if let Some(c) = self.provinces[&id]
            .conversion
            .as_ref()
            .map(|c| c.country.clone())
        {
            self.clear_conversion(id, &c);
        }
        let p = self.provinces.get_mut(&id).unwrap();
        p.religion = Some(faith.into());
        self.change_log.map_control_provinces.insert(id);
        self.change_log.province(
            D::PAPACY | D::MODIFIERS | D::PROVINCE_ECO | D::MAP_CONTROL,
            id,
            p.owner.as_deref(),
        );
        self.maintain_cardinals(false);
    }
    pub(super) fn country_religion_changed(&mut self, t: &str) {
        if self.papacy_rules.papal_tag.is_empty() {
            return;
        }
        self.maintain_cardinals(false);
        if !self.catholic(t) {
            self.papacy.excommunicated.remove(t);
            if let Some(slot) = self.papacy.countries.get_mut(t) {
                slot.invested_influence = 0;
            }
        }
        self.change_log
            .country(D::PAPACY | D::DIPLOMACY | D::MODIFIERS, t);
        let Some(faith) = self.countries[t].religion.clone() else {
            return;
        };
        if (faith != self.reformation_faith() && faith != "reformed")
            || !self.enabled_religions.contains(&faith)
        {
            return;
        }
        if self
            .papacy
            .reformation_centers
            .values()
            .filter(|&f| f == &faith)
            .count()
            >= self.papacy_rules.max_christian_reform_centers
        {
            return;
        }
        if let Some(id) = self.countries[t].capital
            && id != self.papacy_rules.seat_of_papacy
            && !self.papacy.reformation_centers.contains_key(&id)
        {
            self.convert_by_center(id, &faith);
            self.papacy.reformation_centers.insert(id, faith);
        }
    }
    fn spread_reformation(&mut self) {
        for (id, faith) in self.papacy.reformation_centers.clone() {
            if self.province(id).and_then(|p| p.religion.as_ref()) != Some(&faith) {
                self.papacy.reformation_centers.remove(&id);
                continue;
            }
            let next = self.land_routes.get(&id).and_then(|n| {
                n.iter().find_map(|(&p, &distance)| {
                    (Money::from(distance)
                        <= self.papacy_rules.max_religious_center_spread_distance
                        && self.provinces[&p].religion.as_ref()
                            == Some(&self.papacy_rules.religion))
                    .then_some(p)
                })
            });
            if let Some(p) = next {
                self.convert_by_center(p, &faith);
            }
        }
    }
    pub(super) fn lift_excommunication(
        &mut self,
        t: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        if self.papacy.excommunicated.remove(t).is_some() {
            emit(sink, date, || EventKind::ExcommunicationChanged {
                target: t.into(),
                excommunicated: false,
            });
            self.change_log
                .country(D::PAPACY | D::DIPLOMACY | D::MODIFIERS, t);
        }
    }
    pub(super) fn influence_price(&self, t: &str, base: u32) -> u32 {
        (u64::from(base) * self.country_factor(t, K::CuriaPowersCost).max(0) as u64)
            .min(u64::from(u32::MAX)) as u32
    }
    fn validate_crusade(&self, target: &str) -> Result<(), E> {
        let r = &self.papacy_rules;
        if self.papacy.crusade_target.is_some() {
            return Err(E::CrusadeActive);
        }
        if self
            .age_rules
            .definitions
            .iter()
            .position(|a| a.id == self.ages.current_age)
            .is_some_and(|i| i >= 2)
            && !self.bull_mechanic("crusades_after_age_limit")
        {
            return Err(E::CrusadeAgeExpired);
        }
        if self
            .country(target)
            .and_then(|c| c.religion.as_ref())
            .and_then(|f| self.religion_rules.faiths.get(f))
            .is_none_or(|f| f.group == "christian")
            || self.owned_land_provinces(target).next().is_none()
        {
            return Err(E::InvalidCrusadeTarget);
        }
        let neighbor = self.owned_land_provinces(target).any(|id| {
            self.land_routes.get(&id).is_some_and(|edges| {
                edges.keys().any(|p| {
                    self.provinces[p]
                        .owner
                        .as_deref()
                        .is_some_and(|owner| self.catholic(owner))
                })
            })
        });
        if !neighbor {
            let dev = |t: &str| {
                self.owned_land_provinces(t)
                    .filter_map(|id| self.provinces[&id].development.total())
                    .sum::<u64>()
            };
            let size = dev(target);
            if self
                .country_tags()
                .filter(|c| self.diplomacy.subject(c).is_none() && dev(c) > size)
                .take(r.great_power_count)
                .count()
                >= r.great_power_count
                || self.diplomacy.subject(target).is_some()
            {
                return Err(E::InvalidCrusadeTarget);
            }
        }
        Ok(())
    }
    pub(crate) fn papal_order(
        &mut self,
        cmd: Command,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        use Command::*;
        let t = cmd.actor_country();
        if !self.catholic(t) {
            return Err(E::NotCatholic);
        }
        let r = self.papacy_rules.clone();
        let eval = Evaluator::new(self, date, humans);
        let scope = ScopeContext::country(t);
        let points = self
            .papacy
            .countries
            .get(t)
            .map_or(0, |s| s.influence_milli);
        match &cmd {
            InvestPapalInfluence { .. } => {
                if t == r.papal_tag || r.invest_step == 0 {
                    return Err(E::ActionNotAllowed);
                }
                let cost = self.influence_price(t, r.invest_step);
                if points < cost {
                    return Err(E::InsufficientInfluence);
                }
                let slot = self.papacy.countries.entry(t.into()).or_default();
                slot.influence_milli -= cost;
                slot.invested_influence = slot.invested_influence.saturating_add(r.invest_step);
            }
            TriggerPapalAction { action_id, .. } => {
                let a = r
                    .actions
                    .iter()
                    .find(|a| &a.id == action_id)
                    .ok_or(E::UnknownAction)?;
                if !eval.eval_bool(&scope, &a.potential) || !eval.eval_bool(&scope, &a.allow) {
                    return Err(E::ActionNotAllowed);
                }
                let cost = self.influence_price(t, a.influence_cost);
                let gold = Money::from(a.curia_treasury_cost);
                if points < cost {
                    return Err(E::InsufficientInfluence);
                }
                if self.papacy.curia_treasury < gold {
                    return Err(E::InsufficientCuriaTreasury);
                }
                self.country_effects(t, &a.effect, date, humans, sink.as_deref_mut(), |w| {
                    w.papacy.curia_treasury -= gold;
                    w.papacy
                        .countries
                        .entry(t.into())
                        .or_default()
                        .influence_milli -= cost;
                })
                .map_err(|_| E::ActionNotAllowed)?;
                emit(sink, date, || EventKind::PapalActionUsed {
                    country: t.into(),
                    action_id: action_id.clone(),
                });
            }
            BuyIndulgence { .. } => {
                if t == r.papal_tag
                    || self
                        .papacy
                        .countries
                        .get(t)
                        .is_some_and(|s| s.bought_indulgence_until.is_some())
                {
                    return Err(E::ActionNotAllowed);
                }
                let mut cost = self.country_monthly_budget(t).unwrap().total_income()
                    * Money::from(12)
                    * Money::new(i64::from(r.buy_indulgence_income_permille), 3);
                if self.papacy.excommunicated.contains_key(t) {
                    cost *= Money::new(i64::from(r.buy_indulgence_excomm_mult_permille), 3);
                }
                let cash = &mut self.countries.get_mut(t).unwrap().finances;
                if cash.treasury() < cost {
                    return Err(E::InsufficientDucats);
                }
                cash.spend(cost);
                self.papacy.curia_treasury +=
                    cost * Money::new(i64::from(r.buy_indulgence_treasury_permille), 3);
                self.papacy
                    .countries
                    .entry(t.into())
                    .or_default()
                    .bought_indulgence_until =
                    date.checked_add_months(u32::from(r.buy_indulgence_years) * 12);
                self.lift_excommunication(t, date, sink);
                self.change_log.country(D::TREASURY, t);
            }
            _ if self.papacy.controller.as_deref() != Some(t) => return Err(E::NotController),
            PickGoldenBull { bull_id, .. } => {
                if self.papacy.active_golden_bull.is_some() {
                    return Err(E::GoldenBullAlreadyActive);
                }
                let b = r
                    .golden_bulls
                    .iter()
                    .find(|b| &b.id == bull_id)
                    .ok_or(E::UnknownGoldenBull)?;
                if !eval.eval_bool(&scope, &b.potential) || !eval.eval_bool(&scope, &b.trigger) {
                    return Err(E::GoldenBullNotAllowed);
                }
                if self.papacy.curia_treasury < r.pick_golden_bull_cost {
                    return Err(E::InsufficientCuriaTreasury);
                }
                self.papacy.curia_treasury -= r.pick_golden_bull_cost;
                self.papacy.active_golden_bull = Some(bull_id.clone());
                emit(sink, date, || EventKind::GoldenBullPicked {
                    controller: t.into(),
                    bull_id: bull_id.clone(),
                });
            }
            ExcommunicateRuler { target, .. } => {
                if self
                    .papacy
                    .excommunicate_cooldown_until
                    .is_some_and(|d| date < d)
                {
                    return Err(E::ExcommunicateOnCooldown);
                }
                if target == t
                    || target == &r.papal_tag
                    || !self.catholic(target)
                    || self.papacy.excommunicated.contains_key(target)
                    || self.opinion_milli(&r.papal_tag, target).unwrap_or_default() >= 0
                    || self.papacy.countries.get(target).is_some_and(|s| {
                        s.influence_milli >= r.min_influence_prevent_excomm_milli
                            || s.bought_indulgence_until.is_some()
                    })
                {
                    return Err(E::TargetNotExcommunicable);
                }
                self.papacy.excommunicated.insert(target.clone(), date);
                self.papacy.excommunicate_cooldown_until =
                    date.checked_add_months(r.excommunicate_cooldown_months.into());
                self.change_log
                    .country(D::PAPACY | D::DIPLOMACY | D::MODIFIERS, target);
                emit(sink, date, || EventKind::ExcommunicationChanged {
                    target: target.clone(),
                    excommunicated: true,
                });
            }
            LiftExcommunication { target, .. } => {
                if !self.papacy.excommunicated.contains_key(target) {
                    return Err(E::TargetNotExcommunicated);
                }
                self.lift_excommunication(target, date, sink);
            }
            CallCrusade { target, .. } => {
                self.validate_crusade(target)?;
                self.papacy.crusade_target = Some(target.clone());
                self.papacy.crusade_until =
                    date.checked_add_months(u32::from(r.crusade_timeout_years) * 12);
            }
            _ => unreachable!(),
        }
        self.change_log
            .country(D::PAPACY | D::MODIFIERS | D::DIPLOMACY, t);
        Ok(())
    }
}

use crate::{
    ModifierAccumulator, ModifierEntry, ModifierScope, ModifierSource as Source, ModifierValue,
};
impl World {
    pub(super) fn collect_papal_modifiers(&self, t: &str, key: K, out: &mut ModifierAccumulator) {
        let r = &self.papacy_rules;
        if r.papal_tag.is_empty() {
            return;
        }
        let keys = self.modifier_keys.papal.get_or_init(|| {
            [
                &r.curia_controller_modifiers,
                &r.excommunicated_modifiers,
                &r.bought_indulgence_modifiers,
                &r.crusader_modifiers,
            ]
            .into_iter()
            .chain(r.golden_bulls.iter().map(|b| &b.modifiers))
            .flatten()
            .map(|v| v.0)
            .collect()
        });
        if !keys.contains(&key) || !self.catholic(t) {
            return;
        }
        let p = &self.papacy;
        let mut add = |values: &[(K, ModifierValue)], source: &dyn Fn() -> Source| {
            for &(k, value) in values {
                if k == key {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: source(),
                        value,
                    });
                }
            }
        };
        if p.controller.as_deref() == Some(t) {
            add(&r.curia_controller_modifiers, &|| Source::CuriaController);
        }
        if p.excommunicated.contains_key(t) {
            add(&r.excommunicated_modifiers, &|| Source::Excommunicated);
        }
        if p.countries
            .get(t)
            .is_some_and(|s| s.bought_indulgence_until.is_some())
        {
            add(&r.bought_indulgence_modifiers, &|| Source::BoughtIndulgence);
        }
        if p.crusade_target
            .as_ref()
            .is_some_and(|enemy| self.at_war(t, enemy))
        {
            add(&r.crusader_modifiers, &|| Source::TimedModifier {
                id: "crusader".into(),
            });
        }
        if let Some(b) = self.active_bull() {
            add(&b.modifiers, &|| Source::GoldenBull {
                bull_id: b.id.clone(),
            });
        }
    }
}
