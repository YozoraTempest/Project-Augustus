// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::tradition::{Branch, MICRO_PER_POINT, SavedTraditions, TraditionSource, TraditionState};
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, REBEL_TAG,
};

// 传统静态段给出满值贡献。保持各消费者自己的单位和截断位置。
fn at_tradition(maximum: i64, balance_micro: i64) -> i64 {
    (i128::from(balance_micro) * i128::from(maximum) / i128::from(100 * MICRO_PER_POINT)) as i64
}

impl TraditionState {
    pub(super) fn power_basis(self, id: &str, settlement: Option<GameDate>) -> Option<i64> {
        let account = match id {
            "army_tradition" => self.army,
            "navy_tradition" => self.navy,
            _ => return None,
        };
        // 当天预览读实时余额，只有月结使用同日衰减前的期初值。
        Some(
            account
                .last_month
                .filter(|month| Some(month.on) == settlement)
                .map_or(account.balance_micro, |month| month.opening_micro),
        )
    }
}

pub(super) fn tradition_monthly_power(amount: i64, balance_micro: i64) -> i64 {
    let unit = super::mechanics::POWER_MICRO_PER_MILLI;
    at_tradition(amount, balance_micro) / unit * unit
}

impl World {
    /// 仅权威世界持有完整账本。无历史的国家从零开始。
    pub fn traditions(&self, tag: &str) -> Option<TraditionState> {
        if self.shadow_target.is_some() || tag == REBEL_TAG {
            return None;
        }
        self.country(tag)?;
        Some(self.traditions.get(tag).copied().unwrap_or_default())
    }

    pub fn capture_traditions(&self) -> Option<SavedTraditions> {
        self.shadow_target.is_none().then(|| {
            SavedTraditions(
                self.country_tags()
                    .filter_map(|tag| Some((tag.clone(), self.traditions(tag)?)))
                    .collect(),
            )
        })
    }

    /// 在恢复国家和生效规则之后、恢复军队之前调用。旧档不推演历史。
    pub fn restore_traditions(
        &mut self,
        saved: Option<SavedTraditions>,
        date: GameDate,
    ) -> Result<(), String> {
        let Some(SavedTraditions(accounts)) = saved else {
            self.traditions = Default::default();
            return Ok(());
        };
        if !accounts
            .keys()
            .eq(self.country_tags().filter(|tag| tag.as_str() != REBEL_TAG))
        {
            return Err("game.traditions: invalid country roster".into());
        }
        for (tag, state) in &accounts {
            for (name, account) in [("army", state.army), ("navy", state.navy)] {
                if !account.valid(date) {
                    return Err(format!("game.traditions.{tag}.{name}: invalid account"));
                }
            }
        }
        self.traditions = accounts.into();
        Ok(())
    }

    pub(crate) fn settle_traditions(&mut self, date: GameDate) {
        if self.shadow_target.is_some() || date.day() != 1 {
            return;
        }
        self.retire_admirals(date);
        let updates: Vec<_> = self
            .landed_country_tags()
            .filter_map(|tag| {
                let mut state = self.traditions(tag)?;
                let income = |key| {
                    let points = self.country_flat(tag, key);
                    i64::try_from((points * Money::from(MICRO_PER_POINT)).trunc()).unwrap_or(
                        if points.is_sign_negative() {
                            i64::MIN
                        } else {
                            i64::MAX
                        },
                    )
                };
                state.army.settle(
                    date,
                    income(ModifierKey::ArmyTradition),
                    self.country_rate(tag, ModifierKey::ArmyTraditionDecay),
                );
                state.navy.settle(
                    date,
                    income(ModifierKey::NavyTradition),
                    self.country_rate(tag, ModifierKey::NavyTraditionDecay),
                );
                Some((tag.clone(), state))
            })
            .collect();
        for (tag, state) in updates {
            self.set_traditions(&tag, state);
        }
    }

    /// 脚本、战果与攻陷均即时记账，不改写已经结算的年度来源。
    pub fn change_tradition(
        &mut self,
        tag: &str,
        branch: Branch,
        amount_micro: i64,
        source: TraditionSource,
        date: GameDate,
    ) -> Option<i64> {
        let mut state = self.traditions(tag)?;
        let account = match branch {
            Branch::Army => &mut state.army,
            Branch::Navy => &mut state.navy,
        };
        let applied = account.change(date, source, amount_micro);
        self.set_traditions(tag, state);
        Some(applied)
    }

    fn set_traditions(&mut self, tag: &str, state: TraditionState) {
        let old = self.traditions.get(tag).copied().unwrap_or_default();
        if old == state {
            return;
        }
        self.traditions.insert(tag.to_owned(), state);
        let mut dirty = D::MILITARY;
        if old.army.balance_micro != state.army.balance_micro {
            dirty = dirty | D::MANPOWER | D::MODIFIERS | D::ESTATES | D::GOVERNMENT_MECHANICS;
            let morale = |s: &TraditionState| {
                self.tradition_rate(
                    "army_tradition",
                    ModifierKey::LandMoraleModifier,
                    s.army.balance_micro,
                )
            };
            if morale(&state) < morale(&old) {
                self.clamp_country_army_morale(tag);
            }
        }
        if old.navy.balance_micro != state.navy.balance_micro {
            dirty = dirty
                | D::MODIFIERS
                | D::TRADE
                | D::BLOCKADES
                | D::ESTATES
                | D::GOVERNMENT_MECHANICS;
        }
        self.change_log.country(dirty, tag);
    }

    fn tradition_rate(&self, id: &str, key: ModifierKey, balance_micro: i64) -> i64 {
        if balance_micro == 0
            || !self.script_catalog.tradition_modifiers.contains(id)
            || self.script_catalog.ambiguous_modifiers.contains(id)
        {
            return 0;
        }
        let Some(ModifierValue::Permille(maximum)) = self
            .script_catalog
            .modifiers
            .get(id)
            .and_then(|def| def.values.get(&key))
        else {
            return 0;
        };
        at_tradition(*maximum, balance_micro)
    }

    // 静态段给出传统满值时的加成；年度收入键不经过缩放。
    pub(super) fn collect_tradition_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        use ModifierKey::*;
        let (id, balance_micro) = match key {
            NoblesLoyaltyModifier
            | MarathaLoyaltyModifier
            | RajputLoyaltyModifier
            | JanissariesLoyaltyModifier
            | QizilbashLoyaltyModifier
            | GhulamsLoyaltyModifier
            | LandMoraleModifier
            | ManpowerRecoverySpeed
            | RecoverArmyMoraleSpeed
            | SiegeAbility => {
                let Some(state) = self.traditions(tag) else {
                    return;
                };
                ("army_tradition", state.army.balance_micro)
            }
            BurghersLoyaltyModifier
            | VaisyasLoyaltyModifier
            | RecoverNavyMoraleSpeed
            | BlockadeEfficiency
            | NavalMoraleModifier
            | TradeSteering
            | PrivateerEfficiency
            | SailorsRecoverySpeed => {
                let Some(state) = self.traditions(tag) else {
                    return;
                };
                ("navy_tradition", state.navy.balance_micro)
            }
            _ => return,
        };
        let rate = self.tradition_rate(id, key, balance_micro);
        if rate != 0 {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Tradition {
                    id: id.into(),
                    balance_micro,
                },
                value: ModifierValue::Permille(rate),
            });
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/tradition.rs"]
mod tests;
