// SPDX-License-Identifier: GPL-3.0-only

//! 国家实体的标识与状态，由 World 统一持有。

use crate::{
    CountryFinances, CountryMilitary, FaithResourceState, GameDate, GovernmentMechanicState,
    GovernmentPublic, ManpowerPool, MonarchPowerPool, PolicyState,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DynamicCountryKind {
    ColonialNation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicCountryMeta {
    pub kind: DynamicCountryKind,
    pub parent_tag: String,
    pub colonial_region: String,
    pub color_rgb: [u8; 3],
    pub name_key: String,
    pub founded_on: crate::GameDate,
}

pub fn is_valid_dynamic_colonial_tag(tag: &str, max_nations: usize) -> bool {
    let bytes = tag.as_bytes();
    if bytes.len() != 3
        || bytes[0] != b'C'
        || !bytes[1].is_ascii_digit()
        || !bytes[2].is_ascii_digit()
    {
        return false;
    }
    let idx = ((bytes[1] - b'0') as usize) * 10 + (bytes[2] - b'0') as usize;
    idx < max_nations.min(100)
}

pub(crate) const MAX_WAR_EXHAUSTION_MILLI: u16 = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Country {
    /// History input consumed when entering the world.
    #[serde(skip)]
    pub opening_court: std::collections::BTreeMap<crate::court::Role, crate::court::Appointment>,
    // 仅世界级身份迁移可以同时更改索引和标签。
    tag: String,
    #[serde(default)]
    pub absolutism_milli: u32,
    #[serde(default = "default_mercantilism_milli")]
    pub mercantilism_milli: u32,
    pub capital: Option<u32>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub merchants: std::collections::BTreeMap<String, crate::MerchantAssignment>,
    #[serde(default)]
    pub accepted_cultures: std::collections::BTreeSet<String>,
    pub primary_culture: Option<String>,
    pub religion: Option<String>,
    /// 第二宗教。旧档没有这个字段。
    #[serde(default)]
    pub secondary_religion: Option<String>,
    /// 开局行政、外交、军事科技等级。旧档没有时先空着。
    #[serde(default)]
    pub adm_tech: Option<u32>,
    #[serde(default)]
    pub dip_tech: Option<u32>,
    #[serde(default)]
    pub mil_tech: Option<u32>,
    /// 开局在位君主。没有就不填。
    #[serde(default)]
    pub monarch: Option<CourtPerson>,
    /// 开局继承人。没有就空着，右栏不画。
    #[serde(default)]
    pub heir: Option<CourtPerson>,
    /// 开局君主的配偶。
    #[serde(default)]
    pub consort: Option<CourtPerson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) idea_groups: Vec<crate::IdeaGroupProgress>,
    pub finances: CountryFinances,
    #[serde(default)]
    pub monarch_power: MonarchPowerPool,
    #[serde(default)]
    pub stability: i8,
    /// 国家威望，单位为千分之一点，范围 -100 至 100。
    #[serde(default)]
    pub prestige_milli: i32,
    pub legitimacy_milli: u32,
    /// Republic, theocracy and horde balances retain their own fractional months.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) government_balances: Option<[(u32, i32); 3]>,
    /// 当前厌战度，单位为千分之一点。
    #[serde(default)]
    pub war_exhaustion_milli: u16,
    // 缺失表示尚未组成世界或来自旧版存档，由 World 根据领土初始化。
    #[serde(default)]
    pub(crate) manpower: Option<ManpowerPool>,
    /// 开局军事配置。旧档没有该字段时先空着，读入后改用当时的统一配置。
    #[serde(default)]
    pub military: Option<CountryMilitary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_meta: Option<DynamicCountryMeta>,
    /// 当前政体与已选改革；无政府内容或尚未初始化时为 None。
    #[serde(deserialize_with = "present_government")]
    pub government: Option<GovernmentPublic>,
    /// 当前可用改革进度，单位为千分点（0.001 点）；始终为非负值。
    pub reform_progress_milli: i64,
    /// 政府机制的私有台账；只属于本国，空表按值保存。
    pub(crate) government_mechanics: GovernmentMechanicState,
    /// 信仰资源的私有余额、活跃焦点与修订号；只属于本国。
    pub(crate) faith_resources: FaithResourceState,
    /// 国家政策的私有启用集合与修订号；只属于本国。
    pub(crate) policies: PolicyState,
    pub(crate) parliament: crate::ParliamentState,
}

fn present_government<'de, D>(deserializer: D) -> Result<Option<GovernmentPublic>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<GovernmentPublic>::deserialize(deserializer)
}

