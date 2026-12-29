// SPDX-License-Identifier: GPL-3.0-only

//! 本国信仰资源查询投影：只读读取权威私有余额、月结分项与热忱焦点报价。
//!
//! 所有输出均来自世界权威状态与同一报价入口，不创建状态、不改修订号，
//! 也不枚举无关声明；观察焦点只读且不带可提交的预期快照。

use super::View;
use crate::{
    FaithBalanceView, FaithBlock, FaithMonthlyBreakdown, FaithResourceKind, FaithSupportGap,
    FervorExpectation, GameDate, World,
};
use serde::{Deserialize, Serialize};

/// 国家当前信仰资源的可用状态；读取失败时由 `block` 给出稳定原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithResourceStatus {
    Active,
    Inactive,
    Blocked,
}

/// 单个热忱焦点的只读展示行；报价字段与 `quote_fervor_focus` 同源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithFocusView {
    pub id: String,
    pub active: bool,
    /// 声明费用；缺失或非法时为 `None`，不以零伪造报价。
    pub cost_micro: Option<i64>,
    pub can_enable: bool,
    pub can_disable: bool,
    /// 当前状态到目标状态的阻断原因；可切换时为 `None`。
    pub block: Option<FaithBlock>,
    /// 当前状态切换动作的预期快照；观察只读视图恒为 `None`。
    pub expected: Option<FervorExpectation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<FaithSupportGap>,
}

/// 本国信仰资源完整查询结果；无目标国家参数，由席位定位授权国家。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithResourcesView {
    #[serde(default)]
    pub unity_permille: Option<u32>,
    #[serde(default)]
    pub missionaries: Option<(u32, u32)>,
    #[serde(default)]
    pub tolerance: [Option<crate::Money>; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conversions: Vec<ConversionRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aspects: Vec<AspectRow>,

    pub country: String,
    pub as_of: GameDate,
    /// 当前国教；无国教或未选择国家时为 `None`。
    pub religion: Option<String>,
    pub status: FaithResourceStatus,
    /// 资源不可用或被规则阻断时的稳定原因。
    pub block: Option<FaithBlock>,
    pub revision: u64,
    /// 观察焦点为只读视图：不带 expected，命令提交一律按席位拒绝。
    pub read_only: bool,
    /// 当前席位是否具备提交本国焦点动作的权限；观察焦点恒为 false。
    pub can_submit: bool,
    /// 当前生效资源；状态缺失或阻断时为 `None`，不伪造零余额。
    pub resource: Option<FaithBalanceView>,
    /// 与月结共用的分项、费用与预测；规则阻断时为 `None`。
    pub monthly: Option<FaithMonthlyBreakdown>,
    /// 热忱焦点声明行；非热忱资源或阻断时为空。
    pub focuses: Vec<FaithFocusView>,
    /// 未支持、未校准、未映射来源与焦点缺口，稳定排序去重。
    pub gaps: Vec<FaithSupportGap>,
}

/// `country` 报告附带的轻量信仰摘要；只含国教、有效种类、余额与焦点数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithResourcesSummary {
    pub country: String,
    pub religion: Option<String>,
    pub kind: Option<FaithResourceKind>,
    pub value_micro: Option<i64>,
    pub focus_count: usize,
}

fn block_rank(block: FaithBlock) -> u8 {
    match block {
        FaithBlock::UnknownCountry => 6,
        FaithBlock::UnknownReligion => 5,
        FaithBlock::InvalidState => 4,
        FaithBlock::UnsupportedEffect => 3,
        FaithBlock::UnsupportedRule => 2,
        FaithBlock::Inactive => 1,
        _ => 0,
    }
}

/// 按四类资源的固定顺序解析当前授权资源；不枚举任何声明对象。
fn resolve_active_resource(
    world: &World,
    tag: &str,
) -> Result<(FaithResourceKind, FaithBalanceView), FaithBlock> {
    let mut failure: Option<FaithBlock> = None;
    for kind in FaithResourceKind::ALL {
        match world.faith_resource(tag, kind) {
            Ok(view) => return Ok((kind, view)),
            Err(block) => {
                if failure.is_none_or(|current| block_rank(block) > block_rank(current)) {
                    failure = Some(block);
                }
            }
        }
    }
    Err(failure.unwrap_or(FaithBlock::Inactive))
}

