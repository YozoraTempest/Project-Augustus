// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::great_powers::Membership;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreatPowerBadge {
    pub generation: u64,
    pub rank: Option<u32>,
    pub grace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreatPowerDetail {
    pub generation: u64,
    pub rank: Option<u32>,
    pub score: u128,
    pub expires_on: Option<GameDate>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SeatGreatPowers {
    pub(crate) badges: Map<String, GreatPowerBadge>,
    details: Map<String, GreatPowerDetail>,
    version: u64,
    // Only the authority retains visible scores to invalidate paged queries.
    scores: Map<String, u128>,
    breakdown: Option<crate::great_powers::ScoreBreakdown>,
}

fn rank(m: Membership) -> Option<u32> {
    match m {
        Membership::Ordinary { rank } => Some(rank as u32),
        Membership::Grace { .. } => None,
    }
}

impl SeatGreatPowers {
    pub(super) fn project(
        &mut self,
        w: &World,
        view: &View<'_>,
        humans: &[&str],
        limited: bool,
        patch: &mut AuthoritativeDelta,
    ) {
        if !w.great_powers_enabled() {
            return;
        }
        let board = &w.great_powers.standings;
        let mut badges = Map::new();
        let mut details = Map::new();
        let mut scores = Map::new();
        for (country, m) in board.members().filter(|(c, _)| view.known(&c.tag)) {
            if !limited && let Some(score) = board.score(&country.tag) {
                scores.insert(country.tag.clone(), score.rounded_score());
            }
            badges.insert(
                country.tag.clone(),
                GreatPowerBadge {
                    generation: country.generation,
                    rank: if limited { None } else { rank(m) },
                    grace: matches!(m, Membership::Grace { .. }),
                },
            );
        }
        let mut breakdown = None;
        if let Some(tag) = view.own.filter(|t| !view.observer && humans.contains(t))
            && let Some(score) = board.score(tag)
        {
            breakdown = Some(score.clone());
            let membership = board.membership(&score.country);
            details.insert(
                tag.into(),
                GreatPowerDetail {
                    generation: score.country.generation,
                    rank: membership.and_then(rank),
                    score: score.rounded_score(),
                    expires_on: match membership {
                        Some(Membership::Grace { expires_on, .. }) => Some(expires_on),
                        _ => None,
                    },
                },
            );
        }
        if self.badges != badges
            || self.details != details
            || self.scores != scores
            || self.breakdown != breakdown
        {
            self.breakdown = breakdown;
            self.version += 1;
            let e = patch.extensions_mut();
            e.great_powers = diff(&self.badges, &badges);
            e.own_great_power = diff(&self.details, &details);
            e.great_powers_version = Some(self.version);
            self.badges = badges;
            self.details = details;
            self.scores = scores;
        }
    }
}

impl DeltaExtensions {
    pub fn permits_target(&self, target: &SeatSyncTarget) -> bool {
        match target {
            SeatSyncTarget::Country(tag) => {
                self.authority
                    .keys()
                    .chain(self.guard_capacity.keys())
                    .all(|k| k == tag)
                    && self
                        .rivalry_quote_version
                        .keys()
                        .chain(self.projection_version.keys())
                        .chain(self.independent_ports.keys())
                        .chain(self.mercenary_quote_version.keys())
                        .chain(self.assignment_version.keys())
                        .chain(self.court_version.keys())
                        .chain(self.succession_version.keys())
                        .chain(self.church_version.keys())
                        .chain(self.interaction_version.keys())
                        .chain(self.idea_version.keys())
                        .chain(self.formation_version.keys())
                        .all(|k| k == tag)
                    && self.own_great_power.keys().all(|k| k == tag)
            }
            SeatSyncTarget::Observer { .. } => {
                self.authority.is_empty()
                    && self.guard_capacity.is_empty()
                    && self.revolution_progress.is_empty()
                    && self.army_training.is_empty()
                    && self.french_events.is_empty()
                    && self.rivalry_quote_version.is_empty()
                    && self.projection_version.is_empty()
                    && self.independent_ports.is_empty()
                    && self.mercenary_reserves.is_empty()
                    && self.mercenary_quote_version.is_empty()
                    && self.assignment_version.is_empty()
                    && self.court_version.is_empty()
                    && self.succession_version.is_empty()
                    && self.church_version.is_empty()
                    && self.interaction_version.is_empty()
                    && self.idea_version.is_empty()
                    && self.formation_version.is_empty()
                    && self.port_devastation.is_empty()
                    && self.devastation_units.is_empty()
                    && self.devastation_goods.is_empty()
                    && self.prosperous_goods.is_empty()
                    && self.own_great_power.is_empty()
                    && self.company_regions.is_empty()
                    && self.investments.is_empty()
                    && self.node_policies.is_empty()
                    && self.invalidated_provinces.is_empty()
                    && self.administration.is_none()
                    && self.core_levels.is_empty()
                    && self.state_land.is_empty()
                    && self.administration_version.is_none()
                    && self.army_tradition_milli.is_none()
                    && self.navy_tradition_milli.is_none()
                    && self.action_version.is_none()
                    && self.propagation.is_empty()
                    && self.military_intel.is_empty()
                    && self.covert_effects.is_empty()
            }
        }
    }
}

impl World {
    pub fn projected_great_power(&self, tag: &str) -> Option<&GreatPowerDetail> {
        self.shadow_great_powers.details.get(tag)
    }

    pub(super) fn apply_great_powers(&mut self, p: &AuthoritativeDelta) {
        let state = &mut self.shadow_great_powers;
        for tag in &p.forgotten {
            state.badges.remove(tag);
        }
        if let Some(e) = p.extensions() {
            write_rows(&mut state.badges, &e.great_powers);
            write_rows(&mut state.details, &e.own_great_power);
            if let Some(v) = e.great_powers_version {
                state.version = v;
            }
            if !e.great_powers.is_empty()
                || !e.own_great_power.is_empty()
                || e.great_powers_version.is_some()
            {
                self.change_log.domains.insert(D::GREAT_POWERS);
            }
        }
    }
}
