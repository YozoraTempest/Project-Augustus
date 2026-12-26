// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CompanyError as E, CompanyTarget, DirtyDomains as D, EventSink, TradeCompanyQuote,
    world::TradeLedger,
};

impl World {
    pub fn quote_trade_company_province(
        &self,
        tag: &str,
        id: u32,
        add: bool,
        date: GameDate,
    ) -> Result<TradeCompanyQuote, E> {
        self.quote_trade_company(
            tag,
            CompanyTarget::Province(id),
            add,
            date,
            &mut TradeLedger::default(),
        )
    }

    pub fn quote_trade_company_area(
        &self,
        tag: &str,
        area: &str,
        add: bool,
        date: GameDate,
    ) -> Result<TradeCompanyQuote, E> {
        self.quote_trade_company(
            tag,
            CompanyTarget::Area(area.into()),
            add,
            date,
            &mut TradeLedger::default(),
        )
    }

    pub(in crate::world) fn quote_trade_company(
        &self,
        tag: &str,
        target: CompanyTarget,
        add: bool,
        date: GameDate,
        ledger: &mut TradeLedger,
    ) -> Result<TradeCompanyQuote, E> {
        Ok(self.plan_company(tag, target, add, date, ledger)?.quote)
    }

    fn plan_company(
        &self,
        tag: &str,
        target: CompanyTarget,
        add: bool,
        date: GameDate,
        ledger: &mut TradeLedger,
    ) -> Result<CompanyPlan, E> {
        if !self.trade_company_rules().enabled {
            return Err(E::Disabled);
        }
        let mut provinces = Vec::new();
        let mut excluded = BTreeMap::new();
        match &target {
            CompanyTarget::Province(id) => {
                self.check_trade_company_change(tag, *id, add, date)?;
                provinces.push(*id);
            }
            CompanyTarget::Area(area) => {
                for id in self
                    .owned_land_provinces(tag)
                    .filter(|&id| self.area_of(id) == Some(area.as_str()))
                {
                    match self.check_trade_company_change(tag, id, add, date) {
                        Ok(()) => provinces.push(id),
                        Err(reason) => {
                            excluded.insert(id, reason);
                        }
                    }
                }
                if provinces.is_empty() {
                    return Err(E::EmptyArea);
                }
            }
        }
        let rules = self.trade_company_rules();
        let deadline = |months| {
            if add || months == 0 {
                Ok(None)
            } else {
                date.checked_add_months(months).map(Some).ok_or(E::Date)
            }
        };
        let reentry_on = deadline(rules.cooldown_months)?;
        let penalty_until = deadline(rules.penalty_months)?;
        let mut next = self.clone();
        let mut events = EventSink::for_commit();
        let mut affected = BTreeSet::new();
        let mut national = false;
        let mut regions = BTreeSet::new();
        for &id in &provinces {
            let region = self.trade_company_region(id).unwrap();
            affected.extend(&rules.regions[region]);
            regions.insert(region.to_owned());
            let penalty_until = if add {
                self.trade_company_province(id)
                    .and_then(|r| r.penalty_until)
                    .filter(|&end| end > date)
            } else {
                penalty_until
            };
            let row =
                (add || reentry_on.is_some() || penalty_until.is_some()).then(|| CompanyProvince {
                    id,
                    owner: tag.into(),
                    region: region.into(),
                    member: add,
                    reentry_on,
                    penalty_until,
                });
            national |= next.change_member(id, tag, row, date, Some(&mut events))?;
        }
        if national {
            for id in self.owned_land_provinces(tag) {
                affected.insert(id);
                if let Some(region) = self.trade_company_region(id) {
                    affected.extend(&rules.regions[region]);
                    regions.insert(region.to_owned());
                }
            }
        }
        let recalled = next.settle_company_regions(regions, BTreeSet::from([tag.to_owned()]), date);
        for &id in &affected {
            next.change_log.province(
                D::TRADE | D::TRADE_COMPANIES | D::PROVINCE_ECO | D::TREASURY | D::MODIFIERS,
                id,
                self.provinces[&id].owner.as_deref(),
            );
        }
        let sources = affected
            .iter()
            .filter_map(|&id| self.trade_graph().province_node(id))
            .chain(recalled.iter().map(|(_, id)| id.as_str()))
            .collect();
        let (trade_before, trade_after) =
            ledger.company_income(self, &next, tag, &sources, national);
        let monthly_balance_delta = next.forecast_with_trade(tag, date, trade_after).balance()
            - self.forecast_with_trade(tag, date, trade_before).balance();
        let quote = TradeCompanyQuote {
            country: tag.into(),
            target,
            add,
            date,
            // Confirmation must not reveal activity in another seat's regions.
            revision: provinces
                .iter()
                .chain(excluded.keys())
                .fold(0u64, |sum, id| {
                    sum.wrapping_add(self.provinces[id].administration_revision)
                }),
            provinces,
            excluded,
            reentry_on,
            penalty_until,
            capacity_before: self.merchant_capacity(tag).unwrap(),
            capacity_after: next.merchant_capacity(tag).unwrap(),
            recalled: recalled
                .iter()
                .filter(|(owner, _)| owner == tag)
                .cloned()
                .collect(),
            trade_before,
            trade_after,
            monthly_balance_delta,
        };
        Ok(CompanyPlan {
            next,
            recalled,
            events,
            quote,
            affected: affected.into_iter().collect(),
            national,
        })
    }

    pub(crate) fn commit_trade_company(
        &mut self,
        tag: &str,
        expected: TradeCompanyQuote,
        (add, area): (bool, bool),
        date: GameDate,
        sink: Option<&mut EventSink>,
        ledger: Option<&mut TradeLedger>,
    ) -> Result<(), E> {
        if expected.add != add
            || area != matches!(expected.target, CompanyTarget::Area(_))
            || expected.country != tag
            || expected.date != date
        {
            return Err(E::Stale);
        }
        let mut local = TradeLedger::default();
        let ledger = ledger.unwrap_or(&mut local);
        let plan = self.plan_company(tag, expected.target.clone(), add, date, ledger)?;
        if plan.quote != expected {
            return Err(E::Stale);
        }
        let previous = self.change_log.revision;
        *self = plan.next;
        let orders: Vec<_> = plan
            .recalled
            .iter()
            .map(|(t, n)| (t.as_str(), n.as_str()))
            .collect();
        ledger.regional_committed(
            self,
            previous,
            &[],
            &plan.affected,
            &orders,
            plan.national.then_some(tag),
        );
        if let Some(sink) = sink {
            for event in plan.events.into_events() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }
}

struct CompanyPlan {
    recalled: Vec<(String, String)>,
    next: World,
    events: EventSink,
    quote: TradeCompanyQuote,
    affected: Vec<u32>,
    national: bool,
}
