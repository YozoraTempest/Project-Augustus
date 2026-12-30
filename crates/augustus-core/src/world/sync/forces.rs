// SPDX-License-Identifier: GPL-3.0-only
use super::*;

// One-based indices in the installed sorted catalogs. Odd unit keys are fleets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ForceView {
    pub(in crate::world) mercenary_units: Map<u64, u32>,
    pub(in crate::world) commanders: Map<u64, (u32, u32)>,
    pub(in crate::world) blockade_coverage: Map<u32, u32>,
    pub(in crate::world) mercenary_reserves: Map<u64, u64>,
    pub(in crate::world) mercenary_quote_version: Map<String, u64>,
    pub(in crate::world) assignment_version: Map<String, u64>,
    pub(in crate::world) port_devastation: Map<u32, u32>,
    pub(in crate::world) devastation_units: Map<u32, Money>,
    pub(in crate::world) devastation_goods: Map<u32, i64>,
    pub(in crate::world) prosperous_goods: Map<u32, bool>,
}

type Offer = (String, Money, Money, [u32; 3], u64);
#[derive(Clone, Debug, Default)]
pub(super) struct SeatForces {
    rows: ForceView,
    quotes: Option<Vec<Offer>>,
    assignments: Option<Vec<(u32, Option<u64>)>>,
    versions: [u64; 2],
}

impl SeatForces {
    pub(super) fn project(
        &mut self,
        w: &World,
        v: &View<'_>,
        humans: &[&str],
        t: &Tables,
        p: &mut AuthoritativeDelta,
    ) {
        let mut next = ForceView::default();
        let private = v.own.filter(|tag| !v.observer && humans.contains(tag));
        let catalog = &w.script_catalog;
        let mut bind = |unit: u64, leader: u32| {
            let personality = w.generals()[&leader]
                .personality
                .as_ref()
                .and_then(|s| catalog.leader_traits.entries.keys().position(|k| k == s))
                .map_or(0, |n| n as u32 + 1);
            next.commanders.insert(unit, (leader, personality));
        };
        for (&id, a) in t.armies.iter().chain(t.cargo.values().flat_map(Map::iter)) {
            let key = u64::from(id);
            if let Some(g) = a.general_id() {
                bind(key << 1, g)
            }
            if let Some(c) = w.military.mercenaries.contracts.get(&id)
                && let Some(i) = catalog
                    .mercenaries
                    .templates
                    .keys()
                    .position(|k| k == &c.quote.template_id)
            {
                next.mercenary_units.insert(key, i as u32 + 1);
                if private == Some(a.country.as_str())
                    && let Some(pool) = w.mercenary_pool(id)
                {
                    next.mercenary_reserves.insert(key, pool.men());
                }
            }
        }
        for &id in t.fleets.keys() {
            if let Some(a) = w.fleets()[&id].admiral {
                bind((u64::from(id) << 1) | 1, a)
            }
        }
        for (id, c) in w.recompute_blockades(|f| w.fleet_siege(f)) {
            if v.visible(id)
                || private.is_some_and(|tag| w.provinces[&id].owner.as_deref() == Some(tag))
            {
                let level = u32::try_from((c * Money::from(100)).round()).unwrap_or_default();
                if level > 0 {
                    next.blockade_coverage.insert(id, level);
                }
            }
        }
        if let Some(tag) = private {
            if w.economy_rules.prosperity_goods_permille.is_some()
                && w.script_catalog.celestial_rules.enabled
            {
                for id in w
                    .owned_land_provinces(tag)
                    .filter(|&id| w.prosperous_goods(id))
                {
                    next.prosperous_goods.insert(id, true);
                }
            }
            for (&id, amount) in &w.land_conditions.devastation {
                if w.provinces[&id].owner.as_deref() != Some(tag) {
                    continue;
                }
                if !w.economy_rules.devastation_permille.is_empty() {
                    next.devastation_units.insert(id, *amount);
                }
                if let Some(rate) = w.devastation_goods(id, None) {
                    next.devastation_goods.insert(id, rate);
                }
                if w.port_sea(id).is_some() {
                    let value =
                        u32::try_from((*amount * Money::from(100) / Money::from(12)).round())
                            .unwrap_or_default();
                    if value > 0 {
                        next.port_devastation.insert(id, value);
                    }
                }
            }
            if !catalog.mercenaries.templates.is_empty()
                && let Some(capital) = w.country(tag).and_then(|c| c.capital)
            {
                let quotes = catalog
                    .mercenaries
                    .templates
                    .keys()
                    .filter_map(|k| w.quote_mercenary(tag, k, capital, p.date).ok())
                    .map(|q| (q.template_id, q.cost, q.monthly, q.units, q.capacity))
                    .collect();
                if self.quotes.as_ref() != Some(&quotes) {
                    self.quotes = Some(quotes);
                    self.versions[0] += 1;
                }
                next.mercenary_quote_version
                    .insert(tag.into(), self.versions[0]);
            }
            let bindings: Map<_, _> = next
                .commanders
                .iter()
                .map(|(&unit, &(id, _))| (id, unit))
                .collect();
            let assignments: Vec<_> = t
                .generals
                .iter()
                .filter(|(_, g)| g.country == tag)
                .map(|(&id, _)| (id, bindings.get(&id).copied()))
                .collect();
            if !assignments.is_empty() || self.assignments.is_some() {
                if self.assignments.as_ref() != Some(&assignments) {
                    self.assignments = Some(assignments);
                    self.versions[1] += 1;
                }
                next.assignment_version.insert(tag.into(), self.versions[1]);
            }
        } else {
            self.quotes = None;
            self.assignments = None;
        }
        if self.rows != next {
            let e = p.extensions_mut();
            e.mercenary_units = diff(&self.rows.mercenary_units, &next.mercenary_units);
            e.commanders = diff(&self.rows.commanders, &next.commanders);
            e.blockade_coverage = diff(&self.rows.blockade_coverage, &next.blockade_coverage);
            e.mercenary_reserves = diff(&self.rows.mercenary_reserves, &next.mercenary_reserves);
            e.mercenary_quote_version = diff(
                &self.rows.mercenary_quote_version,
                &next.mercenary_quote_version,
            );
            e.assignment_version = diff(&self.rows.assignment_version, &next.assignment_version);
            e.port_devastation = diff(&self.rows.port_devastation, &next.port_devastation);
            e.devastation_units = diff(&self.rows.devastation_units, &next.devastation_units);
            e.devastation_goods = diff(&self.rows.devastation_goods, &next.devastation_goods);
            e.prosperous_goods = diff(&self.rows.prosperous_goods, &next.prosperous_goods);
            self.rows = next;
        }
    }
}

