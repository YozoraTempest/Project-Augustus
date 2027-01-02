// SPDX-License-Identifier: GPL-3.0-only

//! 卫队与普通团共用兵种、型号与战斗公式。以下输入只在军事域结算时派生。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub mod ai;
pub mod costs;
pub mod drill;
pub mod orders;
mod unit_effects;
pub use unit_effects::{LevyCost, RegimentEffects, ShipEffects, UnitEffects};
pub mod quota;
pub mod recruitment;
pub(crate) mod strikes;

#[derive(Clone, Copy, Debug, Default, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegimentClass {
    #[default]
    Regular,
    RevolutionaryGuard,
    Samurai,
    Tercio,
    Musketeer,
    Qizilbash,
    Mamluks,
    Hussars,
    Janissary,
    Cawa,
    Banner,
    Streltsy,
    Carolean,
    Cossacks,
    Rajput,
    Marine,
}

impl RegimentClass {
    /// 已由规则层分离的卫队专属来源，不能并入国家通用修正。
    fn guard_only<T: Default>(self, value: T) -> T {
        if self == Self::RevolutionaryGuard {
            value
        } else {
            T::default()
        }
    }
}

use crate::{
    Army, DirtyDomains as D, GameDate, Money, Recruitment, Regiment, SaveError, UnitKind, World,
    revolution_types::MilliPoints,
};
use drill::{
    ArmyDrill, DrillAccess, DrillModifiers, DrillRates, Professionalism, ProfessionalismSave,
};
use quota::{Quota, Shares};
use std::collections::BTreeMap;
use strikes::{Combatant, DamageModifiers, PhaseValues};

impl Serialize for Quota {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.cap, self.serving, self.queued).serialize(s)
    }
}
impl<'de> Deserialize<'de> for Quota {
    fn deserialize<T: serde::Deserializer<'de>>(d: T) -> Result<Self, T::Error> {
        let (cap, serving, queued) = Deserialize::deserialize(d)?;
        Ok(Self {
            cap,
            serving,
            queued,
        })
    }
}

impl RegimentClass {
    pub fn id(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Samurai => "samurai",
            Self::Musketeer => "musketeer",
            Self::Hussars => "hussars",
            Self::Marine => "marine",

            Self::Janissary => "janissary",
            Self::Cawa => "cawa",
            Self::Banner => "banner",

            Self::Streltsy => "streltsy",
            Self::Carolean => "carolean",
            Self::Cossacks => "cossacks",
            Self::Rajput => "rajput",

            Self::Qizilbash => "qizilbash",
            Self::Mamluks => "mamluks",
            Self::Tercio => "tercio",
            Self::RevolutionaryGuard => "revolutionary_guard",
        }
    }
}

