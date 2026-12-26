// SPDX-License-Identifier: GPL-3.0-only

//! 革命领域的纯状态转移。调用方提供同一结算批次的有效事实。

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "Pure transitions precede World integration")
)]

pub mod center;
pub mod coverage;
pub mod france;
pub mod guard;
pub mod spread;
pub mod target;
pub mod treaty;
pub mod war;
pub mod zeal;

#[cfg(test)]
mod examples {
    use crate::revolution_types::{CountryInstance, MilliPoints, Progress, RevolutionRules};

    pub fn country(tag: &str) -> CountryInstance {
        CountryInstance {
            tag: tag.into(),
            generation: 1,
        }
    }

    pub fn rules() -> RevolutionRules {
        RevolutionRules {
            spread_slots: 3,
            daily_spread: MilliPoints::ONE,
            embrace_min_spread: Progress::COMPLETE,
            embrace_min_development: 0,
            zeal_per_spread_development: MilliPoints(100),
            zeal_per_strengthening: MilliPoints(5000),
            zeal_per_lost_war: MilliPoints(-20000),
            zeal_per_wartime_rebel_development: MilliPoints(50),
            zeal_per_rebel_development: MilliPoints(10),
            claim_min_zeal: MilliPoints(20000),
            claim_cooldown_months: 12,
        }
    }
}
