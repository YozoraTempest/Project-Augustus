// SPDX-License-Identifier: GPL-3.0-only

use crate::politics::CoreGrade;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::{AutonomyAction, Construction, Coring, GameDate, Money};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvinceKind {
    Land,
    Sea,
    Lake,
    Wasteland,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Province {
    #[serde(default)]
    pub hre: bool,
    pub kind: ProvinceKind,
    /// 保存国家标签，通过 World::province_owner 查询对应实体；无主省份为 None。
    pub owner: Option<String>,
    pub controller: Option<String>,
    #[serde(default)]
    pub city_name: Option<String>,
    pub culture: Option<String>,
    pub religion: Option<String>,
    pub trade_good: Option<String>,
    pub development: Development,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::infrastructure::present"
    )]
    pub(crate) infrastructure: Option<crate::Infrastructure>,
    pub buildings: BTreeSet<String>,
    pub construction: Option<Construction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub great_projects: BTreeMap<String, crate::building::GreatProjectState>,
    /// 本省最后一次开工的编号。工程完工或取消时保留，避免旧确认指向新工程。
    #[serde(default)]
    pub construction_order_id: u32,
    /// v18 历史输入和同步接口。进入世界后只投影等级表的键。
    #[serde(default)]
    pub cores: BTreeSet<String>,
    #[serde(skip)]
    core_grades: BTreeMap<String, CoreGrade>,
    #[serde(skip)]
    pub(crate) administration_revision: u64,
    #[serde(default)]
    pub coring: Option<Coring>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversion: Option<crate::Conversion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture_conversion: Option<crate::CultureConversion>,
    /// 储存自治度。实际产出按首都规则和非核心下限计算。
    #[serde(default)]
    pub local_autonomy_milli: u32,
    #[serde(default)]
    pub autonomy_changed_until: Option<GameDate>,
    #[serde(default)]
    pub(crate) autonomy_action: Option<AutonomyAction>,
    /// 无要塞占领进度。旧档没有该字段时视为没有进行中的占领。
    #[serde(default)]
    pub occupation: Option<OccupationProgress>,
    /// 要塞驻军人数。无要塞省份保持空；旧档由世界按当前规则补齐。
    #[serde(default)]
    pub garrison: Option<u32>,
    /// 要塞停用后驻军耗尽，并且不再每月恢复。
    #[serde(default)]
    pub fort_mothballed: bool,
    /// 进行中的要塞围城。与无要塞占领分开保存。
    #[serde(default)]
    pub siege: Option<SiegeProgress>,
    /// 地形提供的补给加成来自地图内容，不随存档变化；读档时由当前内容重新填入。
    #[serde(skip)]
    pub terrain_supply: u32,
    /// 地形防御来自地图内容，读档时随当前地图恢复。
    #[serde(skip)]
    pub terrain_defence: u32,
    /// 地形提供的建筑槽位，读档时随当前地图恢复。
    #[serde(skip)]
    pub terrain_building_slots: i32,
}

/// 无要塞占领的固定阶段长度。要塞围城使用独立计算的阶段长度。
pub const OCCUPATION_PHASE_DAYS: u32 = 30;

/// 无要塞占领已累计的天数。满一个阶段后立即改变控制者并清除，因此存档中的天数小于阶段长度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccupationProgress {
    pub occupier: String,
    pub days: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assault {
    pub controller: String,
    /// 本阶段尚余天数。零表示下日重掷。
    pub remaining: u8,
    pub attack: u8,
    pub defense: u8,
}

/// 要塞围城。天数是本阶段已累计的天数，检定之后回到 0，要塞状态另行保留。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiegeProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assault: Option<Assault>,
    pub besieger: String,
    pub days: u32,
    /// 加到下一次检定上的要塞状态。
    pub status: u32,
    /// 已经打开的破口。达到 3 次后不再破墙。旧档没有该字段时是 0。
    #[serde(default)]
    pub breaches: u32,
    #[serde(default)]
    pub last_roll: Option<u8>,
    #[serde(default)]
    pub last_result: Option<SiegeRoll>,
}

