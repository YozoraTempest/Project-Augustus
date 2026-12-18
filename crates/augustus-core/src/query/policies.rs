// SPDX-License-Identifier: GPL-3.0-only

//! 本国国家政策查询投影：只读读取权威私有启用集合、容量、月结计划与逐动作报价。
//!
//! 输出字段与 `World::policy_capacity`、`World::policy_monthly_breakdown` 和
//! `World::quote_policy` 同源；观察焦点去掉可提交的预期快照，默认只列可见及活动项，
//! 目录缺口按稳定分类聚合，逐项诊断仅由显式 ID 过滤带出。

use super::View;
use crate::policy::{
    PolicyClass, PolicyDef, PolicyModifier, PolicySupportGap, PolicySupportGapCode,
};
use crate::{
    GameDate, MonarchPowerKind, PolicyBlock, PolicyBudget, PolicyCapacity, PolicyExpectation,
    PolicyQuote, PolicyRules, World,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 政策查询整体状态；参数缺失、坏配置或规则阻断时不伪造可用容量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyStatus {
    Active,
    Blocked,
}

/// 目录缺口的稳定分类计数；不逐条暴露未支持声明的诊断明细。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyGapCategory {
    pub code: PolicySupportGapCode,
    pub count: usize,
}

/// 政策目录汇总：有效定义、禁用声明与缺口类别计数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCatalogSummary {
    pub definitions: usize,
    pub disabled: usize,
    pub executable: usize,
    pub supported: usize,
    pub first_batch: usize,
    pub unresolved: usize,
    pub gaps: Vec<PolicyGapCategory>,
    pub parameter_gaps: Vec<PolicyGapCategory>,
    pub catalog_incomplete: bool,
}

/// 单个启停方向的只读动作视图；`quote.expected` 与 `expected` 同源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyActionView {
    pub active: bool,
    pub available: bool,
    pub can_submit: bool,
    pub block: Option<PolicyBlock>,
    pub error_code: Option<String>,
    pub expected: Option<PolicyExpectation>,
    pub quote: PolicyQuote,
}

/// 可见候选或当前活动项的展示行；不可执行声明仅在逐 ID 调试过滤时出现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyEntryView {
    pub id: String,
    pub power: Option<MonarchPowerKind>,
    pub active: bool,
    pub executable: bool,
    pub supported: bool,
    pub class: Option<PolicyClass>,
    pub started_on: Option<GameDate>,
    pub earliest_revoke_on: Option<GameDate>,
    pub modifiers: Vec<PolicyModifier>,
    pub gaps: Vec<PolicySupportGap>,
    pub missing_fields: Vec<String>,
    pub enable: PolicyActionView,
    pub disable: PolicyActionView,
}

/// 本国国家政策完整查询结果；无目标国家参数，由席位定位授权国家。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoliciesView {
    pub country: String,
    pub as_of: GameDate,
    pub revision: u64,
    pub status: PolicyStatus,
    pub block: Option<PolicyBlock>,
    /// 观察焦点为只读视图：不带 expected，命令提交一律按席位拒绝。
    pub read_only: bool,
    /// 当前席位是否具备提交本国政策动作的权限；观察焦点恒为 false。
    pub can_submit: bool,
    /// 容量与免费来源；参数缺失或坏配置时为 `None`，不伪造零容量。
    pub capacity: Option<PolicyCapacity>,
    /// 下期月结计划；规则阻断时为 `None`，不伪造零扣费。
    pub monthly: Option<PolicyBudget>,
    pub policies: Vec<PolicyEntryView>,
    pub catalog: PolicyCatalogSummary,
}

/// `country` 报告附带的轻量政策摘要；只含状态、修订号、占用与费用汇总。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoliciesSummary {
    pub country: String,
    pub status: PolicyStatus,
    pub block: Option<PolicyBlock>,
    pub revision: u64,
    pub active_count: usize,
    pub total_used: Option<u32>,
    pub total_limit: Option<u32>,
    pub monthly_due: Option<u64>,
    pub next_month_charge: Option<u64>,
    pub planned_stop_count: Option<usize>,
}

