// SPDX-License-Identifier: GPL-3.0-only

//! 政府运行态：当前政体槽位、私有历史、改革进度账本与只读报价。
//!
//! 声明仍由 `ScriptCatalog.government_rules` 统一持有并进入内容指纹；这里只保存
//! 每个国家的运行时事实，并集中实现进度聚合、修正收集和手选判定。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::script::{Evaluator, ScopeContext, TriBool, TriggerExpr};
use crate::{
    ConditionalGate, DirtyDomains as D, GameDate, GovernmentDef, GovernmentRules,
    ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, REBEL_TAG, ReformConditional, ReformDef, ReformFlags,
    World,
};

/// 进度账本余额的单位：每 1 点改革进度对应 1000 个千分点。
pub const REFORM_PROGRESS_MILLI_PER_POINT: i64 = 1_000;
/// 每千分点余额对应的年化百万分点分母：`12 × 1000`。
pub const REFORM_PROGRESS_REMAINDER_DENOMINATOR: i64 = 12_000;

const DEFAULT_BASE_COST_MILLI: i64 = 100 * REFORM_PROGRESS_MILLI_PER_POINT;
const DEFAULT_COST_INCREASE_MILLI: i64 = 40 * REFORM_PROGRESS_MILLI_PER_POINT;
const DEFAULT_CHANGE_PROGRESS_COST_MILLI: i64 = 50 * REFORM_PROGRESS_MILLI_PER_POINT;
const DEFAULT_YEARLY_BASE_PROGRESS_MILLI: i64 = 10 * REFORM_PROGRESS_MILLI_PER_POINT;
const DEFAULT_HISTORIC_AUTONOMY_PERMILLE: i64 = 250;

/// 建议默认进度公式由所选策略标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GovernmentProgressPolicy {
    /// 自治以开发加权倒数式归一化，增长率只作用于自治基础，总月率最后一层。
    #[default]
    NormalizedInverseDevelopmentWeighted,
}

/// 改革层费用与年基础进度的生效参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentProgressRules {
    /// 未开放第 2 层的费用，千分点。
    pub base_cost_milli: i64,
    /// 未开放更高层时每多一层的递增费用，千分点。
    pub cost_increase_milli: i64,
    /// 同层已占改选的固定费用，千分点。
    pub change_progress_cost_milli: i64,
    /// 年基础改革进度，千分点/年。
    pub yearly_base_progress_milli: i64,
    /// `GOVERNMENT_REFORM_HISTORIC_AUTONOMY` 的原始千分位保留值。
    pub historic_autonomy_permille: i64,
    /// 公式策略，随内容指纹一起生效。
    pub strategy: GovernmentProgressPolicy,
}

impl Default for GovernmentProgressRules {
    fn default() -> Self {
        Self {
            base_cost_milli: DEFAULT_BASE_COST_MILLI,
            cost_increase_milli: DEFAULT_COST_INCREASE_MILLI,
            change_progress_cost_milli: DEFAULT_CHANGE_PROGRESS_COST_MILLI,
            yearly_base_progress_milli: DEFAULT_YEARLY_BASE_PROGRESS_MILLI,
            historic_autonomy_permille: DEFAULT_HISTORIC_AUTONOMY_PERMILLE,
            strategy: GovernmentProgressPolicy::default(),
        }
    }
}

fn default_base_rank_value() -> u8 {
    1
}

/// 公开可见的当前政府：政体、历史等级、每层槽位与兼容旧制项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentPublic {
    pub kind: String,
    /// 历史国家等级；固定等级覆盖只影响有效等级，不改写这个值。
    #[serde(default = "default_base_rank_value")]
    pub base_rank: u8,
    /// 按当前政体层数排列的已选项，最多每层一项。
    #[serde(default)]
    pub slots: Vec<Option<String>>,
    /// 旧制改革占用首层位置，与现代首槽互斥。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy: Option<String>,
}

impl GovernmentPublic {
    /// 按层序返回生效的槽内项；兼容旧制参与首层位置。
    pub fn selected_reforms(&self) -> Vec<&str> {
        let mut selected = Vec::new();
        if let Some(legacy) = self.legacy.as_deref() {
            selected.push(legacy);
        }
        for (index, slot) in self.slots.iter().enumerate() {
            if index == 0 && self.legacy.is_some() {
                continue;
            }
            if let Some(id) = slot.as_deref()
                && !selected.contains(&id)
            {
                selected.push(id);
            }
        }
        selected
    }

    /// 从第一层起连续有项的层数；旧制占首层作兼容，遇首个空位停止。
    pub fn reform_level(&self) -> usize {
        let mut level = 0;
        for index in 0..self.slots.len() {
            let filled = (index == 0 && self.legacy.is_some())
                || self.slots.get(index).and_then(Option::as_ref).is_some();
            if !filled {
                break;
            }
            level += 1;
        }
        level
    }

    pub fn tier_count(&self) -> usize {
        self.slots.len()
    }

    pub fn has_selected(&self, id: &str) -> bool {
        self.legacy.as_deref() == Some(id)
            || self.slots.iter().flatten().any(|selected| selected == id)
    }
}

/// 私有政府履历：国家曾经、许可、已开放层与进度余数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentHistory {
    /// 当前、已移除和过去政体中曾采用过的改革（含基础项与兼容旧制项）。
    #[serde(default)]
    pub ever: BTreeSet<String>,
    /// 仅由明确授权写入的永久许可。
    #[serde(default)]
    pub unlocked: BTreeSet<String>,
    /// 当前政体中已开放的层键（按 `ReformTier.name`）。
    #[serde(default)]
    pub opened: BTreeSet<String>,
    /// 进度余数，始终位于 `[0, 12 × 1000)`。
    #[serde(default)]
    pub remainder: i64,
}

/// 默认基础等级：内容载入等级 2 时采用中间等级 2，否则为 1。
pub fn default_base_rank(rules: &GovernmentRules) -> u8 {
    if rules.ranks.contains_key(&2) { 2 } else { 1 }
}

/// 从基础改革到当前层，按声明顺序取最后一个正的固定等级。
pub fn effective_rank_for(rules: &GovernmentRules, government: &GovernmentPublic) -> u8 {
    let mut rank = if government.base_rank == 0 {
        default_base_rank(rules)
    } else {
        government.base_rank
    };
    let mut layers: Vec<&str> = Vec::new();
    if let Some(def) = rules.government(&government.kind)
        && let Some(base) = def.basic_reform.as_deref()
    {
        layers.push(base);
    }
    layers.extend(government.selected_reforms());
    let mut seen = BTreeSet::new();
    for id in layers {
        if !seen.insert(id) {
            continue;
        }
        if let Some(reform) = rules.reform(id)
            && let Some(fixed) = reform.fixed_rank.filter(|fixed| *fixed > 0)
        {
            rank = fixed;
        }
    }
    rank
}

/// 按当前状态构造一份最小、自洽的履历，用于旧档兼容回填与缺失行兜底。
pub fn default_government_history(
    rules: &GovernmentRules,
    government: &GovernmentPublic,
) -> GovernmentHistory {
    let mut history = GovernmentHistory::default();
    let def = rules.government(&government.kind);
    if let Some(def) = def {
        if let Some(base) = def.basic_reform.as_deref()
            && rules.reform(base).is_some()
        {
            history.ever.insert(base.to_owned());
        }
        if let Some(first) = def.tiers.first() {
            history.opened.insert(first.name.clone());
        }
    }
    if let Some(legacy) = government.legacy.as_deref() {
        if rules.reform(legacy).is_some() {
            history.ever.insert(legacy.to_owned());
        }
        if let Some(first) = def.and_then(|def| def.tiers.first()) {
            history.opened.insert(first.name.clone());
        }
    }
    for (index, slot) in government.slots.iter().enumerate() {
        let Some(id) = slot.as_deref() else {
            continue;
        };
        if rules.reform(id).is_some() {
            history.ever.insert(id.to_owned());
        }
        if let Some(tier) = def.and_then(|def| def.tiers.get(index)) {
            history.opened.insert(tier.name.clone());
        }
    }
    history
}

/// 历史文件中的一条政府操作，按出现顺序重放。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GovernmentHistoryOp {
    SetGovernment(String),
    SetRank(u8),
    AddReform(String),
    RemoveReform(String),
}

/// 重放中未解析输入的结构化原因；不携带脚本条件或私有参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GovernmentReplayIssueKind {
    UnknownGovernment {
        government: String,
    },
    UnknownReform {
        reform: String,
    },
    AmbiguousReform {
        reform: String,
    },
    ReformNotInGovernment {
        reform: String,
        government: String,
    },
    ReformWithoutGovernment {
        reform: String,
    },
    ExclusiveConflict {
        reform: String,
        conflicts_with: String,
    },
    InvalidRank {
        rank: u8,
    },
}

