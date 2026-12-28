// SPDX-License-Identifier: GPL-3.0-only
use crate::{CenterCondition as Condition, CenterProgress, DirtyDomains as D, GameDate, World};

impl World {
    pub(crate) fn reformation_over(&self) -> bool {
        matches!(
            self.ages.current_age.as_str(),
            "age_of_absolutism" | "age_of_revolutions"
        )
    }
    pub(super) fn center_reserved(&self, id: u32) -> bool {
        self.church.centers.values().any(|p| p.target == Some(id))
    }
    fn center_weight(&self, origin: u32, faith: &str, id: u32) -> Option<u64> {
        let rules = self.script_catalog.faith_rules.centers.get(faith)?;
        let p = self.province(id)?;
        let owner = p.owner.as_deref()?;
        let country = self.country(owner)?;
        let local = p.religion.as_deref()?;
        if id == 118
            || local == faith
            || p.conversion.is_some()
            || self.papacy.reformation_centers.contains_key(&id)
            || self.propagation_reserved(id)
            || !self.is_active_land(id)
            || self.state_maintenance.as_ref()?.distance(origin, id) > rules.distance
        {
            return None;
        }
        let continent = |id| {
            self.script_geography
                .get(&id)
                .and_then(|g| g.continent.as_deref())
        };
        let culture = |id| {
            self.province(id)?
                .culture
                .as_deref()
                .and_then(|c| self.script_culture_group(c))
        };
        let same_culture = culture(id).is_some() && culture(id) == culture(origin);
        let has_modifier = |name: &str| {
            self.script_state
                .province_modifiers
                .get(&id)
                .is_some_and(|ms| ms.iter().any(|m| m.id == name))
        };
        let mut value = i128::from(rules.base);
        for (factor, condition) in &rules.weights {
            let matches = match condition {
                Condition::Empty | Condition::Missionary => false, // already rejected before distance lookup
                Condition::Province(n) => id == *n,
                Condition::Modifier(name) | Condition::Edict(name) => has_modifier(name),
                Condition::Religion(name) => local == name,
                Condition::OutsideGroup(group) => {
                    self.script_faith_group(local).or_else(|| {
                        self.religion_rules
                            .faiths
                            .get(local)
                            .map(|r| r.group.as_str())
                    })? != group
                }
                Condition::OtherContinent => continent(origin)? != continent(id)?,
                Condition::Cardinals(n) => self.cardinal_count(owner) >= *n as usize,
                Condition::OwnerReligion(r) => country.religion.as_ref() == Some(r),
                Condition::Culture => same_culture,
                Condition::EarlyCulture(dev, r, count) => {
                    same_culture
                        && p.development.total()? >= *dev
                        && self
                            .papacy
                            .reformation_centers
                            .values()
                            .filter(|f| *f == r)
                            .count()
                            < *count
                }
                Condition::PapalEmpire => {
                    p.hre
                        && self
                            .country("PAP")
                            .and_then(|c| c.capital)
                            .and_then(|id| self.province(id))
                            .is_some_and(|p| p.hre)
                }
            };
            if matches {
                value = value.checked_mul(i128::from(*factor))? / 1_000_000;
                if value <= 0 {
                    return None;
                }
            }
        }
        value.try_into().ok()
    }

    pub(super) fn spread_reformation(&mut self, date: GameDate) {
        self.update_reformation(date, true);
    }
    pub(super) fn update_reformation(&mut self, date: GameDate, advance: bool) {
        if self.reformation_over() {
            self.papacy.reformation_centers.clear();
            self.church.centers.clear();
            return;
        }
        for (origin, faith) in self.papacy.reformation_centers.clone() {
            let mut task = self
                .church
                .centers
                .remove(&origin)
                .unwrap_or(CenterProgress {
                    target: None,
                    progress_micro: 0,
                    next_selection: date,
                });
            if !self.is_active_land(origin)
                || self
                    .province(origin)
                    .is_none_or(|p| p.owner.is_none() || p.religion.as_ref() != Some(&faith))
            {
                self.papacy.reformation_centers.remove(&origin);
                continue;
            }
            let Some(rule) = self.script_catalog.faith_rules.centers.get(&faith) else {
                continue;
            };
            let speed = rule.speed_micro;
            if task
                .target
                .is_some_and(|id| self.center_weight(origin, &faith, id).is_none())
            {
                task.target = None;
                task.progress_micro = 0;
                task.next_selection = date;
            }
            if task.target.is_none() && date >= task.next_selection {
                let candidates = self
                    .active_land()
                    .filter(|&id| !self.center_reserved(id))
                    .filter_map(|id| Some((id, self.center_weight(origin, &faith, id)?)))
                    .collect();
                task.target = self.papal_draw(candidates);
                task.next_selection = date.checked_add_months(1).unwrap_or(date);
            }
            if advance && let Some(id) = task.target {
                task.progress_micro += speed;
                if task.progress_micro >= 100_000_000 {
                    // A center has no paying missionary or trade-policy actor.
                    use crate::script::{OnAction, ScopeTarget};
                    let mut next = self.clone();
                    next.finish_conversion(id, None, &faith, date);
                    if next
                        .dispatch_hook(
                            OnAction::ProvinceReligionChanged,
                            ScopeTarget::Province(id),
                            None,
                            date,
                            None,
                            None,
                        )
                        .is_err()
                    {
                        // Keep the target pending until the entire hook can commit.
                        task.progress_micro -= speed;
                        self.church.centers.insert(origin, task);
                        continue;
                    }
                    *self = next;
                    self.change_log.map_control_provinces.insert(id);
                    self.change_log.province(
                        D::PAPACY | D::FAITH | D::PROVINCE_ECO | D::MAP_CONTROL,
                        id,
                        self.provinces[&id].owner.as_deref(),
                    );
                    task.target = None;
                    task.progress_micro = 0;
                    task.next_selection = date.checked_add_months(1).unwrap_or(date);
                }
            }
            self.church.centers.insert(origin, task);
        }
    }
}
