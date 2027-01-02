// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Conversion, ConversionError as E, DirtyDomains as D, Faith, GameDate, Money, ReligionRules,
    TimedTask,
};

use crate::script::{Evaluator, ScopeContext, ScopeTarget, ScriptError, TriBool, TriggerExpr};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradePropagationState {
    #[serde(deserialize_with = "RandomStream::deserialize_complete")]
    rng: RandomStream,
    pub tasks: BTreeMap<String, TradePropagation>,
}

impl PartialEq for TradePropagationState {
    fn eq(&self, other: &Self) -> bool {
        self.tasks == other.tasks
            && self.rng.state() == other.rng.state()
            && self.rng.count() == other.rng.count()
    }
}
impl Eq for TradePropagationState {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradePropagation {
    pub religion: String,
    pub minimum_share_permille: u16,
    // Policy supplies calibrated duration at unit speed. No implicit monthly percentage.
    pub unit_speed_days: u32,
    pub target: Option<PropagationTarget>,
    pub human: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropagationTarget {
    pub province: u32,
    pub owner: String,
    pub religion: String,
    pub task: TimedTask,
}

fn bind_from(expr: &mut TriggerExpr, faith: &str, group: &str) {
    use TriggerExpr::*;
    match expr {
        Religion(id) if id == "FROM" => *id = faith.into(),
        ReligionGroup(id) if id == "FROM" => *id = group.into(),
        And(items) | Or(items) => {
            for item in items {
                bind_from(item, faith, group);
            }
        }
        Not(item) | Scope(_, item) | AnyNeighborProvince(item) => bind_from(item, faith, group),
        _ => {}
    }
}

/// 以整数发展度和定点指数计算计费基数。小数位逐次开平方，避免平台浮点差异。
/// 零发展度且指数为负、或结果超出定点范围时返回 None。
fn maintenance_power(dev: u32, exponent: Money) -> Option<Money> {
    let mut whole = u32::try_from(exponent.abs().trunc()).ok()?;
    let mut fraction = exponent.abs().fract();
    let mut result = Money::ONE;
    let mut base = Money::from(dev);
    while whole != 0 {
        if whole & 1 != 0 {
            result = result.checked_mul(base)?;
        }
        whole >>= 1;
        if whole != 0 {
            base = base.checked_mul(base)?;
        }
    }
    const SCALE: u128 = 1_000_000_000_000;
    let mut root = u128::from(dev) * SCALE;
    while !fraction.is_zero() && root != SCALE {
        root = (root * SCALE).isqrt();
        fraction *= Money::TWO;
        if fraction >= Money::ONE {
            result = result.checked_mul(Money::from(root) / Money::from(SCALE))?;
            fraction -= Money::ONE;
        }
        if root == 0 {
            return (exponent > Money::ZERO).then_some(Money::ZERO);
        }
    }
    if exponent < Money::ZERO {
        Money::ONE.checked_div(result)
    } else {
        Some(result)
    }
}

/// 用日历上界表示尚无完成日，停滞时把起点移至当日，进度保持为零。
fn stalled_end() -> GameDate {
    GameDate::new(i16::MAX, 12, 31).unwrap()
}

/// 按月进度千分点计算任务期限；不满一月的余量按下个月的天数向上取整。
fn conversion_task(date: GameDate, strength: i64) -> Option<TimedTask> {
    if strength <= 0 {
        return TimedTask::new(date, stalled_end());
    }
    let strength = u32::try_from(strength).unwrap_or(u32::MAX);
    let months = 1_000 / strength;
    let mut end = date.checked_add_months(months)?;
    let remaining = 1_000 % strength;
    if remaining != 0 {
        let next = date.checked_add_months(months + 1)?;
        let days = (remaining * end.days_until(next) as u32).div_ceil(strength);
        end = end.checked_add_days(days)?;
    }
    TimedTask::new(date, end).filter(|task| task.completes_on != stalled_end())
}

impl super::World {
    pub fn religion_rules(&self) -> &ReligionRules {
        &self.religion_rules
    }

    pub fn with_religion_rules(mut self, rules: ReligionRules) -> Self {
        self.religion_rules = rules.into();
        self.modifier_keys.sources.take();
        self
    }

    /// 按当前国教查声明，改宗后立即使用新教派的数值。
    pub fn state_faith(&self, tag: &str) -> Option<&Faith> {
        self.faith_for_country(self.country(tag)?)
    }

    fn faith_for_country(&self, country: &crate::Country) -> Option<&Faith> {
        self.religion_rules.faiths.get(country.religion.as_ref()?)
    }

    /// 返回本国所属学派及其规则。跨宗教组改宗时不沿用原学派的修正。
    pub fn religious_school(&self, tag: &str) -> Option<(&str, &crate::ReligiousSchool)> {
        self.school_for_country(self.country(tag)?)
    }

    fn school_for_country<'a>(
        &'a self,
        country: &'a crate::Country,
    ) -> Option<(&'a str, &'a crate::ReligiousSchool)> {
        let id = country.religious_school.as_deref()?;
        let rule = self.religion_rules.schools.get(id)?;
        (self.faith_for_country(country)?.group == rule.group
            && self
                .script_catalog
                .enabled_dlcs
                .contains("Cradle of Civilization"))
        .then_some((id, rule))
    }

