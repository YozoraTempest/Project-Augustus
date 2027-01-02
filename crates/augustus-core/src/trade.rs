// SPDX-License-Identifier: GPL-3.0-only
use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet},
};

use serde::{Deserialize, Serialize};

use crate::Money;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TradeNode {
    pub members: BTreeSet<u32>,
    pub outgoing: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TradeGraph {
    nodes: BTreeMap<String, TradeNode>,
    locations: BTreeMap<String, u32>,
    inland: BTreeSet<String>,
    membership: BTreeMap<u32, String>,
    #[serde(skip)]
    pub(crate) declaration_order: BTreeMap<String, usize>,
    pub(crate) order: Vec<String>,
    /// 节点序号和上游入口由同一份内容生成，沿用结算顺序，不参与存档。
    #[serde(skip)]
    pub(crate) position: BTreeMap<String, usize>,
    #[serde(skip)]
    pub(crate) incoming: Vec<Vec<usize>>,
}

impl TradeGraph {
    pub fn new(nodes: BTreeMap<String, TradeNode>) -> Result<Self, String> {
        let mut membership = BTreeMap::new();
        let mut indegree: BTreeMap<_, usize> = nodes.keys().map(|id| (id.clone(), 0)).collect();
        for (id, node) in &nodes {
            for &province in &node.members {
                if let Some(previous) = membership.insert(province, id.clone()) {
                    return Err(format!(
                        "trade province {province} belongs to {previous} and {id}"
                    ));
                }
            }
            for edge in &node.outgoing {
                *indegree
                    .get_mut(edge)
                    .ok_or_else(|| format!("trade edge {id} -> {edge}: missing node"))? += 1;
            }
        }
        let mut ready: BTreeSet<_> = indegree
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let mut order = Vec::new();
        while let Some(id) = ready.pop_first() {
            for edge in &nodes[&id].outgoing {
                let n = indegree.get_mut(edge).unwrap();
                *n -= 1;
                if *n == 0 {
                    ready.insert(edge.clone());
                }
            }
            order.push(id);
        }
        if order.len() != nodes.len() {
            let unresolved = indegree
                .into_iter()
                .filter(|(_, n)| *n != 0)
                .map(|(id, _)| id)
                .collect::<Vec<_>>();
            return Err(format!(
                "trade graph contains a cycle; unresolved nodes: {}",
                unresolved.join(", ")
            ));
        }
        let position: BTreeMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let mut incoming = vec![Vec::new(); order.len()];
        for (i, id) in order.iter().enumerate() {
            for target in &nodes[id].outgoing {
                incoming[position[target]].push(i);
            }
        }
        Ok(Self {
            nodes,
            locations: BTreeMap::new(),
            inland: BTreeSet::new(),
            membership,
            declaration_order: BTreeMap::new(),
            order,
            position,
            incoming,
        })
    }

    pub fn nodes(&self) -> &BTreeMap<String, TradeNode> {
        &self.nodes
    }

    pub fn province_node(&self, province: u32) -> Option<&str> {
        self.membership.get(&province).map(String::as_str)
    }

    /// 用脚本中的节点 ID 序列确定面板同分顺序。重复声明取最后一次，未声明的节点按 ID 排在末尾。
    pub fn with_declaration_order(mut self, ids: Vec<String>) -> Self {
        self.declaration_order = ids.into_iter().enumerate().map(|(i, id)| (id, i)).collect();
        self
    }

    /// 绑定脚本中各节点的代表省份。缺少声明的节点使用首个成员省。
    pub fn with_locations(mut self, locations: BTreeMap<String, u32>) -> Self {
        self.locations = locations;
        self
    }

    pub fn location(&self, node: &str) -> Option<u32> {
        self.locations
            .get(node)
            .or_else(|| self.nodes.get(node)?.members.first())
            .copied()
    }

    /// 用脚本声明的内陆节点 ID 集合更新贸易图，忽略图中不存在的 ID。
    pub fn with_inland_nodes(mut self, mut inland: BTreeSet<String>) -> Self {
        inland.retain(|id| self.nodes.contains_key(id));
        self.inland = inland;
        self
    }

    /// 按节点 ID 查询内陆属性。未知节点和未声明 `inland = yes` 的节点返回 `false`。
    pub fn is_inland(&self, node: &str) -> bool {
        self.inland.contains(node)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum MerchantAssignment {
    Collect,
    Steer { target: String },
}

/// 在途商人占用名额，到任后才参与节点结算。返程结束时释放名额。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerchantJourney {
    pub travel: crate::TimedTask,
    pub route: MerchantRoute,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "direction", rename_all = "snake_case")]
pub enum MerchantRoute {
    Posting {
        /// 首次外派从首都出发，改派从原节点出发。
        from: Option<String>,
        node: String,
        assignment: MerchantAssignment,
    },
    Returning {
        from: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TradeFlow {
    /// Effective node power before splitting collection and steering.
    pub powers: BTreeMap<String, Money>,
    /// 各国由本节点省份向每个直接上游节点传播的贸易力。
    pub propagating: BTreeMap<String, Money>,
    pub local: Money,
    pub incoming: Money,
    pub outgoing: BTreeMap<String, Money>,
    pub collected: BTreeMap<String, Money>,
    pub privateer_power: BTreeMap<String, Money>,
    pub privateer_income: BTreeMap<String, Money>,
    pub unclaimed: Money,
}

#[derive(Debug, Clone, Default)]
pub struct TradeProjection {
    pub nodes: BTreeMap<String, TradeFlow>,
    pub income: BTreeMap<String, Money>,
}

/// Power of each country at a single trade node, with the shared denominator and leader.
pub(crate) struct TradeNodePower<K> {
    power: BTreeMap<K, i128>,
    total: i128,
    leader: Option<K>,
}

impl<'a> TradeNodePower<&'a str> {
    pub(crate) fn new(power: BTreeMap<&'a str, i128>) -> Self {
        let total = power.values().sum();
        let leader = power
            .iter()
            .max_by_key(|(_, value)| *value)
            .map(|(&tag, _)| tag);
        Self {
            power,
            total,
            leader,
        }
    }

    /// Only the script query cache keeps results beyond the current world borrow.
    pub(crate) fn into_owned(self) -> TradeNodePower<String> {
        TradeNodePower {
            power: self
                .power
                .into_iter()
                .map(|(tag, value)| (tag.to_owned(), value))
                .collect(),
            total: self.total,
            leader: self.leader.map(str::to_owned),
        }
    }
}

impl<K: Ord + Borrow<str>> TradeNodePower<K> {
    pub(crate) fn for_country(&self, tag: &str) -> Option<(i64, bool)> {
        let power = self.power.get(tag).copied().unwrap_or_default();
        Some((
            i64::try_from((power * 1000).checked_div(self.total)?).ok()?,
            self.leader.as_ref().map(Borrow::<str>::borrow) == Some(tag),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TradeError {
    #[error("unknown merchant country")]
    UnknownCountry,
    #[error("unknown trade node")]
    UnknownNode,
    #[error("no trade presence in node")]
    NoPresence,
    #[error("merchant capacity reached")]
    Capacity,
    #[error("no merchant assigned to node")]
    NoMerchant,
    #[error("a merchant is already assigned to the destination node")]
    MerchantAlreadyAssigned,
    #[error("cannot assign a merchant at the automatic collection node")]
    HomeNode,
    #[error("destination is not an outgoing trade edge")]
    InvalidEdge,
    #[error("merchant arrival date exceeds the calendar")]
    DateOverflow,
}

impl TradeError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::UnknownCountry => "trade.unknown_country",
            Self::UnknownNode => "trade.unknown_node",
            Self::NoPresence => "trade.no_presence",
            Self::Capacity => "trade.capacity",
            Self::NoMerchant => "trade.no_merchant",
            Self::MerchantAlreadyAssigned => "trade.merchant_already_assigned",
            Self::HomeNode => "trade.home_node",
            Self::InvalidEdge => "trade.invalid_edge",
            Self::DateOverflow => "trade.date_overflow",
        }
    }
}