impl GovernmentReplayIssueKind {
    pub fn message(&self) -> String {
        match self {
            Self::UnknownGovernment { government } => {
                format!("unknown government '{government}'")
            }
            Self::UnknownReform { reform } => format!("unknown reform '{reform}'"),
            Self::AmbiguousReform { reform } => {
                format!("reform '{reform}' maps to more than one tier")
            }
            Self::ReformNotInGovernment { reform, government } => {
                format!("reform '{reform}' is not declared for government '{government}'")
            }
            Self::ReformWithoutGovernment { reform } => {
                format!("reform '{reform}' appears before any recognised government")
            }
            Self::ExclusiveConflict {
                reform,
                conflicts_with,
            } => format!("reform '{reform}' conflicts with '{conflicts_with}'"),
            Self::InvalidRank { rank } => format!("invalid government rank {rank}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentReplayIssue {
    pub index: usize,
    pub op: GovernmentHistoryOp,
    pub kind: GovernmentReplayIssueKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GovernmentReplay {
    pub government: Option<GovernmentPublic>,
    pub history: Option<GovernmentHistory>,
    pub issues: Vec<GovernmentReplayIssue>,
}

/// 重放历史操作：根块与日期块顺序、覆盖、待解析改革和政体替换。
pub fn replay_government_history(
    rules: &GovernmentRules,
    ops: &[GovernmentHistoryOp],
) -> GovernmentReplay {
    let mut state = ReplayState {
        rules,
        government: None,
        history: None,
        rank: None,
        pending: Vec::new(),
        issues: Vec::new(),
    };
    for (index, op) in ops.iter().enumerate() {
        state.apply_op(index, op);
    }
    for (index, op) in std::mem::take(&mut state.pending) {
        let reform = match &op {
            GovernmentHistoryOp::AddReform(reform) | GovernmentHistoryOp::RemoveReform(reform) => {
                reform.clone()
            }
            GovernmentHistoryOp::SetGovernment(kind) => kind.clone(),
            GovernmentHistoryOp::SetRank(rank) => rank.to_string(),
        };
        state.push_issue(
            index,
            op.clone(),
            GovernmentReplayIssueKind::ReformWithoutGovernment { reform },
        );
    }
    let ReplayState {
        government,
        history,
        issues,
        ..
    } = state;
    let history = match (government.as_ref(), history) {
        (Some(government), Some(mut history)) => {
            if let Some(def) = rules.government(&government.kind) {
                if let Some(base) = def.basic_reform.as_deref()
                    && rules.reform(base).is_some()
                {
                    history.ever.insert(base.to_owned());
                }
                if let Some(first) = def.tiers.first() {
                    history.opened.insert(first.name.clone());
                }
                for (index, slot) in government.slots.iter().enumerate() {
                    if let Some(id) = slot.as_deref() {
                        if rules.reform(id).is_some() {
                            history.ever.insert(id.to_owned());
                        }
                        if let Some(tier) = def.tiers.get(index) {
                            history.opened.insert(tier.name.clone());
                        }
                    }
                }
                if let Some(legacy) = government.legacy.as_deref() {
                    if rules.reform(legacy).is_some() {
                        history.ever.insert(legacy.to_owned());
                    }
                    if let Some(first) = def.tiers.first() {
                        history.opened.insert(first.name.clone());
                    }
                }
            }
            Some(history)
        }
        _ => None,
    };
    GovernmentReplay {
        government,
        history,
        issues,
    }
}

struct ReplayState<'a> {
    rules: &'a GovernmentRules,
    government: Option<GovernmentPublic>,
    history: Option<GovernmentHistory>,
    rank: Option<u8>,
    pending: Vec<(usize, GovernmentHistoryOp)>,
    issues: Vec<GovernmentReplayIssue>,
}

impl ReplayState<'_> {
    fn push_issue(
        &mut self,
        index: usize,
        op: GovernmentHistoryOp,
        kind: GovernmentReplayIssueKind,
    ) {
        self.issues.push(GovernmentReplayIssue { index, op, kind });
    }

    fn apply_op(&mut self, index: usize, op: &GovernmentHistoryOp) {
        match op {
            GovernmentHistoryOp::SetGovernment(kind) => self.set_government(index, kind),
            GovernmentHistoryOp::SetRank(rank) => {
                if *rank == 0 {
                    self.push_issue(
                        index,
                        op.clone(),
                        GovernmentReplayIssueKind::InvalidRank { rank: *rank },
                    );
                    return;
                }
                self.rank = Some(*rank);
                if let Some(government) = &mut self.government {
                    government.base_rank = *rank;
                }
            }
            GovernmentHistoryOp::AddReform(id) => {
                if self.government.is_none() {
                    self.pending.push((index, op.clone()));
                    return;
                }
                self.select_reform(index, id);
            }
            GovernmentHistoryOp::RemoveReform(id) => {
                if self.government.is_none() {
                    self.pending.push((index, op.clone()));
                    return;
                }
                self.remove_reform(index, id);
            }
        }
    }

    fn set_government(&mut self, index: usize, kind: &str) {
        let rules = self.rules;
        let (modern, mapped_legacy) = if rules.government(kind).is_some() {
            (kind.to_owned(), None)
        } else if let Some(mapping) = rules.pre_dharma(kind) {
            (
                mapping.government.clone(),
                Some(mapping.legacy_government.clone()),
            )
        } else {
            self.push_issue(
                index,
                GovernmentHistoryOp::SetGovernment(kind.to_owned()),
                GovernmentReplayIssueKind::UnknownGovernment {
                    government: kind.to_owned(),
                },
            );
            self.government = None;
            return;
        };
        if self
            .government
            .as_ref()
            .is_some_and(|government| government.kind == modern)
        {
            return;
        }
        let Some(def) = rules.government(&modern) else {
            self.push_issue(
                index,
                GovernmentHistoryOp::SetGovernment(kind.to_owned()),
                GovernmentReplayIssueKind::UnknownGovernment { government: modern },
            );
            self.government = None;
            return;
        };
        let base_rank = self.rank.unwrap_or_else(|| default_base_rank(rules));
        let mut government = GovernmentPublic {
            kind: modern.clone(),
            base_rank,
            slots: vec![None; def.tiers.len()],
            legacy: None,
        };
        let mut history = self.history.take().unwrap_or_default();
        history.opened.clear();
        if let Some(base) = def.basic_reform.as_deref()
            && rules.reform(base).is_some()
        {
            history.ever.insert(base.to_owned());
        }
        if let Some(first) = def.tiers.first() {
            history.opened.insert(first.name.clone());
        }
        if let Some(legacy) = mapped_legacy {
            if def.legacy_reforms.iter().any(|id| id == &legacy) && rules.reform(&legacy).is_some()
            {
                government.legacy = Some(legacy.clone());
                history.ever.insert(legacy);
            } else if rules.reform(&legacy).is_none() {
                self.push_issue(
                    index,
                    GovernmentHistoryOp::SetGovernment(kind.to_owned()),
                    GovernmentReplayIssueKind::UnknownReform { reform: legacy },
                );
            } else {
                self.push_issue(
                    index,
                    GovernmentHistoryOp::SetGovernment(kind.to_owned()),
                    GovernmentReplayIssueKind::ReformNotInGovernment {
                        reform: legacy,
                        government: modern.clone(),
                    },
                );
            }
        }
        self.government = Some(government);
        self.history = Some(history);
        let pending = std::mem::take(&mut self.pending);
        for (op_index, op) in pending {
            self.apply_op(op_index, &op);
        }
    }

    fn select_reform(&mut self, index: usize, id: &str) {
        let rules = self.rules;
        let op = GovernmentHistoryOp::AddReform(id.to_owned());
        let Some(government) = self.government.clone() else {
            return;
        };
        let kind = government.kind.clone();
        let Some(def) = rules.government(&kind) else {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::UnknownGovernment { government: kind },
            );
            return;
        };
        if def.basic_reform.as_deref() == Some(id) {
            if rules.reform(id).is_some() {
                if let Some(history) = self.history.as_mut() {
                    history.ever.insert(id.to_owned());
                }
            } else {
                self.push_issue(
                    index,
                    op,
                    GovernmentReplayIssueKind::UnknownReform {
                        reform: id.to_owned(),
                    },
                );
            }
            return;
        }
        if rules.reform(id).is_none() {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::UnknownReform {
                    reform: id.to_owned(),
                },
            );
            return;
        }
        if def.is_ambiguous(id) {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::AmbiguousReform {
                    reform: id.to_owned(),
                },
            );
            return;
        }
        if def.legacy_reforms.iter().any(|legacy| legacy == id) {
            if let Some(conflict) = exclusive_conflict(def, &government, id, 0) {
                self.push_issue(
                    index,
                    op,
                    GovernmentReplayIssueKind::ExclusiveConflict {
                        reform: id.to_owned(),
                        conflicts_with: conflict,
                    },
                );
                return;
            }
            let first_tier = def.tiers.first().map(|tier| tier.name.clone());
            if let Some(government) = self.government.as_mut() {
                government.legacy = Some(id.to_owned());
                if let Some(slot) = government.slots.first_mut() {
                    *slot = None;
                }
            }
            if let Some(history) = self.history.as_mut() {
                history.ever.insert(id.to_owned());
                if let Some(tier) = first_tier {
                    history.opened.insert(tier);
                }
            }
            return;
        }
        let Some(tier) = def.tier_of_reform(id) else {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::ReformNotInGovernment {
                    reform: id.to_owned(),
                    government: kind,
                },
            );
            return;
        };
        if tier >= def.tiers.len() {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::AmbiguousReform {
                    reform: id.to_owned(),
                },
            );
            return;
        }
        if let Some(conflict) = exclusive_conflict(def, &government, id, tier) {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::ExclusiveConflict {
                    reform: id.to_owned(),
                    conflicts_with: conflict,
                },
            );
            return;
        }
        let tier_name = def.tiers[tier].name.clone();
        if let Some(government) = self.government.as_mut() {
            if tier == 0 && government.legacy.is_some() {
                government.legacy = None;
            }
            if let Some(slot) = government.slots.get_mut(tier) {
                *slot = Some(id.to_owned());
            }
        }
        if let Some(history) = self.history.as_mut() {
            history.ever.insert(id.to_owned());
            history.opened.insert(tier_name);
        }
    }

    fn remove_reform(&mut self, index: usize, id: &str) {
        let rules = self.rules;
        let op = GovernmentHistoryOp::RemoveReform(id.to_owned());
        let Some(government) = self.government.as_ref() else {
            return;
        };
        let kind = government.kind.clone();
        let Some(def) = rules.government(&kind) else {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::UnknownGovernment { government: kind },
            );
            return;
        };
        let is_base = def.basic_reform.as_deref() == Some(id);
        if rules.reform(id).is_none() && !is_base {
            self.push_issue(
                index,
                op,
                GovernmentReplayIssueKind::UnknownReform {
                    reform: id.to_owned(),
                },
            );
            return;
        }
        if let Some(government) = self.government.as_mut() {
            if government.legacy.as_deref() == Some(id) {
                government.legacy = None;
            }
            for slot in &mut government.slots {
                if slot.as_deref() == Some(id) {
                    *slot = None;
                }
            }
        }
    }
}