    pub(super) fn initialize_religions(&mut self, date: GameDate) {
        // Unlanded registry entries may carry a future country's historical faith.
        self.enabled_religions = self
            .religion_rules
            .faiths
            .iter()
            .filter(|(_, f)| f.enable_date.is_none_or(|d| d <= date))
            .map(|(id, _)| id.clone())
            .chain(
                self.country_entries()
                    .filter(|(tag, _)| self.owned_land_provinces(tag).next().is_some())
                    .filter_map(|(_, c)| c.religion.clone()),
            )
            .chain(
                self.province_entries()
                    .filter(|(id, _)| self.active_provinces.contains(id))
                    .filter_map(|(_, p)| p.religion.clone()),
            )
            .collect();
    }

    pub(super) fn faith_pair(&self, tag: &str, id: u32) -> Option<(&Faith, &Faith, usize)> {
        self.faith_pair_for(tag, self.province(id)?.religion.as_deref()?)
    }

    fn faith_pair_for(&self, tag: &str, local: &str) -> Option<(&Faith, &Faith, usize)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faiths = &self.religion_rules.faiths;
        let (a, b) = (faiths.get(state)?, faiths.get(local)?);
        let kind = if state == local {
            0
        } else if a.group == b.group {
            1
        } else {
            2
        };
        Some((a, b, kind))
    }

