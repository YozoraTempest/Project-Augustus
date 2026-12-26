// SPDX-License-Identifier: GPL-3.0-only

//! 革命展示只接收经过席位裁剪的行。不可见省不生成占位行。

use super::great_powers::{Field, VisiblePage};
use crate::{
    GameDate,
    revolution_types::{
        CountryInstance, EffectiveAuthority, MilliPoints, Progress, RevolutionBlock,
        RevolutionExpectation, RevolutionPhase,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvinceRevolution {
    pub province: u32,
    pub center: Field<bool>,
    pub source: Field<Option<u32>>,
    pub progress: Field<Progress>,
    pub remaining_days: Field<Option<u32>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevolutionSource {
    pub rule_key: String,
    pub scope: String,
    pub unit: String,
    pub delta: Field<MilliPoints>,
    pub expires_on: Field<Option<GameDate>>,
    pub blocked_by: Field<Option<RevolutionBlock>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevolutionOverview {
    pub sources: Vec<RevolutionSource>,
    pub phase: Field<RevolutionPhase>,
    pub target: Field<Option<CountryInstance>>,
    pub authority: Field<EffectiveAuthority>,
    pub zeal: Field<MilliPoints>,
    pub maximum_zeal: Field<MilliPoints>,
    /// 仅使用已获授权的整体比例，不能从省页合计推断。
    pub coverage: Field<Progress>,
    pub provinces: VisiblePage<ProvinceRevolution>,
}

impl VisiblePage<ProvinceRevolution> {
    pub fn from_visible(rows: Vec<ProvinceRevolution>, offset: usize, limit: usize) -> Self {
        Self::sorted(rows, offset, limit, |a, b| a.province.cmp(&b.province))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevolutionQuote {
    pub executable: bool,
    pub blocked_by: Field<Option<RevolutionBlock>>,
    pub military_power_cost: Field<u32>,
    pub military_power_balance: Field<u32>,
    pub reform_changes: Field<Vec<String>>,
    pub alliance_changes: Field<Vec<CountryInstance>>,
    pub consequences: Vec<String>,
    pub cooldown_until: Field<Option<GameDate>>,
    pub expected: Option<RevolutionExpectation>,
}

#[cfg(test)]
mod f08_rows {
    use super::*;

    #[test]
    fn province_pages_count_only_disclosed_rows_and_keep_progress_redacted() {
        let row = |province, progress| ProvinceRevolution {
            province,
            center: Field::Unknown,
            source: Field::Hidden,
            progress,
            remaining_days: Field::Hidden,
        };
        let rows = vec![
            row(12, Field::Hidden),
            row(2, Field::Known(Progress::ZERO)),
            row(8, Field::Unknown),
        ];
        let page = VisiblePage::<ProvinceRevolution>::from_visible(rows.clone(), 0, 2);
        assert_eq!(page.visible_count, 3);
        assert_eq!(page.rows, [rows[1].clone(), rows[2].clone()]);
        let last = VisiblePage::<ProvinceRevolution>::from_visible(rows, 2, 2);
        assert_eq!(last.rows, [row(12, Field::Hidden)]);
    }
}
