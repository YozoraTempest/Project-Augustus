// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ModifierKey, ModifierValue, PapacyError, curia_election_chances, monthly_papal_influence_milli,
    monthly_reform_desire_milli,
    script::{EffectStmt, Evaluator, ScopeContext},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PapacyInfluenceEntry {
    pub desc_key: String,
    pub value_milli: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardinalCountryView {
    pub country: String,
    pub cardinals: usize,
    pub invested_influence: u32,
    pub election_chance_permille: u32,
    pub is_own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PapalActionView {
    pub id: String,
    pub influence_cost: u32,
    pub influence_cost_milli: u32,
    pub curia_treasury_cost: u32,
    pub can_trigger: bool,
    pub error_code: Option<String>,
    pub effects: Vec<EffectStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldenBullView {
    pub id: String,
    pub cost: Money,
    pub can_pick: bool,
    pub error_code: Option<String>,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub mechanics: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PapacyOverview {
    pub papal_tag: String,
    pub controller: Option<String>,
    pub curia_treasury: Money,
    pub monthly_tithe: Money,
    pub reform_desire_milli: u32,
    pub monthly_reform_desire_milli: i32,
    pub active_golden_bull: Option<String>,
    pub crusade_target: Option<String>,
    pub crusade_until: Option<GameDate>,
    pub excommunicated: Vec<String>,
    pub own_is_catholic: bool,
    pub own_influence_milli: u32,
    pub own_monthly_influence_milli: i32,
    pub own_influence_breakdown: Vec<PapacyInfluenceEntry>,
    pub papacy_factor_permille: i32,
    pub own_invested: u32,
    pub own_election_chance_permille: u32,
    pub invest_cost: u32,
    pub can_invest: bool,
    pub invest_error_code: Option<String>,
    pub buy_indulgence_cost: Money,
    pub can_buy_indulgence: bool,
    pub buy_indulgence_error_code: Option<String>,
    pub cardinals: Vec<CardinalCountryView>,
    pub actions: Vec<PapalActionView>,
    pub golden_bulls: Vec<GoldenBullView>,
}

/// 常驻机构摘要。直接从当前席位已提交的世界读取，不生成选举或行动报价。
#[derive(Debug, Clone, Copy, Default)]
pub struct InstitutionSummary {
    pub imperial_authority_milli: Option<i32>,
    pub papal_influence_milli: Option<u32>,
}

impl World {
    /// 为当前玩家或观战焦点返回千分单位的机构数值；无资格的机构返回空值。
    pub fn institution_summary(&self, tag: &str) -> InstitutionSummary {
        if !self.is_playable_country(tag) {
            return InstitutionSummary::default();
        }
        let rules = self.papacy_rules();
        let papacy_visible = !self.papacy.papal_tag.is_empty()
            && !rules.papal_tag.is_empty()
            && p_if_catholic(self, tag, &rules.religion);
        InstitutionSummary {
            imperial_authority_milli: (!self.hre.dissolved).then_some(self.hre.authority_milli),
            papal_influence_milli: papacy_visible.then(|| {
                self.papacy
                    .countries
                    .get(tag)
                    .map_or(0, |slot| slot.influence_milli)
            }),
        }
    }
}

impl View<'_> {
    pub(super) fn papacy_overview(&self, tag: &str) -> PapacyOverview {
        let w = self.world;
        let rules = w.papacy_rules();
        let papacy = &w.papacy;
        let own_is_catholic = !rules.papal_tag.is_empty() && p_if_catholic(w, tag, &rules.religion);
        let slot = papacy.countries.get(tag);
        let own_influence_milli = slot.map_or(0, |slot| slot.influence_milli);
        let own_invested = slot.map_or(0, |slot| slot.invested_influence);
        let own_indulgence_active = slot
            .and_then(|slot| slot.bought_indulgence_until)
            .is_some_and(|until| until > self.date);
        let (own_monthly_influence_milli, influence_parts) = monthly_papal_influence_milli(w, tag);
        let own_influence_breakdown = influence_parts
            .into_iter()
            .map(|(desc_key, value_milli)| PapacyInfluenceEntry {
                desc_key: desc_key.to_owned(),
                value_milli,
            })
            .collect();
        let papacy_factor_permille = i32::try_from(w.papacy_factor_permille()).unwrap_or(i32::MAX);
        let monthly_reform_desire_milli = monthly_reform_desire_milli(w);
        let contributors = w.country_entries().filter_map(|(country_tag, country)| {
            (country_tag != &rules.papal_tag
                && self.known(country_tag)
                && country.religion.as_deref() == Some(rules.religion.as_str()))
            .then_some(country_tag.as_str())
        });
        let mut monthly_tithe = Money::ZERO;
        for (country_tag, monthly_tax) in w.monthly_taxes(contributors) {
            let factor = w.country_factor(country_tag, ModifierKey::CuriaTreasuryContribution);
            monthly_tithe += monthly_tax * Money::from(rules.papal_tithe_permille)
                / Money::from(1000)
                * Money::from(factor)
                / Money::from(1000);
        }
        let excommunicated = papacy
            .excommunicated
            .keys()
            .filter(|country| self.known(country))
            .cloned()
            .collect();
        let invest_cost = rules.invest_step.saturating_mul(1000);
        let invest_error = if !own_is_catholic {
            Some(PapacyError::NotCatholic)
        } else if own_influence_milli < invest_cost {
            Some(PapacyError::InsufficientInfluence)
        } else {
            None
        };
        let annual_income = w
            .country_monthly_budget(tag)
            .map(|budget| budget.total_income() * Money::from(12))
            .unwrap_or(Money::ZERO);
        let mut buy_indulgence_cost =
            annual_income * Money::from(rules.buy_indulgence_income_permille) / Money::from(1000);
        if papacy.excommunicated.contains_key(tag) {
            buy_indulgence_cost = buy_indulgence_cost
                * Money::from(rules.buy_indulgence_excomm_mult_permille)
                / Money::from(1000);
        }
        let buy_indulgence_error = if !own_is_catholic {
            Some(PapacyError::NotCatholic)
        } else if own_indulgence_active {
            Some(PapacyError::ActionNotAllowed)
        } else if w
            .country(tag)
            .is_none_or(|country| country.finances.treasury() < buy_indulgence_cost)
        {
            Some(PapacyError::InsufficientDucats)
        } else {
            None
        };
        let chances = curia_election_chances(w);
        let cardinals = papacy
            .countries
            .iter()
            .filter(|(country, _)| self.known(country))
            .map(|(country, slot)| CardinalCountryView {
                country: country.clone(),
                cardinals: w.cardinal_count(country),
                invested_influence: slot.invested_influence,
                election_chance_permille: chances.get(country).copied().unwrap_or(0),
                is_own: country == tag,
            })
            .collect();
        let eval = Evaluator::new(w, self.date, None);
        let scope = ScopeContext::country(tag);
        let cost_factor = w.country_factor(tag, ModifierKey::CuriaPowersCost).max(0) as u64;
        let actions = rules
            .actions
            .iter()
            .map(|action| {
                let influence_cost_milli =
                    u32::try_from(u64::from(action.influence_cost).saturating_mul(cost_factor))
                        .unwrap_or(u32::MAX);
                let error = if !own_is_catholic {
                    Some(PapacyError::NotCatholic)
                } else if !eval.eval_bool(&scope, &action.potential)
                    || !eval.eval_bool(&scope, &action.allow)
                {
                    Some(PapacyError::ActionNotAllowed)
                } else if own_influence_milli < influence_cost_milli {
                    Some(PapacyError::InsufficientInfluence)
                } else if papacy.curia_treasury < Money::from(i64::from(action.curia_treasury_cost))
                {
                    Some(PapacyError::InsufficientCuriaTreasury)
                } else {
                    None
                };
                PapalActionView {
                    id: action.id.clone(),
                    influence_cost: action.influence_cost,
                    influence_cost_milli,
                    curia_treasury_cost: action.curia_treasury_cost,
                    can_trigger: error.is_none(),
                    error_code: error.map(|error| error.error_code().to_owned()),
                    effects: action.effect.clone(),
                }
            })
            .collect();
        let golden_bulls = rules
            .golden_bulls
            .iter()
            .map(|bull| {
                let error = if !own_is_catholic {
                    Some(PapacyError::NotCatholic)
                } else if papacy.controller.as_deref() != Some(tag) {
                    Some(PapacyError::NotController)
                } else if papacy.active_golden_bull.as_deref() == Some(&bull.id) {
                    Some(PapacyError::GoldenBullAlreadyActive)
                } else if !eval.eval_bool(&scope, &bull.potential)
                    || !eval.eval_bool(&scope, &bull.trigger)
                {
                    Some(PapacyError::GoldenBullNotAllowed)
                } else if papacy.curia_treasury < rules.pick_golden_bull_cost {
                    Some(PapacyError::InsufficientCuriaTreasury)
                } else {
                    None
                };
                GoldenBullView {
                    id: bull.id.clone(),
                    cost: rules.pick_golden_bull_cost,
                    can_pick: error.is_none(),
                    error_code: error.map(|error| error.error_code().to_owned()),
                    modifiers: bull.modifiers.clone(),
                    mechanics: bull.mechanics.clone(),
                }
            })
            .collect();
        PapacyOverview {
            papal_tag: papacy.papal_tag.clone(),
            controller: papacy.controller.clone(),
            curia_treasury: papacy.curia_treasury,
            monthly_tithe,
            reform_desire_milli: papacy.reform_desire_milli,
            monthly_reform_desire_milli,
            active_golden_bull: papacy.active_golden_bull.clone(),
            crusade_target: papacy.crusade_target.clone(),
            crusade_until: papacy.crusade_until,
            excommunicated,
            own_is_catholic,
            own_influence_milli,
            own_monthly_influence_milli,
            own_influence_breakdown,
            papacy_factor_permille,
            own_invested,
            own_election_chance_permille: chances.get(tag).copied().unwrap_or(0),
            invest_cost,
            can_invest: invest_error.is_none(),
            invest_error_code: invest_error.map(|error| error.error_code().to_owned()),
            buy_indulgence_cost,
            can_buy_indulgence: buy_indulgence_error.is_none(),
            buy_indulgence_error_code: buy_indulgence_error
                .map(|error| error.error_code().to_owned()),
            cardinals,
            actions,
            golden_bulls,
        }
    }
}

fn p_if_catholic(w: &World, tag: &str, religion: &str) -> bool {
    w.country(tag)
        .and_then(|country| country.religion.as_deref())
        == Some(religion)
}
