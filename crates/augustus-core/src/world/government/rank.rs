// SPDX-License-Identifier: GPL-3.0-only

use super::{D, GovernmentError, GovernmentReformBlock as Block, fixed_rank_for};
use crate::{EventSink, GameDate, GovernmentRankQuote, PolicyChangeReason, World};

impl World {
    /// 按国家标识与日期报价；没有下一级定义时返回错误，有门槛未满足时在报价中给出原因。
    pub fn quote_government_rank_upgrade(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Result<GovernmentRankQuote, GovernmentError> {
        let country = self.country(tag).ok_or(Block::UnknownCountry)?;
        let government = country.government.as_ref().ok_or(Block::NoGovernment)?;
        let rules = self.government_rules();
        let def = rules
            .government(&government.kind)
            .ok_or(Block::UnknownGovernment)?;
        let current_rank = self.effective_rank(tag).ok_or(Block::NoGovernment)?;
        if current_rank >= rules.max_rank.ok_or(Block::RankUndefined)? {
            return Err(Block::RankMaximum.into());
        }
        // 原版一级没有修正块；更高等级必须有已装配的声明。
        if current_rank > 1 && rules.rank(current_rank).is_none() {
            return Err(Block::RankUndefined.into());
        }
        let next_rank = current_rank + 1;
        if rules.rank(next_rank).is_none() {
            return Err(Block::RankUndefined.into());
        }
        let upgrade = rules
            .rank_upgrades
            .get(&next_rank)
            .ok_or(Block::RankUndefined)?;
        let mut land = self.owned_land_provinces(tag).peekable();
        if land.peek().is_none() {
            return Err(Block::NoLand.into());
        }
        let development = land
            .filter_map(|id| self.province(id)?.development.total())
            .try_fold(0_u64, u64::checked_add)
            .ok_or(Block::Overflow)?;
        let diplomacy = self.diplomacy();
        let subject_type = diplomacy
            .subject(tag)
            .map(|tie| tie.script_type_id())
            .or_else(|| diplomacy.tributary_overlord(tag).map(|_| "tributary_state"));
        let subject_blocked = subject_type.is_some_and(|id| {
            self.diplomacy_rules()
                .subject_types
                .get(id)
                .is_none_or(|rule| {
                    rule.max_government_rank != 0 && next_rank > rule.max_government_rank
                })
        });
        let hre = self.is_hre_member(tag);
        let reason = if fixed_rank_for(rules, government, Some(def)).is_some() {
            Some(Block::RankFixed)
        } else if subject_blocked {
            Some(Block::RankSubject)
        } else if hre && !self.hre.electors.contains(tag) {
            Some(Block::RankHre)
        } else if hre && next_rank > 2 {
            Some(Block::RankHreElector)
        } else if development < upgrade.min_development {
            Some(Block::RankDevelopment)
        } else if country.prestige_milli < upgrade.min_prestige_milli {
            Some(Block::RankPrestige)
        } else {
            None
        };
        let mut quote = GovernmentRankQuote {
            country: tag.into(),
            date,
            current_rank,
            next_rank,
            development,
            prestige_milli: country.prestige_milli,
            min_development: upgrade.min_development,
            min_prestige_milli: upgrade.min_prestige_milli,
            prestige_gain_milli: upgrade.prestige_gain_milli,
            subject_type: subject_type.map(str::to_owned),
            reason,
        };
        if reason.is_none()
            && !self.estate_rules.definitions.is_empty()
            && self.estates.countries.contains_key(tag)
        {
            let mut probe = self.clone();
            probe.apply_rank_upgrade(&quote)?;
            quote.reason = self.estate_transition_plan(&probe, tag, date).err();
        }
        Ok(quote)
    }

    fn apply_rank_upgrade(&mut self, quote: &GovernmentRankQuote) -> Result<(), GovernmentError> {
        let country = self
            .country_mut(&quote.country)
            .ok_or(Block::UnknownCountry)?;
        country
            .government
            .as_mut()
            .ok_or(Block::NoGovernment)?
            .base_rank = quote.next_rank;
        country.add_prestige_milli(quote.prestige_gain_milli);
        Ok(())
    }

    pub(crate) fn upgrade_government_rank(
        &mut self,
        tag: &str,
        expected: GovernmentRankQuote,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), GovernmentError> {
        let actual = self.quote_government_rank_upgrade(tag, date)?;
        if actual != expected {
            return Err(Block::QuoteChanged.into());
        }
        if let Some(reason) = actual.reason {
            return Err(reason.into());
        }
        let mut next = self.clone();
        let mut events = EventSink::for_commit();
        next.ensure_government_history(tag);
        next.apply_rank_upgrade(&actual)?;
        let transition = next.reconcile_estates_after_government(tag, date)?;
        if !transition.effects.is_empty() {
            let effects: Vec<_> = transition.effects.into_iter().map(|(_, e)| e).collect();
            next.country_effects(tag, &effects, date, humans, Some(&mut events), |_| {})
                .map_err(|_| Block::InvalidEffect)?;
        }
        next.invalidate_government_mechanic_scope(tag);
        next.converge_government_absolutism(tag);
        next.verify_government_invariants(tag)?;
        next.reconcile_policies_with_events(
            tag,
            date,
            PolicyChangeReason::Ineligible,
            humans,
            Some(&mut events),
        )
        .map_err(|_| Block::InvariantViolation)?;
        next.change_log.country(
            D::GOVERNMENT | D::CELESTIAL | D::DIPLOMACY | D::MILITARY | D::TREASURY,
            tag,
        );
        *self = next;
        if let Some(sink) = sink {
            for event in events.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }
}
