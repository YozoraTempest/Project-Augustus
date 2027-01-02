// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;
use crate::compute::{BatchSize, map_batch};
use std::{collections::BTreeMap, sync::OnceLock};

use crate::{
    AutonomyAction, Coring, Country, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY,
    ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, MonarchPowerKind, Money, NON_CORE_AUTONOMY_MILLI, PoliticsError,
    PoliticsRules, Province, ProvinceKind, RefundPolicy, TimedTask,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;
use super::prosperity::administration::capacity::capacity_evaluation_active;
use crate::politics::{CoreGrade, CoreOrder, CoreQuote, CoreTarget, CoreTransition};
use crate::script::LandStatus;

/// 同一次只读遍历共用驻军位置。仅索引陆上部队，资格仍由 suppression_milli 判断。
#[derive(Default)]
pub(super) struct Garrisons(OnceLock<BTreeMap<u32, Vec<u32>>>);

impl Garrisons {
    fn suppression(&self, world: &World, id: u32) -> u32 {
        let armies = self.0.get_or_init(|| {
            let mut by_province = BTreeMap::<_, Vec<_>>::new();
            for (&army_id, army) in world.army_rows().iter() {
                by_province.entry(army.province).or_default().push(army_id);
            }
            by_province
        });
        world.suppression_milli(
            id,
            armies
                .get(&id)
                .into_iter()
                .flatten()
                .map(|army| &world.army_rows()[army]),
        )
    }
}

/// 一次只读遍历按实际省主复用国家修正，只有全局批量查询共用驻军索引。
#[derive(Default)]
pub(super) struct UnrestBatch<'a> {
    unrest: BTreeMap<&'a str, ModifierAccumulator>,
    tolerance: BTreeMap<(&'a str, ModifierKey), ModifierAccumulator>,
    armies: Option<&'a Garrisons>,
}

impl<'a> UnrestBatch<'a> {
    pub(super) fn new(armies: &'a Garrisons) -> Self {
        Self {
            armies: Some(armies),
            ..Default::default()
        }
    }

    fn tolerance(
        &mut self,
        world: &'a World,
        id: u32,
        province: &'a Province,
        owner: &'a str,
    ) -> Option<Money> {
        world.tolerance_with(id, |key, scope| {
            let mut base = self
                .tolerance
                .entry((owner, key))
                .or_insert_with(|| {
                    let mut base = ModifierAccumulator::new(key);
                    world.collect_country_modifiers(owner, key, &mut base);
                    base
                })
                .clone();
            if scope == ModifierScope::Province {
                world
                    .economy_rules
                    .weather
                    .collect(id, key, world.modifier_date, &mut base);
                base = world.add_province_modifiers(id, province, key, base);
            }
            Some(base.finish().flat_total)
        })
    }
}

pub(super) fn prestige_domains() -> D {
    D::MODIFIERS
        | D::DIPLOMACY
        | D::MILITARY
        | D::TREASURY
        | D::ESTATES
        | D::TRADE
        | D::GOVERNMENT_MECHANICS
        | D::FAITH
        | D::COURT
        | D::INSTITUTIONS
}

pub(super) fn war_exhaustion_domains() -> D {
    D::GOVERNMENT_MECHANICS
        | D::MODIFIERS
        | D::SCRIPT
        | D::REBELS
        | D::PROVINCE_ECO
        | D::MANPOWER
        | D::MILITARY
        | D::MONARCH_PWR
        | D::TREASURY
        | D::TRADE
}

impl Country {
    pub fn war_exhaustion_permille(&self, rate: i64) -> i64 {
        (i128::from(rate) * i128::from(self.war_exhaustion_milli) / 1000)
            .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    }
}

impl World {
    pub(crate) fn settle_monthly_monarch_mortality(
        &mut self,
        humans: &[&str],
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        self.monthly_court(humans, date, sink);
    }

    pub fn politics_rules(&self) -> &PoliticsRules {
        &self.politics_rules
    }

    /// 未计政策续费的每月点数净收入；外交扣关系槽和海军将领维护，军事扣陆军将领维护。
    /// 收入不计点数池的上下限；国家不存在时返回 `None`。
    pub fn monthly_power_before_policies(&self, tag: &str) -> Option<[i64; 3]> {
        let [adm, dip, mil] = self.gross_monarch_power(tag)?;
        let [land, navy] = self.leader_upkeep(tag);
        Some([
            i64::from(adm),
            i64::from(dip) - i64::from(self.relation_slot_penalty(tag)) - i64::from(navy),
            i64::from(mil) - i64::from(land) - self.war_taxes_due(tag),
        ])
    }

    /// 返回国家 `tag` 每月行政、外交、军事点数的经常性净变化，已扣除一次计划政策续费。
    /// 收入不计点数池的上下限；国家不存在时返回 `None`。
    pub fn monthly_monarch_power(&self, tag: &str) -> Option<[i64; 3]> {
        let mut net = self.monthly_power_before_policies(tag)?;
        for (value, charge) in net.iter_mut().zip(self.policy_planned_monthly_charges(tag)) {
            *value = value.saturating_sub(i64::try_from(charge).unwrap_or(i64::MAX));
        }
        Some(net)
    }

    /// 领地、外交关系、将领和政策就绪后，开局另结两个月的净点数，保留剧本日期。
    pub fn settle_opening_power(&mut self, landed: &std::collections::BTreeSet<String>) {
        for tag in landed {
            if tag == crate::REBEL_TAG {
                continue;
            }
            let Some(net) = self.monthly_monarch_power(tag) else {
                continue;
            };
            let pool = &mut self.countries.get_mut(tag).unwrap().monarch_power;
            let cap = i64::from(pool.cap);
            for (kind, delta) in crate::TECHNOLOGY_BRANCHES.into_iter().zip(net) {
                let points = pool.points_mut(kind);
                *points = i64::from(*points)
                    .saturating_add(delta.saturating_mul(2))
                    .clamp(0, cap) as u32;
            }
        }
    }

    pub(super) fn active_government_asset(&self, tag: &str) -> Option<(usize, ModifierKey)> {
        if self.uses_meritocracy(tag) {
            return None;
        }
        match self.government(tag)?.kind.as_str() {
            "republic" => Some((0, ModifierKey::YearlyRepublicanTradition)),
            "theocracy" => Some((1, ModifierKey::YearlyDevotion)),
            "tribal"
                if self.has_attribute(tag, "is_horde") == Some(true)
                    || self.has_reform(tag, "steppe_horde") == Some(true) =>
            {
                Some((2, ModifierKey::YearlyHordeUnity))
            }
            _ => None,
        }
    }
    pub fn active_government_balance(&self, tag: &str) -> Option<(ModifierKey, u32)> {
        let (idx, key) = self.active_government_asset(tag)?;
        Some((
            key,
            self.country(tag)?
                .government_balances
                .map_or(100_000, |rows| rows[idx].0),
        ))
    }
    /// 奉献度以 50 点为中性点，静态系数表示从 0 到 100 的完整差值。
    pub(super) fn devotion_offset_milli(&self, tag: &str) -> Option<i64> {
        let (key, milli) = self.active_government_balance(tag)?;
        (key == ModifierKey::YearlyDevotion).then_some(i64::from(milli) - 50_000)
    }

    pub(super) fn collect_government_balance_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        for &(id, field, declared) in crate::government::mechanics::GOVERNMENT_BALANCE_RATES {
            if key != declared {
                continue;
            }
            let Some(coefficient) = self
                .script_catalog
                .political_rates
                .get(id)
                .and_then(|rates| rates.get(field))
            else {
                continue;
            };
            let Some((ratio, source)) =
                self.country_power_basis(tag, id, self.government_eval_date())
            else {
                continue;
            };
            let amount = *coefficient * ratio;
            let value = match key {
                ModifierKey::GlobalUnrest | ModifierKey::YearlyHordeUnity => {
                    ModifierValue::Flat(amount)
                }
                _ => {
                    let Ok(rate) = i64::try_from((amount * Money::from(1000)).round()) else {
                        continue;
                    };
                    if rate == 0 {
                        continue;
                    }
                    ModifierValue::Permille(rate)
                }
            };
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source,
                value,
            });
        }
    }

    /// Annual decay and net monthly changes, in thousandths of a point.
    pub fn political_changes(&self, tag: &str) -> Option<(i32, i32, i32)> {
        let current = self.country(tag)?.prestige_milli;
        let rate = self
            .country_rate(tag, ModifierKey::PrestigeDecay)
            .clamp(0, 1000);
        let decay = -(i64::from(current) * rate / 1000) as i32;
        let monthly = |key, base: i32| {
            let annual = self.country_flat(tag, key) * Money::from(1000) + Money::from(base);
            i32::try_from(
                (annual / Money::from(12))
                    .round()
                    .clamp(Money::from(-200000), Money::from(200000)),
            )
            .unwrap()
        };
        Some((
            decay,
            monthly(ModifierKey::YearlyPrestige, decay),
            if self.uses_meritocracy(tag) || self.active_government_asset(tag).is_some() {
                0
            } else {
                monthly(ModifierKey::YearlyLegitimacy, 0)
            },
        ))
    }

    pub(super) fn gross_monarch_power(&self, tag: &str) -> Option<[u32; 3]> {
        let country = self.country(tag)?;
        let rules = &self.politics_rules;
        let mut points = monthly_power_income(country, rules);
        let skills = self.advisor_skills(tag, self.government_eval_date());
        let projection = u32::from(self.power_projection(tag) >= 50);
        for (n, skill) in points.iter_mut().zip(skills) {
            *n = n.saturating_add(skill).saturating_add(projection);
        }
        for ((n, kind), key) in points.iter_mut().zip(crate::TECHNOLOGY_BRANCHES).zip([
            ModifierKey::CountryAdminPower,
            ModifierKey::CountryDiplomaticPower,
            ModifierKey::CountryMilitaryPower,
        ]) {
            let modifier: i32 = self
                .country_flat(tag, key)
                .trunc()
                .try_into()
                .unwrap_or_default();
            let focus = match country.national_focus {
                Some(selected) if selected == kind => rules.focus_increase,
                Some(_) => rules.focus_decrease,
                None => 0,
            };
            *n = (i64::from(*n) + i64::from(modifier))
                .saturating_add(focus)
                .clamp(0, i64::from(u32::MAX)) as u32;
        }
        Some(points)
    }
    pub(crate) fn settle_monthly_politics(&mut self) {
        use MonarchPowerKind::{Adm, Dip, Mil};

        let relation_penalties = self
            .diplomacy
            .monthly_relation_slot_penalties(|t| self.relation_slots(t));
        // 各国都读取宿敌结算后的同一世界，全部读完再按原国家顺序入账。
        let officers = self.monthly_officer_counts();
        let monthly: BTreeMap<_, _> =
            map_batch(&officers, 32, BatchSize::Ordinary, |&(tag, counts)| {
                let delta = |key| {
                    i32::try_from((self.country_flat(tag, key) * Money::from(1000)).round())
                        .unwrap_or_default()
                };
                (
                    tag.clone(),
                    (
                        delta(ModifierKey::WarExhaustion),
                        delta(ModifierKey::GlobalAutonomy),
                        self.political_changes(tag).unwrap(),
                        self.leader_upkeep_for_counts(tag, counts),
                        self.gross_monarch_power(tag).unwrap(),
                        self.active_government_asset(tag)
                            .map(|(idx, key)| (idx, delta(key))),
                    ),
                )
            })
            .into_iter()
            .collect();
        let mut reduced_morale = Vec::new();
        for (tag, country) in &mut self.countries {
            if tag == crate::REBEL_TAG {
                continue;
            }
            let (_, prestige, legitimacy) = monthly[tag].2;
            let old = (country.prestige_milli, country.legitimacy_milli);
            country.add_prestige_milli(prestige);
            country.add_legitimacy_milli(legitimacy);
            if let Some((idx, income)) = monthly[tag].5
                && income != 0
            {
                let (value, carry) =
                    &mut country.government_balances.get_or_insert([(100_000, 0); 3])[idx];
                let change = income.saturating_add(*carry);
                *value = value.saturating_add_signed(change / 12).min(100_000);
                *carry = if (*value == 0 && change < 0) || (*value == 100_000 && change > 0) {
                    0
                } else {
                    change % 12
                };
                self.change_log.country(
                    D::GOVERNMENT
                        | D::MODIFIERS
                        | D::SCRIPT
                        | D::GOVERNMENT_MECHANICS
                        | D::ESTATES
                        | D::MILITARY
                        | D::FAITH,
                    tag,
                );
            }
            if country.prestige_milli < old.0 {
                reduced_morale.push(tag.clone());
            }
            if old != (country.prestige_milli, country.legitimacy_milli) {
                self.change_log.country(prestige_domains() | D::SCRIPT, tag);
            }
            let exhaustion = (i32::from(country.war_exhaustion_milli) + monthly[tag].0)
                .clamp(0, i32::from(crate::country::MAX_WAR_EXHAUSTION_MILLI))
                as u16;
            if exhaustion != country.war_exhaustion_milli {
                country.war_exhaustion_milli = exhaustion;
                self.change_log.country(war_exhaustion_domains(), tag);
            }
            let prior = country.monarch_power.clone();
            let [adm, dip, mil] = monthly[tag].4;
            for (kind, income) in [(Adm, adm), (Dip, dip), (Mil, mil)] {
                country.monarch_power.gain(kind, income);
            }
            let [land, navy] = monthly[tag].3;
            country.monarch_power.mil = country.monarch_power.mil.saturating_sub(land);
            let penalty = relation_penalties.get(tag.as_str()).copied().unwrap_or(0);
            country.monarch_power.dip = country
                .monarch_power
                .dip
                .saturating_sub(penalty)
                .saturating_sub(navy);
            if country.monarch_power != prior {
                self.change_log.country(D::MONARCH_PWR, tag);
            }
        }
        if self.is_absolutism_active() {
            for tag in monthly
                .keys()
                .filter(|tag| tag.as_str() != crate::REBEL_TAG)
            {
                let gain = self.country_flat(tag, ModifierKey::YearlyAbsolutism)
                    * Money::from(1000)
                    / Money::from(12);
                self.adjust_absolutism(tag, i32::try_from(gain.round()).unwrap_or_default());
            }
        }
        for tag in reduced_morale {
            self.clamp_country_army_morale(&tag);
        }
        let mut stocks = std::collections::BTreeMap::new();
        for id in &self.active_provinces {
            let bonus = self
                .province_modifier_breakdown(*id, ModifierKey::MonthlyAutonomyChange)
                .unwrap();
            let delta =
                i32::try_from((bonus.flat_total * Money::from(1000)).trunc())
                    .unwrap_or_default()
                    .saturating_add(
                        bonus.permille_total.clamp(i32::MIN.into(), i32::MAX.into()) as i32
                    );
            let province = &self.provinces[id];
            let Some(owner) = &province.owner else {
                continue;
            };
            let delta = delta.saturating_add(monthly[owner].1);
            let before = province.local_autonomy_milli;
            let after = if self.countries[owner].capital == Some(*id) {
                0
            } else {
                before.saturating_add_signed(delta).min(MAX_AUTONOMY_MILLI)
            };
            if before != after {
                if self.port_sea(*id).is_some() && !stocks.contains_key(owner) {
                    stocks.insert(owner.clone(), self.sailors(owner).0);
                }
                self.change_log.province(
                    D::PROVINCE_ECO | D::TREASURY | D::MANPOWER | D::MODIFIERS | D::TRADE,
                    *id,
                    Some(owner),
                );
                self.provinces.get_mut(id).unwrap().local_autonomy_milli = after;
            }
        }
        self.settle_port_stocks(stocks.into_iter().collect());
    }

    pub(super) fn reindex_owned_land(&mut self) {
        use super::prosperity::administration::LandChangeReason;
        self.reindex_land_changes(LandChangeReason::DiplomaticAnnexation);
    }

    pub(in crate::world) fn reindex_land_changes(
        &mut self,
        reason: super::prosperity::administration::LandChangeReason,
    ) {
        let changes = self.land_changes(reason);
        let stocks = self.sailors_before_ports(changes.port_owners(self));
        self.owned_land.clear();
        self.extra_territory = Default::default();
        self.non_core_development.clear();
        let mut legacy_orders = Vec::new();
        for &id in &self.active_provinces {
            if !self.provinces[&id].core_keys_match() {
                self.provinces.get_mut(&id).unwrap().import_core_keys();
            }
            let province = &self.provinces[&id];
            if let Some(project) = &province.coring
                && project.transition.is_none()
            {
                legacy_orders.push((id, project.country.clone()));
            }
            if province.controller != province.owner
                && let Some(tag) = &province.controller
            {
                self.extra_territory
                    .entry(tag.clone())
                    .or_default()
                    .insert(id);
            }
            if province.kind != ProvinceKind::Land
                && let Some(tag) = &province.owner
            {
                self.extra_territory
                    .entry(tag.clone())
                    .or_default()
                    .insert(id);
            }
            if province.kind == ProvinceKind::Land
                && let Some(owner) = &province.owner
            {
                self.owned_land.entry(owner.clone()).or_default().insert(id);
                if !province.cores.contains(owner)
                    && !self.colonies.active_colonies.contains_key(&id)
                {
                    *self.non_core_development.entry(owner.clone()).or_default() += province
                        .development
                        .total()
                        .expect("active owned land has development");
                }
            }
        }
        if self.shadow_target.is_some() {
            // Only indexes are derived on a client. The authority supplies all transitions.
            return;
        }
        self.prune_landless_tributaries();
        self.apply_land_changes(changes);
        self.settle_port_stocks(stocks);
        for (id, country) in legacy_orders {
            let target = self.owner_core_target(&country, id);
            if let Some(order) = &mut self.provinces.get_mut(&id).unwrap().coring {
                order.transition = Some(CoreTransition::legacy(target));
            }
        }
        self.prune_celestial();
    }

    pub fn diplomatic_relation_penalty_breakdown(&self, tag: &str) -> Option<ModifierBreakdown> {
        self.country(tag)?;
        let penalty = self.relation_slot_penalty(tag);
        let flat_total = -Money::from(penalty);
        let entries = if penalty == 0 {
            Vec::new()
        } else {
            vec![ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Flat(flat_total),
            }]
        };
        Some(ModifierBreakdown {
            flat_total,
            entries,
            ..ModifierBreakdown::default()
        })
    }

    pub fn country_overextension_permille(&self, tag: &str) -> Option<u32> {
        self.country(tag)?;
        let total = self.non_core_development.get(tag).copied().unwrap_or(0);
        let base =
            u128::from(total) * u128::from(self.politics_rules.overextension_per_dev_permille);
        // 容量条件反查过度扩张时，即使基数为零，也要让行政效率按实际声明触发循环标记。
        if base == 0 && !capacity_evaluation_active() {
            return Some(0);
        }
        Some(u32::try_from(base * self.admin_cost_factor(tag) as u128 / 1000).unwrap_or(u32::MAX))
    }

    pub fn quote_stability(&self, tag: &str) -> Result<u32, PoliticsError> {
        let country = self.country(tag).ok_or(PoliticsError::UnknownCountry)?;
        if country.stability >= MAX_STABILITY {
            return Err(PoliticsError::AlreadyMaxStability);
        }
        let base = u64::from(self.politics_rules.base_stability_cost);
        let disunity = 1_000 - u64::from(self.religious_unity_permille(tag).unwrap_or(1_000));
        let numerator = 2_000
            + 2 * disunity * u64::from(self.religion_rules.disunity_stability_permille) / 1_000;
        let numerator = numerator
            .saturating_add_signed(
                2 * self.power_cost_rate(tag, ModifierKey::StabilityCostModifier),
            )
            .max(200);
        let cost = u128::from(base) * u128::from(numerator) / 2_000;
        Ok(u32::try_from(cost.max(1)).unwrap_or(u32::MAX))
    }

    pub fn boost_stability(&mut self, tag: &str) -> Result<(), PoliticsError> {
        let cost = self.quote_stability(tag)?;
        let country = self.countries.get_mut(tag).expect("known country");
        country.monarch_power.spend(MonarchPowerKind::Adm, cost)?;
        country.stability += 1;
        self.change_log.country(
            D::MODIFIERS
                | D::GOVERNMENT_MECHANICS
                | D::FAITH
                | D::INSTITUTIONS
                | D::REBELS
                | D::TREASURY
                | D::MONARCH_PWR,
            tag,
        );
        self.absolutism_action(tag, crate::AbsolutismAction::Stability);
        Ok(())
    }

    pub fn quote_coring(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Coring, PoliticsError> {
        self.quote_core_order(tag, id, date, CoreOrder::First)
    }

    fn quote_core_order(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
        order: CoreOrder,
    ) -> Result<Coring, PoliticsError> {
        let province = self.owned_controlled_land(tag, id)?;
        if order == CoreOrder::First && province.cores.contains(tag) {
            return Err(PoliticsError::AlreadyCore);
        }
        let to = self.owner_core_target(tag, id);
        // 旧场景可以只有地形而没有地区。仅整张地图缺少地区时沿用原价造未分级核。
        if to == CoreGrade::LegacyUnclassified && self.has_administrative_areas() {
            return Err(PoliticsError::UnknownArea);
        }
        if order == CoreOrder::Upgrade
            && (to != CoreGrade::Full || province.core_grade(tag) != Some(CoreGrade::Territorial))
        {
            return Err(PoliticsError::InvalidUpgrade);
        }
        if province.coring.is_some() {
            return Err(PoliticsError::AlreadyCoring);
        }
        if self.coring_blocked_by_war(tag, province) {
            return Err(PoliticsError::CoringBlockedByWar);
        }
        // 工期只取国家造核率。地方费用、全点数折扣及行政效率仍只参与下面的行政点报价。
        let rules = &self.politics_rules;
        let factor = self.country_factor(tag, ModifierKey::CoreCreationCost);
        let months = (i128::from(rules.core_months) * i128::from(factor) / 1000)
            .min(i128::from(rules.core_months_maximum))
            .max(i128::from(rules.core_months_minimum.max(1))) as u32;
        let task = date
            .checked_add_months(months)
            .and_then(|end| TimedTask::new(date, end))
            .ok_or(PoliticsError::DateOutOfRange)?;
        let dev = province
            .development
            .total()
            .expect("active owned province has development");
        let base = Money::from(dev) * Money::from(self.politics_rules.core_adm_per_dev);
        let mut modifiers = self
            .province_modifier_breakdown(id, ModifierKey::CoreCreationCost)
            .expect("known province");
        modifiers.permille_total += self.country_rate(tag, ModifierKey::AllPowerCost);
        let cost = (modifiers.apply(base, Money::new(1, 1))
            * Money::new(self.admin_cost_factor(tag), 3))
        .floor()
        .clamp(Money::ONE, Money::from(u32::MAX));
        // 先算完整价格再拆分，奇数余点归首次。最低价只应用一次。
        let full = u32::try_from(cost).expect("bounded whole ADM cost");
        let paid_adm = match (order, to) {
            (CoreOrder::Upgrade, _) => full / 2,
            (_, CoreGrade::Territorial) => full.div_ceil(2),
            _ => full,
        };
        Ok(Coring {
            country: tag.to_owned(),
            task,
            paid_adm,
            transition: Some(CoreTransition { order, to }),
        })
    }

    pub fn start_coring(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), PoliticsError> {
        let project = self.quote_coring(tag, id, date)?;
        self.countries
            .get_mut(tag)
            .expect("known country")
            .monarch_power
            .spend(MonarchPowerKind::Adm, project.paid_adm)?;
        let province = self.provinces.get_mut(&id).expect("known province");
        province.coring = Some(project);
        province.administration_revision += 1;
        Ok(())
    }

    pub fn cancel_coring(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<u32, PoliticsError> {
        let province = self.owned_controlled_land(tag, id)?;
        let project = province.coring.as_ref().ok_or(PoliticsError::NotCoring)?;
        let refund = project.task.refund_points(
            project.paid_adm,
            date,
            RefundPolicy::FullBeforeElseHalf {
                threshold_permille: self.politics_rules.core_cancel_full_refund_permille,
            },
        );
        let pool = &mut self
            .countries
            .get_mut(tag)
            .expect("known country")
            .monarch_power;
        let before = pool.adm;
        pool.gain(MonarchPowerKind::Adm, refund);
        let province = self.provinces.get_mut(&id).expect("known province");
        province.coring = None;
        province.administration_revision += 1;
        Ok(pool.adm - before)
    }

    pub(crate) fn set_province_core(&mut self, id: u32, tag: &str, has_core: bool) {
        let grade = self.owner_core_target(tag, id);
        if has_core == self.provinces[&id].cores.contains(tag) {
            return;
        }
        let owner_core_changed = self.provinces[&id].owner.as_deref() == Some(tag);
        let stocks = self.stocks_before_local_changes(owner_core_changed.then_some(id));
        let province = self.provinces.get_mut(&id).unwrap();
        if province
            .coring
            .as_ref()
            .is_some_and(|project| project.country == tag)
        {
            province.coring = None;
        }
        province.set_core_grade(tag, has_core.then_some(grade));
        province.administration_revision += 1;
        let mut domains = D::PROVINCE_ECO | D::MODIFIERS | D::SCRIPT;
        if owner_core_changed {
            domains.insert(D::MANPOWER | D::TREASURY | D::TRADE);
        }
        self.change_log
            .province(domains, id, province.owner.as_deref());
        if owner_core_changed {
            self.reindex_owned_land();
            self.settle_port_stocks(stocks);
        } else {
            self.change_log.country(domains, tag);
        }
    }

    pub(crate) fn complete_corings(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let completed: Vec<_> = self
            .active_provinces
            .iter()
            .copied()
            .filter_map(|id| {
                let province = &self.provinces[&id];
                let project = province.coring.as_ref()?;
                (project.task.is_complete(date)
                    && province.controller.as_deref() == Some(&project.country)
                    && !self.coring_blocked_by_war(&project.country, province))
                .then(|| {
                    // 仅下发造核字段的旧同步增量不会触发领土索引重建。
                    let target = project.transition.map_or_else(
                        || self.owner_core_target(&project.country, id),
                        |transition| transition.to,
                    );
                    (id, target)
                })
            })
            .collect();
        let stocks = self.stocks_before_local_changes(completed.iter().map(|(id, _)| *id));
        let mut completed_countries = std::collections::BTreeSet::new();
        for (id, target) in completed {
            let province = self.provinces.get_mut(&id).expect("known province");
            let project = province.coring.take().expect("completed project");
            if !province.cores.contains(&project.country) {
                completed_countries.insert(project.country.clone());
                let development = province
                    .development
                    .total()
                    .expect("owned land has development");
                *self
                    .non_core_development
                    .entry(project.country.clone())
                    .or_default() -= development;
                emit(sink.as_deref_mut(), date, || EventKind::CoreCompleted {
                    country: project.country.clone(),
                    province: id,
                });
            }
            province.set_core_grade(&project.country, Some(target));
            province.administration_revision += 1;
            self.change_log.province(
                D::PROVINCE_ECO | D::MODIFIERS | D::MANPOWER | D::TREASURY | D::TRADE | D::SCRIPT,
                id,
                Some(&project.country),
            );
        }
        self.settle_port_stocks(stocks);
        for tag in completed_countries {
            self.check_and_form_colonial_nation(&tag, date, sink.as_deref_mut());
        }
    }

    fn coring_blocked_by_war(&self, tag: &str, province: &Province) -> bool {
        province.cores.iter().any(|holder| self.at_war(tag, holder))
    }

    fn autonomy_floor(&self, id: u32, province: &Province) -> u32 {
        self.autonomy_floor_with(id, province, || {
            (
                self.province_modifiers_with_yields(
                    id,
                    province,
                    ModifierKey::MinLocalAutonomy,
                    self.modifier_date,
                ),
                None,
            )
        })
    }

    pub(super) fn autonomy_floor_with<'a>(
        &self,
        id: u32,
        province: &Province,
        modifiers: impl FnOnce() -> (super::LocalModifiers, Option<&'a ModifierAccumulator>),
    ) -> u32 {
        let Some(owner) = province.owner.as_deref() else {
            return 0;
        };
        let (local, national) = modifiers();
        let (flat, declared) = Self::autonomy_inputs(national, local.modifiers);
        let floor = if declared {
            0
        } else {
            let (status, grade) = local.administration.unwrap_or_else(|| {
                (
                    self.land_status(owner, id),
                    self.yield_grade(owner, id, province),
                )
            });
            self.administrative_floor(status, grade)
        };
        Self::combine_autonomy_floor(floor, flat)
    }

    fn autonomy_inputs(
        national: Option<&ModifierAccumulator>,
        local: ModifierAccumulator,
    ) -> (Money, bool) {
        let declared =
            |entry: &ModifierEntry| matches!(entry.source, ModifierSource::LocalYield { .. });
        let combined = if let Some(base) = national.filter(|base| !base.entries().is_empty()) {
            // 只有实际收集完地方项后才能判断。单项无需复制排序，显式零仍携带来源。
            if local.entries().is_empty()
                && let [entry] = base.entries()
            {
                let flat = match entry.value {
                    ModifierValue::Flat(value) => Money::ZERO + value,
                    ModifierValue::Permille(_) => Money::ZERO,
                };
                return (flat, declared(entry));
            }
            let mut combined = base.clone();
            for entry in local.entries() {
                combined.push(entry.clone());
            }
            combined
        } else {
            local
        };
        let values = combined.finish();
        (values.flat_total, values.entries.iter().any(declared))
    }

    pub(in crate::world) fn projected_floor(
        &self,
        id: u32,
        status: LandStatus,
        grade: Option<CoreGrade>,
    ) -> u32 {
        let values = self
            .province_modifiers(id, &self.provinces[&id], ModifierKey::MinLocalAutonomy)
            .finish();
        let mut delta = values.flat_total;
        for entry in values.entries {
            if (matches!(entry.source, ModifierSource::LocalYield { .. })
                || (status != LandStatus::State && matches!(entry.source, ModifierSource::Pasha)))
                && let ModifierValue::Flat(amount) = entry.value
            {
                delta -= amount;
            }
        }
        let source = crate::LocalYieldSource::administration(status, grade);
        if self.is_city(id)
            && let Some(amount) = self.declared_floor(source)
        {
            Self::combine_autonomy_floor(0, delta + amount)
        } else {
            Self::combine_autonomy_floor(self.administrative_floor(status, grade), delta)
        }
    }

    fn combine_autonomy_floor(floor: u32, delta: Money) -> u32 {
        (Money::from(floor) + delta * Money::from(1000))
            .round()
            .clamp(Money::ZERO, Money::from(MAX_AUTONOMY_MILLI))
            .try_into()
            .unwrap()
    }

    pub(in crate::world) fn administrative_floor(
        &self,
        status: LandStatus,
        grade: Option<CoreGrade>,
    ) -> u32 {
        match (status, grade) {
            (LandStatus::Territory, _) => self.trade_company_rules().territory_floor_milli,
            (LandStatus::State, Some(CoreGrade::Territorial)) => 50_000,
            (_, None) => NON_CORE_AUTONOMY_MILLI,
            _ => 0,
        }
    }

    pub fn province_effective_autonomy_milli(&self, id: u32) -> Option<u32> {
        self.effective_autonomy_for(id, self.province(id)?)
    }

    pub(super) fn effective_autonomy_for(&self, id: u32, province: &Province) -> Option<u32> {
        (province.kind == ProvinceKind::Land).then(|| {
            if self.is_capital(id) {
                0
            } else {
                province
                    .local_autonomy_milli
                    .max(self.autonomy_floor(id, province))
            }
        })
    }

    /// 只读计算省份“有效自治减下限”：首都为零，非核心按真实非核心下限。
    pub fn province_effective_autonomy_above_min_milli(&self, id: u32) -> Option<i64> {
        let province = self.province(id)?;
        if province.kind != ProvinceKind::Land {
            return None;
        }
        if self.is_capital(id) {
            return Some(0);
        }
        Some(i64::from(
            province
                .local_autonomy_milli
                .saturating_sub(self.autonomy_floor(id, province)),
        ))
    }

    /// 省份静默调整原始自治值：不走手动路径、不增减专制、不设冷却或叛乱惩罚。
    pub(crate) fn adjust_local_autonomy_no_authority(&mut self, id: u32, delta_milli: i32) -> bool {
        let Some(province) = self.provinces.get(&id) else {
            return false;
        };
        if province.kind != ProvinceKind::Land {
            return false;
        }
        let Some(owner) = province.owner.clone() else {
            return false;
        };
        if self.countries[&owner].capital == Some(id) {
            return false;
        }
        let before = province.local_autonomy_milli;
        let after = i64::from(before) + i64::from(delta_milli);
        let after = after.clamp(0, i64::from(MAX_AUTONOMY_MILLI)) as u32;
        if before == after {
            return false;
        }
        let stocks = self.stocks_before_local_changes([id]);
        self.provinces.get_mut(&id).unwrap().local_autonomy_milli = after;
        self.settle_port_stocks(stocks);
        let domains =
            D::SCRIPT | D::PROVINCE_ECO | D::MODIFIERS | D::TREASURY | D::MANPOWER | D::TRADE;
        self.change_log.province(domains, id, Some(owner.as_str()));
        true
    }

    pub fn change_autonomy(
        &mut self,
        tag: &str,
        id: u32,
        action: AutonomyAction,
        date: GameDate,
    ) -> Result<(), PoliticsError> {
        let province = self.owned_controlled_land(tag, id)?;
        if self.is_capital(id) {
            return Err(PoliticsError::AutonomyAtLimit);
        }
        if let Some(until) = province
            .autonomy_changed_until
            .filter(|&until| date < until)
        {
            return Err(PoliticsError::AutonomyOnCooldown { until });
        }
        let floor = self.autonomy_floor(id, province);
        let autonomy = province.local_autonomy_milli.max(floor);
        let step = self.politics_rules.autonomy_step_milli;
        let autonomy_after = match action {
            AutonomyAction::Raise => autonomy.saturating_add(step).min(MAX_AUTONOMY_MILLI),
            AutonomyAction::Lower => autonomy.saturating_sub(step).max(floor),
        };
        if autonomy_after == autonomy {
            return Err(PoliticsError::AutonomyAtLimit);
        }
        let until = self
            .politics_rules
            .autonomy_cooldown_years
            .checked_mul(12)
            .and_then(|months| date.checked_add_months(months))
            .ok_or(PoliticsError::DateOutOfRange)?;
        let stocks = self.stocks_before_local_changes([id]);
        let province = self.provinces.get_mut(&id).expect("known province");
        province.local_autonomy_milli = autonomy_after;
        province.autonomy_changed_until = Some(until);
        province.autonomy_action = Some(action);
        self.settle_port_stocks(stocks);
        self.absolutism_action(
            tag,
            match action {
                AutonomyAction::Raise => crate::AbsolutismAction::IncreaseAutonomy,
                AutonomyAction::Lower => crate::AbsolutismAction::DecreaseAutonomy,
            },
        );
        Ok(())
    }

    pub fn province_unrest(&self, id: u32, date: GameDate) -> Option<Money> {
        Some(self.province_unrest_breakdown(id, date)?.flat_total)
    }

    pub fn province_unrest_breakdown(&self, id: u32, date: GameDate) -> Option<ModifierBreakdown> {
        self.unrest_breakdown(id, date, None)
    }

    pub(super) fn unrest_breakdown<'a>(
        &'a self,
        id: u32,
        date: GameDate,
        mut batch: Option<&mut UnrestBatch<'a>>,
    ) -> Option<ModifierBreakdown> {
        let province = self
            .province(id)
            .filter(|province| province.kind == ProvinceKind::Land)?;
        // finish sorts the complete entry list before adding any values.
        let national = || {
            let mut base = ModifierAccumulator::new(ModifierKey::LocalUnrest);
            if let Some(owner) = &province.owner {
                self.collect_country_modifiers(owner, ModifierKey::GlobalUnrest, &mut base);
                self.collect_country_modifiers(owner, ModifierKey::LocalUnrest, &mut base);
            }
            base
        };
        let mut modifiers = match (batch.as_deref_mut(), province.owner.as_deref()) {
            (Some(batch), Some(owner)) => {
                batch.unrest.entry(owner).or_insert_with(national).clone()
            }
            _ => national(),
        };
        let unrest = self.script_state.variable(
            &crate::script::ScopeTarget::Province(id),
            "augustus_local_unrest",
        );
        if unrest != 0 {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Flat(Money::new(unrest, 3)),
            });
        }
        let mut add = |source, rate: Money, points: u32| {
            if points > 0 {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source,
                    value: ModifierValue::Flat(rate * Money::new(points.into(), 3)),
                });
            }
        };
        if let Some(rate) = self.rebel_rules.unrest_per_year.filter(|v| !v.is_zero()) {
            add(ModifierSource::Separatism, rate, self.separatism_milli(id));
        }
        if let Some(rate) = self
            .rebel_rules
            .unrest_per_suppression
            .filter(|v| !v.is_zero())
        {
            let points = match batch.as_ref().and_then(|b| b.armies) {
                Some(armies) => armies.suppression(self, id),
                None => self.suppression_milli(id, self.army_rows().values()),
            };
            add(ModifierSource::RebelSuppression, rate, points);
        }
        self.collect_local_yields(
            id,
            ModifierKey::LocalUnrest,
            &mut modifiers,
            &Default::default(),
        );
        self.collect_culture_modifier(id, ModifierKey::LocalUnrest, &mut modifiers);
        self.collect_timed_province_modifiers_with(
            id,
            ModifierKey::LocalUnrest,
            &mut modifiers,
            None,
        );
        if let Some(owner) = &province.owner {
            self.collect_building_modifiers(province, ModifierKey::LocalUnrest, &mut modifiers);
            let tolerance = match batch {
                None => self.province_tolerance(id),
                Some(batch) => batch.tolerance(self, id, province, owner),
            };
            if let Some(tolerance) = tolerance
                && !tolerance.is_zero()
            {
                let rate = if tolerance < Money::ZERO {
                    self.religion_rules.intolerance_unrest
                } else {
                    self.religion_rules.tolerance_unrest
                };
                if !rate.is_zero() {
                    modifiers.push(ModifierEntry {
                        scope: ModifierScope::Province,
                        source: ModifierSource::ReligiousIntolerance,
                        value: ModifierValue::Flat(tolerance * rate),
                    });
                }
            }
        }
        if province
            .autonomy_changed_until
            .is_some_and(|until| date < until)
            && let Some(action) = province.autonomy_action
            && let Some(unrest) = match action {
                AutonomyAction::Raise => self.economy_rules.autonomy_increased_unrest,
                AutonomyAction::Lower => self.economy_rules.autonomy_decreased_unrest,
            }
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::AutonomyChange,
                value: ModifierValue::Flat(unrest),
            });
        }
        Some(modifiers.finish())
    }

    pub(super) fn collect_politics_country_modifiers(
        &self,
        input: &super::ModifierCountry<'_>,
        key: ModifierKey,
        sources: u8,
        modifiers: &mut ModifierAccumulator,
    ) {
        use super::sources::political;
        let tag = input.tag;
        let country = input.required();
        let stability = country.stability;
        let level = i64::from(stability);
        let rules = &self.economy_rules;
        for (table, points, source) in [
            (
                &rules.prestige_modifiers,
                country.prestige_milli,
                ModifierSource::Prestige,
            ),
            (
                &rules.legitimacy_modifiers,
                country.legitimacy_milli as i32 - 50000,
                ModifierSource::Legitimacy,
            ),
            (
                &rules.mercantilism_modifiers,
                country.mercantilism_milli as i32,
                ModifierSource::Mercantilism,
            ),
        ] {
            if points != 0
                && let Some(rate) = table.get(&key)
                && !(source == ModifierSource::Legitimacy && self.uses_meritocracy(tag))
            {
                let value = match rate {
                    ModifierValue::Flat(n) => {
                        ModifierValue::Flat(*n * Money::new(points.into(), 5))
                    }
                    ModifierValue::Permille(n) => ModifierValue::Permille(
                        (i128::from(*n) * i128::from(points) / 100000) as i64,
                    ),
                };
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source,
                    value,
                });
            }
        }
        if level != 0 {
            let sign_rules = if level > 0 {
                &rules.positive_stability_modifiers
            } else {
                &rules.negative_stability_modifiers
            };
            for value in [rules.stability_modifiers.get(&key), sign_rules.get(&key)]
                .into_iter()
                .flatten()
            {
                let value = match value {
                    ModifierValue::Flat(n) => ModifierValue::Flat(*n * Money::from(level)),
                    ModifierValue::Permille(n) => ModifierValue::Permille(*n * level),
                };
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Stability { level: stability },
                    value,
                });
            }
        }
        let peace = rules.peace_modifiers.get(&key).copied().or_else(|| {
            (!rules.peace_declared && key == ModifierKey::GlobalAutonomy).then(|| {
                ModifierValue::Flat(-Money::new(
                    i64::from(self.politics_rules.autonomy_peace_decay_milli),
                    3,
                ))
            })
        });
        if let Some(value) = peace
            && self.wars_of(tag).next().is_none()
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::PeaceStatus,
                value,
            });
        }
        if sources & political::EXHAUSTION != 0
            && let Some(&rate) = rules.war_exhaustion_permille.get(&key)
            && let value = country.war_exhaustion_permille(rate)
            && value != 0
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::WarExhaustion,
                value: ModifierValue::Permille(value),
            });
        }
        if key == ModifierKey::GlobalUnrest
            && country.war_exhaustion_milli != 0
            && let Some(rate) = rules.unrest_per_war_exhaustion
            && !rate.is_zero()
        {
            let points = Money::new(i64::from(country.war_exhaustion_milli), 3);
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::WarExhaustion,
                value: ModifierValue::Flat(points * rate),
            });
        }
        if sources & political::OVEREXTENSION != 0
            && let Some(rate) = rules.overextension_modifiers.get(&key)
            && let Some(permille @ 1..) = self.country_overextension_permille(tag)
        {
            let value = match rate {
                ModifierValue::Flat(n) => ModifierValue::Flat(*n * Money::new(permille.into(), 3)),
                ModifierValue::Permille(n) => ModifierValue::Permille(
                    (i128::from(*n) * i128::from(permille) / 1000)
                        .clamp(i128::from(i64::MIN), i128::from(i64::MAX))
                        as i64,
                ),
            };
            if value != ModifierValue::Permille(0) && value != ModifierValue::Flat(Money::ZERO) {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Overextension { permille },
                    value,
                });
            }
        }
    }

    pub fn autonomy_curve(&self, id: u32) -> crate::AutonomyCurve {
        let rules = self.trade_company_rules();
        if self.is_in_trade_company(id) {
            rules.company
        } else {
            rules.ordinary
        }
    }

    pub(super) fn autonomy_factor(&self, id: u32, coefficient: i64) -> Money {
        let a = self
            .province_effective_autonomy_milli(id)
            .unwrap_or_default();
        Self::autonomy_factor_for(a, coefficient)
    }

    pub(super) fn autonomy_factor_for(a: u32, coefficient: i64) -> Money {
        Money::ONE + Self::autonomy_adjustment(a, coefficient).max(-Money::ONE)
    }

    pub(super) fn autonomy_adjustment(milli: u32, coefficient: i64) -> Money {
        Money::new(i64::from(milli), 5) * Money::new(coefficient, 3)
    }

    pub(super) fn autonomy_modifier(&self, id: u32, coefficient: i64) -> ModifierBreakdown {
        let mut rate = self
            .province_modifiers(id, &self.provinces[&id], ModifierKey::LocalAutonomyEffect)
            .finish();
        rate.flat_total += self.autonomy_factor(id, coefficient) - Money::ONE;
        rate
    }

    pub(super) fn collect_autonomy_modifiers(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let coefficient = if key == ModifierKey::LocalManpowerModifier {
            self.autonomy_curve(id).manpower
        } else {
            -1000
        };
        if let Some(effective) = self
            .province_effective_autonomy_milli(id)
            .filter(|&value| value > 0)
        {
            let stored = province.local_autonomy_milli.min(effective);
            let stored_delta = Self::autonomy_adjustment(stored, coefficient).max(-Money::ONE);
            let floor_delta =
                Self::autonomy_adjustment(effective, coefficient).max(-Money::ONE) - stored_delta;
            if !stored_delta.is_zero() {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::LocalAutonomy {
                        permille: stored / 100,
                    },
                    value: ModifierValue::Flat(stored_delta),
                });
            }
            if !floor_delta.is_zero() {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::NonCorePenalty,
                    value: ModifierValue::Flat(floor_delta),
                });
            }
        }
    }

    pub(super) fn reset_capital_autonomies(&mut self) {
        for country in self.countries.values() {
            reset_capital_autonomy(&mut self.provinces, country);
        }
    }

    pub(super) fn reset_capital_autonomy(&mut self, tag: &str) {
        reset_capital_autonomy(&mut self.provinces, &self.countries[tag]);
    }

    fn is_capital(&self, id: u32) -> bool {
        self.province_owner(id)
            .is_some_and(|owner| owner.capital == Some(id))
    }

    pub(super) fn owned_controlled_land(
        &self,
        tag: &str,
        id: u32,
    ) -> Result<&Province, PoliticsError> {
        self.country(tag).ok_or(PoliticsError::UnknownCountry)?;
        let province = self
            .province(id)
            .filter(|province| {
                self.active_provinces.contains(&id)
                    && province.kind == ProvinceKind::Land
                    && self.is_city(id)
            })
            .ok_or(PoliticsError::InvalidProvince)?;
        if province.owner.as_deref() != Some(tag) || province.controller.as_deref() != Some(tag) {
            return Err(PoliticsError::NotOwnedAndControlled);
        }
        Ok(province)
    }
}

