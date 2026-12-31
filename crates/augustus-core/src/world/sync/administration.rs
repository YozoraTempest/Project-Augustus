// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::politics::CoreGrade;

#[derive(Clone, Debug, Default)]
pub(crate) struct SeatAdministration {
    pub(crate) members: Set<u32>,
    regions: Map<String, u32>,
    investments: Map<String, Set<String>>,
    policies: Map<String, String>,
    propagation: Map<String, bool>,
    traditions: Option<(u32, u32)>,
    action_version: Option<u64>,
    pub(super) spy_slot_revision: u64,
    pub(in crate::world) intel: Map<u32, u32>,
    effects: Map<u64, GameDate>,
    grades: Map<u32, VisibleCoreLevel>,
    pub(in crate::world) state_land: Map<u32, bool>,
    summary: Option<AdministrationSummary>,
    version: u64,
    revisions: Map<u32, u64>,
    companies: Map<u32, crate::CompanyProvince>,
}

impl SeatAdministration {
    pub(super) fn project(
        &mut self,
        w: &World,
        view: &View<'_>,
        humans: &[&str],
        limited: bool,
        patch: &mut AuthoritativeDelta,
    ) {
        let actor = view
            .own
            .filter(|tag| !view.observer && humans.contains(tag));
        let mut members = Set::new();
        let mut regions = Map::new();
        let mut companies = Map::new();
        for row in w
            .companies
            .rows
            .values()
            .filter(|row| view.explored(row.id))
        {
            let mine = Some(row.owner.as_str()) == actor;
            if mine {
                companies.insert(row.id, row.clone());
                if row.member {
                    *regions.entry(row.region.clone()).or_default() += 1;
                }
            }
            if row.member
                && (mine
                    || (!limited
                        && !view.observer
                        && view.visible(row.id)
                        && view.known(&row.owner)
                        && w.trade_company_rules().regions[&row.region]
                            .iter()
                            .all(|&id| view.visible(id))))
            {
                members.insert(row.id);
            }
        }
        for &id in self.members.symmetric_difference(&members) {
            if view.explored(id) {
                patch.provinces.entry(id).or_default().trade_company_member =
                    Some(members.contains(&id));
            }
        }
        for &(id, v) in &patch.visibility {
            if v == 1 && members.contains(&id) {
                patch.provinces.entry(id).or_default().trade_company_member = Some(true);
            }
        }
        self.members = members;
        let Some(tag) = actor else {
            if !self.state_land.is_empty() {
                let removed = std::mem::take(&mut self.state_land);
                let rows: Rows<_, bool> = removed
                    .into_keys()
                    .filter(|&id| view.explored(id))
                    .map(|id| (id, None))
                    .collect();
                if !rows.is_empty() {
                    patch.extensions_mut().state_land = rows;
                }
            }
            return;
        };
        let mut state_land = Map::new();
        let mut grades = Map::new();
        let mut revisions = Map::new();
        for id in w.owned_land_provinces(tag).filter(|&id| view.explored(id)) {
            revisions.insert(id, w.provinces[&id].administration_revision);
            if w.land_status(tag, id) == crate::script::LandStatus::State {
                state_land.insert(id, true);
            }
            match w.core_grade(tag, id) {
                Some(CoreGrade::Full) => {
                    grades.insert(id, VisibleCoreLevel::Full);
                }
                Some(CoreGrade::Territorial) => {
                    grades.insert(id, VisibleCoreLevel::Territorial);
                }
                _ => {}
            }
        }
        let mut delta = DeltaExtensions {
            core_levels: diff(&self.grades, &grades),
            state_land: diff(&self.state_land, &state_land),
            company_regions: diff(&self.regions, &regions),
            invalidated_provinces: diff(&self.companies, &companies)
                .into_keys()
                .filter(|&id| view.explored(id))
                .collect(),
            ..Default::default()
        };
        let mut investments = Map::<String, Set<String>>::new();
        for row in w.capture_company_investments() {
            if row.investor == tag
                && w.trade_company_rules()
                    .investment_areas
                    .get(&row.area)
                    .is_some_and(|ids| {
                        ids.iter()
                            .any(|id| companies.get(id).is_some_and(|c| c.member))
                    })
            {
                investments
                    .entry(row.area)
                    .or_default()
                    .insert(row.investment);
            }
        }
        let mut policies = Map::new();
        let mut propagation = Map::new();
        for node in w.countries[tag].merchants.keys() {
            if w.trade_graph.nodes().get(node).is_none_or(|n| {
                !n.members
                    .iter()
                    .any(|&id| view.explored(id) && w.is_active_land(id))
            }) {
                continue;
            }
            if let Some(id) = w.trading_policy(tag, node) {
                policies.insert(node.clone(), id.to_owned());
            }
            if w.trade_propagation(tag, node).is_some() {
                propagation.insert(node.clone(), true);
            }
        }
        let mut intel: Map<u32, u32> = w
            .infiltration_sight(tag, view.states, patch.date)
            .into_iter()
            .map(|id| (id, 0))
            .collect();
        if !intel.is_empty() {
            for army in w.military.armies.values() {
                if let Some(count) = intel.get_mut(&army.province) {
                    *count += 1;
                }
            }
        }
        let effects = w
            .espionage
            .operations
            .values()
            .filter(|op| op.actor == tag && op.expires_on > patch.date)
            .map(|op| (op.id, op.expires_on))
            .collect();
        delta.investments = diff(&self.investments, &investments);
        delta.node_policies = diff(&self.policies, &policies);
        delta.propagation = diff(&self.propagation, &propagation);
        delta.military_intel = diff(&self.intel, &intel);
        delta.covert_effects = diff(&self.effects, &effects);
        self.investments = investments;
        self.policies = policies;
        self.propagation = propagation;
        self.intel = intel;
        self.effects = effects;
        let version = w.covert_revision(tag);
        if self.action_version != Some(version) {
            delta.action_version = Some(version);
            self.action_version = Some(version);
        }
        if let Some(t) = w.traditions(tag) {
            let balances = (
                (t.army.balance_micro / 1000) as u32,
                (t.navy.balance_micro / 1000) as u32,
            );
            if self.traditions.map(|v| v.0) != Some(balances.0) {
                delta.army_tradition_milli = Some(balances.0)
            }
            if self.traditions.map(|v| v.1) != Some(balances.1) {
                delta.navy_tradition_milli = Some(balances.1)
            }
            self.traditions = Some(balances);
        }
        delta.state_land.retain(|&id, _| view.explored(id));
        delta.core_levels.retain(|&id, _| view.explored(id));
        let milli = |v: Money| u64::try_from((v * Money::from(1000)).round()).unwrap_or_default();
        let summary = w
            .administration_assessment(tag)
            .map(|a| AdministrationSummary {
                capacity_milli: milli(a.limit),
                used_milli: milli(a.used),
                state_maintenance: w.monthly_state_maintenance(tag).unwrap_or_default(),
            });
        if summary != self.summary || revisions != self.revisions || grades != self.grades {
            self.version += 1;
            delta.administration_version = Some(self.version);
            if summary != self.summary {
                delta.administration = summary.clone();
            }
        }
        self.revisions = revisions;
        self.grades = grades;
        self.state_land = state_land;
        self.summary = summary;
        self.regions = regions;
        self.companies = companies;
        if delta != DeltaExtensions::default() {
            *patch.extensions_mut() = delta;
        }
    }
}

