// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CompanyError as E, DirtyDomains as D, EventSink, TradeCompanyState,
    script::{EffectStmt, LandStatus, ScopeContext, ScopeRef, ScopeTarget},
};

impl Companies {
    pub(super) fn replace(&mut self, id: u32, row: Option<CompanyProvince>) {
        if let Some(old) = self.rows.remove(&id) {
            if old.member {
                let owners = self.members.get_mut(&old.region).unwrap();
                let ids = owners.get_mut(&old.owner).unwrap();
                ids.remove(&id);
                if ids.is_empty() {
                    owners.remove(&old.owner);
                }
                if owners.is_empty() {
                    self.members.remove(&old.region);
                }
            }
            for date in [old.reentry_on, old.penalty_until].into_iter().flatten() {
                if let Some(ids) = self.deadlines.get_mut(&date) {
                    ids.remove(&id);
                    if ids.is_empty() {
                        self.deadlines.remove(&date);
                    }
                }
            }
        }
        if let Some(row) = row {
            if row.member {
                self.members
                    .entry(row.region.clone())
                    .or_default()
                    .entry(row.owner.clone())
                    .or_default()
                    .insert(id);
            }
            for date in [row.reentry_on, row.penalty_until].into_iter().flatten() {
                self.deadlines.entry(date).or_default().insert(id);
            }
            self.rows.insert(id, row);
        }
    }
}

// Forced exits can also run during land transfer. Restrict the hook surface to
// bounded local writes so they cannot themselves cede land or start an order.
fn local_hook(body: &[EffectStmt], country: bool) -> bool {
    use EffectStmt::*;
    body.iter().all(|effect| match effect {
        AddMercantilism(_) | SetCountryFlag(_) | ClrCountryFlag(_) | AddPrestige(_) => country,
        AddBaseProduction(_) | SetProvinceFlag(_) | ClrProvinceFlag(_) => !country,
        Scope(ScopeRef::Owner | ScopeRef::From, effects) => local_hook(effects, true),
        Scope(ScopeRef::Root, effects) => local_hook(effects, false),
        If {
            branches,
            otherwise,
        } => {
            branches
                .iter()
                .all(|(_, effects)| local_hook(effects, country))
                && local_hook(otherwise, country)
        }
        ScriptDescription(_) => true,
        _ => false,
    })
}

// The hook preflight limits writes to the province or its operating country.
// Follow both sides of conditionals so new country effects share the same scope.
fn can_write_country(body: &[EffectStmt]) -> bool {
    body.iter().any(|effect| match effect {
        EffectStmt::Scope(ScopeRef::Owner | ScopeRef::From, _) => true,
        EffectStmt::Scope(_, nested) => can_write_country(nested),
        EffectStmt::If {
            branches,
            otherwise,
        } => {
            branches.iter().any(|(_, nested)| can_write_country(nested))
                || can_write_country(otherwise)
        }
        _ => false,
    })
}

impl World {
    /// 从开局日生效的剧本声明安装贸易公司。必须在推断直属州之后、分配商人之前调用。
    ///
    /// `members` 将省份 ID 映射到公司所属国；`investments` 的每条记录依次为省份 ID、
    /// 投资国和投资 ID。`date` 用于结算各区的初始控制。开局直接建立现状，不执行加入钩子或购买。
    pub fn install_opening_companies(
        &mut self,
        members: &BTreeMap<u32, String>,
        investments: &[(u32, String, String)],
        date: GameDate,
    ) {
        if self.shadow_target.is_some() || !self.trade_company_rules().enabled {
            return;
        }
        for (&id, tag) in members {
            if self.is_in_trade_company(id) || self.company_eligible(tag, id, true).is_err() {
                continue;
            }
            let area = self.area_of(id).unwrap().to_owned();
            let region = self.trade_company_region(id).unwrap().to_owned();
            self.remove_inferred_opening_state(tag, &area);
            self.companies.replace(
                id,
                Some(CompanyProvince {
                    id,
                    owner: tag.clone(),
                    region,
                    member: true,
                    reentry_on: None,
                    penalty_until: None,
                }),
            );
        }
        self.install_opening_company_investments(investments, date);
        self.settle_all_company_regions(BTreeSet::new(), date);
    }

    pub fn capture_trade_companies(&self) -> TradeCompanyState {
        TradeCompanyState {
            revision: self.companies.revision,
            provinces: self.companies.rows.values().cloned().collect(),
            controls: self.companies.controls.clone(),
        }
    }

    pub fn restore_trade_companies(
        &mut self,
        state: TradeCompanyState,
        date: GameDate,
    ) -> Result<(), E> {
        self.restore_companies_with_investments(state, Vec::new(), date)
    }

