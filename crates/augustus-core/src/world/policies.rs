// SPDX-License-Identifier: GPL-3.0-only

//! 国家政策的私有状态校验、容量/费用/报价数学、启停事务、月结续费与清理事件。

use super::World;
use crate::events::emit;
use crate::policy::{
    POLICY_SLOT_MODIFIER_KEYS, PolicyParamField, PolicyParamState, PolicyParams,
    PolicySlotSourceRef,
};
use crate::script::TriBool;
use crate::{
    ActivePolicy, DirtyDomains as D, EventKind, EventSink, GameDate, ModifierAccumulator,
    ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue, MonarchPowerKind,
    Money, PolicyBlock, PolicyDef, PolicyModifierState, PolicyState,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const POLICY_KINDS: [MonarchPowerKind; 3] = [
    MonarchPowerKind::Adm,
    MonarchPowerKind::Dip,
    MonarchPowerKind::Mil,
];

fn kind_index(kind: MonarchPowerKind) -> usize {
    match kind {
        MonarchPowerKind::Adm => 0,
        MonarchPowerKind::Dip => 1,
        MonarchPowerKind::Mil => 2,
    }
}

fn possible_kind_key(kind: MonarchPowerKind) -> ModifierKey {
    match kind {
        MonarchPowerKind::Adm => ModifierKey::PossibleAdmPolicy,
        MonarchPowerKind::Dip => ModifierKey::PossibleDipPolicy,
        MonarchPowerKind::Mil => ModifierKey::PossibleMilPolicy,
    }
}

fn free_kind_key(kind: MonarchPowerKind) -> ModifierKey {
    match kind {
        MonarchPowerKind::Adm => ModifierKey::FreeAdmPolicy,
        MonarchPowerKind::Dip => ModifierKey::FreeDipPolicy,
        MonarchPowerKind::Mil => ModifierKey::FreeMilPolicy,
    }
}

/// 免费基础值最终采用的声明字段，同时保留另一字段的原始值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyFreeBaseSource {
    BaseFree,
    AlternativeFree,
}

impl PolicyFreeBaseSource {
    pub const fn define_key(self) -> &'static str {
        match self {
            Self::BaseFree => "BASE_FREE_POLICIES",
            Self::AlternativeFree => "FREE_POLICIES_PER_CATEGORY",
        }
    }
}

/// 一条槽位来源修正的原始证据：来源、键、值与整格换算值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyModifierEvidence {
    pub key: ModifierKey,
    pub source: ModifierSource,
    pub value: ModifierValue,
    pub amount: i64,
}

/// 单系政策的容量、免费格与月费。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyKindCapacity {
    pub kind: MonarchPowerKind,
    pub base_possible: u32,
    pub possible_all: i64,
    pub possible_kind: i64,
    pub limit: u32,
    pub base_free: u32,
    pub free_all: i64,
    pub free_kind: i64,
    pub free: u32,
    pub used: u32,
    pub free_used: u32,
    pub paid_used: u32,
    pub monthly_cost: u32,
    pub monthly_due: u64,
}

/// 一国政策容量的完整只读结果；同时携带参数与来源证据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCapacity {
    pub country: String,
    pub revision: u64,
    pub base_possible: u32,
    pub base_free: u32,
    pub free_base_source: PolicyFreeBaseSource,
    pub alternative_free: Option<u32>,
    pub total_limit: u32,
    pub monthly_cost: u32,
    pub minimum_years: u32,
    pub total_used: u32,
    pub kinds: [PolicyKindCapacity; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<PolicyModifierEvidence>,
}

impl PolicyCapacity {
    pub fn kind(&self, kind: MonarchPowerKind) -> &PolicyKindCapacity {
        &self.kinds[kind_index(kind)]
    }

    pub fn monthly_due_total(&self) -> u64 {
        self.kinds
            .iter()
            .fold(0u64, |sum, kind| sum.saturating_add(kind.monthly_due))
    }
}

fn checked_monthly_due_total(capacity: &PolicyCapacity) -> Option<u64> {
    capacity
        .kinds
        .iter()
        .try_fold(0u64, |sum, kind| sum.checked_add(kind.monthly_due))
}

/// 一次政策启停报价的预期快照；与后续命令和重报价校验共用同一份数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct PolicyExpectation {
    pub policy_id: String,
    pub active: bool,
    pub date: GameDate,
    pub revision: u64,
    pub power: MonarchPowerKind,
    pub previous_started_on: Option<GameDate>,
    pub limit: u32,
    pub free: u32,
    pub used: u32,
    pub total_limit: u32,
    pub total_used: u32,
    pub balance_before: u32,
    pub charge_now: u64,
    pub monthly_after: u64,
    pub earliest_revoke_on: Option<GameDate>,
}

/// 一次政策启停的纯只读报价。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyQuote {
    pub country: String,
    pub policy_id: String,
    pub active: bool,
    pub date: GameDate,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<MonarchPowerKind>,
    pub currently_active: bool,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<PolicyBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<PolicyCapacity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<PolicyExpectation>,
}

/// 政策停止的稳定原因，与 PolicyChanged 事件原因码一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyChangeReason {
    Manual,
    Insufficient,
    Ineligible,
    CapacityLost,
    Removed,
}

impl PolicyChangeReason {
    /// 稳定事件原因编号。
    pub const fn code(self) -> u8 {
        match self {
            Self::Manual => 1,
            Self::Insufficient => 2,
            Self::Ineligible => 3,
            Self::CapacityLost => 4,
            Self::Removed => 5,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Insufficient => "insufficient",
            Self::Ineligible => "ineligible",
            Self::CapacityLost => "capacity_lost",
            Self::Removed => "removed",
        }
    }
}

/// 月结计划中的单项政策行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyBudgetItem {
    pub policy_id: String,
    pub power: MonarchPowerKind,
    pub started_on: GameDate,
    pub free: bool,
    pub eligible: bool,
    pub kept: bool,
    pub monthly_cost: u32,
    pub charged: u64,
}

/// 一项计划停止的政策与原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPlannedStop {
    pub policy_id: String,
    pub power: MonarchPowerKind,
    pub started_on: GameDate,
    pub reason: PolicyChangeReason,
}

impl PartialOrd for PolicyPlannedStop {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PolicyPlannedStop {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (
            self.started_on,
            self.power.id(),
            self.policy_id.as_str(),
            self.reason,
        )
            .cmp(&(
                other.started_on,
                other.power.id(),
                other.policy_id.as_str(),
                other.reason,
            ))
    }
}

/// 单系政策的月结预算预览。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyKindBudget {
    pub kind: MonarchPowerKind,
    pub items: Vec<PolicyBudgetItem>,
    pub free_count: u32,
    pub paid_count: u32,
    pub raw_monthly_cost: u64,
    pub affordable_paid: u32,
    pub charge: u64,
    pub balance_before: u32,
    pub balance_after: u32,
    pub stops: Vec<PolicyPlannedStop>,
}

/// 月费拆分与余额预览；原始应付与能付金额分列，不写世界。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyBudget {
    pub country: String,
    pub date: GameDate,
    pub revision: u64,
    pub capacity: PolicyCapacity,
    pub kinds: [PolicyKindBudget; 3],
    pub raw_monthly_total: u64,
    pub charge_total: u64,
    pub planned_stops: Vec<PolicyPlannedStop>,
}

