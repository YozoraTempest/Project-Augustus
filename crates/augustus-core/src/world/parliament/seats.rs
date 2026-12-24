// SPDX-License-Identifier: GPL-3.0-only

use crate::Province;
use std::{cmp::Reverse, collections::BTreeSet};

/// 省份资格决定能否保有席位。授予新席另需本国控制，自动补席还需已知发展度。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatPlan {
    pub eligible: BTreeSet<u32>,
    pub assignable: BTreeSet<u32>,
    pub automatic: Option<u32>,
    pub missing_seats: u32,
}

impl SeatPlan {
    /// 接受已经按所有权、核心、城市和洲筛选的省份。临时被占不撤席。
    pub fn from_eligible<'a>(
        tag: &str,
        seats: &BTreeSet<u32>,
        provinces: impl IntoIterator<Item = (u32, &'a Province)>,
    ) -> Self {
        let mut eligible = BTreeSet::new();
        let mut assignable = BTreeSet::new();
        let mut best = None;
        for (id, province) in provinces {
            eligible.insert(id);
            if seats.contains(&id) || province.controller.as_deref() != Some(tag) {
                continue;
            }
            assignable.insert(id);
            if let Some(development) = province.development.total() {
                best = best.max(Some((development, Reverse(id))));
            }
        }
        let missing_seats = Self::minimum(!eligible.is_empty())
            .saturating_sub(u32::from(!seats.is_disjoint(&eligible)));
        let automatic = if missing_seats > 0 {
            best.map(|(_, Reverse(id))| id)
        } else {
            None
        };
        Self {
            eligible,
            assignable,
            automatic,
            missing_seats,
        }
    }

    /// 普通议会只补足开会所需的首席，额外席位由玩家授予。
    pub fn required_seats(&self) -> u32 {
        Self::minimum(!self.eligible.is_empty())
    }
    fn minimum(has_eligible: bool) -> u32 {
        u32::from(has_eligible)
    }
}

use crate::{
    AbsolutismAction, DirtyDomains as D, EventKind, EventSink, GameDate, ModifierKey as K,
    ParliamentActionBlock as ActionBlock, ParliamentBlock as Block, ParliamentPhase,
    ParliamentStatus, SeatChangeReason as Reason, SeatExpectation, SeatGrantPhase, World,
    events::emit,
};

impl crate::ParliamentState {
    // 即使全部省份分次失格，每次清理也要能独立增加修订号。
    fn next_seat_revision(&self) -> Result<u64, ActionBlock> {
        let revision = self.revision.checked_add(1).ok_or(ActionBlock::Overflow)?;
        if u64::MAX - revision
            <= self.seats.len() as u64 + 1 + u64::from(self.phase != ParliamentPhase::Idle)
        {
            return Err(ActionBlock::Overflow);
        }
        Ok(revision)
    }
}

impl World {
    /// 仅在新局的地图、政体和脚本装配完成后调用。历史席不触发授席行动。
    pub fn install_opening_parliament_history(
        &mut self,
        history: &std::collections::BTreeMap<u32, bool>,
        date: GameDate,
    ) -> Vec<(u32, &'static str)> {
        let mut skipped = Vec::new();
        let mut owners = BTreeSet::new();
        for (&id, &seated) in history {
            if !seated {
                continue;
            }
            let Some(tag) = self.province(id).and_then(|p| p.owner.clone()) else {
                skipped.push((id, "no_owner"));
                continue;
            };
            if let Err(block) = self
                .seat_grant_status(&tag, date, None)
                .and_then(|()| self.validate_parliament_seat(&tag, id, date))
            {
                skipped.push((
                    id,
                    match block {
                        Block::UnsupportedSpecial | Block::Subject => "unsupported_special",
                        _ => "ineligible_history",
                    },
                ));
                continue;
            }
            let row = &mut self.countries.get_mut(&tag).unwrap().parliament;
            if row.revision == 0 && row.seats.insert(id) {
                owners.insert(tag);
            }
        }
        for tag in owners {
            let capacity = self.manpower_capacity(&tag);
            self.countries.get_mut(&tag).unwrap().manpower =
                Some(crate::ManpowerPool::full(capacity));
        }
        skipped
    }