    pub(super) fn collect_faith_modifiers(
        &self,
        input: &super::ModifierCountry<'_>,
        key: crate::ModifierKey,
        into: &mut crate::ModifierAccumulator,
    ) {
        use crate::{ModifierEntry, ModifierKey::*, ModifierScope, ModifierSource, ModifierValue};
        if let Some((id, school)) = input
            .get()
            .and_then(|country| self.school_for_country(country))
            && let Some(&value) = school.modifiers.get(&key)
        {
            into.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Religion { id: id.to_owned() },
                value,
            });
        }
        let index = match key {
            ToleranceOwn => 0,
            ToleranceHeretic => 1,
            ToleranceHeathen => 2,
            GlobalMissionaryStrength => 3,
            _ => {
                if let Some(id) = input.get().and_then(|c| c.religion.as_ref())
                    && let Some(&value) = self
                        .religion_rules
                        .faiths
                        .get(id)
                        .and_then(|faith| faith.modifiers.get(&key))
                {
                    into.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::Religion { id: id.clone() },
                        value,
                    });
                }
                return;
            }
        };
        let value = |tolerance: [i32; 3], strength: i32| {
            if index == 3 {
                ModifierValue::Permille(i64::from(strength))
            } else {
                ModifierValue::Flat(Money::from(tolerance[index]))
            }
        };
        let rules = &self.religion_rules;
        into.push(ModifierEntry {
            scope: ModifierScope::Global,
            source: ModifierSource::BaseRule,
            value: value(rules.base_tolerance, rules.base_strength_permille),
        });
        if let Some(id) = &input.required().religion
            && let Some(faith) = rules.faiths.get(id)
        {
            let bonus = value(faith.tolerance, faith.strength_permille);
            if bonus != ModifierValue::Flat(Money::ZERO) && bonus != ModifierValue::Permille(0) {
                into.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Religion { id: id.clone() },
                    value: bonus,
                });
            }
        }
    }
    pub fn province_tolerance(&self, id: u32) -> Option<Money> {
        let owner = self.province(id)?.owner.as_deref()?;
        let (_, _, kind) = self.faith_pair(owner, id)?;
        self.province_tolerance_for(id, owner, kind)
    }

    pub(crate) fn country_tolerances(&self, tag: &str) -> [Option<Money>; 3] {
        std::array::from_fn(|kind| {
            self.tolerance_for(tag, kind, |key, _| {
                Some(self.country_modifier_breakdown(tag, key)?.flat_total)
            })
        })
    }

    fn province_tolerance_for(&self, id: u32, owner: &str, kind: usize) -> Option<Money> {
        self.tolerance_for(owner, kind, |key, scope| {
            if scope == crate::ModifierScope::Country {
                Some(self.country_flat(owner, key))
            } else {
                Some(self.province_modifier_breakdown(id, key)?.flat_total)
            }
        })
    }

    pub(super) fn tolerance_with(
        &self,
        id: u32,
        read: impl FnMut(crate::ModifierKey, crate::ModifierScope) -> Option<Money>,
    ) -> Option<Money> {
        let owner = self.province(id)?.owner.as_deref()?;
        let (_, _, kind) = self.faith_pair(owner, id)?;
        self.tolerance_for(owner, kind, read)
    }

    fn tolerance_for(
        &self,
        owner: &str,
        kind: usize,
        mut read: impl FnMut(crate::ModifierKey, crate::ModifierScope) -> Option<Money>,
    ) -> Option<Money> {
        use crate::ModifierKey::*;
        let key = [ToleranceOwn, ToleranceHeretic, ToleranceHeathen][kind];
        let penalty = self.rebels.tolerance_penalty_until.contains_key(owner);
        let tolerance =
            read(key, crate::ModifierScope::Province)? - Money::from(i32::from(penalty));
        Some(if kind == 0 {
            tolerance
        } else {
            // 国家明细已含基础上限，处罚作用于裁剪前的容忍。
            let capacity = if kind == 1 {
                ToleranceOfHereticsCapacity
            } else {
                ToleranceOfHeathensCapacity
            };
            tolerance.min(read(capacity, crate::ModifierScope::Country)?)
        })
    }

    pub(super) fn intolerance_rate(
        &self,
        key: crate::ModifierKey,
        tolerance: impl FnOnce() -> Option<Money>,
    ) -> Option<i64> {
        let rate = match key {
            crate::ModifierKey::LocalTaxModifier => self.religion_rules.intolerance_tax_permille,
            crate::ModifierKey::GoodsProducedModifier => {
                self.religion_rules.intolerance_goods_permille
            }
            _ => return None,
        };
        if rate == 0 {
            return None;
        }
        let points = tolerance()?.min(Money::ZERO);
        i64::try_from((points * Money::from(rate)).round())
            .ok()
            .filter(|v| *v != 0)
    }

    /// 返回本国省份的宗教统一度权重，千分之一为单位。同信仰与无记录时为满值。
    pub fn unity_weight(&self, id: u32, tag: &str) -> u32 {
        self.province(id)
            .and_then(|p| p.religion.as_deref())
            .map_or(1_000, |faith| self.unity_weight_for_faith(id, tag, faith))
    }

    /// 以省份编号、省主标签和预期宗教估算统一度权重（千分点），无记录时沿用满值。
    pub fn unity_weight_for_faith(&self, id: u32, tag: &str, faith: &str) -> u32 {
        match self.faith_pair_for(tag, faith) {
            None | Some((_, _, 0)) => 1_000,
            Some((_, _, kind)) => {
                let tolerance = self.province_tolerance_for(id, tag, kind);
                let weight = (Money::ONE + tolerance.unwrap_or_default()) * Money::from(250);
                let weight =
                    i64::try_from(weight.max(Money::ZERO).min(Money::from(1000)).round()).unwrap();
                let factor = self
                    .province_modifier_breakdown(
                        id,
                        crate::ModifierKey::LocalReligiousUnityContribution,
                    )
                    .map_or(1000, |row| {
                        1000_i64.saturating_add(row.permille_total).max(0)
                    });
                let loss = (1000_i64 - weight).saturating_mul(factor) / 1000;
                (1000 - loss.min(1000)) as u32
            }
        }
    }

    pub fn religious_unity_permille(&self, tag: &str) -> Option<u32> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let (weighted, total) = self.owned_land_provinces(tag).fold((0, 0), |(w, t), id| {
            let dev = self.provinces[&id].development.total().unwrap();
            (w + dev * u64::from(self.unity_weight(id, tag)), t + dev)
        });
        let base = weighted.checked_div(total).unwrap_or(1_000);
        Some(
            (base as i64
                + i64::from(faith.unity_permille)
                + self.country_rate(tag, crate::ModifierKey::ReligiousUnity))
            .clamp(0, 1_000) as u32,
        )
    }

    pub(super) fn missionary_capacity(&self, tag: &str) -> Option<u32> {
        let faith = self.state_faith(tag)?;
        // 国教全量修正和专用字段来自同一声明，仅旧式领域定义需要后者兜底。
        let bonus = if faith
            .modifiers
            .contains_key(&crate::ModifierKey::Missionaries)
        {
            0
        } else {
            faith.missionaries
        };
        Some(
            self.religion_rules
                .base_missionaries
                .saturating_add(bonus)
                .saturating_add(
                    i32::try_from(self.country_flat(tag, crate::ModifierKey::Missionaries))
                        .unwrap_or_default(),
                )
                .max(0) as u32,
        )
    }

    pub fn missionaries(&self, tag: &str) -> Option<(u32, u32)> {
        let capacity = self.missionary_capacity(tag)?;
        let used = self
            .conversions
            .iter()
            .filter(|id| self.provinces[id].conversion.as_ref().unwrap().country == tag)
            .count() as u32;
        Some((capacity, used))
    }

    pub(crate) fn set_automatic_missionaries(
        &mut self,
        tag: &str,
        count: u32,
        date: GameDate,
    ) -> Result<(), E> {
        let (capacity, used) = self.missionaries(tag).ok_or(E::UnknownFaith)?;
        if !self.is_playable_country(tag) {
            return Err(E::Ownership);
        }
        if count > capacity {
            return Err(E::Capacity);
        }
        let previous = self.countries[tag].automatic_missionaries;
        if count != previous {
            self.update_automatic_slots(tag, count);
            if count > previous {
                self.fill_automatic_slots(tag, date, capacity.saturating_sub(used));
            }
        }
        Ok(())
    }

    fn update_automatic_slots(&mut self, tag: &str, count: u32) {
        let country = self.countries.get_mut(tag).unwrap();
        country.automatic_missionaries = count;
        country
            .automatic_missionary_targets
            .truncate(count as usize);
        self.change_log.country(D::PROVINCE_ECO | D::FAITH, tag);
    }

    /// 按国家标签复核改教后的自动派遣上限，已派出的传教士继续原任务。
    pub(super) fn reconcile_automatic_missionaries(&mut self, tag: &str) {
        let registered = self.countries[tag].automatic_missionaries;
        if registered != 0 {
            let capacity = self.missionary_capacity(tag).unwrap_or_default();
            if registered > capacity {
                self.update_automatic_slots(tag, capacity);
            }
        }
    }

    fn fill_automatic_slots(&mut self, tag: &str, date: GameDate, available: u32) {
        let country = &self.countries[tag];
        let vacancies = (country.automatic_missionaries as usize)
            .saturating_sub(country.automatic_missionary_targets.len())
            .min(available as usize);
        if vacancies == 0 {
            return;
        }
        let mut candidates: Vec<_> = self
            .owned_land_provinces(tag)
            .filter(|id| self.provinces[id].religion != country.religion)
            .filter_map(|id| {
                let quote = self.quote_conversion(tag, id, date).ok()?;
                Some((quote.task.completes_on, id))
            })
            .collect();
        candidates.sort_unstable();
        for (_, id) in candidates.into_iter().take(vacancies) {
            if self.start_conversion(tag, id, date).is_ok() {
                self.countries
                    .get_mut(tag)
                    .unwrap()
                    .automatic_missionary_targets
                    .push(id);
            }
        }
    }

    /// 按国家 tag、省份 id 和日期 date 报单月维护费，不检查派遣资格。
    /// 国家或陆地省份资料缺失、计费超出定点范围时返回 None。
    pub fn missionary_monthly_cost(&self, tag: &str, id: u32, date: GameDate) -> Option<Money> {
        let country = self.country(tag)?;
        let rules = &self.religion_rules;
        let dev = self
            .province(id)?
            .development
            .total()?
            .min(u64::from(rules.maintenance_dev_cap));
        let autonomy = Money::new(i64::from(self.province_effective_autonomy_milli(id)?), 5);
        let exponent = rules
            .maintenance_autonomy_base
            .checked_add(autonomy.checked_mul(rules.maintenance_autonomy_factor)?)?;
        let scaled = maintenance_power(dev as u32, exponent)?;
        let annual = rules
            .maintenance_base
            .checked_add(rules.maintenance_per_dev.checked_mul(scaled)?)?;
        let years = (i32::from(date.year()) - i32::from(rules.maintenance_start_year)).max(0);
        let growth =
            Money::ONE.checked_add(rules.maintenance_yearly.checked_mul(Money::from(years))?)?;
        let key = crate::ModifierKey::MissionaryMaintenanceCost;
        let mut rate = self.country_rate(tag, key);
        if let Some(faith) = self
            .state_faith(tag)
            .filter(|f| !f.modifiers.contains_key(&key))
        {
            rate += i64::from(faith.maintenance_permille);
        }
        let factor = (Money::ONE + Money::new(rate, 3)).checked_add(
            country
                .finances
                .inflation
                .checked_mul(rules.maintenance_per_inflation)?,
        )?;
        let cost = annual
            .checked_mul(growth)?
            .checked_mul(factor.max(Money::ZERO))?;
        Some((cost.max(Money::ZERO) / Money::from(12)).trunc_with_scale(3))
    }

    /// 按派遣国和省主的国家标签判断派遣范围；直属附属国还需启用对应扩展并获属国类型许可。
    pub fn can_send_missionary_to(&self, tag: &str, owner: &str) -> bool {
        if tag == owner {
            return true;
        }
        let Some((overlord, kind)) = self.subject_tie(owner) else {
            return false;
        };
        overlord == tag
            && self
                .script_catalog
                .enabled_dlcs
                .contains("Cradle of Civilization")
            && self
                .diplomacy_rules
                .subject_types
                .get(kind)
                .is_some_and(|rules| rules.can_send_missionary_to_subject)
    }

    /// 属国类型或宗主变更后，按省主标签撤回已失去派遣资格的传教士。
    pub(super) fn reconcile_subject_missionaries(&mut self, owner: &str) {
        let invalid = self
            .conversions
            .iter()
            .copied()
            .filter(|id| {
                let province = &self.provinces[id];
                province.owner.as_deref() == Some(owner)
                    && province.conversion.as_ref().is_some_and(|project| {
                        !self.can_send_missionary_to(&project.country, owner)
                    })
            })
            .collect::<Vec<_>>();
        for id in invalid {
            self.clear_conversion(id, owner);
        }
    }

    /// 传教月进度（千分点）及来源；发展度和当地宗教单列，供省份提示按本地化名称显示。
    pub fn missionary_strength(
        &self,
        tag: &str,
        id: u32,
    ) -> Option<(crate::ModifierBreakdown, i64, i64)> {
        use crate::ModifierKey::{GlobalHereticMissionaryStrength, GlobalMissionaryStrength};
        let province = self.province(id)?;
        let (faith, local, kind) = self.faith_pair(tag, id)?;
        if kind == 0 {
            return None;
        }
        let mut modifiers = crate::ModifierAccumulator::new(GlobalMissionaryStrength);
        self.collect_country_modifiers(tag, GlobalMissionaryStrength, &mut modifiers);
        if kind == 1 {
            self.collect_country_modifiers(tag, GlobalHereticMissionaryStrength, &mut modifiers);
        }
        if (kind != 1
            || !faith
                .modifiers
                .contains_key(&GlobalHereticMissionaryStrength))
            && faith.other_strength_permille[kind - 1] != 0
        {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Country,
                source: crate::ModifierSource::Religion {
                    id: self.country(tag)?.religion.clone()?,
                },
                value: crate::ModifierValue::Permille(i64::from(
                    faith.other_strength_permille[kind - 1],
                )),
            });
        }
        let mut result = self
            .add_province_modifiers(id, province, GlobalMissionaryStrength, modifiers)
            .finish();
        let development = -(province.development.total()? as i64)
            * i64::from(self.religion_rules.strength_penalty_per_dev);
        let resistance = -i64::from(local.resistance_permille);
        result.permille_total += development + resistance;
        Some((result, development, resistance))
    }

    /// 自动派遣只选择可完成的目标。
    pub fn quote_conversion(&self, tag: &str, id: u32, date: GameDate) -> Result<Conversion, E> {
        let project = self.quote_manual_conversion(tag, id, date)?;
        if project.task.completes_on == stalled_end() {
            return Err(E::Strength);
        }
        Ok(project)
    }

    /// 手动派遣允许强度非正的目标；仍占用名额且逐月计费，强度转正后才开始推进。
    pub fn quote_manual_conversion(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Conversion, E> {
        let province = self
            .province(id)
            .filter(|p| {
                self.is_active_land(id)
                    && p.owner
                        .as_deref()
                        .is_some_and(|owner| self.can_send_missionary_to(tag, owner))
            })
            .ok_or(E::Ownership)?;
        if province.controller != province.owner {
            return Err(E::Occupied);
        }
        if province.conversion.is_some()
            || self.propagation_reserved(id)
            || self.center_reserved(id)
        {
            return Err(E::AlreadyAssigned);
        }
        let (_, _, kind) = self.faith_pair(tag, id).ok_or(E::UnknownFaith)?;
        if kind == 0 {
            return Err(E::SameFaith);
        }
        let (capacity, used) = self.missionaries(tag).ok_or(E::UnknownFaith)?;
        if used >= capacity {
            return Err(E::Capacity);
        }
        let strength = self
            .missionary_strength(tag, id)
            .ok_or(E::UnknownFaith)?
            .0
            .permille_total;
        let task = conversion_task(date, strength).ok_or(E::Date)?;
        let paid = self
            .missionary_monthly_cost(tag, id, date)
            .ok_or(E::Ownership)?;
        let country = &self.countries[tag];
        if country.finances.treasury() < paid {
            return Err(E::Funds);
        }
        Ok(Conversion {
            country: tag.into(),
            target: country.religion.clone().unwrap(),
            task,
            paid,
            maintenance_settled: false,
        })
    }

    pub(crate) fn start_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self.quote_manual_conversion(tag, id, date)?;
        self.provinces.get_mut(&id).unwrap().conversion = Some(project);
        self.conversions.insert(id);
        self.mark_conversion(id, tag);
        Ok(Money::ZERO)
    }

    pub(crate) fn cancel_conversion(
        &mut self,
        tag: &str,
        id: u32,
        _date: GameDate,
    ) -> Result<Money, E> {
        self.province(id)
            .and_then(|p| p.conversion.as_ref())
            .filter(|p| p.country == tag)
            .ok_or(E::NotAssigned)?;
        self.clear_conversion(id, tag);
        Ok(Money::ZERO)
    }

    pub(super) fn clear_conversion(&mut self, id: u32, tag: &str) {
        let Some(project) = self.provinces.get_mut(&id).unwrap().conversion.take() else {
            return;
        };
        self.conversions.remove(&id);
        if self.countries[&project.country].automatic_missionaries != 0 {
            self.countries
                .get_mut(&project.country)
                .unwrap()
                .automatic_missionary_targets
                .retain(|&target| target != id);
        }
        self.mark_conversion(id, &project.country);
        if tag != project.country {
            self.change_log.country(D::PROVINCE_ECO | D::MODIFIERS, tag);
        }
    }

    fn mark_conversion(&mut self, id: u32, tag: &str) {
        self.change_log.province(
            D::PROVINCE_ECO | D::TREASURY | D::MODIFIERS | D::REBELS | D::INSTITUTIONS,
            id,
            Some(tag),
        );
    }

    pub(crate) fn advance_conversions(&mut self, date: GameDate) {
        for id in self.conversions.iter().copied().collect::<Vec<_>>() {
            let province = &self.provinces[&id];
            let project = province.conversion.as_ref().unwrap();
            if province
                .owner
                .as_deref()
                .is_none_or(|owner| !self.can_send_missionary_to(&project.country, owner))
            {
                self.clear_conversion(id, &project.country.clone());
            } else if project.task.completes_on == stalled_end() {
                let strength = if province.controller == province.owner {
                    self.missionary_strength(&project.country, id)
                        .map_or(0, |v| v.0.permille_total)
                } else {
                    0
                };
                if let Some(task) = conversion_task(date, strength) {
                    if strength > 0 {
                        self.change_log
                            .province(D::PROVINCE_ECO, id, Some(&project.country));
                    }
                    self.provinces
                        .get_mut(&id)
                        .unwrap()
                        .conversion
                        .as_mut()
                        .unwrap()
                        .task = task;
                }
            } else if province.controller != province.owner
                || self
                    .missionary_strength(&project.country, id)
                    .is_none_or(|v| v.0.permille_total <= 0)
            {
                let project = self
                    .provinces
                    .get_mut(&id)
                    .unwrap()
                    .conversion
                    .as_mut()
                    .unwrap();
                project.task.defer_one_day();
            } else if project.task.is_complete(date) {
                let Conversion {
                    country, target, ..
                } = project.clone();
                // 脚本允许不足一个月的任务；尚未跨过月结时在完工日收取首月费用。
                if !project.maintenance_settled {
                    let cost = self
                        .missionary_monthly_cost(&country, id, date)
                        .unwrap_or(project.paid);
                    self.countries
                        .get_mut(&country)
                        .unwrap()
                        .finances
                        .spend(cost);
                }
                self.finish_conversion(id, Some(&country), &target, date);
                self.clear_conversion(id, &country);
            }
        }
        self.advance_trade_propagation(date);
        let automated: Vec<_> = self
            .country_entries()
            .filter(|(_, c)| c.automatic_missionaries != 0)
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in automated {
            self.reconcile_automatic_missionaries(&tag);
            let country = &self.countries[&tag];
            if country.automatic_missionary_targets.len() < country.automatic_missionaries as usize
                && let Some((capacity, used)) = self.missionaries(&tag)
            {
                self.fill_automatic_slots(&tag, date, capacity.saturating_sub(used));
            }
        }
    }

    pub(super) fn finish_conversion(
        &mut self,
        id: u32,
        actor: Option<&str>,
        target: &str,
        date: GameDate,
    ) {
        let province = self.provinces.get_mut(&id).unwrap();
        let owner = province.owner.clone();
        let changed = province.religion.as_deref() != Some(target);
        let development = province.development.total().unwrap_or(0);
        province.religion = Some(target.into());
        if changed
            && let Some(actor) = actor
            && (owner.as_deref() == Some(actor) || province.conversion.is_some())
            && self.countries[actor].religion.as_deref() == Some(target)
        {
            self.charge_harmony_conversion_loss(actor, development, date);
        }
        self.maintain_cardinals(false);
        if let Some(owner) = owner {
            self.reconcile_faith_eligibility(&owner, date, None);
            self.reconcile_faith_focus_gates(&owner, date, None, None);
            self.change_log.province(
                D::PROVINCE_ECO | D::MODIFIERS | D::MANPOWER,
                id,
                Some(&owner),
            );
        }
    }

    pub(super) fn best_conversion(&self, tag: &str, date: GameDate, reserve: Money) -> Option<u32> {
        let (capacity, used) = self.missionaries(tag)?;
        if used >= capacity {
            return None;
        }
        let funds = self.countries[tag].finances.treasury() - reserve;
        self.owned_land_provinces(tag)
            .filter_map(|id| {
                let weight = 1_000 - self.unity_weight(id, tag);
                if weight == 0
                    && self
                        .intolerance_rate(crate::ModifierKey::LocalTaxModifier, || {
                            self.province_tolerance(id)
                        })
                        .is_none()
                {
                    return None;
                }
                let quote = self.quote_conversion(tag, id, date).ok()?;
                let dev = self.provinces[&id].development.total().unwrap();
                (quote.paid <= funds).then_some((
                    std::cmp::Reverse(dev * u64::from(weight)),
                    quote.paid,
                    id,
                ))
            })
            .min()
            .map(|(_, _, id)| id)
    }
}

