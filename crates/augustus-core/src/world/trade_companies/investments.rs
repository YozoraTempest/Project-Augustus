// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CompanyError as E, CompanyInvestment as Row, DirtyDomains as D, InvestmentBatchQuote,
    InvestmentQuote, InvestmentRule, ModifierAccumulator, ModifierEntry, ModifierKey as K,
    ModifierScope, ModifierSource, ModifierValue, Money,
    world::{Shared, TradeLedger},
};

type Effects = BTreeMap<K, Vec<ModifierEntry>>;

/// Rows are authoritative. Rebuild the sparse receivers only when a purchase
/// changes, never during a province or node read.
#[derive(Debug, Clone, Default)]
pub(super) struct Investments {
    rows: BTreeSet<Row>,
    pub(super) opening: Option<(GameDate, Shared<BTreeSet<Row>>)>,
    by_investor: BTreeMap<String, Holdings>,
    member: BTreeMap<String, BTreeMap<String, Effects>>,
    area: BTreeMap<String, Effects>,
    region: BTreeMap<String, Effects>,
    owner: BTreeMap<String, Effects>,
    steering: BTreeMap<String, BTreeMap<String, i64>>,
}

#[derive(Debug, Clone, Default)]
struct Holdings {
    area: BTreeMap<String, BTreeSet<String>>,
    region: BTreeMap<String, BTreeMap<String, usize>>,
}

impl Investments {
    fn compile(world: &World, rows: BTreeSet<Row>) -> Self {
        let mut result = Self {
            opening: world.companies.investments.opening.clone(),
            ..Self::default()
        };
        for row in &rows {
            let holdings = result.by_investor.entry(row.investor.clone()).or_default();
            holdings
                .area
                .entry(row.area.clone())
                .or_default()
                .insert(row.investment.clone());
            *holdings
                .region
                .entry(row.region.clone())
                .or_default()
                .entry(row.investment.clone())
                .or_default() += 1;
            let rule = &world.trade_company_rules().investments[&row.investment];
            let add = |target: &mut Effects, values: &BTreeMap<K, ModifierValue>, scope| {
                for (&key, &value) in values {
                    target.entry(key).or_default().push(ModifierEntry {
                        scope,
                        source: ModifierSource::TradeCompanyInvestment {
                            investor: row.investor.clone(),
                            region: row.region.clone(),
                            area: row.area.clone(),
                            investment: row.investment.clone(),
                        },
                        value,
                    });
                }
            };
            if !rule.member.is_empty() {
                let member = result.member.entry(row.area.clone()).or_default();
                add(
                    member.entry(row.investor.clone()).or_default(),
                    &rule.member,
                    ModifierScope::Province,
                );
            }
            add(
                result.area.entry(row.area.clone()).or_default(),
                &rule.area,
                ModifierScope::Province,
            );
            add(
                result.region.entry(row.region.clone()).or_default(),
                &rule.region,
                ModifierScope::Province,
            );
            add(
                result.owner.entry(row.investor.clone()).or_default(),
                &rule.owner,
                ModifierScope::Country,
            );
            if rule.steering_permille != 0 {
                let nodes: BTreeSet<_> = world.trade_company_rules().regions[&row.region]
                    .iter()
                    .filter_map(|&id| world.trade_graph().province_node(id))
                    .collect();
                let rates = result.steering.entry(row.investor.clone()).or_default();
                for node in nodes {
                    *rates.entry(node.into()).or_default() += rule.steering_permille;
                }
            }
        }
        result.rows = rows;
        result
    }
}

fn collect(entries: Option<&Effects>, key: K, out: &mut ModifierAccumulator) {
    if let Some(entries) = entries.and_then(|map| map.get(&key)) {
        for entry in entries {
            out.push(entry.clone());
        }
    }
}

