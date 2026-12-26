// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::politics::CoreGrade;

#[derive(Clone, Debug, Default)]
pub(crate) struct SeatAdministration {
    pub(crate) members: Set<u32>,
    regions: Map<String, u32>,
    grades: Map<u32, VisibleCoreLevel>,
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
        let Some(tag) = actor else { return };
        let mut grades = Map::new();
        let mut revisions = Map::new();
        for id in w.owned_land_provinces(tag).filter(|&id| view.explored(id)) {
            revisions.insert(id, w.provinces[&id].administration_revision);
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
            company_regions: diff(&self.regions, &regions),
            invalidated_provinces: diff(&self.companies, &companies)
                .into_keys()
                .filter(|&id| view.explored(id))
                .collect(),
            ..Default::default()
        };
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
        }) || e.core_levels.iter().any(|(&id, row)| {
            !w.provinces.contains_key(&id)
                || row.is_some() && (sight(id) == 0 || owner(id) != Some(tag.as_str()))
        }) || e
            .invalidated_provinces
            .iter()
            .any(|&id| sight(id) == 0 || !w.provinces.contains_key(&id))
            || !e.investments.is_empty()
            || !e.node_policies.is_empty()
            || e.army_tradition_milli.is_some()
            || e.navy_tradition_milli.is_some()
            || e.action_version.is_some()
            || !e.propagation.is_empty()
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
    pub fn projected_administration(&self) -> Option<&AdministrationSummary> {
        self.shadow_administration.summary.as_ref()
    }
    pub fn projected_company_regions(&self) -> &Map<String, u32> {
        &self.shadow_administration.regions
    }
    pub(super) fn apply_administration(&mut self, p: &AuthoritativeDelta) {
        let state = &mut self.shadow_administration;
        for &(id, v) in &p.visibility {
            if v == 0 {
                state.grades.remove(&id);
            }
            if v < 2 {
                state.members.remove(&id);
            }
        }
        for (&id, row) in &p.provinces {
            if let Some(member) = row.trade_company_member {
                set_membership(&mut state.members, id, member);
                self.change_log
                    .domains
                    .insert(D::TRADE_COMPANIES | D::TRADE);
            }
        }
        if let Some(e) = p.extensions() {
            write_rows(&mut state.grades, &e.core_levels);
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