fn monthly_power_income(country: &Country, rules: &PoliticsRules) -> [u32; 3] {
    country
        .monarch
        .as_ref()
        .map_or([rules.fallback_ruler_skill; 3], |ruler| {
            [ruler.adm, ruler.dip, ruler.mil]
        })
        .map(|skill| rules.base_monthly_power.saturating_add(skill))
}

fn reset_capital_autonomy(provinces: &mut super::ProvinceTable, country: &crate::Country) {
    if let Some(id) = country.capital
        && let Some(province) = provinces.get_mut(&id)
        && province.owner.as_deref() == Some(country.tag())
    {
        province.local_autonomy_milli = 0;
        province.autonomy_changed_until = None;
        province.autonomy_action = None;
    }
}

impl World {
    pub fn quote_upgrade_core(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<CoreQuote, PoliticsError> {
        let quote = self.quote_core_all(tag, &[id], date)?;
        if quote.targets[0].transition.order != CoreOrder::Upgrade {
            return Err(PoliticsError::InvalidUpgrade);
        }
        Ok(quote)
    }

    pub fn quote_core_all(
        &self,
        tag: &str,
        ids: &[u32],
        date: GameDate,
    ) -> Result<CoreQuote, PoliticsError> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        if ids.is_empty() || ids.windows(2).any(|w| w[0] == w[1]) {
            return Err(PoliticsError::InvalidCoreTargets);
        }
        let mut total_adm = 0u32;
        let mut targets = Vec::with_capacity(ids.len());
        for id in ids {
            let project = match self.core_grade(tag, id) {
                Some(CoreGrade::Territorial) => {
                    self.quote_core_order(tag, id, date, CoreOrder::Upgrade)?
                }
                _ => self.quote_coring(tag, id, date)?,
            };
            total_adm = total_adm
                .checked_add(project.paid_adm)
                .ok_or(PoliticsError::InvalidCoreTargets)?;
            targets.push(CoreTarget {
                province: id,
                transition: project.transition.unwrap(),
                paid_adm: project.paid_adm,
                completes_on: project.task.completes_on,
                revision: self.provinces[&id].administration_revision,
            });
        }
        Ok(CoreQuote {
            country: tag.into(),
            date,
            targets,
            total_adm,
        })
    }

    pub(crate) fn confirm_cores(
        &mut self,
        tag: &str,
        expected: CoreQuote,
        date: GameDate,
        upgrade: bool,
    ) -> Result<(), PoliticsError> {
        let ids: Vec<_> = expected.targets.iter().map(|t| t.province).collect();
        if upgrade
            && !matches!(expected.targets.as_slice(),[t] if t.transition.order==CoreOrder::Upgrade)
        {
            return Err(PoliticsError::InvalidUpgrade);
        }
        let quote = self.quote_core_all(tag, &ids, date)?;
        if quote != expected {
            return Err(PoliticsError::StaleAdministrationQuote);
        }
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .spend(MonarchPowerKind::Adm, quote.total_adm)?;
        for target in quote.targets {
            let province = self.provinces.get_mut(&target.province).unwrap();
            province.coring = Some(Coring {
                country: tag.into(),
                task: TimedTask::new(date, target.completes_on).unwrap(),
                paid_adm: target.paid_adm,
                transition: Some(target.transition),
            });
            province.administration_revision += 1;
            self.change_log
                .province(D::MONARCH_PWR | D::PROVINCE_ECO, target.province, Some(tag));
        }
        Ok(())
    }
}