impl AuthoritativeDelta {
    pub(super) fn validate_administration(
        &self,
        w: &World,
        states: &[u8],
    ) -> Result<(), InvalidPatch> {
        let sight = |id: u32| states.get(id as usize).copied().unwrap_or_default();
        let owner = |id: u32| {
            self.provinces
                .get(&id)
                .and_then(|p| p.owner.as_ref())
                .or_else(|| w.province(id).map(|p| &p.owner))
                .and_then(Option::as_deref)
        };
        for (&id, row) in &self.provinces {
            if let Some(member) = row.trade_company_member
                && (sight(id) == 0
                    || (member
                        && (self.target.observer()
                            || w.trade_company_region(id).is_none()
                            || (sight(id) < 2 && owner(id) != self.target.own()))))
            {
                return Err(InvalidPatch);
            }
        }
        let Some(e) = self.extensions() else {
            return Ok(());
        };
        let SeatSyncTarget::Country(tag) = &self.target else {
            return if e.permits_target(&self.target) {
                Ok(())
            } else {
                Err(InvalidPatch)
            };
        };
        if e.company_regions.iter().any(|(key, n)| {
            w.trade_company_rules()
                .regions
                .get(key)
                .is_none_or(|ids| n.is_some_and(|n| n == 0 || n as usize > ids.len()))
        }) || e.state_land.iter().any(|(&id, row)| {
            !w.is_active_land(id)
                || w.area_of(id).is_none()
                || row.is_some_and(|active| {
                    !active || sight(id) == 0 || owner(id) != Some(tag.as_str())
                })
        }) || e.core_levels.iter().any(|(&id, row)| {
            !w.provinces.contains_key(&id)
                || row.is_some() && (sight(id) == 0 || owner(id) != Some(tag.as_str()))
        }) || e
            .invalidated_provinces
            .iter()
            .any(|&id| sight(id) == 0 || !w.provinces.contains_key(&id))
            || e.investments.iter().any(|(a, row)| {
                w.trade_company_rules()
                    .investment_areas
                    .get(a)
                    .is_none_or(|ids| {
                        row.as_ref().is_some_and(|keys| {
                            keys.is_empty()
                                || keys
                                    .iter()
                                    .any(|k| !w.trade_company_rules().investments.contains_key(k))
                                || !ids
                                    .iter()
                                    .any(|&id| sight(id) > 0 && owner(id) == Some(tag))
                        })
                    })
            })
            || e.node_policies
                .values()
                .flatten()
                .any(|id| !w.trading_policy_rules.policies.contains_key(id))
            || e.node_policies
                .iter()
                .map(|(n, v)| (n, v.is_some()))
                .chain(e.propagation.iter().map(|(n, v)| (n, v.is_some())))
                .any(|(node, insert)| {
                    w.trade_graph
                        .nodes()
                        .get(node)
                        .is_none_or(|n| insert && !n.members.iter().any(|&id| sight(id) > 0))
                })
            || e.army_tradition_milli.is_some_and(|n| n > 100000)
            || e.navy_tradition_milli.is_some_and(|n| n > 100000)
            || e.military_intel
                .iter()
                .any(|(&id, count)| !w.is_active_land(id) || count.is_some() && sight(id) != 1)
            || e.covert_effects
                .iter()
                .any(|(&id, v)| id == 0 || v.is_some_and(|d| d <= self.date))
        {
            return Err(InvalidPatch);
        }
        Ok(())
    }
}