    /// Control validation must see power from restored warehouses and depots.
    pub fn restore_companies_with_investments(
        &mut self,
        state: TradeCompanyState,
        investments: Vec<crate::CompanyInvestment>,
        date: GameDate,
    ) -> Result<(), E> {
        let mut next = self.clone();
        next.restore_company_rows(state, investments, date, self, None)?;
        next.check_restored_company_controls(date)?;
        self.companies = next.companies;
        Ok(())
    }

    /// 在候选世界中按存档日 `date` 装入成员和投资，出错时调用方丢弃候选世界。
    /// 整档恢复用 `opening_date` 核对 `content` 的开局历史；局内替换沿用本局历史。
    /// 返回成功后，须等贸易中心等级恢复再调用 `check_restored_company_controls`。
    pub(in crate::world) fn restore_company_rows(
        &mut self,
        state: TradeCompanyState,
        investments: Vec<crate::CompanyInvestment>,
        date: GameDate,
        content: &World,
        opening_date: Option<GameDate>,
    ) -> Result<(), E> {
        if !self.trade_company_rules().enabled
            && (!state.provinces.is_empty() || !state.controls.is_empty())
        {
            return Err(E::Disabled);
        }
        let mut restored = Companies {
            revision: state.revision,
            controls: state.controls,
            ..Default::default()
        };
        for row in state.provinces {
            if restored.rows.contains_key(&row.id)
                || self.trade_company_region(row.id) != Some(row.region.as_str())
                || self.province(row.id).and_then(|p| p.owner.as_ref()) != Some(&row.owner)
                || (row.member
                    && (row.reentry_on.is_some()
                        || self.company_eligible(&row.owner, row.id, false).is_err()))
                || (!row.member && row.reentry_on.is_none() && row.penalty_until.is_none())
                || [row.reentry_on, row.penalty_until]
                    .into_iter()
                    .flatten()
                    .any(|end| end <= date)
            {
                return Err(E::InvalidState);
            }
            restored.replace(row.id, Some(row));
        }
        restored.investments.opening = content
            .companies
            .investments
            .opening
            .as_ref()
            .filter(|(start, _)| opening_date.is_none_or(|date| date == *start))
            .cloned();
        self.companies = restored.into();
        if !investments.is_empty() {
            self.restore_company_investments(investments)?;
        }
        self.index_company_regions();
        Ok(())
    }

    pub(in crate::world) fn check_restored_company_controls(
        &self,
        date: GameDate,
    ) -> Result<(), E> {
        self.valid_company_controls(date)
            .then_some(())
            .ok_or(E::InvalidState)
    }

    fn company_eligible(&self, tag: &str, id: u32, opening: bool) -> Result<(), E> {
        let rules = self.trade_company_rules();
        if !rules.enabled {
            return Err(E::Disabled);
        }
        match self.land_status(tag, id) {
            LandStatus::Territory => {}
            LandStatus::State
                if opening
                    && self
                        .country(tag)
                        .and_then(|c| c.capital)
                        .and_then(|id| self.area_of(id))
                        != self.area_of(id) => {}
            LandStatus::State => return Err(E::State),
            LandStatus::UnknownGeography => return Err(E::Geography),
            _ => return Err(E::Ownership),
        }
        if self.colonies.active_colonies.contains_key(&id) {
            return Err(E::NotCity);
        }
        if self.trade_company_region(id).is_none() || self.trade_graph().province_node(id).is_none()
        {
            return Err(E::Geography);
        }
        let country = self.country(tag).ok_or(E::Ownership)?;
        let capital = country.capital.ok_or(E::Geography)?;
        let superregion = |id| {
            self.script_geography
                .get(&id)
                .and_then(|g| g.superregion.as_deref())
                .filter(|s| !s.is_empty())
                .ok_or(E::Geography)
        };
        if superregion(id)? == superregion(capital)? {
            return Err(E::SameSuperregion);
        }
        if rules.religion_restriction && country.religion == self.provinces[&id].religion {
            return Err(E::Religion);
        }
        let h = &rules.hooks;
        if [&h.added, &h.removed, &h.formed, &h.dissolved]
            .into_iter()
            .any(|body| {
                !body.is_empty()
                    && (!local_hook(body, false)
                        || !self.script_catalog.audit_effects(body).is_supported())
            })
        {
            return Err(E::Hook);
        }
        Ok(())
    }

    pub fn check_trade_company_change(
        &self,
        tag: &str,
        id: u32,
        add: bool,
        date: GameDate,
    ) -> Result<(), E> {
        self.company_eligible(tag, id, false)?;
        if self.is_in_trade_company(id) == add {
            return Err(E::Unchanged);
        }
        if add
            && self
                .trade_company_province(id)
                .and_then(|r| r.reentry_on)
                .is_some_and(|d| date < d)
        {
            return Err(E::Cooldown);
        }
        Ok(())
    }

