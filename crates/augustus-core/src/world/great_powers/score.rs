// SPDX-License-Identifier: GPL-3.0-only

use crate::revolution_types::{
    CountryInstance, CountryStatus, GreatPowerRules, RevolutionError, ScoreInput,
};
use std::{cmp::Ordering, collections::BTreeMap};

const PERMILLE: u128 = 1_000;

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ScoreBreakdown {
    pub country: CountryInstance,
    pub own_development: u64,
    pub subject_development: u64,
    pub subject_contribution_permille: u16,
    pub institution_penalty_permille: u32,
    numerator: u128,
    denominator: u128,
}

impl ScoreBreakdown {
    /// 相同直接关系只计一次。两条不同发展不能依靠遍历顺序任选一条。
    pub fn calculate(
        input: &ScoreInput,
        rules: &GreatPowerRules,
    ) -> Result<Option<Self>, RevolutionError> {
        if matches!(
            input.status,
            CountryStatus::Subject | CountryStatus::Extinct
        ) {
            return Ok(None);
        }

        let mut direct = BTreeMap::new();
        for edge in &input.subjects {
            if edge.tributary || edge.overlord != input.country || edge.subject == input.country {
                continue;
            }
            if let Some(previous) = direct.insert(&edge.subject, edge.development)
                && previous != edge.development
            {
                return Err(RevolutionError::ConflictingSubject);
            }
        }
        let subject_development = direct
            .into_values()
            .try_fold(0_u64, u64::checked_add)
            .ok_or(RevolutionError::DevelopmentOverflow)?;
        Ok(Some(Self {
            country: input.country.clone(),
            own_development: input.own_development,
            subject_development,
            subject_contribution_permille: rules.subject_contribution_permille,
            institution_penalty_permille: input.institution_penalty_permille,
            numerator: u128::from(input.own_development) * PERMILLE
                + u128::from(subject_development) * u128::from(rules.subject_contribution_permille),
            denominator: PERMILLE + u128::from(input.institution_penalty_permille),
        }))
    }

    pub fn numerator(&self) -> u128 {
        self.numerator
    }

    pub fn denominator(&self) -> u128 {
        self.denominator
    }

    /// 前列在先。分子小于 2^81，分母小于 2^33，交叉乘积在 u128 范围内。
    pub fn rank_cmp(&self, other: &Self) -> Ordering {
        (other.numerator() * self.denominator())
            .cmp(&(self.numerator() * other.denominator()))
            .then_with(|| self.country.cmp(&other.country))
    }

    /// 仅用于展示，半点向上取整。
    pub fn rounded_score(&self) -> u128 {
        (self.numerator() + self.denominator() / 2) / self.denominator()
    }
}