impl AuthoritativeDelta {
    pub(super) fn valid_forces(&self, w: &World, states: &[u8], e: &DeltaExtensions) -> bool {
        let army = |key: &u32| {
            let land = match self.tables.armies.get(key) {
                Some(a) => a.as_ref(),
                None if w.shadow_target.is_some() => w.army_rows().get(key),
                None => None,
            };
            land.or_else(|| {
                self.tables
                    .cargo
                    .values()
                    .flatten()
                    .find_map(|m| m.get(key))
            })
            .or_else(|| {
                w.naval.cargo.iter().find_map(|(fleet, m)| {
                    if w.shadow_target.is_some() && !self.tables.cargo.contains_key(fleet) {
                        m.get(key)
                    } else {
                        None
                    }
                })
            })
        };
        let owned = |id: &u32| {
            !self.target.observer()
                && self.target.own().is_some_and(|tag| {
                    self.provinces
                        .get(id)
                        .and_then(|p| p.owner.as_ref())
                        .unwrap_or(&w.provinces[id].owner)
                        .as_deref()
                        == Some(tag)
                })
        };
        e.blockade_coverage.iter().all(|(&id, row)| {
            w.is_active_land(id)
                && row
                    .is_none_or(|n| n <= 100 && (states.get(id as usize) == Some(&2) || owned(&id)))
        }) && e
            .port_devastation
            .iter()
            .all(|(&id, row)| w.is_active_land(id) && row.is_none_or(|n| n <= 10000 && owned(&id)))
            && e.devastation_units.iter().all(|(&id, row)| {
                w.is_active_land(id)
                    && row.is_none_or(|n| {
                        owned(&id)
                            && !w.economy_rules.devastation_permille.is_empty()
                            && n > Money::ZERO
                            && n <= Money::from(1200)
                    })
            })
            && e.devastation_goods.iter().all(|(&id, row)| {
                w.is_active_land(id)
                    && row.is_none_or(|n| {
                        owned(&id)
                            && w.economy_rules
                                .devastation_goods_permille
                                .is_some_and(|rate| (rate.min(0)..=rate.max(0)).contains(&n))
                    })
            })
            && e.prosperous_goods.iter().all(|(&id, row)| {
                w.is_active_land(id)
                    && row.is_none_or(|active| {
                        active
                            && owned(&id)
                            && w.script_catalog.celestial_rules.enabled
                            && w.economy_rules.prosperity_goods_permille.is_some()
                    })
            })
            && e.mercenary_units.iter().all(|(&id, row)| {
                u32::try_from(id).is_ok()
                    && row.is_none_or(|i| {
                        i > 0
                            && i as usize <= w.script_catalog.mercenaries.templates.len()
                            && army(&(id as u32)).is_some()
                    })
            })
            && e.commanders.iter().all(|(&unit, row)| {
                unit >= 2
                    && u32::try_from(unit >> 1).is_ok()
                    && row.is_none_or(|(id, i)| {
                        let key = (unit >> 1) as u32;
                        let leader = match self.tables.generals.get(&id) {
                            Some(row) => row.as_ref(),
                            None if w.shadow_target.is_some() => w.generals().get(&id),
                            None => None,
                        };
                        let Some(l) = leader else { return false };
                        if l.is_admiral != (unit & 1 == 1)
                            || i as usize > w.script_catalog.leader_traits.entries.len()
                        {
                            return false;
                        }
                        if l.is_admiral {
                            match self.tables.fleets.get(&key) {
                                Some(f) => f.as_ref(),
                                None if w.shadow_target.is_some() => w.fleets().get(&key),
                                None => None,
                            }
                            .is_some_and(|f| f.country == l.country)
                        } else {
                            army(&key).is_some_and(|a| {
                                a.general_id() == Some(id) && a.country == l.country
                            })
                        }
                    })
            })
            && e.mercenary_reserves.iter().all(|(&id, row)| {
                row.is_none()
                    || u32::try_from(id).is_ok_and(|key| {
                        let hired = e.mercenary_units.get(&id).map_or_else(
                            || w.shadow_forces.mercenary_units.contains_key(&id),
                            Option::is_some,
                        );
                        hired
                            && army(&key)
                                .is_some_and(|a| Some(a.country.as_str()) == self.target.own())
                    })
            })
    }
}