fn region_copy_limit(rule: &InvestmentRule, id: &str) -> Option<usize> {
    rule.exclusions
        .iter()
        .filter(|(other, _)| other == id)
        .map(|(_, limit)| *limit as usize)
        .min()
}

impl World {
    pub(super) fn collect_investment_province(
        &self,
        id: u32,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        let index = &self.companies.investments;
        if index.rows.is_empty() {
            return;
        }
        if let Some(area) = self.area_of(id) {
            collect(index.area.get(area), key, out);
            if let Some(member) = self.trade_company_province(id).filter(|r| r.member) {
                collect(
                    index.member.get(area).and_then(|m| m.get(&member.owner)),
                    key,
                    out,
                );
            }
        }
        if let Some(region) = self.trade_company_region(id) {
            collect(index.region.get(region), key, out);
        }
    }

    pub(in crate::world) fn collect_investment_owner(
        &self,
        tag: &str,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        collect(self.companies.investments.owner.get(tag), key, out);
    }

    pub(in crate::world) fn investment_steering(&self, tag: &str, node: &str) -> i64 {
        self.companies
            .investments
            .steering
            .get(tag)
            .and_then(|m| m.get(node))
            .copied()
            .unwrap_or_default()
    }

    pub fn has_trade_company_investment_in_area(
        &self,
        tag: &str,
        id: u32,
        investment: &str,
    ) -> bool {
        self.area_of(id).is_some_and(|area| {
            self.companies
                .investments
                .by_investor
                .get(tag)
                .and_then(|h| h.area.get(area))
                .is_some_and(|ids| ids.contains(investment))
        })
    }

    pub fn num_investments_in_trade_company_region(
        &self,
        tag: &str,
        id: u32,
        investment: &str,
    ) -> usize {
        let Some(region) = self.trade_company_region(id) else {
            return 0;
        };
        self.companies
            .investments
            .by_investor
            .get(tag)
            .and_then(|h| h.region.get(region))
            .and_then(|ids| ids.get(investment))
            .copied()
            .unwrap_or_default()
    }

    fn has_area_member(&self, tag: &str, region: &str, area: &str) -> bool {
        self.companies
            .members
            .get(region)
            .and_then(|m| m.get(tag))
            .is_some_and(|ids| ids.iter().any(|&id| self.area_of(id) == Some(area)))
    }

    fn investment_target(&self, tag: &str, area: &str) -> Result<(u32, &str), E> {
        let rules = self.trade_company_rules();
        if !rules.enabled {
            return Err(E::Disabled);
        }
        let ids = rules.investment_areas.get(area).ok_or(E::Geography)?;
        let first = *ids.first().ok_or(E::Geography)?;
        let region = self.trade_company_region(first).ok_or(E::Geography)?;
        if self.area_of(first) != Some(area)
            || ids
                .iter()
                .filter_map(|&id| self.trade_company_region(id))
                .any(|r| r != region)
        {
            return Err(E::Geography);
        }
        if !self.has_area_member(tag, region, area) {
            return Err(E::EmptyArea);
        }
        Ok((first, region))
    }

    fn check_region_limits(&self, tag: &str, first: u32, rule: &InvestmentRule) -> Result<(), E> {
        rule.exclusions
            .iter()
            .all(|(id, threshold)| {
                self.num_investments_in_trade_company_region(tag, first, id) < *threshold as usize
            })
            .then_some(())
            .ok_or(E::RegionLimit)
    }

