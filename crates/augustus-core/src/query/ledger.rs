// SPDX-License-Identifier: GPL-3.0-only

use super::{LedgerPolicy, TradeSummary, View};
use crate::{CasusBelli, GameDate, ModifierKey, Money, ShipKind, UnitKind, WarParticipant, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LedgerPageKind {
    Country,
    Army,
    Navy,
    Economy,
    Trade,
    Wars,
    Relations,
}

/// Redact the entire numeric block together. The tag, capital and filter
/// flags remain usable without exposing a rank or a partial total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LedgerPage {
    Country(Vec<CountryRow<CountryStats>>),
    Army(Vec<CountryRow<Option<ArmyStats>>>),
    Navy(Vec<CountryRow<Option<NavyStats>>>),
    Economy(Vec<CountryRow<Option<EconomyStats>>>),
    Trade(Vec<TradeSummary>),
    Wars(Vec<WarRow>),
    Relations(Vec<CountryRow<RelationStats>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerFlags {
    pub known: bool,
    pub neighbor: bool,
    pub at_war: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryRow<T> {
    /// Also keys static country metadata (name and government).
    pub tag: String,
    pub province: u32,
    pub flags: LedgerFlags,
    pub stats: T,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryStats {
    pub religion: Option<String>,
    pub provinces: u32,
    pub dev: u32,
    pub tech: u32,
    pub stability: i8,
    pub prestige_milli: i32,
    pub legitimacy_milli: u32,
    pub score_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmyStats {
    pub infantry: u32,
    pub cavalry: u32,
    pub artillery: u32,
    pub men: u64,
    pub limit: u64,
    pub manpower: u64,
    pub capacity: u64,
    pub morale_milli: u32,
    pub discipline_percent: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavyStats {
    pub heavy: u32,
    pub light: u32,
    pub galley: u32,
    pub transport: u32,
    pub ships: u32,
    pub limit: u64,
    pub sailors: u32,
    pub morale_milli: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EconomyStats {
    pub income: Money,
    pub tax: Money,
    pub production: Money,
    pub trade: Money,
    pub expense: Money,
    pub net: Money,
    pub treasury: Money,
    pub loans: u32,
    /// Current inflation, including changes since the last settlement.
    pub inflation: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarRow {
    pub war_id: u32,
    pub attacker: String,
    pub defender: String,
    pub date: GameDate,
    pub province: u32,
    pub flags: LedgerFlags,
    pub score_milli: i64,
    pub attack: Option<u64>,
    pub defense: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationStatus {
    Own,
    War,
    Subject,
    Ally,
    Truce,
    Rival,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationStats {
    pub status: RelationStatus,
    pub opinion_milli: i32,
    pub reputation: Money,
    pub allies: u32,
    pub subjects: u32,
}

impl View<'_> {
    pub(super) fn neighbors(&self) -> HashSet<&str> {
        let s = self.world;
        let own = self.controller().ok();
        let mut neighbors = HashSet::new();
        if let Some(actor) = own {
            neighbors.insert(actor);
            for id in s.owned_land_provinces(actor) {
                if let Some(edges) = s.land_neighbors(id) {
                    neighbors.extend(
                        edges
                            .keys()
                            .filter_map(|&n| s.province(n)?.owner.as_deref()),
                    );
                }
            }
        }
        neighbors
    }

    pub(super) fn ledger(&self, page: LedgerPageKind, policy: LedgerPolicy) -> LedgerPage {
        use LedgerPageKind::*;
        let s = self.world;
        let own = self.controller().ok();
        let dip = s.diplomacy();
        let permitted = |tag: &str| {
            policy == LedgerPolicy::Standard
                || own.is_some_and(|actor| {
                    actor == tag || dip.subject(tag).is_some_and(|r| r.overlord == actor)
                })
        };
        let neighbors = self.neighbors();
        let flags = |tag: &str| LedgerFlags {
            known: true,
            neighbor: neighbors.contains(tag),
            at_war: s.wars_of(tag).next().is_some(),
        };
        if page == Trade {
            return LedgerPage::Trade(self.trade_ledger(&neighbors, policy));
        }
        let forecast = page == Economy
            && s.country_entries().any(|(tag, c)| {
                permitted(tag)
                    && self.known(tag)
                    && c.finances.last_settlement().is_none()
                    && s.owned_land_provinces(tag).next().is_some()
            });
        let forces = if matches!(page, Army | Navy | Wars) || forecast {
            forces(s, page, permitted)
        } else {
            HashMap::new()
        };
        if page == Wars {
            let strength = |side: &BTreeMap<String, WarParticipant>| -> Option<u64> {
                side.keys()
                    .map(|tag| {
                        permitted(tag).then(|| forces.get(tag.as_str()).map_or(0, |f| f.men))
                    })
                    .sum()
            };
            let mut rows = vec![];
            for tag in s.country_tags() {
                for w in s.wars_of(tag).filter(|w| w.attacker() == tag) {
                    let participants = || w.attackers().keys().chain(w.defenders().keys());
                    if !participants().any(|t| self.known(t)) {
                        continue;
                    }
                    let a = w.attacker();
                    let b = w.defender();
                    let province = s
                        .historical_goal_province(w)
                        .or_else(|| match w.casus_belli() {
                            CasusBelli::Conquest { province }
                            | CasusBelli::Reconquest { province }
                            | CasusBelli::ImperialBan { province } => Some(province),
                            _ => w
                                .battles()
                                .last()
                                .map(|x| x.province())
                                .or_else(|| s.country(b)?.capital),
                        })
                        .filter(|&id| self.explored(id))
                        .unwrap_or_default();
                    rows.push(WarRow {
                        war_id: w.id(),
                        attacker: a.into(),
                        defender: b.into(),
                        date: w.started_on(),
                        province,
                        flags: LedgerFlags {
                            known: true,
                            neighbor: neighbors.contains(a) || neighbors.contains(b),
                            at_war: true,
                        },
                        score_milli: s.war_score(a, w.id()).map_or(0, |v| v.total_milli),
                        attack: strength(w.attackers()),
                        defense: strength(w.defenders()),
                    });
                }
            }
            return LedgerPage::Wars(rows);
        }
        let rows = s.country_entries().filter_map(|(tag, c)| {
            let first = s.owned_land_provinces(tag).next()?;
            self.known(tag)
                .then(|| (tag.as_str(), c, c.capital.unwrap_or(first), flags(tag)))
        });
        let empty = Forces::default();
        match page {
            Country => {
                let rolls = provinces(s, false, |_| true);
                LedgerPage::Country(
                    rows.map(|(tag, c, province, flags)| {
                        let p = &rolls[tag];
                        let dev = p.tax_total + p.prod_total + p.mp_total;
                        let tech = c.adm_tech.unwrap_or_default()
                            + c.dip_tech.unwrap_or_default()
                            + c.mil_tech.unwrap_or_default();
                        CountryRow {
                            tag: tag.into(),
                            province,
                            flags,
                            stats: CountryStats {
                                religion: c.religion.clone(),
                                provinces: p.count,
                                dev,
                                tech,
                                stability: c.stability,
                                prestige_milli: c.prestige_milli,
                                legitimacy_milli: c.legitimacy_milli,
                                score_milli: i64::from(dev + tech) * 1000
                                    + i64::from(c.prestige_milli),
                            },
                        }
                    })
                    .collect(),
                )
            }
            Army => LedgerPage::Army(
                rows.map(|(tag, _, province, flags)| {
                    let stats = permitted(tag).then(|| {
                        let f = forces.get(tag).unwrap_or(&empty);
                        let mp = s.country_manpower(tag).expect("land owner");
                        ArmyStats {
                            infantry: f.land[UnitKind::Infantry as usize],
                            cavalry: f.land[UnitKind::Cavalry as usize],
                            artillery: f.land[UnitKind::Artillery as usize],
                            men: f.men,
                            limit: s.country_land_force_limit(tag).unwrap_or_default(),
                            manpower: mp.available,
                            capacity: mp.capacity,
                            morale_milli: s.country_morale_milli(tag),
                            discipline_percent: factor(s, tag, ModifierKey::Discipline)
                                * Money::from(100),
                        }
                    });
                    CountryRow {
                        tag: tag.into(),
                        province,
                        flags,
                        stats,
                    }
                })
                .collect(),
            ),
            Navy => LedgerPage::Navy(
                rows.map(|(tag, _, province, flags)| {
                    let stats = permitted(tag).then(|| {
                        let f = forces.get(tag).unwrap_or(&empty);
                        let ships = f.ships.iter().sum::<u32>();
                        NavyStats {
                            heavy: f.ships[ShipKind::Heavy as usize],
                            light: f.ships[ShipKind::Light as usize],
                            galley: f.ships[ShipKind::Galley as usize],
                            transport: f.ships[ShipKind::Transport as usize],
                            ships,
                            limit: s.country_naval_force_limit(tag).unwrap_or_default(),
                            sailors: s.sailors(tag).0,
                            morale_milli: Money::from(f.morale) / Money::from(ships.max(1)),
                        }
                    });
                    CountryRow {
                        tag: tag.into(),
                        province,
                        flags,
                        stats,
                    }
                })
                .collect(),
            ),
            Economy => {
                let visible: HashSet<_> = s
                    .country_tags()
                    .filter(|t| permitted(t) && self.known(t))
                    .map(String::as_str)
                    .collect();
                let rolls = provinces(s, forecast, |t| visible.contains(t));
                let projection = forecast.then(|| s.trade_projection());
                LedgerPage::Economy(
                    rows.map(|(tag, _, province, flags)| {
                        let stats = permitted(tag).then(|| {
                            economy(
                                tag,
                                s,
                                &rolls[tag],
                                forces.get(tag).unwrap_or(&empty),
                                projection
                                    .as_ref()
                                    .and_then(|p| p.income.get(tag))
                                    .copied()
                                    .unwrap_or_default(),
                            )
                        });
                        CountryRow {
                            tag: tag.into(),
                            province,
                            flags,
                            stats,
                        }
                    })
                    .collect(),
                )
            }
            Relations => {
                let mut subjects = HashMap::<&str, u32>::new();
                for tag in s.country_tags() {
                    if let Some(r) = dip.subject(tag) {
                        *subjects.entry(&r.overlord).or_default() += 1;
                    }
                }
                LedgerPage::Relations(
                    rows.map(|(tag, _, province, flags)| {
                        let status = match own {
                            Some(p) if p == tag => RelationStatus::Own,
                            Some(p) if s.at_war(p, tag) => RelationStatus::War,
                            Some(p) if dip.subject_pair(p, tag) => RelationStatus::Subject,
                            Some(p) if dip.allied(p, tag) => RelationStatus::Ally,
                            Some(p)
                                if s.truce_between(p, tag)
                                    .is_some_and(|t| t.active_on(self.date)) =>
                            {
                                RelationStatus::Truce
                            }
                            Some(p) if dip.rival(p, tag) => RelationStatus::Rival,
                            _ => RelationStatus::Neutral,
                        };
                        CountryRow {
                            tag: tag.into(),
                            province,
                            flags,
                            stats: RelationStats {
                                status,
                                opinion_milli: own
                                    .and_then(|p| s.opinion_milli(tag, p))
                                    .unwrap_or_default(),
                                reputation: s
                                    .country_modifier_breakdown(
                                        tag,
                                        ModifierKey::DiplomaticReputation,
                                    )
                                    .map_or(Money::ZERO, |m| m.flat_total),
                                allies: dip.allies_of(tag).count() as u32,
                                subjects: subjects.get(tag).copied().unwrap_or_default(),
                            },
                        }
                    })
                    .collect(),
                )
            }
            Trade | Wars => unreachable!(),
        }
    }
}

#[derive(Default)]
struct ProvinceRollup {
    count: u32,
    tax_total: u32,
    prod_total: u32,
    mp_total: u32,
    tax: Money,
    production: Money,
    fort: Money,
}

#[derive(Default)]
struct Forces {
    land: [u32; 3],
    men: u64,
    ships: [u32; 4],
    morale: u64,
    army: Money,
    navy: Money,
}

pub(super) fn factor(s: &World, tag: &str, key: ModifierKey) -> Money {
    s.country_modifier_breakdown(tag, key)
        .map_or(Money::ONE, |b| b.factor_with_floor(Money::ZERO))
}

fn provinces(
    s: &World,
    economy: bool,
    include: impl Fn(&str) -> bool,
) -> HashMap<&str, ProvinceRollup> {
    let mut map = HashMap::<&str, ProvinceRollup>::new();
    for (&id, p) in s.province_entries() {
        let Some(owner) = p.owner.as_deref() else {
            continue;
        };
        if include(owner) {
            let r = map.entry(owner).or_default();
            r.count += 1;
            r.tax_total += p.development.tax.unwrap_or_default();
            r.prod_total += p.development.production.unwrap_or_default();
            r.mp_total += p.development.manpower.unwrap_or_default();
            if economy && s.is_city(id) {
                r.fort += s.province_monthly_fort_maintenance(id).unwrap_or_default();
            }
        }
        // Occupation redirects income even when the owner is outside the seat's ledger.
        let controller = p.controller.as_deref().unwrap_or(owner);
        if economy && include(controller) && s.is_city(id) {
            let recipient = map.entry(controller).or_default();
            recipient.production += s.province_monthly_production(id).unwrap_or_default();
        }
    }
    if economy {
        for (tag, tax) in s.monthly_taxes(map.keys().copied()) {
            map.get_mut(tag).unwrap().tax = tax;
        }
    }
    map
}

fn forces(
    s: &World,
    page: LedgerPageKind,
    permitted: impl Fn(&str) -> bool,
) -> HashMap<&str, Forces> {
    let mut map = HashMap::<&str, Forces>::new();
    if matches!(
        page,
        LedgerPageKind::Army | LedgerPageKind::Wars | LedgerPageKind::Economy
    ) {
        for a in s.army_rows().values().filter(|a| permitted(&a.country)) {
            let f = map.entry(&a.country).or_default();
            for r in &a.regiments {
                f.land[r.kind as usize] += 1;
                f.men += u64::from(r.strength);
                if page == LedgerPageKind::Economy {
                    f.army += s.military_rules().annual_maintenance(r.kind);
                }
            }
        }
    }
    if matches!(page, LedgerPageKind::Navy | LedgerPageKind::Economy) {
        for fleet in s.fleets().values().filter(|f| permitted(&f.country)) {
            let f = map.entry(&fleet.country).or_default();
            for (&id, model) in &fleet.ships {
                if let Some(ship) = s.ship_definition(model) {
                    f.ships[ship.kind as usize] += 1;
                    f.morale += u64::from(fleet.ship_condition(id).morale);
                    f.navy += ship.annual_maintenance;
                }
            }
        }
    }
    map
}

fn economy(tag: &str, s: &World, p: &ProvinceRollup, f: &Forces, trade: Money) -> EconomyStats {
    let finances = &s.country(tag).unwrap().finances;
    let (income, tax, production, trade, expense) = if let Some(m) = finances.last_settlement() {
        let income = m.tax + m.production + m.trade + m.vassal_income;
        (income, m.tax, m.production, m.trade, income - m.balance())
    } else {
        // Before the first settlement use current province yields and fielded upkeep.
        let rules = s.military_rules();
        let limit = s.country_land_force_limit(tag).unwrap_or_default();
        let extra = rules.excess_annual_maintenance(
            f.army,
            f.land.iter().copied().sum::<u32>().into(),
            limit,
        );
        let ratio = Money::new((500 + finances.army_maintenance_permille() / 2).into(), 3)
            * factor(s, tag, ModifierKey::LandMaintenanceModifier);
        let interest: Money = finances.loans().iter().map(|l| l.annual_interest()).sum();
        let ships = u64::from(f.ships.iter().sum::<u32>());
        let naval_upkeep = if ships == 0 {
            Money::ZERO
        } else {
            let cap = s.country_naval_force_limit(tag).unwrap_or_default().max(1);
            let excess = Money::from(ships.saturating_sub(cap))
                * rules.naval_forcelimit_extra_cost_factor
                / Money::from(cap);
            f.navy * (Money::ONE + excess)
        };
        let cost = p.fort
            + s.colony_maintenance(tag)
            + s.missionary_maintenance(tag)
            + ((f.army + extra) * ratio + naval_upkeep + interest) / Money::from(12);
        (
            p.tax + p.production + trade,
            p.tax,
            p.production,
            trade,
            cost,
        )
    };
    EconomyStats {
        income,
        tax,
        production,
        trade,
        expense,
        net: income - expense,
        treasury: finances.treasury(),
        loans: finances.loans().len() as u32,
        inflation: Some(finances.inflation),
    }
}
