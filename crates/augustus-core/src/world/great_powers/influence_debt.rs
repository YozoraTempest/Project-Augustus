// SPDX-License-Identifier: GPL-3.0-only

//! 财务行动在调用方的候选世界上结算。定向意见、信任和脚本钩子由外交事务消费。

use crate::{
    DiplomatTask, DirtyDomains as D, GameDate, Loan, MonarchPowerKind as Power, Money, World,
    revolution_types::CountryInstance,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionError {
    Unavailable,
    InvalidCountry,
    NotGreatPower,
    GreatPowerTarget,
    NoDiplomat,
    DateOutOfRange,
    StaleQuote,
    NoDebt,
    InsufficientFunds,
    InvalidTerms,
    AlreadyInfluencing,
    NoAlliance,
    IneligibleDemand,
    UnknownWar,
    WrongLeader,
    NotWeaker,
    ParticipationConflict,
    Truce,
}

/// 报价和提交都从当前世界解析双方实例和外交官槽。日期由结算方传入。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Mission {
    pub actor: CountryInstance,
    pub target: CountryInstance,
    pub date: GameDate,
    pub slot: usize,
    pub returns_on: GameDate,
}

impl World {
    pub(super) fn diplomatic_instance(&self, tag: &str) -> Result<CountryInstance, ActionError> {
        if !self.owned_land.contains_key(tag) {
            return Err(ActionError::InvalidCountry);
        }
        Ok(self.country_instance(tag))
    }