impl super::World {
    fn propagation_states(&self) -> impl Iterator<Item = (&String, &TradePropagationState)> {
        self.country_entries()
            .filter_map(|(tag, c)| Some((tag, c.faith_resources.propagation.as_deref()?)))
    }

    /// The policy owner can inspect progress without reading continuation data.
    pub fn trade_propagation(&self, tag: &str, node: &str) -> Option<&TradePropagation> {
        if self.shadow_target.is_some() {
            return None;
        }
        self.country(tag)?
            .faith_resources
            .propagation
            .as_ref()?
            .tasks
            .get(node)
    }

    pub(super) fn propagation_reserved(&self, id: u32) -> bool {
        self.script_catalog.faith_rules.propagate_religion.is_some()
            && self.trade_graph.province_node(id).is_some_and(|node| {
                self.propagation_states().any(|(_, state)| {
                    state
                        .tasks
                        .get(node)
                        .and_then(|task| task.target.as_ref())
                        .is_some_and(|t| t.province == id)
                })
            })
    }

    fn propagation_eligible(&self, tag: &str, node: &str, task: &TradePropagation) -> bool {
        self.shadow_target.is_none()
            && self.is_playable_country(tag)
            && self.script_catalog.faith_rules.propagate_religion.is_some()
            && self.trade_graph.nodes().contains_key(node)
            && self.countries[tag].merchants.contains_key(node)
            && self.countries[tag].religion.as_deref() == Some(&task.religion)
            && self.religion_rules.faiths.contains_key(&task.religion)
            && (task.minimum_share_permille == 0
                || self
                    .trade_node_power(node)
                    .for_country(tag)
                    .is_some_and(|(share, _)| share >= i64::from(task.minimum_share_permille)))
    }

