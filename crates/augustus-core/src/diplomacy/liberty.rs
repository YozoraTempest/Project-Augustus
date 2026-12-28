// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::Money;

/// 自由渴望的全局系数，金额类型仅用于保留十进制定点精度，结果以百分点计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibertyRules {
    pub relative_power: Money,
    pub positive_opinion: Money,
    pub negative_opinion: Money,
    pub historical_friend: Money,
    pub historical_rival: Money,
    pub diplomatic_technology: Money,
    pub diplomatic_reputation: Money,
    pub war_exhaustion: Money,
    pub mercantilism: Money,
    pub administrative_efficiency: Money,
    pub annexation: Money,
    pub royal_marriage: Money,
}

impl Default for LibertyRules {
    fn default() -> Self {
        Self {
            relative_power: Money::from(100),
            positive_opinion: Money::new(-25, 2),
            negative_opinion: Money::new(25, 2),
            historical_friend: Money::ZERO,
            historical_rival: Money::ZERO,
            diplomatic_technology: Money::ZERO,
            diplomatic_reputation: Money::ZERO,
            war_exhaustion: Money::ZERO,
            mercantilism: Money::ZERO,
            administrative_efficiency: Money::ZERO,
            annexation: Money::ZERO,
            royal_marriage: Money::ZERO,
        }
    }
}
