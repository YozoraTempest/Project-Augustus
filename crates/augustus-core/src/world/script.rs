// SPDX-License-Identifier: GPL-3.0-only

mod rulers;

#[cfg(test)]
#[path = "../../tests/unit/world/script_rulers.rs"]
mod ruler_tests;

use super::World;
use super::faith::{FaithChangeCause, FaithChangeMode};
use crate::{
    DirtyDomains as D, EventSink, FaithBlock, FaithChangeOrigin, FaithResourceKind, GameDate,
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, Money,
    OpinionModifier, OpinionModifierKind, script::*,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

// 仅供同一只读世界、同一国家的连续修正键借用。缺项也复用，条目仍按键读取。
pub(super) type TimedInputs<'a> = std::cell::OnceCell<[Option<&'a Vec<TimedModifier>>; 3]>;

impl World {
    pub fn with_script_colonial_regions(mut self, names: &BTreeMap<u32, String>) -> Self {
        for (&id, name) in names {
            if self.is_active_land(id) {
                self.script_regions
                    .entry(name.clone())
                    .or_insert_with(|| (GeoKind::ColonialRegion, Vec::new()))
                    .1
                    .push(id);
            }
        }
        self
    }
    pub fn script_region_names(&self) -> BTreeMap<String, GeoKind> {
        self.script_regions
            .iter()
            .map(|(name, (kind, _))| (name.clone(), *kind))
            .collect()
    }
    pub(crate) fn has_script_region(&self, kind: GeoKind, name: &str) -> bool {
        self.script_regions
            .get(name)
            .is_some_and(|(k, _)| *k == kind)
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
        self.modifier_keys.faith.take();
        self.modifier_keys.sources.take();
        self.script_catalog = catalog.into();
        self.script_index = Arc::new(ScriptIndex::new(&self.script_catalog));
        self
    }

    pub(super) fn modifier_definitions_mut(&mut self) -> &mut BTreeMap<String, ModifierDef> {
        self.modifier_keys.sources.take();
        &mut Arc::make_mut(&mut self.script_catalog).modifiers
    }

    pub fn with_initial_country_flags(mut self, flags: BTreeMap<String, BTreeSet<String>>) -> Self {
        self.script_state.country_flags = flags.into();
        self
    }

    /// 用开局仍生效的全局旗及各自的起始日替换世界旗标，空表清除全部全局旗。
    pub fn with_initial_global_flags(mut self, flags: BTreeMap<String, GameDate>) -> Self {
        self.script_state.global_flags = flags.keys().cloned().collect();
        self.script_state.global_flag_dates = flags;
        self
    }

    /// 为开局附加已定义的公开国家修正；空到期日表示永久。
    pub fn with_initial_country_modifiers(
        self,
        modifiers: BTreeMap<String, Vec<(String, Option<GameDate>)>>,
    ) -> Self {
        self.with_history_country_modifiers(modifiers.into_iter().map(|(tag, entries)| {
            let entries = entries
                .into_iter()
                .map(|(id, expires_on)| TimedModifier {
                    id,
                    expires_on,
                    hidden: false,
                })
                .collect();
            (tag, entries)
        }))
    }

    /// 为开局附加日期有效的国家历史修正，保留脚本声明的显隐；读档不重复添加。
    pub fn with_history_country_modifiers(
        mut self,
        modifiers: impl IntoIterator<Item = (String, Vec<TimedModifier>)>,
    ) -> Self {
        for (tag, entries) in modifiers {
            if self.country(&tag).is_none() {
                continue;
            }
            let row = self.script_state.country_modifiers.entry(tag).or_default();
            for entry in entries {
                if !self.script_catalog.modifiers.contains_key(&entry.id) {
                    continue;
                }
                row.retain(|modifier| modifier.id != entry.id);
                row.push(entry);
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

    pub fn script_country_name(&self, tag: &str) -> Option<&str> {
        self.country(tag)?.override_name.as_deref()
    }
    pub fn script_country_color(&self, tag: &str) -> Option<[u8; 3]> {
        self.country(tag)?.override_color
    }
    pub fn script_province_name(&self, id: u32) -> Option<&str> {
        self.province_name_override(id)
    }
    pub fn script_state(&self) -> &ScriptState {
        self.script_state.public()
    }

    pub(crate) fn script_culture_group(&self, c: &str) -> Option<&str> {
        self.culture_groups.get(c).map(String::as_str)
    }

    pub(crate) fn script_faith_group(&self, r: &str) -> Option<&str> {
        self.religion_rules.group_of(r)
    }

    fn collect_timed_row(
        &self,
        items: &[TimedModifier],
        scope: ModifierScope,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        for m in items {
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

    pub(super) fn collect_timed_country_modifiers<'a>(
        &'a self,
        t: &str,
        k: ModifierKey,
        sources: &super::sources::Sources,
        out: &mut ModifierAccumulator,
        inputs: Option<&TimedInputs<'a>>,
    ) {
        if !sources.ruler_trait && !sources.timed {
            return;
        }
        // 特质键始终按当前宫廷及摄政状态重取特质。
        let rows = if !sources.ruler_trait
            && let Some(rows) = inputs.and_then(TimedInputs::get)
        {
            *rows
        } else {
            let (ruler, traits) = self.ruler_effects(t);
            if sources.ruler_trait {
                for (id, def) in traits {
                    if let Some(&value) = def.modifiers.get(&k) {
                        out.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source: ModifierSource::TimedModifier { id: id.into() },
                            value,
                        });
                    }
                }
            }
            if !sources.timed {
                return;
            }
            let rows = [
                ruler.map(|p| &p.modifiers),
                self.revolutionary_ruler_modifiers(t),
                self.script_state.country_modifiers.get(t),
            ];
            if let Some(input) = inputs {
                let _ = input.set(rows);
            }
            rows
        };
        for row in rows.into_iter().flatten() {
            self.collect_timed_row(row, ModifierScope::Country, k, out);
        }
    }

    pub(super) fn collect_timed_province_modifiers_with(
        &self,
        id: u32,
        k: ModifierKey,
        out: &mut ModifierAccumulator,
        row: Option<&[TimedModifier]>,
    ) {
        if k == ModifierKey::LocalUnrest
            && self.revolution_enabled()
            && self.revolution_progress(id) == crate::revolution_types::Progress::COMPLETE
            && let Some(owner) = self.province_owner(id)
            && let (crate::revolution_types::EffectiveAuthority::Absolutism, points) =
                self.effective_authority(owner.tag())
        {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::Absolutism {
                    permille: points.0 as u32 / 100,
                },
                value: crate::ModifierValue::Flat(Money::new(i64::from(points.0) * 25, 7)),
            });
        }
        let items = row.unwrap_or_else(|| self.timed_province_row(id));
        self.collect_timed_row(items, ModifierScope::Province, k, out)
    }

