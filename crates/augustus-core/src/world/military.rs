// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Army, CountryMilitary, GameDate, MilitaryRules, MilitaryState, Money, ProvinceKind,
    REGIMENT_STRENGTH, Recruitment, RecruitmentError, RecruitmentQuote, Regiment, SaveError,
    UnitKind, UnitPips,
};

use crate::events::{EventKind, EventSink, emit};

use super::{
    World,
    revolution::guard::{RegimentClass, quota::Quota},
};

pub(super) fn free_army_numbers(used: BTreeSet<u32>) -> impl Iterator<Item = u32> {
    (1..=u32::MAX).filter(move |number| !used.contains(number))
}

/// 仅供同一只读世界中一个国家、一个兵种的连续报价使用。
pub(super) struct RegimentRates<'a> {
    tag: &'a str,
    kind: UnitKind,
    cost: Option<Money>,
    time: Option<Money>,
}

impl<'a> RegimentRates<'a> {
    pub(super) fn new(tag: &'a str, kind: UnitKind) -> Self {
        Self {
            tag,
            kind,
            cost: None,
            time: None,
        }
    }
}

impl World {
    pub fn military_rules(&self) -> &MilitaryRules {
        &self.military_rules
    }

    pub fn country_military(&self, tag: &str) -> Option<&CountryMilitary> {
        self.countries.get(tag)?.military.as_ref()
    }

    pub fn country_morale_milli(&self, tag: &str) -> u32 {
        let base = self
            .country_military(tag)
            .and_then(CountryMilitary::morale_milli)
            .unwrap_or_else(|| {
                self.military_rules
                    .combat
                    .morale_milli()
                    .expect("core_text")
            });
        let Some(country) = self.country(tag) else {
            return base;
        };
        let ratio = u64::from(country.finances.army_maintenance_permille());
        let min = u64::from(self.economy_rules.min_morale_milli.min(base));
        let morale = min + (u64::from(base) - min) * ratio / 1_000;
        let modifiers = self
            .country_modifier_breakdown(tag, crate::ModifierKey::LandMoraleModifier)
            .unwrap();
        let adjusted = modifiers.apply(Money::from(morale), Money::ZERO).floor();
        u32::try_from(adjusted).unwrap_or(u32::MAX)
    }

    pub(super) fn clamp_country_army_morale(&mut self, tag: &str) {
        // 先借用整表筛选，写回时只分离有士气变化的页。
        let changed: Vec<_> = self
            .military
            .armies
            .iter()
            .filter(|(_, army)| army.country == tag)
            .filter_map(|(&id, army)| {
                let cap = self.drilling_morale(id, self.army_morale_milli(id));
                army.regiments
                    .iter()
                    .any(|r| {
                        let cap = self.guard_rules().unit_effects.morale_cap(r.class, cap);
                        r.morale != r.effective_morale(cap).min(cap)
                    })
                    .then_some((id, cap))
            })
            .collect();
        for (id, max) in changed {
            let army = self.military.armies.get_mut(&id).unwrap();
            for regiment in &mut army.regiments {
                let max = self
                    .military
                    .guard_rules
                    .unit_effects
                    .morale_cap(regiment.class, max);
                regiment.morale = regiment.effective_morale(max).min(max);
            }
            self.change_log.army(D::MILITARY, army.id, tag);
        }
    }

    pub(crate) fn fresh_regiment(
        &self,
        country: &str,
        kind: UnitKind,
        strength: u32,
        morale: u32,
    ) -> Regiment {
        let (unit, pips) = self
            .country_military(country)
            .and_then(|military| {
                military.unit(kind).map(|selected| {
                    (
                        military.unit_name(kind).to_owned(),
                        Some(UnitPips::from_unit(selected)),
                    )
                })
            })
            .unwrap_or_else(|| (String::new(), None));
        Regiment {
            kind,
            strength,
            morale,
            unit,
            pips,
            ..Regiment::fresh(kind, strength)
        }
    }

    pub fn military(&self) -> &MilitaryState {
        &self.military
    }

    pub fn armies(&self) -> &BTreeMap<u32, Army> {
        self.military.armies.as_map()
    }

    /// 按军号有序借用陆军行，查询单支军队和遍历全军均直接读取当前快照。
    pub fn army_rows(&self) -> &crate::ArmyRows {
        &self.military.armies
    }