    /// Stable ID order, exact weights, no random draw. Policy selection belongs to the caller.
    pub fn quote_trade_propagation(
        &self,
        tag: &str,
        node: &str,
        date: GameDate,
    ) -> Vec<(u32, Money)> {
        if self.shadow_target.is_some()
            || !self.is_playable_country(tag)
            || !self.countries[tag].merchants.contains_key(node)
        {
            return vec![];
        }
        if self
            .propagation_states()
            .any(|(other, state)| other != tag && state.tasks.contains_key(node))
        {
            return vec![];
        }
        let Some(def) = self.trade_graph.nodes().get(node) else {
            return vec![];
        };
        self.propagation_weights(tag, def.members.iter().copied(), date)
    }

    fn propagation_weights(
        &self,
        tag: &str,
        ids: impl Iterator<Item = u32>,
        date: GameDate,
    ) -> Vec<(u32, Money)> {
        let Some(rule) = self.script_catalog.faith_rules.propagate_religion.as_ref() else {
            return vec![];
        };
        let Some(faith) = self.countries[tag].religion.as_deref() else {
            return vec![];
        };
        let Some(group) = self.script_faith_group(faith) else {
            return vec![];
        };
        let mut modifiers = rule.modifiers.clone();
        for modifier in &mut modifiers {
            bind_from(&mut modifier.condition, faith, group);
        }
        let eval = Evaluator::new(self, date, None);
        ids.filter_map(|id| {
            let p = self.province(id)?;
            let owner = p.owner.as_deref()?;
            let local = p.religion.as_deref()?;
            if !self.is_active_land(id)
                || p.controller.as_deref() != Some(owner)
                || local == faith
                || !self.religion_rules.faiths.contains_key(local)
                || p.conversion.is_some()
                || self.center_reserved(id)
            {
                return None;
            }
            let owner_faith = self.country(owner)?.religion.as_deref()?;
            let mut scope = ScopeContext::new(ScopeTarget::Province(id));
            scope.from = ScopeTarget::Country(tag.into());
            let mut weight = rule.factor;
            for m in &modifiers {
                if m.owner_religion
                    .is_some_and(|yes| yes != (owner_faith == local))
                    || m.missionary
                        .is_some_and(|yes| yes != p.conversion.is_some())
                {
                    continue;
                }
                match eval.eval_tri(&scope, &m.condition) {
                    TriBool::Unknown => return None,
                    TriBool::False => continue,
                    TriBool::True if m.factor.is_zero() => return None,
                    TriBool::True => weight = weight.checked_mul(m.factor)?,
                }
            }
            (weight > Money::ZERO).then_some((id, weight))
        })
        .collect()
    }

