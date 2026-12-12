// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierBreakdown, ModifierEntry,
    ModifierKey, ModifierScope, ModifierSource, Money, OpinionModifier, OpinionModifierKind,
    script::*,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

impl World {
    pub fn with_script_catalog(mut self, catalog: impl Into<Arc<ScriptCatalog>>) -> Self {
        self.script_catalog = catalog.into();
        self.script_index = Arc::new(ScriptIndex::new(&self.script_catalog));
        self
    }

    pub fn with_initial_country_flags(mut self, flags: BTreeMap<String, BTreeSet<String>>) -> Self {
        self.script_state.country_flags = flags;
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

    pub(super) fn timed_local(&self, id: u32, k: ModifierKey) -> ModifierBreakdown {
        let mut a = ModifierAccumulator::new(k);
        if !self.script_state.country_modifiers.is_empty()
            && let Some(t) = self.province(id).and_then(|p| p.owner.as_ref())
        {
            self.collect_timed_country_modifiers(t, k, &mut a)
        }
        self.collect_timed_province_modifiers(id, k, &mut a);
        a.finish()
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
    }

    fn modifiers_changed(&mut self, t: &ScopeTarget) {
        let domains = D::SCRIPT
            | D::MODIFIERS
            | D::TREASURY
            | D::MANPOWER
            | D::MILITARY
            | D::PROVINCE_ECO
            | D::TRADE;
        match t {
            ScopeTarget::Country(tag) => {
                self.change_log.country(domains, tag);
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
                    // Claims in the diplomacy model have no expiration.
                    self.diplomacy.claims.entry(t.into()).or_default().insert(p);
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
            _ => match &c.current {
                ScopeTarget::Country(t) => self.script_country_change(t, e),
                ScopeTarget::Province(p) => self.script_province_change(*p, e),
            },
        }
        Ok(())
    }

    fn script_country_change(&mut self, t: &str, e: &EffectStmt) {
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
            AddStability(n) => {
                a.stability = n.saturating_add(a.stability.into()).clamp(-3, 3) as i8;
                D::MODIFIERS | D::TREASURY
            }
            AddPrestige(n) => {
                a.prestige = n.saturating_add(a.prestige.into()).clamp(-100, 100) as i8;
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
            ChangeReligion(x) | ChangePrimaryCulture(x) | AddAcceptedCulture(x) => {
                match e {
                    ChangeReligion(_) => a.religion = Some(x.clone()),
                    ChangePrimaryCulture(_) => a.primary_culture = Some(x.clone()),
                    _ => {
                        a.accepted_cultures.insert(x.clone());
                    }
                }
                D::MODIFIERS | D::PROVINCE_ECO | D::TREASURY
            }
            _ => return,
        };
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
            ChangeReligion(x) => {
                p.religion = Some(x.clone());
                p.conversion = None;
                self.conversions.remove(&id);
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
