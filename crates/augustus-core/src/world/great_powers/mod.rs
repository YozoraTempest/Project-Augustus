// SPDX-License-Identifier: GPL-3.0-only

//! 列强评分、普通顺位与身份变迁。由调用方汇总同批最终变化后提交。

mod actions;
pub mod break_alliance;
#[cfg(test)]
#[path = "../../../tests/unit/world/great_powers/f14_status.rs"]
mod f14_status;
pub mod influence_debt;
mod inputs;
pub mod intervene;
pub use inputs::{GreatPowerHistory, GreatPowersState};
mod membership;
mod score;

pub use membership::{GreatPowers, Membership, MembershipEdge};
pub use score::ScoreBreakdown;

#[cfg(test)]
#[path = "../../../tests/unit/world/great_powers/f01_rank.rs"]
mod f01_rank;