    fn propagation_duration(&self, unit_speed_days: u32) -> Option<u32> {
        let speed = self
            .script_catalog
            .faith_rules
            .propagate_religion
            .as_ref()?
            .base_conversion_speed;
        u32::try_from(Money::from(unit_speed_days).checked_div(speed)?.ceil())
            .ok()
            .filter(|d| *d > 0)
    }

    fn target_still_valid(
        &self,
        tag: &str,
        node: &str,
        target: &PropagationTarget,
        date: GameDate,
    ) -> bool {
        let id = target.province;
        self.trade_graph.province_node(id) == Some(node)
            && self.province(id).is_some_and(|p| {
                p.owner.as_ref() == Some(&target.owner)
                    && p.religion.as_ref() == Some(&target.religion)
            })
            && !self
                .propagation_weights(tag, std::iter::once(id), date)
                .is_empty()
    }

    /// Called on policy activation and when its share threshold or seat changes.
    /// An unchanged order keeps its start date and does not draw again.
    pub fn activate_trade_propagation(
        &mut self,
        tag: &str,
        node: &str,
        date: GameDate,
        minimum_share_permille: u16,
        unit_speed_days: u32,
        human: bool,
    ) -> Result<(), ScriptError> {
        let religion = self
            .country(tag)
            .and_then(|c| c.religion.clone())
            .ok_or(ScriptError::InvalidScope)?;
        let mut task = TradePropagation {
            religion,
            minimum_share_permille,
            unit_speed_days,
            human,
            target: None,
        };
        if !self.propagation_eligible(tag, node, &task)
            || self
                .propagation_states()
                .any(|(other, s)| other != tag && s.tasks.contains_key(node))
        {
            return Err(ScriptError::Unavailable);
        }
        let days = self
            .propagation_duration(unit_speed_days)
            .ok_or(ScriptError::InvalidDate)?;
        let prior = self.countries[tag].faith_resources.propagation.as_deref();
        if let Some(old) = prior.and_then(|s| s.tasks.get(node))
            && old.religion == task.religion
            && old.unit_speed_days == unit_speed_days
        {
            task.target = old
                .target
                .clone()
                .filter(|t| self.target_still_valid(tag, node, t, date));
        }
        let mut rng = prior.map_or_else(
            || {
                // Country tags are short ASCII identifiers. Separate the first
                // draws of actors that start a policy on the same day.
                let actor = tag.bytes().fold(0u64, |key, b| (key << 8) | u64::from(b));
                RandomStream::seeded(0x5452_4144_4546_4149 ^ actor)
            },
            |s| s.rng.clone(),
        );
        if task.target.is_none() {
            let choices = self.quote_trade_propagation(tag, node, date);
            let weights: Vec<u64> = choices
                .iter()
                .map(|(_, weight)| {
                    let scaled = weight
                        .checked_mul(Money::from(crate::FAITH_MICRO_PER_UNIT))
                        .ok_or(ScriptError::Unavailable)?;
                    u64::try_from(scaled.round()).map_err(|_| ScriptError::Unavailable)
                })
                .collect::<Result<_, _>>()?;
            if let Some(index) = crate::script::exec::weighted(&mut rng, &weights) {
                let id = choices[index].0;
                let province = &self.provinces[&id];
                task.target = Some(PropagationTarget {
                    province: id,
                    owner: province.owner.clone().unwrap(),
                    religion: province.religion.clone().unwrap(),
                    task: TimedTask::append(date, None, days).ok_or(ScriptError::InvalidDate)?,
                });
            }
        }
        let state = self
            .country_mut(tag)
            .unwrap()
            .faith_resources
            .propagation
            .get_or_insert_with(|| {
                Box::new(TradePropagationState {
                    rng: rng.clone(),
                    tasks: BTreeMap::new(),
                })
            });
        state.rng = rng;
        state.tasks.insert(node.into(), task);
        Ok(())
    }