    /// 以国家标签 `country` 查询当前空闲的正整数军号，按升序返回，登船部队仍占用原号。
    pub(super) fn available_army_numbers(
        &self,
        country: &str,
    ) -> impl Iterator<Item = u32> + use<> {
        free_army_numbers(
            self.all_armies()
                .filter(|army| army.country == country)
                .map(|army| army.country_number)
                .collect(),
        )
    }

    pub fn recruitments(&self) -> &BTreeMap<u32, Vec<Recruitment>> {
        &self.military.recruitments
    }

    /// 返回该省按完成顺序排列的招募订单；没有订单时为空。
    pub fn recruitment_queue(&self, province: u32) -> &[Recruitment] {
        match self.military.recruitments.get(&province) {
            Some(queue) => queue.as_slice(),
            None => &[],
        }
    }

    /// 返回队首。队首是正在进行的订单，其后的订单都还没开始。
    pub fn recruitment(&self, province: u32) -> Option<&Recruitment> {
        self.recruitment_queue(province).first()
    }

    /// 当前省份的招募费用和本单工期。按当前所有者、兵种与建筑报价。
    pub fn recruitment_terms(&self, province: u32, kind: UnitKind) -> (Money, u32) {
        let country = self
            .province(province)
            .and_then(|p| p.owner.as_deref())
            .unwrap_or_default();
        let (cost_modifier, time_modifier) =
            self.recruitment_modifiers(&mut RegimentRates::new(country, kind), province);
        (
            self.military_rules.modified_cost(kind, cost_modifier),
            self.military_rules.modified_days(kind, time_modifier),
        )
    }

    /// 未选省时的普通团报价，不计省内建筑。
    pub fn national_recruitment_cost(&self, tag: &str, kind: UnitKind) -> Money {
        self.military_rules
            .modified_cost(kind, self.national_regiment_modifier(tag, kind))
    }

    fn national_regiment_modifier(&self, tag: &str, kind: UnitKind) -> Money {
        let unit = match kind {
            UnitKind::Infantry => self.country_rate(tag, crate::ModifierKey::InfantryCost),
            UnitKind::Cavalry => self.country_rate(tag, crate::ModifierKey::CavalryCost),
            UnitKind::Artillery => self.country_rate(tag, crate::ModifierKey::ArtilleryCost),
        };
        Money::new(
            unit + self.country_rate(tag, crate::ModifierKey::GlobalRegimentCost),
            3,
        )
    }

    fn national_recruitment_time(&self, tag: &str) -> Money {
        Money::new(
            self.country_rate(tag, crate::ModifierKey::GlobalRegimentRecruitSpeed),
            3,
        )
    }

    pub fn national_recruitment_days(&self, tag: &str, kind: UnitKind) -> u32 {
        self.military_rules
            .modified_days(kind, self.national_recruitment_time(tag))
    }

    fn recruitment_modifiers(
        &self,
        rates: &mut RegimentRates<'_>,
        province: u32,
    ) -> (Money, Money) {
        let mut cost = *rates
            .cost
            .get_or_insert_with(|| self.national_regiment_modifier(rates.tag, rates.kind));
        let delay = self.local_recruit_time(province, crate::ModifierKey::RegimentRecruitSpeed);
        let Some(province) = self.province(province) else {
            return (cost, Money::ZERO);
        };
        let mut time = *rates
            .time
            .get_or_insert_with(|| self.national_recruitment_time(rates.tag));
        for building in &province.buildings {
            let definition = &self.buildings[building];
            cost += definition.local_regiment_cost;
            time += definition.regiment_recruit_speed;
        }
        if let Some(tax) = province.development.tax {
            time += self.military_rules.tax_recruitment_time * Money::from(tax);
        }
        (cost, time + delay)
    }

    pub fn quote_recruitment(
        &self,
        country: &str,
        province: u32,
        kind: UnitKind,
        date: GameDate,
    ) -> Result<RecruitmentQuote, RecruitmentError> {
        self.quote_regiment(country, province, kind, RegimentClass::Regular, date)
    }