fn exclusive_conflict(
    def: &GovernmentDef,
    government: &GovernmentPublic,
    reform_id: &str,
    tier: usize,
) -> Option<String> {
    let mut selected = BTreeSet::new();
    if tier != 0
        && let Some(legacy) = government.legacy.as_deref()
    {
        selected.insert(legacy);
    }
    for (slot_index, slot) in government.slots.iter().enumerate() {
        if slot_index == tier {
            continue;
        }
        if let Some(id) = slot.as_deref() {
            selected.insert(id);
        }
    }
    for group in &def.exclusive_groups {
        if !group.iter().any(|member| member == reform_id) {
            continue;
        }
        for member in group {
            if member != reform_id && selected.contains(member.as_str()) {
                return Some(member.clone());
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GovernmentProgressError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("country has no active government")]
    NoGovernment,
    #[error("government definition is missing")]
    UnknownGovernment,
    #[error("country owns no active land province")]
    NoLand,
    #[error("invalid government configuration: {0}")]
    InvalidConfiguration(&'static str),
    #[error("stored progress remainder is outside its valid range")]
    InvalidRemainder,
    #[error("government progress arithmetic overflowed")]
    Overflow,
}

impl GovernmentProgressError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "government.unknown_country",
            Self::NoGovernment => "government.no_government",
            Self::UnknownGovernment => "government.unknown_government",
            Self::NoLand => "government.no_land",
            Self::InvalidConfiguration(_) => "government.invalid_cost",
            Self::InvalidRemainder => "government.invalid_remainder",
            Self::Overflow => "government.overflow",
        }
    }
}

/// 进度分项来源，保留到具体修正来源以便解释月增。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GovernmentProgressSource {
    pub key: ModifierKey,
    pub source: ModifierSource,
    pub value: ModifierValue,
}

/// 当月改革进度分项与统一舍入后的年化净额；报价与月结读取同一结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GovernmentProgressBreakdown {
    pub country: String,
    pub balance_milli: i64,
    pub remainder: i64,
    pub yearly_base_progress_milli: i64,
    /// 平均自治（百分数千分位，0..=100000），仅作显示；公式使用精确有理数。
    pub autonomy_average_milli: i64,
    pub autonomy_development_total: u64,
    pub autonomy_simple_average: bool,
    pub growth_permille: i64,
    pub growth_factor_permille: i64,
    pub building_monthly_points: Money,
    pub monthly_flat_points: Money,
    pub monthly_modifier_permille: i64,
    pub monthly_modifier_factor_permille: i64,
    /// 年化净额的百万分点，只在这一步做一次确定性舍入。
    pub annual_net_millionths: i64,
    pub sources: Vec<GovernmentProgressSource>,
}

/// 当前政府修正来源摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GovernmentModifierLine {
    pub source: ModifierSource,
    pub key: ModifierKey,
    pub value: ModifierValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GovernmentSourceSummary {
    pub government_kind: String,
    pub base_reform: Option<String>,
    pub legacy: Option<String>,
    pub slots: Vec<Option<String>>,
    pub effective_rank: u8,
    pub modifiers: Vec<GovernmentModifierLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GovernmentReformAction {
    Select,
    Replace,
    Advance,
    AlreadySelected,
}

/// 只读报价的结构化阻断原因；只使用稳定分类，不携带条件树或脚本参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GovernmentReformBlock {
    UnknownCountry,
    NoGovernment,
    UnknownGovernment,
    UnknownReform,
    NotApplicable,
    LegacyNotSelectable,
    LegacyConversionUnsupported,
    AlreadySelected,
    Hidden,
    Locked,
    ExclusiveConflict,
    PreviousTierRequired,
    NotAllowed,
    UnknownCondition,
    TriggerUnmet,
    InvalidCost,
    Overflow,
    InvalidRemainder,
    NoLand,
    InsufficientProgress,
}

impl GovernmentReformBlock {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::UnknownCountry => "government.unknown_country",
            Self::NoGovernment => "government.no_government",
            Self::UnknownGovernment => "government.unknown_government",
            Self::UnknownReform => "government.unknown_reform",
            Self::NotApplicable => "government.not_applicable",
            Self::LegacyNotSelectable => "government.legacy_not_selectable",
            Self::LegacyConversionUnsupported => "government.legacy_conversion_unsupported",
            Self::AlreadySelected => "government.already_selected",
            Self::Hidden => "government.hidden",
            Self::Locked => "government.locked",
            Self::ExclusiveConflict => "government.exclusive_conflict",
            Self::PreviousTierRequired => "government.previous_tier_required",
            Self::NotAllowed => "government.not_allowed",
            Self::UnknownCondition => "government.unknown_condition",
            Self::TriggerUnmet => "government.trigger_unmet",
            Self::InvalidCost => "government.invalid_cost",
            Self::Overflow => "government.overflow",
            Self::InvalidRemainder => "government.invalid_remainder",
            Self::NoLand => "government.no_land",
            Self::InsufficientProgress => "government.insufficient_progress",
        }
    }
}

/// 只读改革报价；隐藏项不会返回私有条件、未知他国 ID 或原始脚本参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GovernmentReformQuote {
    pub country: String,
    pub reform_id: String,
    pub government_kind: Option<String>,
    pub tier_index: Option<usize>,
    pub tier_key: Option<String>,
    pub replace: Option<String>,
    pub action: Option<GovernmentReformAction>,
    pub cost_milli: Option<i64>,
    pub balance_milli: i64,
    pub affordable: bool,
    pub available: bool,
    pub selected: bool,
    pub hidden: bool,
    pub reason: Option<GovernmentReformBlock>,
    pub expected_government: Option<String>,
    pub expected_current: Option<String>,
    pub expected_cost_milli: Option<i64>,
    pub months_to_afford: Option<u32>,
    pub expected_date: Option<GameDate>,
    pub progress: Option<GovernmentProgressBreakdown>,
    pub sources: Option<GovernmentSourceSummary>,
}

impl GovernmentReformQuote {
    pub fn error_code(&self) -> Option<&'static str> {
        self.reason.map(GovernmentReformBlock::error_code)
    }
}

/// 运行编目溢出的诊断；不进入存档或指纹。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentDiagnostic {
    pub tag: String,
    pub date: GameDate,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedFlag {
    Known(bool),
    Unknown,
}

thread_local! {
    static CONDITIONAL_STACK: RefCell<Vec<(String, usize)>> = const { RefCell::new(Vec::new()) };
}

fn conditional_applies(
    world: &World,
    tag: &str,
    reform_id: &str,
    index: usize,
    conditional: &ReformConditional,
    date: GameDate,
) -> TriBool {
    match conditional.gate {
        ConditionalGate::Dlc(value) => TriBool::from(value),
        ConditionalGate::Unknown => TriBool::Unknown,
        ConditionalGate::Runtime => {
            let key = (reform_id.to_owned(), index);
            let already_active = CONDITIONAL_STACK.with(|stack| {
                let stack = stack.borrow();
                stack.contains(&key)
            });
            if already_active {
                return TriBool::Unknown;
            }
            CONDITIONAL_STACK.with(|stack| stack.borrow_mut().push(key.clone()));
            let result = if world.country(tag).is_some() {
                Evaluator::new(world, date, None)
                    .eval_tri(&ScopeContext::country(tag), &conditional.allow)
            } else {
                TriBool::Unknown
            };
            CONDITIONAL_STACK.with(|stack| {
                let mut stack = stack.borrow_mut();
                if let Some(position) = stack.iter().rposition(|entry| entry == &key) {
                    stack.remove(position);
                }
            });
            result
        }
    }
}

fn push_reform_layer<'a>(
    rules: &'a GovernmentRules,
    id: &str,
    seen: &mut BTreeSet<String>,
    layers: &mut Vec<&'a ReformDef>,
) {
    if seen.insert(id.to_owned())
        && let Some(def) = rules.reform(id)
    {
        layers.push(def);
    }
}

fn add_modifier_value(target: &mut Option<ModifierValue>, value: ModifierValue) {
    match (target.as_mut(), value) {
        (None, value) => *target = Some(value),
        (Some(ModifierValue::Flat(current)), ModifierValue::Flat(next)) => *current += next,
        (Some(ModifierValue::Permille(current)), ModifierValue::Permille(next)) => *current += next,
        (Some(current), next) => *current = next,
    }
}

fn reform_permits_normal_conversion(rules: &GovernmentRules, reform: &ReformDef) -> bool {
    reform
        .permits
        .allow_normal_conversion
        .or_else(|| {
            rules
                .default_reform
                .as_deref()
                .and_then(|id| rules.reform(id))
                .and_then(|defaults| defaults.permits.allow_normal_conversion)
        })
        .unwrap_or(true)
}

fn current_tier_occupant(government: &GovernmentPublic, tier: usize) -> Option<String> {
    if tier == 0 {
        return government
            .legacy
            .clone()
            .or_else(|| government.slots.first().cloned().flatten());
    }
    government.slots.get(tier).cloned().flatten()
}

fn previous_tiers_filled(government: &GovernmentPublic, tier: usize) -> bool {
    (0..tier).all(|index| {
        if index == 0 && government.legacy.is_some() {
            return true;
        }
        government
            .slots
            .get(index)
            .is_some_and(|slot| slot.is_some())
    })
}

fn quote_exclusive_ok(
    def: &GovernmentDef,
    government: &GovernmentPublic,
    reform_id: &str,
    tier: usize,
) -> bool {
    let mut selected = BTreeSet::new();
    if tier != 0
        && let Some(legacy) = government.legacy.as_deref()
    {
        selected.insert(legacy.to_owned());
    }
    for (index, slot) in government.slots.iter().enumerate() {
        if index == tier {
            continue;
        }
        if let Some(id) = slot.as_deref() {
            selected.insert(id.to_owned());
        }
    }
    for group in &def.exclusive_groups {
        if !group.iter().any(|member| member == reform_id) {
            continue;
        }
        if group
            .iter()
            .any(|member| member != reform_id && selected.contains(member))
        {
            return false;
        }
    }
    true
}