    pub fn quote_company_investment(
        &self,
        tag: &str,
        area: &str,
        id: &str,
    ) -> Result<InvestmentQuote, E> {
        let (first, region) = self.investment_target(tag, area)?;
        let rules = &self.trade_company_rules().investments;
        let rule = rules.get(id).ok_or(E::UnknownInvestment)?;
        let owns = |name: &str| self.has_trade_company_investment_in_area(tag, first, name);
        if owns(id) || rule.upgrades_to.as_deref().is_some_and(owns) {
            return Err(E::Unchanged);
        }
        let replaces = rules
            .iter()
            .find(|(_, r)| r.upgrades_to.as_deref() == Some(id))
            .map(|(id, _)| id.clone());
        if replaces.as_deref().is_some_and(|lower| !owns(lower)) {
            return Err(E::UpgradeRequired);
        }
        self.check_region_limits(tag, first, rule)?;
        let base = rule.cost;
        if base < Money::ZERO {
            return Err(E::InvalidState);
        }
        let (cost_permille, inflation_permille, price) = self.investment_price(tag, base);
        if self.country(tag).ok_or(E::Ownership)?.finances.treasury() < price {
            return Err(E::InsufficientFunds);
        }
        Ok(InvestmentQuote {
            revision: self.provinces[&first].administration_revision,
            row: Row {
                investor: tag.into(),
                region: region.into(),
                area: area.into(),
                investment: id.into(),
            },
            first_province: first,
            replaces,
            base,
            cost_permille,
            inflation_permille,
            price,
        })
    }

    pub fn capture_company_investments(&self) -> Vec<Row> {
        self.companies.investments.rows.iter().cloned().collect()
    }

    pub(super) fn install_opening_company_investments(
        &mut self,
        investments: &[(u32, String, String)],
        date: GameDate,
    ) {
        let rules = &self.trade_company_rules().investments;
        let declared: BTreeSet<_> = investments
            .iter()
            .filter_map(|(id, investor, investment)| {
                rules.get(investment)?;
                let area = self.area_of(*id)?;
                let (_, region) = self.investment_target(investor, area).ok()?;
                if self.province(*id)?.owner.as_ref() != Some(investor)
                    || self.trade_company_region(*id) != Some(region)
                {
                    return None;
                }
                Some(Row {
                    investor: investor.clone(),
                    region: region.into(),
                    area: area.into(),
                    investment: investment.clone(),
                })
            })
            .collect();
        if declared.is_empty() {
            return;
        }
        let mut region_counts = BTreeMap::new();
        let mut rows = BTreeSet::new();
        for row in &declared {
            let rule = &rules[&row.investment];
            if rule.upgrades_to.as_ref().is_some_and(|id| {
                declared.contains(&Row {
                    investment: id.clone(),
                    ..row.clone()
                })
            }) {
                continue;
            }
            if let Some(limit) = region_copy_limit(rule, &row.investment) {
                let count = region_counts
                    .entry((&row.investor, &row.region, &row.investment))
                    .or_insert(0);
                if *count >= limit {
                    continue;
                }
                *count += 1;
            }
            rows.insert(row.clone());
        }
        let mut installed = Investments::compile(self, rows);
        installed.opening = Some((date, installed.rows.clone().into()));
        self.companies.investments = installed.into();
    }

    /// Restore final tiers directly. Do not replay purchases, charge cash or
    /// change the stored sailor inventory when reconstructing derived effects.
    pub fn restore_company_investments(&mut self, saved: Vec<Row>) -> Result<(), E> {
        let mut rows = BTreeSet::new();
        for row in saved {
            let (_, region) = self.investment_target(&row.investor, &row.area)?;
            if region != row.region
                || !self
                    .trade_company_rules()
                    .investments
                    .contains_key(&row.investment)
                || !rows.insert(row)
            {
                return Err(E::InvalidState);
            }
        }
        let next = Investments::compile(self, rows);
        let rows = &next.rows;
        for row in rows {
            let rule = &self.trade_company_rules().investments[&row.investment];
            if rule.upgrades_to.as_ref().is_some_and(|id| {
                rows.contains(&Row {
                    investment: id.clone(),
                    ..row.clone()
                })
            }) {
                return Err(E::InvalidState);
            }
            let counts = &next.by_investor[&row.investor].region[&row.region];
            for (other, limit) in &rule.exclusions {
                let count = counts.get(other).copied().unwrap_or_default();
                if other == &row.investment {
                    if count > *limit as usize {
                        return Err(E::RegionLimit);
                    }
                } else if count >= *limit as usize {
                    // 互斥双方都须来自同一开局，换投资国或换地区都要重新校验。
                    let historical = next.opening.as_ref().is_some_and(|(_, opening)| {
                        opening.contains(row)
                            && rows
                                .iter()
                                .filter(|r| {
                                    r.investor == row.investor
                                        && r.region == row.region
                                        && &r.investment == other
                                })
                                .all(|r| opening.contains(r))
                    });
                    if !historical {
                        return Err(E::RegionLimit);
                    }
                }
            }
        }
        self.companies.investments = next.into();
        Ok(())
    }