impl World {
    pub fn projected_company_reserve(&self, id: u32) -> Option<u64> {
        self.shadow_forces
            .mercenary_reserves
            .get(&u64::from(id))
            .copied()
    }
    pub(super) fn apply_forces(&mut self, p: &AuthoritativeDelta) {
        let state = &mut self.shadow_forces;
        if let Some(e) = p.extensions() {
            write_rows(&mut state.mercenary_units, &e.mercenary_units);
            write_rows(&mut state.commanders, &e.commanders);
            write_rows(&mut state.blockade_coverage, &e.blockade_coverage);
            write_rows(&mut state.mercenary_reserves, &e.mercenary_reserves);
            write_rows(
                &mut state.mercenary_quote_version,
                &e.mercenary_quote_version,
            );
            write_rows(&mut state.assignment_version, &e.assignment_version);
            write_rows(&mut state.port_devastation, &e.port_devastation);
            if !e.devastation_units.is_empty() {
                write_rows(&mut state.devastation_units, &e.devastation_units);
                self.change_log
                    .mark(D::PROVINCE_ECO | D::MODIFIERS | D::MANPOWER | D::MILITARY | D::TRADE);
                self.change_log.provinces.extend(e.devastation_units.keys());
            }
            write_rows(&mut state.devastation_goods, &e.devastation_goods);
            write_rows(&mut state.prosperous_goods, &e.prosperous_goods);
            if !e.devastation_goods.is_empty() || !e.prosperous_goods.is_empty() {
                self.change_log
                    .mark(D::MODIFIERS | D::PROVINCE_ECO | D::TRADE | D::TREASURY);
                self.change_log
                    .provinces
                    .extend(e.devastation_goods.keys().chain(e.prosperous_goods.keys()));
            }
            if !e.mercenary_units.is_empty()
                || !e.mercenary_reserves.is_empty()
                || !e.mercenary_quote_version.is_empty()
            {
                self.change_log.mark(D::MERCENARIES);
            }
            if !e.commanders.is_empty() || !e.assignment_version.is_empty() {
                self.change_log.mark(D::LEADERS);
            }
            if !e.port_devastation.is_empty() || !e.blockade_coverage.is_empty() {
                self.change_log.mark(D::BLOCKADES | D::PROVINCE_ECO);
                self.change_log
                    .provinces
                    .extend(e.port_devastation.keys().chain(e.blockade_coverage.keys()));
            }
        }
        for (&id, f) in &mut self.naval.fleets {
            f.admiral = state
                .commanders
                .get(&((u64::from(id) << 1) | 1))
                .map(|v| v.0);
        }
    }
}