fn positive_colonial_requirement(expression: &TriggerExpr) -> bool {
    match expression {
        TriggerExpr::IsColonialNation => true,
        TriggerExpr::Not(_) => false,
        TriggerExpr::And(terms) | TriggerExpr::Or(terms) => {
            terms.iter().any(positive_colonial_requirement)
        }
        TriggerExpr::TriggerIf { limit, body } => {
            positive_colonial_requirement(limit) || positive_colonial_requirement(body)
        }
        TriggerExpr::Scope(_, body)
        | TriggerExpr::GeoScope { body, .. }
        | TriggerExpr::CountOwned { body, .. }
        | TriggerExpr::NumOfOwnedProvincesWith { body, .. }
        | TriggerExpr::InstitutionOrigin(_, body)
        | TriggerExpr::AnyElector(body)
        | TriggerExpr::AllStateProvince(body)
        | TriggerExpr::AllSubjectCountry(body)
        | TriggerExpr::AnyOwnedProvince(body)
        | TriggerExpr::AllOwnedProvince(body)
        | TriggerExpr::AnyCountry(body)
        | TriggerExpr::AllCountry(body)
        | TriggerExpr::AnyNeighborCountry(body)
        | TriggerExpr::AllNeighborCountry(body)
        | TriggerExpr::AnyNeighborProvince(body)
        | TriggerExpr::AnySubjectCountry(body)
        | TriggerExpr::AnyFriendlyCoastBorderProvince(body) => positive_colonial_requirement(body),
        _ => false,
    }
}

fn reduce_fraction(numerator: &mut i128, denominator: &mut i128) {
    if *numerator == 0 {
        *denominator = 1;
        return;
    }
    if *denominator < 0 {
        *numerator = -*numerator;
        *denominator = -*denominator;
    }
    let mut a = numerator.unsigned_abs();
    let mut b = denominator.unsigned_abs();
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    if a > 1
        && let Ok(divisor) = i128::try_from(a)
    {
        *numerator /= divisor;
        *denominator /= divisor;
    }
}

fn decimal_micro_ratio(value: Money) -> Option<(i128, i128)> {
    let mut mantissa = value.mantissa();
    let mut scale = value.scale();
    if mantissa == 0 {
        return Some((0, 1));
    }
    while scale > 0 && mantissa % 10 == 0 {
        mantissa /= 10;
        scale -= 1;
    }
    if scale <= 6 {
        let factor = 10i128.checked_pow(6 - scale)?;
        Some((mantissa.checked_mul(factor)?, 1))
    } else {
        let factor = 10i128.checked_pow(scale - 6)?;
        Some((mantissa, factor))
    }
}

fn round_div(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator == 0 {
        return None;
    }
    let (numerator, denominator) = if denominator < 0 {
        (numerator.checked_neg()?, denominator.checked_neg()?)
    } else {
        (numerator, denominator)
    };
    let negative = numerator < 0;
    let absolute = numerator.checked_abs()?;
    let quotient = absolute.checked_div(denominator)?;
    let remainder = absolute.checked_rem(denominator)?;
    let rounded = if remainder.checked_mul(2)? >= denominator {
        quotient.checked_add(1)?
    } else {
        quotient
    };
    Some(if negative {
        rounded.checked_neg()?
    } else {
        rounded
    })
}

fn projected_months(
    balance_milli: i64,
    remainder: i64,
    cost_milli: i64,
    annual_net_millionths: i64,
) -> Option<u32> {
    if cost_milli <= balance_milli {
        return Some(0);
    }
    if annual_net_millionths <= 0 {
        return None;
    }
    let denominator = i128::from(REFORM_PROGRESS_REMAINDER_DENOMINATOR);
    let current = i128::from(balance_milli)
        .checked_mul(denominator)?
        .checked_add(i128::from(remainder))?;
    let target = i128::from(cost_milli).checked_mul(denominator)?;
    let needed = target.checked_sub(current)?;
    if needed <= 0 {
        return Some(0);
    }
    let rate = i128::from(annual_net_millionths);
    let months = needed.checked_add(rate - 1)?.checked_div(rate)?;
    u32::try_from(months).ok()
}

fn expected_date_after_months(date: GameDate, months: u32) -> Option<GameDate> {
    let first_of_month = GameDate::new(date.year(), date.month(), 1)?;
    first_of_month.checked_add_months(months)
}

/// 权威世界政府运行态的结构不变量违例；只供校验、工具与测试读取。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GovernmentInvariantViolation {
    UnknownGovernment {
        tag: String,
        government: String,
    },
    UnknownReform {
        tag: String,
        reform: String,
    },
    MissingHistory {
        tag: String,
    },
    OrphanHistory {
        tag: String,
    },
    HistoryForUnknownCountry {
        tag: String,
    },
    ProgressWithoutGovernment {
        tag: String,
    },
    NegativeProgress {
        tag: String,
    },
    InvalidRemainder {
        tag: String,
        remainder: i64,
    },
    SlotCount {
        tag: String,
        expected: usize,
        actual: usize,
    },
    SlotWrongTier {
        tag: String,
        tier_index: usize,
        reform: String,
    },
    LegacyConflict {
        tag: String,
        legacy: String,
    },
    SlotOpenedMissing {
        tag: String,
        tier: String,
    },
    FirstTierNotOpened {
        tag: String,
        tier: String,
    },
    CurrentEverMissing {
        tag: String,
        reform: String,
    },
    UnknownUnlocked {
        tag: String,
        reform: String,
    },
    DuplicateSelected {
        tag: String,
        reform: String,
    },
}

impl World {
    pub fn government_rules(&self) -> &GovernmentRules {
        &self.script_catalog.government_rules
    }

    /// 测试与轻量装配入口：把正式政府规则写入共享目录，不复制内容指纹。
    pub fn with_government_rules(mut self, rules: GovernmentRules) -> Self {
        Arc::make_mut(&mut self.script_catalog).government_rules = rules;
        self
    }

    pub fn with_government_history(mut self, history: BTreeMap<String, GovernmentHistory>) -> Self {
        self.government_history = history;
        self
    }

    pub fn with_government_progress_rules(mut self, rules: GovernmentProgressRules) -> Self {
        self.government_progress_rules = rules;
        self
    }

    pub fn government_progress_rules(&self) -> &GovernmentProgressRules {
        &self.government_progress_rules
    }

    pub fn has_government_content(&self) -> bool {
        !self.government_rules().governments.is_empty()
    }

    pub fn government(&self, tag: &str) -> Option<&GovernmentPublic> {
        self.country(tag)?.government.as_ref()
    }

    pub fn government_histories(&self) -> &BTreeMap<String, GovernmentHistory> {
        &self.government_history
    }

    pub fn government_history(&self, tag: &str) -> Option<&GovernmentHistory> {
        self.government_history.get(tag)
    }

    pub fn government_diagnostics(&self) -> &[GovernmentDiagnostic] {
        &self.government_diagnostics
    }

    pub fn effective_rank(&self, tag: &str) -> Option<u8> {
        let government = self.government(tag)?;
        Some(effective_rank_for(self.government_rules(), government))
    }

    pub fn reform_level(&self, tag: &str) -> Option<usize> {
        Some(self.government(tag)?.reform_level())
    }

    pub fn has_reform(&self, tag: &str, id: &str) -> Option<bool> {
        self.country(tag)?;
        if !self.has_government_content() {
            return self
                .institution_rules()
                .reforms
                .get(tag)
                .map(|ids| ids.iter().any(|reform| reform == id));
        }
        let Some(government) = self.government(tag) else {
            return Some(false);
        };
        let rules = self.government_rules();
        let base = rules
            .government(&government.kind)
            .and_then(|def| def.basic_reform.as_deref());
        Some(base == Some(id) || government.has_selected(id))
    }

    pub fn have_had_reform(&self, tag: &str, id: &str) -> Option<bool> {
        self.country(tag)?;
        if !self.has_government_content() {
            return self
                .institution_rules()
                .reforms
                .get(tag)
                .map(|ids| ids.iter().any(|reform| reform == id));
        }
        if let Some(history) = self.government_history.get(tag) {
            return Some(history.ever.contains(id));
        }
        // 旧档迁移捕获完整履历前，当前项按“已曾采用”保守回退。
        let Some(government) = self.government(tag) else {
            return Some(false);
        };
        let base = self
            .government_rules()
            .government(&government.kind)
            .and_then(|def| def.basic_reform.as_deref());
        Some(base == Some(id) || government.has_selected(id))
    }

    pub fn has_attribute(&self, tag: &str, name: &str) -> Option<bool> {
        self.country(tag)?;
        if !self.has_government_content() {
            return Some(
                self.government_attributes
                    .get(tag)
                    .is_some_and(|set| set.contains(name)),
            );
        }
        let state = self.resolve_government_attribute(tag, name, self.government_eval_date())?;
        match state {
            ResolvedFlag::Unknown => None,
            ResolvedFlag::Known(true) => Some(true),
            ResolvedFlag::Known(false) => self.government_attribute_known(name).then_some(false),
        }
    }

    pub fn has_ability(&self, tag: &str, ability: &str) -> Option<bool> {
        self.country(tag)?;
        if !self.has_government_content() {
            return Some(false);
        }
        let Some(government) = self.government(tag) else {
            return Some(false);
        };
        if self
            .government_rules()
            .government(&government.kind)
            .is_none()
        {
            return Some(false);
        }
        let date = self.government_eval_date();
        let mut granted = false;
        let mut unknown = false;
        for reform in self.government_reform_layers(government) {
            if reform
                .government_abilities
                .iter()
                .any(|declared| declared == ability)
            {
                granted = true;
            }
            for (index, conditional) in reform.conditionals.iter().enumerate() {
                if !conditional
                    .government_abilities
                    .iter()
                    .any(|declared| declared == ability)
                {
                    continue;
                }
                match conditional_applies(self, tag, &reform.id, index, conditional, date) {
                    TriBool::True => granted = true,
                    TriBool::False => {}
                    TriBool::Unknown => unknown = true,
                }
            }
        }
        if granted {
            Some(true)
        } else if unknown {
            None
        } else {
            Some(false)
        }
    }