    pub fn withdraw_trade_propagation(&mut self, tag: &str, node: &str) -> bool {
        self.country_mut(tag)
            .and_then(|c| c.faith_resources.propagation.as_mut())
            .is_some_and(|s| s.tasks.remove(node).is_some())
    }

    /// Release reservations immediately when a peace transfer or script changes
    /// the province, even if another transfer takes place before the next tick.
    pub(super) fn release_changed_propagation_targets(&mut self) {
        if self.script_catalog.faith_rules.propagate_religion.is_none() {
            return;
        }
        let changed = self
            .propagation_states()
            .flat_map(|(tag, state)| {
                state
                    .tasks
                    .iter()
                    .filter_map(move |(node, task)| Some((tag, node, task.target.as_ref()?)))
            })
            .filter(|(_, _, t)| {
                self.province(t.province).is_none_or(|p| {
                    p.owner.as_ref() != Some(&t.owner) || p.religion.as_ref() != Some(&t.religion)
                })
            })
            .map(|(tag, node, _)| (tag.clone(), node.clone()))
            .collect::<Vec<_>>();
        for (tag, node) in changed {
            self.release_propagation_target(&tag, &node);
        }
    }

    fn release_propagation_target(&mut self, tag: &str, node: &str) {
        if let Some(order) = self
            .country_mut(tag)
            .and_then(|c| c.faith_resources.propagation.as_mut())
            .and_then(|state| state.tasks.get_mut(node))
        {
            order.target = None;
        }
    }

