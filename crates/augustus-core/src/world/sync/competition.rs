// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectionBadge {
    pub power: u8,
    pub leader: bool,
    pub mana: bool,
}
impl ProjectionBadge {
    pub fn new(power: u8) -> Self {
        Self {
            power,
            leader: power >= 25,
            mana: power >= 50,
        }
    }
    pub fn valid(self) -> bool {
        self.power <= 100 && self == Self::new(self.power)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PublicCompetition {
    pub(in crate::world) rivals: Map<String, Vec<String>>,
    pub(in crate::world) embargoes: Map<String, Vec<String>>,
    pub(in crate::world) power: Map<String, ProjectionBadge>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SeatCompetition {
    public: PublicCompetition,
    centers: Map<u32, u32>,
    ports: Map<String, u32>,
    quotes: Option<Vec<(String, u64, u8)>>,
    ledger: Option<Map<String, i64>>,
    versions: [u64; 2],
}

impl SeatCompetition {
    pub(super) fn project(
        &mut self,
        w: &World,
        view: &View<'_>,
        humans: &[&str],
        patch: &mut AuthoritativeDelta,
    ) {
        let mut public = PublicCompetition::default();
        for id in w.rivalry.accounts.keys() {
            let tag = &id.tag;
            let Some(mut row) = w.rivalry_sync_snapshot(tag, |t| view.known(t)) else {
                continue;
            };
            if !row.rivals.is_empty() {
                row.rivals.sort();
                public.rivals.insert(tag.clone(), row.rivals);
            }
            if !row.embargoes.is_empty() {
                row.embargoes.sort();
                public.embargoes.insert(tag.clone(), row.embargoes);
            }
            if row.power > 0 {
                public
                    .power
                    .insert(tag.clone(), ProjectionBadge::new(row.power));
            }
        }
        if self.public != public {
            let e = patch.extensions_mut();
            e.rivals = diff(&self.public.rivals, &public.rivals);
            e.embargoes = diff(&self.public.embargoes, &public.embargoes);
            e.power_projection = diff(&self.public.power, &public.power);
            self.public = public;
        }
        let centers = w
            .trade_sites
            .levels
            .iter()
            .filter(|(id, _)| view.explored(**id))
            .map(|(&id, &v)| (id, u32::from(v)))
            .collect();
        if self.centers != centers {
            patch.extensions_mut().trade_centers = diff(&self.centers, &centers);
            self.centers = centers;
        }
        let Some(tag) = view.own.filter(|t| !view.observer && humans.contains(t)) else {
            if let Some(tag) = view.own.filter(|_| !view.observer) {
                if self.ledger.is_some() {
                    patch
                        .extensions_mut()
                        .projection_version
                        .insert(tag.into(), None);
                }
                if self.quotes.is_some() {
                    patch
                        .extensions_mut()
                        .rivalry_quote_version
                        .insert(tag.into(), None);
                }
                if self.ports.contains_key(tag) {
                    patch
                        .extensions_mut()
                        .independent_ports
                        .insert(tag.into(), None);
                }
            }
            self.ledger = None;
            self.quotes = None;
            self.ports.clear();
            return;
        };
        let ports = w
            .independent_trade_port(tag)
            .filter(|id| view.explored(*id))
            .map(|id| (tag.to_owned(), id))
            .into_iter()
            .collect();
        if self.ports != ports {
            patch.extensions_mut().independent_ports = diff(&self.ports, &ports);
            self.ports = ports;
        }
        if w.rivalry.rules.slots == 0 {
            return;
        }
        let quotes = w.rival_quote_inputs(tag, patch.date, |t| view.known(t));
        if self.quotes.as_ref() != Some(&quotes) {
            self.quotes = Some(quotes);
            self.versions[0] += 1;
            patch
                .extensions_mut()
                .rivalry_quote_version
                .insert(tag.into(), Some(self.versions[0]));
        }
        let ledger = w
            .rival_account(tag)
            .map(|a| a.ledger.clone())
            .unwrap_or_default();
        if self.ledger.as_ref() != Some(&ledger) {
            self.ledger = Some(ledger);
            self.versions[1] += 1;
            patch
                .extensions_mut()
                .projection_version
                .insert(tag.into(), Some(self.versions[1]));
        }
    }
}

impl DeltaExtensions {
    pub(super) fn valid_competition(
        &self,
        w: &World,
        states: &[u8],
        known: impl Fn(&str) -> bool,
    ) -> bool {
        self.rivals.iter().chain(&self.embargoes).all(|(a, row)| {
            row.as_ref().is_none_or(|targets| {
                known(a) && !targets.is_empty() && targets.iter().all(|b| a != b && known(b))
            })
        }) && self
            .power_projection
            .iter()
            .all(|(a, v)| v.is_none_or(|v| known(a) && v.valid()))
            && self.trade_centers.iter().all(|(&id, v)| {
                w.is_active_land(id)
                    && v.is_none_or(|v| v <= 3 && states.get(id as usize).is_some_and(|s| *s > 0))
            })
            && self
                .independent_ports
                .values()
                .flatten()
                .all(|&id| w.is_active_land(id) && states.get(id as usize).is_some_and(|s| *s > 0))
    }
}

impl World {
    pub(super) fn apply_competition(&mut self, p: &AuthoritativeDelta) {
        let state = &mut self.shadow_competition;
        for tag in &p.forgotten {
            state.power.remove(tag);
            for rows in [&mut state.rivals, &mut state.embargoes] {
                rows.remove(tag);
                for targets in rows.values_mut() {
                    targets.retain(|t| t != tag);
                }
            }
            self.change_log.domains.insert(D::RIVALRY);
        }
        for &(id, sight) in &p.visibility {
            if sight == 0 {
                self.trade_sites.levels.remove(&id);
            }
        }
        let Some(e) = p.extensions() else { return };
        write_rows(&mut state.rivals, &e.rivals);
        write_rows(&mut state.embargoes, &e.embargoes);
        write_rows(&mut state.power, &e.power_projection);
        if !e.rivals.is_empty()
            || !e.embargoes.is_empty()
            || !e.power_projection.is_empty()
            || !e.rivalry_quote_version.is_empty()
            || !e.projection_version.is_empty()
        {
            self.change_log.domains.insert(D::RIVALRY);
        }
        write_rows(
            &mut self.trade_sites.independent_trade_ports,
            &e.independent_ports,
        );
        if !e.trade_centers.is_empty() || !e.independent_ports.is_empty() {
            self.change_log
                .domains
                .insert(D::TRADE | D::PROVINCE_ECO | D::MODIFIERS);
            for (&id, &level) in &e.trade_centers {
                self.change_log.provinces.insert(id);
                if let Some(v) = level {
                    self.trade_sites.levels.insert(id, v as u8);
                } else {
                    self.trade_sites.levels.remove(&id);
                }
            }
        }
    }
}
