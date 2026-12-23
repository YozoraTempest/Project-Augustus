// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ConditionalModifier, ConditionalScale, CountryEstateSlot, CountryEstateState, EstateDef,
    EstateError, EstateModifierBundle, EstateRules, ModifierKey, ModifierValue,
    script::{Evaluator, ScopeContext},
};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstatesOverview {
    pub crown_land_milli: u32,
    pub crown_land_bonus_key: Option<String>,
    pub crown_land_modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub interactions: Vec<CrownLandInteractionView>,
    pub active_agenda: Option<EstateAgendaView>,
    pub pending_diet_offers: Vec<EstateAgendaView>,
    pub estates: Vec<EstateSlotOverview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrownLandInteractionView {
    pub id: String,
    pub can_trigger: bool,
    pub error_code: Option<String>,
    pub cooldown_until: Option<GameDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstateAgendaView {
    pub estate_id: String,
    pub agenda_id: String,
    pub target_province: Option<u32>,
    pub expires_on: Option<GameDate>,
    pub remaining_days: Option<u32>,
    pub task_requirements_met: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstateSlotOverview {
    pub estate_id: String,
    pub icon_index: u8,
    pub color_rgb: [u8; 3],
    pub loyalty_milli: u32,
    pub loyalty_equilibrium_milli: u32,
    pub loyalty_breakdown: Vec<EstateBreakdownEntry>,
    pub influence_milli: u32,
    pub influence_breakdown: Vec<EstateBreakdownEntry>,
    pub land_share_milli: u32,
    pub tier: EstateTier,
    pub active_modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub granted_privileges: Vec<GrantedPrivilegeView>,
    pub available_privileges: Vec<AvailablePrivilegeView>,
}

/// 单机侧栏的一行阶层数据，含该行悬浮提示所需的忠诚度明细。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstateOutlinerRow {
    pub estate_id: String,
    pub loyalty_milli: u32,
    pub loyalty_equilibrium_milli: u32,
    pub loyalty_breakdown: Vec<EstateBreakdownEntry>,
    pub influence_milli: u32,
    pub land_share_milli: u32,
    pub tier: EstateTier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstateBreakdownEntry {
    pub desc_key: String,
    pub value_milli: i32,
    pub expires_on: Option<GameDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedPrivilegeView {
    pub id: String,
    pub icon_id: String,
    pub granted_on: GameDate,
    pub cooldown_until: Option<GameDate>,
    pub loyalty_milli: i32,
    pub influence_milli: i32,
    pub land_share_milli: i32,
    pub max_absolutism: i32,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub can_revoke: bool,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailablePrivilegeView {
    pub id: String,
    pub icon_id: String,
    pub cooldown_years: u16,
    pub loyalty_milli: i32,
    pub influence_milli: i32,
    pub land_share_milli: i32,
    pub max_absolutism: i32,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub can_select: bool,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstateTier {
    Happy,
    Neutral,
    Angry,
}

fn scale_milli(value: i64, scale: i64) -> i64 {
    ((i128::from(value) * i128::from(scale)) / 100_000) as i64
}

fn scale_modifier(value: ModifierValue, scale: i64) -> ModifierValue {
    if scale == 100_000 {
        return value;
    }
    match value {
        ModifierValue::Flat(v) => {
            ModifierValue::Flat(v * Money::from(scale) / Money::from(100_000))
        }
        ModifierValue::Permille(v) => ModifierValue::Permille(scale_milli(v, scale)),
    }
}

fn bundle_modifiers(
    benefits: &EstateModifierBundle,
    penalties: &EstateModifierBundle,
) -> Vec<(ModifierKey, ModifierValue)> {
    benefits
        .modifiers
        .iter()
        .chain(&penalties.modifiers)
        .copied()
        .collect()
}

/// 按脚本声明顺序遍历现有阶层，其余状态项按阶层标识排在末尾。
fn estate_slots<'a>(
    rules: &'a EstateRules,
    state: &'a CountryEstateState,
) -> impl Iterator<Item = (&'a str, Option<&'a EstateDef>, &'a CountryEstateSlot)> {
    let declared: BTreeSet<_> = rules
        .definitions
        .iter()
        .map(|def| def.id.as_str())
        .collect();
    rules
        .definitions
        .iter()
        .filter_map(|def| {
            let slot = state.slots.get(&def.id)?;
            Some((def.id.as_str(), Some(def), slot))
        })
        .chain(
            state
                .slots
                .iter()
                .filter(move |(id, _)| !declared.contains(id.as_str()))
                .map(|(id, slot)| (id.as_str(), None, slot)),
        )
}

impl View<'_> {
    pub(super) fn estates_overview(&self, tag: &str) -> EstatesOverview {
        let w = self.world;
        let rules = w.estate_rules();
        let empty = CountryEstateState::default();
        let state = w.estates.countries.get(tag).unwrap_or(&empty);
        let eval = Evaluator::new(w, self.date, None);
        let scope = ScopeContext::country(tag);

        let crown_land_milli = state.crown_land_milli;
        let bonus = rules.crown_land.bonus_at(crown_land_milli);
        let crown_land_bonus_key = bonus.map(|b| b.key.clone());
        let crown_land_modifiers = bonus.map(|b| b.modifiers.clone()).unwrap_or_default();

        let interactions = rules
            .crown_land
            .interactions
            .iter()
            .map(|def| {
                let cooldown_until = state
                    .interaction_cooldowns
                    .get(&def.id)
                    .copied()
                    .filter(|&until| until > self.date);
                let error = if cooldown_until.is_some() {
                    Some(EstateError::InteractionOnCooldown)
                } else if !eval.eval_bool(&scope, &def.trigger) {
                    Some(EstateError::InteractionNotAllowed)
                } else {
                    None
                };
                CrownLandInteractionView {
                    id: def.id.clone(),
                    can_trigger: error.is_none(),
                    error_code: error.map(|e| e.error_code().to_owned()),
                    cooldown_until,
                }
            })
            .collect();

        let agenda_view = |estate_id: &str,
                           agenda_id: &str,
                           target_province: Option<u32>,
                           expires_on: Option<GameDate>|
         -> EstateAgendaView {
            let task_requirements_met = rules
                .agendas
                .get(agenda_id)
                .is_some_and(|a| eval.eval_bool(&scope, &a.task_requirements));
            EstateAgendaView {
                estate_id: estate_id.to_owned(),
                agenda_id: agenda_id.to_owned(),
                target_province,
                expires_on,
                remaining_days: expires_on.map(|end| self.date.days_until(end).max(0) as u32),
                task_requirements_met,
            }
        };
        let active_agenda = state.active_agenda.as_ref().map(|a| {
            agenda_view(
                &a.estate_id,
                &a.agenda_id,
                a.target_province,
                Some(a.expires_on),
            )
        });
        let pending_diet_offers = state
            .pending_diet_offers
            .iter()
            .map(|o| agenda_view(&o.estate_id, &o.agenda_id, o.target_province, None))
            .collect();

        let estates = estate_slots(rules, state)
            .map(|(id, def, slot)| {
                self.slot_overview(tag, id, def, slot, state, rules, &eval, &scope)
            })
            .collect();
        EstatesOverview {
            crown_land_milli,
            crown_land_bonus_key,
            crown_land_modifiers,
            interactions,
            active_agenda,
            pending_diet_offers,
            estates,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn slot_overview(
        &self,
        tag: &str,
        estate_id: &str,
        def: Option<&EstateDef>,
        slot: &CountryEstateSlot,
        state: &CountryEstateState,
        rules: &EstateRules,
        eval: &Evaluator,
        scope: &ScopeContext,
    ) -> EstateSlotOverview {
        let mut influence_breakdown = Vec::new();
        let EstateOutlinerRow {
            estate_id: owned_id,
            loyalty_milli,
            loyalty_equilibrium_milli,
            loyalty_breakdown,
            influence_milli,
            land_share_milli,
            tier,
        } = self.world.estate_summary(
            tag,
            estate_id,
            def,
            slot,
            state,
            rules,
            eval,
            scope,
            Some(&mut influence_breakdown),
        );
        let active_modifiers = def.map_or_else(Vec::new, |def| {
            let bundle = match tier {
                EstateTier::Happy => &def.country_modifier_happy,
                EstateTier::Neutral => &def.country_modifier_neutral,
                EstateTier::Angry => &def.country_modifier_angry,
            };
            let scale = if influence_milli >= rules.influence_levels_milli[2] {
                100_000
            } else if influence_milli >= rules.influence_levels_milli[1] {
                75_000
            } else if influence_milli >= rules.influence_levels_milli[0] {
                50_000
            } else {
                25_000
            };
            bundle
                .modifiers
                .iter()
                .map(|&(key, value)| (key, scale_modifier(value, scale)))
                .collect()
        });

        let granted_privileges: Vec<GrantedPrivilegeView> = slot
            .privileges
            .iter()
            .map(|granted| {
                let def = rules.privileges.get(&granted.id);
                let error = match def {
                    None => Some(EstateError::UnknownPrivilege),
                    Some(def) => {
                        if granted
                            .cooldown_until
                            .is_some_and(|until| until > self.date)
                        {
                            Some(EstateError::PrivilegeOnCooldown)
                        } else if !eval.eval_bool(scope, &def.can_revoke) {
                            Some(EstateError::CannotRevoke)
                        } else if loyalty_milli < influence_milli {
                            Some(EstateError::LoyaltyBelowInfluence)
                        } else {
                            None
                        }
                    }
                };
                GrantedPrivilegeView {
                    id: granted.id.clone(),
                    icon_id: def.map(|d| d.icon_id.clone()).unwrap_or_default(),
                    granted_on: granted.granted_on,
                    cooldown_until: granted.cooldown_until,
                    loyalty_milli: def.map_or(0, |d| d.loyalty_milli),
                    influence_milli: def.map_or(0, |d| d.influence_milli),
                    land_share_milli: def.map_or(0, |d| d.land_share_milli),
                    max_absolutism: def.map_or(0, |d| d.max_absolutism),
                    modifiers: def
                        .map_or_else(Vec::new, |d| bundle_modifiers(&d.benefits, &d.penalties)),
                    can_revoke: error.is_none(),
                    error_code: error.map(|e| e.error_code().to_owned()),
                }
            })
            .collect();

        let mut available_privileges = Vec::new();
        let mut seen_privileges = BTreeSet::new();
        let declared = def.map(|d| d.privileges.as_slice()).unwrap_or(&[]);
        for id in declared {
            if let Some(p) = rules.privileges.get(id)
                && seen_privileges.insert(p.id.clone())
            {
                available_privileges.push(available_privilege(p, slot, state, rules, eval, scope));
            }
        }
        for p in rules.privileges.values() {
            if p.estate_id == estate_id && seen_privileges.insert(p.id.clone()) {
                available_privileges.push(available_privilege(p, slot, state, rules, eval, scope));
            }
        }

        let mut seen_grants = BTreeSet::new();
        let granted_privileges = granted_privileges
            .into_iter()
            .filter(|p| seen_grants.insert(p.id.clone()))
            .collect();

        EstateSlotOverview {
            estate_id: owned_id,
            icon_index: def.map_or(0, |d| d.icon_index),
            color_rgb: def.map_or([0; 3], |d| d.color_rgb),
            loyalty_milli,
            loyalty_equilibrium_milli,
            loyalty_breakdown,
            influence_milli,
            influence_breakdown,
            land_share_milli,
            tier,
            active_modifiers,
            granted_privileges,
            available_privileges,
        }
    }
}

impl World {
    /// 读取 `tag` 国家在 `date` 当天的单机侧栏阶层行；无可玩国家或阶层时返回空列表。
    pub fn estate_outliner_rows(&self, tag: &str, date: GameDate) -> Vec<EstateOutlinerRow> {
        let Some(state) = self.estates.countries.get(tag) else {
            return Vec::new();
        };
        if !self.is_playable_country(tag) {
            return Vec::new();
        }
        let rules = self.estate_rules();
        let eval = Evaluator::new(self, date, None);
        let scope = ScopeContext::country(tag);
        estate_slots(rules, state)
            .map(|(id, def, slot)| {
                self.estate_summary(tag, id, def, slot, state, rules, &eval, &scope, None)
            })
            .collect()
    }

    /// 用同一套脚本规则汇总当前阶层；完整面板可同时收集影响力明细。
    #[allow(clippy::too_many_arguments)]
    fn estate_summary(
        &self,
        tag: &str,
        estate_id: &str,
        def: Option<&EstateDef>,
        slot: &CountryEstateSlot,
        state: &CountryEstateState,
        rules: &EstateRules,
        eval: &Evaluator,
        scope: &ScopeContext,
        mut influence_breakdown: Option<&mut Vec<EstateBreakdownEntry>>,
    ) -> EstateOutlinerRow {
        let w = self;
        let mut record_influence = |desc_key: &str, value_milli, expires_on| {
            if let Some(rows) = &mut influence_breakdown {
                rows.push(EstateBreakdownEntry {
                    desc_key: desc_key.to_owned(),
                    value_milli,
                    expires_on,
                });
            }
        };
        let mut loyalty = i64::from(rules.default_loyalty_milli);
        let mut loyalty_breakdown = vec![EstateBreakdownEntry {
            desc_key: "estate_base_loyalty".into(),
            value_milli: i32::try_from(rules.default_loyalty_milli).unwrap_or(i32::MAX),
            expires_on: None,
        }];
        let base_influence = def.map_or(0, |d| i64::from(d.base_influence_milli));
        let mut influence = base_influence;
        record_influence(
            "estate_base_influence",
            i32::try_from(base_influence).unwrap_or(i32::MAX),
            None,
        );
        let land_scale = i64::from(slot.land_share_milli.min(100_000));
        let land_influence = def.map_or(0, |def| {
            let land = i64::from(slot.land_share_milli)
                * i64::from(rules.influence_per_dev_permille)
                / 1000
                * i64::from(def.influence_from_dev_permille)
                / 1000;
            land.min(i64::from(rules.max_influence_from_dev_milli))
        });
        influence += land_influence;
        record_influence(
            "estate_land_share",
            i32::try_from(land_influence).unwrap_or(i32::MAX),
            None,
        );
        let all_influence = 100 * w.country_rate(tag, ModifierKey::AllEstateInfluenceModifier);
        influence += all_influence;
        record_influence(
            "all_estate_influence_modifier",
            i32::try_from(all_influence).unwrap_or(i32::MAX),
            None,
        );
        let equilibrium_modifier =
            100 * w.country_rate(tag, ModifierKey::AllEstateLoyaltyEquilibrium);
        loyalty += equilibrium_modifier;
        loyalty_breakdown.push(EstateBreakdownEntry {
            desc_key: "all_estate_loyalty_equilibrium".into(),
            value_milli: i32::try_from(equilibrium_modifier).unwrap_or(i32::MAX),
            expires_on: None,
        });

        if let Some(def) = def {
            for m in &def.loyalty_modifiers {
                if eval.eval_bool(scope, &m.trigger) {
                    loyalty += i64::from(m.value_milli);
                    loyalty_breakdown.push(EstateBreakdownEntry {
                        desc_key: m.desc_key.clone(),
                        value_milli: m.value_milli,
                        expires_on: None,
                    });
                }
            }
            for m in &def.influence_modifiers {
                if eval.eval_bool(scope, &m.trigger) {
                    influence += i64::from(m.value_milli);
                    record_influence(&m.desc_key, m.value_milli, None);
                }
            }
            if let Some(v) = def
                .land_ownership_modifier
                .estate_loyalty_milli
                .get(estate_id)
            {
                let scaled = scale_milli(i64::from(*v), land_scale);
                loyalty += scaled;
                loyalty_breakdown.push(EstateBreakdownEntry {
                    desc_key: "estate_land_ownership_modifier".into(),
                    value_milli: scaled as i32,
                    expires_on: None,
                });
            }
            if let Some(v) = def
                .land_ownership_modifier
                .estate_influence_milli
                .get(estate_id)
            {
                let scaled = scale_milli(i64::from(*v), land_scale);
                influence += scaled;
                record_influence("estate_land_ownership_modifier", scaled as i32, None);
            }
        }
        for m in &slot.loyalty_modifiers {
            if m.expires_on > eval.date {
                loyalty += i64::from(m.value_milli);
                loyalty_breakdown.push(EstateBreakdownEntry {
                    desc_key: m.desc_key.clone(),
                    value_milli: m.value_milli,
                    expires_on: Some(m.expires_on),
                });
            }
        }
        for m in &slot.influence_modifiers {
            if m.expires_on > eval.date {
                influence += i64::from(m.value_milli);
                record_influence(&m.desc_key, m.value_milli, Some(m.expires_on));
            }
        }

        let mut conditionals: Vec<(&str, &ConditionalModifier)> = Vec::new();
        for (owner, other) in &state.slots {
            for granted in &other.privileges {
                let Some(privilege) = rules.privileges.get(&granted.id) else {
                    continue;
                };
                if owner == estate_id {
                    loyalty += i64::from(privilege.loyalty_milli);
                    influence += i64::from(privilege.influence_milli);
                    if privilege.loyalty_milli != 0 {
                        loyalty_breakdown.push(EstateBreakdownEntry {
                            desc_key: privilege.id.clone(),
                            value_milli: privilege.loyalty_milli,
                            expires_on: None,
                        });
                    }
                    if privilege.influence_milli != 0 {
                        record_influence(&privilege.id, privilege.influence_milli, None);
                    }
                }
                for bundle in [&privilege.benefits, &privilege.penalties] {
                    if let Some(v) = bundle.estate_loyalty_milli.get(estate_id) {
                        loyalty += i64::from(*v);
                        if *v != 0 {
                            loyalty_breakdown.push(EstateBreakdownEntry {
                                desc_key: privilege.id.clone(),
                                value_milli: *v,
                                expires_on: None,
                            });
                        }
                    }
                    if let Some(v) = bundle.estate_influence_milli.get(estate_id) {
                        influence += i64::from(*v);
                        if *v != 0 {
                            record_influence(&privilege.id, *v, None);
                        }
                    }
                }
                if let Some(v) = privilege
                    .modifier_by_land_ownership
                    .estate_loyalty_milli
                    .get(estate_id)
                {
                    let scaled = scale_milli(i64::from(*v), land_scale);
                    loyalty += scaled;
                    if scaled != 0 {
                        loyalty_breakdown.push(EstateBreakdownEntry {
                            desc_key: privilege.id.clone(),
                            value_milli: scaled as i32,
                            expires_on: None,
                        });
                    }
                }
                if let Some(v) = privilege
                    .modifier_by_land_ownership
                    .estate_influence_milli
                    .get(estate_id)
                {
                    let scaled = scale_milli(i64::from(*v), land_scale);
                    influence += scaled;
                    if scaled != 0 {
                        record_influence(&privilege.id, scaled as i32, None);
                    }
                }
                for conditional in &privilege.conditional_modifiers {
                    if eval.eval_bool(scope, &conditional.trigger) {
                        conditionals.push((privilege.id.as_str(), conditional));
                    }
                }
            }
        }

        let provisional_loyalty = loyalty.clamp(0, 100_000);
        let provisional_influence = influence.clamp(0, 100_000);
        for (privilege_id, conditional) in conditionals {
            let scale = match conditional.scale {
                ConditionalScale::None => 100_000,
                ConditionalScale::Influence => provisional_influence,
                ConditionalScale::Loyalty => provisional_loyalty,
            };
            if let Some(v) = conditional.bundle.estate_loyalty_milli.get(estate_id) {
                let scaled = scale_milli(i64::from(*v), scale);
                loyalty += scaled;
                if scaled != 0 {
                    loyalty_breakdown.push(EstateBreakdownEntry {
                        desc_key: privilege_id.to_owned(),
                        value_milli: scaled as i32,
                        expires_on: None,
                    });
                }
            }
            if let Some(v) = conditional.bundle.estate_influence_milli.get(estate_id) {
                let scaled = scale_milli(i64::from(*v), scale);
                influence += scaled;
                if scaled != 0 {
                    record_influence(privilege_id, scaled as i32, None);
                }
            }
        }

        let loyalty_total = loyalty.clamp(0, 100_000);
        if loyalty_total != loyalty {
            loyalty_breakdown.push(EstateBreakdownEntry {
                desc_key: "estate_loyalty_clamp".into(),
                value_milli: (loyalty_total - loyalty) as i32,
                expires_on: None,
            });
        }
        let influence_total = influence.clamp(0, 100_000);
        if influence_total != influence {
            record_influence(
                "estate_influence_clamp",
                (influence_total - influence) as i32,
                None,
            );
        }
        let loyalty_milli = slot.loyalty_milli.min(100_000);
        let tier = if loyalty_milli >= rules.happy_threshold_milli {
            EstateTier::Happy
        } else if loyalty_milli >= rules.angry_threshold_milli {
            EstateTier::Neutral
        } else {
            EstateTier::Angry
        };
        EstateOutlinerRow {
            estate_id: estate_id.to_owned(),
            loyalty_milli,
            loyalty_equilibrium_milli: loyalty_total as u32,
            loyalty_breakdown,
            influence_milli: influence_total as u32,
            land_share_milli: slot.land_share_milli.min(100_000),
            tier,
        }
    }
}

fn available_privilege(
    p: &crate::EstatePrivilegeDef,
    slot: &CountryEstateSlot,
    state: &CountryEstateState,
    rules: &EstateRules,
    eval: &Evaluator,
    scope: &ScopeContext,
) -> AvailablePrivilegeView {
    let error = if slot.privileges.iter().any(|g| g.id == p.id) {
        Some(EstateError::PrivilegeAlreadyGranted)
    } else if rules.max_concurrent_privileges > 0
        && slot.privileges.len() >= rules.max_concurrent_privileges
    {
        Some(EstateError::PrivilegeSlotsFull)
    } else if p.land_share_milli > 0 && state.crown_land_milli < p.land_share_milli.unsigned_abs() {
        Some(EstateError::InsufficientCrownLand)
    } else if !eval.eval_bool(scope, &p.is_valid) || !eval.eval_bool(scope, &p.can_select) {
        Some(EstateError::PrivilegeNotAllowed)
    } else {
        None
    };
    AvailablePrivilegeView {
        id: p.id.clone(),
        icon_id: p.icon_id.clone(),
        cooldown_years: p.cooldown_years,
        loyalty_milli: p.loyalty_milli,
        influence_milli: p.influence_milli,
        land_share_milli: p.land_share_milli,
        max_absolutism: p.max_absolutism,
        modifiers: bundle_modifiers(&p.benefits, &p.penalties),
        can_select: error.is_none(),
        error_code: error.map(|e| e.error_code().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Country, LedgerPolicy, Province, ProvinceKind, TimedEstateModifier};

    mod fixtures {
        #![allow(dead_code)]
        use crate as augustus_core;

        include!("../../tests/common/mod.rs");
    }

    #[test]
    fn estate_outliner_matches_overview_order_and_tooltip_inputs() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        let mut state = crate::EstateState::default();
        state.countries.insert(
            "AAA".into(),
            CountryEstateState {
                crown_land_milli: 30_000,
                slots: [
                    ("old_estate".into(), CountryEstateSlot::default()),
                    ("artisans".into(), CountryEstateSlot::default()),
                    (
                        "guild".into(),
                        CountryEstateSlot {
                            loyalty_milli: 63_000,
                            land_share_milli: 70_000,
                            loyalty_modifiers: vec![
                                TimedEstateModifier {
                                    desc_key: "active_bonus".into(),
                                    value_milli: 5_000,
                                    expires_on: date.checked_add_days(1).unwrap(),
                                },
                                TimedEstateModifier {
                                    desc_key: "expired_bonus".into(),
                                    value_milli: 12_000,
                                    expires_on: date,
                                },
                            ],
                            ..Default::default()
                        },
                    ),
                ]
                .into(),
                ..Default::default()
            },
        );
        let rules = EstateRules {
            definitions: ["guild", "artisans"]
                .map(|id| EstateDef {
                    id: id.into(),
                    base_influence_milli: 20_000,
                    ..Default::default()
                })
                .into(),
            default_loyalty_milli: 50_000,
            happy_threshold_milli: 60_000,
            ..Default::default()
        };
        let world = World::new(
            [country],
            [(1, province)].into(),
            [1],
            [],
            fixtures::military_rules(),
            [],
        )
        .unwrap()
        .with_estates(rules, state);
        let rows = world.estate_outliner_rows("AAA", date);
        let QueryResponse::EstatesOverview(overview) = world.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            world.player_visibility(),
            LedgerPolicy::Standard,
            date,
            &QueryRequest::EstatesOverview,
        ) else {
            panic!("missing estates overview");
        };
        assert_eq!(
            rows.iter()
                .map(|row| row.estate_id.as_str())
                .collect::<Vec<_>>(),
            ["guild", "artisans", "old_estate"],
        );
        assert_eq!(rows[0].loyalty_equilibrium_milli, 55_000);
        assert_eq!(rows.len(), overview.estates.len());
        for (sidebar, full) in rows.iter().zip(&overview.estates) {
            assert_eq!(sidebar.estate_id, full.estate_id);
            assert_eq!(sidebar.loyalty_milli, full.loyalty_milli);
            assert_eq!(
                sidebar.loyalty_equilibrium_milli,
                full.loyalty_equilibrium_milli
            );
            assert_eq!(sidebar.loyalty_breakdown, full.loyalty_breakdown);
            assert_eq!(sidebar.influence_milli, full.influence_milli);
            assert_eq!(sidebar.land_share_milli, full.land_share_milli);
            assert_eq!(sidebar.tier, full.tier);
        }
    }
}
