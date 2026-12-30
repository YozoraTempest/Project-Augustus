// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{CelestialMonth, DirtyDomains, GameDate, ModifierKey, Money, REBEL_TAG, SaveError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CorruptionAccount {
    balance: Money,
    // 静态来源可按连续比例缩放，年化余数保留其完整精度。
    remainder: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct SavedCorruption(
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    std::collections::BTreeMap<String, CorruptionAccount>,
);

impl World {
    /// 仅权威世界可读。失地封存，重新取得领土后继续结算。
    pub fn corruption(&self, tag: &str) -> Option<Money> {
        if self.shadow_target.is_some() || tag == REBEL_TAG {
            return None;
        }
        self.country(tag)?;
        Some(self.corruption.get(tag).map_or(Money::ZERO, |a| a.balance))
    }

    pub fn next_corruption_month(&self, tag: &str) -> Option<CelestialMonth> {
        self.corruption_month(
            tag,
            super::celestial::next_month(self.government_eval_date())?,
        )
    }

    /// 将有符号微点增量写入国家腐败账，余额限制在 0 到 100 点。
    pub(crate) fn adjust_corruption(&mut self, tag: &str, delta_micro: i64) -> bool {
        let Some(opening) = self.corruption(tag) else {
            return false;
        };
        let mut account = self.corruption.get(tag).copied().unwrap_or_default();
        account.balance =
            (opening + Money::new(delta_micro, 6)).clamp(Money::ZERO, Money::from(100));
        if account.balance == opening {
            return false;
        }
        if (account.balance.is_zero() && account.remainder < Money::ZERO)
            || (account.balance == Money::from(100) && account.remainder > Money::ZERO)
        {
            account.remainder = Money::ZERO;
        }
        self.write_corruption(tag, account);
        true
    }

    fn write_corruption(&mut self, tag: &str, account: CorruptionAccount) {
        self.change_log.country(
            DirtyDomains::MODIFIERS
                | DirtyDomains::SCRIPT
                | DirtyDomains::CELESTIAL
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::REBELS
                | DirtyDomains::TRADE
                | DirtyDomains::TREASURY
                | DirtyDomains::MANPOWER
                | DirtyDomains::ESTATES
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::MONARCH_PWR
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::COURT,
            tag,
        );
        if account == CorruptionAccount::default() {
            self.corruption.remove(tag);
        } else {
            self.corruption.insert(tag.to_owned(), account);
        }
    }

    fn corruption_month(&self, tag: &str, date: GameDate) -> Option<CelestialMonth> {
        let opening = self.corruption(tag)?;
        self.owned_land_provinces(tag).next()?;
        let carried = self
            .corruption
            .get(tag)
            .map_or(Money::ZERO, |a| a.remainder);
        let mut sources = Vec::new();
        self.collect_account_income(tag, date, ModifierKey::YearlyCorruption, &mut sources);
        Some(CelestialMonth::calculate(date, opening, carried, sources))
    }

    /// 三本账共用期初值。先算完所有国家，再写回，以免跨国条件受遍历顺序影响。
    pub(crate) fn settle_court_accounts(&mut self, date: GameDate) {
        if self.shadow_target.is_some() {
            return;
        }
        let changes: Vec<_> = self
            .owned_land
            .keys()
            .filter_map(|tag| {
                let month = self.corruption_month(tag, date)?;
                let account = CorruptionAccount {
                    balance: month.closing,
                    remainder: month.remainder,
                };
                (self.corruption.get(tag).copied().unwrap_or_default() != account)
                    .then(|| (tag.clone(), account))
            })
            .collect();
        self.settle_monthly_celestial(date);
        for (tag, account) in changes {
            self.write_corruption(&tag, account);
        }
    }

    pub(crate) fn capture_corruption(&self) -> Option<SavedCorruption> {
        self.shadow_target.is_none().then(|| {
            SavedCorruption(
                self.countries
                    .keys()
                    .filter(|tag| tag.as_str() != REBEL_TAG)
                    .map(|tag| {
                        (
                            tag.clone(),
                            self.corruption.get(tag).copied().unwrap_or_default(),
                        )
                    })
                    .collect(),
            )
        })
    }

    pub(super) fn restore_corruption(
        &mut self,
        SavedCorruption(mut accounts): SavedCorruption,
    ) -> Result<(), SaveError> {
        if !accounts.keys().eq(self
            .countries
            .keys()
            .filter(|tag| tag.as_str() != REBEL_TAG))
            || accounts.values().any(|a| {
                !(Money::ZERO..=Money::from(100)).contains(&a.balance)
                    || a.balance.normalize().scale() > 6
                    || a.remainder.abs() >= Money::new(12, 6)
                    || (a.balance.is_zero() && a.remainder < Money::ZERO)
                    || (a.balance == Money::from(100) && a.remainder > Money::ZERO)
            })
        {
            return Err(SaveError::InvalidScript);
        }
        accounts.retain(|_, a| *a != CorruptionAccount::default());
        self.corruption = accounts.into();
        Ok(())
    }
}