    pub(super) fn clear_trade_propagation(&mut self, tag: &str) {
        if let Some(state) = self
            .country_mut(tag)
            .and_then(|c| c.faith_resources.propagation.as_mut())
        {
            state.tasks.clear();
        }
    }

    fn advance_trade_propagation(&mut self, date: GameDate) {
        if self.shadow_target.is_some()
            || self.script_catalog.faith_rules.propagate_religion.is_none()
        {
            return;
        }
        let mut keys: Vec<_> = self
            .propagation_states()
            .flat_map(|(tag, s)| s.tasks.keys().map(move |n| (n.clone(), tag.clone())))
            .collect();
        keys.sort();
        for (node, tag) in keys {
            let Some(order) = self.countries[&tag]
                .faith_resources
                .propagation
                .as_ref()
                .and_then(|s| s.tasks.get(&node))
            else {
                continue;
            };
            if !self.propagation_eligible(&tag, &node, order) {
                self.withdraw_trade_propagation(&tag, &node);
                continue;
            }
            let Some(target) = order
                .target
                .as_ref()
                .filter(|t| self.target_still_valid(&tag, &node, t, date))
            else {
                if self
                    .activate_trade_propagation(
                        &tag,
                        &node,
                        date,
                        order.minimum_share_permille,
                        order.unit_speed_days,
                        order.human,
                    )
                    .is_err()
                {
                    self.withdraw_trade_propagation(&tag, &node);
                }
                continue;
            };
            if !target.task.is_complete(date) {
                continue;
            }
            let id = target.province;
            let mut next = self.clone();
            let seats = [tag.as_str()];
            let humans = if order.human { &seats[..] } else { &[] };
            if next
                .run_trade_conversion_hook(id, &tag, date, humans)
                .is_err()
            {
                continue;
            }
            next.release_propagation_target(&tag, &node);
            next.finish_conversion(id, Some(&tag), &order.religion, date);
            *self = next;
        }
    }
}

impl super::World {
    /// Authoritative continuation only. Do not include the streams in seat projections.
    pub fn capture_trade_propagation(&self) -> BTreeMap<String, TradePropagationState> {
        if self.shadow_target.is_some() {
            return BTreeMap::new();
        }
        self.propagation_states()
            .map(|(tag, state)| (tag.clone(), state.clone()))
            .collect()
    }

    /// Restore after the trade graph, merchants, provinces and faith resources.
    pub fn restore_trade_propagation(
        &mut self,
        saved: BTreeMap<String, TradePropagationState>,
        date: GameDate,
    ) -> Result<(), String> {
        if self.shadow_target.is_some() {
            return Err("game.trade_propagation: shadow world".into());
        }
        let mut nodes = std::collections::BTreeSet::new();
        for (tag, state) in &saved {
            if self.country(tag).is_none() {
                return Err(format!("game.trade_propagation.{tag}: unknown country"));
            }
            for (node, order) in &state.tasks {
                let days = self.propagation_duration(order.unit_speed_days);
                if !nodes.insert(node)
                    || !self.propagation_eligible(tag, node, order)
                    || days.is_none()
                    || order.target.as_ref().is_some_and(|t| {
                        t.task.started_on > date
                            || days.and_then(|d| t.task.started_on.checked_add_days(d))
                                != Some(t.task.completes_on)
                            || !self.target_still_valid(tag, node, t, date)
                    })
                {
                    return Err(format!(
                        "game.trade_propagation.{tag}.{node}: invalid order"
                    ));
                }
            }
        }
        let previous = self
            .propagation_states()
            .map(|(tag, _)| tag.clone())
            .collect::<Vec<_>>();
        for tag in previous {
            self.country_mut(&tag).unwrap().faith_resources.propagation = None;
        }
        for (tag, state) in saved {
            self.country_mut(&tag).unwrap().faith_resources.propagation = Some(Box::new(state));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/religion.rs"]
mod tests;
