// SPDX-License-Identifier: GPL-3.0-only

//! 卫队与普通团共用兵种、型号与战斗公式。以下输入只在军事域结算时派生。

use serde::{Deserialize, Serialize};

pub mod costs;
pub mod drill;
pub mod orders;
pub mod quota;
pub mod strikes;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegimentClass {
    #[default]
    Regular,
    RevolutionaryGuard,
}

impl RegimentClass {
    /// 已由规则层分离的卫队专属来源，不能并入国家通用修正。
    fn guard_only<T: Default>(self, value: T) -> T {
        match self {
            Self::Regular => T::default(),
            Self::RevolutionaryGuard => value,
        }
    }
}