fn build_focus_views(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
) -> Vec<FaithFocusView> {
    let rules = &world.script_catalog().faith_rules;
    let active_foci = world
        .faith_resources(tag)
        .map(|state| state.active_foci().clone())
        .unwrap_or_default();
    let mut focuses = Vec::with_capacity(rules.foci.len());
    for (id, def) in &rules.foci {
        let active = active_foci.contains(id);
        let enable = world.quote_fervor_focus(tag, id, true, date, humans);
        let disable = world.quote_fervor_focus(tag, id, false, date, humans);
        let cost_micro = enable
            .as_ref()
            .ok()
            .map(|quote| quote.cost_micro)
            .or_else(|| def.cost_micro.filter(|cost| *cost >= 0));
        let can_enable = enable.as_ref().is_ok_and(|quote| quote.available);
        let can_disable = disable.as_ref().is_ok_and(|quote| quote.available);
        let toggle = if active { &disable } else { &enable };
        let block = match toggle {
            Ok(quote) => quote.block,
            Err(error) => Some(*error),
        };
        let expected = if observer {
            None
        } else {
            toggle
                .as_ref()
                .ok()
                .and_then(|quote| quote.expected.clone())
        };
        let mut gaps = def.support.gaps.clone();
        gaps.extend(def.blocking.iter().cloned());
        gaps.sort();
        gaps.dedup();
        focuses.push(FaithFocusView {
            id: id.clone(),
            active,
            cost_micro,
            can_enable,
            can_disable,
            block,
            expected,
            gaps,
        });
    }
    focuses
}