fn default_mercantilism_milli() -> u32 {
    10_000
}
impl Country {
    pub fn prestige(&self) -> i8 {
        (self.prestige_milli / 1000) as i8
    }
    pub fn add_prestige_milli(&mut self, amount: i32) {
        self.prestige_milli = self
            .prestige_milli
            .saturating_add(amount)
            .clamp(-100_000, 100_000);
    }
    pub fn add_legitimacy_milli(&mut self, amount: i32) {
        self.legitimacy_milli = self
            .legitimacy_milli
            .saturating_add_signed(amount)
            .min(100_000);
    }

    pub fn new(tag: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            absolutism_milli: 0,
            mercantilism_milli: default_mercantilism_milli(),
            capital: None,
            merchants: Default::default(),
            accepted_cultures: Default::default(),
            primary_culture: None,
            religion: None,
            secondary_religion: None,
            adm_tech: None,
            dip_tech: None,
            mil_tech: None,
            opening_court: Default::default(),
            monarch: None,
            heir: None,
            consort: None,
            idea_groups: Vec::new(),
            finances: CountryFinances::default(),
            monarch_power: MonarchPowerPool::default(),
            stability: 0,
            prestige_milli: 0,
            legitimacy_milli: 100_000,
            government_balances: None,
            war_exhaustion_milli: 0,
            manpower: None,
            military: None,
            dynamic_meta: None,
            government: None,
            reform_progress_milli: 0,
            government_mechanics: GovernmentMechanicState::default(),
            faith_resources: FaithResourceState::default(),
            policies: PolicyState::default(),
            parliament: Default::default(),
        }
    }

    pub fn new_dynamic(tag: impl Into<String>, meta: DynamicCountryMeta) -> Self {
        Self {
            dynamic_meta: Some(meta),
            ..Self::new(tag)
        }
    }

    pub fn idea_groups(&self) -> &[crate::IdeaGroupProgress] {
        &self.idea_groups
    }

    pub(crate) fn retag(&mut self, tag: &str) {
        tag.clone_into(&mut self.tag);
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    /// 只读查看本国政府机制私有台账。
    pub fn government_mechanics(&self) -> &GovernmentMechanicState {
        &self.government_mechanics
    }

    /// 只读查看本国信仰资源私有状态。
    pub fn faith_resources(&self) -> &FaithResourceState {
        &self.faith_resources
    }

    /// 只读查看本国政策私有状态。
    pub fn policies(&self) -> &PolicyState {
        &self.policies
    }
    pub fn parliament(&self) -> &crate::ParliamentState {
        &self.parliament
    }
}

/// 宫廷中的君主、继承人或配偶，持有其身份和三项能力。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourtPerson {
    pub name: String,
    pub adm: u32,
    pub dip: u32,
    pub mil: u32,
    #[serde(default)]
    pub dynasty: Option<String>,
    #[serde(default)]
    pub birth_date: Option<GameDate>,
    #[serde(default)]
    pub female: bool,
}

impl CourtPerson {
    /// 按游戏日期 `date` 返回已满的周岁；没有出生日期或尚未出生时返回 `None`。
    pub fn age_at(&self, date: GameDate) -> Option<u16> {
        let birth = self.birth_date.filter(|&birth| birth <= date)?;
        let before_birthday = (date.month(), date.day()) < (birth.month(), birth.day());
        Some((date.year() - birth.year()) as u16 - u16::from(before_birthday))
    }
}