    pub(crate) fn expire_trade_companies(&mut self, date: GameDate) {
        while self
            .companies
            .deadlines
            .first_key_value()
            .is_some_and(|(&end, _)| end <= date)
        {
            let (_, ids) = self.companies.deadlines.pop_first().unwrap();
            for id in ids {
                let mut row = self.companies.rows[&id].clone();
                row.reentry_on = row.reentry_on.filter(|&end| end > date);
                row.penalty_until = row.penalty_until.filter(|&end| end > date);
                self.change_log.province(
                    D::PROVINCE_ECO | D::TRADE | D::TRADE_COMPANIES | D::MODIFIERS | D::TREASURY,
                    id,
                    Some(&row.owner),
                );
                let keep = row.member || row.reentry_on.is_some() || row.penalty_until.is_some();
                self.provinces.get_mut(&id).unwrap().administration_revision += 1;
                self.companies.replace(id, keep.then_some(row));
                self.companies.revision += 1;
            }
        }
    }

    pub(super) fn change_member(
        &mut self,
        id: u32,
        tag: &str,
        next: Option<CompanyProvince>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<bool, E> {
        let directory = self.company_directory.clone();
        let region = &directory.by_province[&id];
        let add = next.as_ref().is_some_and(|row| row.member);
        let exists = |companies: &Companies| {
            companies
                .members
                .get(region)
                .is_some_and(|m| m.contains_key(tag))
        };
        let before = exists(&self.companies);
        self.update_investment_membership(id, tag, region, next);
        let boundary = before != exists(&self.companies);
        self.companies.revision += 1;
        self.provinces.get_mut(&id).unwrap().administration_revision += 1;
        self.change_log.province(
            D::PROVINCE_ECO
                | D::TRADE
                | D::TRADE_COMPANIES
                | D::MODIFIERS
                | D::MANPOWER
                | D::MILITARY
                | D::TREASURY
                | D::SCRIPT
                | D::INSTITUTIONS,
            id,
            Some(tag),
        );
        let hooks = &directory.rules.hooks;
        let (province, company) = if add {
            (&hooks.added, &hooks.formed)
        } else {
            (&hooks.removed, &hooks.dissolved)
        };
        let mut national = false;
        for body in std::iter::once(province)
            .chain(boundary.then_some(company))
            .filter(|b| !b.is_empty())
        {
            national |= can_write_country(body);
            let mut context = ScopeContext::new(ScopeTarget::Province(id));
            context.from = ScopeTarget::Country(tag.into());
            self.companies.settling = true;
            let result =
                self.diplomatic_script_effects(&mut context, body, date, None, sink.as_deref_mut());
            self.companies.settling = false;
            result.map_err(|_| E::Hook)?;
        }
        Ok(national)
    }

    /// Revalidate all company regions after a capital move, including regions
    /// outside the transferred area. A forced exit creates no voluntary timers.
    pub(in crate::world) fn clean_company_land(&mut self) {
        if self.companies.settling || self.companies.rows.is_empty() {
            return;
        }
        let invalid: Vec<_> = self
            .companies
            .rows
            .values()
            .filter(|row| {
                self.provinces[&row.id].owner.as_ref() != Some(&row.owner)
                    || (row.member && self.company_eligible(&row.owner, row.id, false).is_err())
            })
            .cloned()
            .collect();
        let mut owners = BTreeSet::new();
        let mut reindex = false;
        for row in invalid {
            if row.member {
                let id = row.id;
                let new_owner = self
                    .provinces
                    .get_mut(&id)
                    .unwrap()
                    .owner
                    .replace(row.owner.clone());
                let date = self.government_eval_date();
                self.change_member(id, &row.owner, None, date, None)
                    .expect("validated local removal hook");
                let transferred = new_owner.as_ref() != Some(&row.owner);
                self.provinces.get_mut(&id).unwrap().owner = new_owner;
                reindex |= transferred
                    && (!self.trade_company_rules().hooks.removed.is_empty()
                        || !self.trade_company_rules().hooks.dissolved.is_empty());
                owners.insert(row.owner);
            } else {
                self.companies.replace(row.id, None);
                self.companies.revision += 1;
            }
        }
        if reindex {
            // A script may have changed production under the previous owner.
            self.companies.settling = true;
            self.reindex_owned_land();
            self.companies.settling = false;
        }
        self.settle_all_company_regions(owners, self.government_eval_date());
    }

    pub(in crate::world) fn force_company_exit(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), E> {
        self.change_member(id, tag, None, date, None).map(|_| ())
    }
}