/// 构建本国信仰资源完整视图；只读、确定性排序、整数定点。
pub(crate) fn build_faith_resources(
    world: &World,
    tag: &str,
    date: GameDate,
    humans: Option<&[&str]>,
    observer: bool,
) -> FaithResourcesView {
    let religion = world
        .country(tag)
        .and_then(|country| country.religion.clone())
        .filter(|religion| !religion.is_empty());
    let revision = world
        .faith_resources(tag)
        .map_or(0, |state| state.revision());
    let mut base = FaithResourcesView {
        unity_permille: world.religious_unity_permille(tag),
        missionaries: world.missionaries(tag),
        tolerance: [
            crate::ModifierKey::ToleranceOwn,
            crate::ModifierKey::ToleranceHeretic,
            crate::ModifierKey::ToleranceHeathen,
        ]
        .map(|key| {
            world
                .country_modifier_breakdown(tag, key)
                .map(|b| b.flat_total)
        }),
        conversions: world
            .owned_land_provinces(tag)
            .filter_map(|id| {
                let p = world.province(id)?;
                if p.religion == world.country(tag)?.religion {
                    return None;
                }
                let current = p.conversion.as_ref().filter(|c| c.country == tag);
                let quote = current
                    .cloned()
                    .map(Ok)
                    .unwrap_or_else(|| world.quote_conversion(tag, id, date));
                Some(ConversionRow {
                    province: id,
                    religion: p.religion.clone()?,
                    tolerance: world.province_tolerance(id),
                    cost: quote.as_ref().ok().map(|c| c.paid),
                    progress: current.map(|c| c.task.progress(date).progress_permille),
                    block: quote.err().map(|e| e.error_code().into()),
                })
            })
            .collect(),
        aspects: vec![],
        country: tag.to_owned(),
        as_of: date,
        religion,
        status: FaithResourceStatus::Inactive,
        block: Some(FaithBlock::Inactive),
        revision,
        read_only: observer,
        can_submit: !observer,
        resource: None,
        monthly: None,
        focuses: Vec::new(),
        gaps: Vec::new(),
    };
    if world.country(tag).is_none() {
        base.status = FaithResourceStatus::Blocked;
        base.block = Some(FaithBlock::UnknownCountry);
        return base;
    }
    let (kind, resource) = match resolve_active_resource(world, tag) {
        Ok(resolved) => resolved,
        Err(block) => {
            base.status = if block == FaithBlock::Inactive {
                FaithResourceStatus::Inactive
            } else {
                FaithResourceStatus::Blocked
            };
            base.block = Some(block);
            if let Some(feature) = base
                .religion
                .as_deref()
                .and_then(|religion| world.script_catalog().faith_rules.feature(religion))
            {
                base.gaps = feature.support.gaps.clone();
                base.gaps.sort();
                base.gaps.dedup();
            }
            return base;
        }
    };
    if kind == FaithResourceKind::ChurchPower && observer {
        base.revision = 0;
        return base;
    }
    if kind == FaithResourceKind::ChurchPower {
        use crate::AspectChange::*;
        let account = world.church_account(tag).cloned().unwrap_or_default();
        let rules = &world.script_catalog().faith_rules.church;
        for (id, def) in &rules.aspects {
            if !account.selected.contains(id)
                && world.aspect_potential(tag, def, date, humans).is_err()
            {
                continue;
            }
            let mut push = |action, cost_micro| {
                let block = world
                    .quote_aspect_for(tag, &action, revision, date, humans)
                    .err();
                base.aspects.push(AspectRow {
                    action,
                    cost_micro,
                    block,
                    buff_days: def
                        .effect
                        .iter()
                        .filter_map(|e| match e {
                            crate::script::EffectStmt::AddModifier { duration, .. } => *duration,
                            _ => None,
                        })
                        .max()
                        .unwrap_or_default(),
                    modifiers: def.modifiers.clone(),
                });
            };
            if account.selected.contains(id) {
                push(Remove(id.clone()), rules.removal_micro)
            } else {
                if account.selected.len() < rules.slots {
                    push(Add(id.clone()), def.cost_micro)
                }
                for old in &account.selected {
                    push(
                        Replace {
                            old: old.clone(),
                            new: id.clone(),
                        },
                        def.cost_micro + rules.removal_micro,
                    )
                }
            }
        }
    }
    let mut gaps = resource.gaps.clone();
    let mut block = None;
    let mut status = FaithResourceStatus::Active;
    let monthly = match world.faith_monthly_breakdown(tag, date, humans) {
        Ok(monthly) => {
            gaps.extend(monthly.gaps.iter().cloned());
            Some(monthly)
        }
        Err(error) => {
            status = FaithResourceStatus::Blocked;
            block = Some(error);
            None
        }
    };
    let focuses = if kind == FaithResourceKind::Fervor {
        build_focus_views(world, tag, date, humans, observer)
    } else {
        Vec::new()
    };
    for focus in &focuses {
        gaps.extend(focus.gaps.iter().cloned());
    }
    gaps.sort();
    gaps.dedup();
    base.status = status;
    base.block = block;
    base.resource = Some(resource);
    base.monthly = monthly;
    base.focuses = focuses;
    base.gaps = gaps;
    base
}

/// 构建 `country` 报告附带的轻量摘要；只读取有效资源与焦点集合。
pub(crate) fn build_faith_resources_summary(world: &World, tag: &str) -> FaithResourcesSummary {
    let religion = world
        .country(tag)
        .and_then(|country| country.religion.clone())
        .filter(|religion| !religion.is_empty());
    let (kind, value_micro) = match resolve_active_resource(world, tag) {
        Ok((kind, view)) => (Some(kind), Some(view.value_micro)),
        Err(_) => (None, None),
    };
    let focus_count = world
        .faith_resources(tag)
        .map_or(0, |state| state.active_foci().len());
    FaithResourcesSummary {
        country: tag.to_owned(),
        religion,
        kind,
        value_micro,
        focus_count,
    }
}

impl View<'_> {
    pub(super) fn faith_resources(&self, tag: &str) -> FaithResourcesView {
        build_faith_resources(
            self.world,
            tag,
            self.date,
            self.humans,
            self.viewer.observer(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AspectRow {
    pub action: crate::AspectChange,
    pub cost_micro: i64,
    pub block: Option<FaithBlock>,
    pub buff_days: u32,
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionRow {
    pub province: u32,
    pub religion: String,
    pub tolerance: Option<crate::Money>,
    pub cost: Option<crate::Money>,
    pub progress: Option<u32>,
    pub block: Option<String>,
}