impl World {
    pub(in crate::world) fn projected_core_grade(&self, tag: &str, id: u32) -> Option<CoreGrade> {
        if !matches!(&self.shadow_target,Some(SeatSyncTarget::Country(t)) if t==tag) {
            return None;
        }
        Some(match self.shadow_administration.grades.get(&id)? {
            VisibleCoreLevel::Full => CoreGrade::Full,
            VisibleCoreLevel::Territorial => CoreGrade::Territorial,
        })
    }
    pub fn projected_military_intel(&self) -> &Map<u32, u32> {
        &self.shadow_administration.intel
    }
    pub fn projected_covert_effects(&self) -> &Map<u64, GameDate> {
        &self.shadow_administration.effects
    }
    pub fn projected_traditions(&self) -> Option<(u32, u32)> {
        self.shadow_administration.traditions
    }
    pub fn projected_administration(&self) -> Option<&AdministrationSummary> {
        self.shadow_administration.summary.as_ref()
    }
    pub fn projected_company_regions(&self) -> &Map<String, u32> {
        &self.shadow_administration.regions
    }
    pub(super) fn apply_administration(&mut self, p: &AuthoritativeDelta) {
        let state = &mut self.shadow_administration;
        for &(id, v) in &p.visibility {
            if v != 1 {
                state.intel.remove(&id);
            }
            if v == 0 {
                state.grades.remove(&id);
                state.state_land.remove(&id);
            }
            if v < 2 {
                state.members.remove(&id);
            }
        }
        for (&id, row) in &p.provinces {
            if row
                .owner
                .as_ref()
                .is_some_and(|owner| owner.as_deref() != p.target.own())
            {
                state.state_land.remove(&id);
            }
            if let Some(member) = row.trade_company_member {
                set_membership(&mut state.members, id, member);
                self.change_log
                    .domains
                    .insert(D::TRADE_COMPANIES | D::TRADE);
            }
        }
        if let Some(e) = p.extensions() {
            write_rows(&mut state.investments, &e.investments);
            write_rows(&mut state.policies, &e.node_policies);
            write_rows(&mut state.propagation, &e.propagation);
            write_rows(&mut state.intel, &e.military_intel);
            write_rows(&mut state.effects, &e.covert_effects);
            if let Some(version) = e.action_version {
                state.action_version = Some(version);
            }
            if e.army_tradition_milli.is_some() || e.navy_tradition_milli.is_some() {
                let old = state.traditions.unwrap_or_default();
                state.traditions = Some((
                    e.army_tradition_milli.unwrap_or(old.0),
                    e.navy_tradition_milli.unwrap_or(old.1),
                ));
                self.change_log.domains.insert(D::MILITARY);
            }
            if !e.military_intel.is_empty()
                || !e.covert_effects.is_empty()
                || e.action_version.is_some()
            {
                self.change_log
                    .domains
                    .insert(D::MILITARY | D::DIPLOMACY | D::MONARCH_PWR);
                self.change_log.provinces.extend(e.military_intel.keys());
            }
            if !e.propagation.is_empty() {
                self.change_log.domains.insert(D::FAITH | D::SCRIPT);
            }
            if !e.node_policies.is_empty() || !e.investments.is_empty() {
                self.change_log
                    .domains
                    .insert(D::TRADE | D::TRADE_COMPANIES);
            }
            write_rows(&mut state.grades, &e.core_levels);
            write_rows(&mut state.state_land, &e.state_land);
            if !e.state_land.is_empty() {
                self.change_log.domains.insert(
                    D::PROVINCE_ECO
                        | D::MANPOWER
                        | D::TRADE
                        | D::TREASURY
                        | D::MODIFIERS
                        | D::GOVERNMENT,
                );
                self.change_log.provinces.extend(e.state_land.keys());
            }
            write_rows(&mut state.regions, &e.company_regions);
            if let Some(summary) = &e.administration {
                state.summary = Some(summary.clone());
            }
            if let Some(version) = e.administration_version {
                state.version = version;
            }
            if !e.invalidated_provinces.is_empty() || !e.company_regions.is_empty() {
                self.change_log
                    .domains
                    .insert(D::TRADE_COMPANIES | D::TRADE);
                self.change_log.provinces.extend(&e.invalidated_provinces);
            }
            if e.administration_version.is_some()
                || e.administration.is_some()
                || !e.core_levels.is_empty()
            {
                self.change_log
                    .domains
                    .insert(D::PROVINCE_ECO | D::GOVERNMENT | D::TREASURY);
                self.change_log.provinces.extend(e.core_levels.keys());
            }
        }
    }
}
