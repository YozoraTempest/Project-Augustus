// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Command, DirtyDomains as D, EventKind, EventSink, GameDate, HreError as E, HreReformDef,
    HreReformTrack, SubjectKind, World, events::emit, hre,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

mod revoke;
pub(super) use revoke::REVOKED;

impl World {
    pub(super) fn imperial_reforms(&self) -> &[HreReformDef] {
        match self.hre.reform_track {
            HreReformTrack::Standard => &self.hre_rules.nodlc_reforms,
            HreReformTrack::Emperor => &self.hre_rules.emperor_reforms,
        }
    }
    pub(super) fn enacted(&self) -> impl Iterator<Item = &HreReformDef> {
        self.imperial_reforms()
            .iter()
            .filter(|r| self.hre.enacted_reforms.contains(&r.id))
    }
    fn eligible_emperor(&self, t: &str) -> bool {
        let Some(f) = self.country(t).and_then(|c| c.religion.as_ref()) else {
            return false;
        };
        self.owned_land_provinces(t).next().is_some()
            && t != self.papacy_rules.papal_tag
            && !self.hre.free_cities.contains(t)
            && self.diplomacy.subject(t).is_none()
            && (f == &self.hre.dominant_religion
                || self.hre.religion_treaty
                    && self
                        .religion_rules
                        .faiths
                        .get(f)
                        .is_some_and(|faith| faith.group == "christian"))
    }
    pub(super) fn best_vote(&self, t: &str) -> Option<String> {
        self.country_tags()
            .filter(|c| self.eligible_emperor(c))
            .min_by_key(|c| (Reverse(hre::elector_vote_score(self, t, c).0), *c))
            .cloned()
    }
    pub(crate) fn dissolve_empire(&mut self) {
        self.hre = crate::HreState {
            dissolved: true,
            ..Default::default()
        };
        let ids: Vec<_> = self
            .province_entries()
            .filter_map(|(&id, p)| p.hre.then_some(id))
            .collect();
        for id in ids {
            self.set_in_empire(id, false);
        }
        self.change_log
            .mark(D::HRE | D::DIPLOMACY | D::MODIFIERS | D::MAP_CONTROL);
    }
    pub(super) fn hold_imperial_election(&mut self, date: GameDate, sink: Option<&mut EventSink>) {
        let previous = self.hre.emperor.clone();
        let mut winner = previous
            .clone()
            .filter(|t| self.hre.inheritable && self.owned_land_provinces(t).next().is_some());
        if winner.is_none() {
            let mut votes = BTreeMap::<String, usize>::new();
            for e in self.hre.electors.clone() {
                if !self.is_hre_member(&e) {
                    continue;
                }
                if let Some(c) = self
                    .hre
                    .elector_votes
                    .get(&e)
                    .filter(|c| self.eligible_emperor(c))
                    .cloned()
                    .or_else(|| self.best_vote(&e))
                {
                    self.hre.elector_votes.insert(e, c.clone());
                    *votes.entry(c).or_default() += 1;
                }
            }
            winner = votes
                .keys()
                .min_by_key(|c| {
                    (
                        Reverse(votes[*c]),
                        previous.as_ref() != Some(*c),
                        Reverse(self.countries[*c].prestige_milli),
                        *c,
                    )
                })
                .cloned()
                .or_else(|| {
                    self.country_tags()
                        .find(|t| self.eligible_emperor(t))
                        .cloned()
                });
        }
        let Some(emperor) = winner else {
            self.dissolve_empire();
            return;
        };
        if previous.as_ref() == Some(&emperor) {
            self.adjust_authority(10_000);
        }
        self.hre.emperor = Some(emperor.clone());
        self.change_log.mark(D::HRE | D::MODIFIERS | D::DIPLOMACY);
        emit(sink, date, || EventKind::EmperorElected {
            previous,
            emperor,
        });
    }
    fn adjust_authority(&mut self, delta: i32) {
        self.hre.authority_milli = self
            .hre
            .authority_milli
            .saturating_add(delta)
            .clamp(0, 100_000);
        self.change_log.mark(D::HRE);
    }
    fn eligible_free_city(&self, tag: &str) -> bool {
        self.hre.emperor.as_deref() != Some(tag)
            && !self.hre.electors.contains(tag)
            && self.is_hre_member(tag)
            && self.owned_land[tag].len() <= self.hre_rules.max_provinces_free_city
            && self.diplomacy.subject(tag).is_none()
    }