    pub fn guard_recruitment_terms(
        &self,
        tag: &str,
        province: u32,
        kind: UnitKind,
    ) -> (Money, u64) {
        let class = RegimentClass::RevolutionaryGuard;
        let manpower = self.regiment_manpower(tag, kind, class);
        let cost = self.regiment_cost(kind, class).recruitment(
            self.recruitment_modifiers(&mut RegimentRates::new(tag, kind), province)
                .0,
            manpower,
        );
        (cost.gold, cost.manpower)
    }

    pub fn quote_guard_recruitment(
        &self,
        country: &str,
        province: u32,
        kind: UnitKind,
        date: GameDate,
    ) -> Result<RecruitmentQuote, RecruitmentError> {
        self.quote_regiment(
            country,
            province,
            kind,
            RegimentClass::RevolutionaryGuard,
            date,
        )
    }

    pub fn quote_regiment(
        &self,
        country: &str,
        province: u32,
        kind: UnitKind,
        class: RegimentClass,
        date: GameDate,
    ) -> Result<RecruitmentQuote, RecruitmentError> {
        self.quote_regiment_with_quota(
            &mut RegimentRates::new(country, kind),
            province,
            class,
            date,
            || self.recruitment_quota(country, class),
        )
    }

    pub(super) fn recruitment_quota(&self, country: &str, class: RegimentClass) -> Option<Quota> {
        if class == RegimentClass::RevolutionaryGuard {
            Some(self.guard_quota(country))
        } else {
            self.special_regiment_quota(country, class)
        }
    }

    pub(super) fn quote_regiment_with_quota(
        &self,
        rates: &mut RegimentRates<'_>,
        province: u32,
        class: RegimentClass,
        date: GameDate,
        quota: impl FnOnce() -> Option<Quota>,
    ) -> Result<RecruitmentQuote, RecruitmentError> {
        let (country, kind) = (rates.tag, rates.kind);
        let quota = if class.is_special_construction() || class == RegimentClass::RevolutionaryGuard
        {
            let allowed = if class == RegimentClass::RevolutionaryGuard {
                self.guard_kinds(country).contains(&kind)
            } else {
                class.accepts(kind) && self.special_province(province, class)
            };
            if !allowed {
                return Err(RecruitmentError::GuardUnavailable);
            }
            let quota = quota().ok_or(RecruitmentError::GuardUnavailable)?;
            if quota.free() == 0 {
                return Err(RecruitmentError::GuardFull);
            }
            Some(quota)
        } else {
            None
        };
        let (modifier, time) = self.recruitment_modifiers(rates, province);
        let days = self.military_rules.modified_days(kind, time);
        let mut manpower = self.regiment_manpower(country, kind, class);
        let mut cost = self
            .regiment_cost(kind, class)
            .recruitment(modifier, manpower)
            .gold;
        if let Some(terms) = self.special_construction_terms(class.id()) {
            cost = cost
                .checked_mul(terms.cost)
                .ok_or(RecruitmentError::GuardUnavailable)?;
            manpower = Money::from(manpower)
                .checked_mul(terms.personnel)
                .and_then(|v| v.ceil().try_into().ok())
                .ok_or(RecruitmentError::GuardUnavailable)?;
        }
        let country = self
            .country(country)
            .ok_or(RecruitmentError::UnknownCountry)?;
        let military = country.military.as_ref();
        if military.is_some_and(|military| military.unit(kind).is_none())
            || (kind == UnitKind::Artillery && military.is_none())
        {
            return Err(RecruitmentError::NoUnit {
                country: country.tag().to_owned(),
                group: military.map(|m| m.unit_group.clone()).unwrap_or_default(),
                level: military.map(|m| m.level).unwrap_or_default(),
                kind: kind.id().to_owned(),
            });
        }
        let state = self
            .province(province)
            .filter(|state| {
                self.active_provinces.contains(&province) && state.kind == ProvinceKind::Land
            })
            .ok_or(RecruitmentError::InvalidProvince)?;
        if state.owner.as_deref() != Some(country.tag())
            || state.controller.as_deref() != Some(country.tag())
        {
            return Err(RecruitmentError::NotOwnedAndControlled);
        }
        if self
            .recruitment_queue(province)
            .first()
            .is_some_and(|order| order.country != country.tag())
        {
            return Err(RecruitmentError::ForeignQueue);
        }
        if self.military.next_army_id == u32::MAX {
            return Err(RecruitmentError::ArmyLimit);
        }
        let available = country.finances.treasury();
        if available < cost && !class.is_levy() {
            return Err(RecruitmentError::InsufficientFunds { cost, available });
        }

        let sailors = if class == RegimentClass::Marine {
            let available = self.sailors(country.tag()).0;
            if available < REGIMENT_STRENGTH {
                return Err(RecruitmentError::InsufficientSailors {
                    cost: REGIMENT_STRENGTH,
                    available,
                });
            }
            manpower = 0;
            Some(REGIMENT_STRENGTH)
        } else {
            None
        };
        let available = country.manpower.as_ref().map_or(0, |pool| pool.available);
        if available < manpower {
            return Err(RecruitmentError::InsufficientManpower {
                cost: manpower,
                available,
            });
        }
        // 队列末单的完成日就是新订单的开始日；空队列从当天下单。
        let tail = self
            .recruitment_queue(province)
            .last()
            .map(|order| order.completes_on);
        let levy = self.guard_rules().unit_effects.levies.get(&class).copied();
        let (started_on, completes_on) = if let Some(payment) = levy {
            self.check_levy(country.tag(), province, payment)?;
            (date, date)
        } else {
            let task = crate::TimedTask::append(date, tail, days)
                .ok_or(RecruitmentError::DateOutOfRange)?;
            (task.started_on, task.completes_on)
        };
        Ok(RecruitmentQuote {
            levy,
            sailors,
            country: country.tag().into(),
            province,
            kind,
            class,
            quota,
            eligibility_version: if quota.is_some() {
                self.guard_country(country.tag()).version
            } else {
                0
            },
            queue_tail: if levy.is_some() {
                None
            } else {
                self.recruitment_queue(province).last().map(Recruitment::id)
            },
            cost,
            manpower,
            unit: military.map_or_else(String::new, |m| m.unit_name(kind).to_owned()),
            pips: military.and_then(|m| m.unit(kind)).map(UnitPips::from_unit),
            started_on,
            completes_on,
        })
    }

