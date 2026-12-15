// SPDX-License-Identifier: GPL-3.0-only

use crate::{ModifierKey, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize)]
pub struct PapalActionDef {
    pub id: String,
    pub influence_cost: u32,
    pub curia_treasury_cost: u32,
    pub potential: crate::script::TriggerExpr,
    pub allow: crate::script::TriggerExpr,
    pub effect: Vec<crate::script::EffectStmt>,
    pub ai_will_do: crate::script::WeightSpec,
}

#[derive(Debug, Clone, Serialize)]
pub struct GoldenBullDef {
    pub id: String,
    pub potential: crate::script::TriggerExpr,
    pub trigger: crate::script::TriggerExpr,
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub mechanics: BTreeSet<String>,
    pub ai_will_do: crate::script::WeightSpec,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PapacyRules {
    pub great_power_count: usize,
    pub amount_of_active_cardinals: u32,
    pub amount_of_future_cardinals: u32,
    pub max_religious_center_spread_distance: crate::Money,
    pub conversion_zeal_duration: u32,
    pub number_of_possible_cardinals: u32,
    pub papal_tithe_minimum_division_of_land: crate::Money,
    pub papal_tithe_yearly_level_1: crate::Money,
    pub papal_tithe_yearly_level_2: crate::Money,
    pub papal_tithe_yearly_level_3: crate::Money,
    pub papal_tithe_yearly_level_4: crate::Money,
    pub appoint_cardinal_influence: crate::Money,
    pub appoint_cardinal_corruption: crate::Money,
    pub appoint_cardinal_influence_papal_state: crate::Money,
    pub appoint_cardinal_total_factor: crate::Money,
    pub appoint_cardinal_country_factor: crate::Money,
    pub appoint_cardinal_minimum_cost: crate::Money,
    pub reform_desire_prov_conversion_speed_modifier: crate::Money,
    pub religion: String,
    pub papal_tag: String,
    pub seat_of_papacy: u32,
    pub election_cost: u32,
    pub invest_step: u32,
    pub max_papal_influence_milli: u32,
    pub yearly_influence_base_milli: i32,
    pub yearly_influence_per_cardinal_milli: i32,
    pub yearly_pope_invest_per_cardinal_milli: i32,
    pub min_cardinals: usize,
    pub max_cardinals: usize,
    pub max_cardinals_per_country: usize,
    pub min_cardinal_dev: u32,
    pub country_dev_divider: u32,
    pub pick_golden_bull_cost: crate::Money,
    pub papal_tithe_permille: u32,
    pub buy_indulgence_income_permille: u32,
    pub buy_indulgence_excomm_mult_permille: u32,
    pub buy_indulgence_years: u16,
    pub buy_indulgence_treasury_permille: u32,
    pub excommunicate_cooldown_months: u16,
    pub min_influence_prevent_excomm_milli: u32,
    pub crusade_timeout_years: u16,
    pub reform_desire_per_year_milli: u32,
    pub max_christian_reform_centers: usize,
    pub actions: Vec<PapalActionDef>,
    pub golden_bulls: Vec<GoldenBullDef>,
    pub curia_controller_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub bought_indulgence_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub crusader_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub excommunicated_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub cardinals_institution_growth: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryPapacySlot {
    #[serde(default)]
    pub influence_milli: u32,
    #[serde(default)]
    pub invested_influence: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bought_indulgence_until: Option<crate::GameDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PapacyState {
    #[serde(default)]
    pub papal_tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<String>,
    #[serde(default)]
    pub curia_treasury: crate::Money,
    #[serde(default)]
    pub reform_desire_milli: u32,
    #[serde(default = "default_scale_permille")]
    pub reform_desire_scale_permille: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_golden_bull: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cardinal_provinces: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub countries: BTreeMap<String, CountryPapacySlot>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub excommunicated: BTreeMap<String, crate::GameDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excommunicate_cooldown_until: Option<crate::GameDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crusade_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crusade_until: Option<crate::GameDate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reformation_centers: BTreeMap<u32, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protestant_enabled_on: Option<crate::GameDate>,
    #[serde(default)]
    pub(crate) rng: augustus_engine::rng::RandomStream,
}
fn default_scale_permille() -> u32 {
    1000
}

impl Default for PapacyState {
    fn default() -> Self {
        Self {
            reform_desire_scale_permille: default_scale_permille(),
            papal_tag: Default::default(),
            controller: Default::default(),
            curia_treasury: Default::default(),
            reform_desire_milli: Default::default(),
            active_golden_bull: Default::default(),
            cardinal_provinces: Default::default(),
            countries: Default::default(),
            excommunicated: Default::default(),
            excommunicate_cooldown_until: Default::default(),
            crusade_target: Default::default(),
            crusade_until: Default::default(),
            reformation_centers: Default::default(),
            protestant_enabled_on: Default::default(),
            rng: Default::default(),
        }
    }
}

impl PapacyState {
    pub fn rng_count(&self) -> u64 {
        self.rng.count()
    }
    pub fn rng_state(&self) -> u64 {
        self.rng.state()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PapacyError {
    #[error("papacy.not_catholic")]
    NotCatholic,
    #[error("papacy.not_controller")]
    NotController,
    #[error("papacy.unknown_action")]
    UnknownAction,
    #[error("papacy.action_not_allowed")]
    ActionNotAllowed,
    #[error("papacy.insufficient_influence")]
    InsufficientInfluence,
    #[error("papacy.insufficient_curia_treasury")]
    InsufficientCuriaTreasury,
    #[error("papacy.insufficient_ducats")]
    InsufficientDucats,
    #[error("papacy.unknown_golden_bull")]
    UnknownGoldenBull,
    #[error("papacy.golden_bull_not_allowed")]
    GoldenBullNotAllowed,
    #[error("papacy.golden_bull_already_active")]
    GoldenBullAlreadyActive,
    #[error("papacy.excommunicate_on_cooldown")]
    ExcommunicateOnCooldown,
    #[error("papacy.target_not_excommunicable")]
    TargetNotExcommunicable,
    #[error("papacy.target_not_excommunicated")]
    TargetNotExcommunicated,
    #[error("papacy.crusade_active")]
    CrusadeActive,
    #[error("papacy.invalid_crusade_target")]
    InvalidCrusadeTarget,
    #[error("papacy.crusade_age_expired")]
    CrusadeAgeExpired,
}

impl PapacyError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::NotCatholic => "papacy.not_catholic",
            Self::NotController => "papacy.not_controller",
            Self::UnknownAction => "papacy.unknown_action",
            Self::ActionNotAllowed => "papacy.action_not_allowed",
            Self::InsufficientInfluence => "papacy.insufficient_influence",
            Self::InsufficientCuriaTreasury => "papacy.insufficient_curia_treasury",
            Self::InsufficientDucats => "papacy.insufficient_ducats",
            Self::UnknownGoldenBull => "papacy.unknown_golden_bull",
            Self::GoldenBullNotAllowed => "papacy.golden_bull_not_allowed",
            Self::GoldenBullAlreadyActive => "papacy.golden_bull_already_active",
            Self::ExcommunicateOnCooldown => "papacy.excommunicate_on_cooldown",
            Self::TargetNotExcommunicable => "papacy.target_not_excommunicable",
            Self::TargetNotExcommunicated => "papacy.target_not_excommunicated",
            Self::CrusadeActive => "papacy.crusade_active",
            Self::InvalidCrusadeTarget => "papacy.invalid_crusade_target",
            Self::CrusadeAgeExpired => "papacy.crusade_age_expired",
        }
    }
}

impl World {
    pub fn cardinal_count(&self, tag: &str) -> usize {
        self.papacy
            .cardinal_provinces
            .iter()
            .filter(|&&id| self.province(id).and_then(|p| p.owner.as_deref()) == Some(tag))
            .count()
    }
}

/// 分项与总值均为每月千分之一点，最后一项计入时代倍率和取整差额。
pub fn monthly_papal_influence_milli(w: &World, tag: &str) -> crate::ScoreBreakdown {
    let r = &w.papacy_rules;
    if r.papal_tag.is_empty()
        || tag == r.papal_tag
        || w.country(tag).and_then(|c| c.religion.as_deref()) != Some(&r.religion)
    {
        return (0, vec![]);
    }
    let mut parts = vec![
        ("base", r.yearly_influence_base_milli),
        (
            "cardinals",
            w.cardinal_count(tag) as i32 * r.yearly_influence_per_cardinal_milli,
        ),
        (
            "opinion",
            w.opinion_milli(tag, &r.papal_tag).unwrap_or_default() / 200,
        ),
        (
            "papal_influence",
            (w.country_flat(tag, ModifierKey::PapalInfluence) * crate::Money::from(1000))
                .round()
                .try_into()
                .unwrap_or_default(),
        ),
    ];
    let yearly: i64 = parts.iter().map(|p| i64::from(p.1)).sum();
    let monthly = (yearly * w.papacy_factor_permille() / 12000).max(0) as i32;
    let mut subtotal = 0;
    for (_, v) in &mut parts {
        *v /= 12;
        subtotal += *v;
    }
    parts.push(("age_and_rounding", monthly - subtotal));
    (monthly, parts)
}

/// 按最大余数分配千分比，同余时按国家标签排序。
pub fn curia_election_chances(w: &World) -> BTreeMap<String, u32> {
    let mut result = BTreeMap::new();
    let total: u64 = w
        .papacy
        .countries
        .values()
        .map(|s| u64::from(s.invested_influence))
        .sum();
    if total == 0 {
        return result;
    }
    let mut remainders = Vec::new();
    for (tag, s) in &w.papacy.countries {
        if s.invested_influence == 0 {
            continue;
        }
        let numerator = u64::from(s.invested_influence) * 1000;
        result.insert(tag.clone(), (numerator / total) as u32);
        remainders.push((std::cmp::Reverse(numerator % total), tag));
    }
    remainders.sort_unstable();
    let left = 1000 - result.values().sum::<u32>();
    for (_, tag) in remainders.into_iter().take(left as usize) {
        *result.get_mut(tag).unwrap() += 1;
    }
    result
}

pub fn monthly_reform_desire_milli(w: &World) -> i32 {
    let r = &w.papacy_rules;
    if r.papal_tag.is_empty() {
        return 0;
    }
    // 神职压力按有领土的信教国家计，达到六十国后饱和，避免碎片化放大增速。
    let count = w
        .country_entries()
        .filter(|(t, c)| {
            c.religion.as_deref() == Some(&r.religion) && w.owned_land_provinces(t).next().is_some()
        })
        .take(60)
        .count() as i64;
    let drift = i64::from(r.reform_desire_per_year_milli) / 12
        + count * 18 * w.papacy_factor_permille() / 10000;
    (drift * i64::from(w.papacy.reform_desire_scale_permille) / 1000) as i32
}

impl World {
    pub(crate) fn reformation_faith(&self) -> &str {
        let faith = &self.hre_rules.default_heretic_religion;
        if faith.is_empty() {
            "protestant"
        } else {
            faith
        }
    }

    /// 按省份发展度加权、不放回抽取初始枢机席位。
    pub fn with_opening_papacy(self, rules: PapacyRules, date: crate::GameDate) -> Self {
        let mut state = PapacyState {
            papal_tag: rules.papal_tag.clone(),
            ..Default::default()
        };
        if rules.papal_tag.is_empty() {
            return self.with_papacy(rules, state);
        }
        if self.owned_land_provinces(&rules.papal_tag).next().is_some() {
            state.controller = Some(rules.papal_tag.clone());
        }
        if self.enabled_religions().contains(self.reformation_faith()) {
            state.reform_desire_milli = 100_000;
            state.protestant_enabled_on = Some(
                self.religion_enable_date(self.reformation_faith())
                    .filter(|&enabled| enabled <= date)
                    .unwrap_or(date),
            );
        }
        for (tag, c) in self.country_entries() {
            if c.religion.as_ref() == Some(&rules.religion)
                && self.owned_land_provinces(tag).next().is_some()
            {
                state.countries.insert(tag.clone(), Default::default());
            }
        }
        let mut pool: Vec<_> = self
            .active_land()
            .filter_map(|id| {
                let p = self.province(id)?;
                let owner = p.owner.as_ref()?;
                let weight = p.development.total()?;
                (weight >= u64::from(rules.min_cardinal_dev)
                    && state.countries.contains_key(owner)
                    && p.religion.as_ref() == Some(&rules.religion)
                    && self.script_geography.get(&id)?.continent.as_deref() == Some("europe"))
                .then_some((id, owner, weight))
            })
            .collect();
        let mut seats = BTreeMap::new();
        while state.cardinal_provinces.len() < rules.min_cardinals.min(rules.max_cardinals)
            && rules.max_cardinals_per_country > 0
        {
            let sum = pool.iter().map(|item| item.2).sum();
            if sum == 0 {
                break;
            }
            let mut roll = state.rng.next_bounded(sum);
            let index = pool
                .iter()
                .position(|&(_, _, weight)| {
                    if roll < weight {
                        return true;
                    }
                    roll -= weight;
                    false
                })
                .expect("bounded cardinal draw");
            let (id, tag, _) = pool.swap_remove(index);
            state.cardinal_provinces.insert(id);
            let count = seats.entry(tag).or_insert(0);
            *count += 1;
            if *count == rules.max_cardinals_per_country {
                pool.retain(|item| item.1 != tag);
            }
        }
        self.with_papacy(rules, state)
    }
}