    pub(crate) fn active_free_cities(&self) -> impl Iterator<Item = &String> {
        self.hre
            .free_cities
            .iter()
            .filter(|tag| self.eligible_free_city(tag))
    }

    fn prune_offices(&mut self) {
        let members: BTreeSet<_> = self.hre_members().into_iter().map(str::to_owned).collect();
        let office_counts = |h: &crate::HreState| {
            (
                h.electors.len(),
                h.elector_votes.len(),
                h.vote_cooldowns.len(),
                h.free_cities.len(),
            )
        };
        let before = office_counts(&self.hre);
        self.hre.electors.retain(|t| members.contains(t));
        self.hre
            .elector_votes
            .retain(|t, _| self.hre.electors.contains(t));
        self.hre
            .vote_cooldowns
            .retain(|t, _| self.hre.electors.contains(t));
        let mut cities = std::mem::take(&mut self.hre.free_cities);
        cities.retain(|tag| self.eligible_free_city(tag));
        self.hre.free_cities = cities;
        if office_counts(&self.hre) != before {
            self.change_log.mark(D::HRE | D::MODIFIERS | D::DIPLOMACY);
        }
    }
    pub(crate) fn settle_hre(&mut self, date: GameDate, sink: Option<&mut EventSink>) {
        self.refresh_imperial_offices(date, sink);
        if self.hre.emperor.is_some() {
            self.adjust_authority(hre::monthly_imperial_authority_milli(self).0);
        }
    }
    pub(super) fn refresh_imperial_offices(
        &mut self,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        if self.hre.dissolved || self.hre.emperor.is_none() {
            return;
        }
        self.prune_offices();
        if self
            .hre
            .emperor
            .as_deref()
            .is_some_and(|t| !self.is_hre_member(t))
        {
            self.hold_imperial_election(date, sink);
        }
    }
    pub(crate) fn imperial_order(
        &mut self,
        cmd: Command,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        use Command::*;
        if self.hre.dissolved || self.hre.emperor.is_none() {
            return Err(E::Dissolved);
        }
        let t = cmd.actor_country();
        let emperor = self.hre.emperor.as_deref() == Some(t);
        if self.owned_land_provinces(t).next().is_none() {
            return Err(E::NotMember);
        }
        match &cmd {
            CastImperialVote { candidate, .. } => {
                if !self.hre.electors.contains(t) || !self.is_hre_member(t) {
                    return Err(E::NotElector);
                }
                if self.hre.vote_cooldowns.get(t).is_some_and(|&d| d > date) {
                    return Err(E::VoteOnCooldown);
                }
                if !self.eligible_emperor(candidate) {
                    return Err(E::InvalidCandidate);
                }
                self.hre.elector_votes.insert(t.into(), candidate.clone());
                if let Some(until) = date.checked_add_days(self.hre_rules.vote_cooldown_days) {
                    self.hre.vote_cooldowns.insert(t.into(), until);
                }
            }
            DismantleHre { .. } => {
                hre::can_dismantle_hre(self, t)?;
                self.dissolve_empire();
                self.court_hook(crate::script::OnAction::HreDismantled, t, date);
                emit(sink, date, || EventKind::HreDismantled {
                    dismantler: t.into(),
                });
            }
            JoinHre { .. }
            | LeaveHre { .. }
            | AddAllProvincesToHre { .. }
            | SetProvinceInHre { .. } => {
                let was = self.is_hre_member(t);
                let capital = self.countries[t].capital.ok_or(E::CannotJoin)?;
                let (ids, join) = match cmd {
                    JoinHre { .. } if was => return Err(E::AlreadyMember),
                    JoinHre { .. } => (vec![capital], true),
                    SetProvinceInHre { province, join, .. } => (vec![province], join),
                    _ if !was => return Err(E::NotMember),
                    _ => (
                        self.owned_land_provinces(t).collect(),
                        matches!(cmd, AddAllProvincesToHre { .. }),
                    ),
                };
                if !join && emperor && ids.contains(&capital) {
                    return Err(E::CannotJoin);
                }
                if join
                    && !was
                    && (!ids.contains(&capital)
                        || self.diplomacy.subject(t).is_some()
                        || !self.eligible_emperor(t))
                {
                    return Err(E::CannotJoin);
                }
                if ids.iter().any(|id| !self.owned_land[t].contains(id)) {
                    return Err(E::ProvinceNotEligible);
                }
                let rate = if join {
                    self.hre_rules.voluntary_join_ia_per_dev_milli
                } else {
                    -self.hre_rules.leave_ia_per_dev_milli.abs()
                };
                for id in ids {
                    let p = &self.provinces[&id];
                    if p.hre != join {
                        let dev = p.development.total().unwrap_or_default() as i32;
                        self.set_in_empire(id, join);
                        self.adjust_authority(dev.saturating_mul(rate));
                    }
                }
                let joined = self.is_hre_member(t);
                if was != joined {
                    self.prune_offices();
                    emit(sink, date, || EventKind::HreMembershipChanged {
                        country: t.into(),
                        joined,
                    });
                }
            }
            _ if !emperor => return Err(E::NotEmperor),
            EnactImperialReform { reform_id, .. } => {
                self.enact_imperial_reform(t, reform_id, date, humans, sink)?;
            }
            RevokeImperialReform { reform_id, .. } => {
                self.revoke_imperial_reform(t, reform_id, date, humans, sink)?;
            }
            GrantElectorate { target, .. }
            | RevokeElectorate { target, .. }
            | GrantFreeCity { target, .. }
            | RevokeFreeCity { target, .. } => {
                let grant = matches!(cmd, GrantElectorate { .. } | GrantFreeCity { .. });
                let city = matches!(cmd, GrantFreeCity { .. } | RevokeFreeCity { .. });
                if !self.is_hre_member(target) {
                    return Err(E::NotMember);
                }
                let r = &self.hre_rules;
                let cost = match (city, grant) {
                    (_, true) => {
                        let reward = if city {
                            r.grant_freecity_influence
                        } else {
                            r.grant_electorate_influence
                        };
                        -i32::try_from(
                            (reward * Money::from(1000))
                                .round()
                                .clamp(Money::from(-100_000), Money::from(100_000)),
                        )
                        .unwrap()
                    }
                    (true, false) => r.remove_free_city_ia_cost_milli.abs(),
                    (false, false) => r.remove_elector_ia_cost_milli.abs(),
                };
                if self.hre.authority_milli < cost {
                    return Err(E::InsufficientAuthority);
                }
                if city {
                    if grant {
                        if self.active_free_cities().count() >= self.office_limit(true) {
                            return Err(E::FreeCityCapReached);
                        }
                        if !self.eligible_free_city(target)
                            || self.capital_dev(target) < u64::from(r.min_dev_free_city)
                            || !self.hre.free_cities.insert(target.clone())
                        {
                            return Err(E::InvalidFreeCityTarget);
                        }
                    } else if !self.hre.free_cities.remove(target) {
                        return Err(E::InvalidFreeCityTarget);
                    }
                    emit(sink, date, || EventKind::FreeCityChanged {
                        target: target.clone(),
                        granted: grant,
                    });
                } else {
                    if grant {
                        if self.hre.electors.len() >= self.office_limit(false) {
                            return Err(E::ElectorCapReached);
                        }
                        if self.hre.free_cities.contains(target)
                            || !self.hre.electors.insert(target.clone())
                        {
                            return Err(E::InvalidCandidate);
                        }
                    } else {
                        if self.hre.electors.len()
                            <= r.min_num_electors_for_remove_electorate as usize
                            || !self.hre.electors.remove(target)
                        {
                            return Err(E::NotElector);
                        }
                        self.hre.elector_votes.remove(target);
                        self.hre.vote_cooldowns.remove(target);
                    }
                    emit(sink, date, || EventKind::ElectorateChanged {
                        target: target.clone(),
                        granted: grant,
                    });
                }
                self.adjust_authority(-cost);
            }
            _ => unreachable!(),
        }
        self.change_log
            .country(D::HRE | D::MODIFIERS | D::DIPLOMACY, t);
        Ok(())
    }
    fn enact_imperial_reform(
        &mut self,
        t: &str,
        reform_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        let def = self
            .imperial_reforms()
            .iter()
            .find(|d| d.id == reform_id)
            .ok_or(E::UnknownReform)?
            .clone();
        let passed = &self.hre.enacted_reforms;
        if passed.iter().any(|id| id == reform_id) {
            return Err(E::ReformAlreadyEnacted);
        }
        if def
            .required_reform
            .as_ref()
            .is_some_and(|r| !passed.contains(r))
        {
            return Err(E::ReformPrerequisiteMissing);
        }
        if def.disabled_by.as_ref().is_some_and(|r| passed.contains(r))
            || self
                .enacted()
                .any(|r| r.disabled_by.as_deref() == Some(reform_id))
        {
            return Err(E::ReformBranchLocked);
        }
        let cost = self.hre_rules.reform_cost_milli;
        if self.hre.authority_milli < cost {
            return Err(E::InsufficientAuthority);
        }
        let (yes, no) = hre::reform_support_counts(self, reform_id);
        if yes <= no {
            return Err(E::InsufficientSupport);
        }
        let princes: Vec<_> = self
            .hre_members()
            .into_iter()
            .filter(|&p| p != t)
            .map(|p| {
                (
                    p.to_owned(),
                    hre::reform_support_score(self, p, reform_id).is_some_and(|s| s > 0),
                )
            })
            .collect();
        let mut candidate = self.clone();
        let mut events = sink.is_some().then(EventSink::for_commit);
        candidate
            .country_effects(t, &def.on_effect, date, humans, events.as_mut(), |w| {
                w.modifier_keys.imperial.take();
                w.adjust_authority(-cost);
                let h = &mut w.hre;
                h.enacted_reforms.push(def.id.clone());
                if let Some(b) = def.allows_imperial_ban {
                    h.imperial_ban_allowed = b;
                }
                if let Some(b) = def.disables_internal_wars {
                    h.internal_peace = b;
                }
                h.inheritable |= def.makes_inheritable;
                h.realm_war_enabled |= def.enables_realm_war;
            })
            .map_err(|_| E::ReformPrerequisiteMissing)?;
        if def.vassalizes_princes {
            for (p, support) in &princes {
                if *support {
                    if candidate.diplomacy.subject_group_contains(t, p) {
                        continue;
                    }
                    candidate
                        .clear_subject_upgrade_effects(p, date, events.as_mut())
                        .map_err(|_| E::ReformPrerequisiteMissing)?;
                    candidate.diplomacy.add_subject(t, p, SubjectKind::Vassal);
                    candidate.spy_targets_need_review |= !candidate.espionage.operations.is_empty();
                    candidate.reconcile_parliament(p, date, humans, events.as_mut());
                } else {
                    for id in candidate.owned_land_provinces(p).collect::<Vec<_>>() {
                        candidate.set_in_empire(id, false);
                    }
                }
            }
            candidate.reindex_subject_upgrade_ties();
            candidate.refresh_great_powers(date);
            candidate.prune_offices();
        }
        if def.unifies_empire {
            let ids = princes
                .iter()
                .filter(|(p, _)| {
                    candidate
                        .diplomacy
                        .subject(p)
                        .is_some_and(|s| s.overlord == t)
                })
                .flat_map(|(p, _)| candidate.owned_land_provinces(p))
                .collect();
            candidate
                .unify_princes(t, ids, date, events.as_mut())
                .map_err(|_| E::ReformPrerequisiteMissing)?;
            candidate.dissolve_empire();
        }
        if def.vassalizes_princes || def.unifies_empire {
            candidate.prune_invalid_rivals();
        }
        emit(events.as_mut(), date, || EventKind::ImperialReformEnacted {
            emperor: t.into(),
            reform_id: def.id,
        });
        *self = candidate;
        if let (Some(sink), Some(mut events)) = (sink, events) {
            for event in events.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }
    fn capital_dev(&self, t: &str) -> u64 {
        self.countries[t]
            .capital
            .and_then(|id| self.province(id)?.development.total())
            .unwrap_or_default()
    }
    pub(super) fn office_limit(&self, city: bool) -> usize {
        let n = if city {
            self.hre_rules.max_free_cities
        } else {
            self.hre_rules.desired_electors
        };
        n.saturating_add_signed(
            self.enacted()
                .map(|r| {
                    (if city {
                        r.max_free_cities_bonus
                    } else {
                        r.max_electors_bonus
                    }) as isize
                })
                .sum(),
        )
    }
}

use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue,
    Money,
};
impl World {
    pub(super) fn collect_imperial_modifiers(
        &self,
        t: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let h = &self.hre;
        if h.dissolved || h.emperor.is_none() {
            return;
        }
        let keys = self.modifier_keys.imperial.get_or_init(|| {
            self.hre_rules
                .static_modifiers
                .values()
                .chain(self.enacted().flat_map(|r| {
                    [
                        &r.emperor_modifiers,
                        &r.member_modifiers,
                        &r.all_modifiers,
                        &r.emperor_per_prince_modifiers,
                        &r.elector_per_prince_modifiers,
                    ]
                }))
                .flatten()
                .map(|x| x.0)
                .collect()
        });
        if !keys.contains(&key) || !self.is_hre_member(t) {
            return;
        }
        let emperor = h.emperor.as_deref() == Some(t);
        let city = h.free_cities.contains(t) && self.eligible_free_city(t);
        // 所有权、附庸关系可能先于下次职务清理发生变化。
        let cities = std::cell::LazyCell::new(|| self.active_free_cities().count());
        let princes = std::cell::LazyCell::new(|| self.hre_members().len().saturating_sub(1));
        let mut add = |values: &[(ModifierKey, ModifierValue)],
                       source: &dyn Fn() -> ModifierSource,
                       count: &dyn Fn() -> usize| {
            for &(k, v) in values {
                if k != key {
                    continue;
                }
                let n = count() as i64;
                if n == 0 {
                    continue;
                }
                let value = match v {
                    ModifierValue::Flat(x) => ModifierValue::Flat(x * Money::from(n)),
                    ModifierValue::Permille(x) => ModifierValue::Permille(x * n),
                };
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: source(),
                    value,
                });
            }
        };
        let mut status = |role: &str, count: &dyn Fn() -> usize| {
            if let Some(values) = self.hre_rules.static_modifiers.get(role) {
                add(
                    values,
                    &|| ModifierSource::HreStatus { role: role.into() },
                    count,
                );
            }
        };
        if emperor {
            status("emperor", &|| 1);
            status("states_in_hre", &|| princes.saturating_sub(*cities));
            status("free_cities_in_hre", &|| *cities);
            if self
                .script_state
                .country_modifiers
                .get(t)
                .is_some_and(|ms| ms.iter().any(|m| m.id == REVOKED))
            {
                status(REVOKED, &|| 1);
            }
        } else {
            status("member_in_hre", &|| 1);
        }
        if city {
            status("free_city_in_hre", &|| 1);
        }
        status("occupied_imperial", &|| {
            self.owned_land_provinces(t)
                .filter(|id| self.provinces[id].hre && !self.provinces[id].cores.contains(t))
                .count()
        });
        for r in self.enacted() {
            let source = || ModifierSource::HreReform {
                reform_id: r.id.clone(),
            };
            add(&r.all_modifiers, &source, &|| 1);
            if emperor {
                add(&r.emperor_modifiers, &source, &|| 1);
                add(&r.emperor_per_prince_modifiers, &source, &|| *princes);
            } else {
                add(&r.member_modifiers, &source, &|| 1);
            }
            if h.electors.contains(t) {
                add(&r.elector_per_prince_modifiers, &source, &|| *princes);
            }
        }
    }
}