    pub fn start_recruitment(
        &mut self,
        country: &str,
        province: u32,
        kind: UnitKind,
        date: GameDate,
    ) -> Result<(), RecruitmentError> {
        let quote = self.quote_recruitment(country, province, kind, date)?;
        self.enqueue_regiment(quote)
    }

    pub fn start_quoted_regiment(
        &mut self,
        country: &str,
        expected: &RecruitmentQuote,
        date: GameDate,
    ) -> Result<(), RecruitmentError> {
        let current = self.quote_regiment(
            country,
            expected.province,
            expected.kind,
            expected.class,
            date,
        )?;
        if &current != expected {
            return Err(RecruitmentError::StaleQuote);
        }
        if let Some(payment) = current.levy {
            self.pay_levy(country, payment)?;
            let army_id = self.military.next_army_id;
            self.military.next_army_id += 1;
            self.place_regiment(
                current.province,
                army_id,
                current.country,
                current.kind,
                current.class,
                Some((current.unit, current.pips)),
            );
            return Ok(());
        }
        self.enqueue_regiment(current)
    }

    fn enqueue_regiment(&mut self, quote: RecruitmentQuote) -> Result<(), RecruitmentError> {
        let country = quote.country.as_str();
        let province = quote.province;
        let site_order = self.next_site_order(province);
        self.change_log.province(
            D::MILITARY | D::TREASURY | D::MANPOWER,
            province,
            Some(country),
        );
        if let Some(crew) = quote.sailors {
            let (available, cap) = self.sailors(country);
            self.store_sailors(country, available - crew, cap);
        }
        let country_state = self.countries.get_mut(country).expect("core_text");
        // 金币、人力和军队编号都检查通过后，一次性扣款并创建招募项目。
        country_state.finances.spend(quote.cost);
        country_state
            .manpower
            .as_mut()
            .expect("core_text")
            .available -= quote.manpower;
        let army_id = self.military.next_army_id;
        self.military.next_army_id += 1;
        self.military
            .recruitments
            .entry(province)
            .or_default()
            .push(Recruitment {
                site_order,
                army_id,
                country: country.to_owned(),
                kind: quote.kind,
                class: quote.class,
                started_on: quote.started_on,
                completes_on: quote.completes_on,
                paid_cost: quote.cost,
                paid_manpower: quote.manpower,
                paid_sailors: quote.sailors,
                unit: Some((quote.unit, quote.pips)),
            });
        Ok(())
    }