    // 缺失收益声明时不能新增席位，但不会使已有议会的只读投影失效。
    fn seat_grant_status(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(), Block> {
        self.ordinary_parliament_status(tag, date, humans)?;
        let rules = &self.script_catalog.parliament_rules;
        if rules
            .support
            .gaps
            .iter()
            .any(|gap| gap.path == "static_modifiers" && gap.key == "seat_in_parliament")
        {
            return Err(Block::Unknown);
        }
        Ok(())
    }

    pub fn parliament_seat_candidates(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<SeatPlan, Block> {
        self.seat_grant_status(tag, date, humans)?;
        let row = self.countries[tag].parliament();
        let mut plan = SeatPlan::from_eligible(
            tag,
            &row.seats,
            self.owned_land_provinces(tag)
                .filter(|&id| self.validate_parliament_seat(tag, id, date).is_ok())
                .map(|id| (id, &self.provinces[&id])),
        );
        if matches!(row.phase, ParliamentPhase::Debating { .. }) {
            plan.assignable.clear();
            plan.automatic = None;
        }
        Ok(plan)
    }

    pub fn quote_parliament_seat(
        &self,
        tag: &str,
        province: u32,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<SeatExpectation, ActionBlock> {
        self.seat_grant_status(tag, date, humans)?;
        let country = &self.countries[tag];
        let row = country.parliament();
        let phase = match row.phase {
            ParliamentPhase::Idle => SeatGrantPhase::Idle,
            ParliamentPhase::Offered { .. } => SeatGrantPhase::Offered,
            ParliamentPhase::Enacted { .. } => SeatGrantPhase::Enacted,
            ParliamentPhase::Debating { .. } => return Err(ActionBlock::WrongPhase),
        };
        if row.seats.contains(&province) {
            return Err(ActionBlock::AlreadySeated);
        }
        self.validate_parliament_seat(tag, province, date)?;
        let p = &self.provinces[&province];
        if p.controller.as_deref() != Some(tag) {
            return Err(Block::InvalidSeat.into());
        }
        let seat_count = u32::try_from(row.seats.len()).map_err(|_| ActionBlock::Overflow)?;
        row.next_seat_revision()?;
        let after = self
            .absolutism_after_action(tag, AbsolutismAction::ManualSeatInParliament)
            .ok_or(Block::Ineligible)?;
        let params = &self.script_catalog.parliament_rules.params;
        Ok(SeatExpectation {
            date,
            revision: row.revision,
            government: self.government(tag).ok_or(Block::Unknown)?.kind.clone(),
            phase,
            province,
            owner: tag.into(),
            development: p.development.total(),
            absolutism_milli: country.absolutism_milli,
            absolutism_delta_milli: i64::from(after) - i64::from(country.absolutism_milli),
            seat_count,
            required_seats: SeatPlan::minimum(true),
            national_bribes_after: params
                .national_bribes_required(seat_count.checked_add(1).ok_or(ActionBlock::Overflow)?),
        })
    }

    pub(crate) fn assign_parliament_seat(
        &mut self,
        tag: &str,
        province: u32,
        expected: &SeatExpectation,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ActionBlock> {
        if self
            .country(tag)
            .is_none_or(|c| c.parliament().revision != expected.revision)
            || expected.province != province
            || expected.owner != tag
            || expected.date != date
        {
            return Err(ActionBlock::StaleQuote);
        }
        if &self.quote_parliament_seat(tag, province, date, humans)? != expected {
            return Err(ActionBlock::StaleQuote);
        }
        self.grant_seat(tag, province, Reason::Manual, date, sink)
    }

    fn grant_seat(
        &mut self,
        tag: &str,
        province: u32,
        reason: Reason,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ActionBlock> {
        let action = match reason {
            Reason::Manual => AbsolutismAction::ManualSeatInParliament,
            Reason::Automatic => AbsolutismAction::AutomaticSeatInParliament,
            _ => unreachable!(),
        };
        let sailors = self.sailors(tag).0;
        let row = &mut self.countries.get_mut(tag).unwrap().parliament;
        let revision = row.next_seat_revision()?;
        if !row.seats.insert(province) {
            return Err(ActionBlock::AlreadySeated);
        }
        row.revision = revision;
        self.absolutism_action(tag, action);
        self.preserve_sailors(tag, sailors);
        let mut sink = sink;
        self.seat_changed(tag, province, reason, date, sink.as_deref_mut());
        self.reconcile_debate(tag, date, None, sink);
        Ok(())
    }

    fn seat_changed(
        &mut self,
        tag: &str,
        province: u32,
        reason: Reason,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        self.change_log.province(
            D::PARLIAMENT
                | D::SCRIPT
                | D::MODIFIERS
                | D::PROVINCE_ECO
                | D::TREASURY
                | D::MANPOWER
                | D::MILITARY,
            province,
            Some(tag),
        );
        emit(sink, date, || EventKind::ParliamentSeatChanged {
            country: tag.into(),
            province,
            seated: matches!(reason, Reason::Automatic | Reason::Manual),
            reason,
        });
    }

    pub(crate) fn reconcile_parliament(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) {
        self.reconcile_parliament_seats(tag, date, humans, None, sink);
    }

    fn reconcile_parliament_seats(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        checked_status: Option<ParliamentStatus>,
        mut sink: Option<&mut EventSink>,
    ) {
        let Some(row) = self
            .country(tag)
            .map(|c| c.parliament())
            .filter(|row| !row.seats.is_empty())
        else {
            return;
        };
        let status =
            checked_status.unwrap_or_else(|| self.ordinary_parliament_status(tag, date, humans));
        let lost: Vec<_> = row
            .seats
            .iter()
            .copied()
            .filter(|&id| status.is_err() || self.validate_parliament_seat(tag, id, date).is_err())
            .collect();
        if lost.is_empty() {
            if row.phase != ParliamentPhase::Idle {
                self.reconcile_debate_with_status(tag, date, humans, Some(status), sink);
            }
            return;
        }
        if lost.len() == row.seats.len() {
            self.emit_debate_interruption(tag, date, sink.as_deref_mut());
        }
        if status == Err(Block::Unknown) {
            self.push_government_diagnostic(
                tag,
                date,
                Block::Unknown.error_code(),
                "Parliament eligibility is unknown".into(),
            );
        }
        let sailors = self.sailors(tag).0;
        let row = &mut self.countries.get_mut(tag).unwrap().parliament;
        for id in &lost {
            row.seats.remove(id);
        }
        if row.seats.is_empty() {
            row.phase = ParliamentPhase::Idle;
        } else if let ParliamentPhase::Debating { votes, .. } = &mut row.phase {
            votes.retain(|id, _| row.seats.contains(id));
        }
        row.revision += 1;
        self.preserve_sailors(tag, sailors);
        self.reconcile_debate(tag, date, humans, sink.as_deref_mut());
        for id in lost {
            let reason = if self.provinces[&id].owner.as_deref() != Some(tag) {
                Reason::ProvinceLost
            } else {
                Reason::EligibilityLost
            };
            self.seat_changed(tag, id, reason, date, sink.as_deref_mut());
        }
    }

    pub(crate) fn reconcile_parliament_transactions(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), ActionBlock> {
        let tags: Vec<_> = self
            .countries
            .values()
            .filter(|country| !country.parliament().seats.is_empty())
            .map(|country| country.tag().to_owned())
            .collect();
        for tag in tags {
            let status = self.ordinary_parliament_status(&tag, date, humans);
            if status == Err(Block::Unknown) {
                return Err(Block::Unknown.into());
            }
            self.reconcile_parliament_seats(&tag, date, humans, Some(status), sink.as_deref_mut());
        }
        Ok(())
    }

    pub(crate) fn settle_monthly_parliament_seats(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let tags: Vec<_> = self.country_tags().cloned().collect();
        for tag in tags {
            self.reconcile_parliament(&tag, date, humans, sink.as_deref_mut());
            if !self.countries[&tag].parliament().seats.is_empty() {
                continue;
            }
            let Ok(plan) = self.parliament_seat_candidates(&tag, date, humans) else {
                continue;
            };
            let Some(id) = plan.automatic else { continue };
            if let Some(players) = humans
                && !players.contains(&tag.as_str())
                && self.assign_ai_parliament_seat(&tag, id, date, players, sink.as_deref_mut())
            {
                continue;
            }
            if let Err(error) =
                self.grant_seat(&tag, id, Reason::Automatic, date, sink.as_deref_mut())
            {
                self.push_government_diagnostic(
                    &tag,
                    date,
                    error.error_code(),
                    format!("Cannot seat province {id}"),
                );
            }
        }
    }

    pub(in crate::world) fn collect_seat_modifiers(
        &self,
        id: u32,
        province: &Province,
        key: K,
        out: &mut crate::ModifierAccumulator,
    ) {
        if !matches!(
            key,
            K::LocalTaxModifier
                | K::LocalProductionEfficiency
                | K::LocalManpowerModifier
                | K::LocalSailorsModifier
        ) {
            return;
        }
        let Some(owner) = province.owner.as_deref() else {
            return;
        };
        if !self.countries[owner].parliament().seats.contains(&id) {
            return;
        }
        // 税和生产收入按控制者入账，人力与水手仍按所有者入账。
        if matches!(key, K::LocalTaxModifier | K::LocalProductionEfficiency)
            && self.province_tax_country(id) != Some(owner)
        {
            return;
        }
        for m in &self.script_catalog.parliament_rules.seat_modifiers {
            if let Some((k, value)) = m.linked
                && k == key
            {
                out.push(crate::ModifierEntry {
                    scope: crate::ModifierScope::Province,
                    source: crate::ModifierSource::ParliamentSeat { province: id },
                    value,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SeatPlan;
    use crate::{Development, Province, ProvinceKind};
    use std::collections::BTreeSet;

    #[test]
    fn automatic_seating_fills_only_vacancies_and_preserves_occupied_seats() {
        let province = |controller: &str, tax| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some("AAA".into());
            p.controller = Some(controller.into());
            p.cores.insert("AAA".into());
            p.development = Development {
                tax,
                production: Some(2),
                manpower: Some(3),
            };
            p
        };
        let tied = province("AAA", Some(6));
        let smaller = province("AAA", Some(1));
        let occupied = province("BBB", Some(9));
        let unknown = province("AAA", None);
        let provinces = [
            (8, &tied),
            (3, &tied),
            (2, &occupied),
            (1, &smaller),
            (4, &unknown),
        ];
        let vacant = SeatPlan::from_eligible("AAA", &BTreeSet::new(), provinces);
        assert_eq!(vacant.required_seats(), 1);
        assert_eq!(vacant.missing_seats, 1);
        assert_eq!(vacant.automatic, Some(3));
        assert_eq!(vacant.assignable, [1, 3, 4, 8].into());
        let existing = SeatPlan::from_eligible("AAA", &[2].into(), provinces);
        assert!(existing.eligible.contains(&2));
        assert_eq!(existing.missing_seats, 0);
        assert_eq!(existing.automatic, None);
        let extra = SeatPlan::from_eligible("AAA", &[3].into(), provinces);
        assert_eq!(extra.assignable, [1, 4, 8].into());
        assert_eq!(extra.automatic, None);
        let replacement = SeatPlan::from_eligible("AAA", &[2].into(), [(8, &tied), (3, &tied)]);
        assert_eq!(replacement.automatic, Some(3));
        let incomplete = SeatPlan::from_eligible("AAA", &BTreeSet::new(), [(4, &unknown)]);
        assert_eq!(incomplete.automatic, None);
    }
}