impl PolicyBudget {
    pub fn kind(&self, kind: MonarchPowerKind) -> &PolicyKindBudget {
        &self.kinds[kind_index(kind)]
    }
}

/// 一次政策结算的候选结果：保留项、停止项、扣费与余额预览，实际写入由事务提交。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySettlement {
    pub country: String,
    pub date: GameDate,
    pub revision: u64,
    pub budget: PolicyBudget,
    pub kept_active: BTreeMap<String, ActivePolicy>,
    pub stops: Vec<PolicyPlannedStop>,
    pub state_write_required: bool,
}

struct ResolvedPolicyParams {
    possible_per_kind: u32,
    free_per_kind: u32,
    free_source: PolicyFreeBaseSource,
    alternative_free: Option<u32>,
    total_limit: u32,
    monthly_cost: u32,
    minimum_years: u32,
}

fn money_to_i64_exact(amount: Money) -> Option<i64> {
    if amount != amount.trunc() {
        return None;
    }
    let mantissa = amount.mantissa();
    let scale = amount.scale();
    let factor = 10i128.checked_pow(scale)?;
    if mantissa % factor != 0 {
        return None;
    }
    i64::try_from(mantissa / factor).ok()
}

fn is_supported_policy(def: &PolicyDef) -> bool {
    def.is_executable()
}

/// 政策修正影响的实际变化域。
fn policy_modifier_domains(key: ModifierKey) -> D {
    match key {
        ModifierKey::AdvisorCost | ModifierKey::AdvisorPool => D::TREASURY | D::MODIFIERS,
        ModifierKey::YearlyCorruption => D::CELESTIAL | D::SCRIPT,
        ModifierKey::GlobalTaxModifier | ModifierKey::GlobalAutonomy => {
            D::TREASURY | D::PROVINCE_ECO
        }
        ModifierKey::ProductionEfficiency
        | ModifierKey::TradeEfficiency
        | ModifierKey::GoodsProducedModifier => D::TREASURY | D::PROVINCE_ECO | D::TRADE,
        ModifierKey::ArtilleryPower | ModifierKey::InfantryPower | ModifierKey::Discipline => {
            D::MILITARY
        }
        ModifierKey::ChurchLoyaltyModifier | ModifierKey::NoblesLoyaltyModifier => D::ESTATES,
        ModifierKey::SpyOffence | ModifierKey::GlobalSpyDefence => D::DIPLOMACY,
        ModifierKey::HeirChance => D::COURT,
        ModifierKey::Missionaries
        | ModifierKey::ChurchPowerModifier
        | ModifierKey::ReligiousUnity => D::FAITH,
        ModifierKey::LocalProsperityGrowth
        | ModifierKey::LocalMonthlyDevastation
        | ModifierKey::DevelopmentCostInPrimaryCulture => D::PROVINCE_ECO,
        _ => D::MILITARY | D::TREASURY,
    }
}

impl World {
    fn policy_param_state(&self, field: PolicyParamField) -> Option<PolicyParamState> {
        self.script_catalog
            .policy_report
            .params
            .iter()
            .find(|record| record.field == field)
            .map(|record| record.state)
    }

    fn missing_or_invalid_param(&self, field: PolicyParamField) -> PolicyBlock {
        match self.policy_param_state(field) {
            Some(PolicyParamState::Invalid) => PolicyBlock::InvalidParameter,
            _ => PolicyBlock::MissingParameter,
        }
    }

    fn resolve_policy_params(&self) -> Result<ResolvedPolicyParams, PolicyBlock> {
        let params: &PolicyParams = &self.script_catalog.policy_rules.params;
        let possible_per_kind = params
            .possible_per_kind
            .ok_or_else(|| self.missing_or_invalid_param(PolicyParamField::PossiblePerKind))?;
        let total_limit = params
            .total_limit
            .ok_or_else(|| self.missing_or_invalid_param(PolicyParamField::TotalLimit))?;
        let monthly_cost = params
            .monthly_cost
            .ok_or_else(|| self.missing_or_invalid_param(PolicyParamField::MonthlyCost))?;
        let minimum_years = params
            .minimum_years
            .ok_or_else(|| self.missing_or_invalid_param(PolicyParamField::MinimumYears))?;
        let (free_per_kind, free_source) = match (params.free_per_kind, params.alternative_free) {
            (Some(value), _) => (value, PolicyFreeBaseSource::BaseFree),
            (None, Some(value)) => (value, PolicyFreeBaseSource::AlternativeFree),
            (None, None) => {
                return Err(
                    if self.policy_param_state(PolicyParamField::FreePerKind)
                        == Some(PolicyParamState::Invalid)
                        || self.policy_param_state(PolicyParamField::AlternativeFree)
                            == Some(PolicyParamState::Invalid)
                    {
                        PolicyBlock::InvalidParameter
                    } else {
                        PolicyBlock::MissingParameter
                    },
                );
            }
        };
        Ok(ResolvedPolicyParams {
            possible_per_kind,
            free_per_kind,
            free_source,
            alternative_free: params.alternative_free,
            total_limit,
            monthly_cost,
            minimum_years,
        })
    }

    pub(crate) fn policy_gate_facts(&self, tag: &str) -> crate::PolicyGateFacts {
        let known_groups = self.idea_rules.groups.keys().cloned().collect();
        let mut selected_groups = std::collections::BTreeSet::new();
        let mut completed_groups = std::collections::BTreeSet::new();
        if let Some(country) = self.country(tag) {
            for slot in country.idea_groups() {
                selected_groups.insert(slot.group.clone());
                if let Some(group) = self.idea_rules.groups.get(&slot.group)
                    && slot.purchased >= group.ideas.len()
                {
                    completed_groups.insert(slot.group.clone());
                }
            }
        }
        crate::PolicyGateFacts {
            known_groups,
            selected_groups,
            completed_groups,
            enabled_dlcs: self.script_catalog.enabled_dlcs.clone(),
        }
    }

    fn policy_def_gate_block(
        &self,
        tag: &str,
        def: &PolicyDef,
        facts: &crate::PolicyGateFacts,
    ) -> Option<PolicyBlock> {
        if !self.is_playable_country(tag) {
            return Some(PolicyBlock::InvalidScope);
        }
        if !is_supported_policy(def) {
            return Some(PolicyBlock::Unsupported);
        }
        match def.evaluate_potential(facts) {
            crate::script::TriBool::True => {}
            crate::script::TriBool::False => return Some(PolicyBlock::NotVisible),
            crate::script::TriBool::Unknown => return Some(PolicyBlock::Unknown),
        }
        match def.evaluate_allow(facts) {
            crate::script::TriBool::True => {}
            crate::script::TriBool::False => return Some(PolicyBlock::IdeasIncomplete),
            crate::script::TriBool::Unknown => return Some(PolicyBlock::Unknown),
        }
        None
    }