    pub(super) fn power_mission(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<Mission, ActionError> {
        if self.shadow_target.is_some() || !self.great_powers_enabled() {
            return Err(ActionError::Unavailable);
        }
        if actor == target {
            return Err(ActionError::InvalidCountry);
        }
        if self.is_great_power(actor) != Some(true) || self.diplomacy().subject(actor).is_some() {
            return Err(ActionError::NotGreatPower);
        }
        Ok(Mission {
            actor: self.diplomatic_instance(actor)?,
            target: self.diplomatic_instance(target)?,
            date,
            slot: self
                .diplomacy()
                .diplomat_pool(actor)
                .available_slot(date, self.diplomat_capacity(actor))
                .ok_or(ActionError::NoDiplomat)?,
            returns_on: self
                .diplomat_return_date(actor, target, date)
                .ok_or(ActionError::DateOutOfRange)?,
        })
    }

    fn aid_mission(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<Mission, ActionError> {
        let mission = self.power_mission(actor, target, date)?;
        if self.is_great_power(target) == Some(true) {
            return Err(ActionError::GreatPowerTarget);
        }
        if self.at_war(actor, target) {
            return Err(ActionError::Unavailable);
        }
        Ok(mission)
    }

    pub(super) fn dispatch_power_diplomat(&mut self, mission: &Mission) {
        let tag = &mission.actor.tag;
        self.diplomacy
            .diplomats
            .entry(tag.clone())
            .or_default()
            .assign(
                mission.slot,
                DiplomatTask::Returning {
                    arrives_on: mission.returns_on,
                },
            );
        self.change_log.country(D::DIPLOMACY, tag);
    }

    fn pay_aid(&mut self, mission: &Mission, total: Money) {
        self.dispatch_power_diplomat(mission);
        let tag = &mission.actor.tag;
        self.countries.get_mut(tag).unwrap().finances.spend(total);
        self.change_log.country(D::DIPLOMACY | D::TREASURY, tag);
        self.change_log
            .country(D::DIPLOMACY | D::TREASURY, &mission.target.tag);
    }
}

/// 对发起国的定向关系变动，观察国为受益国。
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationGain {
    pub opinion: i32,
    pub trust: i32,
}

/// 贷款月息已由财政域扣除。调用方每次重取本次提前清偿尚欠的利息，避免重复计息。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebtTerms {
    pub unpaid_interest: Money,
    pub trust: i32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DebtQuote {
    pub mission: Mission,
    next_loan_id: u32,
    pub loans: Vec<Loan>,
    pub principal: Money,
    pub interest: Money,
    pub total: Money,
    pub gain: RelationGain,
}

impl World {
    pub fn quote_take_on_debt(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
        terms: DebtTerms,
    ) -> Result<DebtQuote, ActionError> {
        let mission = self.aid_mission(actor, target, date)?;
        let finances = &self.countries[target].finances;
        if finances.loans().is_empty() {
            return Err(ActionError::NoDebt);
        }
        let standard = self
            .country_loan_size(target)
            .ok_or(ActionError::InvalidCountry)?;
        if terms.unpaid_interest < Money::ZERO || standard <= Money::ZERO {
            return Err(ActionError::InvalidTerms);
        }
        let principal: Money = finances.loans().iter().map(|l| l.principal).sum();
        let total = principal
            .checked_add(terms.unpaid_interest)
            .ok_or(ActionError::InvalidTerms)?;
        if self.countries[actor].finances.treasury() < total {
            return Err(ActionError::InsufficientFunds);
        }
        let units = (principal / standard)
            .round()
            .clamp(Money::ONE, Money::from(20));
        Ok(DebtQuote {
            mission,
            next_loan_id: finances.next_loan_id,
            loans: finances.loans().to_vec(),
            principal,
            interest: terms.unpaid_interest,
            total,
            gain: RelationGain {
                opinion: i32::try_from(units).unwrap() * 10,
                trust: terms.trust,
            },
        })
    }

    /// next_loan_id 还可拦住借后又还、明细恢复原样的情况。到期续借由 due_on 变化识别。
    pub fn take_on_debt(
        &mut self,
        quote: &DebtQuote,
        date: GameDate,
        terms: DebtTerms,
    ) -> Result<DebtQuote, ActionError> {
        let actor = &quote.mission.actor.tag;
        let target = &quote.mission.target.tag;
        let current = self.quote_take_on_debt(actor, target, date, terms)?;
        if &current != quote {
            return Err(ActionError::StaleQuote);
        }
        self.pay_aid(&current.mission, current.total);
        // 直接替债务人支付债权人，受益国现金不变，整本贷款（含到期条目）核销。
        self.countries
            .get_mut(target)
            .unwrap()
            .finances
            .loans
            .clear();
        Ok(current)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfluenceRules {
    pub minimum_monthly_cost: Money,
    pub cost_months: u32,
    pub duration_months: u32,
    pub gain: RelationGain,
    pub monthly_bonus: u32,
}

impl Default for InfluenceRules {
    fn default() -> Self {
        Self {
            minimum_monthly_cost: Money::from(5),
            cost_months: 12,
            duration_months: 120,
            gain: RelationGain {
                opinion: 25,
                trust: 5,
            },
            monthly_bonus: 1,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct InfluenceQuote {
    pub mission: Mission,
    pub price: Money,
    pub power: Power,
    pub expires_on: GameDate,
    pub rules: InfluenceRules,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Influences {
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub(super) trust: BTreeMap<(CountryInstance, CountryInstance), i32>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub(in crate::world) forced_break: BTreeMap<(CountryInstance, CountryInstance), GameDate>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    active: BTreeMap<(CountryInstance, CountryInstance), InfluenceQuote>,
    last_month: Option<(i16, u8)>,
}

impl Influences {
    pub fn quote_influence_nation(
        &self,
        world: &World,
        actor: &str,
        target: &str,
        date: GameDate,
        rules: InfluenceRules,
    ) -> Result<InfluenceQuote, ActionError> {
        let mission = world.aid_mission(actor, target, date)?;
        if self
            .active
            .get(&(mission.actor.clone(), mission.target.clone()))
            .is_some_and(|e| date < e.expires_on)
        {
            return Err(ActionError::AlreadyInfluencing);
        }
        if rules.minimum_monthly_cost < Money::ZERO
            || rules.cost_months == 0
            || rules.duration_months == 0
        {
            return Err(ActionError::InvalidTerms);
        }
        let income = world
            .projected_monthly_income(target)
            .ok_or(ActionError::InvalidCountry)?;
        let price = income
            .max(rules.minimum_monthly_cost)
            .checked_mul(Money::from(rules.cost_months))
            .ok_or(ActionError::InvalidTerms)?;
        if world.countries[actor].finances.treasury() < price {
            return Err(ActionError::InsufficientFunds);
        }
        // 按常规月净增量锁定最弱项，相等时依次取行政、外交、军事。
        let flow = world
            .monthly_monarch_power(target)
            .ok_or(ActionError::InvalidCountry)?;
        let power = [Power::Adm, Power::Dip, Power::Mil]
            .into_iter()
            .zip(flow)
            .min_by_key(|(_, value)| *value)
            .unwrap()
            .0;
        Ok(InfluenceQuote {
            mission,
            rules,
            power,
            price,
            expires_on: date
                .checked_add_months(rules.duration_months)
                .ok_or(ActionError::DateOutOfRange)?,
        })
    }

    pub fn influence_nation(
        &mut self,
        world: &mut World,
        quote: &InfluenceQuote,
        date: GameDate,
        rules: InfluenceRules,
    ) -> Result<(), ActionError> {
        let m = &quote.mission;
        let current =
            self.quote_influence_nation(world, &m.actor.tag, &m.target.tag, date, rules)?;
        if &current != quote {
            return Err(ActionError::StaleQuote);
        }
        world.pay_aid(&current.mission, current.price);
        self.active
            .insert((m.actor.clone(), m.target.clone()), current);
        Ok(())
    }

    /// 结算上月的有效影响。每月首次调用才发点，结束月份在到期前覆盖的上月仍有收益。
    pub fn settle_month(&mut self, world: &mut World, date: GameDate) {
        let month = (date.year(), date.month());
        if self.last_month.is_some_and(|previous| previous >= month) {
            return;
        }
        self.last_month = Some(month);
        self.forced_break.retain(|(actor, target), until| {
            date < *until
                && world.revolution_instance(&actor.tag) == *actor
                && world.revolution_instance(&target.tag) == *target
        });
        self.active.retain(|(actor, target), effect| {
            if world.diplomatic_instance(&target.tag).as_ref() != Ok(target)
                || world.diplomatic_instance(&actor.tag).as_ref() != Ok(actor)
            {
                return false;
            }
            if month > (effect.mission.date.year(), effect.mission.date.month())
                && month <= (effect.expires_on.year(), effect.expires_on.month())
            {
                world
                    .countries
                    .get_mut(&target.tag)
                    .unwrap()
                    .monarch_power
                    .gain(effect.power, effect.rules.monthly_bonus);
                world.change_log.country(D::MONARCH_PWR, &target.tag);
            }
            date < effect.expires_on
        });
    }
}

impl Influences {
    pub(super) fn migrate(&mut self, m: &crate::identity::Move) {
        fn pairs<T>(
            map: &mut BTreeMap<(CountryInstance, CountryInstance), T>,
            m: &crate::identity::Move,
        ) {
            *map = std::mem::take(map)
                .into_iter()
                .map(|((mut a, mut b), v)| {
                    m.instance(&mut a);
                    m.instance(&mut b);
                    ((a, b), v)
                })
                .collect()
        }
        pairs(&mut self.trust, m);
        pairs(&mut self.forced_break, m);
        pairs(&mut self.active, m);
        for q in self.active.values_mut() {
            m.instance(&mut q.mission.actor);
            m.instance(&mut q.mission.target)
        }
    }
}

#[cfg(test)]
pub(super) mod examples {
    use super::*;
    use crate::{
        Country, Development, Province, ProvinceKind, revolution_types::GreatPowerRules,
        world::trade::test_fixtures::military_rules,
    };

    pub fn date() -> GameDate {
        GameDate::new(1700, 1, 1).unwrap()
    }

    pub fn world() -> World {
        let tags = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF", "GGG"];
        let land = tags
            .into_iter()
            .enumerate()
            .map(|(i, tag)| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(tag.into());
                p.controller = p.owner.clone();
                p.development = Development {
                    tax: Some(10 - i as u32),
                    production: Some(1),
                    manpower: Some(1),
                };
                (1 + i as u32, p)
            })
            .collect();
        let mut w = World::new(
            tags.map(Country::new),
            land,
            1..=7,
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_great_powers(
            GreatPowerRules {
                seats: 4,
                ..Default::default()
            },
            vec![],
            date(),
        );
        w.country_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(200));
        w
    }
}

#[cfg(test)]
mod f43_debt {
    use super::{examples::*, *};

    #[test]
    fn changed_loans_invalidate_the_offer_before_either_ledger_is_charged() {
        let mut w = world();
        w.take_loan("EEE", date()).unwrap();
        let terms = DebtTerms {
            unpaid_interest: Money::new(25, 1),
            trust: 3,
        };
        let quote = w.quote_take_on_debt("AAA", "EEE", date(), terms).unwrap();
        let extra = w.take_loan("EEE", date()).unwrap();
        assert_eq!(
            w.take_on_debt(&quote, date(), terms),
            Err(ActionError::StaleQuote)
        );
        assert_eq!(w.country("EEE").unwrap().finances.loans().len(), 2);
        let both = w.quote_take_on_debt("AAA", "EEE", date(), terms).unwrap();
        w.repay_loan("EEE", extra).unwrap();
        for stale in [&both, &quote] {
            assert_eq!(
                w.take_on_debt(stale, date(), terms),
                Err(ActionError::StaleQuote)
            );
        }
        assert_eq!(
            w.country("AAA").unwrap().finances.treasury(),
            Money::from(200)
        );
        let current = w.quote_take_on_debt("AAA", "EEE", date(), terms).unwrap();
        let paid = w.take_on_debt(&current, date(), terms).unwrap();
        assert_eq!(
            paid.gain,
            RelationGain {
                opinion: 10,
                trust: 3
            }
        );
        assert_eq!(
            w.country("AAA").unwrap().finances.treasury(),
            Money::new(1875, 1)
        );
        let debtor = &w.country("EEE").unwrap().finances;
        assert_eq!(debtor.treasury(), Money::from(10));
        assert!(debtor.loans().is_empty());
    }

    #[test]
    fn influence_locks_the_weakest_income_and_pays_the_recipient_once_per_month() {
        let mut w = world();
        let mut ledger = Influences::default();
        let rules = InfluenceRules {
            duration_months: 2,
            ..Default::default()
        };
        let quote = ledger
            .quote_influence_nation(&w, "AAA", "EEE", date(), rules)
            .unwrap();
        assert_eq!(quote.price, Money::from(60));
        assert_eq!(quote.power, Power::Adm);
        let higher = InfluenceRules {
            minimum_monthly_cost: Money::from(6),
            ..rules
        };
        assert_eq!(
            ledger.influence_nation(&mut w, &quote, date(), higher),
            Err(ActionError::StaleQuote)
        );
        ledger
            .influence_nation(&mut w, &quote, date(), rules)
            .unwrap();
        assert_eq!(
            ledger.influence_nation(&mut w, &quote, date(), rules),
            Err(ActionError::AlreadyInfluencing)
        );
        for month in [1, 1, 2, 3] {
            ledger.settle_month(&mut w, date().checked_add_months(month).unwrap());
        }
        assert_eq!(
            w.country("AAA").unwrap().finances.treasury(),
            Money::from(140)
        );
        assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 0);
        assert_eq!(w.country("EEE").unwrap().monarch_power.adm, 2);
        assert!(
            ledger
                .quote_influence_nation(
                    &w,
                    "AAA",
                    "EEE",
                    date().checked_add_months(3).unwrap(),
                    rules
                )
                .is_ok()
        );
    }
}