pub type RaisedHook = fn(&mut World, u32, &Recruitment, GameDate) -> bool;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ConstructionTerms {
    pub cost: Money,
    pub personnel: Money,
    pub strength: Money,
    pub morale: Money,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GuardRules {
    pub recruitment_rules: recruitment::RecruitmentRules,
    pub unit_effects: UnitEffects,
    pub special_construction: std::collections::BTreeMap<String, ConstructionTerms>,
    pub emperor: bool,
    pub cradle: bool,
    pub allowed: Vec<UnitKind>,
    pub max_ratio: Money,
    pub reform_fractions: BTreeMap<String, Money>,
    pub full_zeal_fraction: Money,
    pub initial_strength: u32,
    pub recruitment: Money,
    pub maintenance: Money,
    pub reinforcement: Money,
    pub yearly_gain: i32,
    pub yearly_decay: i32,
    pub morale_factor: Money,
    pub movement: Money,
    pub annual_ppm: u32,
    pub guard_gain: i32,
    pub guard_decay: i32,
    pub guard_received: [i64; 2],
    pub full_received: [i64; 2],
    pub full_dealt: [i64; 2],
    pub professional_dealt: [i64; 2],
    pub professional_decay: i32,
    pub low_range: Option<[Money; 2]>,
    pub high_range: Option<[Money; 2]>,
    pub mercenary_cost: i32,
    pub mercenary_manpower: i32,
    pub professional_siege: i32,
    pub drill_budget: Money,
    pub debt_threshold: Money,
    pub stop_months: u32,
    #[serde(skip)]
    pub raised: Option<RaisedHook>,
}

#[derive(Debug, Clone, Default)]
pub struct GuardCountry {
    pub eligible: bool,
    pub fraction: Money,
    pub special_limit: Money,
    pub maintenance: Money,
    pub manpower: Money,
    pub attrition: Money,
    pub discipline: i64,
    pub received: [i64; 2],
    pub morale_received: i64,
    pub gain: i32,
    pub decay: i32,
    pub version: u64,
}

fn phases([fire, shock]: [i64; 2]) -> PhaseValues {
    PhaseValues { fire, shock }
}

impl GuardRules {
    fn scaled(balance: Money, [min, max]: [Money; 2]) -> Money {
        (balance.clamp(min, max) - min) / (max - min)
    }
    fn high(&self, balance: Money) -> Money {
        self.high_range
            .map_or(balance, |range| Self::scaled(balance, range))
    }

    pub(in crate::world) fn full_drill(&self) -> DamageModifiers {
        DamageModifiers {
            received: phases(self.full_received),
            dealt: phases(self.full_dealt),
            ..Default::default()
        }
    }
}

impl World {
    pub fn guard_rules_mut(&mut self) -> &mut GuardRules {
        &mut self.military.guard_rules
    }

    pub(in crate::world) fn guard_modifiers(&self, tag: &str) -> GuardCountry {
        self.military
            .guard_countries
            .get(tag)
            .cloned()
            .unwrap_or_default()
    }

    pub fn guard_country(&self, tag: &str) -> GuardCountry {
        self.military
            .guard_countries
            .get(tag)
            .cloned()
            .unwrap_or_else(|| {
                self.guard_government(tag, self.revolutionary_zeal(tag).map_or(0, |z| z.0))
            })
    }

    /// F28 在事务终点用最终热忱生成基础份额，再叠加已生效的决议与任务来源。
    pub fn guard_government(&self, tag: &str, zeal_milli: i32) -> GuardCountry {
        let rules = &self.military.guard_rules;
        if !rules.emperor || self.is_revolutionary(tag) != Some(true) {
            return GuardCountry::default();
        }
        let reform = self
            .government(tag)
            .into_iter()
            .flat_map(|gov| gov.selected_reforms())
            .filter_map(|key| rules.reform_fractions.get(key))
            .copied()
            .sum::<Money>();
        let zeal = Money::from(zeal_milli.clamp(0, 100_000)) / Money::from(100_000);
        GuardCountry {
            eligible: true,
            fraction: reform + rules.full_zeal_fraction * zeal,
            ..Default::default()
        }
    }

    /// 仅在整笔政府/革命事务结束时提交最终资格；份额为零仍可保留在建团。
    pub fn reconcile_guard_country(
        &mut self,
        tag: &str,
        mut country: GuardCountry,
        date: GameDate,
    ) {
        country.version = self.guard_country(tag).version + 1;
        let lost = !country.eligible || !self.military.guard_rules.emperor;
        self.military.guard_countries.insert(tag.into(), country);
        self.change_log.country(D::MILITARY | D::TREASURY, tag);
        if lost {
            self.cancel_guard_orders(tag, date);
        }
    }

    pub(in crate::world) fn reconcile_guard_orders(&mut self, date: GameDate) {
        let pending = self
            .recruitments()
            .values()
            .flatten()
            .filter(|o| o.class == RegimentClass::RevolutionaryGuard)
            .map(|o| o.country.clone())
            .collect::<BTreeSet<_>>();
        for tag in pending {
            if !self.military.guard_rules.emperor || !self.guard_country(&tag).eligible {
                self.cancel_guard_orders(&tag, date);
            }
        }
    }

    fn cancel_guard_orders(&mut self, tag: &str, date: GameDate) {
        let ids: Vec<_> = self
            .recruitments()
            .iter()
            .flat_map(|(&province, queue)| {
                queue
                    .iter()
                    .rev()
                    .filter(|o| o.country == tag && o.class == RegimentClass::RevolutionaryGuard)
                    .map(move |o| (province, o.id()))
            })
            .collect();
        for (province, id) in ids {
            self.cancel_unfinished_recruitment(tag, province, id, date);
        }
    }

    pub fn guard_quota(&self, tag: &str) -> Quota {
        let country = self.guard_country(tag);
        let rules = &self.military.guard_rules;
        let cap = if rules.emperor && country.eligible {
            Shares {
                max_ratio: rules.max_ratio,
                sum_fraction: country.fraction,
                special_unit_forcelimit: country.special_limit,
            }
            .cap(Money::from(
                self.country_land_force_limit(tag).unwrap_or_default(),
            ))
        } else {
            0
        };
        let serving = self
            .all_armies()
            .filter(|a| a.country == tag)
            .flat_map(|a| &a.regiments)
            .filter(|r| r.class == RegimentClass::RevolutionaryGuard)
            .count() as u64;
        let queued = self
            .recruitments()
            .values()
            .flatten()
            .filter(|o| o.country == tag && o.class == RegimentClass::RevolutionaryGuard)
            .count() as u64;
        Quota {
            cap,
            serving,
            queued,
        }
    }

    pub fn guard_kinds(&self, tag: &str) -> &[UnitKind] {
        let rules = &self.military.guard_rules;
        if rules.emperor && self.guard_country(tag).eligible {
            &rules.allowed
        } else {
            &[]
        }
    }

    pub(in crate::world) fn regiment_cost(
        &self,
        kind: UnitKind,
        class: RegimentClass,
    ) -> costs::RegimentCost {
        let rules = &self.military.guard_rules;
        costs::RegimentCost {
            class,
            base: self.military_rules.cost(kind),
            maintenance_rate: self.regiment_effects(class).maintenance,
            land_maintenance_factor: self.military_rules.land_maintenance_factor,
            guard: costs::GuardFactors {
                recruitment: rules.recruitment,
                maintenance: rules.maintenance,
                reinforcement: rules.reinforcement,
            },
        }
    }

    pub(in crate::world) fn strike_regiment(
        &self,
        tag: &str,
        unit: &Regiment,
        country_discipline: &mut Option<i64>,
    ) -> Combatant {
        let rules = &self.military.guard_rules;
        let scoped = self.guard_modifiers(tag);
        let balance = rules.high(self.army_professionalism(tag));
        let intrinsic = self.regiment_effects(unit.class);
        let mut dealt = rules
            .professional_dealt
            .map(|bonus| i64::try_from((Money::from(bonus) * balance).trunc()).unwrap());
        dealt[0] += intrinsic.fire;
        dealt[1] += intrinsic.shock;
        Combatant {
            class: unit.class,
            drill: unit.drill.progress(),
            country: DamageModifiers {
                dealt: phases(dealt),
                discipline: *country_discipline.get_or_insert_with(|| {
                    self.country_factor(tag, crate::ModifierKey::Discipline)
                }) - 1000
                    + intrinsic.discipline,
                received: phases([intrinsic.fire_received, intrinsic.shock_received]),
                morale_damage_received: intrinsic.morale_received,
            },
            guard: DamageModifiers {
                received: phases(std::array::from_fn(|i| {
                    rules.guard_received[i] + scoped.received[i]
                })),
                discipline: scoped.discipline,
                morale_damage_received: scoped.morale_received,
                ..Default::default()
            },
        }
    }

    pub(in crate::world) fn collect_professionalism_modifiers(
        &self,
        tag: &str,
        key: crate::ModifierKey,
        modifiers: &mut crate::ModifierAccumulator,
    ) {
        use crate::{ModifierEntry, ModifierKey::*, ModifierScope, ModifierSource, ModifierValue};
        let rules = &self.military.guard_rules;
        let (high, rate, range) = match key {
            MercenaryCost => (false, rules.mercenary_cost, rules.low_range),
            MercenaryManpower => (false, rules.mercenary_manpower, rules.low_range),
            SiegeAbility => (true, rules.professional_siege, rules.high_range),
            _ => return,
        };
        let Some(range) = range else { return };
        let balance = self.army_professionalism(tag);
        let scale = GuardRules::scaled(balance, range);
        let amount = Money::from(rate) * if high { scale } else { Money::ONE - scale };
        let rate = i64::try_from(amount.trunc()).unwrap();
        if rate != 0 {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::ArmyProfessionalism { high, balance },
                value: ModifierValue::Permille(rate),
            });
        }
    }

    pub fn army_professionalism(&self, tag: &str) -> Money {
        self.military
            .army_professionalism
            .get(tag)
            .copied()
            .unwrap_or_default()
            .balance()
    }

    /// 脚本增减与操练共用一个国家账本。返回该国的可用职业度是否改变。
    pub(crate) fn change_army_professionalism(&mut self, tag: &str, amount: Money) -> bool {
        if self.shadow_target.is_some() || tag == crate::REBEL_TAG || self.country(tag).is_none() {
            return false;
        }
        let old = self.army_professionalism(tag);
        let limit = self.military_rules.max_army_professionalism;
        let next = old + amount.clamp(-old, limit - old);
        if old == next {
            return false;
        }
        let entry = self
            .military
            .army_professionalism
            .entry(tag.to_owned())
            .or_default();
        entry.set_balance(next, limit);
        if entry.balance() == old {
            return false;
        }
        self.change_log
            .country(D::MILITARY | D::SCRIPT | D::MODIFIERS | D::MERCENARIES, tag);
        true
    }

    pub fn army_drill(&self, id: u32) -> ArmyDrill {
        self.military
            .armies
            .drilling
            .get(&id)
            .copied()
            .unwrap_or_default()
    }

    fn drill_access(&self, army: &Army) -> DrillAccess {
        let tag = army.country.as_str();
        DrillAccess {
            enabled: self.military.guard_rules.cradle,
            has_leader: self
                .army_general(army.id())
                .is_some_and(|g| g.country == tag),
            owned_and_controlled: self.province(army.province).is_some_and(|p| {
                p.owner.as_deref() == Some(tag) && p.controller.as_deref() == Some(tag)
            }),
            has_eligible_regiment: army.strength() > 0,
            stationary_and_available: army.movement.is_none()
                && army.battle_id().is_none()
                && !army.is_retreating()
                && !army.is_exiled()
                && !self.hostile_present(tag, army.province),
        }
    }

    pub fn quote_army_drill(
        &self,
        tag: &str,
        id: u32,
        enabled: bool,
        date: GameDate,
    ) -> Option<ArmyDrill> {
        let army = self.army_rows().get(&id).filter(|a| a.country == tag)?;
        let expected = self.army_drill(id);
        let mut next = expected;
        next.set(date, enabled, self.drill_access(army));
        (next.drilling() == enabled && next != expected).then_some(expected)
    }

    pub fn set_army_drill(
        &mut self,
        tag: &str,
        id: u32,
        enabled: bool,
        expected: ArmyDrill,
        date: GameDate,
    ) -> Result<(), crate::LeaderError> {
        if self.quote_army_drill(tag, id, enabled, date) != Some(expected) {
            return Err(crate::LeaderError::Unavailable);
        }
        if enabled {
            let mut state = expected;
            state.set(date, true, self.drill_access(&self.army_rows()[&id]));
            self.military.armies.drilling.insert(id, state);
            let cap = self.drilling_morale(id, self.army_morale_milli(id));
            for r in &mut self.military.armies.get_mut(&id).unwrap().regiments {
                r.morale = r.effective_morale(cap).min(cap);
            }
        } else {
            self.stop_drilling(id)
        }
        self.change_log.army(D::MILITARY | D::TREASURY, id, tag);
        Ok(())
    }

    pub(in crate::world) fn drilling_morale(&self, id: u32, normal: u32) -> u32 {
        u32::try_from(
            self.army_drill(id)
                .morale_cap(Money::from(normal), self.military.guard_rules.morale_factor)
                .floor(),
        )
        .unwrap_or(normal)
    }

    pub(in crate::world) fn stop_drilling(&mut self, id: u32) {
        if self.military.armies.drilling.remove(&id).is_some() {
            let army = &self.military.armies[&id];
            self.change_log
                .army(D::MILITARY | D::TREASURY, id, &army.country);
        }
    }

    pub fn army_march_speed(&self, army: &Army) -> Money {
        self.army_march_speed_with_factor(
            army,
            self.country_factor(&army.country, crate::ModifierKey::MovementSpeed),
        )
    }

    pub(in crate::world) fn army_march_speed_with_factor(&self, army: &Army, factor: i64) -> Money {
        army.march_speed(&self.military_rules)
            * Money::new(
                (factor + self.leader_rate(army.general, "movement_speed")).max(1),
                3,
            )
            * drill::movement_factor(
                army.regiments.iter().map(|r| r.drill.progress()),
                self.military.guard_rules.movement,
            )
    }

    pub fn settle_army_drill(&mut self, date: GameDate) {
        if date.day() != 1 {
            return;
        }
        let rules = self.military.guard_rules.clone();
        if !rules.cradle
            && self.military.army_professionalism.is_empty()
            && self.military.armies.drilling.is_empty()
        {
            return;
        }
        let mut counts = BTreeMap::<String, u64>::new();
        for id in self
            .military
            .armies
            .drilling
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            let army = &self.army_rows()[&id];
            let mut state = self.army_drill(id);
            state.set(date, true, self.drill_access(army));
            if !state.drilling() {
                self.stop_drilling(id);
            } else {
                *counts.entry(army.country.clone()).or_default() +=
                    army.regiments.iter().filter(|r| r.strength > 0).count() as u64;
            }
        }
        let mut rates = BTreeMap::new();
        // 只处理有操练命令或尚有余量需要衰减的军队，避免每月分离所有军队页。
        let mut affected = self
            .all_armies()
            .filter(|a| {
                a.country != crate::REBEL_TAG
                    && (counts.contains_key(&a.country)
                        || a.regiments.iter().any(|r| r.capture_drill() != (0, 0)))
            })
            .map(|a| a.country.clone())
            .collect::<BTreeSet<_>>();
        affected.extend(
            self.military
                .army_professionalism
                .iter()
                .filter(|(_, p)| p.capture().slackening)
                .map(|(tag, _)| tag.clone()),
        );
        if affected.is_empty() {
            return;
        }
        for tag in affected {
            let limit = self.country_land_force_limit(&tag).unwrap_or_default();
            let scoped = self.guard_modifiers(&tag);
            let annual = self.country_flat(&tag, crate::ModifierKey::YearlyArmyProfessionalism)
                * Money::from(1_000_000);
            let balance = self
                .military
                .army_professionalism
                .entry(tag.clone())
                .or_default();
            let decay_permille = i32::try_from(
                (rules.high(balance.balance()) * Money::from(rules.professional_decay)).trunc(),
            )
            .unwrap();
            if balance.settle_with_recruitment(
                date,
                counts.get(&tag).copied().unwrap_or_default(),
                limit,
                rules.annual_ppm,
                annual,
            ) {
                balance.set_balance(
                    balance.balance(),
                    self.military_rules.max_army_professionalism,
                );
                self.change_log
                    .country(D::MILITARY | D::MODIFIERS | D::MERCENARIES, &tag);
                rates.insert(
                    tag,
                    DrillRates {
                        yearly_gain: MilliPoints(rules.yearly_gain),
                        yearly_decay: MilliPoints(rules.yearly_decay),
                        common: DrillModifiers {
                            gain_permille: 0,
                            decay_permille,
                        },
                        guard: DrillModifiers {
                            gain_permille: rules.guard_gain + scoped.gain,
                            decay_permille: rules.guard_decay + scoped.decay,
                        },
                    },
                );
            }
        }
        self.stop_exhausted_recruitment();
        if rates.is_empty() {
            return;
        }
        let decay: BTreeMap<_, _> = self
            .generals()
            .keys()
            .map(|&id| {
                (
                    id,
                    self.leader_rate(Some(id), "drill_decay_modifier") as i32,
                )
            })
            .collect();
        let drilling = self.military.armies.drilling.clone();
        for army in self
            .military
            .armies
            .values_mut()
            .chain(self.naval.cargo.values_mut().flat_map(|a| a.values_mut()))
        {
            if let Some(&mut_rate) = rates.get(&army.country) {
                let mut rate = mut_rate;
                rate.common.decay_permille += army
                    .general
                    .and_then(|id| decay.get(&id))
                    .copied()
                    .unwrap_or_default();
                let training = drilling.contains_key(&army.id());
                for r in &mut army.regiments {
                    let mut individual = rate;
                    if let Some(own) = rules.unit_effects.regiments.get(&r.class) {
                        individual.common.gain_permille += own.drill_gain as i32;
                        individual.common.decay_permille = individual
                            .common
                            .decay_permille
                            .saturating_add(own.drill_decay as i32);
                    }
                    r.drill
                        .settle(individual, r.class, training && r.strength > 0)
                }
                self.change_log.army(D::MILITARY, army.id(), &army.country);
            }
        }
    }
}

