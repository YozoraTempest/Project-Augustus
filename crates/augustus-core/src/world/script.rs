// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    DirtyDomains as D, FaithBalance, FaithBlock, FaithResourceKind, FaithResourceState,
    FaithSupportStatus, FaithSwitchState, GameDate, ModifierAccumulator, ModifierEntry,
    ModifierKey, ModifierScope, ModifierSource, Money, OpinionModifier, OpinionModifierKind,
    script::*,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

impl World {
    pub fn script_region_names(&self) -> BTreeMap<String, GeoKind> {
        self.script_regions
            .iter()
            .map(|(name, (kind, _))| (name.clone(), *kind))
            .collect()
    }
    pub(crate) fn region_provinces(&self, kind: GeoKind, name: &str) -> &[u32] {
        self.script_regions
            .get(name)
            .filter(|(k, _)| *k == kind)
            .map_or(&[], |(_, ids)| ids.as_slice())
    }
    pub(crate) fn active_land(&self) -> impl Iterator<Item = u32> + '_ {
        self.active_provinces
            .iter()
            .copied()
            .filter(|&p| self.is_active_land(p))
    }

    pub fn with_script_catalog(mut self, catalog: impl Into<Arc<ScriptCatalog>>) -> Self {
        self.script_catalog = catalog.into();
        self.script_index = Arc::new(ScriptIndex::new(&self.script_catalog));
        self
    }

    pub fn with_initial_country_flags(mut self, flags: BTreeMap<String, BTreeSet<String>>) -> Self {
        self.script_state.country_flags = flags;
        self
    }

    /// 装配开局历史中可证明必要且有期限的初始国家修正（仅新开局调用）。
    pub fn with_initial_country_modifiers(
        mut self,
        modifiers: BTreeMap<String, Vec<(String, Option<GameDate>)>>,
    ) -> Self {
        for (tag, entries) in modifiers {
            if self.country(&tag).is_none() {
                continue;
            }
            let row = self.script_state.country_modifiers.entry(tag).or_default();
            for (id, expires_on) in entries {
                if !self.script_catalog.modifiers.contains_key(&id) {
                    continue;
                }
                row.retain(|modifier| modifier.id != id);
                row.push(TimedModifier {
                    id,
                    expires_on,
                    hidden: false,
                });
            }
        }
        self
    }

    pub fn with_history_requires_seat(mut self, tags: BTreeSet<String>) -> Self {
        self.history_requires_seat = tags;
        self
    }

    pub fn script_catalog(&self) -> &ScriptCatalog {
        &self.script_catalog
    }

    pub fn script_state(&self) -> &ScriptState {
        &self.script_state
    }

    pub(crate) fn script_culture_group(&self, c: &str) -> Option<&str> {
        self.culture_groups.get(c).map(String::as_str)
    }

    pub(crate) fn script_faith_group(&self, r: &str) -> Option<&str> {
        Some(&self.religion_rules.faiths.get(r)?.group)
    }

    fn collect_timed(
        &self,
        items: Option<&Vec<TimedModifier>>,
        scope: ModifierScope,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        for m in items.into_iter().flatten() {
            if let Some(&value) = self
                .script_catalog
                .modifiers
                .get(&m.id)
                .and_then(|d| d.values.get(&key))
            {
                out.push(ModifierEntry {
                    scope,
                    source: ModifierSource::TimedModifier { id: m.id.clone() },
                    value,
                })
            }
        }
    }

    pub(super) fn collect_timed_country_modifiers(
        &self,
        t: &str,
        k: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        self.collect_timed(
            self.script_state.country_modifiers.get(t),
            ModifierScope::Country,
            k,
            out,
        )
    }

    pub(super) fn collect_timed_province_modifiers(
        &self,
        id: u32,
        k: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        self.collect_timed(
            self.script_state.province_modifiers.get(&id),
            ModifierScope::Province,
            k,
            out,
        )
    }

    pub(crate) fn expire_script_modifiers(&mut self, date: GameDate) {
        let mut changes = Vec::new();
        let expired = |v: &mut Vec<TimedModifier>| {
            let old = v.len();
            v.retain(|m| m.expires_on.is_none_or(|d| d > date));
            v.len() != old
        };
        self.script_state.country_modifiers.retain(|t, v| {
            if expired(v) {
                changes.push(ScopeTarget::Country(t.clone()))
            }
            !v.is_empty()
        });
        self.script_state.province_modifiers.retain(|p, v| {
            if expired(v) {
                changes.push(ScopeTarget::Province(*p))
            }
            !v.is_empty()
        });
        for t in changes {
            self.modifiers_changed(&t)
        }
        let expired_cooldowns: Vec<(String, Vec<String>)> = self
            .country_entries()
            .filter_map(|(tag, country)| {
                let expired: Vec<String> = country
                    .government_mechanics()
                    .cooldowns
                    .iter()
                    .filter(|(_, ready_on)| **ready_on <= date)
                    .map(|(token, _)| token.clone())
                    .collect();
                (!expired.is_empty()).then(|| (tag.clone(), expired))
            })
            .collect();
        for (tag, tokens) in expired_cooldowns {
            if let Some(country) = self.countries.get_mut(&tag) {
                for token in tokens {
                    country.government_mechanics.cooldowns.remove(&token);
                }
                self.change_log
                    .country(D::GOVERNMENT_MECHANICS | D::SCRIPT, &tag);
            }
        }
    }

    fn modifiers_changed(&mut self, t: &ScopeTarget) {
        let domains = D::SCRIPT
            | D::MODIFIERS
            | D::GOVERNMENT_MECHANICS
            | D::TREASURY
            | D::MANPOWER
            | D::MILITARY
            | D::PROVINCE_ECO
            | D::TRADE;
        match t {
            ScopeTarget::Country(tag) => {
                self.change_log.country(domains, tag);
                if let Some(capacity) = self.merchant_capacity(tag) {
                    let orders = &mut self.countries.get_mut(tag).unwrap().merchants;
                    while orders.len() > capacity {
                        orders.pop_last();
                    }
                }
                self.clamp_country_army_morale(tag);
                for p in self.owned_land_provinces(tag).collect::<Vec<_>>() {
                    if self.province_garrison(p).is_some() {
                        self.sync_province_fort(p)
                    }
                }
            }
            ScopeTarget::Province(id) => {
                self.change_log
                    .province(domains, *id, self.provinces[id].owner.as_deref());
                if self.province_garrison(*id).is_some() {
                    self.sync_province_fort(*id)
                }
            }
        }
    }

    pub(crate) fn script_change(
        &mut self,
        c: &ScopeContext,
        e: &EffectStmt,
        date: GameDate,
    ) -> Result<(), ScriptError> {
        use EffectStmt::*;
        let state = &mut self.script_state;
        match e {
            CreateGeneral(tradition) => {
                if let Some(t) = c.current.country() {
                    self.create_general(t, *tradition);
                }
            }
            AddLibertyDesire(_) | AddTariffValue(_) => {
                if let Some(t) = c.current.country()
                    && let Some(tie) = self.diplomacy.subjects.get_mut(t)
                {
                    match e {
                        AddLibertyDesire(n) => {
                            tie.liberty_delta =
                                tie.liberty_delta.saturating_add(*n).clamp(-100, 100)
                        }
                        AddTariffValue(n) if tie.kind == crate::SubjectKind::Colony => {
                            let base =
                                self.diplomacy_rules.colony_base_tariff_permille.min(1000) as i32;
                            tie.tariff_delta_permille = tie
                                .tariff_delta_permille
                                .saturating_add(*n)
                                .clamp(-base, 1000 - base);
                        }
                        _ => return Ok(()),
                    }
                    for tag in [t, tie.overlord.as_str()] {
                        self.change_log
                            .country(D::DIPLOMACY | D::TREASURY | D::SCRIPT, tag);
                    }
                }
            }
            AddTechnology(branch, count) => {
                if let Some(tag) = c.current.country() {
                    self.grant_technology(tag, *branch, *count, date);
                    self.modifiers_changed(&c.current);
                }
            }
            AddSailors(_) | AddYearlySailors(_) => {
                if let Some(tag) = c.current.country() {
                    let (old, cap) = self.sailors(tag);
                    let delta = match e {
                        AddSailors(n) => i128::from(*n),
                        AddYearlySailors(n) => {
                            i128::from(*n) * 12 * i128::from(self.monthly_sailors(cap)) / 1000
                        }
                        _ => unreachable!(),
                    };
                    let new = (i128::from(old) + delta).clamp(0, cap.into()) as u32;
                    if new == cap {
                        self.naval.sailors.remove(tag);
                    } else {
                        self.naval.sailors.insert(tag.into(), new);
                    }
                    self.change_log.country(D::SCRIPT | D::MILITARY, tag);
                }
            }
            Alliance(r, _) | AddTruce(r) | CreateVassal(r) | CreateSubject { target: r, .. } => {
                if let (Some(t), Some(ScopeTarget::Country(other))) =
                    (c.current.country(), c.resolve(self, r))
                    && t != other
                    && self.owned_land_provinces(&other).next().is_some()
                {
                    self.script_relation(t, &other, e, date);
                }
            }
            Variable(name, op, value) => {
                state.update_variable(&c.current, name, *op, value);
                self.change_log.mark(D::SCRIPT);
            }
            SetGlobalFlag(f) | ClrGlobalFlag(f) => {
                flag(&mut state.global_flags, f, matches!(e, SetGlobalFlag(_)));
                self.change_log.mark(D::SCRIPT)
            }
            AddModifier {
                id,
                duration,
                hidden,
            } => {
                if !self.script_catalog.modifiers.contains_key(id) {
                    return Ok(());
                }
                let expires_on = duration
                    .map(|d| date.checked_add_days(d).ok_or(ScriptError::InvalidDate))
                    .transpose()?;
                let list = match &c.current {
                    ScopeTarget::Country(t) => {
                        state.country_modifiers.entry(t.clone()).or_default()
                    }
                    ScopeTarget::Province(p) => state.province_modifiers.entry(*p).or_default(),
                };
                list.retain(|m| m.id != *id);
                list.push(TimedModifier {
                    id: id.clone(),
                    expires_on,
                    hidden: *hidden,
                });
                self.modifiers_changed(&c.current)
            }
            RemoveModifier(id) => {
                let removed = match &c.current {
                    ScopeTarget::Country(t) => remove_modifier(&mut state.country_modifiers, t, id),
                    ScopeTarget::Province(p) => {
                        remove_modifier(&mut state.province_modifiers, p, id)
                    }
                };
                if removed {
                    self.modifiers_changed(&c.current)
                }
            }
            AddCore(r) | RemoveCore(r) | AddClaim(r) | AddPermanentClaim(r) => {
                let Some(other) = c.resolve(self, r) else {
                    return Ok(());
                };
                let (Some(p), Some(t)) = (
                    c.current.province().or(other.province()),
                    c.current.country().or(other.country()),
                ) else {
                    return Ok(());
                };
                if !self.is_active_land(p) {
                    return Ok(());
                }
                if matches!(e, AddCore(_) | RemoveCore(_)) {
                    self.set_province_core(p, t, matches!(e, AddCore(_)))
                } else {
                    if matches!(e, AddPermanentClaim(_)) {
                        self.diplomacy
                            .permanent_claims
                            .entry(t.into())
                            .or_default()
                            .insert(p);
                    }
                    self.diplomacy.add_claim(t, p);
                }
                self.change_log
                    .province(D::SCRIPT | D::DIPLOMACY, p, Some(t))
            }
            AddOpinion {
                who,
                value_milli,
                yearly_decay_milli,
            } => {
                if let (Some(t), Some(ScopeTarget::Country(other))) =
                    (c.current.country(), c.resolve(self, who))
                    && t != other
                {
                    self.diplomacy.add_opinion_modifier(
                        t,
                        &other,
                        OpinionModifier {
                            kind: OpinionModifierKind::ImprovedRelations,
                            value_milli: *value_milli,
                            yearly_decay_milli: (*yearly_decay_milli)
                                .min(value_milli.unsigned_abs()),
                            max_abs_milli: value_milli.unsigned_abs(),
                        },
                    );
                    self.change_log.country(D::SCRIPT | D::DIPLOMACY, t);
                    self.change_log.country(D::DIPLOMACY, &other)
                }
            }
            CedeProvince(r) => {
                if let (Some(id), Some(ScopeTarget::Country(t))) =
                    (c.current.province(), c.resolve(self, r))
                    && self.is_active_land(id)
                {
                    self.transfer_debug_province(id, &t, false, date);
                    self.change_log.province(
                        D::SCRIPT | D::MAP_CONTROL | D::PROVINCE_ECO,
                        id,
                        Some(&t),
                    )
                }
            }
            AddFaithResource { kind, delta_micro } => {
                let Some(tag) = c.current.country() else {
                    return Err(ScriptError::InvalidScope);
                };
                self.script_adjust_faith_resource(tag, *kind, *delta_micro)?;
            }
            ChangeReligion(religion) => {
                self.validate_script_religion(religion)?;
                match &c.current {
                    ScopeTarget::Country(tag) => self.script_set_country_religion(tag, religion)?,
                    ScopeTarget::Province(id) => self.script_set_province_religion(*id, religion),
                }
            }
            ChangeReligionScoped(reference) => {
                let target = c
                    .resolve(self, reference)
                    .ok_or(ScriptError::InvalidScope)?;
                let religion = match target {
                    ScopeTarget::Country(tag) => self
                        .country(&tag)
                        .and_then(|country| country.religion.clone()),
                    ScopeTarget::Province(id) => self
                        .province(id)
                        .and_then(|province| province.religion.clone()),
                }
                .filter(|religion| !religion.is_empty())
                .ok_or(ScriptError::Unavailable)?;
                self.validate_script_religion(&religion)?;
                match &c.current {
                    ScopeTarget::Country(tag) => {
                        self.script_set_country_religion(tag, &religion)?
                    }
                    ScopeTarget::Province(id) => self.script_set_province_religion(*id, &religion),
                }
            }
            InvalidFaithEffect(_) => return Err(ScriptError::Unavailable),
            _ => match &c.current {
                ScopeTarget::Country(t) => self.script_country_change(t, e, date),
                ScopeTarget::Province(p) => self.script_province_change(*p, e),
            },
        }
        Ok(())
    }

    fn validate_script_religion(&self, religion: &str) -> Result<(), ScriptError> {
        if religion.is_empty()
            || religion.trim() != religion
            || religion
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"'))
        {
            return Err(ScriptError::Unavailable);
        }
        // 极简模块可以没有宗教目录；已有注册表时必须命中已注册宗教。
        if !self.religion_rules.faiths.is_empty()
            && !self.religion_rules.faiths.contains_key(religion)
        {
            return Err(ScriptError::Unavailable);
        }
        Ok(())
    }

    fn script_adjust_faith_resource(
        &mut self,
        tag: &str,
        kind: FaithResourceKind,
        delta_micro: i64,
    ) -> Result<(), ScriptError> {
        let view = self
            .faith_resource(tag, kind)
            .map_err(|block| match block {
                FaithBlock::UnknownCountry | FaithBlock::InvalidScope => ScriptError::InvalidScope,
                _ => ScriptError::Unavailable,
            })?;
        if delta_micro == 0 {
            return Ok(());
        }
        let sum = i128::from(view.value_micro) + i128::from(delta_micro);
        let clamped = sum.clamp(i128::from(view.min_micro), i128::from(view.max_micro)) as i64;
        if clamped == view.value_micro {
            return Ok(());
        }
        let revision = view
            .revision
            .checked_add(1)
            .ok_or(ScriptError::Unavailable)?;
        let balance = (clamped != view.default_micro).then_some(FaithBalance::new(kind, clamped));
        let country = self.country_mut(tag).ok_or(ScriptError::InvalidScope)?;
        country.faith_resources = FaithResourceState::new(revision, balance, view.active_foci);
        self.change_log.country(D::FAITH, tag);
        self.modifiers_changed(&ScopeTarget::Country(tag.to_owned()));
        Ok(())
    }

    fn script_set_country_religion(
        &mut self,
        tag: &str,
        religion: &str,
    ) -> Result<(), ScriptError> {
        let Some(country) = self.country(tag) else {
            return Err(ScriptError::InvalidScope);
        };
        let unchanged = country.religion.as_deref() == Some(religion);
        if unchanged {
            // 同教保留余额与焦点；现有教廷幂等副作用仍沿原路径调用一次。
            self.country_religion_changed(tag);
            self.change_log.country(
                D::MODIFIERS | D::PROVINCE_ECO | D::TREASURY | D::SCRIPT,
                tag,
            );
            return Ok(());
        }
        let next_revision = country
            .faith_resources()
            .revision()
            .checked_add(1)
            .ok_or(ScriptError::Unavailable)?;
        let country = self.country_mut(tag).ok_or(ScriptError::InvalidScope)?;
        country.religion = Some(religion.to_owned());
        // 异教重置余额与焦点；保留并推进修订号，防止 A→B→A 重放旧值。
        country.faith_resources = FaithResourceState::new(next_revision, None, BTreeSet::new());
        self.invalidate_government_mechanic_scope(tag);
        self.country_religion_changed(tag);
        self.change_log.country(
            D::FAITH | D::MODIFIERS | D::PROVINCE_ECO | D::TREASURY | D::DIPLOMACY | D::SCRIPT,
            tag,
        );
        Ok(())
    }

    fn script_set_province_religion(&mut self, id: u32, religion: &str) {
        let Some(province) = self.provinces.get(&id) else {
            return;
        };
        if province.kind != crate::ProvinceKind::Land {
            return;
        }
        let province = self.provinces.get_mut(&id).unwrap();
        province.religion = Some(religion.to_owned());
        province.conversion = None;
        self.conversions.remove(&id);
        self.maintain_cardinals(false);
        self.change_log.province(
            D::SCRIPT | D::PROVINCE_ECO | D::MODIFIERS | D::TREASURY | D::MANPOWER,
            id,
            self.provinces[&id].owner.as_deref(),
        );
    }

    fn faith_state_eligible(&self, tag: &str) -> bool {
        let Some(country) = self.countries.get(tag) else {
            return false;
        };
        if !self.is_playable_country(tag) {
            return false;
        }
        let Some(religion) = country
            .religion
            .as_deref()
            .filter(|religion| !religion.is_empty())
        else {
            return false;
        };
        if !self.enabled_religions.contains(religion) {
            return false;
        }
        let rules = &self.script_catalog.faith_rules;
        let Some(feature) = rules.feature(religion) else {
            return false;
        };
        if feature.has_switch_conflict() || feature.support.status == FaithSupportStatus::Blocked {
            return false;
        }
        let Some(kind) = feature.active_resource() else {
            return false;
        };
        if feature.switch_state(kind) != FaithSwitchState::Yes {
            return false;
        }
        let bounds = rules.bounds(kind);
        let (Some(max), Some(default)) = (bounds.max_micro, bounds.default_micro) else {
            return false;
        };
        if bounds.min_micro > max || default < bounds.min_micro || default > max {
            return false;
        }
        let state = country.faith_resources();
        if let Some(balance) = state.balance()
            && (balance.kind() != kind
                || balance.micro() < bounds.min_micro
                || balance.micro() > max
                || balance.micro() == default)
        {
            return false;
        }
        if !state.active_foci().is_empty() {
            if kind != FaithResourceKind::Fervor {
                return false;
            }
            for id in state.active_foci() {
                let Some(focus) = rules.focus(id) else {
                    return false;
                };
                if !focus.is_action_supported() || focus.potential_false {
                    return false;
                }
            }
        }
        true
    }

    /// 领土/宗教最终归属变化后保守清理不再有资格的私有信仰状态；保留并推进修订号。
    pub(crate) fn reconcile_faith_eligibility<'a>(
        &mut self,
        tags: impl IntoIterator<Item = &'a str>,
    ) {
        let mut seen = BTreeSet::new();
        for tag in tags {
            if !seen.insert(tag) {
                continue;
            }
            let Some(state) = self.countries.get(tag).map(|c| c.faith_resources().clone()) else {
                continue;
            };
            if !state.has_content() || self.faith_state_eligible(tag) {
                continue;
            }
            let revision = state.revision().saturating_add(1);
            let country = self.countries.get_mut(tag).expect("known country");
            country.faith_resources = FaithResourceState::new(revision, None, BTreeSet::new());
            self.change_log
                .country(D::FAITH | D::SCRIPT | D::MODIFIERS, tag);
        }
    }

    fn script_relation(&mut self, t: &str, other: &str, e: &EffectStmt, date: GameDate) {
        use EffectStmt::*;
        let key = crate::diplomacy::alliance_key(t, other);
        match e {
            Alliance(_, false) => {
                if !self.diplomacy.alliances.remove(&key) {
                    return;
                }
                self.settle_armies_after_passage_loss([t, other], date);
            }
            _ if self.at_war(t, other) => return,
            Alliance(_, true) => {
                if self.diplomacy.subject_pair(t, other) {
                    return;
                }
                self.diplomacy.alliance_cooldowns.remove(&key);
                self.diplomacy.add_alliance(t, other);
            }
            CreateVassal(_) | CreateSubject { .. } => {
                let kind = if let CreateSubject { kind, .. } = e {
                    *kind
                } else {
                    crate::SubjectKind::Vassal
                };
                if self.diplomacy.subject(other).is_some()
                    || self.diplomacy.subject_group_contains(t, other)
                {
                    return;
                }
                self.diplomacy.alliances.remove(&key);
                self.diplomacy.add_subject_since(t, other, kind, Some(date));
            }
            AddTruce(_) => {
                if let Some(until) = crate::peace::truce_expiry(date, 0)
                    && self
                        .truce_between(t, other)
                        .is_none_or(|old| old.until() < until)
                {
                    self.upsert_truce(t, other, until);
                }
            }
            _ => return,
        }
        self.sync_shared_sight(t, other);
        for tag in [t, other] {
            self.change_log
                .country(D::SCRIPT | D::DIPLOMACY | D::MONARCH_PWR | D::TREASURY, tag);
        }
    }

    fn script_country_change(&mut self, t: &str, e: &EffectStmt, date: GameDate) {
        use EffectStmt::*;
        let income = if let AddYearsOfIncome(n) = e {
            self.country_monthly_budget(t).unwrap().total_income()
                * Money::from(12)
                * Money::new((*n).into(), 3)
        } else {
            Money::ZERO
        };
        let men = if let AddYearlyManpower(n) = e {
            (i128::from(self.country_manpower(t).unwrap().monthly_recovery) * 12 * i128::from(*n)
                / 1000)
                .clamp(i64::MIN.into(), i64::MAX.into()) as i64
        } else {
            0
        };
        let a = self.countries.get_mut(t).unwrap();
        let pool = &mut a.monarch_power;
        let d = match e {
            SetCountryFlag(f) | ClrCountryFlag(f) => {
                let dates = &mut self.script_state.country_flag_dates;
                if matches!(e, SetCountryFlag(_)) {
                    dates.entry(t.into()).or_default().insert(f.clone(), date);
                } else if let Some(flags) = dates.get_mut(t) {
                    flags.remove(f);
                    if flags.is_empty() {
                        dates.remove(t);
                    }
                }
                scoped_flag(
                    &mut self.script_state.country_flags,
                    t.into(),
                    f,
                    matches!(e, SetCountryFlag(_)),
                );
                D::SCRIPT
            }
            AddTreasury(n) => {
                a.finances.refund(Money::new(*n, 3));
                D::TREASURY
            }
            AddYearsOfIncome(_) => {
                a.finances.refund(income);
                D::TREASURY
            }
            AddAdmPower(n) | AddDipPower(n) | AddMilPower(n) => {
                let field = match e {
                    AddAdmPower(_) => &mut pool.adm,
                    AddDipPower(_) => &mut pool.dip,
                    _ => &mut pool.mil,
                };
                *field = field.saturating_add_signed(*n).min(pool.cap);
                D::MONARCH_PWR
            }
            AddStabilityOrAdmPower(n) if a.stability == 3 => {
                pool.adm = pool
                    .adm
                    .saturating_add_signed(n.saturating_mul(50))
                    .min(pool.cap);
                D::MONARCH_PWR
            }
            AddStabilityOrAdmPower(n) | AddStability(n) => {
                a.stability = n.saturating_add(a.stability.into()).clamp(-3, 3) as i8;
                D::MODIFIERS | D::TREASURY
            }
            AddPrestige(n) => {
                a.add_prestige_milli(*n);
                D::MODIFIERS | D::DIPLOMACY | D::MILITARY | D::TREASURY
            }
            AddLegitimacy(n) => {
                a.add_legitimacy_milli(*n);
                D::MODIFIERS | D::DIPLOMACY
            }
            AddWarExhaustion(n) => {
                a.war_exhaustion_milli = n
                    .saturating_add(a.war_exhaustion_milli.into())
                    .clamp(0, 20000) as u16;
                D::MODIFIERS | D::MILITARY
            }
            AddManpower(_) | AddYearlyManpower(_) => {
                let n = if let AddManpower(n) = e { *n } else { men };
                let m = a.manpower.as_mut().unwrap();
                m.available = m.available.saturating_add_signed(n);
                D::MANPOWER
            }
            ChangePrimaryCulture(x) | AddAcceptedCulture(x) => {
                match e {
                    ChangePrimaryCulture(_) => a.primary_culture = Some(x.clone()),
                    _ => {
                        a.accepted_cultures.insert(x.clone());
                    }
                }
                D::MODIFIERS | D::PROVINCE_ECO | D::TREASURY
            }
            _ => return,
        };
        if matches!(e,AddPrestige(n) if *n<0) {
            self.clamp_country_army_morale(t);
        }
        self.change_log.country(d | D::SCRIPT, t);
    }

    fn script_province_change(&mut self, id: u32, e: &EffectStmt) {
        use EffectStmt::*;
        let mut domains = D::SCRIPT | D::PROVINCE_ECO | D::MODIFIERS | D::TREASURY | D::MANPOWER;
        let p = self.provinces.get_mut(&id).unwrap();
        match e {
            SetProvinceFlag(f) | ClrProvinceFlag(f) => {
                scoped_flag(
                    &mut self.script_state.province_flags,
                    id,
                    f,
                    matches!(e, SetProvinceFlag(_)),
                );
                domains = D::SCRIPT
            }
            _ if p.kind != crate::ProvinceKind::Land => return,
            AddInstitutionEmbracement { which, value_milli } => {
                if !self
                    .institution_rules
                    .definitions
                    .iter()
                    .any(|d| d.id == *which)
                {
                    return;
                }
                self.institutions.advance(id, which, *value_milli);
                domains.insert(D::INSTITUTIONS);
            }
            AddBaseTax(n) | AddBaseProduction(n) | AddBaseManpower(n) => {
                let d = &mut p.development;
                let x = match e {
                    AddBaseTax(_) => &mut d.tax,
                    AddBaseProduction(_) => &mut d.production,
                    _ => &mut d.manpower,
                };
                *x = Some(x.unwrap_or_default().saturating_add_signed(*n).max(1));
                self.reindex_owned_land();
                domains.insert(D::TRADE | D::MILITARY)
            }
            AddLocalAutonomy(n) => {
                if let Some(t) = &p.owner
                    && self.countries[t].capital != Some(id)
                {
                    p.local_autonomy_milli = p
                        .local_autonomy_milli
                        .saturating_add_signed(*n)
                        .min(crate::MAX_AUTONOMY_MILLI)
                }
            }
            ChangeCulture(x) => {
                p.culture = Some(x.clone());
                p.culture_conversion = None;
                self.culture_conversions.remove(&id);
            }
            AddBuilding(x) | RemoveBuilding(x) => {
                if matches!(e, AddBuilding(_)) {
                    let Some(next) = self.province_after_building(id, x) else {
                        return;
                    };
                    let p = self.provinces.get_mut(&id).unwrap();
                    p.buildings = next.buildings;
                    if p.construction.as_ref().is_some_and(|a| a.building == *x) {
                        p.construction = None
                    }
                } else {
                    p.buildings.remove(x);
                }
                self.sync_province_fort(id);
                domains.insert(D::CONSTRUCTION | D::MILITARY)
            }
            _ => return,
        }
        self.change_log
            .province(domains, id, self.provinces[&id].owner.as_deref())
    }
}

fn remove_modifier<K: Ord>(
    modifiers: &mut BTreeMap<K, Vec<TimedModifier>>,
    key: &K,
    id: &str,
) -> bool {
    let Some(list) = modifiers.get_mut(key) else {
        return false;
    };
    let before = list.len();
    list.retain(|m| m.id != id);
    let removed = list.len() != before;
    if list.is_empty() {
        modifiers.remove(key);
    }
    removed
}

fn scoped_flag<K: Ord>(flags: &mut BTreeMap<K, BTreeSet<String>>, key: K, id: &str, value: bool) {
    if value {
        flags.entry(key).or_default().insert(id.into());
    } else if let Some(set) = flags.get_mut(&key) {
        set.remove(id);
        if set.is_empty() {
            flags.remove(&key);
        }
    }
}

fn flag(set: &mut BTreeSet<String>, id: &str, value: bool) {
    if value {
        set.insert(id.into());
    } else {
        set.remove(id);
    }
}