    fn policy_slot_issue_active(&self, tag: &str, source: &PolicySlotSourceRef) -> bool {
        match source {
            PolicySlotSourceRef::NationalTraditions { tag: t, pack } => {
                t == tag
                    && self
                        .idea_rules
                        .national
                        .get(tag)
                        .is_some_and(|national| national.id == *pack)
            }
            PolicySlotSourceRef::NationalIdea { tag: t, pack, idea } => {
                if t != tag {
                    return false;
                }
                let Some(national) = self.idea_rules.national.get(tag) else {
                    return false;
                };
                if national.id != *pack {
                    return false;
                }
                let Some((unlocked, _)) = self.national_idea_progress(tag) else {
                    return false;
                };
                national
                    .ideas
                    .iter()
                    .position(|entry| entry.id == *idea)
                    .is_some_and(|index| index < unlocked)
            }
            PolicySlotSourceRef::NationalAmbition { tag: t, pack } => {
                if t != tag {
                    return false;
                }
                let Some(national) = self.idea_rules.national.get(tag) else {
                    return false;
                };
                national.id == *pack
                    && self
                        .national_idea_progress(tag)
                        .is_some_and(|(_, ambition)| ambition)
            }
            PolicySlotSourceRef::Idea { group, idea } => {
                let Some(slot) = self.country(tag).and_then(|country| {
                    country
                        .idea_groups()
                        .iter()
                        .find(|slot| slot.group == *group)
                }) else {
                    return false;
                };
                let Some(definition) = self.idea_rules.groups.get(group) else {
                    return false;
                };
                definition
                    .ideas
                    .iter()
                    .position(|entry| entry.id == *idea)
                    .is_some_and(|index| slot.purchased > index)
            }
            PolicySlotSourceRef::IdeaGroupBonus { group } => {
                let Some(slot) = self.country(tag).and_then(|country| {
                    country
                        .idea_groups()
                        .iter()
                        .find(|slot| slot.group == *group)
                }) else {
                    return false;
                };
                self.idea_rules
                    .groups
                    .get(group)
                    .is_some_and(|definition| slot.purchased == definition.ideas.len())
            }
        }
    }

    fn active_slot_value_issue(&self, tag: &str) -> bool {
        self.script_catalog
            .policy_rules
            .slot_value_issues
            .iter()
            .any(|issue| self.policy_slot_issue_active(tag, &issue.source))
    }

    fn collect_policy_slot_evidence(
        &self,
        tag: &str,
        key: ModifierKey,
    ) -> Result<(i64, Vec<PolicyModifierEvidence>), PolicyBlock> {
        let breakdown = self
            .country_modifier_breakdown(tag, key)
            .ok_or(PolicyBlock::UnknownCountry)?;
        let mut total: i128 = 0;
        let mut evidence = Vec::new();
        for entry in breakdown.entries {
            match entry.value {
                ModifierValue::Flat(amount) => {
                    let value = money_to_i64_exact(amount).ok_or(PolicyBlock::InvalidParameter)?;
                    total = total
                        .checked_add(i128::from(value))
                        .ok_or(PolicyBlock::Overflow)?;
                    evidence.push(PolicyModifierEvidence {
                        key,
                        source: entry.source,
                        value: entry.value,
                        amount: value,
                    });
                }
                ModifierValue::Permille(_) => return Err(PolicyBlock::InvalidParameter),
            }
        }
        Ok((
            i64::try_from(total).map_err(|_| PolicyBlock::Overflow)?,
            evidence,
        ))
    }

    fn compute_policy_capacity_for(
        &self,
        tag: &str,
        state: &PolicyState,
    ) -> Result<PolicyCapacity, PolicyBlock> {
        if self.country(tag).is_none() {
            return Err(PolicyBlock::UnknownCountry);
        }
        if !self.is_playable_country(tag) {
            return Err(PolicyBlock::InvalidScope);
        }
        if self.active_slot_value_issue(tag) {
            return Err(PolicyBlock::InvalidParameter);
        }
        let params = self.resolve_policy_params()?;
        let mut adjustments = Vec::new();
        let mut totals: BTreeMap<ModifierKey, i64> = BTreeMap::new();
        for key in POLICY_SLOT_MODIFIER_KEYS {
            let (total, mut evidence) = self.collect_policy_slot_evidence(tag, key)?;
            totals.insert(key, total);
            adjustments.append(&mut evidence);
        }
        let rules = &self.script_catalog.policy_rules;
        let mut counts = [0u32; 3];
        for id in state.active().keys() {
            if let Some(def) = rules.definitions.get(id) {
                if !is_supported_policy(def) {
                    return Err(PolicyBlock::Unsupported);
                }
                let index = kind_index(def.power);
                counts[index] = counts[index].checked_add(1).ok_or(PolicyBlock::Overflow)?;
            } else if rules.disabled.contains_key(id) {
                return Err(PolicyBlock::Unsupported);
            } else {
                return Err(PolicyBlock::Unknown);
            }
        }
        let total_used: u32 = counts
            .iter()
            .try_fold(0u32, |sum, &count| sum.checked_add(count))
            .ok_or(PolicyBlock::Overflow)?;

        let possible_all = *totals.get(&ModifierKey::PossiblePolicy).unwrap_or(&0);
        let free_all = *totals.get(&ModifierKey::FreePolicy).unwrap_or(&0);
        let mut kinds = Vec::with_capacity(3);
        for kind in POLICY_KINDS {
            let index = kind_index(kind);
            let possible_kind = *totals.get(&possible_kind_key(kind)).unwrap_or(&0);
            let free_kind = *totals.get(&free_kind_key(kind)).unwrap_or(&0);
            let limit_wide = i128::from(params.possible_per_kind)
                .checked_add(i128::from(possible_all))
                .and_then(|value| value.checked_add(i128::from(possible_kind)))
                .ok_or(PolicyBlock::Overflow)?
                .max(0);
            let limit = u32::try_from(limit_wide).map_err(|_| PolicyBlock::Overflow)?;
            let free_wide = i128::from(params.free_per_kind)
                .checked_add(i128::from(free_all))
                .and_then(|value| value.checked_add(i128::from(free_kind)))
                .ok_or(PolicyBlock::Overflow)?
                .clamp(0, i128::from(limit));
            let free = u32::try_from(free_wide).map_err(|_| PolicyBlock::Overflow)?;
            let used = counts[index];
            let free_used = used.min(free);
            let paid_used = used - free_used;
            let monthly_due = u64::from(paid_used)
                .checked_mul(u64::from(params.monthly_cost))
                .ok_or(PolicyBlock::Overflow)?;
            kinds.push(PolicyKindCapacity {
                kind,
                base_possible: params.possible_per_kind,
                possible_all,
                possible_kind,
                limit,
                base_free: params.free_per_kind,
                free_all,
                free_kind,
                free,
                used,
                free_used,
                paid_used,
                monthly_cost: params.monthly_cost,
                monthly_due,
            });
        }
        let kinds = kinds.try_into().ok().ok_or(PolicyBlock::Overflow)?;
        Ok(PolicyCapacity {
            country: tag.to_owned(),
            revision: state.revision(),
            base_possible: params.possible_per_kind,
            base_free: params.free_per_kind,
            free_base_source: params.free_source,
            alternative_free: params.alternative_free,
            total_limit: params.total_limit,
            monthly_cost: params.monthly_cost,
            minimum_years: params.minimum_years,
            total_used,
            kinds,
            adjustments,
        })
    }

    /// 只读计算一国当前政策容量；参数缺失/非法或来源坏值返回稳定阻断。
    pub fn policy_capacity(&self, tag: &str) -> Result<PolicyCapacity, PolicyBlock> {
        let country = self.country(tag).ok_or(PolicyBlock::UnknownCountry)?;
        self.compute_policy_capacity_for(tag, country.policies())
    }