/// 交给版本迁移层的附加数据。军号跨陆地与货舱唯一，订单按预留军号匹配。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuardSave {
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    pub orders: BTreeMap<u32, RegimentClass>,
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    pub regiments: BTreeMap<u32, Vec<RegimentSave>>,
    pub drilling: BTreeMap<u32, ArmyDrill>,
    pub professionalism: BTreeMap<String, ProfessionalismSave>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegimentSave {
    pub class: RegimentClass,
    pub drill_milli: i32,
    pub remainder: i64,
}

impl World {
    pub fn capture_guard(&self) -> GuardSave {
        GuardSave {
            orders: self
                .recruitments()
                .values()
                .flatten()
                .map(|o| (o.id(), o.class))
                .collect(),
            regiments: self
                .all_armies()
                .map(|a| {
                    (
                        a.id(),
                        a.regiments
                            .iter()
                            .map(|r| {
                                let (drill_milli, remainder) = r.capture_drill();
                                RegimentSave {
                                    class: r.class,
                                    drill_milli,
                                    remainder,
                                }
                            })
                            .collect(),
                    )
                })
                .collect(),
            drilling: (*self.military.armies.drilling).clone(),
            professionalism: self
                .military
                .army_professionalism
                .iter()
                .map(|(tag, b)| (tag.clone(), b.capture()))
                .collect(),
        }
    }