    fn replace_investments(&mut self, tag: &str, region: &str, area: &str, rows: BTreeSet<Row>) {
        let rules = self.trade_company_rules();
        let ids: BTreeSet<u32> = rules.regions[region]
            .iter()
            .chain(&rules.investment_areas[area])
            .copied()
            .collect();
        let others: BTreeSet<_> = ids
            .iter()
            .filter_map(|&id| self.province(id)?.owner.clone())
            .filter(|owner| owner != tag)
            .collect();
        // A regional autonomy change can alter foreign port capacity as well.
        let stock: Vec<_> = others
            .into_iter()
            .map(|owner| (self.sailors(&owner), owner))
            .collect();
        self.change_sailor_capacity(tag, |w| {
            w.companies.investments = Investments::compile(w, rows).into();
        });
        for ((available, cap), owner) in stock {
            if cap != self.sailors(&owner).1 {
                self.preserve_sailors(&owner, available);
            }
        }
        self.companies.revision += 1;
        let domains = D::TRADE_COMPANIES
            | D::MODIFIERS
            | D::TREASURY
            | D::MANPOWER
            | D::MILITARY
            | D::TRADE
            | D::SCRIPT
            | D::PROVINCE_ECO;
        self.change_log.country(domains, tag);
        for id in ids {
            if let Some(p) = self.provinces.get_mut(&id) {
                p.administration_revision += 1;
                self.change_log.province(domains, id, p.owner.as_deref());
            }
        }
    }

    pub(super) fn update_investment_membership(
        &mut self,
        id: u32,
        tag: &str,
        region: &str,
        next: Option<CompanyProvince>,
    ) {
        let Some(area) = self
            .area_of(id)
            .filter(|a| {
                self.companies
                    .investments
                    .by_investor
                    .get(tag)
                    .is_some_and(|h| h.area.contains_key(*a))
            })
            .map(str::to_owned)
        else {
            self.companies.replace(id, next);
            return;
        };
        self.change_sailor_capacity(tag, |w| {
            w.companies.replace(id, next);
            if !w.has_area_member(tag, region, &area) {
                let mut rows = w.companies.investments.rows.clone();
                rows.retain(|r| r.investor != tag || r.region != region || r.area != area);
                w.replace_investments(tag, region, &area, rows);
            }
        });
    }

    fn purchase_investment(&mut self, quote: &InvestmentQuote) {
        let row = &quote.row;
        let mut rows = self.companies.investments.rows.clone();
        if let Some(id) = &quote.replaces {
            rows.remove(&Row {
                investment: id.clone(),
                ..row.clone()
            });
        }
        rows.insert(row.clone());
        self.countries
            .get_mut(&row.investor)
            .unwrap()
            .finances
            .spend(quote.price);
        self.replace_investments(&row.investor, &row.region, &row.area, rows);
    }