    pub fn has_disabled_estate(&self, tag: &str, estate_id: &str) -> Option<bool> {
        self.country(tag)?;
        if !self.has_government_content() {
            return Some(
                self.country_disabled_estates
                    .get(tag)
                    .is_some_and(|set| set.contains(estate_id)),
            );
        }
        let name = format!("disables_{estate_id}");
        let state = self.resolve_government_attribute(tag, &name, self.government_eval_date())?;
        match state {
            ResolvedFlag::Known(value) => Some(value),
            ResolvedFlag::Unknown => None,
        }
    }

    pub fn government_flag(&self, tag: &str, key: &str) -> Option<bool> {
        self.government_flag_at(tag, key, self.government_eval_date())
    }

    pub fn government_flag_at(&self, tag: &str, key: &str, date: GameDate) -> Option<bool> {
        self.country(tag)?;
        ReformFlags::default().declared(key)?;
        if !self.has_government_content() {
            return None;
        }
        let Some(government) = self.government(tag) else {
            return Some(false);
        };
        self.government_rules().government(&government.kind)?;
        match self.resolve_government_flag_state(government, key, tag, date) {
            ResolvedFlag::Known(value) => Some(value),
            ResolvedFlag::Unknown => None,
        }
    }

    pub(crate) fn government_eval_date(&self) -> GameDate {
        self.modifier_date
            .unwrap_or_else(|| GameDate::new(1, 1, 1).unwrap())
    }

