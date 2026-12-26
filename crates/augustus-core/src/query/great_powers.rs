// SPDX-License-Identifier: GPL-3.0-only

//! 仅接收当前席位已授权的行与字段。真实名次也须单独授权。

use crate::{GameDate, great_powers::ScoreBreakdown, revolution_types::CountryInstance};

/// Known(None) 表示已知不存在，Unknown 表示无数据，Hidden 表示未获授权。
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum Field<T> {
    Known(T),
    Unknown,
    Hidden,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct VisiblePage<T> {
    pub visible_count: usize,
    pub rows: Vec<T>,
}

impl<T> VisiblePage<T> {
    pub(super) fn sorted(
        mut visible: Vec<T>,
        offset: usize,
        limit: usize,
        compare: impl FnMut(&T, &T) -> std::cmp::Ordering,
    ) -> Self {
        visible.sort_by(compare);
        Self {
            visible_count: visible.len(),
            rows: visible.into_iter().skip(offset).take(limit).collect(),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct GreatPowerRow {
    pub country: CountryInstance,
    pub rank: Field<Option<usize>>,
    pub score: Field<u128>,
    pub grace_expires: Field<Option<GameDate>>,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct OwnGreatPower {
    pub row: GreatPowerRow,
    pub breakdown: Field<ScoreBreakdown>,
    pub threshold: Field<u128>,
}

pub type GreatPowersPage = VisiblePage<GreatPowerRow>;

impl GreatPowersPage {
    /// 有名次的按原名次，其余按公开身份稳定排列，不借用未显示的分数。
    pub fn from_visible(rows: Vec<GreatPowerRow>, offset: usize, limit: usize) -> Self {
        let key = |row: &GreatPowerRow| match row.rank {
            Field::Known(Some(rank)) => (false, Some(rank)),
            _ => (true, None),
        };
        Self::sorted(rows, offset, limit, |a, b| {
            key(a).cmp(&key(b)).then_with(|| a.country.cmp(&b.country))
        })
    }
}

use super::{LedgerPolicy, QueryError, QueryRequest, QueryResponse, View};
use crate::great_powers::Membership;

impl QueryRequest {
    pub fn is_great_powers(&self) -> bool {
        matches!(self, Self::GreatPowersPage { .. } | Self::OwnGreatPower)
    }
}

impl GreatPowerRow {
    pub(crate) fn project(
        score: &ScoreBreakdown,
        membership: Option<Membership>,
        details: bool,
    ) -> Self {
        let (rank, expires) = match membership {
            Some(Membership::Ordinary { rank }) => (Some(rank), None),
            Some(Membership::Grace { expires_on, .. }) => (None, Some(expires_on)),
            None => (None, None),
        };
        Self {
            country: score.country.clone(),
            rank: if details {
                Field::Known(rank)
            } else {
                Field::Hidden
            },
            score: if details {
                Field::Known(score.rounded_score())
            } else {
                Field::Hidden
            },
            grace_expires: if details {
                Field::Known(expires)
            } else {
                Field::Hidden
            },
        }
    }
}

impl View<'_> {
    pub(super) fn great_power_page(
        &self,
        policy: LedgerPolicy,
        offset: usize,
        limit: usize,
    ) -> Result<QueryResponse, QueryError> {
        if !self.world.great_powers_enabled() {
            return Err(QueryError::UnavailableTarget);
        }
        let board = &self.world.great_powers.standings;
        let rows = board
            .members()
            .filter(|(country, _)| self.known(&country.tag))
            .filter_map(|(country, m)| {
                Some(GreatPowerRow::project(
                    board.score(&country.tag)?,
                    Some(m),
                    policy == LedgerPolicy::Standard,
                ))
            })
            .collect();
        Ok(QueryResponse::GreatPowersPage(
            GreatPowersPage::from_visible(rows, offset, limit),
        ))
    }

    pub(super) fn own_great_power(&self) -> Result<QueryResponse, QueryError> {
        let tag = self.actor()?;
        if self.viewer.observer() || self.humans.is_some_and(|h| !h.contains(&tag)) {
            return Err(QueryError::NoCountry);
        }
        let board = &self.world.great_powers.standings;
        let score = board.score(tag).ok_or(QueryError::UnavailableTarget)?;
        Ok(QueryResponse::OwnGreatPower(Box::new(OwnGreatPower {
            row: GreatPowerRow::project(score, board.membership(&score.country), true),
            breakdown: Field::Known(score.clone()),
            threshold: Field::Hidden,
        })))
    }
}

#[cfg(test)]
mod f08_rows {
    use super::*;

    #[test]
    fn visible_page_keeps_rank_gaps_and_distinguishes_unknown_from_zero() {
        let row = |tag: &str, rank, score| GreatPowerRow {
            country: CountryInstance {
                tag: tag.into(),
                generation: 1,
            },
            rank,
            score,
            grace_expires: Field::Hidden,
        };
        let leader = row("CCC", Field::Known(Some(4)), Field::Known(0));
        let unknown = row("AAA", Field::Unknown, Field::Unknown);
        let hidden = row("BBB", Field::Hidden, Field::Hidden);
        let mut rows = vec![hidden.clone(), unknown.clone(), leader.clone()];
        let page = GreatPowersPage::from_visible(rows.clone(), 0, 2);
        assert_eq!(page.visible_count, 3);
        assert_eq!(page.rows, [leader, unknown]);
        rows.reverse();
        let last = GreatPowersPage::from_visible(rows, 2, usize::MAX);
        assert_eq!(last.rows, [hidden]);
    }
}