    /// A batch is evaluated in order on a copy-on-write candidate. An upgrade
    /// can follow its prerequisite. Failure leaves all earlier orders unspent.
    fn plan_investments(
        &self,
        tag: &str,
        orders: &[(&str, &str)],
        date: GameDate,
        ledger: &mut TradeLedger,
    ) -> Result<InvestmentPlan, E> {
        if orders.is_empty() {
            return Err(E::EmptyArea);
        }
        let mut next = self.clone();
        let mut purchases = Vec::new();
        let mut regions = BTreeSet::new();
        let mut affected = BTreeSet::new();
        let mut total = Money::ZERO;
        for &(area, id) in orders {
            let quote = next.quote_company_investment(tag, area, id)?;
            next.purchase_investment(&quote);
            regions.insert(quote.row.region.clone());
            affected.extend(&self.trade_company_rules().regions[&quote.row.region]);
            affected.extend(&self.trade_company_rules().investment_areas[area]);
            total += quote.price;
            purchases.push(quote);
        }
        let recalled = next.settle_company_regions(regions, BTreeSet::from([tag.to_owned()]), date);
        let sources = affected
            .iter()
            .filter_map(|&id| self.trade_graph().province_node(id))
            .chain(recalled.iter().map(|(_, node)| node.as_str()))
            .collect();
        let (trade_before, trade_after) = ledger.company_income(self, &next, tag, &sources, false);
        let monthly_balance_delta = next.forecast_with_trade(tag, date, trade_after).balance()
            - self.forecast_with_trade(tag, date, trade_before).balance();
        Ok(InvestmentPlan {
            next,
            affected: affected.into_iter().collect(),
            recalled,
            quote: InvestmentBatchQuote {
                purchases,
                total,
                trade_before,
                trade_after,
                monthly_balance_delta,
            },
        })
    }

    pub fn quote_company_investments(
        &self,
        tag: &str,
        orders: &[(&str, &str)],
        date: GameDate,
    ) -> Result<InvestmentBatchQuote, E> {
        Ok(self
            .plan_investments(tag, orders, date, &mut TradeLedger::default())?
            .quote)
    }

    pub fn buy_company_investment(
        &mut self,
        tag: &str,
        expected: &InvestmentQuote,
        date: GameDate,
    ) -> Result<(), E> {
        let orders = [(expected.row.area.as_str(), expected.row.investment.as_str())];
        let plan = self.plan_investments(tag, &orders, date, &mut TradeLedger::default())?;
        if plan.quote.purchases[0] != *expected {
            return Err(E::Stale);
        }
        *self = plan.next;
        Ok(())
    }

    pub fn buy_company_investments(
        &mut self,
        tag: &str,
        expected: &InvestmentBatchQuote,
        date: GameDate,
    ) -> Result<(), E> {
        self.commit_investments(tag, expected, date, &mut TradeLedger::default())
    }

    pub(in crate::world) fn commit_investments(
        &mut self,
        tag: &str,
        expected: &InvestmentBatchQuote,
        date: GameDate,
        ledger: &mut TradeLedger,
    ) -> Result<(), E> {
        let orders: Vec<_> = expected
            .purchases
            .iter()
            .map(|q| (q.row.area.as_str(), q.row.investment.as_str()))
            .collect();
        let plan = self.plan_investments(tag, &orders, date, ledger)?;
        if plan.quote != *expected {
            return Err(E::Stale);
        }
        let previous = self.change_log.revision;
        *self = plan.next;
        let recalled: Vec<_> = plan
            .recalled
            .iter()
            .map(|(t, n)| (t.as_str(), n.as_str()))
            .collect();
        ledger.regional_committed(self, previous, &[], &plan.affected, &recalled, None);
        Ok(())
    }
}

struct InvestmentPlan {
    next: World,
    affected: Vec<u32>,
    recalled: Vec<(String, String)>,
    quote: InvestmentBatchQuote,
}

impl World {
    pub(in crate::world) fn migrate_investments(&mut self, m: &crate::identity::Move) {
        let rows = self
            .capture_company_investments()
            .into_iter()
            .filter(|r| r.investor != m.new.tag)
            .map(|mut r| {
                m.tag(&mut r.investor);
                r
            })
            .collect();
        self.companies.investments = Investments::compile(self, rows).into();
    }
}