    pub(crate) fn complete_recruitments(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        self.settle_mercenaries(date);
        self.reconcile_guard_orders(date);
        let provinces: Vec<_> = self.military.recruitments.keys().copied().collect();
        for province in provinces {
            self.complete_province_recruitments(province, date, sink.as_deref_mut());
        }
    }

    /// 只交付指定省份已到期的招募订单，沿用正常交付路径与事件。
    pub(crate) fn complete_province_recruitments(
        &mut self,
        province: u32,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        // 一次跨过多个完成日时，同一省份按队列顺序逐单交付。
        while self
            .recruitment_queue(province)
            .first()
            .is_some_and(|order| order.completes_on <= date)
        {
            let order = self.recruitment_queue(province)[0].clone();
            if order.class == RegimentClass::RevolutionaryGuard
                && let Some(hook) = self.military.guard_rules.raised
            {
                let mut candidate = self.clone();
                candidate.deliver_front(province);
                if !hook(&mut candidate, province, &order, date) {
                    break;
                }
                *self = candidate;
            } else {
                self.deliver_front(province);
            }
            emit(sink.as_deref_mut(), date, || {
                EventKind::RecruitmentCompleted {
                    country: order.country,
                    province,
                    kind: order.kind,
                }
            });
        }
    }

    fn deliver_front(&mut self, province: u32) {
        let queue = self.military.recruitments.get_mut(&province).unwrap();
        let order = queue.remove(0);
        if queue.is_empty() {
            self.military.recruitments.remove(&province);
        }
        self.change_log
            .province(D::MILITARY | D::TREASURY, province, Some(&order.country));
        self.place_regiment(
            province,
            order.army_id,
            order.country,
            order.kind,
            order.class,
            order.unit,
        );
    }

    fn place_regiment(
        &mut self,
        province: u32,
        army_id: u32,
        country: String,
        kind: UnitKind,
        class: RegimentClass,
        model: Option<(String, Option<UnitPips>)>,
    ) {
        let morale = self
            .guard_rules()
            .unit_effects
            .morale_cap(class, self.country_morale_milli(&country));
        let mut regiment = self.fresh_regiment(
            &country,
            kind,
            if class == RegimentClass::RevolutionaryGuard {
                self.military.guard_rules.initial_strength
            } else {
                REGIMENT_STRENGTH
            },
            morale,
        );
        regiment.class = class;
        if let Some(terms) = self.special_construction_terms(regiment.class.id()) {
            regiment.strength =
                u32::try_from((Money::from(REGIMENT_STRENGTH) * terms.strength).trunc()).unwrap();
            regiment.morale = u32::try_from((Money::from(morale) * terms.morale).trunc()).unwrap();
        }
        if let Some((unit, pips)) = model {
            regiment.unit = unit;
            regiment.pips = pips;
        }
        // 同国同省份的后续部队加入驻军，保留原军队编号。撤退中的军队不接收新兵。
        let existing = self
            .military
            .armies
            .values()
            .find(|army| {
                army.country == country
                    && !self.is_mercenary_army(army.id)
                    && army.province == province
                    && army.movement.is_none()
                    && !army.retreating
            })
            .map(|army| army.id);
        if let Some(id) = existing {
            let cap = self.drilling_morale(id, self.army_morale_milli(id));
            regiment.morale = if regiment.class.is_special_construction() {
                regiment.morale.min(
                    self.guard_rules()
                        .unit_effects
                        .morale_cap(regiment.class, cap),
                )
            } else {
                cap
            };
            let army = self.military.armies.get_mut(&id).unwrap();
            self.change_log
                .army(D::MILITARY | D::TREASURY, army.id, &army.country);
            army.regiments.push(regiment);
        } else {
            self.change_log
                .army(D::MILITARY | D::TREASURY, army_id, &country);
            let country_number = self.available_army_numbers(&country).next().unwrap();
            self.military.armies.insert(
                army_id,
                Army {
                    id: army_id,
                    country,
                    country_number,
                    home_province: province,
                    province,
                    regiments: vec![regiment],
                    movement: None,
                    battle_id: None,
                    retreating: false,
                    landing: None,
                    retreat_shattered: Some(false),
                    exiled: false,
                    retreat_previous: None,
                    retreat_return: None,
                    general: None,
                },
            );
        }
    }

