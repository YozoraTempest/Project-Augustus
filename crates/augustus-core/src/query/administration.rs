// SPDX-License-Identifier: GPL-3.0-only
use super::{GameDate, LedgerPolicy, Money, QueryError, QueryRequest, SeatSyncTarget, View};
use crate::politics::CoreGrade;
pub use crate::politics::CoreQuote;
use crate::{ModifierSource, ModifierValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

impl QueryRequest {
    pub fn is_administration(&self) -> bool {
        matches!(
            self,
            Self::Administration { .. }
                | Self::CompanyRegionPage { .. }
                | Self::CoreQuote { .. }
                | Self::CompanyProvince { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionQuote {
    pub kind: String,
    pub available: bool,
    pub expected: Value,
    pub reason: Option<String>,
}
impl ActionQuote {
    fn new<T: Serialize, E: std::fmt::Display>(kind: &str, result: Result<T, E>) -> Self {
        match result {
            Ok(value) => Self {
                kind: kind.into(),
                available: true,
                expected: json!(value),
                reason: None,
            },
            Err(error) => Self {
                kind: kind.into(),
                available: false,
                expected: Value::Null,
                reason: Some(error.to_string()),
            },
        }
    }
    fn require(mut self, condition: bool, reason: &str) -> Self {
        if self.available && !condition {
            self.available = false;
            self.reason = Some(reason.into());
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdministrationView {
    pub country: String,
    pub date: GameDate,
    pub used: Money,
    pub limit: Money,
    pub capacity_sources: Vec<(ModifierSource, ModifierValue)>,
    pub expansion_capacity: Money,
    pub penalties: Value,
    pub maintenance: Money,
    pub last_payment: Option<Money>,
    pub provinces: Vec<AdministrationProvince>,
    pub actions: Vec<ActionQuote>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdministrationProvince {
    pub id: u32,
    pub area: Option<String>,
    pub state: bool,
    pub grade: Option<CoreGrade>,
    pub member: bool,
    pub used: Money,
    pub maintenance: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyProvinceView {
    pub province: u32,
    pub region: Option<String>,
    pub member: bool,
    pub reentry_on: Option<GameDate>,
    pub penalty_until: Option<GameDate>,
    pub actions: Vec<ActionQuote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyRegionPage {
    pub country: String,
    pub regions: Vec<CompanyRegion>,
    pub total: usize,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyRegion {
    pub region: String,
    pub members: Vec<u32>,
    pub strong: Option<bool>,
}

impl View<'_> {
    pub(super) fn controller(&self) -> Result<&str, QueryError> {
        let SeatSyncTarget::Country(tag) = self.viewer else {
            return Err(QueryError::NoCountry);
        };
        if self.humans.is_some_and(|h| !h.contains(&tag.as_str())) {
            return Err(QueryError::NoCountry);
        }
        self.actor()
    }
    pub(super) fn manages(&self, tag: &str, id: u32) -> bool {
        self.explored(id)
            && self.world.is_active_land(id)
            && self
                .world
                .province(id)
                .is_some_and(|p| p.owner.as_deref() == Some(tag))
    }
    pub(super) fn administration(
        &self,
        province: Option<u32>,
        area: Option<&str>,
    ) -> Result<AdministrationView, QueryError> {
        let w = self.world;
        let tag = self.controller()?;
        let unavailable = QueryError::UnavailableTarget;
        if province.is_some_and(|id| !self.manages(tag, id)) {
            return Err(unavailable);
        }
        let ids: Vec<_> = w
            .owned_land_provinces(tag)
            .filter(|&id| {
                self.explored(id)
                    && province.is_none_or(|p| p == id)
                    && area.is_none_or(|a| Some(a) == w.area_of(id))
            })
            .collect();
        if ids.is_empty() && (area.is_some() || province.is_some()) {
            return Err(unavailable);
        }
        let report = w
            .administration_assessment(tag)
            .ok_or(QueryError::UnavailableTarget)?;
        let bills = w
            .state_maintenance_breakdown(tag)
            .ok_or(QueryError::UnavailableTarget)?;
        let fees: BTreeMap<_, _> = bills
            .areas
            .values()
            .flat_map(|a| a.provinces.iter())
            .map(|p| (p.province, p.monthly))
            .collect();
        let provinces = ids
            .iter()
            .map(|&id| AdministrationProvince {
                id,
                area: w.area_of(id).map(str::to_owned),
                state: w.area_of(id).is_some_and(|a| w.is_state(tag, a)),
                grade: w.core_grade(tag, id),
                member: w.is_in_trade_company(id),
                used: report.provinces.get(&id).map_or(Money::ZERO, |p| p.used),
                maintenance: fees.get(&id).copied().unwrap_or_default(),
            })
            .collect();
        let mut actions = Vec::new();
        if area.is_none() && province.is_none() {
            let quote = w.quote_expand_administration(tag, self.date);
            let affordable = quote.as_ref().is_ok_and(|q| q.affordable);
            actions.push(
                ActionQuote::new("expand_administration", quote)
                    .require(affordable, "government.insufficient_progress"),
            );
        }
        if let Some(area) = area.or_else(|| w.area_of(province?)) {
            let q = w.quote_area_status(tag, area, !w.is_state(tag, area), self.date);
            if q.as_ref()
                .is_ok_and(|q| q.provinces.iter().any(|p| !self.explored(p.id)))
            {
                return Err(unavailable);
            }
            actions.push(ActionQuote::new("set_area_status", q));
        }
        let targets: Vec<_> = ids
            .iter()
            .copied()
            .filter(|&id| w.quote_core_all(tag, &[id], self.date).is_ok())
            .collect();
        let upgrade =
            province.is_some_and(|id| w.core_grade(tag, id) == Some(CoreGrade::Territorial));
        let quote = w.quote_core_all(tag, &targets, self.date);
        let affordable = quote
            .as_ref()
            .is_ok_and(|q| q.total_adm <= w.country(tag).unwrap().monarch_power.adm);
        actions.push(
            ActionQuote::new(if upgrade { "upgrade_core" } else { "core_all" }, quote)
                .require(affordable, "politics.insufficient_power"),
        );
        let mut capacity_sources = Vec::new();
        if province.is_none() && area.is_none() {
            let active = w.script_state().country_modifiers.get(tag);
            for entry in report
                .flat
                .entries
                .into_iter()
                .chain(report.modifier.entries)
            {
                let visible = match &entry.source {
                    ModifierSource::TimedModifier { id } => {
                        !active.is_some_and(|items| items.iter().any(|m| m.hidden && &m.id == id))
                    }
                    ModifierSource::Monument { province }
                    | ModifierSource::ParliamentSeat { province } => self.explored(*province),
                    ModifierSource::LargeColonialNation { colony_tag: owner }
                    | ModifierSource::SubjectUpgrade {
                        subject_tag: owner, ..
                    }
                    | ModifierSource::TradeCompanyBonus { owner, .. } => self.known(owner),
                    ModifierSource::TradeCompanyInvestment { investor, area, .. } => {
                        self.known(investor)
                            && ids.iter().any(|&id| w.area_of(id) == Some(area.as_str()))
                    }
                    _ => true,
                };
                if visible {
                    capacity_sources.push((entry.source, entry.value));
                }
            }
        }
        Ok(AdministrationView {
            country: tag.into(),
            date: self.date,
            used: report.used,
            limit: report.limit,
            capacity_sources,
            expansion_capacity: report.expansion_capacity,
            penalties: json!(report.penalties),
            maintenance: bills.next_payment,
            last_payment: bills.last_payment,
            provinces,
            actions,
        })
    }

    pub(super) fn company_province(&self, id: u32) -> Result<CompanyProvinceView, QueryError> {
        let tag = self.controller()?;
        if !self.manages(tag, id) {
            return Err(QueryError::UnavailableTarget);
        }
        let w = self.world;
        let row = w.trade_company_province(id);
        let member = w.is_in_trade_company(id);
        let mut actions = vec![ActionQuote::new(
            if member {
                "remove_trade_company_province"
            } else {
                "add_trade_company_province"
            },
            w.quote_trade_company_province(tag, id, !member, self.date),
        )];
        if let Some(a) = w.area_of(id)
            && w.owned_land_provinces(tag)
                .filter(|&p| w.area_of(p) == Some(a))
                .all(|p| self.explored(p))
        {
            for (add, kind) in [
                (true, "add_trade_company_area"),
                (false, "remove_trade_company_area"),
            ] {
                actions.push(ActionQuote::new(
                    kind,
                    w.quote_trade_company_area(tag, a, add, self.date),
                ));
            }
        }
        Ok(CompanyProvinceView {
            province: id,
            region: w.trade_company_region(id).map(str::to_owned),
            member,
            reentry_on: row.and_then(|r| r.reentry_on),
            penalty_until: row.and_then(|r| r.penalty_until),
            actions,
        })
    }
    pub(super) fn company_regions(
        &self,
        region: Option<&str>,
        offset: u32,
        policy: LedgerPolicy,
    ) -> Result<CompanyRegionPage, QueryError> {
        let tag = self.controller()?;
        let w = self.world;
        let mut rows = vec![];
        for (key, ids) in &w.trade_company_rules().regions {
            if region.is_some_and(|r| r != key) {
                continue;
            }
            let members: Vec<_> = ids
                .iter()
                .copied()
                .filter(|&id| self.manages(tag, id) && w.is_in_trade_company(id))
                .collect();
            if members.is_empty() {
                continue;
            }
            let strong = if policy == LedgerPolicy::Standard
                && ids
                    .iter()
                    .all(|&id| self.visibility.get(id as usize) == Some(&2))
            {
                w.trade_company_share(key, tag).map(|s| s.strong)
            } else {
                None
            };
            rows.push(CompanyRegion {
                region: key.clone(),
                members,
                strong,
            });
        }
        let total = rows.len();
        if region.is_some() && total == 0 {
            return Err(QueryError::UnavailableTarget);
        }
        Ok(CompanyRegionPage {
            country: tag.into(),
            regions: rows.into_iter().skip(offset as usize).take(64).collect(),
            total,
        })
    }
}