    pub fn restore_guard(&mut self, mut saved: GuardSave, date: GameDate) -> Result<(), SaveError> {
        let mut candidate = self.clone();
        if !self.military.guard_rules.emperor
            && (saved
                .orders
                .values()
                .any(|class| *class == RegimentClass::RevolutionaryGuard)
                || saved
                    .regiments
                    .values()
                    .flatten()
                    .any(|row| row.class == RegimentClass::RevolutionaryGuard))
        {
            return Err(SaveError::InvalidDomain("game.revolutionary_guard".into()));
        }
        for (tag, balance) in &saved.professionalism {
            let value = Money::new(i64::from(balance.ppm), 6);
            let cap = self.military_rules.max_army_professionalism;
            if self.country(tag).is_none()
                || tag == crate::REBEL_TAG
                || (balance.slackening
                    && self
                        .military
                        .guard_rules
                        .recruitment_rules
                        .slacken
                        .is_none())
                || value > cap
                || (value == cap && !balance.remainder.is_zero())
                || balance
                    .last_month
                    .is_some_and(|m| m > (date.year(), date.month()))
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        candidate.military.army_professionalism = saved
            .professionalism
            .into_iter()
            .map(|(tag, b)| {
                Professionalism::restore(b)
                    .map(|v| (tag, v))
                    .ok_or(SaveError::InvalidMilitary)
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?
            .into();
        for (&id, &state) in &saved.drilling {
            let army = self
                .army_rows()
                .get(&id)
                .ok_or(SaveError::InvalidMilitary)?;
            let mut valid = ArmyDrill::default();
            valid.set(date, true, self.drill_access(army));
            if !valid.drilling() || !state.drilling() {
                return Err(SaveError::InvalidMilitary);
            }
        }
        candidate.military.armies.drilling = saved.drilling.into();
        for army in candidate.military.armies.values_mut().chain(
            candidate
                .naval
                .cargo
                .values_mut()
                .flat_map(|a| a.values_mut()),
        ) {
            let rows = saved
                .regiments
                .remove(&army.id())
                .ok_or(SaveError::InvalidMilitary)?;
            if rows.len() != army.regiments.len() {
                return Err(SaveError::InvalidMilitary);
            }
            for (regiment, row) in army.regiments.iter_mut().zip(rows) {
                if row.class.is_special_construction()
                    && (!self.special_regiment_enabled(row.class)
                        || !row.class.accepts(regiment.kind))
                {
                    return Err(SaveError::InvalidMilitary);
                }
                regiment.class = row.class;
                regiment.restore_drill((row.drill_milli, row.remainder))?;
            }
        }
        for order in candidate.military.recruitments.values_mut().flatten() {
            order.class = saved
                .orders
                .remove(&order.id())
                .ok_or(SaveError::InvalidMilitary)?;
            let expected =
                (order.class == RegimentClass::Marine).then_some(crate::REGIMENT_STRENGTH);
            if order.class.is_levy()
                || order.paid_sailors != expected
                || (expected.is_some() && order.paid_manpower != 0)
            {
                return Err(SaveError::InvalidMilitary);
            }
            if order.class.is_special_construction()
                && (!self.special_regiment_enabled(order.class) || !order.class.accepts(order.kind))
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        if !saved.orders.is_empty() || !saved.regiments.is_empty() {
            return Err(SaveError::InvalidMilitary);
        }
        *self = candidate;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/guard/f42_service.rs"]
mod f42_service;