    pub(super) fn timed_province_row(&self, id: u32) -> &[TimedModifier] {
        self.script_state
            .province_modifiers
            .get(&id)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn expire_script_modifiers(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        self.expire_court_modifiers(date);
        let mut expired_price = false;
        self.script_state.price_changes.retain(|_, modifiers| {
            modifiers.retain(|_, change| {
                let expired = change.expires_on.is_some_and(|until| until <= date);
                expired_price |= expired;
                !expired
            });
            !modifiers.is_empty()
        });
        if expired_price {
            self.change_log.mark(D::SCRIPT | D::TRADE | D::PROVINCE_ECO);
        }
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
        let mut expiring = std::collections::BTreeSet::new();
        let mut affected = std::collections::BTreeSet::new();
        for t in &changes {
            if let ScopeTarget::Country(tag) = t {
                expiring.insert(tag.clone());
                affected.insert(tag.clone());
            } else if let ScopeTarget::Province(id) = t
                && let Some(tag) = self.province(*id).and_then(|p| p.owner.clone())
            {
                affected.insert(tag);
            }
            self.modifiers_changed(t)
        }
        for tag in expiring {
            let _ = self.reconcile_policies_with_events(
                &tag,
                date,
                crate::PolicyChangeReason::CapacityLost,
                None,
                sink.as_deref_mut(),
            );
        }
        for tag in affected {
            self.reconcile_parliament(&tag, date, None, sink.as_deref_mut());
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

    // The removal hook grants an ordinary, owner-bound province modifier.
    pub(super) fn clear_pasha_removal_on_transfer(&mut self, id: u32) {
        let Some((name, _)) = &self.script_catalog.pasha_removal else {
            return;
        };
        if self
            .script_state
            .province_modifiers
            .get(&id)
            .is_some_and(|rows| rows.iter().any(|m| m.id == *name && m.expires_on.is_some()))
            && remove_modifier(&mut self.script_state.province_modifiers, &id, name)
        {
            self.modifiers_changed(&ScopeTarget::Province(id));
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
                self.recall_excess_merchants([tag.clone()].into());
                self.reconcile_sailors(tag);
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
                if let Some(tag) = self.provinces[id].owner.clone() {
                    self.reconcile_sailors(&tag);
                }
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
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        use EffectStmt::*;
        let state = &mut self.script_state;
        match e {
            AddCasusBelli { target, cb, months } => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, target) else {
                    return Err(ScriptError::InvalidScope);
                };
                if tag == other || *months == 0 {
                    return Err(ScriptError::Unavailable);
                }
                let until = date
                    .checked_add_months(*months)
                    .ok_or(ScriptError::InvalidDate)?;
                let pair = (tag.to_owned(), other.clone());
                match cb {
                    crate::CasusBelli::Insult => {
                        self.diplomacy.insult_cbs.insert(pair, until);
                    }
                    crate::CasusBelli::RestoreUnion => {
                        self.diplomacy.succession.restoration.insert(pair, until);
                    }
                    _ => return Err(ScriptError::Unavailable),
                }
                for t in [tag, &other] {
                    self.change_log.country(D::DIPLOMACY | D::SUCCESSION, t);
                }
            }
            DeclareWarWithCb(target, cb) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, target) else {
                    return Err(ScriptError::InvalidScope);
                };
                self.script_war(tag, &other, *cb, date, sink.as_deref_mut())
                    .map_err(|_| ScriptError::Unavailable)?;
            }
            JoinTradeLeague(r) => {
                let leader = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(member)) = c.resolve(self, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                if !self.join_trade_league(leader, &member) {
                    return Err(ScriptError::Unavailable);
                }
            }
            AddHistoricalFriend(r) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                self.diplomacy.add_historical_friend(tag, &other);
                self.change_log.country(D::DIPLOMACY, tag);
            }
            AddDevastation(delta) => {
                let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                let units = self
                    .province_devastation(id)
                    .and_then(|v| v.checked_add(*delta))
                    .ok_or(ScriptError::Unavailable)?
                    .clamp(Money::ZERO, Money::from(100))
                    * Money::from(12);
                let stocks = self.sailors_before_devastation([id]);
                if units == Money::ZERO {
                    self.land_conditions.devastation.remove(&id);
                } else {
                    self.land_conditions.devastation.insert(id, units);
                }
                self.settle_port_stocks(stocks);
                self.change_log.province(
                    D::MANPOWER | D::MILITARY,
                    id,
                    self.provinces[&id].owner.as_deref(),
                );
                self.change_log.province(
                    D::CELESTIAL
                        | D::PROVINCE_ECO
                        | D::MODIFIERS
                        | D::TRADE
                        | D::TREASURY
                        | D::INSTITUTIONS,
                    id,
                    None,
                );
            }
            ChangePrice {
                good,
                key,
                delta,
                days,
            } => {
                let expires_on = if *days < 0 {
                    None
                } else {
                    Some(
                        date.checked_add_days(*days as u32)
                            .ok_or(ScriptError::InvalidDate)?,
                    )
                };
                state.price_changes.entry(good.clone()).or_default().insert(
                    key.clone(),
                    PriceChange {
                        delta: *delta,
                        expires_on,
                    },
                );
                self.change_log.mark(D::SCRIPT | D::TRADE | D::PROVINCE_ECO);
            }
            AddUnrest(amount) => {
                let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                state.update_variable(
                    &c.current,
                    "augustus_local_unrest",
                    VariableOp::Change,
                    &VariableOperand::Literal(*amount),
                );
                self.change_log
                    .province(D::SCRIPT | D::REBELS | D::MODIFIERS, id, None);
            }
            ChangeSkill(..) | SetCourtCulture(..) | SetCourtReligion(..) => {
                self.script_court_change(
                    c.current.country().ok_or(ScriptError::InvalidScope)?,
                    c,
                    e,
                )?;
            }
            DefineAdvisor {
                kind,
                skill,
                name,
                location,
                culture,
                religion,
                discounted,
            } => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let location = location
                    .or_else(|| self.country(tag)?.capital)
                    .ok_or(ScriptError::InvalidScope)?;
                let record = crate::HistoricalAdvisor {
                    culture: culture
                        .as_ref()
                        .map(|v| v.culture(self, c))
                        .transpose()?
                        .unwrap_or_default(),
                    religion: religion
                        .as_ref()
                        .map(|v| v.religion(self, c))
                        .transpose()?
                        .unwrap_or_default(),
                    age_at_start: None,
                    kind: kind.clone(),
                    skill: *skill,
                    name: name.clone().unwrap_or_else(|| kind.clone()),
                    location,
                    discounted: *discounted,
                    from: date,
                    until: date
                        .checked_add_months(360)
                        .ok_or(ScriptError::InvalidDate)?,
                };
                if !self.define_script_advisor(tag, record) {
                    return Err(ScriptError::Unavailable);
                }
            }
            RemoveAdvisor(kind) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let advisor = self
                    .advisor_quotes(tag, date)
                    .ok_or(ScriptError::Unavailable)?
                    .into_iter()
                    .find(|q| q.employed && q.kind == *kind)
                    .ok_or(ScriptError::Unavailable)?;
                self.change_advisor(tag, date, advisor, false)
                    .map_err(|_| ScriptError::Unavailable)?;
            }
            AddAcceptedCultureOrDipPower(culture, reward) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let country = self.country(tag).ok_or(ScriptError::Unavailable)?;
                if country.primary_culture.as_ref() != Some(culture)
                    && !country.accepted_cultures.contains(culture)
                    && country.accepted_cultures.len() < self.max_accepted_cultures(tag)
                {
                    self.script_change(c, &AddAcceptedCulture(culture.clone()), date, None)?;
                } else if *reward {
                    self.script_country_change(tag, &AddDipPower(100), date);
                }
            }
            AddInflation(amount) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let finances = &mut self
                    .country_mut(tag)
                    .ok_or(ScriptError::Unavailable)?
                    .finances;
                finances.inflation = (finances.inflation + *amount).max(Money::ZERO);
                self.change_log
                    .country(D::TREASURY | D::MODIFIERS | D::SCRIPT, tag);
            }
            AddRepublicanTradition(delta) | AddDevotion(delta) | AddHordeUnity(delta) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let (index, key) = match e {
                    AddRepublicanTradition(_) => (0, ModifierKey::YearlyRepublicanTradition),
                    AddDevotion(_) => (1, ModifierKey::YearlyDevotion),
                    _ => (2, ModifierKey::YearlyHordeUnity),
                };
                let (_, balance) = self
                    .active_government_balance(tag)
                    .filter(|(k, _)| *k == key)
                    .ok_or(ScriptError::Unavailable)?;
                self.country_mut(tag)
                    .ok_or(ScriptError::Unavailable)?
                    .government_balances
                    .get_or_insert([(100000, 0); 3])[index]
                    .0 = balance.saturating_add_signed(*delta).min(100000);
                self.change_log
                    .country(D::GOVERNMENT | D::SCRIPT | D::MODIFIERS, tag);
            }
            ChangeProvinceName(name) => {
                let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                self.change_province_name(id, name)
                    .map_err(|_| ScriptError::Unavailable)?;
            }
            ChangeTechnologyGroup(group) | ChangeUnitType(group) => {
                self.script_military_group(
                    c.current.country().ok_or(ScriptError::InvalidScope)?,
                    group,
                    matches!(e, ChangeUnitType(_)),
                )
                .ok_or(ScriptError::Unavailable)?;
            }
            RenameCapital(value) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                self.rename_capital(tag, value)
                    .map_err(|_| ScriptError::InvalidScope)?;
            }
            ChangeTradeGoods(value) => {
                let id = c
                    .current
                    .geographic_province(self)
                    .ok_or(ScriptError::InvalidScope)?;
                let p = self
                    .provinces
                    .get_mut(&id)
                    .ok_or(ScriptError::InvalidScope)?;
                p.trade_good = Some(value.clone());
                let owner = p.owner.clone();
                self.change_log.province(
                    D::PROVINCE_ECO | D::TRADE | D::SCRIPT,
                    id,
                    owner.as_deref(),
                );
            }
            RemoveAcceptedCulture(culture) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                self.country_mut(tag)
                    .ok_or(ScriptError::Unavailable)?
                    .accepted_cultures
                    .remove(culture);
                self.change_log
                    .country(D::GOVERNMENT | D::SCRIPT | D::MODIFIERS, tag);
            }
            FreeVassal(r) => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(subject)) = c.resolve(self, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                if self.script_subject_overlord(&subject) != Some(t) {
                    return Err(ScriptError::Unavailable);
                }
                self.script_change(
                    &ScopeContext::country(&subject),
                    &GrantIndependence,
                    date,
                    sink.as_deref_mut(),
                )?;
            }
            DismantleHre => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                if !self.hre.dissolved {
                    self.dissolve_empire();
                    self.court_hook(OnAction::HreDismantled, tag, date);
                }
            }
            ChangeCountryColor(_) | CopyCountryColor(_) | RestoreCountryColor => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let color = match e {
                    ChangeCountryColor(rgb) => Some(*rgb),
                    CopyCountryColor(reference) => {
                        let Some(ScopeTarget::Country(source)) = c.resolve(self, reference) else {
                            return Err(ScriptError::InvalidScope);
                        };
                        let country = self.country(&source).ok_or(ScriptError::InvalidScope)?;
                        let rgb = country
                            .override_color
                            .or_else(|| country.dynamic_meta.as_ref().map(|meta| meta.color_rgb))
                            .or_else(|| self.script_catalog.country_colors.get(&source).copied())
                            .ok_or(ScriptError::Unavailable)?;
                        Some(rgb)
                    }
                    RestoreCountryColor => None,
                    _ => unreachable!(),
                };
                self.set_country_color(tag, color)
                    .map_err(|_| ScriptError::InvalidScope)?;
            }
            OverrideCountryName(_) | RestoreCountryName => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let name = if let OverrideCountryName(key) = e {
                    Some(key.as_str())
                } else {
                    None
                };
                self.set_country_name(tag, name)
                    .map_err(|_| ScriptError::InvalidScope)?;
            }
            UnlockDiplomaticAction(id) => {
                let actor = c.current.country().ok_or(ScriptError::InvalidScope)?;
                if !self.espionage.scripts.contains_key(id) {
                    return Err(ScriptError::Unavailable);
                }
                let mut privileges = self
                    .espionage
                    .privileges
                    .get(actor)
                    .cloned()
                    .unwrap_or_default();
                if privileges.actions.insert(id.clone()) {
                    self.set_covert_privileges(actor, privileges)
                        .map_err(|_| ScriptError::Unavailable)?;
                    self.change_log.country(D::SCRIPT | D::DIPLOMACY, actor);
                }
            }
            CreateGeneral(tradition) => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                self.create_general(t, *tradition);
            }
            AddLibertyDesire(_) | AddTariffValue(_) => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                if let Some(tie) = self.diplomacy.subjects.get_mut(t) {
                    match e {
                        AddLibertyDesire(n) => tie.adjust_liberty_delta(*n),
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
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                self.grant_technology(tag, *branch, *count, date);
                self.modifiers_changed(&c.current);
            }
            AddSailors(_) | AddYearlySailors(_) => {
                let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let (old, cap) = self.sailors(tag);
                let delta = match e {
                    AddSailors(n) => i128::from(*n),
                    AddYearlySailors(n) => {
                        i128::from(*n) * 12 * i128::from(self.monthly_sailors(tag, cap)) / 1000
                    }
                    _ => unreachable!(),
                };
                let new = (i128::from(old) + delta).clamp(0, cap.into()) as u32;
                self.store_sailors(tag, new, cap);
                self.change_log.country(D::SCRIPT | D::MILITARY, tag);
            }
            Alliance(r, _)
            | AddTruce(r)
            | CreateVassal(r)
            | CreateUnion(r)
            | CreateSubject { target: r, .. } => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                if t != other && self.owned_land_provinces(&other).next().is_some() {
                    self.script_relation(t, &other, e, date, sink.as_deref_mut())?;
                }
            }
            AddFavors { who, .. } | AddTrust { who, .. } => {
                let actor = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                if actor == other
                    || !self.is_playable_country(actor)
                    || !self.is_playable_country(&other)
                {
                    return Err(ScriptError::InvalidScope);
                }
                match e {
                    AddFavors { amount_milli, .. } => {
                        let current = self.diplomacy.favors_owed_milli(&other, actor);
                        let next = current.saturating_add(*amount_milli).clamp(0, 100_000);
                        if next == current {
                            return Ok(());
                        }
                        let key = (other.clone(), actor.into());
                        if next == 0 {
                            self.diplomacy.favors_milli.remove(&key);
                        } else {
                            self.diplomacy.favors_milli.insert(key, next);
                        }
                    }
                    AddTrust {
                        value_milli,
                        mutual,
                        ..
                    } => {
                        let changed = self.change_scripted_trust(actor, &other, *value_milli);
                        let reverse =
                            *mutual && self.change_scripted_trust(&other, actor, *value_milli);
                        if !changed && !reverse {
                            return Ok(());
                        }
                    }
                    _ => unreachable!(),
                }
                for tag in [actor, other.as_str()] {
                    self.change_log.country(D::SCRIPT | D::DIPLOMACY, tag);
                }
            }
            HistoricalFriend(who, add) => {
                let observer = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(target)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                if observer == target || self.country(observer).is_none() {
                    return Err(ScriptError::InvalidScope);
                }
                if self.diplomacy.historical_friend(observer, &target) == *add {
                    return Ok(());
                }
                if *add {
                    self.diplomacy.add_historical_friend(observer, &target);
                } else {
                    self.diplomacy
                        .historical_friends
                        .remove(&(observer.into(), target.clone()));
                }
                for tag in [observer, target.as_str()] {
                    self.change_log.country(D::SCRIPT | D::DIPLOMACY, tag);
                }
            }
            JoinWarsOf { who, side } => {
                let country = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(reference)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                self.join_wars_of(country, &reference, *side, date, sink.as_deref_mut());
            }
            WhitePeace(who) => {
                let country = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(enemy)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                self.script_white_peace(country, &enemy, date, sink.as_deref_mut())?;
            }
            ForceCreateMarriage(who) => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                if t != other && self.country(t).is_some() && !self.diplomacy.married(t, &other) {
                    self.diplomacy.add_historical_marriage(t, &other, date);
                    self.initialize_marriages();
                    for tag in [t, other.as_str()] {
                        self.change_log.country(
                            D::SCRIPT | D::DIPLOMACY | D::MONARCH_PWR | D::SUCCESSION,
                            tag,
                        );
                    }
                }
            }
            ChangeSubjectType {
                type_id,
                keep_liberty_desire,
            } => {
                let subject = c.current.country().ok_or(ScriptError::InvalidScope)?;
                if let Some(overlord) = self.script_subject_overlord(subject).map(str::to_owned) {
                    self.script_create_subject(
                        &overlord,
                        subject,
                        type_id,
                        *keep_liberty_desire,
                        date,
                        sink.as_deref_mut(),
                    )?;
                }
            }
            GrantIndependenceKeepingLiberty => return Err(ScriptError::Unavailable),
            GrantIndependence => {
                let subject = c.current.country().ok_or(ScriptError::InvalidScope)?;
                if let Some(overlord) = self.script_subject_overlord(subject).map(str::to_owned) {
                    self.clear_subject_upgrade_effects(subject, date, sink.as_deref_mut())?;
                    if self.script_subject_overlord(subject) != Some(overlord.as_str()) {
                        return Ok(());
                    }
                    self.mark_colonial_independence(subject);
                    self.recall_officers(subject);
                    self.diplomacy.subjects.remove(subject);
                    self.spy_targets_need_review |= !self.espionage.operations.is_empty();
                    self.diplomacy.tributary_overlords.remove(subject);
                    self.diplomacy.annexations.remove(subject);
                    self.reconcile_subject_missionaries(subject);
                    self.prune_invalid_rivals();
                    self.settle_armies_after_passage_loss([&overlord, subject], date);
                    self.script_diplomacy_changed(&overlord, subject);
                    self.change_log.mark(D::CELESTIAL);
                }
            }
            SubtractVariable(name, value) => {
                let current = state.variable(&c.current, name);
                let result = current.saturating_sub(state.operand(&c.current, value));
                if current != result {
                    state.update_variable(
                        &c.current,
                        name,
                        VariableOp::Set,
                        &VariableOperand::Literal(result),
                    );
                    self.change_log.mark(D::SCRIPT);
                }
            }
            Variable(name, op, value) => {
                state.update_variable(&c.current, name, *op, value);
                self.change_log.mark(D::SCRIPT);
            }
            SpawnCenterOfRevolution | RemoveCenterOfRevolution | SetRevolutionInProvince(_) => {
                let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                self.script_revolution_province(id, e, date)
                    .map_err(|_| ScriptError::Unavailable)?;
            }
            DefineRuler(def) => self.define_script_ruler(c, def, date, sink)?,
            TransferHeir(source) => self.transfer_script_heir(c, source, date)?,
            KillRuler | KillHeir | SetRevolutionTarget(_) | AddRevolutionaryZeal(_) => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                self.script_revolution_country(t, e, date)
                    .map_err(|_| ScriptError::Unavailable)?;
                if matches!(e, KillHeir) {
                    self.expire_leaders(date);
                    self.change_log.country(D::MONARCH_PWR | D::SCRIPT, t);
                }
            }
            SetGlobalFlag(f) | ClrGlobalFlag(f) => {
                if matches!(e, SetGlobalFlag(_)) {
                    state.global_flag_dates.entry(f.clone()).or_insert(date);
                } else {
                    state.global_flag_dates.remove(f);
                }
                flag(&mut state.global_flags, f, matches!(e, SetGlobalFlag(_)));
                self.prune_celestial();
                self.change_log.mark(D::SCRIPT)
            }
            AddModifier {
                id,
                duration,
                hidden,
            } => {
                if Self::reserved_settlement_modifier(id)
                    || !self.script_catalog.modifiers.contains_key(id)
                {
                    return Err(ScriptError::Unavailable);
                }
                let expires_on = duration
                    .map(|d| date.checked_add_days(d).ok_or(ScriptError::InvalidDate))
                    .transpose()?;
                let list = match &c.current {
                    ScopeTarget::Country(t) => {
                        // 同一来源也可能改变港口本地乘率，必须在生效前展开旧的省略行。
                        if self.script_catalog.modifiers[id].values.keys().any(|key| {
                            matches!(
                                key,
                                ModifierKey::GlobalSailors | ModifierKey::GlobalSailorsModifier
                            )
                        }) && !self.naval.sailors.contains_key(t)
                        {
                            let available = self.sailors(t).0;
                            self.naval.sailors.insert(t.clone(), available);
                        }
                        self.script_state
                            .country_modifiers
                            .entry(t.clone())
                            .or_default()
                    }
                    ScopeTarget::Province(p) => {
                        self.script_state.province_modifiers.entry(*p).or_default()
                    }
                };
                let modifier = TimedModifier {
                    id: id.clone(),
                    expires_on,
                    hidden: *hidden,
                };
                // 同一来源同一到期日重复添加没有实际收益，不能仅凭脏标记消耗一次互动。
                if list.contains(&modifier) {
                    return Ok(());
                }
                list.retain(|m| m.id != *id);
                list.push(modifier);
                self.modifiers_changed(&c.current);
                if let Some(tag) = c.current.country() {
                    let _ = self.reconcile_policies_with_events(
                        tag,
                        date,
                        crate::PolicyChangeReason::Ineligible,
                        None,
                        sink.as_deref_mut(),
                    );
                }
            }
            RemoveModifier(id) => {
                if Self::reserved_settlement_modifier(id) {
                    return Err(ScriptError::Unavailable);
                }
                let removed = match &c.current {
                    ScopeTarget::Country(t) => remove_modifier(&mut state.country_modifiers, t, id),
                    ScopeTarget::Province(p) => {
                        remove_modifier(&mut state.province_modifiers, p, id)
                    }
                };
                if removed {
                    self.modifiers_changed(&c.current);
                    if let Some(tag) = c.current.country() {
                        let _ = self.reconcile_policies_with_events(
                            tag,
                            date,
                            crate::PolicyChangeReason::Ineligible,
                            None,
                            sink.as_deref_mut(),
                        );
                    }
                }
            }
            AddCore(r) | RemoveCore(r) | AddClaim(r) | AddPermanentClaim(r) | RemoveClaim(r) => {
                let Some(other) = c.resolve(self, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                let (Some(p), Some(t)) = (
                    c.current.province().or(other.province()),
                    c.current.country().or(other.country()),
                ) else {
                    return Err(ScriptError::InvalidScope);
                };
                if !self.is_active_land(p) {
                    return Ok(());
                }
                if matches!(e, AddCore(_) | RemoveCore(_)) {
                    self.set_province_core(p, t, matches!(e, AddCore(_)))
                } else if matches!(e, RemoveClaim(_)) {
                    let mut removed = false;
                    let diplomacy = &mut *self.diplomacy;
                    for claims in [&mut diplomacy.claims, &mut diplomacy.permanent_claims] {
                        if let Some(ids) = claims.get_mut(t) {
                            removed |= ids.remove(&p);
                            if ids.is_empty() {
                                claims.remove(t);
                            }
                        }
                    }
                    if !removed {
                        return Ok(());
                    }
                    self.spy_targets_need_review |= !self.espionage.operations.is_empty();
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
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                if t != other {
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
            AddNamedOpinion {
                who,
                id,
                months,
                reverse,
            } => {
                let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(other)) = c.resolve(self, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                let (observer, target) = if *reverse {
                    (other.as_str(), t)
                } else {
                    (t, other.as_str())
                };
                self.add_named_opinion(observer, target, id, date, date, *months);
            }
            CedeProvince(r) => {
                let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                let Some(ScopeTarget::Country(t)) = c.resolve(self, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                if self.is_active_land(id) {
                    self.transfer_script_province(id, &t, false, date, sink.as_deref_mut());
                    self.change_log.province(
                        D::SCRIPT | D::MAP_CONTROL | D::PROVINCE_ECO,
                        id,
                        Some(&t),
                    )
                }
            }
            ChurchAspect(action) => self.execute_aspect(
                c.current.country().ok_or(ScriptError::InvalidScope)?,
                action.clone(),
                None,
                date,
                None,
                sink,
            )?,
            AddPapalInfluence(_) | AddPatriarchAuthority(_) | AddFaithResource { .. } => {
                let tag = c.current.country().ok_or(FaithBlock::InvalidScope)?;
                self.script_faith_write(tag, e)?;
            }
            ChangeReligion(religion) => {
                self.validate_script_religion(religion)?;
                match &c.current {
                    ScopeTarget::Country(tag) => {
                        self.change_state_religion(
                            tag,
                            religion,
                            date,
                            FaithChangeOrigin::Script,
                            sink.as_deref_mut(),
                        )?;
                    }
                    ScopeTarget::Province(id) => {
                        self.script_set_province_religion(*id, religion)?
                    }
                }
            }
            ChangeReligionScoped(reference) => {
                let target = c.resolve(self, reference).ok_or(FaithBlock::InvalidScope)?;
                let religion = match target {
                    ScopeTarget::Country(tag) => self
                        .country(&tag)
                        .and_then(|country| country.religion.clone()),
                    ScopeTarget::Province(id) => self
                        .province(id)
                        .and_then(|province| province.religion.clone()),
                }
                .filter(|religion| !religion.is_empty())
                .ok_or(FaithBlock::InvalidValue)?;
                self.validate_script_religion(&religion)?;
                match &c.current {
                    ScopeTarget::Country(tag) => {
                        self.change_state_religion(
                            tag,
                            &religion,
                            date,
                            FaithChangeOrigin::Script,
                            sink,
                        )?;
                    }
                    ScopeTarget::Province(id) => {
                        self.script_set_province_religion(*id, &religion)?
                    }
                }
            }
            InvalidFaithEffect(_) => return Err(ScriptError::Faith(FaithBlock::InvalidValue)),
            _ => match &c.current {
                ScopeTarget::Country(t) => self.apply_country_effect(t, e, date)?,
                ScopeTarget::Province(p) => self.script_province_change(*p, e, date)?,
            },
        }
        Ok(())
    }

    /// Run on the conversion candidate only. Unknown conditions and unsupported
    /// writes are errors only when execution reaches them.
    pub(super) fn run_trade_conversion_hook(
        &mut self,
        id: u32,
        tag: &str,
        date: GameDate,
        humans: &[&str],
    ) -> Result<(), ScriptError> {
        use crate::religion::resources::PropagationAction;
        use crate::tradition::{Branch, TraditionSource};
        let catalog = self.script_catalog.clone();
        let rule = catalog
            .faith_rules
            .propagate_religion
            .as_ref()
            .ok_or(ScriptError::Unavailable)?;
        let mut scope = ScopeContext::new(ScopeTarget::Province(id));
        scope.from = ScopeTarget::Country(tag.into());
        for branch in &rule.on_convert {
            if branch
                .company_region
                .as_ref()
                .is_some_and(|r| self.trade_company_region(id) != Some(r.as_str()))
            {
                continue;
            }
            match Evaluator::new(self, date, Some(humans)).eval_tri(&scope, &branch.limit) {
                TriBool::False => continue,
                TriBool::Unknown => return Err(FaithBlock::UnknownCondition.into()),
                TriBool::True => {}
            }
            if let Some(expected) = branch.defender
                && self
                    .is_defender_of_faith(tag)
                    .map_err(|_| FaithBlock::UnknownCondition)?
                    != expected
            {
                continue;
            }
            for action in &branch.actions {
                match action {
                    PropagationAction::Script(effect) => {
                        self.trade_conversion_effect(&scope, effect, date, humans)?
                    }
                    PropagationAction::FromNavyTradition(amount) => {
                        self.change_tradition(
                            tag,
                            Branch::Navy,
                            *amount,
                            TraditionSource::Script,
                            date,
                        )
                        .ok_or(ScriptError::InvalidScope)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn trade_conversion_effect(
        &mut self,
        scope: &ScopeContext,
        effect: &EffectStmt,
        date: GameDate,
        humans: &[&str],
    ) -> Result<(), ScriptError> {
        use EffectStmt::*;
        let mut nested = scope.clone();
        let effects = match effect {
            Scope(reference, body) => {
                let target = scope
                    .resolve(self, reference)
                    .ok_or(ScriptError::InvalidScope)?;
                nested = scope.enter(target).ok_or(ScriptError::StepLimit)?;
                body
            }
            If {
                branches,
                otherwise,
            } => {
                let mut chosen = otherwise;
                for (limit, body) in branches {
                    match Evaluator::new(self, date, Some(humans)).eval_tri(scope, limit) {
                        TriBool::False => continue,
                        TriBool::Unknown => return Err(FaithBlock::UnknownCondition.into()),
                        TriBool::True => {
                            chosen = body;
                            break;
                        }
                    }
                }
                chosen
            }
            AddModifier { id, .. }
                if !self
                    .script_catalog
                    .modifiers
                    .get(id)
                    .is_some_and(|def| def.invalid_keys.is_empty())
                    || self.script_catalog.ambiguous_modifiers.contains(id) =>
            {
                return Err(ScriptError::Unavailable);
            }
            Variable(..) | AddFaithResource { .. } | AddModifier { .. } => {
                return self.script_change(scope, effect, date, None);
            }
            ScheduleEvent { id, .. } if self.script_catalog.events.contains_key(id) => {
                return self.diplomatic_script_effects(
                    &mut nested,
                    std::slice::from_ref(effect),
                    date,
                    Some(humans),
                    None,
                );
            }
            _ => return Err(FaithBlock::UnsupportedEffect.into()),
        };
        for effect in effects {
            self.trade_conversion_effect(&nested, effect, date, humans)?;
        }
        Ok(())
    }

    fn validate_script_religion(&self, religion: &str) -> Result<(), ScriptError> {
        self.validate_script_religion_target(religion)
            .map_err(ScriptError::Faith)
    }

    /// Inapplicable script gains are no-ops. Never infer inapplicability from a
    /// failed payment or resource lookup: those can also signal invalid rules.
    fn script_faith_write(&mut self, tag: &str, effect: &EffectStmt) -> Result<(), ScriptError> {
        use EffectStmt::*;
        let country = self.country(tag).ok_or(FaithBlock::UnknownCountry)?;
        if !self.is_playable_country(tag) {
            return Err(FaithBlock::Inactive.into());
        }
        let religion = country
            .religion
            .as_deref()
            .ok_or(FaithBlock::UnknownReligion)?;
        let features = || {
            self.script_catalog
                .faith_rules
                .feature(religion)
                .ok_or(FaithBlock::UnknownReligion)
        };
        match effect {
            AddPapalInfluence(delta) => {
                // The papacy has its own registered religion, independent of
                // the optional resource catalog used by the other switches.
                self.validate_script_religion(religion)?;
                if self.papacy_rules.religion.is_empty() || self.papacy_rules.papal_tag.is_empty() {
                    return Err(FaithBlock::UnsupportedRule.into());
                }
                if self.catholic(tag) {
                    let slot = self.papacy.countries.entry(tag.into()).or_default();
                    slot.influence_milli = slot
                        .influence_milli
                        .saturating_add_signed(*delta)
                        .min(self.papacy_rules.max_papal_influence_milli);
                    self.change_log.country(D::PAPACY, tag);
                }
            }
            AddPatriarchAuthority(_) => {
                let feature = features()?;
                if feature.invalid_keys.iter().any(|k| k == "has_patriarchs") {
                    return Err(FaithBlock::UnsupportedRule.into());
                }
                if feature.special_switches.get("has_patriarchs") == Some(&true) {
                    return Err(FaithBlock::UnsupportedEffect.into());
                }
            }
            AddFaithResource { kind, delta_micro } => {
                let feature = features()?;
                if feature.has_switch_conflict()
                    || feature.support.status == crate::FaithSupportStatus::Blocked
                {
                    return Err(FaithBlock::UnsupportedRule.into());
                }
                if feature.switch_state(*kind) == crate::FaithSwitchState::Yes {
                    self.script_adjust_faith_resource(tag, *kind, *delta_micro)?;
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn script_adjust_faith_resource(
        &mut self,
        tag: &str,
        kind: FaithResourceKind,
        delta_micro: i64,
    ) -> Result<(), ScriptError> {
        let plan = self.plan_faith_change(
            tag,
            kind,
            delta_micro,
            FaithChangeMode::Adjust,
            FaithChangeCause::Script,
        )?;
        self.install_faith_state(&plan, FaithChangeCause::Script)?;
        Ok(())
    }

    fn script_set_province_religion(&mut self, id: u32, religion: &str) -> Result<(), ScriptError> {
        let Some(province) = self.provinces.get(&id) else {
            return Err(ScriptError::Faith(FaithBlock::InvalidScope));
        };
        if province.kind != crate::ProvinceKind::Land {
            return Err(ScriptError::Faith(FaithBlock::InvalidScope));
        }
        if let Some(project) = &province.conversion {
            self.clear_conversion(id, &project.country.clone());
        }
        self.provinces.get_mut(&id).unwrap().religion = Some(religion.to_owned());
        self.release_changed_propagation_targets();
        self.maintain_cardinals(false);
        self.change_log.province(
            D::SCRIPT | D::PROVINCE_ECO | D::MODIFIERS | D::TREASURY | D::MANPOWER,
            id,
            self.provinces[&id].owner.as_deref(),
        );
        Ok(())
    }

    fn script_relation(
        &mut self,
        t: &str,
        other: &str,
        e: &EffectStmt,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        use EffectStmt::*;
        let key = crate::diplomacy::alliance_key(t, other);
        match e {
            Alliance(_, false) => {
                if !self.diplomacy.alliances.remove(&key) {
                    return Ok(());
                }
                self.settle_armies_after_passage_loss([t, other], date);
            }
            _ if self.at_war(t, other) => return Ok(()),
            Alliance(_, true) => {
                if self.diplomacy.subject_pair(t, other) {
                    return Ok(());
                }
                self.diplomacy.alliance_cooldowns.remove(&key);
                self.diplomacy.add_alliance(t, other);
                self.prune_invalid_rivals();
            }
            CreateVassal(_) => {
                if self.script_subject_overlord(other).is_none() {
                    return self.script_create_subject(t, other, "vassal", false, date, sink);
                }
                return Ok(());
            }
            CreateUnion(_) => {
                return self.script_create_subject(t, other, "personal_union", false, date, sink);
            }
            CreateSubject {
                type_id,
                keep_liberty_desire,
                ..
            } => {
                return self.script_create_subject(
                    t,
                    other,
                    type_id,
                    *keep_liberty_desire,
                    date,
                    sink,
                );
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
            _ => return Ok(()),
        }
        self.script_diplomacy_changed(t, other);
        Ok(())
    }

    fn script_subject_overlord(&self, subject: &str) -> Option<&str> {
        self.diplomacy
            .subject(subject)
            .map(|tie| tie.overlord.as_str())
            .or_else(|| self.diplomacy.tributary_overlord(subject))
    }

    fn script_create_subject(
        &mut self,
        overlord: &str,
        subject: &str,
        type_id: &str,
        keep_liberty_desire: bool,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        if matches!(type_id, "" | "default")
            || overlord == subject
            || self
                .script_subject_overlord(subject)
                .is_some_and(|old| old != overlord)
            || self.diplomacy.subject_group_contains(overlord, subject)
        {
            return Ok(());
        }
        let previous = self.diplomacy.subject(subject);
        if previous.is_some_and(|old| old.script_type_id() == type_id)
            || (type_id == "tributary_state"
                && self.diplomacy.tributary_overlord(subject).is_some())
        {
            return Ok(());
        }
        let fallback_kind = crate::SubjectKind::from_script_name(type_id)
            .filter(|kind| kind.script_id() == type_id);
        if type_id == "tributary_state" {
            if self.diplomacy.subject(overlord).is_some()
                || self.diplomacy.tributary_overlord(overlord).is_some()
                || self
                    .diplomacy
                    .tributary_overlords
                    .values()
                    .any(|tag| tag == subject)
            {
                return Ok(());
            }
        } else if fallback_kind.is_none()
            && !self.diplomacy_rules.subject_types.contains_key(type_id)
        {
            return Ok(());
        }
        let established_on = previous.and_then(|old| old.established_on).unwrap_or(date);
        let previous_desire = keep_liberty_desire
            .then(|| self.liberty_desire(subject))
            .flatten();
        self.clear_subject_upgrade_effects(subject, date, sink)?;
        if self
            .script_subject_overlord(subject)
            .is_some_and(|old| old != overlord)
            || self.diplomacy.subject_group_contains(overlord, subject)
        {
            return Ok(());
        }
        let had_officers = self
            .diplomacy
            .subject(subject)
            .is_some_and(|tie| tie.officers);
        if type_id == "tributary_state" {
            let previous = self.diplomacy.subjects.remove(subject);
            if !self.diplomacy.add_opening_tributary(overlord, subject) {
                if let Some(previous) = previous {
                    self.diplomacy.subjects.insert(subject.to_owned(), previous);
                }
                return Ok(());
            }
            if previous.is_some() {
                self.spy_targets_need_review |= !self.espionage.operations.is_empty();
                self.settle_armies_after_passage_loss([overlord, subject], date);
            }
        } else if let Some(rules) = self.diplomacy_rules.subject_types.get(type_id) {
            self.diplomacy
                .add_subject_type_since(overlord, subject, rules, Some(established_on));
        } else if let Some(kind) = fallback_kind {
            self.diplomacy
                .add_subject_since(overlord, subject, kind, Some(established_on));
        } else {
            return Ok(());
        }
        self.diplomacy.annexations.remove(subject);
        self.reconcile_subject_missionaries(subject);
        if had_officers {
            self.clamp_country_army_morale(subject);
            self.change_log.country(D::MILITARY | D::MODIFIERS, subject);
            self.change_log.country(D::TREASURY, overlord);
        }
        if let Some(previous) = previous_desire {
            self.restore_script_liberty(subject, previous);
        }
        self.diplomacy
            .alliances
            .remove(&crate::diplomacy::alliance_key(overlord, subject));
        self.prune_invalid_rivals();
        self.script_diplomacy_changed(overlord, subject);
        self.change_log.mark(D::CELESTIAL);
        self.refresh_great_powers(date);
        self.reconcile_defender_of_faith_for_country(subject, date);
        Ok(())
    }

    pub(crate) fn restore_script_liberty(&mut self, subject: &str, previous: u8) {
        if let Some(current) = self.liberty_desire(subject)
            && let Some(tie) = self.diplomacy.subjects.get_mut(subject)
        {
            tie.liberty_delta = i16::from(previous) - i16::from(current);
        }
    }

    fn script_diplomacy_changed(&mut self, t: &str, other: &str) {
        self.sync_shared_sight(t, other);
        for tag in [t, other] {
            self.change_log
                .country(D::SCRIPT | D::DIPLOMACY | D::MONARCH_PWR | D::TREASURY, tag);
        }
    }

    /// 按执行到此处的实际月收入增减国库，`years` 为千分之一年。批次账本仅替代贸易分账。
    pub(crate) fn script_years_of_income(
        &mut self,
        t: &str,
        years: i32,
        ledger: Option<&super::TradeLedger>,
    ) {
        let monthly = self
            .estimated_monthly_budget::<false>(t, || {
                ledger.map_or_else(|| self.trade_income(t), |batch| batch.income(self, t))
            })
            .unwrap()
            .total_income();
        let amount = monthly * Money::from(12) * Money::new(years.into(), 3);
        self.countries.get_mut(t).unwrap().finances.refund(amount);
        self.change_log.country(D::TREASURY | D::SCRIPT, t);
    }

    pub(super) fn script_country_change(&mut self, t: &str, e: &EffectStmt, date: GameDate) {
        self.apply_country_effect(t, e, date)
            .expect("native country effect");
    }

    fn apply_country_effect(
        &mut self,
        t: &str,
        e: &EffectStmt,
        date: GameDate,
    ) -> Result<(), ScriptError> {
        use EffectStmt::*;
        if let AddYearsOfIncome(n) = e {
            self.script_years_of_income(t, *n, None);
            return Ok(());
        }
        if matches!(
            e,
            AddSubjectsDevelopmentDucats(_) | AddSubjectsDevelopmentManpower(_)
        ) {
            let development = self
                .direct_subject_development(t, date)
                .map(|(_, value)| value)
                .sum();
            let grant = e.subject_grant(development)?;
            // 零收益不产生变更，也不妨碍同一效果链继续发放限时修正。
            if grant.ducats_milli != 0 {
                return self.apply_country_effect(t, &AddTreasury(grant.ducats_milli), date);
            }
            if grant.manpower != 0 {
                return self.apply_country_effect(t, &AddManpower(grant.manpower), date);
            }
            return Ok(());
        }
        let men = if let AddYearlyManpower(n) = e {
            (i128::from(self.country_manpower(t).unwrap().monthly_recovery) * 12 * i128::from(*n)
                / 1000)
                .clamp(i64::MIN.into(), i64::MAX.into()) as i64
        } else {
            0
        };
        if matches!(e, AddLegitimacy(_)) && self.uses_meritocracy(t) {
            return Ok(());
        }
        if let SetCountryFlag(f) | ClrCountryFlag(f) = e {
            // 开局旗标可能没有日期，跨日重设也要更新日期。空行在清除时仍须移除。
            let dates = self.script_state.country_flag_dates.get(t);
            let flags = || self.script_state.country_flags.get(t);
            if matches!(e, SetCountryFlag(_)) {
                if dates.and_then(|row| row.get(f)) != Some(&date)
                    || !flags().is_some_and(|row| row.contains(f))
                {
                    let state = &mut *self.script_state;
                    state.country_flag_dates.row(t).insert(f.clone(), date);
                    state.country_flags.row(t).insert(f.clone());
                }
            } else if dates.is_some_and(|row| row.is_empty() || row.contains_key(f))
                || flags().is_some_and(|row| row.is_empty() || row.contains(f))
            {
                let state = &mut *self.script_state;
                if let Some(row) = state.country_flag_dates.get_mut(t) {
                    row.remove(f);
                    if row.is_empty() {
                        state.country_flag_dates.remove(t);
                    }
                }
                if let Some(row) = state.country_flags.get_mut(t) {
                    row.remove(f);
                    if row.is_empty() {
                        state.country_flags.remove(t);
                    }
                }
            }
            self.change_log.country(D::SCRIPT, t);
            return Ok(());
        }
        let a = self.countries.get_mut(t).unwrap();
        let pool = &mut a.monarch_power;
        let d = match e {
            AddTreasury(n) => {
                a.finances.refund(Money::new(*n, 3));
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
                D::MODIFIERS
                    | D::TREASURY
                    | D::GOVERNMENT_MECHANICS
                    | D::FAITH
                    | D::INSTITUTIONS
                    | D::REBELS
            }
            AddPrestige(n) => {
                a.add_prestige_milli(*n);
                super::politics::prestige_domains()
            }
            AddLegitimacy(n) => {
                a.add_legitimacy_milli(*n);
                D::MODIFIERS | D::DIPLOMACY
            }
            AddWarExhaustion(n) => {
                a.war_exhaustion_milli = n
                    .saturating_add(a.war_exhaustion_milli.into())
                    .clamp(0, i32::from(crate::country::MAX_WAR_EXHAUSTION_MILLI))
                    as u16;
                super::politics::war_exhaustion_domains() | D::MILITARY
            }
            AddManpower(_) | AddYearlyManpower(_) => {
                let n = if let AddManpower(n) = e { *n } else { men };
                let m = a.manpower.as_mut().ok_or(ScriptError::InvalidScope)?;
                m.available = m.available.saturating_add_signed(n);
                D::MANPOWER
            }
            ChangePrimaryCulture(x) | AddAcceptedCulture(x) => {
                self.change_sailor_capacity(t, |w| {
                    let country = w.countries.get_mut(t).unwrap();
                    if matches!(e, ChangePrimaryCulture(_)) {
                        country.primary_culture = Some(x.clone());
                    } else {
                        country.accepted_cultures.insert(x.clone());
                    }
                });
                D::MODIFIERS | D::PROVINCE_ECO | D::TREASURY | D::MANPOWER | D::REBELS
            }
            _ => return Err(ScriptError::InvalidScope),
        };
        if matches!(e,AddPrestige(n) if *n<0) {
            self.clamp_country_army_morale(t);
        }
        self.change_log.country(d | D::SCRIPT, t);
        Ok(())
    }

    fn script_province_change(
        &mut self,
        id: u32,
        e: &EffectStmt,
        date: GameDate,
    ) -> Result<(), ScriptError> {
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
            _ if p.kind != crate::ProvinceKind::Land => return Err(ScriptError::InvalidScope),
            AddInstitutionEmbracement { which, value_milli } => {
                if !self
                    .institution_rules
                    .definitions
                    .iter()
                    .any(|d| d.id == *which)
                {
                    return Err(ScriptError::Unavailable);
                }
                self.institutions.advance(id, which, *value_milli);
                domains.insert(D::INSTITUTIONS);
            }
            AddBaseTax(n) | AddBaseProduction(n) | AddBaseManpower(n) => {
                if p.infrastructure.is_some() {
                    domains.insert(D::MODIFIERS | D::MANPOWER | D::CONSTRUCTION | D::TREASURY);
                }
                let owner = p.owner.clone();
                let stock = if p.infrastructure.is_some() && self.port_sea(id).is_some() {
                    owner.as_deref().map(|tag| self.sailors(tag).0)
                } else {
                    None
                };
                let d = &mut self.provinces.get_mut(&id).unwrap().development;
                let x = match e {
                    AddBaseTax(_) => &mut d.tax,
                    AddBaseProduction(_) => &mut d.production,
                    _ => &mut d.manpower,
                };
                *x = Some(x.unwrap_or_default().saturating_add_signed(*n).max(1));
                self.reindex_owned_land();
                if let Some(tag) = owner {
                    if let Some(available) = stock {
                        self.preserve_sailors(&tag, available);
                    }
                    self.rescore_great_power(&tag, date);
                }
                domains.insert(D::TRADE | D::MILITARY)
            }
            AddLocalAutonomy(n) => {
                self.adjust_local_autonomy_no_authority(id, *n);
            }
            ChangeCulture(x) => {
                let change = |w: &mut Self| {
                    let p = w.provinces.get_mut(&id).unwrap();
                    p.culture = Some(x.clone());
                    p.culture_conversion = None;
                };
                if let Some(owner) = p.owner.clone() {
                    self.change_sailor_capacity(&owner, change);
                } else {
                    change(self);
                }
                domains.insert(D::REBELS);
                self.culture_conversions.remove(&id);
            }
            AddBuilding(x) | RemoveBuilding(x) => {
                if matches!(e, AddBuilding(_)) {
                    let Some(next) = self.province_after_building(id, x) else {
                        return Ok(());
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
            _ => return Err(ScriptError::InvalidScope),
        }
        self.change_log
            .province(domains, id, self.provinces[&id].owner.as_deref());
        Ok(())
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