fn gap_categories<'a>(
    gaps: impl IntoIterator<Item = &'a PolicySupportGap>,
) -> Vec<PolicyGapCategory> {
    let mut counts: BTreeMap<PolicySupportGapCode, usize> = BTreeMap::new();
    for gap in gaps {
        *counts.entry(gap.code).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(code, count)| PolicyGapCategory { code, count })
        .collect()
}

fn catalog_summary(world: &World) -> PolicyCatalogSummary {
    let catalog = world.script_catalog();
    let rules: &PolicyRules = &catalog.policy_rules;
    let mut gaps: Vec<&PolicySupportGap> = Vec::new();
    let mut executable = 0usize;
    let mut supported = 0usize;
    let mut first_batch = 0usize;
    let mut unresolved = 0usize;
    for def in rules.definitions.values() {
        gaps.extend(def.support.gaps.iter());
        executable += usize::from(def.is_executable());
        supported += usize::from(def.is_supported());
        first_batch += usize::from(def.is_first_batch());
        unresolved += usize::from(def.class == PolicyClass::Unresolved);
    }
    for disabled in rules.disabled.values() {
        gaps.extend(disabled.support.gaps.iter());
    }
    PolicyCatalogSummary {
        definitions: rules.definitions.len(),
        disabled: rules.disabled.len(),
        executable,
        supported,
        first_batch,
        unresolved,
        gaps: gap_categories(gaps),
        parameter_gaps: gap_categories(catalog.policy_report.param_gaps.iter()),
        catalog_incomplete: catalog.policy_report.catalog_incomplete,
    }
}

fn policy_action(mut quote: PolicyQuote, observer: bool) -> PolicyActionView {
    let available = quote.available;
    let block = quote.block;
    if observer {
        quote.expected = None;
    }
    PolicyActionView {
        active: quote.active,
        available,
        can_submit: !observer && available,
        block,
        error_code: block.map(|block| block.error_code().to_owned()),
        expected: quote.expected.clone(),
        quote,
    }
}

fn earliest_revoke_on(
    rules: &PolicyRules,
    started_on: Option<GameDate>,
    disable_quote: &PolicyQuote,
) -> Option<GameDate> {
    let started_on = started_on?;
    let computed = rules
        .params
        .minimum_years
        .and_then(|years| years.checked_mul(12))
        .and_then(|months| started_on.checked_add_months(months));
    computed.or_else(|| {
        disable_quote
            .expected
            .as_ref()
            .and_then(|expected| expected.earliest_revoke_on)
    })
}

fn build_entry(
    world: &World,
    tag: &str,
    rules: &PolicyRules,
    id: &str,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
) -> PolicyEntryView {
    let def: Option<&PolicyDef> = rules.definitions.get(id);
    let disabled = rules.disabled.get(id);
    let active = world
        .country(tag)
        .and_then(|country| country.policies().active().get(id));
    let enable_quote = world.quote_policy(tag, id, true, date, humans);
    let disable_quote = world.quote_policy(tag, id, false, date, humans);
    let started_on = active.map(|active| active.started_on());
    let gaps = def
        .map(|def| def.support.gaps.clone())
        .or_else(|| disabled.map(|disabled| disabled.support.gaps.clone()))
        .unwrap_or_default();
    let missing_fields = disabled
        .map(|disabled| disabled.missing_fields.iter().cloned().collect())
        .unwrap_or_default();
    PolicyEntryView {
        id: id.to_owned(),
        power: def
            .map(|def| def.power)
            .or_else(|| disabled.and_then(|disabled| disabled.power)),
        active: active.is_some(),
        executable: def.is_some_and(PolicyDef::is_executable),
        supported: def.is_some_and(PolicyDef::is_supported),
        class: def.map(|def| def.class),
        started_on,
        earliest_revoke_on: earliest_revoke_on(rules, started_on, &disable_quote),
        modifiers: def.map(|def| def.modifiers.clone()).unwrap_or_default(),
        gaps,
        missing_fields,
        enable: policy_action(enable_quote, observer),
        disable: policy_action(disable_quote, observer),
    }
}

