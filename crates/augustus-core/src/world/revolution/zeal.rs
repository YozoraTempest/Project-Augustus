// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    GameDate,
    revolution_types::{EffectiveAuthority, MilliPoints, RevolutionRules},
};

/// 传播曲线和已生效的改革、黄金时代等来源由规则层求值。
#[derive(Clone, Copy, Debug)]
pub struct AuthorityRules {
    pub absolutism_enabled: bool,
    pub zeal_enabled: bool,
    pub uses_revolutionary_zeal: bool,
    pub absolutism_cap: MilliPoints,
    pub zeal_base: MilliPoints,
    pub zeal_modifiers: MilliPoints,
    pub zeal_limit: MilliPoints,
    pub starting_zeal: MilliPoints,
}

impl AuthorityRules {
    pub fn mode(self) -> EffectiveAuthority {
        if self.zeal_enabled && self.uses_revolutionary_zeal {
            EffectiveAuthority::Zeal
        } else if self.absolutism_enabled {
            EffectiveAuthority::Absolutism
        } else {
            EffectiveAuthority::None
        }
    }

    pub fn zeal_cap(self) -> MilliPoints {
        MilliPoints(
            self.zeal_base
                .0
                .saturating_add(self.zeal_modifiers.0)
                .clamp(0, self.zeal_limit.0.max(0)),
        )
    }
}

/// 输入为已核准的结算边沿。传播只传新完成且有受益者的发展，战争只传结算批次中的实际败方。
#[derive(Clone, Copy, Debug)]
pub enum ZealChange {
    Spread(u64),
    Strengthening,
    LostWar,
    RebelSupport { development: u64, at_war: bool },
    Script(MilliPoints),
}

impl ZealChange {
    fn amount(self, rules: &RevolutionRules) -> i128 {
        let (rate, units) = match self {
            Self::Spread(dev) => (rules.zeal_per_spread_development, dev),
            Self::Strengthening => (rules.zeal_per_strengthening, 1),
            Self::LostWar => (rules.zeal_per_lost_war, 1),
            Self::RebelSupport {
                development,
                at_war: true,
            } => (rules.zeal_per_wartime_rebel_development, development),
            Self::RebelSupport {
                development,
                at_war: false,
            } => (rules.zeal_per_rebel_development, development),
            Self::Script(points) => (points, 1),
        };
        i128::from(rate.0) * i128::from(units)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZealBalance {
    pub points: MilliPoints,
    /// 单位为千分点的 1/12，正负年率均保留有符号余量。
    pub remainder: i32,
}

impl ZealBalance {
    fn adjusted(self, amount: i128, cap: MilliPoints) -> Self {
        let raw = i128::from(self.points.0) + amount;
        let points = raw.clamp(0, i128::from(cap.0)) as i32;
        let clipped = raw != i128::from(points)
            || (points == cap.0 && self.remainder > 0)
            || (points == 0 && self.remainder < 0);
        Self {
            points: MilliPoints(points),
            remainder: if clipped { 0 } else { self.remainder },
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Authority {
    mode: EffectiveAuthority,
    zeal: ZealBalance,
    cap: MilliPoints,
    last_month: Option<(i16, u8)>,
}

impl Default for Authority {
    fn default() -> Self {
        Self {
            mode: EffectiveAuthority::None,
            zeal: ZealBalance {
                points: MilliPoints(0),
                remainder: 0,
            },
            cap: MilliPoints(0),
            last_month: None,
        }
    }
}

impl Authority {
    /// 专制沿用调用方的原值。热忱期间不夹紧休眠专制，切换政体不重开已结算月。
    pub fn refresh(&mut self, rules: AuthorityRules, absolutism: &mut MilliPoints) {
        let previous = self.mode;
        self.mode = rules.mode();
        if self.mode == EffectiveAuthority::Zeal {
            self.cap = rules.zeal_cap();
            if previous != EffectiveAuthority::Zeal {
                self.zeal.points = rules.starting_zeal;
            }
            self.zeal = self.zeal.adjusted(0, self.cap);
        } else {
            self.zeal = Self::default().zeal;
            self.cap = MilliPoints(rules.absolutism_cap.0.max(0));
            absolutism.0 = absolutism.0.clamp(0, self.cap.0);
        }
    }

    pub fn effective(&self, absolutism: MilliPoints) -> (EffectiveAuthority, MilliPoints) {
        (
            self.mode,
            match self.mode {
                EffectiveAuthority::None => MilliPoints(0),
                EffectiveAuthority::Absolutism => absolutism,
                EffectiveAuthority::Zeal => self.zeal.points,
            },
        )
    }

    pub fn add_absolutism(&self, absolutism: &mut MilliPoints, delta: MilliPoints) {
        if self.mode == EffectiveAuthority::Absolutism {
            absolutism.0 = absolutism.0.saturating_add(delta.0).clamp(0, self.cap.0);
        }
    }

    pub fn apply(&mut self, change: ZealChange, rules: &RevolutionRules) -> Option<ZealBalance> {
        if self.mode != EffectiveAuthority::Zeal {
            return None;
        }
        self.zeal = self.zeal.adjusted(change.amount(rules), self.cap);
        Some(self.zeal)
    }

    pub fn preview_month(&self, date: GameDate, annual: MilliPoints) -> Option<ZealBalance> {
        if self.mode != EffectiveAuthority::Zeal
            || self
                .last_month
                .is_some_and(|m| m >= (date.year(), date.month()))
        {
            return None;
        }
        let total = i128::from(annual.0) + i128::from(self.zeal.remainder);
        let balance = ZealBalance {
            remainder: (total % 12) as i32,
            ..self.zeal
        };
        Some(balance.adjusted(total / 12, self.cap))
    }

    pub fn settle_month(&mut self, date: GameDate, annual: MilliPoints) -> Option<ZealBalance> {
        self.zeal = self.preview_month(date, annual)?;
        self.last_month = Some((date.year(), date.month()));
        Some(self.zeal)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/zeal/f05_zeal.rs"]
mod f05_zeal;