    pub(crate) fn restore_military(
        &mut self,
        mut military: MilitaryState,
        date: GameDate,
    ) -> Result<(), SaveError> {
        let valid_province = |id| {
            self.active_provinces.contains(&id)
                && self
                    .province(id)
                    .is_some_and(|province| province.kind == ProvinceKind::Land)
        };
        let mut ids = BTreeSet::new();
        let mut assigned = BTreeSet::new();
        if military.next_general_id == 0
            || military.generals.iter().any(|(&id, leader)| {
                id == 0 || id >= military.next_general_id || !self.valid_leader(leader, date)
            })
        {
            return Err(SaveError::InvalidMilitary);
        }
        for fleet in self.fleets().values() {
            if fleet.explorer && fleet.admiral.is_none() {
                return Err(SaveError::InvalidMilitary);
            }
            if let Some(id) = fleet.admiral
                && (!assigned.insert(id)
                    || !military.generals.get(&id).is_some_and(|leader| {
                        leader.country == fleet.country
                            && leader.is_naval()
                            && fleet.explorer == (leader.kind() == crate::LeaderKind::Explorer)
                    }))
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        let land = military.armies.iter().map(|(id, army)| (id, army, false));
        let at_sea = self
            .naval
            .cargo
            .values()
            .flat_map(|armies| armies.iter().map(|(id, army)| (id, army, true)));
        for (&id, army, aboard) in land.chain(at_sea) {
            if let Some(general) = army.general
                && (!assigned.insert(general)
                    || !military
                        .generals
                        .get(&general)
                        .is_some_and(|leader| leader.country == army.country && !leader.is_naval()))
            {
                return Err(SaveError::InvalidMilitary);
            }
            if id == 0
                || id != army.id()
                || !ids.insert(id)
                || self.country(&army.country).is_none()
                || if aboard {
                    army.province != 0
                        || army.movement.is_some()
                        || army.battle_id().is_some()
                        || army.is_retreating()
                        || army.is_exiled()
                        || army.retreat_return.is_some()
                        || army.retreat_previous.is_some()
                        || army.strength() == 0
                } else {
                    army.landing.is_some() || !valid_province(army.province)
                }
                || army.regiments.is_empty()
                || army
                    .regiments
                    .iter()
                    .any(|regiment| regiment.strength > REGIMENT_STRENGTH)
            {
                return Err(SaveError::InvalidMilitary);
            }
            if let Some(movement) = &army.movement
                && !self.valid_movement(movement, army.province, &army.country, date, army.exiled)
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        for (&province, queue) in &military.recruitments {
            if queue.is_empty() || queue.iter().any(|order| order.country != queue[0].country) {
                return Err(SaveError::InvalidMilitary);
            }
            let mut previous_completion = None;
            for (index, project) in queue.iter().enumerate() {
                // 队首必须正在进行；后续订单紧接前一笔的完成日，可以晚于当前日期。
                let linked = if index == 0 {
                    project.started_on <= date && project.completes_on > date
                } else {
                    previous_completion == Some(project.started_on)
                };
                if project.army_id == 0
                    || !ids.insert(project.army_id)
                    || !valid_province(province)
                    || self.country(&project.country).is_none()
                    || !linked
                    || project.completes_on <= project.started_on
                    || project.paid_cost < crate::Money::ZERO
                    || project.unit.is_none()
                {
                    return Err(SaveError::InvalidMilitary);
                }
                previous_completion = Some(project.completes_on);
            }
        }
        if military.next_army_id == 0 || ids.last().is_some_and(|id| *id >= military.next_army_id) {
            return Err(SaveError::InvalidMilitary);
        }
        self.validate_rebels(&military, date)?;
        military.guard_rules = self.military.guard_rules.clone();
        let companies = std::mem::take(&mut military.mercenaries);
        self.military = military;
        self.restore_mercenaries(companies)?;
        self.fill_unset_morale();
        self.validate_battles(date)?;
        Ok(())
    }
}
