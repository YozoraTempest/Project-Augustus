// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{LeaderHistory, ModifierKey, Money};

fn power_kind(kind: LeaderKind) -> MonarchPowerKind {
    if kind.is_naval() {
        MonarchPowerKind::Dip
    } else {
        MonarchPowerKind::Mil
    }
}

impl World {
    // 仅在生成新将领时叠加国家点数，不改变抽取次数或重写历史将领。
    pub(super) fn add_officer_pips(
        &self,
        country: &str,
        kind: LeaderKind,
        pips: &mut [u8; 4],
        cap: u8,
    ) {
        use ModifierKey::*;
        let keys: &[ModifierKey] = if kind.is_naval() {
            &[LeaderNavalFire, LeaderNavalShock, LeaderNavalManeuver]
        } else {
            &[
                LeaderLandFire,
                LeaderLandShock,
                LeaderLandManeuver,
                LeaderSiege,
            ]
        };
        for (pip, &key) in pips.iter_mut().zip(keys) {
            let bonus = self.country_flat(country, key).trunc();
            *pip = u8::try_from(
                bonus
                    .saturating_add(crate::Money::from(*pip))
                    .clamp(crate::Money::ZERO, crate::Money::from(cap)),
            )
            .unwrap();
        }
    }

    /// 按陆军、海军顺序返回需要名额的现役人数；君主和继承人不占名额。
    pub fn officer_counts(&self, tag: &str) -> [u32; 2] {
        let mut counts = [0; 2];
        for (&id, leader) in self.generals() {
            if leader.country == tag && self.uses_officer_slot(id, leader) {
                counts[usize::from(leader.is_naval())] += 1;
            }
        }
        counts
    }

    fn uses_officer_slot(&self, id: u32, leader: &Leader) -> bool {
        leader.court_role().is_none() && !self.is_mercenary_general(id)
    }

    /// 按当期国家表行序归集陆海军名额，保留没有军官或领地的国家。
    pub(in crate::world) fn monthly_officer_counts(&self) -> Vec<(&String, [u32; 2])> {
        let mut rows: Vec<_> = self.country_tags().map(|tag| (tag, [0; 2])).collect();
        for (&id, leader) in self.generals() {
            if let Some(row) = self.country_offset(&leader.country)
                && self.uses_officer_slot(id, leader)
            {
                rows[row].1[usize::from(leader.is_naval())] += 1;
            }
        }
        rows
    }

    /// 返回国家指定军种的免维护名额；军种上限按每百单位的脚本系数折算。
    pub fn free_officer_pool(&self, tag: &str, naval: bool) -> u32 {
        let rules = &self.military_rules.officers;
        let (limit, factor) = if naval {
            (self.country_naval_force_limit(tag), rules.navy_per_hundred)
        } else {
            (self.country_land_force_limit(tag), rules.land_per_hundred)
        };
        let extra = Money::from(limit.unwrap_or_default()) * factor / Money::from(100);
        self.free_leader_pool(tag)
            .saturating_add(u32::try_from(extra.trunc()).unwrap_or_default())
    }

    /// 返回陆军每月军事点、海军每月外交点的维护费用。
    pub fn leader_upkeep(&self, tag: &str) -> [u32; 2] {
        self.leader_upkeep_for_counts(tag, self.officer_counts(tag))
    }

    pub(in crate::world) fn leader_upkeep_for_counts(
        &self,
        tag: &str,
        counts: [u32; 2],
    ) -> [u32; 2] {
        std::array::from_fn(|index| {
            let count = counts[index];
            if count == 0 {
                return 0;
            }
            count
                .saturating_sub(self.free_officer_pool(tag, index == 1))
                .saturating_mul(self.military_rules.officers.maintenance)
        })
    }

    pub fn quote_recruit_officer(&self, tag: &str, kind: LeaderKind) -> Result<u32, LeaderError> {
        let mut power = self
            .country(tag)
            .ok_or(PoliticsError::UnknownCountry)?
            .monarch_power
            .clone();
        if matches!(kind, LeaderKind::Conquistador | LeaderKind::Explorer)
            && self.country_flat(tag, ModifierKey::MayExplore) <= Money::ZERO
        {
            return Err(LeaderError::Exploration);
        }
        let rules = &self.military_rules.officers;
        let cost = match kind {
            LeaderKind::General => Some(rules.general_cost),
            LeaderKind::Conquistador => rules.conquistador_cost,
            LeaderKind::Admiral => rules.admiral_cost,
            LeaderKind::Explorer => self.visibility.explorer_cost,
        }
        .ok_or(LeaderError::Recruitment)?;
        let cost = if cost == 0 {
            0
        } else {
            self.country_points(tag, ModifierKey::AllPowerCost, cost)
        };
        power.spend(power_kind(kind), cost)?;
        self.military
            .next_general_id
            .checked_add(1)
            .ok_or(LeaderError::Limit)?;
        Ok(cost)
    }

    pub(crate) fn recruit_officer(
        &mut self,
        tag: &str,
        kind: LeaderKind,
        date: GameDate,
    ) -> Result<(), LeaderError> {
        self.commission_officer(tag, kind, Some(date))
    }

