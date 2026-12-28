// SPDX-License-Identifier: GPL-3.0-only

//! 卫队与普通团共用兵种、型号与战斗公式。以下输入只在军事域结算时派生。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub mod ai;
pub mod costs;
pub mod drill;
pub mod orders;
pub mod quota;
pub(crate) mod strikes;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegimentClass {
    #[default]
    Regular,
    RevolutionaryGuard,
}

impl RegimentClass {
    /// 已由规则层分离的卫队专属来源，不能并入国家通用修正。
    fn guard_only<T: Default>(self, value: T) -> T {
        match self {
            Self::Regular => T::default(),
            Self::RevolutionaryGuard => value,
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
            Self::RevolutionaryGuard => "revolutionary_guard",
        }
    }
}

pub type RaisedHook = fn(&mut World, u32, &Recruitment, GameDate) -> bool;

#[derive(Debug, Clone, Default, Serialize)]
pub struct GuardRules {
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
            land_maintenance_factor: self.military_rules.land_maintenance_factor,
            guard: costs::GuardFactors {
                recruitment: rules.recruitment,
                maintenance: rules.maintenance,
                reinforcement: rules.reinforcement,
            },
        }
    }

    pub(in crate::world) fn strike_regiment(&self, tag: &str, unit: &Regiment) -> Combatant {
        let rules = &self.military.guard_rules;
        let scoped = self.guard_modifiers(tag);
        let balance = self.army_professionalism(tag);
        let dealt = rules
            .professional_dealt
            .map(|bonus| i64::try_from((Money::from(bonus) * balance).trunc()).unwrap());
        Combatant {
            class: unit.class,
            drill: unit.drill.progress(),
            country: DamageModifiers {
                dealt: phases(dealt),
                discipline: self.country_factor(tag, crate::ModifierKey::Discipline) - 1000,
                ..Default::default()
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

    pub fn army_professionalism(&self, tag: &str) -> Money {
        self.military
            .army_professionalism
            .get(tag)
            .copied()
            .unwrap_or_default()
            .balance()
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
        army.march_speed(&self.military_rules)
            * Money::new(
                (self.country_factor(&army.country, crate::ModifierKey::MovementSpeed)
                    + self.leader_rate(army.general, "movement_speed"))
                .max(1),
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
        let affected = self
            .all_armies()
            .filter(|a| {
                a.country != crate::REBEL_TAG
                    && (counts.contains_key(&a.country)
                        || a.regiments.iter().any(|r| r.capture_drill() != (0, 0)))
            })
            .map(|a| a.country.clone())
            .collect::<BTreeSet<_>>();
        if affected.is_empty() {
            return;
        }
        for tag in affected {
            let limit = self.country_land_force_limit(&tag).unwrap_or_default();
            let scoped = self.guard_modifiers(&tag);
            let balance = self
                .military
                .army_professionalism
                .entry(tag.clone())
                .or_default();
            let decay_permille =
                i32::try_from((balance.balance() * Money::from(rules.professional_decay)).trunc())
                    .unwrap();
            if balance.settle_month(
                date,
                counts.get(&tag).copied().unwrap_or_default(),
                limit,
                rules.annual_ppm,
            ) {
                self.change_log.country(D::MILITARY, &tag);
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
                    r.drill.settle(rate, r.class, training && r.strength > 0)
                }
                self.change_log.army(D::MILITARY, army.id(), &army.country);
            }
        }
    }
}

/// 交给版本迁移层的附加数据。军号跨陆地与货舱唯一，订单按预留军号匹配。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuardSave {
    pub orders: BTreeMap<u32, RegimentClass>,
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
                .any(|class| *class != RegimentClass::Regular)
                || saved
                    .regiments
                    .values()
                    .flatten()
                    .any(|row| row.class != RegimentClass::Regular))
        {
            return Err(SaveError::InvalidDomain("game.revolutionary_guard".into()));
        }
        for (tag, balance) in &saved.professionalism {
            if self.country(tag).is_none()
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
                regiment.class = row.class;
                regiment.restore_drill((row.drill_milli, row.remainder))?;
            }
        }
        for order in candidate.military.recruitments.values_mut().flatten() {
            order.class = saved
                .orders
                .remove(&order.id())
                .ok_or(SaveError::InvalidMilitary)?;
        }
        if !saved.orders.is_empty() || !saved.regiments.is_empty() {
            return Err(SaveError::InvalidMilitary);
        }
        *self = candidate;
        Ok(())
    }
}

