// SPDX-License-Identifier: GPL-3.0-only

//! 政府机制的私有国家状态与共享结构校验。
//!
//! 本模块在状态层固定稀疏台账、定点单位与不变量；月结、资源写入、报价和
//! 交互事务由后续实现接入同一结构校验，存档与网络补丁共用这里的规则。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::government::{GovernmentMechanicDef, GovernmentRules, MechanicPower};
use crate::{Country, GameDate, POWER_MICRO_PER_POINT, POWER_MILLI_PER_POINT, World};

/// 每毫点资源对应的微点数（1 毫点 = 1000 微点）。
pub const POWER_MICRO_PER_MILLI: i64 = POWER_MICRO_PER_POINT / POWER_MILLI_PER_POINT;
/// 余数绝对值上界（不含）：余数表示不足 1 毫点的微点尾数。
pub const POWER_REMAINDER_LIMIT: i64 = POWER_MICRO_PER_MILLI;

/// 单个政府资源的余额、微点余数与冻结标志。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerBalance {
    /// 千分点余额（1 点 = 1000 毫点）。
    pub value_milli: i64,
    /// 不足 1 毫点的微点尾数，绝对值必须小于 1000。
    pub remainder_micro: i16,
    /// 冻结时禁止写入且月增不落地。
    pub frozen: bool,
}

impl PowerBalance {
    pub const fn new(value_milli: i64, remainder_micro: i16, frozen: bool) -> Self {
        Self {
            value_milli,
            remainder_micro,
            frozen,
        }
    }

    /// 精确真值（微点）；乘法溢出时返回 `None`。
    pub fn truth_micro(self) -> Option<i64> {
        self.value_milli
            .checked_mul(POWER_MICRO_PER_MILLI)?
            .checked_add(i64::from(self.remainder_micro))
    }

    /// 是否与声明初值三元组相同（此类行不得写入稀疏台账）。
    pub fn is_declared_default(self, power: &MechanicPower) -> bool {
        self.value_milli == power.effective_default() && self.remainder_micro == 0 && !self.frozen
    }
}

/// 国家私有的政府机制台账。仅保存偏离声明初值的值、非零余数、冻结项和期限。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GovernmentMechanicState {
    pub powers: BTreeMap<String, BTreeMap<String, PowerBalance>>,
    pub cooldowns: BTreeMap<String, GameDate>,
    pub interaction_serial: u64,
}

impl GovernmentMechanicState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 迁移产生的空行必须同时满足空表与零序号。
    pub fn is_empty(&self) -> bool {
        self.powers.is_empty() && self.cooldowns.is_empty() && self.interaction_serial == 0
    }

    /// 只读查询某个资源的稀疏余额行；缺行由调用方按声明初值解释。
    pub fn power(&self, mechanic_id: &str, power_id: &str) -> Option<&PowerBalance> {
        self.powers.get(mechanic_id)?.get(power_id)
    }

    /// 只读查询某个冷却键的可用日期。
    pub fn cooldown(&self, token: &str) -> Option<GameDate> {
        self.cooldowns.get(token).copied()
    }
}

struct UniqueMap<T>(BTreeMap<String, T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for UniqueMap<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueMapVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for UniqueMapVisitor<T> {
            type Value = UniqueMap<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map with unique string keys")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = BTreeMap::new();
                while let Some(key) = access.next_key::<String>()? {
                    let value = access.next_value::<T>()?;
                    if map.insert(key.clone(), value).is_some() {
                        return Err(de::Error::custom(format!("duplicate map key `{key}`")));
                    }
                }
                Ok(UniqueMap(map))
            }
        }

        deserializer.deserialize_map(UniqueMapVisitor(std::marker::PhantomData))
    }
}