    pub(in crate::world) fn commission_officer(
        &mut self,
        tag: &str,
        kind: LeaderKind,
        since: Option<GameDate>,
    ) -> Result<(), LeaderError> {
        let cost = self.quote_recruit_officer(tag, kind)?;
        self.country_mut(tag)
            .unwrap()
            .monarch_power
            .spend(power_kind(kind), cost)?;
        let tradition = self.traditions(tag).map_or(0, |state| {
            let account = if kind.is_naval() {
                &state.navy
            } else {
                &state.army
            };
            (account.balance_micro / crate::tradition::MICRO_PER_POINT) as u8
        });
        let history = (kind != LeaderKind::General).then(|| LeaderHistory {
            name: format!("{tag} #{}", self.military.next_general_id),
            kind,
            since,
            until: None,
            personality: None,
            court_role: None,
        });
        self.create_officer(tag, tradition, history);
        if let Some(date) = since {
            self.military_hook(crate::script::OnAction::LeaderRecruited, tag, None, date);
        }
        Ok(())
    }

    pub fn quote_court_general(
        &self,
        tag: &str,
        heir: bool,
        date: GameDate,
    ) -> Result<(), LeaderError> {
        let country = self.country(tag).ok_or(PoliticsError::UnknownCountry)?;
        let person = if heir {
            &country.heir
        } else {
            &country.monarch
        };
        let role = if heir { "heir" } else { "ruler" };
        let person = person.as_ref().ok_or(LeaderError::Court)?;
        if person.name.trim().is_empty()
            || person
                .age_at(date)
                .is_none_or(|age| u32::from(age) < self.military_rules.officers.adulthood)
            || self
                .generals()
                .values()
                .any(|leader| leader.country == tag && leader.court_role() == Some(role))
        {
            return Err(LeaderError::Court);
        }
        self.military
            .next_general_id
            .checked_add(1)
            .ok_or(LeaderError::Limit)?;
        Ok(())
    }

    pub(crate) fn appoint_court_general(
        &mut self,
        tag: &str,
        heir: bool,
        date: GameDate,
    ) -> Result<(), LeaderError> {
        self.quote_court_general(tag, heir, date)?;
        let country = self.country(tag).unwrap();
        let person = if heir {
            &country.heir
        } else {
            &country.monarch
        };
        let person = person.as_ref().unwrap();
        let history = LeaderHistory {
            name: person.name.clone(),
            kind: LeaderKind::General,
            since: Some(date),
            until: None,
            personality: None,
            court_role: Some(if heir { "heir" } else { "ruler" }.into()),
        };
        let tradition = self.traditions(tag).map_or(0, |state| {
            (state.army.balance_micro / crate::tradition::MICRO_PER_POINT) as u8
        });
        self.create_officer(tag, tradition, Some(history));
        Ok(())
    }

    pub fn quote_dismiss_officer(&self, tag: &str, id: u32) -> Result<(), LeaderError> {
        let leader = self
            .generals()
            .get(&id)
            .filter(|leader| leader.country == tag)
            .ok_or(LeaderError::General)?;
        if leader.court_role().is_some() {
            return Err(LeaderError::Royal);
        }
        if self.is_mercenary_general(id)
            || self.all_armies().any(|army| army.general == Some(id))
            || self
                .fleets()
                .values()
                .any(|fleet| fleet.admiral == Some(id))
        {
            return Err(LeaderError::Assigned);
        }
        Ok(())
    }

    pub(crate) fn dismiss_officer(&mut self, tag: &str, id: u32) -> Result<(), LeaderError> {
        self.quote_dismiss_officer(tag, id)?;
        self.military.generals.remove(&id);
        self.change_log
            .country(D::MILITARY | D::LEADERS | D::MONARCH_PWR, tag);
        Ok(())
    }

    pub fn quote_admiral_assignment(
        &self,
        tag: &str,
        fleet: u32,
        admiral: Option<u32>,
    ) -> Result<(), LeaderError> {
        self.check_officer_port(tag, fleet)
            .map_err(|_| LeaderError::Fleet)?;
        if let Some(id) = admiral {
            self.generals()
                .get(&id)
                .filter(|leader| leader.country == tag && leader.is_naval())
                .ok_or(LeaderError::General)?;
            if self
                .fleets()
                .iter()
                .any(|(&other, f)| other != fleet && f.admiral == Some(id))
            {
                return Err(LeaderError::Assigned);
            }
        }
        Ok(())
    }

    pub(crate) fn assign_admiral(
        &mut self,
        tag: &str,
        fleet: u32,
        admiral: Option<u32>,
    ) -> Result<(), LeaderError> {
        self.quote_admiral_assignment(tag, fleet, admiral)?;
        let explorer =
            admiral.is_some_and(|id| self.generals()[&id].kind() == LeaderKind::Explorer);
        let row = self.naval.fleets.get_mut(&fleet).unwrap();
        row.admiral = admiral;
        row.explorer = explorer;
        self.remember_fleet_arrival(fleet);
        self.change_log
            .country(D::MILITARY | D::LEADERS | D::BLOCKADES | D::TRADE, tag);
        Ok(())
    }
}
