// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl World {
    fn can_issue_embargo(&self, a: &str) -> bool {
        a != crate::REBEL_TAG
            && self.owned_land.contains_key(a)
            && self.diplomacy.subject(a).is_none()
    }
    fn rival_strengths(&self) -> BTreeMap<String, u64> {
        let mut score: BTreeMap<_, _> = self
            .owned_land
            .keys()
            // Target permissions are directed. A subject with no slots can still be
            // a valid target for another subject under its can_rival rules.
            .filter(|a| a.as_str() != crate::REBEL_TAG)
            .map(|a| {
                (
                    a.clone(),
                    self.owned_land_provinces(a)
                        .filter_map(|id| self.provinces[&id].development.total())
                        .sum::<u64>()
                        .max(1),
                )
            })
            .collect();
        for army in self.all_armies() {
            if let Some(v) = score.get_mut(&army.country) {
                *v += army.strength() / 1000
            }
        }
        score
    }
    fn rival_pair(&self, a: &str, b: &str, strength: &BTreeMap<String, u64>) -> Option<u32> {
        let r = &self.rivalry.rules;
        let cost = |t: &str| {
            self.active_technology_group(t)
                .and_then(|g| r.tech.get(g))
                .copied()
                .unwrap_or_default()
        };
        let (x, y) = (*strength.get(a)?, *strength.get(b)?);
        // Provisional balance: comparable development plus full regiments, with a longer reach for powers.
        if x > 3 * y
            || y > 3 * x
            || self.check_rival_pair(a, b).is_err()
            || (cost(a) - cost(b)).abs() > r.threshold
        {
            return None;
        }
        let d = self.border_distance(a, b).unwrap_or(0);
        (u64::from(d) <= 500 + 5 * x.min(y)).then_some(d)
    }
    fn available_pair(&self, a: &str, b: &str, date: GameDate) -> bool {
        !self.at_war(a, b)
            && !self.war_allies(a, b)
            && !self.truce_between(a, b).is_some_and(|t| date < t.until())
            && !self.diplomacy.allied(a, b)
    }
    fn candidates(
        &self,
        a: &str,
        date: GameDate,
        strength: &BTreeMap<String, u64>,
    ) -> Vec<(u32, String)> {
        let known = self.visibility_for(Some(a));
        let mut out = vec![];
        for b in strength.keys() {
            if !self
                .owned_land_provinces(b)
                .any(|p| known.get(p as usize).is_some_and(|v| *v != 0))
                || self.is_rival(a, b)
                || self
                    .rival_account(a)
                    .is_some_and(|r| r.forced.iter().any(|(t, d)| t.tag == *b && date < *d))
            {
                continue;
            }
            if let Some(distance) = self.rival_pair(a, b, strength)
                && self.available_pair(a, b, date)
            {
                out.push((distance, b.clone()))
            }
        }
        out
    }
    fn can_replace_rival(&self, actor: &str, slot: &RivalSlot, date: GameDate) -> bool {
        let r = &self.rivalry.rules;
        slot.selected_on
            .checked_add_months(12 * r.change_years)
            .is_some_and(|d| date >= d)
            && !self.at_war(actor, &slot.target.tag)
            && self
                .country(actor)
                .is_some_and(|c| c.monarch_power.dip >= self.rival_change_cost(actor))
    }

    // Compare legal choices on the authority. Neither strength nor cooldown dates leave the seat.
    pub(in crate::world) fn rival_quote_inputs(
        &self,
        a: &str,
        date: GameDate,
        known: impl Fn(&str) -> bool,
    ) -> Vec<(String, u64, u8)> {
        let candidates: std::collections::BTreeSet<_> = self
            .candidates(a, date, &self.rival_strengths())
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        let rules = &self.rivalry.rules;
        let slots = self
            .rival_account(a)
            .map_or(&[][..], |r| r.slots.as_slice());
        self.owned_land
            .keys()
            .filter(|b| known(b))
            .map(|b| {
                let replace = slots
                    .iter()
                    .any(|s| s.target.tag == *b && self.can_replace_rival(a, s, date));
                let embargo = self.can_issue_embargo(a)
                    && b != a
                    && b != crate::REBEL_TAG
                    && self.available_pair(a, b, date);
                let flags = u8::from(candidates.contains(b))
                    | (u8::from(replace) << 1)
                    | (u8::from(embargo) << 2)
                    | (u8::from(self.embargoes(a, b)) << 3)
                    | (u8::from(slots.len() < rules.slots) << 4);
                (b.clone(), self.country_instance(b).generation, flags)
            })
            .collect()
    }
    pub fn quote_rivalry(&self, a: &str, b: &str, action: Action, date: GameDate) -> Option<Quote> {
        let r = &self.rivalry.rules;
        if r.slots == 0
            || a == b
            || !self.owned_land.contains_key(a)
            || !self.owned_land.contains_key(b)
        {
            return None;
        }
        let mut dip = 0;
        match &action {
            Action::Select { replace } => {
                if !self
                    .candidates(a, date, &self.rival_strengths())
                    .iter()
                    .any(|(_, t)| t == b)
                {
                    return None;
                }
                let slots = self
                    .rival_account(a)
                    .map_or(&[][..], |s| s.slots.as_slice());
                if let Some(old) = replace {
                    let slot = slots.iter().find(|s| s.target == *old)?;
                    if !self.can_replace_rival(a, slot, date) {
                        return None;
                    }
                    dip = self.rival_change_cost(a);
                } else if slots.len() >= r.slots {
                    return None;
                }
            }
            Action::Embargo(on) => {
                if self.embargoes(a, b) == *on {
                    return None;
                }
                if *on {
                    let known = self.visibility_for(Some(a));
                    if !self.can_issue_embargo(a)
                        || b == crate::REBEL_TAG
                        || !self.available_pair(a, b, date)
                        || !self
                            .owned_land_provinces(b)
                            .any(|p| known.get(p as usize).is_some_and(|v| *v > 0))
                    {
                        return None;
                    }
                }
            }
        }
        Some(Quote {
            actor: self.country_instance(a),
            target: self.country_instance(b),
            action,
            dip,
        })
    }
    pub(crate) fn apply_rivalry(
        &mut self,
        a: &str,
        q: Quote,
        date: GameDate,
    ) -> Result<(), CommandError> {
        if self
            .quote_rivalry(a, &q.target.tag, q.action.clone(), date)
            .as_ref()
            != Some(&q)
        {
            return Err(CommandError::Rivalry);
        }
        self.commit_rivalry(q, date);
        Ok(())
    }
    fn commit_rivalry(&mut self, q: Quote, date: GameDate) {
        let a = &q.actor.tag;
        self.mark_rivals(a);
        self.mark_rivals(&q.target.tag);
        match q.action {
            Action::Select { replace } => {
                if let Some(old) = replace {
                    self.countries.get_mut(a).unwrap().monarch_power.dip -= q.dip;
                    self.change_log.country(D::MONARCH_PWR, a);
                    self.remove_rival(a, &old.tag);
                }
                self.assign_rival(a, &q.target.tag, date);
            }
            Action::Embargo(true) => self.account_mut(a).embargoes.push(Embargo {
                from: q.actor.clone(),
                to: q.target,
                since: date,
            }),
            Action::Embargo(false) => self.account_mut(a).embargoes.retain(|e| e.to != q.target),
        }
    }
    pub(crate) fn settle_rivalry(&mut self, date: GameDate, humans: Option<&[&str]>) {
        let rules = self.rivalry.rules.clone();
        if rules.slots == 0 {
            return;
        }
        let strength = self.rival_strengths();
        let trade = self.trade_projection();
        let tags: Vec<_> = self
            .owned_land
            .keys()
            .filter(|a| a.as_str() != crate::REBEL_TAG)
            .cloned()
            .collect();
        for a in &tags {
            let ai = humans.is_some_and(|h| !h.contains(&a.as_str()));
            let mut account = self.rival_account(a).cloned().unwrap_or_default();
            let mut eclipsed = 0;
            account.slots.retain(|s| {
                let b = &s.target.tag;
                let keep = self.rival_pair(a, b, &strength).is_some();
                if !keep
                    && strength.contains_key(b)
                    && strength.get(a).is_some_and(|x| *x > 3 * strength[b])
                    && self.check_rival_pair(a, b).is_ok()
                {
                    eclipsed += 1
                }
                if !keep {
                    self.diplomacy.rivals.remove(&(a.clone(), b.clone()));
                    self.mark_rivals(b);
                }
                keep
            });
            account.forced.retain(|(target, until)| {
                if date < *until {
                    return true;
                }
                self.diplomacy
                    .rival_bans
                    .remove(&(a.clone(), target.tag.clone()));
                false
            });
            if !self.can_issue_embargo(a) {
                account.embargoes.clear()
            }
            if ai {
                account
                    .embargoes
                    .retain(|e| account.slots.iter().any(|s| s.target == e.to))
            }
            *self.account_mut(a) = account;
            let open = rules.slots - self.rival_account(a).unwrap().slots.len();
            let mut choices = if open > 0 && self.rival_slots(a) > 0 {
                self.candidates(a, date, &strength)
            } else {
                vec![]
            };
            let shared = |b: &str| {
                trade
                    .nodes
                    .values()
                    .filter(|n| n.powers.contains_key(a) && n.powers.contains_key(b))
                    .count()
            };
            let missing = open.min(choices.len());
            if ai {
                choices.sort_by_cached_key(|(d, b)| {
                    (
                        self.diplomacy.allies_of(b).count()
                            + usize::from(
                                strength[b] > strength[a] && self.wars_of(a).next().is_some(),
                            ),
                        std::cmp::Reverse(shared(b)),
                        *d,
                        strength[b].abs_diff(strength[a]),
                    )
                });
                for (_, b) in choices.into_iter().take(open) {
                    self.commit_rivalry(
                        Quote {
                            actor: self.country_instance(a),
                            target: self.country_instance(&b),
                            action: Action::Select { replace: None },
                            dip: 0,
                        },
                        date,
                    );
                }
                for s in self.rival_account(a).unwrap().slots.clone() {
                    let b = &s.target.tag;
                    if shared(b) > 0
                        && let Some(q) = self.quote_rivalry(a, b, Action::Embargo(true), date)
                    {
                        self.commit_rivalry(q, date)
                    }
                }
            }
            self.settle_projection(a, if ai { 0 } else { missing }, eclipsed, &trade);
        }
    }
}
