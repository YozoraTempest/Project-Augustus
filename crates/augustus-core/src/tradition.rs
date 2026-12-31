// SPDX-License-Identifier: GPL-3.0-only

//! 两军种各自按百万分之一点记账。余量的单位为 1 / 12000 微点，
//! 同时保留年衰减的千分位和分到十二个月时的小数。

use crate::GameDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MICRO_PER_POINT: i64 = 1_000_000;
const MAX: i64 = 100 * MICRO_PER_POINT;
const MONTH_DIVISOR: i64 = 12 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Branch {
    Army,
    Navy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraditionSource {
    Battle(u32),
    Fort(u32),
    Script,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraditionChange {
    pub on: GameDate,
    pub source: TraditionSource,
    pub delta_micro: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraditionMonth {
    pub on: GameDate,
    pub opening_micro: i64,
    pub annual_income_micro: i64,
    pub decay_permille: i64,
    pub delta_micro: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraditionAccount {
    pub balance_micro: i64,
    pub remainder: i64,
    pub last_month: Option<TraditionMonth>,
    pub last_change: Option<TraditionChange>,
}

impl TraditionAccount {
    fn apply(&mut self, delta: i64) -> i64 {
        let old = self.balance_micro;
        self.balance_micro = old.saturating_add(delta).clamp(0, MAX);
        if (self.balance_micro == MAX && self.remainder > 0)
            || (self.balance_micro == 0 && self.remainder < 0)
        {
            self.remainder = 0;
        }
        self.balance_micro - old
    }

    pub(crate) fn settle(&mut self, on: GameDate, annual_income_micro: i64, decay_permille: i64) {
        let decay_permille = decay_permille.max(0);
        if self.last_month.is_some_and(|m| m.on >= on) {
            return;
        }
        let opening_micro = self.balance_micro;
        let net = i128::from(annual_income_micro) * 1000
            - i128::from(opening_micro) * i128::from(decay_permille)
            + i128::from(self.remainder);
        self.remainder = (net % i128::from(MONTH_DIVISOR)) as i64;
        let delta_micro = self.apply(
            (net / i128::from(MONTH_DIVISOR)).clamp(-i128::from(MAX), i128::from(MAX)) as i64,
        );
        self.last_month = Some(TraditionMonth {
            on,
            opening_micro,
            annual_income_micro,
            decay_permille,
            delta_micro,
        });
    }

    pub(crate) fn change(&mut self, on: GameDate, source: TraditionSource, amount: i64) -> i64 {
        let delta_micro = self.apply(amount);
        self.last_change = Some(TraditionChange {
            on,
            source,
            delta_micro,
        });
        delta_micro
    }

    pub(crate) fn valid(&self, date: GameDate) -> bool {
        (0..=MAX).contains(&self.balance_micro)
            && self.remainder.unsigned_abs() < MONTH_DIVISOR as u64
            && !(self.balance_micro == 0 && self.remainder < 0)
            && !(self.balance_micro == MAX && self.remainder > 0)
            && self.last_month.is_none_or(|m| {
                m.on.day() == 1
                    && m.on <= date
                    && (0..=MAX).contains(&m.opening_micro)
                    && (0..=MAX).contains(&m.opening_micro.saturating_add(m.delta_micro))
                    && m.decay_permille >= 0
            })
            && self
                .last_change
                .is_none_or(|c| c.on <= date && (-MAX..=MAX).contains(&c.delta_micro))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraditionState {
    pub army: TraditionAccount,
    pub navy: TraditionAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SavedTraditions(
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    pub  BTreeMap<String, TraditionState>,
);
