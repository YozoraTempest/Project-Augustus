// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 已加载的好感声明，按脚本 ID 查询；未声明的字段保留为 `None`。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OpinionRules(BTreeMap<String, OpinionRule>);

/// 固定和事件好感共用的声明。好感与每年衰减量以千分之一点计，有效期以月计。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpinionRule {
    pub value_milli: Option<i32>,
    pub yearly_decay_milli: Option<i32>,
    pub min_milli: Option<i32>,
    pub max_milli: Option<i32>,
    pub duration_months: Option<u32>,
}

impl OpinionRules {
    /// 返回指定脚本 ID 的声明，未定义时返回 `None`。
    pub fn get(&self, id: &str) -> Option<&OpinionRule> {
        self.0.get(id)
    }

    /// 添加一个声明；同 ID 的后置内容层替换整条声明。
    pub fn insert(&mut self, id: String, rule: OpinionRule) {
        self.0.insert(id, rule);
    }
}