#[cfg(test)]
mod f42_service {
    use super::*;
    use crate::{Country, Province, ProvinceKind, RecruitmentError, UnitKind::Infantry};
    mod fixtures {
        #![allow(dead_code)]
        use crate as augustus_core;
        include!("../../../../tests/common/mod.rs");
    }
    const TAG: &str = "AAA";
    fn day(n: u8) -> GameDate {
        GameDate::new(1500, 1, n).unwrap()
    }
    fn world() -> World {
        let mut country = Country::new(TAG);
        country.finances.refund(Money::from(500));
        let mut other = Country::new("BBB");
        other.finances.refund(Money::from(500));
        let provinces = (1..=3)
            .map(|id| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(if id == 3 { "BBB" } else { TAG }.into());
                p.controller = p.owner.clone();
                p.development = crate::Development {
                    tax: Some(12),
                    production: Some(1),
                    manpower: Some(1),
                };
                (id, p)
            })
            .collect();
        let mut rules = fixtures::military_rules();
        rules.manpower.base_capacity = 10_000;
        rules.base_land_forcelimit = Money::from(2);
        rules.infantry_cost = Money::from(12);
        rules.land_maintenance_factor = Money::new(25, 2);
        rules.extra_land_reinforce_cost = Money::from(2);
        rules.monthly_reinforce = Money::new(1, 1);
        rules.land_forcelimit_extra_cost_factor = Money::TWO;
        let mut w = World::new(
            [country, other],
            provinces,
            1..=3,
            [],
            rules,
            [crate::LandConnection {
                from: 1,
                to: 2,
                distance: 120,
            }],
        )
        .unwrap();
        *w.guard_rules_mut() = GuardRules {
            emperor: true,
            cradle: true,
            allowed: vec![Infantry],
            max_ratio: Money::ONE,
            initial_strength: 1000,
            recruitment: Money::TWO,
            maintenance: Money::from(3),
            reinforcement: Money::from(4),
            yearly_gain: 10_000,
            yearly_decay: 1000,
            morale_factor: Money::new(5, 1),
            movement: Money::new(2, 1),
            annual_ppm: 10_000,
            guard_gain: 1000,
            guard_decay: -500,
            guard_received: [-100, -100],
            drill_budget: Money::new(5, 1),
            ..Default::default()
        };
        w.reconcile_guard_country(
            TAG,
            GuardCountry {
                eligible: true,
                fraction: Money::new(5, 1),
                ..Default::default()
            },
            day(1),
        );
        w
    }
    fn recruit(w: &mut World) {
        let q = w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap();
        w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
        w.complete_recruitments(day(2), None);
    }
    fn train(w: &mut World) {
        assert!(w.quote_army_drill(TAG, 1, true, day(2)).is_none());
        w.create_general(TAG, 0);
        w.assign_general(TAG, 1, Some(1)).unwrap();
        let expected = w.quote_army_drill(TAG, 1, true, day(2)).unwrap();
        w.set_army_drill(TAG, 1, true, expected, day(2)).unwrap();
        for month in 1..=12 {
            let date = GameDate::new(1501, month, 1).unwrap();
            w.settle_army_drill(date);
            w.settle_army_drill(date);
        }
    }

    #[test]
    fn military_competing_orders_and_failed_raised_hook_preserve_the_reservation() {
        let mut w = world();
        let a = w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap();
        let b = w.quote_guard_recruitment(TAG, 2, Infantry, day(1)).unwrap();
        assert_eq!(a.cost, Money::from(24));
        w.start_quoted_regiment(TAG, &a, day(1)).unwrap();
        assert_eq!(
            w.start_quoted_regiment(TAG, &b, day(1)),
            Err(RecruitmentError::GuardFull)
        );
        w.guard_rules_mut().raised = Some(|candidate, _, order, _| {
            assert_eq!(candidate.guard_quota(&order.country).serving, 1);
            candidate.disband_army(TAG, 1).unwrap();
            false
        });
        w.complete_recruitments(day(2), None);
        assert_eq!(
            w.guard_quota(TAG),
            Quota {
                cap: 1,
                queued: 1,
                serving: 0
            }
        );
        assert!(w.army_rows().is_empty());
        w.guard_rules_mut().raised = None;
        w.complete_recruitments(day(3), None);
        assert_eq!(
            w.guard_quota(TAG),
            Quota {
                cap: 1,
                queued: 0,
                serving: 1
            }
        );
    }

    #[test]
    fn military_paid_refunds_follow_final_eligibility_and_control() {
        let mut w = world();
        let mut country = w.guard_country(TAG);
        country.manpower = Money::new(-2, 1);
        w.reconcile_guard_country(TAG, country.clone(), day(1));
        let q = w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap();
        assert_eq!(q.manpower, 800);
        w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
        country.fraction = Money::ZERO;
        country.manpower = Money::ZERO;
        w.guard_rules_mut().recruitment = Money::from(5);
        w.reconcile_guard_country(TAG, country.clone(), day(1));
        assert_eq!(w.guard_quota(TAG).queued, 1);
        let mut lost = w.clone();
        country.eligible = false;
        lost.reconcile_guard_country(TAG, country, day(1));
        let mut occupied = w.clone();
        occupied.set_province_controller(1, "BBB");
        occupied.cancel_uncontrolled_recruitment(1, "BBB", day(1));
        w.cancel_recruitment(TAG, 1, 1, day(1)).unwrap();
        for state in [w, lost, occupied] {
            assert_eq!(state.guard_quota(TAG).queued, 0);
            assert_eq!(state.country_manpower(TAG).unwrap().available, 10_000);
            assert_eq!(
                state.country(TAG).unwrap().finances.treasury(),
                Money::from(500)
            );
        }
    }

    #[test]
    fn military_organization_and_transport_stop_training_without_losing_drill() {
        let mut w = world();
        recruit(&mut w);
        w.start_recruitment(TAG, 1, Infantry, day(2)).unwrap();
        w.complete_recruitments(day(3), None);
        train(&mut w);
        let rows = &w.army_rows()[&1].regiments;
        assert_eq!(
            (rows[0].drill_milli(), rows[1].drill_milli()),
            (20_000, 10_000)
        );
        assert_eq!(w.army_professionalism(TAG), Money::new(1, 2));
        assert_eq!(w.army_march_speed(&w.army_rows()[&1]), Money::new(103, 2));
        let mut moving = w.clone();
        moving.move_army(TAG, 1, 2, day(4)).unwrap();
        assert!(!moving.army_drill(1).drilling());
        let mut detached = w.clone();
        detached.assign_general(TAG, 1, None).unwrap();
        assert!(!detached.army_drill(1).drilling());
        let split = w.split_army(TAG, 1, 1).unwrap();
        assert!(!w.army_drill(1).drilling());
        w.merge_armies(TAG, 1, &[split]).unwrap();
        let (_, right, _) = w.reorganize_army(TAG, 1, 0, &[1]).unwrap();
        assert_eq!(w.army_rows()[&right].regiments[0].drill_milli(), 20_000);
        w.assign_general(TAG, 1, None).unwrap();
        w.assign_general(TAG, right, Some(1)).unwrap();
        w.set_army_drill(TAG, right, true, ArmyDrill::default(), day(4))
            .unwrap();
        let mut naval = crate::NavalRules::default();
        naval.ports.insert(1, 4);
        naval.ships.insert(
            "boat".into(),
            crate::ShipDefinition {
                id: "boat".into(),
                kind: crate::ShipKind::Transport,
                dip_tech: 0,
                cost: Money::ONE,
                days: 1,
                sailors: 1,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 1,
                cannons: 0,
                trade_power: Money::ZERO,
            },
        );
        w = w.with_naval_rules(naval);
        w.naval.fleets.insert(
            1,
            crate::Fleet {
                admiral: None,
                country: TAG.into(),
                province: 1,
                ships: BTreeMap::from([(1, "boat".into())]),
                mission: None,
                movement: None,
                condition: Default::default(),
                retreating: false,
            },
        );
        let upkeep = w.projected_army_maintenance(TAG, None, None);
        w.embark_army(TAG, 1, right).unwrap();
        assert!(!w.army_drill(right).drilling());
        assert_eq!(w.guard_quota(TAG).serving, 1);
        assert_eq!(w.projected_army_maintenance(TAG, None, None), upkeep);
        let saved = w.capture_guard();
        w.restore_guard(saved.clone(), GameDate::new(1502, 1, 1).unwrap())
            .unwrap();
        assert_eq!(w.capture_guard(), saved);
        w.land_army(TAG, 1, right, 1, day(5), None).unwrap();
        assert_eq!(w.army_rows()[&right].regiments[0].drill_milli(), 20_000);
        assert!(!w.army_drill(right).drilling());
    }

    #[test]
    fn economy_drilling_and_reinforcement_charge_different_tracks() {
        let mut w = world();
        recruit(&mut w);
        w.set_army_maintenance(TAG, 0).unwrap();
        assert_eq!(
            w.country_monthly_budget(TAG).unwrap().army_maintenance,
            Money::new(375, 3)
        );
        train(&mut w);
        assert_eq!(
            w.country_monthly_budget(TAG).unwrap().army_maintenance,
            Money::new(75, 2)
        );
        w.set_army_maintenance(TAG, 1000).unwrap();
        w.military.armies.get_mut(&1).unwrap().regiments[0].strength = 900;
        let before = w.country(TAG).unwrap().finances.treasury();
        let predicted = w.army_reinforcement(1, day(3)).unwrap();
        w.reinforce_armies();
        assert_eq!((predicted.men, predicted.cost), (100, Money::new(24, 1)));
        assert_eq!(
            before - w.country(TAG).unwrap().finances.treasury(),
            predicted.cost
        );
        assert_eq!(w.army_rows()[&1].regiments[0].drill_milli(), 18_000);
        assert_eq!(w.guard_quota(TAG).serving, 1);
    }

    #[test]
    fn combat_guard_changes_real_losses_only_on_receiving_side() {
        let mut w = world();
        recruit(&mut w);
        w.start_recruitment("BBB", 3, Infantry, day(1)).unwrap();
        w.complete_recruitments(day(2), None);
        w.military.armies.get_mut(&2).unwrap().province = 1;
        w.war_state.insert(crate::War::new(
            1,
            "BBB",
            TAG,
            day(2),
            crate::CasusBelli::NoCb,
        ));
        let mut ordinary = w.clone();
        ordinary.military.armies.get_mut(&1).unwrap().regiments[0].class = RegimentClass::Regular;
        for state in [&mut w, &mut ordinary] {
            state.engage_province(1, day(3), 2, None, None);
            state.resolve_battles(day(3), None);
        }
        assert!(w.army_rows()[&1].strength() > ordinary.army_rows()[&1].strength());
        assert_eq!(
            w.army_rows()[&1].regiments[0].morale,
            ordinary.army_rows()[&1].regiments[0].morale
        );
        assert!(w.army_rows()[&2].strength() < 1000);
        assert_eq!(
            w.army_rows()[&2].strength(),
            ordinary.army_rows()[&2].strength()
        );
    }

    #[test]
    fn f42_ai_reserves_all_queued_upkeep_and_falls_back_to_regular() {
        let mut w = world();
        assert!(
            w.ai_regiment(
                TAG,
                3,
                Infantry,
                day(1),
                || panic!("foreign province has no quote"),
                true
            )
            .is_none()
        );
        let mut budget = w.country_monthly_budget(TAG).unwrap();
        budget.tax = Money::from(5);
        assert_eq!(
            w.ai_regiment(TAG, 2, Infantry, day(1), || &budget, false)
                .unwrap()
                .class,
            RegimentClass::RevolutionaryGuard
        );
        w.start_recruitment(TAG, 1, Infantry, day(1)).unwrap();
        budget.tax = Money::new(8, 1);
        assert_eq!(
            w.ai_regiment(TAG, 2, Infantry, day(1), || &budget, false)
                .unwrap()
                .class,
            RegimentClass::Regular
        );
        budget.tax = Money::new(4, 1);
        assert!(
            w.ai_regiment(TAG, 2, Infantry, day(1), || &budget, false)
                .is_none()
        );
    }
}
