// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, IdeaError, MonarchPowerKind, Money, PolicyChangeReason, World};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbandonQuote {
    pub group: String,
    pub branch: MonarchPowerKind,
    pub standard_count: usize,
    pub paid: u64,
    pub refund: u32,
    pub lost: Vec<String>,
    pub bonus: bool,
    pub policies: Vec<String>,
    pub national_before: Option<(usize, bool)>,
    pub national_after: Option<(usize, bool)>,
}

impl World {
    pub fn quote_abandon_idea_group(
        &self,
        tag: &str,
        group: &str,
        date: GameDate,
    ) -> Result<AbandonQuote, IdeaError> {
        self.plan_abandon_idea_group(tag, group, date, None)
            .map(|(quote, _, _)| quote)
    }

    pub(crate) fn plan_abandon_idea_group(
        &self,
        tag: &str,
        group: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(AbandonQuote, Self, crate::EventSink), IdeaError> {
        if !self.script_catalog.enabled_dlcs.contains("Art of War") {
            return Err(IdeaError::AbandonDisabled);
        }
        let country = self.country(tag).ok_or(IdeaError::UnknownCountry)?;
        let def = self
            .idea_rules
            .groups
            .get(group)
            .ok_or(IdeaError::UnknownGroup)?;
        let slot = country
            .idea_groups()
            .iter()
            .find(|s| s.group == group)
            .ok_or(IdeaError::NotSelected)?;
        let standard_count = slot
            .purchased
            .checked_sub(slot.paid.len())
            .ok_or(IdeaError::AbandonChanged)?;
        let paid = slot.paid.iter().copied().map(u64::from).sum::<u64>();
        let cost = paid + standard_count as u64 * u64::from(self.idea_rules.cost);
        let rate = self.idea_rules.refund_rate.unwrap_or(Money::new(1, 1));
        let mut pool = country.monarch_power.clone();
        let room = pool.cap.saturating_sub(*pool.points_mut(def.branch));
        let refund = u32::try_from((Money::from(cost) * rate).floor().min(Money::from(room)))
            .map_err(|_| IdeaError::AbandonChanged)?;
        let active = country.policies().active();
        let mut after = self.clone();
        after.remove_idea_group(tag, group, def.branch, refund);
        let mut events = crate::EventSink::for_commit();
        if !active.is_empty() {
            after
                .reconcile_policies_with_events(
                    tag,
                    date,
                    PolicyChangeReason::Ineligible,
                    humans,
                    Some(&mut events),
                )
                .map_err(|_| IdeaError::AbandonChanged)?;
        }
        after.clamp_country_army_morale(tag);
        let retained = after.country(tag).unwrap().policies().active();
        let quote = AbandonQuote {
            group: group.into(),
            branch: def.branch,
            standard_count,
            paid,
            refund,
            lost: def
                .ideas
                .iter()
                .take(slot.purchased)
                .map(|i| i.id.clone())
                .collect(),
            bonus: slot.purchased == def.ideas.len(),
            policies: active
                .keys()
                .filter(|id| !retained.contains_key(*id))
                .cloned()
                .collect(),
            national_before: self.national_idea_progress(tag),
            national_after: after.national_idea_progress(tag),
        };
        Ok((quote, after, events))
    }

    fn remove_idea_group(&mut self, tag: &str, group: &str, branch: MonarchPowerKind, refund: u32) {
        let country = self.country_mut(tag).unwrap();
        country.idea_groups.retain(|s| s.group != group);
        country.monarch_power.gain(branch, refund);
    }
}