impl<'de> Deserialize<'de> for GovernmentMechanicState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StateVisitor;

        impl<'de> Visitor<'de> for StateVisitor {
            type Value = GovernmentMechanicState;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a government mechanic state map")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut powers: Option<BTreeMap<String, BTreeMap<String, PowerBalance>>> = None;
                let mut cooldowns: Option<BTreeMap<String, GameDate>> = None;
                let mut interaction_serial: Option<u64> = None;
                while let Some(key) = access.next_key::<String>()? {
                    match key.as_str() {
                        "powers" => {
                            if powers.is_some() {
                                return Err(de::Error::duplicate_field("powers"));
                            }
                            let UniqueMap(groups) =
                                access.next_value::<UniqueMap<UniqueMap<PowerBalance>>>()?;
                            powers = Some(
                                groups
                                    .into_iter()
                                    .map(|(mechanic, UniqueMap(powers))| (mechanic, powers))
                                    .collect(),
                            );
                        }
                        "cooldowns" => {
                            if cooldowns.is_some() {
                                return Err(de::Error::duplicate_field("cooldowns"));
                            }
                            let UniqueMap(rows) = access.next_value::<UniqueMap<GameDate>>()?;
                            cooldowns = Some(rows);
                        }
                        "interaction_serial" => {
                            if interaction_serial.is_some() {
                                return Err(de::Error::duplicate_field("interaction_serial"));
                            }
                            interaction_serial = Some(access.next_value::<u64>()?);
                        }
                        other => {
                            return Err(de::Error::unknown_field(
                                other,
                                &["powers", "cooldowns", "interaction_serial"],
                            ));
                        }
                    }
                }
                Ok(GovernmentMechanicState {
                    powers: powers.ok_or_else(|| de::Error::missing_field("powers"))?,
                    cooldowns: cooldowns.ok_or_else(|| de::Error::missing_field("cooldowns"))?,
                    interaction_serial: interaction_serial
                        .ok_or_else(|| de::Error::missing_field("interaction_serial"))?,
                })
            }
        }

        deserializer.deserialize_struct(
            "GovernmentMechanicState",
            &["powers", "cooldowns", "interaction_serial"],
            StateVisitor,
        )
    }
}

/// 政府机制私有台账的结构校验失败原因。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MechanicStateError {
    #[error("government mechanic state references unknown mechanic `{0}`")]
    UnknownMechanic(String),
    #[error("government mechanic `{mechanic}` references unknown power `{power}`")]
    UnknownPower { mechanic: String, power: String },
    #[error("government mechanic `{mechanic}` references ambiguous power `{power}`")]
    AmbiguousPower { mechanic: String, power: String },
    #[error("government mechanic `{0}` has an empty power table")]
    EmptyPowerTable(String),
    #[error("government mechanic `{mechanic}` power `{power}` is out of declared bounds")]
    OutOfRange { mechanic: String, power: String },
    #[error("government mechanic `{mechanic}` power `{power}` has a non-canonical remainder")]
    InvalidRemainder { mechanic: String, power: String },
    #[error("government mechanic `{mechanic}` power `{power}` stores a redundant default row")]
    RedundantDefaultRow { mechanic: String, power: String },
    #[error("cooldown token `{0}` is not declared by any interaction")]
    UnknownCooldownToken(String),
    #[error("cooldown token `{0}` has no positive-year declaration")]
    CooldownWithoutPositiveSource(String),
    #[error("cooldown token `{0}` has an expired or unreachable ready date")]
    InvalidCooldownDate(String),
}

/// 校验政府机制私有台账的结构与不变量。
///
/// 校验只读取声明与状态，不评估 `available`、授予或触发条件；失去资格后保留的
/// 休眠行在定义仍然有效时合法。`date` 是当前已提交日界，冷却必须严格晚于该日，
/// 且不得晚于该 token 最大有效声明年限推得的日期。
pub fn validate_mechanic_state(
    rules: &GovernmentRules,
    state: &GovernmentMechanicState,
    date: GameDate,
) -> Result<(), MechanicStateError> {
    for (mechanic_id, powers) in &state.powers {
        if powers.is_empty() {
            return Err(MechanicStateError::EmptyPowerTable(mechanic_id.clone()));
        }
        let Some(def) = rules.mechanic(mechanic_id) else {
            return Err(MechanicStateError::UnknownMechanic(mechanic_id.clone()));
        };
        for (power_id, balance) in powers {
            validate_power_balance(mechanic_id, power_id, def, *balance)?;
        }
    }
    if state.cooldowns.is_empty() {
        return Ok(());
    }
    let mut declared: BTreeSet<&str> = BTreeSet::new();
    let mut max_years: BTreeMap<&str, u32> = BTreeMap::new();
    for mechanic in rules.mechanics.values() {
        for interaction in &mechanic.interactions {
            let token = interaction
                .cooldown_token
                .as_deref()
                .unwrap_or(interaction.id.as_str());
            declared.insert(token);
            if let Some(years) = interaction.cooldown_years.filter(|&years| years > 0) {
                max_years
                    .entry(token)
                    .and_modify(|current| *current = (*current).max(years))
                    .or_insert(years);
            }
        }
    }
    for (token, ready_on) in &state.cooldowns {
        if !declared.contains(token.as_str()) {
            return Err(MechanicStateError::UnknownCooldownToken(token.clone()));
        }
        let Some(&years) = max_years.get(token.as_str()) else {
            return Err(MechanicStateError::CooldownWithoutPositiveSource(
                token.clone(),
            ));
        };
        let months = years
            .checked_mul(12)
            .ok_or_else(|| MechanicStateError::InvalidCooldownDate(token.clone()))?;
        let Some(latest) = date.checked_add_months(months) else {
            // 日历末端溢出时只允许到日历最后一天。
            let latest = GameDate::new(i16::MAX, 12, 31).expect("valid calendar end");
            if *ready_on <= date || *ready_on > latest {
                return Err(MechanicStateError::InvalidCooldownDate(token.clone()));
            }
            continue;
        };
        if *ready_on <= date || *ready_on > latest {
            return Err(MechanicStateError::InvalidCooldownDate(token.clone()));
        }
    }
    Ok(())
}