    /// 严格校验最终世界中的一国私有政策状态；存档恢复与同步候选校验共用。
    pub fn validate_policy_state_at(
        &self,
        tag: &str,
        state: &PolicyState,
        date: GameDate,
    ) -> Result<(), PolicyBlock> {
        if self.country(tag).is_none() {
            return Err(PolicyBlock::UnknownCountry);
        }
        if state.revision() == u64::MAX {
            return Err(PolicyBlock::Overflow);
        }
        if state.active().is_empty() {
            return Ok(());
        }
        if !self.is_playable_country(tag) {
            return Err(PolicyBlock::InvalidScope);
        }
        if state.revision() == 0 {
            return Err(PolicyBlock::InvalidState);
        }
        let rules = &self.script_catalog.policy_rules;
        let params = self.resolve_policy_params()?;
        let months = params
            .minimum_years
            .checked_mul(12)
            .ok_or(PolicyBlock::Overflow)?;
        let facts = self.policy_gate_facts(tag);
        for (id, active) in state.active() {
            let def = match rules.definitions.get(id) {
                Some(def) => def,
                None if rules.disabled.contains_key(id) => return Err(PolicyBlock::Unsupported),
                None => return Err(PolicyBlock::Unknown),
            };
            if !is_supported_policy(def) {
                return Err(PolicyBlock::Unsupported);
            }
            if let Some(block) = self.policy_def_gate_block(tag, def, &facts) {
                return Err(block);
            }
            if active.started_on() > date {
                return Err(PolicyBlock::InvalidDate);
            }
            active
                .started_on()
                .checked_add_months(months)
                .ok_or(PolicyBlock::Overflow)?;
        }
        let capacity = self.compute_policy_capacity_for(tag, state)?;
        for kind in &capacity.kinds {
            if kind.used > kind.limit {
                return Err(PolicyBlock::NoSlot);
            }
        }
        if capacity.total_used > capacity.total_limit {
            return Err(PolicyBlock::TotalLimit);
        }
        Ok(())
    }

