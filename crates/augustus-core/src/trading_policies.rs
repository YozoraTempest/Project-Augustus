// SPDX-License-Identifier: GPL-3.0-only

//! Immutable content and authoritative node orders. Derived diplomacy, siege
//! and power are rebuilt, never serialized as permanent country modifiers.

use crate::{GameDate, NodeSiegeModifiers, espionage::NetworkKey, script::TriggerExpr};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug, Default, Serialize)]
pub struct TradingPolicyRules {
    pub policies: BTreeMap<String, TradingPolicyDef>,
    pub upgrades: BTreeMap<String, String>,
    pub default_policy: Option<String>,
    pub cooldown_months: u32,
    pub propagation_unit_days: u32,
    pub scores: TradingPolicyScores,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct TradingPolicyScores {
    pub profit: i64,
    pub spy: i64,
    pub relations: i64,
    pub at_war: i64,
    pub preparing: i64,
    pub propagation: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TradingPolicyDef {
    #[serde(skip)]
    pub button_gfx: Option<String>,
    pub potential: Option<TriggerExpr>,
    pub can_select: Option<TriggerExpr>,
    pub can_maintain: Option<TriggerExpr>,
    pub unique: bool,
    pub no_cooldown: bool,
    pub power_permille: i64,
    pub spy_permille: i32,
    pub relations_permille: i32,
    pub siege: NodeSiegeModifiers,
    pub propagation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TradingPolicyError {
    #[error("Unknown trading policy or node")]
    Unknown,
    #[error("No posted merchant")]
    NoMerchant,
    #[error("Trading policy is unavailable")]
    Unavailable,
    #[error("Selection conditions not met")]
    CannotSelect,
    #[error("Trading policy already in effect")]
    Unchanged,
    #[error("Trading policy occupied")]
    Occupied,
    #[error("Trading policy on cooldown until {0:?}")]
    Cooldown(GameDate),
    #[error("Invalid trading policy continuation")]
    InvalidState,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradingPolicySlot {
    pub policy: Option<String>,
    pub cooldown_until: Option<GameDate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradingPolicyQuote {
    pub node: String,
    pub policy: String,
    pub date: GameDate,
    pub previous: Option<TradingPolicySlot>,
    pub cooldown_until: Option<GameDate>,
}

/// Node -> country -> order. Cooldowns survive a recall and a default switch.
pub type TradingPolicySnapshot = BTreeMap<String, BTreeMap<String, TradingPolicySlot>>;

// 每行只含同一行动国的有向键，保留完整键供间谍表直接查找。
pub(crate) type PostingRows = BTreeMap<String, Arc<BTreeMap<NetworkKey, (i32, i32)>>>;

#[derive(Clone, Debug, Default)]
pub(crate) struct TradingPolicies {
    pub slots: PolicyOrders,
    pub pairs: PostingRows,
}

/// 只索引订单本身。所有写入口（包括国家改号与读档）先丢弃旧顺序。
#[derive(Clone, Debug, Default)]
pub(crate) struct PolicyOrders {
    orders: TradingPolicySnapshot,
    index: OnceLock<Arc<OrderIndex>>,
}

impl Deref for PolicyOrders {
    type Target = TradingPolicySnapshot;
    fn deref(&self) -> &Self::Target {
        &self.orders
    }
}

impl DerefMut for PolicyOrders {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.index.take();
        &mut self.orders
    }
}

#[derive(Debug, Default)]
pub(crate) struct OrderIndex {
    // 节点序号取自订单表键序，不依赖贸易图或国家表的行号。
    pub postings: BTreeMap<String, Vec<(usize, Option<usize>)>>,
    pub policies: Vec<String>,
    pub earliest: Vec<Option<GameDate>>,
}

impl PolicyOrders {
    pub fn by_country(&self) -> &OrderIndex {
        self.index.get_or_init(|| {
            let mut index = OrderIndex::default();
            let mut ids = BTreeMap::new();
            for (node, slots) in self.orders.values().enumerate() {
                let mut earliest: Option<GameDate> = None;
                for (tag, slot) in slots {
                    if let Some(until) = slot.cooldown_until {
                        earliest = Some(earliest.map_or(until, |old| old.min(until)));
                    }
                    let policy = slot.policy.as_deref().map(|id| {
                        *ids.entry(id).or_insert_with(|| {
                            index.policies.push(id.to_owned());
                            index.policies.len() - 1
                        })
                    });
                    index
                        .postings
                        .entry(tag.clone())
                        .or_default()
                        .push((node, policy));
                }
                index.earliest.push(earliest);
            }
            Arc::new(index)
        })
    }
}