    fn government_attribute_known(&self, name: &str) -> bool {
        let known = &self.estate_rules.known_government_attributes;
        if known.contains(name) {
            return true;
        }
        if matches!(
            name,
            "is_nomad"
                | "is_colonial_nation"
                | "is_pirate_republic_reform"
                | "has_halved_absolutism_reduction_gov"
        ) || [
            "disables_estate_",
            "enables_estate_",
            "has_enabled_estate_",
            "has_unlocked_estate_",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        {
            return true;
        }
        if !known.is_empty() {
            return false;
        }
        let rules = self.government_rules();
        rules.reforms.values().any(|reform| {
            reform.custom_attributes.iter().any(|(key, _)| key == name)
                || reform.conditionals.iter().any(|conditional| {
                    conditional
                        .custom_attributes
                        .iter()
                        .any(|(key, _)| key == name)
                })
        })
    }

    fn government_reform_layers<'a>(&'a self, government: &GovernmentPublic) -> Vec<&'a ReformDef> {
        let rules: &'a GovernmentRules = self.government_rules();
        let mut layers = Vec::new();
        let mut seen = BTreeSet::new();
        if let Some(id) = rules.default_reform.as_deref() {
            push_reform_layer(rules, id, &mut seen, &mut layers);
        }
        if let Some(id) = rules
            .government(&government.kind)
            .and_then(|def| def.basic_reform.as_deref())
        {
            push_reform_layer(rules, id, &mut seen, &mut layers);
        }
        for id in government.selected_reforms() {
            push_reform_layer(rules, id, &mut seen, &mut layers);
        }
        layers
    }

    fn government_modifier_layers<'a>(
        &'a self,
        government: &GovernmentPublic,
    ) -> Vec<&'a ReformDef> {
        let rules: &'a GovernmentRules = self.government_rules();
        let mut layers = Vec::new();
        let mut seen = BTreeSet::new();
        if let Some(id) = rules.default_reform.as_deref() {
            push_reform_layer(rules, id, &mut seen, &mut layers);
        }
        if let Some(id) = rules
            .government(&government.kind)
            .and_then(|def| def.basic_reform.as_deref())
        {
            push_reform_layer(rules, id, &mut seen, &mut layers);
        }
        for id in government.selected_reforms() {
            push_reform_layer(rules, id, &mut seen, &mut layers);
        }
        layers
    }

    fn resolve_government_flag_state(
        &self,
        government: &GovernmentPublic,
        key: &str,
        tag: &str,
        date: GameDate,
    ) -> ResolvedFlag {
        let mut state = ResolvedFlag::Known(false);
        for reform in self.government_reform_layers(government) {
            if let Some(value) = reform.flags.declared(key).flatten() {
                state = ResolvedFlag::Known(value);
            }
            for (index, conditional) in reform.conditionals.iter().enumerate() {
                let Some(value) = conditional.flags.declared(key).flatten() else {
                    continue;
                };
                match conditional_applies(self, tag, &reform.id, index, conditional, date) {
                    TriBool::True => state = ResolvedFlag::Known(value),
                    TriBool::False => {}
                    TriBool::Unknown => state = ResolvedFlag::Unknown,
                }
            }
        }
        state
    }

    fn resolve_government_attribute(
        &self,
        tag: &str,
        name: &str,
        date: GameDate,
    ) -> Option<ResolvedFlag> {
        let country = self.country(tag)?;
        if self.government_rules().governments.is_empty() {
            return None;
        }
        let Some(government) = country.government.as_ref() else {
            return Some(ResolvedFlag::Known(false));
        };
        if self
            .government_rules()
            .government(&government.kind)
            .is_none()
        {
            return Some(ResolvedFlag::Known(false));
        }
        let mut state = ResolvedFlag::Known(false);
        for reform in self.government_reform_layers(government) {
            for (key, value) in &reform.custom_attributes {
                if key == name {
                    state = ResolvedFlag::Known(*value);
                }
            }
            for (index, conditional) in reform.conditionals.iter().enumerate() {
                let mut value = None;
                for (key, declared) in &conditional.custom_attributes {
                    if key == name {
                        value = Some(*declared);
                    }
                }
                let Some(value) = value else {
                    continue;
                };
                match conditional_applies(self, tag, &reform.id, index, conditional, date) {
                    TriBool::True => state = ResolvedFlag::Known(value),
                    TriBool::False => {}
                    TriBool::Unknown => state = ResolvedFlag::Unknown,
                }
            }
        }
        if name == "is_nomad" {
            let flag = self.resolve_government_flag_state(government, "nomad", tag, date);
            state = match (state, flag) {
                (ResolvedFlag::Known(true), _) | (_, ResolvedFlag::Known(true)) => {
                    ResolvedFlag::Known(true)
                }
                (ResolvedFlag::Unknown, _) | (_, ResolvedFlag::Unknown) => ResolvedFlag::Unknown,
                (ResolvedFlag::Known(value), ResolvedFlag::Known(_)) => ResolvedFlag::Known(value),
            };
        }
        Some(state)
    }

    pub(crate) fn collect_government_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let rules = self.government_rules();
        if rules.governments.is_empty() {
            return;
        }
        let Some(government) = self
            .country(tag)
            .and_then(|country| country.government.as_ref())
        else {
            return;
        };
        if rules.government(&government.kind).is_none() {
            return;
        }
        let date = self.government_eval_date();
        for reform in self.government_modifier_layers(government) {
            let mut value = None;
            for &(declared_key, declared) in &reform.modifiers {
                if declared_key == key {
                    add_modifier_value(&mut value, declared);
                }
            }
            for (index, conditional) in reform.conditionals.iter().enumerate() {
                if !conditional.modifiers.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                if conditional_applies(self, tag, &reform.id, index, conditional, date)
                    == TriBool::True
                {
                    for &(declared_key, declared) in &conditional.modifiers {
                        if declared_key == key {
                            add_modifier_value(&mut value, declared);
                        }
                    }
                }
            }
            if let Some(value) = value {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::GovernmentReform {
                        id: reform.id.clone(),
                    },
                    value,
                });
            }
        }
        let rank = effective_rank_for(rules, government);
        let mut total = None;
        for &(rank_key, rank_value) in rules.rank_modifiers(rank) {
            if rank_key == key {
                add_modifier_value(&mut total, rank_value);
            }
        }
        if let Some(value) = total {
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::GovernmentRank { rank },
                value,
            });
        }
    }

    fn building_reform_progress(&self, tag: &str) -> ModifierBreakdown {
        let mut modifiers = ModifierAccumulator::new(ModifierKey::MonthlyReformProgressBuilding);
        for id in self.owned_land_provinces(tag) {
            let Some(province) = self.provinces.get(&id) else {
                continue;
            };
            for building in &province.buildings {
                let Some(&value) = self.buildings.get(building).and_then(|definition| {
                    definition
                        .modifiers
                        .get(&ModifierKey::MonthlyReformProgressBuilding)
                }) else {
                    continue;
                };
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Building {
                        id: building.clone(),
                    },
                    value,
                });
            }
        }
        modifiers.finish()
    }

    pub fn reform_progress_breakdown(
        &self,
        tag: &str,
    ) -> Result<GovernmentProgressBreakdown, GovernmentProgressError> {
        let country = self
            .country(tag)
            .ok_or(GovernmentProgressError::UnknownCountry)?;
        let government = country
            .government
            .as_ref()
            .ok_or(GovernmentProgressError::NoGovernment)?;
        if !self.has_government_content() {
            return Err(GovernmentProgressError::NoGovernment);
        }
        let rules = self.government_rules();
        if rules.government(&government.kind).is_none() {
            return Err(GovernmentProgressError::UnknownGovernment);
        }
        let config = &self.government_progress_rules;
        if config.yearly_base_progress_milli < 0 {
            return Err(GovernmentProgressError::InvalidConfiguration(
                "yearly_base_progress_milli",
            ));
        }
        if country.reform_progress_milli < 0 {
            return Err(GovernmentProgressError::InvalidConfiguration(
                "reform_progress_milli",
            ));
        }
        let denominator = REFORM_PROGRESS_REMAINDER_DENOMINATOR;
        let remainder = self
            .government_history
            .get(tag)
            .map_or(0, |history| history.remainder);
        if !(0..denominator).contains(&remainder) {
            return Err(GovernmentProgressError::InvalidRemainder);
        }

        let mut development_total: u64 = 0;
        let mut autonomy_dev_sum: i128 = 0;
        let mut autonomy_sum: i128 = 0;
        let mut province_count: u64 = 0;
        for id in self.owned_land_provinces(tag) {
            let Some(province) = self.province(id) else {
                continue;
            };
            let Some(autonomy) = self.province_effective_autonomy_milli(id) else {
                continue;
            };
            let development = province.development.total().unwrap_or(0);
            development_total = development_total
                .checked_add(development)
                .ok_or(GovernmentProgressError::Overflow)?;
            autonomy_dev_sum = autonomy_dev_sum
                .checked_add(
                    i128::from(development)
                        .checked_mul(i128::from(autonomy))
                        .ok_or(GovernmentProgressError::Overflow)?,
                )
                .ok_or(GovernmentProgressError::Overflow)?;
            autonomy_sum = autonomy_sum
                .checked_add(i128::from(autonomy))
                .ok_or(GovernmentProgressError::Overflow)?;
            province_count = province_count
                .checked_add(1)
                .ok_or(GovernmentProgressError::Overflow)?;
        }
        if province_count == 0 {
            return Err(GovernmentProgressError::NoLand);
        }
        let (mut autonomy_num, mut autonomy_den, average_milli, simple_average) =
            if development_total > 0 {
                let average = autonomy_dev_sum
                    .checked_div(i128::from(development_total))
                    .ok_or(GovernmentProgressError::Overflow)?;
                (
                    autonomy_dev_sum,
                    i128::from(development_total)
                        .checked_mul(100_000)
                        .ok_or(GovernmentProgressError::Overflow)?,
                    average,
                    false,
                )
            } else {
                let average = autonomy_sum
                    .checked_div(i128::from(province_count))
                    .ok_or(GovernmentProgressError::Overflow)?;
                (
                    autonomy_sum,
                    i128::from(province_count)
                        .checked_mul(100_000)
                        .ok_or(GovernmentProgressError::Overflow)?,
                    average,
                    true,
                )
            };
        if autonomy_num < 0 || autonomy_num > autonomy_den {
            return Err(GovernmentProgressError::InvalidConfiguration("autonomy"));
        }
        reduce_fraction(&mut autonomy_num, &mut autonomy_den);
        let autonomy_average_milli =
            i64::try_from(average_milli).map_err(|_| GovernmentProgressError::Overflow)?;

        let growth = self
            .country_modifier_breakdown(tag, ModifierKey::ReformProgressGrowth)
            .ok_or(GovernmentProgressError::UnknownCountry)?;
        let growth_permille = growth.permille_total;
        let growth_factor = 1_000i128
            .checked_add(i128::from(growth_permille))
            .ok_or(GovernmentProgressError::Overflow)?
            .max(0);

        let buildings = self.building_reform_progress(tag);
        let monthly_flat = self
            .country_modifier_breakdown(tag, ModifierKey::MonthlyReformProgress)
            .ok_or(GovernmentProgressError::UnknownCountry)?;
        let monthly_modifier = self
            .country_modifier_breakdown(tag, ModifierKey::MonthlyReformProgressModifier)
            .ok_or(GovernmentProgressError::UnknownCountry)?;
        let modifier_permille = monthly_modifier.permille_total;
        let modifier_factor = 1_000i128
            .checked_add(i128::from(modifier_permille))
            .ok_or(GovernmentProgressError::Overflow)?
            .max(0);

        // 统一以百万分点/月的有理数组合，只在年化输出处舍入一次。
        let (mut year_num, mut year_den) =
            decimal_micro_ratio(Money::new(config.yearly_base_progress_milli, 3))
                .ok_or(GovernmentProgressError::Overflow)?;
        reduce_fraction(&mut year_num, &mut year_den);
        let mut base_num = year_num
            .checked_mul(autonomy_den)
            .ok_or(GovernmentProgressError::Overflow)?;
        let mut base_den = year_den
            .checked_mul(12)
            .and_then(|value| value.checked_mul(autonomy_den.checked_add(autonomy_num)?))
            .ok_or(GovernmentProgressError::Overflow)?;
        reduce_fraction(&mut base_num, &mut base_den);

        let (building_num, building_den) =
            decimal_micro_ratio(buildings.flat_total).ok_or(GovernmentProgressError::Overflow)?;
        let (monthly_num, monthly_den) = decimal_micro_ratio(monthly_flat.flat_total)
            .ok_or(GovernmentProgressError::Overflow)?;
        let mut fixed_num = building_num
            .checked_mul(monthly_den)
            .and_then(|left| {
                monthly_num
                    .checked_mul(building_den)
                    .and_then(|right| left.checked_add(right))
            })
            .ok_or(GovernmentProgressError::Overflow)?;
        let mut fixed_den = building_den
            .checked_mul(monthly_den)
            .ok_or(GovernmentProgressError::Overflow)?;
        reduce_fraction(&mut fixed_num, &mut fixed_den);

        let mut grown_num = base_num
            .checked_mul(growth_factor)
            .ok_or(GovernmentProgressError::Overflow)?;
        let mut grown_den = base_den
            .checked_mul(1_000)
            .ok_or(GovernmentProgressError::Overflow)?;
        reduce_fraction(&mut grown_num, &mut grown_den);
        let mut net_num = grown_num
            .checked_mul(fixed_den)
            .and_then(|left| {
                fixed_num
                    .checked_mul(grown_den)
                    .and_then(|right| left.checked_add(right))
            })
            .and_then(|value| value.checked_mul(modifier_factor))
            .ok_or(GovernmentProgressError::Overflow)?;
        let mut net_den = grown_den
            .checked_mul(fixed_den)
            .and_then(|value| value.checked_mul(1_000))
            .ok_or(GovernmentProgressError::Overflow)?;
        reduce_fraction(&mut net_num, &mut net_den);
        let mut annual_num = net_num
            .checked_mul(12)
            .ok_or(GovernmentProgressError::Overflow)?;
        let mut annual_den = net_den;
        reduce_fraction(&mut annual_num, &mut annual_den);
        let annual = round_div(annual_num, annual_den)
            .and_then(|value| i64::try_from(value).ok())
            .ok_or(GovernmentProgressError::Overflow)?;

        let mut sources = Vec::new();
        for breakdown in [&growth, &buildings, &monthly_flat, &monthly_modifier] {
            if let Some(key) = breakdown.key {
                sources.extend(
                    breakdown
                        .entries
                        .iter()
                        .map(|entry| GovernmentProgressSource {
                            key,
                            source: entry.source.clone(),
                            value: entry.value,
                        }),
                );
            }
        }

        Ok(GovernmentProgressBreakdown {
            country: tag.to_owned(),
            balance_milli: country.reform_progress_milli,
            remainder,
            yearly_base_progress_milli: config.yearly_base_progress_milli,
            autonomy_average_milli,
            autonomy_development_total: development_total,
            autonomy_simple_average: simple_average,
            growth_permille,
            growth_factor_permille: i64::try_from(growth_factor)
                .map_err(|_| GovernmentProgressError::Overflow)?,
            building_monthly_points: buildings.flat_total,
            monthly_flat_points: monthly_flat.flat_total,
            monthly_modifier_permille: modifier_permille,
            monthly_modifier_factor_permille: i64::try_from(modifier_factor)
                .map_err(|_| GovernmentProgressError::Overflow)?,
            annual_net_millionths: annual,
            sources,
        })
    }

    fn government_source_summary(&self, tag: &str) -> Option<GovernmentSourceSummary> {
        let country = self.country(tag)?;
        let government = country.government.as_ref()?;
        let rules = self.government_rules();
        let def = rules.government(&government.kind)?;
        let date = self.government_eval_date();
        let mut lines = Vec::new();
        for reform in self.government_modifier_layers(government) {
            let source = ModifierSource::GovernmentReform {
                id: reform.id.clone(),
            };
            for &(key, value) in &reform.modifiers {
                lines.push(GovernmentModifierLine {
                    source: source.clone(),
                    key,
                    value,
                });
            }
            for (index, conditional) in reform.conditionals.iter().enumerate() {
                if conditional.modifiers.is_empty() {
                    continue;
                }
                if conditional_applies(self, tag, &reform.id, index, conditional, date)
                    == TriBool::True
                {
                    for &(key, value) in &conditional.modifiers {
                        lines.push(GovernmentModifierLine {
                            source: source.clone(),
                            key,
                            value,
                        });
                    }
                }
            }
        }
        let rank = effective_rank_for(rules, government);
        for &(key, value) in rules.rank_modifiers(rank) {
            lines.push(GovernmentModifierLine {
                source: ModifierSource::GovernmentRank { rank },
                key,
                value,
            });
        }
        Some(GovernmentSourceSummary {
            government_kind: government.kind.clone(),
            base_reform: def.basic_reform.clone(),
            legacy: government.legacy.clone(),
            slots: government.slots.clone(),
            effective_rank: rank,
            modifiers: lines,
        })
    }

    fn quote_cost_milli(
        &self,
        action: GovernmentReformAction,
        tier_index: usize,
    ) -> Result<i64, GovernmentReformBlock> {
        let rules = &self.government_progress_rules;
        match action {
            GovernmentReformAction::Select => Ok(0),
            GovernmentReformAction::Replace => {
                if rules.change_progress_cost_milli < 0 {
                    Err(GovernmentReformBlock::InvalidCost)
                } else {
                    Ok(rules.change_progress_cost_milli)
                }
            }
            GovernmentReformAction::Advance => {
                if rules.base_cost_milli < 0 || rules.cost_increase_milli < 0 {
                    return Err(GovernmentReformBlock::InvalidCost);
                }
                let tier = i64::try_from(tier_index)
                    .ok()
                    .and_then(|index| index.checked_add(1))
                    .ok_or(GovernmentReformBlock::Overflow)?;
                if tier < 2 {
                    return Err(GovernmentReformBlock::InvalidCost);
                }
                tier.checked_sub(2)
                    .and_then(|extra| extra.checked_mul(rules.cost_increase_milli))
                    .and_then(|increase| increase.checked_add(rules.base_cost_milli))
                    .ok_or(GovernmentReformBlock::Overflow)
            }
            GovernmentReformAction::AlreadySelected => Ok(0),
        }
    }

    pub fn quote_government_reform(
        &self,
        tag: &str,
        reform_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> GovernmentReformQuote {
        let mut quote = GovernmentReformQuote {
            country: tag.to_owned(),
            reform_id: reform_id.to_owned(),
            government_kind: None,
            tier_index: None,
            tier_key: None,
            replace: None,
            action: None,
            cost_milli: None,
            balance_milli: 0,
            affordable: false,
            available: false,
            selected: false,
            hidden: false,
            reason: None,
            expected_government: None,
            expected_current: None,
            expected_cost_milli: None,
            months_to_afford: None,
            expected_date: None,
            progress: None,
            sources: None,
        };
        let Some(country) = self.country(tag) else {
            quote.reason = Some(GovernmentReformBlock::UnknownCountry);
            return quote;
        };
        if tag == REBEL_TAG {
            quote.reason = Some(GovernmentReformBlock::UnknownCountry);
            return quote;
        }
        quote.balance_milli = country.reform_progress_milli;
        if !self.has_government_content() {
            quote.reason = Some(GovernmentReformBlock::NoGovernment);
            return quote;
        }
        let Some(government) = country.government.as_ref() else {
            quote.reason = Some(GovernmentReformBlock::NoGovernment);
            return quote;
        };
        quote.government_kind = Some(government.kind.clone());
        let rules = self.government_rules();
        let Some(def) = rules.government(&government.kind) else {
            quote.reason = Some(GovernmentReformBlock::UnknownGovernment);
            return quote;
        };
        let Some(reform) = rules.reform(reform_id) else {
            quote.reason = Some(GovernmentReformBlock::UnknownReform);
            return quote;
        };
        let progress = self.reform_progress_breakdown(tag);
        if let Ok(breakdown) = &progress {
            quote.progress = Some(breakdown.clone());
        }
        quote.sources = self.government_source_summary(tag);
        quote.expected_government = Some(government.kind.clone());

        if def.basic_reform.as_deref() == Some(reform_id) {
            quote.selected = true;
            quote.action = Some(GovernmentReformAction::AlreadySelected);
            quote.cost_milli = Some(0);
            quote.expected_cost_milli = Some(0);
            quote.affordable = true;
            quote.reason = Some(GovernmentReformBlock::AlreadySelected);
            return quote;
        }
        if government.legacy.as_deref() == Some(reform_id) {
            quote.selected = true;
            quote.tier_index = Some(0);
            quote.tier_key = def.tiers.first().map(|tier| tier.name.clone());
            quote.replace = Some(reform_id.to_owned());
            quote.action = Some(GovernmentReformAction::AlreadySelected);
            quote.cost_milli = Some(0);
            quote.expected_current = Some(reform_id.to_owned());
            quote.expected_cost_milli = Some(0);
            quote.affordable = true;
            quote.reason = Some(GovernmentReformBlock::AlreadySelected);
            return quote;
        }
        if def.legacy_reforms.iter().any(|legacy| legacy == reform_id)
            && !def.reform_tiers.contains_key(reform_id)
        {
            quote.reason = Some(GovernmentReformBlock::LegacyNotSelectable);
            return quote;
        }
        let Some(tier_index) = def.reform_tiers.get(reform_id).copied() else {
            if def.is_ambiguous(reform_id) {
                quote.reason = Some(GovernmentReformBlock::NotApplicable);
            } else if reform.is_legacy_government() {
                quote.reason = Some(GovernmentReformBlock::LegacyNotSelectable);
            } else {
                quote.reason = Some(GovernmentReformBlock::NotApplicable);
            }
            return quote;
        };
        let Some(tier_key) = def.tiers.get(tier_index).map(|tier| tier.name.clone()) else {
            quote.reason = Some(GovernmentReformBlock::NotApplicable);
            return quote;
        };
        let occupant = current_tier_occupant(government, tier_index);
        if occupant.as_deref() == Some(reform_id) {
            quote.selected = true;
            quote.tier_index = Some(tier_index);
            quote.tier_key = Some(tier_key);
            quote.replace = Some(reform_id.to_owned());
            quote.action = Some(GovernmentReformAction::AlreadySelected);
            quote.cost_milli = Some(0);
            quote.expected_current = Some(reform_id.to_owned());
            quote.expected_cost_milli = Some(0);
            quote.affordable = true;
            quote.reason = Some(GovernmentReformBlock::AlreadySelected);
            return quote;
        }

        let eval = Evaluator::new(self, date, humans);
        let scope = ScopeContext::country(tag);
        let potential = eval.eval_tri(&scope, &reform.potential);
        if potential == TriBool::False {
            quote.hidden = true;
            quote.reason = Some(GovernmentReformBlock::Hidden);
            return quote;
        }
        let trigger = eval.eval_tri(&scope, &reform.trigger);

        let legacy_occupant = tier_index == 0 && government.legacy.is_some();
        let action = if occupant.is_some() {
            GovernmentReformAction::Replace
        } else if tier_index == 0
            || self
                .government_history
                .get(tag)
                .is_some_and(|history| history.opened.contains(&tier_key))
        {
            GovernmentReformAction::Select
        } else {
            GovernmentReformAction::Advance
        };
        quote.tier_index = Some(tier_index);
        quote.tier_key = Some(tier_key);
        quote.replace = occupant.clone();
        quote.action = Some(action);
        quote.expected_current = occupant.clone();
        let cost = self.quote_cost_milli(action, tier_index);
        if let Ok(cost) = cost {
            quote.cost_milli = Some(cost);
            quote.expected_cost_milli = Some(cost);
        }
        quote.affordable = quote
            .cost_milli
            .is_some_and(|cost| quote.balance_milli >= cost);

        let locked = action == GovernmentReformAction::Replace
            && occupant
                .as_deref()
                .and_then(|old| rules.reform(old))
                .and_then(|old| old.lock_level_when_selected)
                == Some(true);
        let exclusive_conflict = !quote_exclusive_ok(def, government, reform_id, tier_index);
        let previous_required = !previous_tiers_filled(government, tier_index);
        let not_allowed = !reform_permits_normal_conversion(rules, reform);
        let legacy_conversion = legacy_occupant && action == GovernmentReformAction::Replace;
        let insufficient = quote
            .cost_milli
            .is_some_and(|cost| quote.balance_milli < cost);

        let reason = if legacy_conversion {
            Some(GovernmentReformBlock::LegacyConversionUnsupported)
        } else if locked {
            Some(GovernmentReformBlock::Locked)
        } else if exclusive_conflict {
            Some(GovernmentReformBlock::ExclusiveConflict)
        } else if previous_required {
            Some(GovernmentReformBlock::PreviousTierRequired)
        } else if not_allowed {
            Some(GovernmentReformBlock::NotAllowed)
        } else if potential == TriBool::Unknown {
            Some(GovernmentReformBlock::UnknownCondition)
        } else if trigger == TriBool::False {
            Some(GovernmentReformBlock::TriggerUnmet)
        } else if trigger == TriBool::Unknown {
            Some(GovernmentReformBlock::UnknownCondition)
        } else if let Err(block) = cost {
            Some(block)
        } else if insufficient {
            Some(GovernmentReformBlock::InsufficientProgress)
        } else {
            None
        };
        quote.available = reason.is_none();
        quote.reason = reason;

        if let Some(cost) = quote.cost_milli
            && action != GovernmentReformAction::AlreadySelected
        {
            if quote.balance_milli >= cost {
                quote.months_to_afford = Some(0);
            } else if let Ok(breakdown) = &progress
                && let Some(months) = projected_months(
                    breakdown.balance_milli,
                    breakdown.remainder,
                    cost,
                    breakdown.annual_net_millionths,
                )
            {
                quote.months_to_afford = Some(months);
                if months > 0 {
                    quote.expected_date = expected_date_after_months(date, months);
                }
            }
        }
        quote
    }

    fn push_government_diagnostic(
        &mut self,
        tag: &str,
        date: GameDate,
        code: &str,
        message: String,
    ) {
        self.government_diagnostics.push(GovernmentDiagnostic {
            tag: tag.to_owned(),
            date,
            code: code.to_owned(),
            message,
        });
    }

    /// 每月月初在阶级与政治之后、后续秩序结算之前推进政府进度。
    pub(crate) fn settle_monthly_government(&mut self, date: GameDate) {
        if !self.has_government_content() {
            return;
        }
        let tags: Vec<String> = self
            .country_entries()
            .filter(|(tag, country)| {
                *tag != REBEL_TAG
                    && country.government.is_some()
                    && self.owned_land_provinces(tag).next().is_some()
            })
            .map(|(tag, _)| tag.clone())
            .collect();
        let mut samples = Vec::with_capacity(tags.len());
        for tag in &tags {
            samples.push((tag.clone(), self.reform_progress_breakdown(tag)));
        }
        for (tag, sample) in samples {
            let breakdown = match sample {
                Ok(breakdown) => breakdown,
                Err(error) => {
                    self.push_government_diagnostic(
                        &tag,
                        date,
                        error.error_code(),
                        format!("monthly government progress skipped: {error}"),
                    );
                    continue;
                }
            };
            let denominator = i128::from(REFORM_PROGRESS_REMAINDER_DENOMINATOR);
            let total = i128::from(breakdown.balance_milli)
                .checked_mul(denominator)
                .and_then(|value| value.checked_add(i128::from(breakdown.remainder)))
                .and_then(|value| value.checked_add(i128::from(breakdown.annual_net_millionths)));
            let Some(total) = total else {
                self.push_government_diagnostic(
                    &tag,
                    date,
                    "government.overflow",
                    "monthly government progress overflowed".to_owned(),
                );
                continue;
            };
            let (new_balance, new_remainder) = if total <= 0 {
                (0i64, 0i64)
            } else {
                let balance = total / denominator;
                let remainder = total % denominator;
                let (Ok(balance), Ok(remainder)) =
                    (i64::try_from(balance), i64::try_from(remainder))
                else {
                    self.push_government_diagnostic(
                        &tag,
                        date,
                        "government.overflow",
                        "monthly government progress overflowed".to_owned(),
                    );
                    continue;
                };
                (balance, remainder)
            };
            let old_balance = self
                .country(&tag)
                .map_or(0, |country| country.reform_progress_milli);
            let old_remainder = self
                .government_history
                .get(&tag)
                .map_or(0, |history| history.remainder);
            if !self.government_history.contains_key(&tag) {
                let fallback = self
                    .country(&tag)
                    .and_then(|country| country.government.as_ref())
                    .map(|government| {
                        default_government_history(self.government_rules(), government)
                    });
                if let Some(history) = fallback {
                    self.government_history.insert(tag.clone(), history);
                }
            }
            let entry = self.government_history.entry(tag.clone()).or_default();
            entry.remainder = new_remainder;
            if let Some(country) = self.countries.get_mut(&tag) {
                country.reform_progress_milli = new_balance;
            }
            if old_balance != new_balance || old_remainder != new_remainder {
                self.change_log.country(D::GOVERNMENT, &tag);
            }
        }
    }

    /// 动态殖民领在注册、建立从属关系与划地之后按保守规则初始化政体。
    pub(crate) fn initialize_colonial_government(&mut self, tag: &str, date: GameDate) {
        if !self.has_government_content() {
            return;
        }
        if self.country(tag).is_none()
            || self
                .country(tag)
                .and_then(|country| country.government.as_ref())
                .is_some()
        {
            return;
        }
        enum Resolution {
            Resolved { kind: String, reform: String },
            Ambiguous(Vec<String>),
            Missing,
        }
        let resolution = {
            let rules = self.government_rules();
            let eval = Evaluator::new(self, date, None);
            let scope = ScopeContext::country(tag);
            let mut candidates: Vec<(String, String)> = Vec::new();
            for (kind, def) in &rules.governments {
                let Some(first_tier) = def.tiers.first() else {
                    continue;
                };
                for reform_id in &first_tier.reforms {
                    if def.is_ambiguous(reform_id) {
                        continue;
                    }
                    let Some(reform) = rules.reform(reform_id) else {
                        continue;
                    };
                    if !positive_colonial_requirement(&reform.potential)
                        && !positive_colonial_requirement(&reform.trigger)
                    {
                        continue;
                    }
                    if eval.eval_tri(&scope, &reform.potential) != TriBool::True {
                        continue;
                    }
                    if eval.eval_tri(&scope, &reform.trigger) != TriBool::True {
                        continue;
                    }
                    candidates.push((kind.clone(), reform_id.clone()));
                }
            }
            match candidates.len() {
                0 => Resolution::Missing,
                1 => {
                    let (kind, reform) = candidates.pop().unwrap();
                    Resolution::Resolved { kind, reform }
                }
                _ => Resolution::Ambiguous(
                    candidates
                        .into_iter()
                        .map(|(kind, reform)| format!("{kind}:{reform}"))
                        .collect(),
                ),
            }
        };
        match resolution {
            Resolution::Resolved { kind, reform } => {
                let rules = self.government_rules();
                let Some(def) = rules.government(&kind) else {
                    return;
                };
                let base_rank = default_base_rank(rules);
                let mut government = GovernmentPublic {
                    kind,
                    base_rank,
                    slots: vec![None; def.tiers.len()],
                    legacy: None,
                };
                if let Some(slot) = government.slots.first_mut() {
                    *slot = Some(reform);
                }
                let history = default_government_history(rules, &government);
                if let Some(country) = self.countries.get_mut(tag) {
                    country.government = Some(government);
                    country.reform_progress_milli = 0;
                }
                self.government_history.insert(tag.to_owned(), history);
                self.change_log.country(D::GOVERNMENT, tag);
            }
            Resolution::Ambiguous(candidates) => self.push_government_diagnostic(
                tag,
                date,
                "government.colonial_government_ambiguous",
                format!(
                    "ambiguous first-tier colonial government candidates: {}",
                    candidates.join(", ")
                ),
            ),
            Resolution::Missing => self.push_government_diagnostic(
                tag,
                date,
                "government.colonial_government_missing",
                "no first-tier reform with positive colonial eligibility passed in this subject context"
                    .to_owned(),
            ),
        }
    }

    /// 旧档补全完整私有履历时，先为已有政体的国家补一份自洽行。
    pub(crate) fn restore_government_history_fallback(&mut self) {
        if !self.has_government_content() {
            return;
        }
        let missing: Vec<(String, GovernmentHistory)> = self
            .country_entries()
            .filter_map(|(tag, country)| {
                let government = country.government.as_ref()?;
                (!self.government_history.contains_key(tag)).then(|| {
                    (
                        tag.clone(),
                        default_government_history(self.government_rules(), government),
                    )
                })
            })
            .collect();
        for (tag, history) in missing {
            self.government_history.insert(tag, history);
        }
    }

    /// 按结构不变量检查当前所有国家与履历；返回空表示通过。
    pub fn government_invariant_violations(&self) -> Vec<GovernmentInvariantViolation> {
        use GovernmentInvariantViolation as V;
        let mut issues = Vec::new();
        let rules = self.government_rules();
        let has_rules = !rules.governments.is_empty();
        for (tag, country) in self.country_entries() {
            if tag == REBEL_TAG {
                continue;
            }
            let history = self.government_history.get(tag);
            let Some(government) = country.government.as_ref() else {
                if country.reform_progress_milli != 0 {
                    issues.push(V::ProgressWithoutGovernment { tag: tag.clone() });
                }
                if history.is_some() {
                    issues.push(V::OrphanHistory { tag: tag.clone() });
                }
                continue;
            };
            if country.reform_progress_milli < 0 {
                issues.push(V::NegativeProgress { tag: tag.clone() });
            }
            let Some(def) = rules.government(&government.kind) else {
                issues.push(V::UnknownGovernment {
                    tag: tag.clone(),
                    government: government.kind.clone(),
                });
                continue;
            };
            let Some(history) = history else {
                issues.push(V::MissingHistory { tag: tag.clone() });
                continue;
            };
            let denominator = REFORM_PROGRESS_REMAINDER_DENOMINATOR;
            if !(0..denominator).contains(&history.remainder) {
                issues.push(V::InvalidRemainder {
                    tag: tag.clone(),
                    remainder: history.remainder,
                });
            }
            if government.slots.len() != def.tiers.len() {
                issues.push(V::SlotCount {
                    tag: tag.clone(),
                    expected: def.tiers.len(),
                    actual: government.slots.len(),
                });
            }
            if let Some(first) = def.tiers.first()
                && !history.opened.contains(&first.name)
            {
                issues.push(V::FirstTierNotOpened {
                    tag: tag.clone(),
                    tier: first.name.clone(),
                });
            }
            if let Some(base) = def.basic_reform.as_deref()
                && rules.reform(base).is_none()
            {
                issues.push(V::UnknownReform {
                    tag: tag.clone(),
                    reform: base.to_owned(),
                });
            }
            let mut selected = BTreeSet::new();
            if let Some(legacy) = government.legacy.as_deref() {
                let declared = def.legacy_reforms.iter().any(|id| id == legacy);
                let known = rules.reform(legacy).is_some();
                let first_occupied = government.slots.first().is_some_and(Option::is_some);
                if !declared || !known || first_occupied || !selected.insert(legacy) {
                    issues.push(V::LegacyConflict {
                        tag: tag.clone(),
                        legacy: legacy.to_owned(),
                    });
                } else if !history.ever.contains(legacy) {
                    issues.push(V::CurrentEverMissing {
                        tag: tag.clone(),
                        reform: legacy.to_owned(),
                    });
                }
                if let Some(first) = def.tiers.first()
                    && !history.opened.contains(&first.name)
                {
                    issues.push(V::SlotOpenedMissing {
                        tag: tag.clone(),
                        tier: first.name.clone(),
                    });
                }
            }
            for (tier_index, slot) in government.slots.iter().enumerate() {
                let Some(reform_id) = slot.as_deref() else {
                    continue;
                };
                if rules.reform(reform_id).is_none() {
                    issues.push(V::UnknownReform {
                        tag: tag.clone(),
                        reform: reform_id.to_owned(),
                    });
                    continue;
                }
                if def.reform_tiers.get(reform_id).copied() != Some(tier_index) {
                    issues.push(V::SlotWrongTier {
                        tag: tag.clone(),
                        tier_index,
                        reform: reform_id.to_owned(),
                    });
                }
                if !selected.insert(reform_id) {
                    issues.push(V::DuplicateSelected {
                        tag: tag.clone(),
                        reform: reform_id.to_owned(),
                    });
                }
                if !history.ever.contains(reform_id) {
                    issues.push(V::CurrentEverMissing {
                        tag: tag.clone(),
                        reform: reform_id.to_owned(),
                    });
                }
                if let Some(tier) = def.tiers.get(tier_index)
                    && !history.opened.contains(&tier.name)
                {
                    issues.push(V::SlotOpenedMissing {
                        tag: tag.clone(),
                        tier: tier.name.clone(),
                    });
                }
            }
            if let Some(base) = def.basic_reform.as_deref()
                && selected.contains(base)
            {
                issues.push(V::SlotWrongTier {
                    tag: tag.clone(),
                    tier_index: 0,
                    reform: base.to_owned(),
                });
            }
            for reform in &history.unlocked {
                if rules.reform(reform).is_none() {
                    issues.push(V::UnknownUnlocked {
                        tag: tag.clone(),
                        reform: reform.clone(),
                    });
                }
            }
        }
        if has_rules {
            for tag in self.government_history.keys() {
                if self.country(tag).is_none() {
                    issues.push(V::HistoryForUnknownCountry { tag: tag.clone() });
                }
            }
        }
        issues
    }
}