/// 构建本国国家政策视图；`policy_id` 仅用于逐 ID 调试过滤。
pub fn build_policies(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
    policy_id: Option<&str>,
) -> PoliciesView {
    let catalog_summary = catalog_summary(world);
    let rules = &world.script_catalog().policy_rules;
    let country = world.country(tag);
    let state = country
        .map(|country| country.policies().clone())
        .unwrap_or_default();
    let playable = country.is_some() && world.is_playable_country(tag);

    let mut status = PolicyStatus::Active;
    let mut block = None;
    let capacity = match world.policy_capacity(tag) {
        Ok(capacity) => Some(capacity),
        Err(error) => {
            status = PolicyStatus::Blocked;
            block = Some(error);
            None
        }
    };
    let monthly = match world.policy_monthly_breakdown(tag, date) {
        Ok(budget) => Some(budget),
        Err(error) => {
            if block.is_none() {
                status = PolicyStatus::Blocked;
                block = Some(error);
            }
            None
        }
    };

    let mut ids: BTreeSet<String> = BTreeSet::new();
    if let Some(filter) = policy_id {
        ids.insert(filter.to_owned());
    } else if playable {
        let facts = world.policy_gate_facts(tag);
        for (id, def) in &rules.definitions {
            let active = state.active().contains_key(id);
            let visible = def.is_executable()
                && def.evaluate_potential(&facts) != crate::script::TriBool::False;
            if active || visible {
                ids.insert(id.clone());
            }
        }
        ids.extend(state.active().keys().cloned());
    }

    let policies = ids
        .iter()
        .map(|id| build_entry(world, tag, rules, id, date, humans, observer))
        .collect();

    PoliciesView {
        country: tag.to_owned(),
        as_of: date,
        revision: state.revision(),
        status,
        block,
        read_only: observer,
        can_submit: !observer,
        capacity,
        monthly,
        policies,
        catalog: catalog_summary,
    }
}

/// 构建 `country` 报告附带的轻量政策摘要；缺失或阻断项保持 `None`。
pub(crate) fn build_policies_summary(world: &World, tag: &str, date: GameDate) -> PoliciesSummary {
    let state = world
        .country(tag)
        .map(|country| country.policies().clone())
        .unwrap_or_default();
    let mut status = PolicyStatus::Active;
    let mut block = None;
    let capacity = match world.policy_capacity(tag) {
        Ok(capacity) => Some(capacity),
        Err(error) => {
            status = PolicyStatus::Blocked;
            block = Some(error);
            None
        }
    };
    let monthly = match world.policy_monthly_breakdown(tag, date) {
        Ok(budget) => Some(budget),
        Err(error) => {
            if block.is_none() {
                status = PolicyStatus::Blocked;
                block = Some(error);
            }
            None
        }
    };
    PoliciesSummary {
        country: tag.to_owned(),
        status,
        block,
        revision: state.revision(),
        active_count: state.active().len(),
        total_used: capacity.as_ref().map(|capacity| capacity.total_used),
        total_limit: capacity.as_ref().map(|capacity| capacity.total_limit),
        monthly_due: capacity.as_ref().map(PolicyCapacity::monthly_due_total),
        next_month_charge: monthly.as_ref().map(|budget| budget.charge_total),
        planned_stop_count: monthly.as_ref().map(|budget| budget.planned_stops.len()),
    }
}

impl View<'_> {
    pub(super) fn policies(&self, tag: &str) -> PoliciesView {
        let humans = [tag];
        build_policies(
            self.world,
            tag,
            self.date,
            Some(&humans),
            self.viewer.observer(),
            None,
        )
    }
}