fn validate_power_balance(
    mechanic_id: &str,
    power_id: &str,
    def: &GovernmentMechanicDef,
    balance: PowerBalance,
) -> Result<(), MechanicStateError> {
    let Some(power) = def.power(power_id) else {
        return Err(if def.is_ambiguous_power(power_id) {
            MechanicStateError::AmbiguousPower {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }
        } else {
            MechanicStateError::UnknownPower {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }
        });
    };
    let remainder = i64::from(balance.remainder_micro);
    let limit = POWER_REMAINDER_LIMIT - 1;
    let invalid_remainder = || MechanicStateError::InvalidRemainder {
        mechanic: mechanic_id.to_owned(),
        power: power_id.to_owned(),
    };
    if !(-limit..=limit).contains(&remainder) {
        return Err(invalid_remainder());
    }
    // 非零商与余数不得异号；零商允许正负余数。
    if balance.value_milli != 0 && remainder != 0 && (balance.value_milli < 0) != (remainder < 0) {
        return Err(invalid_remainder());
    }
    let min = power.effective_min();
    let max = power.max;
    let out_of_range = || MechanicStateError::OutOfRange {
        mechanic: mechanic_id.to_owned(),
        power: power_id.to_owned(),
    };
    if min > max {
        return Err(out_of_range());
    }
    let min_truth = min
        .checked_mul(POWER_MICRO_PER_MILLI)
        .ok_or_else(out_of_range)?;
    let max_truth = max
        .checked_mul(POWER_MICRO_PER_MILLI)
        .ok_or_else(out_of_range)?;
    let truth = balance.truth_micro().ok_or_else(out_of_range)?;
    if truth < min_truth || truth > max_truth {
        return Err(out_of_range());
    }
    if balance.is_declared_default(power) {
        return Err(MechanicStateError::RedundantDefaultRow {
            mechanic: mechanic_id.to_owned(),
            power: power_id.to_owned(),
        });
    }
    Ok(())
}

impl World {
    /// 只读查看某国的政府机制私有台账。
    pub fn government_mechanics(&self, tag: &str) -> Option<&GovernmentMechanicState> {
        self.country(tag).map(Country::government_mechanics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_rejects_missing_and_duplicate_keys() {
        let valid = r#"{"powers":{},"cooldowns":{},"interaction_serial":0}"#;
        let state: GovernmentMechanicState = serde_json::from_str(valid).unwrap();
        assert!(state.is_empty());

        for bad in [
            r#"{"powers":{},"cooldowns":{}}"#,
            r#"{"powers":{},"interaction_serial":0}"#,
            r#"{"cooldowns":{},"interaction_serial":0}"#,
            r#"{"powers":{},"powers":{},"cooldowns":{},"interaction_serial":0}"#,
            r#"{"powers":{},"cooldowns":{},"cooldowns":{},"interaction_serial":0}"#,
            r#"{"powers":{},"cooldowns":{},"interaction_serial":0,"interaction_serial":1}"#,
            r#"{"powers":{},"cooldowns":{},"interaction_serial":0,"extra":1}"#,
        ] {
            assert!(
                serde_json::from_str::<GovernmentMechanicState>(bad).is_err(),
                "{bad}"
            );
        }
        let duplicates = [
            r#"{"powers":{"m":{"p":{"value_milli":1,"remainder_micro":0,"frozen":false},"p":{"value_milli":2,"remainder_micro":0,"frozen":false}}},"cooldowns":{},"interaction_serial":0}"#,
            r#"{"powers":{"m":{"p":{"value_milli":1,"remainder_micro":0,"frozen":false}},"m":{"p":{"value_milli":2,"remainder_micro":0,"frozen":false}}},"cooldowns":{},"interaction_serial":0}"#,
            r#"{"powers":{},"cooldowns":{"t":"1445.1.1","t":"1446.1.1"},"interaction_serial":0}"#,
        ];
        for bad in duplicates {
            assert!(
                serde_json::from_str::<GovernmentMechanicState>(bad).is_err(),
                "{bad}"
            );
        }
        for bad in [
            r#"{"value_milli":1,"remainder_micro":0}"#,
            r#"{"value_milli":1,"remainder_micro":0,"frozen":false,"frozen":true}"#,
            r#"{"value_milli":1,"remainder_micro":0,"frozen":false,"extra":1}"#,
        ] {
            assert!(serde_json::from_str::<PowerBalance>(bad).is_err(), "{bad}");
        }
    }
}