    fn ordered_active<'a>(
        &self,
        state: &'a PolicyState,
    ) -> Vec<(MonarchPowerKind, &'a String, &'a ActivePolicy)> {
        let mut rows: Vec<_> = state
            .active()
            .iter()
            .filter_map(|(id, active)| {
                let def = self.script_catalog.policy_rules.definitions.get(id)?;
                Some((def.power, id, active))
            })
            .collect();
        rows.sort_by(|left, right| {
            (left.2.started_on(), left.1.as_str()).cmp(&(right.2.started_on(), right.1.as_str()))
        });
        rows
    }

    fn policy_balance(&self, tag: &str, kind: MonarchPowerKind) -> u32 {
        let Some(pool) = self.country(tag).map(|country| &country.monarch_power) else {
            return 0;
        };
        match kind {
            MonarchPowerKind::Adm => pool.adm,
            MonarchPowerKind::Dip => pool.dip,
            MonarchPowerKind::Mil => pool.mil,
        }
    }

    fn compute_policy_budget_for(
        &self,
        tag: &str,
        state: &PolicyState,
        date: GameDate,
    ) -> Result<(PolicyBudget, BTreeMap<String, ActivePolicy>), PolicyBlock> {
        self.compute_policy_budget(tag, state, date, true)
    }

    fn compute_policy_budget(
        &self,
        tag: &str,
        state: &PolicyState,
        date: GameDate,
        charge_monthly: bool,
    ) -> Result<(PolicyBudget, BTreeMap<String, ActivePolicy>), PolicyBlock> {
        let capacity = self.compute_policy_capacity_for(tag, state)?;
        let rules = &self.script_catalog.policy_rules;
        let facts = self.policy_gate_facts(tag);
        let mut stops: Vec<PolicyPlannedStop> = Vec::new();
        let mut ineligible = std::collections::BTreeSet::new();
        for (kind, id, active) in self.ordered_active(state) {
            let def = &rules.definitions[id];
            let eligible = self.policy_def_gate_block(tag, def, &facts).is_none();
            if !eligible {
                ineligible.insert(id.clone());
                stops.push(PolicyPlannedStop {
                    policy_id: id.clone(),
                    power: kind,
                    started_on: active.started_on(),
                    reason: PolicyChangeReason::Ineligible,
                });
            }
        }

        // 每系先保留最早项，再按全局总限保留最早项，其余记 capacity_lost。
        let mut retained: Vec<(MonarchPowerKind, String, GameDate)> = self
            .ordered_active(state)
            .into_iter()
            .filter(|(_, id, _)| !ineligible.contains(*id))
            .map(|(kind, id, active)| (kind, id.clone(), active.started_on()))
            .collect();
        for kind in POLICY_KINDS {
            let limit = capacity.kind(kind).limit as usize;
            let mut seen = 0usize;
            retained.retain(|(row_kind, id, started_on)| {
                if *row_kind != kind {
                    return true;
                }
                seen += 1;
                if seen > limit {
                    stops.push(PolicyPlannedStop {
                        policy_id: id.clone(),
                        power: *row_kind,
                        started_on: *started_on,
                        reason: PolicyChangeReason::CapacityLost,
                    });
                    false
                } else {
                    true
                }
            });
        }
        let total_limit = capacity.total_limit as usize;
        if retained.len() > total_limit {
            for (kind, id, started_on) in retained.drain(total_limit..) {
                stops.push(PolicyPlannedStop {
                    policy_id: id,
                    power: kind,
                    started_on,
                    reason: PolicyChangeReason::CapacityLost,
                });
            }
        }

        let retained_set: std::collections::BTreeSet<&str> =
            retained.iter().map(|(_, id, _)| id.as_str()).collect();
        let mut kept_active = BTreeMap::new();

        let mut kinds = Vec::with_capacity(3);
        for kind in POLICY_KINDS {
            let index = kind_index(kind);
            let cap = &capacity.kinds[index];
            let mut ordered: Vec<_> = state
                .active()
                .iter()
                .filter_map(|(id, active)| {
                    let def = rules.definitions.get(id)?;
                    (def.power == kind).then_some((id.as_str(), active.started_on()))
                })
                .collect();
            ordered.sort_by(|left, right| (left.1, left.0).cmp(&(right.1, right.0)));
            let mut free_remaining = cap.free;
            let mut balance = self.policy_balance(tag, kind);
            let balance_before = balance;
            let mut charge = 0u64;
            let mut affordable_paid = 0u32;
            let mut items = Vec::new();
            let mut kind_stops: Vec<PolicyPlannedStop> = stops
                .iter()
                .filter(|stop| stop.power == kind)
                .cloned()
                .collect();
            for (id, started_on) in &ordered {
                let eligible = !ineligible.contains(*id);
                let retained_row = retained_set.contains(id);
                let is_free = retained_row && free_remaining > 0;
                if is_free {
                    free_remaining -= 1;
                }
                let mut kept = retained_row;
                let mut charged = 0u64;
                if retained_row && !is_free {
                    if charge_monthly {
                        if capacity.monthly_cost == 0 {
                            affordable_paid = affordable_paid.saturating_add(1);
                        } else if balance >= capacity.monthly_cost {
                            balance -= capacity.monthly_cost;
                            charge = charge
                                .checked_add(u64::from(capacity.monthly_cost))
                                .ok_or(PolicyBlock::Overflow)?;
                            affordable_paid = affordable_paid.saturating_add(1);
                            charged = u64::from(capacity.monthly_cost);
                        } else {
                            kept = false;
                            kind_stops.push(PolicyPlannedStop {
                                policy_id: (*id).to_owned(),
                                power: kind,
                                started_on: *started_on,
                                reason: PolicyChangeReason::Insufficient,
                            });
                        }
                    } else {
                        affordable_paid = affordable_paid.saturating_add(1);
                    }
                }
                if kept && let Some(active) = state.active().get(*id) {
                    kept_active.insert((*id).to_owned(), *active);
                }
                items.push(PolicyBudgetItem {
                    policy_id: (*id).to_owned(),
                    power: kind,
                    started_on: *started_on,
                    free: is_free,
                    eligible,
                    kept,
                    monthly_cost: if kept && !is_free {
                        capacity.monthly_cost
                    } else {
                        0
                    },
                    charged,
                });
            }
            stops.extend(
                kind_stops
                    .iter()
                    .filter(|stop| stop.reason == PolicyChangeReason::Insufficient)
                    .cloned(),
            );
            kind_stops.sort();
            kind_stops.dedup();
            kinds.push(PolicyKindBudget {
                kind,
                items,
                free_count: cap.free_used,
                paid_count: cap.paid_used,
                raw_monthly_cost: cap.monthly_due,
                affordable_paid,
                charge,
                balance_before,
                balance_after: balance,
                stops: kind_stops,
            });
        }
        stops.sort();
        stops.dedup();
        let kinds: [PolicyKindBudget; 3] = kinds.try_into().ok().ok_or(PolicyBlock::Overflow)?;
        let raw_monthly_total =
            checked_monthly_due_total(&capacity).ok_or(PolicyBlock::Overflow)?;
        let charge_total = kinds
            .iter()
            .try_fold(0u64, |sum, kind| sum.checked_add(kind.charge))
            .ok_or(PolicyBlock::Overflow)?;
        let budget = PolicyBudget {
            country: tag.to_owned(),
            date,
            revision: state.revision(),
            capacity,
            kinds,
            raw_monthly_total,
            charge_total,
            planned_stops: stops,
        };
        Ok((budget, kept_active))
    }

    /// 只读月费拆分与按期支付预测；不修改世界，不产生事件。
    pub fn policy_monthly_breakdown(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Result<PolicyBudget, PolicyBlock> {
        let country = self.country(tag).ok_or(PolicyBlock::UnknownCountry)?;
        if !self.is_playable_country(tag) {
            return Err(PolicyBlock::InvalidScope);
        }
        let (budget, _) = self.compute_policy_budget_for(tag, country.policies(), date)?;
        Ok(budget)
    }

    /// 只读月结计划：计算保留项、停止项与扣费预览，不扣余额、不写私行、不产生事件。
    pub fn plan_policy_maintenance(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Result<PolicySettlement, PolicyBlock> {
        let country = self.country(tag).ok_or(PolicyBlock::UnknownCountry)?;
        if !self.is_playable_country(tag) {
            return Err(PolicyBlock::InvalidScope);
        }
        let (budget, kept_active) =
            self.compute_policy_budget_for(tag, country.policies(), date)?;
        let stops = budget.planned_stops.clone();
        let state_write_required = !stops.is_empty();
        if state_write_required && country.policies().revision() == u64::MAX {
            return Err(PolicyBlock::Overflow);
        }
        Ok(PolicySettlement {
            country: tag.to_owned(),
            date,
            revision: country.policies().revision(),
            budget,
            kept_active,
            stops,
            state_write_required,
        })
    }

    /// 清理失格、超额或失去领土国家的政策；不收取月费，失败不产生部分写入。
    pub fn reconcile_policies(
        &mut self,
        tag: &str,
        date: GameDate,
        reason: PolicyChangeReason,
        humans: Option<&[&str]>,
    ) -> Result<PolicySettlement, PolicyBlock> {
        self.reconcile_policies_with_events(tag, date, reason, humans, None)
    }

    pub(crate) fn reconcile_policies_with_events(
        &mut self,
        tag: &str,
        date: GameDate,
        _reason: PolicyChangeReason,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Result<PolicySettlement, PolicyBlock> {
        let Some(country) = self.country(tag) else {
            return Err(PolicyBlock::UnknownCountry);
        };
        let old_state = country.policies().clone();
        if old_state.active().is_empty() {
            let budget = if self.is_playable_country(tag) {
                self.compute_policy_budget(tag, &old_state, date, false)
                    .map(|(budget, _)| budget)
                    .unwrap_or_else(|_| {
                        self.fallback_policy_budget(tag, date, &old_state, Vec::new())
                    })
            } else {
                self.fallback_policy_budget(tag, date, &old_state, Vec::new())
            };
            return Ok(PolicySettlement {
                country: tag.to_owned(),
                date,
                revision: old_state.revision(),
                budget,
                kept_active: BTreeMap::new(),
                stops: Vec::new(),
                state_write_required: false,
            });
        }
        if !self.is_playable_country(tag) {
            let stops = self.all_active_policy_stops(&old_state, PolicyChangeReason::Ineligible);
            let budget = self.fallback_policy_budget(tag, date, &old_state, stops);
            return self.commit_policy_settlement(
                tag,
                date,
                &old_state,
                budget,
                BTreeMap::new(),
                false,
                &mut sink,
            );
        }
        if let Some(block) = self.policy_state_structure_block(tag, &old_state, Some(date)) {
            self.push_policy_diagnostic(
                tag,
                date,
                block.error_code(),
                format!("policy reconciliation skipped: {block}"),
            );
            let budget = self
                .compute_policy_budget(tag, &old_state, date, false)
                .map(|(budget, _)| budget)
                .unwrap_or_else(|_| self.fallback_policy_budget(tag, date, &old_state, Vec::new()));
            return Ok(PolicySettlement {
                country: tag.to_owned(),
                date,
                revision: old_state.revision(),
                budget,
                kept_active: old_state.active().clone(),
                stops: Vec::new(),
                state_write_required: false,
            });
        }
        if self.policy_gate_unknown(tag, &old_state) {
            self.push_policy_diagnostic(
                tag,
                date,
                PolicyBlock::Unknown.error_code(),
                "policy reconciliation skipped: unknown policy gate".into(),
            );
            let budget = self
                .compute_policy_budget(tag, &old_state, date, false)
                .map(|(budget, _)| budget)
                .unwrap_or_else(|_| self.fallback_policy_budget(tag, date, &old_state, Vec::new()));
            return Ok(PolicySettlement {
                country: tag.to_owned(),
                date,
                revision: old_state.revision(),
                budget,
                kept_active: old_state.active().clone(),
                stops: Vec::new(),
                state_write_required: false,
            });
        }
        let _ = humans;
        let (budget, kept_active) = match self.compute_policy_budget(tag, &old_state, date, false) {
            Ok(pair) => pair,
            Err(block) => {
                self.push_policy_diagnostic(
                    tag,
                    date,
                    block.error_code(),
                    format!("policy reconciliation skipped: {block}"),
                );
                let budget = self.fallback_policy_budget(tag, date, &old_state, Vec::new());
                return Ok(PolicySettlement {
                    country: tag.to_owned(),
                    date,
                    revision: old_state.revision(),
                    budget,
                    kept_active: old_state.active().clone(),
                    stops: Vec::new(),
                    state_write_required: false,
                });
            }
        };
        if budget.planned_stops.is_empty() {
            return Ok(PolicySettlement {
                country: tag.to_owned(),
                date,
                revision: old_state.revision(),
                budget,
                kept_active,
                stops: Vec::new(),
                state_write_required: false,
            });
        }
        self.commit_policy_settlement(tag, date, &old_state, budget, kept_active, false, &mut sink)
    }

    /// 脚本事务末统一复核当前有活跃政策的国家；只清理失格/超额，不收费。
    pub(crate) fn reconcile_active_policy_gates(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> bool {
        let tags: Vec<String> = self
            .country_entries()
            .filter(|(_, country)| country.policies().has_content())
            .map(|(tag, _)| tag.clone())
            .collect();
        let mut changed = false;
        for tag in tags {
            let before = self.country(&tag).map(|country| country.policies().clone());
            let _ = self.reconcile_policies_with_events(
                &tag,
                date,
                PolicyChangeReason::Ineligible,
                humans,
                sink.as_deref_mut(),
            );
            if self.country(&tag).map(|country| country.policies().clone()) != before {
                changed = true;
            }
        }
        changed
    }

    /// 每月 1 日在 TimedModifiers 内、定时修正过期之后执行一次的续费与清理。
    pub(crate) fn settle_monthly_policies(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let tags: Vec<String> = self
            .country_entries()
            .filter(|(_, country)| country.policies().has_content())
            .map(|(tag, _)| tag.clone())
            .collect();
        if tags.is_empty() {
            return;
        }
        for tag in tags {
            if !self.is_playable_country(&tag) {
                let _ = self.reconcile_policies_with_events(
                    &tag,
                    date,
                    PolicyChangeReason::Ineligible,
                    humans,
                    sink.as_deref_mut(),
                );
                continue;
            }
            let Some(old_state) = self.country(&tag).map(|country| country.policies().clone())
            else {
                continue;
            };
            if let Some(block) = self.policy_state_structure_block(&tag, &old_state, Some(date)) {
                self.push_policy_diagnostic(
                    &tag,
                    date,
                    block.error_code(),
                    format!("monthly policy settlement skipped: {block}"),
                );
                continue;
            }
            if self.policy_gate_unknown(&tag, &old_state) {
                self.push_policy_diagnostic(
                    &tag,
                    date,
                    PolicyBlock::Unknown.error_code(),
                    "monthly policy settlement skipped: unknown policy gate".into(),
                );
                continue;
            }
            let (budget, kept_active) =
                match self.compute_policy_budget(&tag, &old_state, date, true) {
                    Ok(pair) => pair,
                    Err(block) => {
                        self.push_policy_diagnostic(
                            &tag,
                            date,
                            block.error_code(),
                            format!("monthly policy settlement skipped: {block}"),
                        );
                        continue;
                    }
                };
            if budget.planned_stops.is_empty() && budget.charge_total == 0 {
                continue;
            }
            if let Err(block) = self.commit_policy_settlement(
                &tag,
                date,
                &old_state,
                budget,
                kept_active,
                true,
                &mut sink,
            ) {
                self.push_policy_diagnostic(
                    &tag,
                    date,
                    block.error_code(),
                    format!("monthly policy settlement skipped: {block}"),
                );
            }
        }
    }

    /// 提交一次已通过最终快照校验的政策启停；失败不改变状态、余额或事件。
    pub(crate) fn apply_policy_command(
        &mut self,
        country: &str,
        policy_id: &str,
        active: bool,
        expected: &PolicyExpectation,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(), PolicyBlock> {
        if self.country(country).is_none() {
            return Err(PolicyBlock::UnknownCountry);
        }
        if expected.policy_id != policy_id || expected.active != active {
            return Err(PolicyBlock::StaleQuote);
        }
        let quote = self.quote_policy(country, policy_id, active, date, humans);
        let Some(current) = quote.expected.as_ref() else {
            return Err(quote.block.unwrap_or(PolicyBlock::Unsupported));
        };
        if current != expected {
            return Err(PolicyBlock::StaleQuote);
        }
        if let Some(block) = quote.block {
            return Err(block);
        }
        if !quote.available {
            return Err(PolicyBlock::Unsupported);
        }
        let state = self
            .country(country)
            .expect("checked country")
            .policies()
            .clone();
        let Some(def) = self.script_catalog.policy_rules.definitions.get(policy_id) else {
            return Err(
                if self
                    .script_catalog
                    .policy_rules
                    .disabled
                    .contains_key(policy_id)
                {
                    PolicyBlock::Unsupported
                } else {
                    PolicyBlock::Unknown
                },
            );
        };
        let kind = def.power;
        let domains = self.policy_change_domains(def);
        let revision = state
            .revision()
            .checked_add(1)
            .ok_or(PolicyBlock::Overflow)?;
        if active {
            if state.active().contains_key(policy_id) {
                return Err(PolicyBlock::AlreadyActive);
            }
            let charge = u32::try_from(expected.charge_now).map_err(|_| PolicyBlock::Overflow)?;
            let mut active_map = state.active().clone();
            active_map.insert(policy_id.to_owned(), ActivePolicy::new(date));
            let new_state = PolicyState::new(revision, active_map);
            {
                let country = self
                    .countries
                    .get_mut(country)
                    .ok_or(PolicyBlock::UnknownCountry)?;
                if charge > 0 {
                    country
                        .monarch_power
                        .spend(kind, charge)
                        .map_err(|_| PolicyBlock::Insufficient)?;
                }
                country.policies = new_state;
            }
            self.change_log.country(domains, country);
        } else {
            if !state.active().contains_key(policy_id) {
                return Err(PolicyBlock::NotActive);
            }
            let mut active_map = state.active().clone();
            active_map.remove(policy_id);
            let new_state = PolicyState::new(revision, active_map);
            {
                let country = self
                    .countries
                    .get_mut(country)
                    .ok_or(PolicyBlock::UnknownCountry)?;
                country.policies = new_state;
            }
            self.change_log.country(domains, country);
        }
        Ok(())
    }

    fn policy_state_structure_block(
        &self,
        tag: &str,
        state: &PolicyState,
        date: Option<GameDate>,
    ) -> Option<PolicyBlock> {
        if self.country(tag).is_none() {
            return Some(PolicyBlock::UnknownCountry);
        }
        if !self.is_playable_country(tag) {
            return Some(PolicyBlock::InvalidScope);
        }
        let params = match self.resolve_policy_params() {
            Ok(params) => params,
            Err(block) => return Some(block),
        };
        if self.active_slot_value_issue(tag) {
            return Some(PolicyBlock::InvalidParameter);
        }
        if state.active().is_empty() {
            return None;
        }
        if state.revision() == 0 {
            return Some(PolicyBlock::InvalidState);
        }
        if state.revision() == u64::MAX {
            return Some(PolicyBlock::Overflow);
        }
        let months = match params.minimum_years.checked_mul(12) {
            Some(months) => months,
            None => return Some(PolicyBlock::Overflow),
        };
        let rules = &self.script_catalog.policy_rules;
        for (id, active) in state.active() {
            let def = match rules.definitions.get(id) {
                Some(def) => def,
                None if rules.disabled.contains_key(id) => return Some(PolicyBlock::Unsupported),
                None => return Some(PolicyBlock::Unknown),
            };
            if !is_supported_policy(def) {
                return Some(PolicyBlock::Unsupported);
            }
            if let Some(date) = date {
                if active.started_on() > date {
                    return Some(PolicyBlock::InvalidDate);
                }
                if active.started_on().checked_add_months(months).is_none() {
                    return Some(PolicyBlock::Overflow);
                }
            }
        }
        None
    }

    fn policy_gate_unknown(&self, tag: &str, state: &PolicyState) -> bool {
        let facts = self.policy_gate_facts(tag);
        let rules = &self.script_catalog.policy_rules;
        state.active().keys().any(|id| {
            rules.definitions.get(id).is_some_and(|def| {
                matches!(def.evaluate_potential(&facts), TriBool::Unknown)
                    || matches!(def.evaluate_allow(&facts), TriBool::Unknown)
            })
        })
    }

    fn policy_change_domains(&self, def: &PolicyDef) -> D {
        let mut domains = D::POLICIES | D::SCRIPT | D::MODIFIERS | D::MONARCH_PWR;
        for modifier in &def.modifiers {
            if modifier.state == PolicyModifierState::Consumed
                && let Some(target) = modifier.target
            {
                domains.insert(policy_modifier_domains(target));
            }
        }
        domains
    }

    fn all_active_policy_stops(
        &self,
        state: &PolicyState,
        reason: PolicyChangeReason,
    ) -> Vec<PolicyPlannedStop> {
        let rules = &self.script_catalog.policy_rules;
        let mut stops: Vec<_> = state
            .active()
            .iter()
            .map(|(id, active)| PolicyPlannedStop {
                policy_id: id.clone(),
                power: rules
                    .definitions
                    .get(id)
                    .map_or(MonarchPowerKind::Adm, |def| def.power),
                started_on: active.started_on(),
                reason,
            })
            .collect();
        stops.sort();
        stops
    }

    fn fallback_policy_budget(
        &self,
        tag: &str,
        date: GameDate,
        state: &PolicyState,
        stops: Vec<PolicyPlannedStop>,
    ) -> PolicyBudget {
        let kinds = POLICY_KINDS.map(|kind| {
            let balance = self.policy_balance(tag, kind);
            PolicyKindBudget {
                kind,
                items: Vec::new(),
                free_count: 0,
                paid_count: 0,
                raw_monthly_cost: 0,
                affordable_paid: 0,
                charge: 0,
                balance_before: balance,
                balance_after: balance,
                stops: stops
                    .iter()
                    .filter(|stop| stop.power == kind)
                    .cloned()
                    .collect(),
            }
        });
        let capacity_kinds = POLICY_KINDS.map(|kind| PolicyKindCapacity {
            kind,
            base_possible: 0,
            possible_all: 0,
            possible_kind: 0,
            limit: 0,
            base_free: 0,
            free_all: 0,
            free_kind: 0,
            free: 0,
            used: 0,
            free_used: 0,
            paid_used: 0,
            monthly_cost: 0,
            monthly_due: 0,
        });
        PolicyBudget {
            country: tag.to_owned(),
            date,
            revision: state.revision(),
            capacity: PolicyCapacity {
                country: tag.to_owned(),
                revision: state.revision(),
                base_possible: 0,
                base_free: 0,
                free_base_source: PolicyFreeBaseSource::BaseFree,
                alternative_free: None,
                total_limit: 0,
                monthly_cost: 0,
                minimum_years: 0,
                total_used: 0,
                kinds: capacity_kinds,
                adjustments: Vec::new(),
            },
            kinds,
            raw_monthly_total: 0,
            charge_total: 0,
            planned_stops: stops,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_policy_settlement(
        &mut self,
        tag: &str,
        date: GameDate,
        old_state: &PolicyState,
        budget: PolicyBudget,
        kept_active: BTreeMap<String, ActivePolicy>,
        charge_monthly: bool,
        sink: &mut Option<&mut EventSink>,
    ) -> Result<PolicySettlement, PolicyBlock> {
        let stops = budget.planned_stops.clone();
        let state_changed = !stops.is_empty();
        let mut spends = [0u32; 3];
        if charge_monthly {
            for kind_budget in &budget.kinds {
                let value = u32::try_from(kind_budget.charge).map_err(|_| PolicyBlock::Overflow)?;
                if value > self.policy_balance(tag, kind_budget.kind) {
                    return Err(PolicyBlock::Insufficient);
                }
                spends[kind_index(kind_budget.kind)] = value;
            }
        }
        let new_revision = if state_changed {
            old_state
                .revision()
                .checked_add(1)
                .ok_or(PolicyBlock::Overflow)?
        } else {
            old_state.revision()
        };
        let charge_total: u64 = spends.iter().map(|&value| u64::from(value)).sum();
        if state_changed || charge_total > 0 {
            let domains = if state_changed {
                let mut domains = D::POLICIES | D::SCRIPT | D::MODIFIERS | D::MONARCH_PWR;
                for stop in &stops {
                    if let Some(def) = self
                        .script_catalog
                        .policy_rules
                        .definitions
                        .get(&stop.policy_id)
                    {
                        domains = domains | self.policy_change_domains(def);
                    }
                }
                domains
            } else {
                D::MONARCH_PWR
            };
            {
                let country = self
                    .countries
                    .get_mut(tag)
                    .ok_or(PolicyBlock::UnknownCountry)?;
                if state_changed {
                    country.policies = PolicyState::new(new_revision, kept_active.clone());
                }
                for kind in POLICY_KINDS {
                    let spend = spends[kind_index(kind)];
                    if spend > 0 {
                        country
                            .monarch_power
                            .spend(kind, spend)
                            .map_err(|_| PolicyBlock::Insufficient)?;
                    }
                }
            }
            self.change_log.country(domains, tag);
            for stop in &stops {
                let country = tag.to_owned();
                let policy_id = stop.policy_id.clone();
                let reason = stop.reason;
                emit(sink.as_deref_mut(), date, move || {
                    EventKind::PolicyChanged {
                        country,
                        policy_id,
                        active: false,
                        reason,
                    }
                });
            }
        }
        Ok(PolicySettlement {
            country: tag.to_owned(),
            date,
            revision: old_state.revision(),
            budget,
            kept_active,
            stops,
            state_write_required: state_changed,
        })
    }

    pub(crate) fn push_policy_diagnostic(
        &mut self,
        tag: &str,
        date: GameDate,
        code: &str,
        message: String,
    ) {
        if self.government_diagnostics().iter().any(|diagnostic| {
            diagnostic.tag == tag
                && diagnostic.date == date
                && diagnostic.code == code
                && diagnostic.message == message
        }) {
            return;
        }
        self.push_government_diagnostic(tag, date, code, message);
    }

    pub(crate) fn policy_planned_monthly_charges(&self, tag: &str) -> [u64; 3] {
        let Some(country) = self.country(tag) else {
            return [0; 3];
        };
        if !self.is_playable_country(tag) || country.policies().active().is_empty() {
            return [0; 3];
        }
        let date = self
            .modifier_date
            .unwrap_or_else(|| GameDate::new(1, 1, 1).expect("valid calendar date"));
        match self.compute_policy_budget(tag, country.policies(), date, true) {
            Ok((budget, _)) => [
                budget.kinds[0].charge,
                budget.kinds[1].charge,
                budget.kinds[2].charge,
            ],
            Err(_) => [0; 3],
        }
    }

    /// 纯只读报价：不改变状态，返回当前容量、阻断码与预期快照。
    pub fn quote_policy(
        &self,
        tag: &str,
        policy_id: &str,
        active: bool,
        date: GameDate,
        _humans: Option<&[&str]>,
    ) -> PolicyQuote {
        let mut quote = PolicyQuote {
            country: tag.to_owned(),
            policy_id: policy_id.to_owned(),
            active,
            date,
            revision: 0,
            power: None,
            currently_active: false,
            available: false,
            block: None,
            capacity: None,
            expected: None,
        };
        let Some(country) = self.country(tag) else {
            quote.block = Some(PolicyBlock::InvalidScope);
            return quote;
        };
        let state = country.policies();
        quote.revision = state.revision();
        quote.currently_active = state.active().contains_key(policy_id);
        let rules = &self.script_catalog.policy_rules;
        let Some(def) = rules.definitions.get(policy_id) else {
            quote.block = Some(if rules.disabled.contains_key(policy_id) {
                PolicyBlock::Unsupported
            } else {
                PolicyBlock::Unknown
            });
            return quote;
        };
        quote.power = Some(def.power);
        if !is_supported_policy(def) {
            quote.block = Some(PolicyBlock::Unsupported);
            return quote;
        }
        if !self.is_playable_country(tag) {
            quote.block = Some(PolicyBlock::InvalidScope);
            return quote;
        }
        let capacity = match self.compute_policy_capacity_for(tag, state) {
            Ok(capacity) => capacity,
            Err(block) => {
                quote.block = Some(block);
                return quote;
            }
        };
        quote.capacity = Some(capacity.clone());
        let kind = def.power;
        let index = kind_index(kind);
        let cap_before = &capacity.kinds[index];
        let pool = self.policy_balance(tag, kind);
        let facts = self.policy_gate_facts(tag);
        let gate_block = if active {
            self.policy_def_gate_block(tag, def, &facts)
        } else {
            None
        };
        let Some(params) = self.resolve_policy_params().ok() else {
            quote.block = Some(PolicyBlock::MissingParameter);
            return quote;
        };
        let Some(months) = params.minimum_years.checked_mul(12) else {
            quote.block = Some(PolicyBlock::Overflow);
            return quote;
        };

        let mut block = gate_block;
        let mut charge_now = 0u64;
        let mut monthly_after = cap_before.monthly_due;
        if checked_monthly_due_total(&capacity).is_none() {
            quote.block = Some(PolicyBlock::Overflow);
            quote.expected = None;
            return quote;
        }
        let previous_started_on = state.started_on(policy_id);
        let mut earliest_revoke_on = None;
        if active {
            if quote.currently_active {
                if block.is_none() {
                    block = Some(PolicyBlock::AlreadyActive);
                }
                if let Some(started_on) = previous_started_on {
                    earliest_revoke_on = started_on.checked_add_months(months);
                    if earliest_revoke_on.is_none() && block.is_none() {
                        block = Some(PolicyBlock::Overflow);
                    }
                }
            } else {
                // 计入新增项后的临时容量。
                let mut tentative_active = state.active().clone();
                tentative_active.insert(policy_id.to_owned(), ActivePolicy::new(date));
                let tentative = PolicyState::new(state.revision(), tentative_active);
                let cap_after = match self.compute_policy_capacity_for(tag, &tentative) {
                    Ok(capacity) => capacity,
                    Err(err) => {
                        if block.is_none() {
                            block = Some(err);
                        }
                        quote.block = block;
                        return quote;
                    }
                };
                let after_kind = &cap_after.kinds[index];
                monthly_after = after_kind.monthly_due;
                if checked_monthly_due_total(&cap_after).is_none() && block.is_none() {
                    block = Some(PolicyBlock::Overflow);
                }
                if after_kind.used > after_kind.limit && block.is_none() {
                    block = Some(PolicyBlock::NoSlot);
                }
                if cap_after.total_used > cap_after.total_limit && block.is_none() {
                    block = Some(PolicyBlock::TotalLimit);
                }
                let new_earliest = match date.checked_add_months(months) {
                    Some(date) => date,
                    None => {
                        if block.is_none() {
                            block = Some(PolicyBlock::Overflow);
                        }
                        quote.block = block;
                        return quote;
                    }
                };
                earliest_revoke_on = Some(new_earliest);
                let Some(charge) = after_kind.monthly_due.checked_sub(cap_before.monthly_due)
                else {
                    if block.is_none() {
                        block = Some(PolicyBlock::Overflow);
                    }
                    quote.block = block;
                    return quote;
                };
                charge_now = charge;
                if charge_now > u64::from(pool) && block.is_none() {
                    block = Some(PolicyBlock::Insufficient);
                }
            }
        } else {
            if !quote.currently_active {
                if block.is_none() {
                    block = Some(PolicyBlock::NotActive);
                }
            } else if let Some(started_on) = previous_started_on {
                let Some(earliest) = started_on.checked_add_months(months) else {
                    quote.block = Some(PolicyBlock::Overflow);
                    return quote;
                };
                earliest_revoke_on = Some(earliest);
                if date < earliest && block.is_none() {
                    block = Some(PolicyBlock::Locked);
                }
                let mut tentative_active = state.active().clone();
                tentative_active.remove(policy_id);
                let tentative = PolicyState::new(state.revision(), tentative_active);
                if let Ok(cap_after) = self.compute_policy_capacity_for(tag, &tentative) {
                    let after_kind = &cap_after.kinds[index];
                    monthly_after = after_kind.monthly_due;
                }
            }
        }
        if block.is_none() && state.revision() == u64::MAX {
            block = Some(PolicyBlock::Overflow);
        }
        quote.available = block.is_none();
        quote.block = block;
        quote.expected = Some(PolicyExpectation {
            policy_id: policy_id.to_owned(),
            active,
            date,
            revision: state.revision(),
            power: kind,
            previous_started_on,
            limit: cap_before.limit,
            free: cap_before.free,
            used: cap_before.used,
            total_limit: capacity.total_limit,
            total_used: capacity.total_used,
            balance_before: pool,
            charge_now,
            monthly_after,
            earliest_revoke_on,
        });
        quote
    }

    /// 按当前活动集收集政策修正；只读、按目标键筛选，不重算资格或月费。
    pub fn collect_policy_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Some(country) = self.country(tag) else {
            return;
        };
        let state = country.policies();
        if state.active().is_empty() || !self.is_playable_country(tag) {
            return;
        }
        if self
            .policy_state_structure_block(tag, state, None)
            .is_some()
        {
            return;
        }
        let rules = &self.script_catalog.policy_rules;
        for policy_id in state.active().keys() {
            let Some(def) = rules.definitions.get(policy_id) else {
                continue;
            };
            if !is_supported_policy(def) {
                continue;
            }
            for modifier in &def.modifiers {
                if modifier.state == PolicyModifierState::Consumed
                    && modifier.target == Some(key)
                    && let Some(value) = modifier.value
                {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::Policy {
                            policy_id: policy_id.clone(),
                        },
                        value,
                    });
                }
            }
        }
    }
}
