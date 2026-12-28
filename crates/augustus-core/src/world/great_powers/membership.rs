// SPDX-License-Identifier: GPL-3.0-only

use super::ScoreBreakdown;
use crate::{
    GameDate,
    revolution_types::{CountryInstance, GreatPowerRules, RevolutionError, ScoreInput},
};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    Ordinary {
        rank: usize,
    },
    Grace {
        fell_on: GameDate,
        expires_on: GameDate,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MembershipEdge {
    Gained(CountryInstance),
    Lost(CountryInstance),
}

/// 排名键按分数与国家实例判等，拆项不同也可以是同一个排名键。
#[derive(Debug, Clone)]
struct Ranked(ScoreBreakdown);

impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.rank_cmp(&other.0)
    }
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ranked {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ranked {}

#[derive(Debug, Clone, Default)]
pub struct GreatPowers {
    rules: GreatPowerRules,
    by_tag: BTreeMap<String, Ranked>,
    order: BTreeSet<Ranked>,
    members: BTreeMap<CountryInstance, Membership>,
    deadlines: BTreeSet<(GameDate, CountryInstance)>,
}

impl GreatPowers {
    pub fn new(rules: GreatPowerRules) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }

    /// 所有候选人，含普通席位以外的挑战者。只有 Ordinary 具有普通顺位。
    pub fn candidates(&self) -> impl Iterator<Item = &ScoreBreakdown> {
        self.order.iter().map(|row| &row.0)
    }

    pub fn membership(&self, country: &CountryInstance) -> Option<Membership> {
        self.members.get(country).copied()
    }

    pub fn members(&self) -> impl Iterator<Item = (&CountryInstance, Membership)> {
        self.members.iter().map(|(k, v)| (k, *v))
    }
    pub fn score(&self, tag: &str) -> Option<&ScoreBreakdown> {
        self.by_tag.get(tag).map(|r| &r.0)
    }
    pub(super) fn restore_grace(
        &mut self,
        country: CountryInstance,
        fell_on: GameDate,
        expires_on: GameDate,
    ) {
        self.transition(
            country,
            Some(Membership::Grace {
                fell_on,
                expires_on,
            }),
            &mut Vec::new(),
        );
    }

    pub fn next_expiry(&self) -> Option<GameDate> {
        self.deadlines.first().map(|(date, _)| *date)
    }

    /// 按游戏日期递增提交。首次传全部国家，此后每个变化标签传一条最终状态，
    /// 包括灭国或新世代。省略表示未变化，空批次只处理到期。
    pub fn refresh(
        &mut self,
        today: GameDate,
        changes: &[ScoreInput],
    ) -> Result<Vec<MembershipEdge>, RevolutionError> {
        let mut edges = Vec::new();
        if changes.is_empty() {
            self.expire_through(today, &mut edges);
            return Ok(edges);
        }

        let mut updates = BTreeMap::new();
        for input in changes {
            let row = ScoreBreakdown::calculate(input, &self.rules)?.map(Ranked);
            if updates.insert(input.country.tag.as_str(), row).is_some() {
                return Err(RevolutionError::DuplicateCountry);
            }
        }

        let ordinary = self.projected_seats(&updates);
        let mut falling = Vec::new();
        for old in self.candidates().take(self.rules.seats) {
            let country = &old.country;
            if ordinary.contains_key(country) {
                continue;
            }
            if let Some(update) = updates.get(country.tag.as_str())
                && update.as_ref().is_none_or(|row| row.0.country != *country)
            {
                continue;
            }
            falling.push(country.clone());
        }
        let grace = if falling.is_empty() || self.rules.grace_years == 0 {
            None
        } else {
            let months = u32::from(self.rules.grace_years) * 12;
            let expires_on = today
                .checked_add_months(months)
                .ok_or(RevolutionError::DateOutOfRange)?;
            Some(Membership::Grace {
                fell_on: today,
                expires_on,
            })
        };

        // 跨过的截止日先结清。今天到期的国家仍可在本批回榜。
        if let Some(yesterday) = today.previous_day() {
            self.expire_through(yesterday, &mut edges);
        }
        for (tag, update) in updates {
            if let Some(old) = self.by_tag.remove(tag) {
                self.order.remove(&old);
                if update
                    .as_ref()
                    .is_none_or(|row| row.0.country != old.0.country)
                {
                    self.transition(old.0.country, None, &mut edges);
                }
            }
            if let Some(row) = update {
                self.order.insert(row.clone());
                self.by_tag.insert(tag.to_owned(), row);
            }
        }
        for country in falling {
            self.transition(country, grace, &mut edges);
        }
        for (country, rank) in ordinary {
            self.transition(country, Some(Membership::Ordinary { rank }), &mut edges);
        }
        self.expire_through(today, &mut edges);
        Ok(edges)
    }

    /// 未变化候选的前 K 名加全部新分数足以决定新席位。
    fn projected_seats(
        &self,
        updates: &BTreeMap<&str, Option<Ranked>>,
    ) -> BTreeMap<CountryInstance, usize> {
        let seats = self.rules.seats;
        let contenders: BTreeSet<_> = self
            .order
            .iter()
            .filter(|row| !updates.contains_key(row.0.country.tag.as_str()))
            .take(seats)
            .chain(updates.values().flatten())
            .collect();
        contenders
            .into_iter()
            .take(seats)
            .enumerate()
            .map(|(index, row)| (row.0.country.clone(), index + 1))
            .collect()
    }

    fn expire_through(&mut self, date: GameDate, edges: &mut Vec<MembershipEdge>) {
        while let Some((expires_on, country)) = self.deadlines.first()
            && *expires_on <= date
        {
            self.transition(country.clone(), None, edges);
        }
    }

    fn transition(
        &mut self,
        country: CountryInstance,
        next: Option<Membership>,
        edges: &mut Vec<MembershipEdge>,
    ) {
        let previous = self.membership(&country);
        if previous == next {
            return;
        }
        if let Some(Membership::Grace { expires_on, .. }) = previous {
            self.deadlines.remove(&(expires_on, country.clone()));
        }
        if let Some(membership) = next {
            if let Membership::Grace { expires_on, .. } = membership {
                self.deadlines.insert((expires_on, country.clone()));
            }
            self.members.insert(country.clone(), membership);
            if previous.is_none() {
                edges.push(MembershipEdge::Gained(country));
            }
        } else {
            self.members.remove(&country);
            edges.push(MembershipEdge::Lost(country));
        }
    }
}

impl GreatPowers {
    pub(super) fn migrate(&mut self, m: &crate::identity::Move) {
        m.account(&mut self.by_tag);
        if let Some(r) = self.by_tag.get_mut(&m.new.tag) {
            m.instance(&mut r.0.country)
        }
        self.order = self.by_tag.values().cloned().collect();
        m.instances(&mut self.members);
        self.deadlines = std::mem::take(&mut self.deadlines)
            .into_iter()
            .map(|(d, mut i)| {
                m.instance(&mut i);
                (d, i)
            })
            .collect();
    }
}
