// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DirtyDomains as D, GameDate, Money, RebelFaction, World,
    revolution_types::{MilliPoints, RevolutionBlock as Block},
    script::{EffectStmt as E, ScopeTarget, TimedModifier},
};

impl World {
    pub(in crate::world::revolution) fn revolutionary_republic(&self, tag: &str) -> bool {
        [
            "revolutionary_republic_reform",
            "junior_revolutionary_republic_reform",
        ]
        .iter()
        .any(|r| self.has_reform(tag, r) == Some(true))
    }
    pub(in crate::world::revolution) fn revolution_rebel_site(
        &self,
        tag: &str,
        empire: bool,
    ) -> Option<u32> {
        let capital = self.country(tag)?.capital?;
        let limit = |id| self.province_supply_limit(id).unwrap_or(0);
        self.owned_land_provinces(tag)
            .filter(|&id| {
                if id == capital {
                    return false;
                }
                if empire
                    && (!self.provinces[&id].cores.contains(tag)
                        || self
                            .script_geography
                            .get(&id)
                            .and_then(|g| g.continent.as_ref())
                            != self
                                .script_geography
                                .get(&capital)
                                .and_then(|g| g.continent.as_ref()))
                {
                    return false;
                }
                !self.owned_land_provinces(tag).any(|other| {
                    self.area_of(other) == self.area_of(id) && limit(other) > limit(id)
                })
            })
            .max_by_key(|&id| {
                let preferred = self.area_of(id) == self.area_of(capital)
                    && self.provinces[&id].development.total() >= Some(20)
                    && self.province_fort_level(id) > 0;
                (preferred, limit(id), std::cmp::Reverse(id))
            })
    }
    pub(in crate::world::revolution) fn revolution_rebels(
        &mut self,
        id: u32,
        kind: &str,
        size: i32,
        date: GameDate,
    ) {
        self.spawn_script_rebels(
            id,
            RebelFaction {
                kind: kind.into(),
                ..Default::default()
            },
            Money::from(size),
            false,
            date,
        );
    }
    pub(in crate::world::revolution) fn start_revolution_disaster(
        &mut self,
        tag: &str,
        date: GameDate,
    ) {
        if let Some(site) = self.revolution_rebel_site(tag, false) {
            self.script_state
                .province_flags
                .entry(site)
                .or_default()
                .insert("revolution_spawn_rebels_here".into());
        }
        self.script_country_change(tag, &E::AddStability(-3), date);
        self.set_revolution_flag(tag, "had_revolution", true, date);
        if self.countries[tag].finances.bankruptcy().is_some() {
            self.set_revolution_flag(tag, "no_revolution_bankruptcy_event", true, date);
        }
    }
    pub(in crate::world::revolution) fn choose_revolution_side(
        &mut self,
        tag: &str,
        support: bool,
        date: GameDate,
    ) -> Result<(), Block> {
        let side = if support {
            "revolution_disaster_revolutionary"
        } else {
            "revolution_disaster_reactionary"
        };
        self.set_revolution_flag(tag, side, true, date);
        let site = self.owned_land_provinces(tag).find(|p| {
            self.script_state
                .province_flags
                .get(p)
                .is_some_and(|row| row.contains("revolution_spawn_rebels_here"))
        });
        let kind = if support {
            "pretender_rebels"
        } else {
            "revolutionary_rebels"
        };
        if let Some(id) = site {
            self.script_state
                .province_flags
                .get_mut(&id)
                .unwrap()
                .remove("revolution_spawn_rebels_here");
            self.revolution_rebels(id, kind, 3, date);
        }
        let second = if support {
            site.and_then(|id| {
                self.land_neighbors(id)?
                    .keys()
                    .copied()
                    .find(|p| self.provinces[p].owner.as_deref() == Some(tag))
            })
        } else {
            self.countries[tag].capital
        };
        if let Some(id) = second {
            self.revolution_rebels(id, kind, 2, date);
        }
        if support {
            self.set_revolution_flag(tag, "revolution_disaster_immediate_revolution", true, date);
            let event = if self
                .disasters
                .active
                .get(tag)
                .is_some_and(|d| d.id == "french_revolution")
            {
                "french_revolution.2"
            } else if tag == "FRA" {
                "revolution.15"
            } else {
                "revolution.10"
            };
            self.fire_revolution_event(tag, event, None, date, None, None)
                .map_err(|_| Block::Unavailable)?;
        }
        Ok(())
    }
    pub(in crate::world::revolution) fn revolution_won(&self, tag: &str) -> bool {
        self.revolution_flag(
            tag,
            if self.is_revolutionary(tag) == Some(true) {
                "revolution_disaster_revolutionary"
            } else {
                "revolution_disaster_reactionary"
            },
        )
    }
    pub(in crate::world::revolution) fn finish_revolution_disaster(
        &mut self,
        tag: &str,
        date: GameDate,
    ) {
        let won = self.revolution_won(tag);
        self.script_country_change(tag, &E::AddStabilityOrAdmPower(1), date);
        if self.is_revolutionary(tag) == Some(true) {
            if won {
                self.add_revolutionary_zeal(tag, MilliPoints(1_000_000));
            }
        } else {
            let capital = self.countries[tag].capital;
            let center = self.revolution.history.center.current().map(|c| c.province);
            let clear: Vec<_> = self
                .owned_land_provinces(tag)
                .filter(|&p| {
                    won || (Some(p) != center
                        && capital.is_some_and(|c| self.area_of(c) == self.area_of(p)))
                })
                .collect();
            if won {
                self.revolution_modifier(tag, "no_revolution_here_country_dummy", None);
                self.script_country_change(tag, &E::AddLegitimacy(25000), date);
            }
            for id in clear {
                if Some(id) == center {
                    self.revolution.history.center.extinguish(id);
                }
                if self.set_revolution_in_province(id, false, None) {
                    self.script_state
                        .province_modifiers
                        .entry(id)
                        .or_default()
                        .push(TimedModifier {
                            id: "no_revolution_here_dummy".into(),
                            expires_on: date.checked_add_days(5475),
                            hidden: true,
                        });
                }
            }
        }
        if let Some(ms) = self.script_state.country_modifiers.get_mut(tag) {
            ms.retain(|m| {
                !matches!(
                    m.id.as_str(),
                    "religious_intolerance"
                        | "religious_tolerance"
                        | "restrict_serfdom"
                        | "enforce_serfdom"
                        | "suppress_free_thinkers"
                        | "bureaucratic_reduction"
                        | "bureaucratic_expansion"
                        | "support_monarch"
                        | "oppose_monarch"
                        | "mint_money"
                        | "fight_inflation"
                        | "disarmament"
                        | "financial_disaster"
                )
            });
        }
        for f in [
            "religious_revolution",
            "serfdom",
            "social_reform",
            "royal_bureaucracy",
            "deplorable_reign",
            "road_to_bankruptcy",
            "financial_crisis",
            "revolutionary_philosopher",
            "revolution_disaster_reactionary",
            "revolution_disaster_revolutionary",
            "revolution_disaster_immediate_revolution",
            "no_revolution_bankruptcy_event",
        ] {
            self.set_revolution_flag(tag, f, false, date);
        }
    }
    pub(in crate::world::revolution) fn revolution_modifier(
        &mut self,
        tag: &str,
        key: &str,
        expires_on: Option<GameDate>,
    ) {
        let row = self
            .script_state
            .country_modifiers
            .entry(tag.into())
            .or_default();
        row.retain(|m| m.id != key);
        row.push(TimedModifier {
            id: key.into(),
            expires_on,
            hidden: false,
        });
        self.change_log.country(D::MODIFIERS | D::SCRIPT, tag);
    }
    pub(crate) fn exile_host(&self, tag: &str) -> Option<ScopeTarget> {
        let continent = |t: &str| {
            self.script_geography
                .get(&self.countries[t].capital?)?
                .continent
                .as_deref()
        };
        self.owned_land
            .keys()
            .find(|t| {
                *t != tag
                    && continent(tag).is_some()
                    && continent(tag) == continent(t)
                    && self.is_revolutionary(t) != Some(true)
                    && !self.diplomacy().allied(tag, t)
                    && self
                        .diplomacy()
                        .subjects
                        .get(*t)
                        .is_none_or(|s| s.overlord != tag)
            })
            .cloned()
            .map(ScopeTarget::Country)
    }
    pub(crate) fn trial_provinces(&self, tag: &str) -> Option<(u32, u32)> {
        let c = self.country(tag)?;
        let capital = c.capital?;
        let candidates = || {
            self.owned_land_provinces(tag).filter(|&id| {
                id != capital
                    && self.provinces[&id].cores.contains(tag)
                    && self.provinces[&id].controller.as_deref() == Some(tag)
                    && self
                        .script_geography
                        .get(&capital)
                        .and_then(|g| g.continent.as_ref())
                        == self
                            .script_geography
                            .get(&id)
                            .and_then(|g| g.continent.as_ref())
            })
        };
        candidates()
            .filter(|&id| self.port_sea(id).is_some())
            .find_map(|p| {
                candidates()
                    .find(|&q| p != q && self.provinces[&q].religion == c.religion)
                    .map(|q| (p, q))
            })
    }
}