/// 一次围城检定的结果。标识稳定，界面只负责显示名称。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiegeRoll {
    StatusQuo,
    SuppliesShortage,
    FoodShortage,
    WaterShortage,
    DefendersDesert,
    Disease,
    Surrender,
    Breach,
}

impl SiegeRoll {
    pub fn label(self) -> &'static str {
        match self {
            Self::StatusQuo => "core_text",
            Self::SuppliesShortage => "core_text",
            Self::FoodShortage => "core_text",
            Self::WaterShortage => "core_text",
            Self::DefendersDesert => "core_text",
            Self::Disease => "core_text",
            Self::Surrender => "core_text",
            Self::Breach => "core_text",
        }
    }
}

impl Province {
    /// 有堡围城或无堡占领进度，攻陷后的控制权另行判定。
    pub fn under_siege(&self) -> bool {
        self.siege.is_some() || self.occupation.is_some()
    }

    pub fn core_grade(&self, tag: &str) -> Option<CoreGrade> {
        self.core_grades.get(tag).copied()
    }

    /// 历史、旧同步补丁和旧归属入口只携带键，保留已有的显式分级。
    pub(crate) fn core_keys_match(&self) -> bool {
        self.core_grades.keys().eq(self.cores.iter())
    }

    pub(crate) fn clear_private_grades(&mut self) {
        self.core_grades.clear();
        self.administration_revision = 0;
        self.import_core_keys();
    }

    pub(crate) fn import_core_keys(&mut self) {
        self.core_grades.retain(|tag, _| self.cores.contains(tag));
        for tag in &self.cores {
            self.core_grades
                .entry(tag.clone())
                .or_insert(CoreGrade::LegacyUnclassified);
        }
    }

    pub fn set_core_grade(&mut self, tag: &str, grade: Option<CoreGrade>) {
        if self.core_grades.is_empty() && !self.cores.is_empty() {
            self.import_core_keys();
        }
        match grade {
            Some(value) => self.core_grades.insert(tag.into(), value),
            None => self.core_grades.remove(tag),
        };
        self.cores = self.core_grades.keys().cloned().collect();
    }

    pub fn new(kind: ProvinceKind) -> Self {
        Self {
            hre: false,
            kind,
            owner: None,
            controller: None,
            city_name: None,
            culture: None,
            religion: None,
            trade_good: None,
            development: Development::default(),
            infrastructure: None,
            buildings: BTreeSet::new(),
            construction: None,
            great_projects: BTreeMap::new(),
            construction_order_id: 0,
            cores: BTreeSet::new(),
            core_grades: BTreeMap::new(),
            administration_revision: 0,
            coring: None,
            conversion: None,
            culture_conversion: None,
            local_autonomy_milli: 0,
            autonomy_changed_until: None,
            autonomy_action: None,
            occupation: None,
            garrison: None,
            fort_mothballed: false,
            siege: None,
            terrain_supply: 0,
            terrain_defence: 0,
            terrain_building_slots: 0,
        }
    }

    /// 基础年税额等于税收发展度；水域、荒地与无主土地不产生国家税收。
    pub fn annual_tax(&self) -> Option<Money> {
        if self.kind != ProvinceKind::Land || self.owner.is_none() {
            return Some(Money::ZERO);
        }
        self.development.tax.map(Money::from)
    }

    pub fn monthly_tax(&self) -> Option<Money> {
        self.annual_tax().map(|annual| annual / Money::from(12))
    }
}

/// 三项基础发展度均为整数；未提供的字段保留 None，不把缺失内容当成零。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Development {
    pub tax: Option<u32>,
    pub production: Option<u32>,
    pub manpower: Option<u32>,
}

impl Development {
    pub fn total(&self) -> Option<u64> {
        Some(u64::from(self.tax?) + u64::from(self.production?) + u64::from(self.manpower?))
    }
}
