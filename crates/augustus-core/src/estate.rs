// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstateModifierBundle {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    /// A fraction of 0.05 contributes 5,000 thousandths of a point.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub estate_loyalty_milli: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub estate_influence_milli: BTreeMap<String, i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionalScale {
    None,
    Influence,
    Loyalty,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConditionalModifier {
    pub trigger: crate::script::TriggerExpr,
    pub bundle: EstateModifierBundle,
    pub scale: ConditionalScale,
    pub is_bad: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EstateStaticModifierRule {
    pub desc_key: String,
    pub trigger: crate::script::TriggerExpr,
    pub value_milli: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct EstateDef {
    pub id: String,
    /// 名称词条及其生效条件，按脚本声明顺序匹配。
    pub custom_names: Vec<(String, crate::script::TriggerExpr)>,
    pub icon_index: u8,
    pub color_rgb: [u8; 3],
    pub trigger: crate::script::TriggerExpr,
    pub base_influence_milli: i32,
    pub influence_from_dev_permille: i32,
    pub country_modifier_happy: EstateModifierBundle,
    pub country_modifier_neutral: EstateModifierBundle,
    pub country_modifier_angry: EstateModifierBundle,
    pub land_ownership_modifier: EstateModifierBundle,
    pub influence_modifiers: Vec<EstateStaticModifierRule>,
    pub loyalty_modifiers: Vec<EstateStaticModifierRule>,
    pub privileges: Vec<String>,
    pub agendas: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct EstatePrivilegeDef {
    pub id: String,
    pub estate_id: String,
    pub icon_id: String,
    pub loyalty_milli: i32,
    pub influence_milli: i32,
    pub land_share_milli: i32,
    pub max_absolutism: i32,
    pub cooldown_years: u16,
    pub mechanics: BTreeSet<String>,
    pub is_valid: crate::script::TriggerExpr,
    pub can_select: crate::script::TriggerExpr,
    pub can_revoke: crate::script::TriggerExpr,
    pub benefits: EstateModifierBundle,
    pub penalties: EstateModifierBundle,
    pub modifier_by_land_ownership: EstateModifierBundle,
    pub conditional_modifiers: Vec<ConditionalModifier>,
    /// 授予预览中显式写在省份上的修正，供界面区分国家和省份范围。
    pub province_previews: BTreeSet<String>,
    pub on_granted: Vec<crate::script::EffectStmt>,
    pub on_revoked: Vec<crate::script::EffectStmt>,
    pub on_invalid: Vec<crate::script::EffectStmt>,
    pub on_cooldown_expires: Vec<crate::script::EffectStmt>,
    pub ai_will_do: crate::script::WeightSpec,
}

#[derive(Debug, Clone, Serialize)]
pub struct EstateAgendaDef {
    pub id: String,
    pub estate_id: String,
    pub max_days_active: u32,
    pub can_select: crate::script::TriggerExpr,
    pub selection_weight: crate::script::WeightSpec,
    pub pre_effect: Vec<crate::script::EffectStmt>,
    pub immediate_effect: Vec<crate::script::EffectStmt>,
    pub task_requirements: crate::script::TriggerExpr,
    pub fail_if: crate::script::TriggerExpr,
    pub invalid_trigger: crate::script::TriggerExpr,
    pub task_completed_effect: Vec<crate::script::EffectStmt>,
    pub failing_effect: Vec<crate::script::EffectStmt>,
    pub on_invalid: Vec<crate::script::EffectStmt>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CrownLandBonusDef {
    pub key: String,
    /// Inclusive lower bound and exclusive upper bound.
    pub range_from_milli: i32,
    pub range_to_milli: i32,
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CrownLandInteractionDef {
    pub id: String,
    pub cooldown_months: u16,
    pub trigger: crate::script::TriggerExpr,
    pub effect: Vec<crate::script::EffectStmt>,
    pub ai_will_do: crate::script::WeightSpec,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CrownLandRules {
    pub bonuses: Vec<CrownLandBonusDef>,
    pub interactions: Vec<CrownLandInteractionDef>,
    pub min_distributed_crownland_milli: u32,
    pub crownland_influence_milli: u32,
    pub alert_threshold_milli: u32,
}

impl CrownLandRules {
    /// Returns the active bonus at `share_milli` thousandths of a percentage point.
    /// A share outside all declared ranges has no crown land effects.
    pub(crate) fn bonus_at(&self, share_milli: u32) -> Option<&CrownLandBonusDef> {
        let share = i32::try_from(share_milli).ok()?;
        self.bonuses
            .iter()
            .find(|bonus| (bonus.range_from_milli..bonus.range_to_milli).contains(&share))
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct EstateRules {
    pub known_government_attributes: BTreeSet<String>,
    pub definitions: Vec<EstateDef>,
    pub privileges: BTreeMap<String, EstatePrivilegeDef>,
    pub agendas: BTreeMap<String, EstateAgendaDef>,
    pub crown_land: CrownLandRules,
    pub angry_threshold_milli: u32,
    pub happy_threshold_milli: u32,
    pub default_loyalty_milli: u32,
    pub loyalty_decay_min_milli: u32,
    pub loyalty_decay_max_milli: u32,
    pub lost_privilege_loyalty_milli: i32,
    pub influence_per_dev_permille: u32,
    pub max_influence_from_dev_milli: u32,
    pub max_concurrent_privileges: usize,
    pub influence_levels_milli: [u32; 3],
    pub agenda_default_days: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedPrivilege {
    pub id: String,
    pub granted_on: crate::GameDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<crate::GameDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedEstateModifier {
    pub desc_key: String,
    pub value_milli: i32,
    pub expires_on: crate::GameDate,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryEstateSlot {
    pub loyalty_milli: u32,
    pub land_share_milli: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub privileges: Vec<GrantedPrivilege>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub influence_modifiers: Vec<TimedEstateModifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loyalty_modifiers: Vec<TimedEstateModifier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveEstateAgenda {
    pub estate_id: String,
    pub agenda_id: String,
    pub started_on: crate::GameDate,
    pub expires_on: crate::GameDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_province: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DietAgendaOffer {
    pub estate_id: String,
    pub agenda_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_province: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryEstateState {
    /// Together with the active slots this totals 100,000.
    pub crown_land_milli: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, CountryEstateSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_agenda: Option<ActiveEstateAgenda>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_diet_offers: Vec<DietAgendaOffer>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub interaction_cooldowns: BTreeMap<String, crate::GameDate>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EstateState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub countries: BTreeMap<String, CountryEstateState>,
    /// Authoritative stream, excluded from seat state.
    pub(crate) rng: augustus_engine::rng::RandomStream,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EstateError {
    #[error("Agenda already active")]
    AgendaAlreadyActive,
    #[error("Agenda not offered")]
    AgendaNotOffered,
    #[error("No pending diet")]
    NoPendingDiet,
    #[error("Interaction not allowed")]
    InteractionNotAllowed,
    #[error("Interaction on cooldown")]
    InteractionOnCooldown,
    #[error("Unknown interaction")]
    UnknownInteraction,
    #[error("Cannot revoke")]
    CannotRevoke,
    #[error("Loyalty below influence")]
    LoyaltyBelowInfluence,
    #[error("Privilege on cooldown")]
    PrivilegeOnCooldown,
    #[error("Privilege not granted")]
    PrivilegeNotGranted,
    #[error("Privilege not allowed")]
    PrivilegeNotAllowed,
    #[error("Insufficient crown land")]
    InsufficientCrownLand,
    #[error("Privilege slots full")]
    PrivilegeSlotsFull,
    #[error("Privilege already granted")]
    PrivilegeAlreadyGranted,
    #[error("Unknown privilege")]
    UnknownPrivilege,
    #[error("Estate inactive")]
    EstateInactive,
    #[error("Unknown estate")]
    UnknownEstate,
    #[error("Unknown country")]
    UnknownCountry,
}
impl EstateError {
    pub const fn error_code(self) -> &'static str {
        match self {
            Self::AgendaAlreadyActive => "estate.agenda_already_active",
            Self::AgendaNotOffered => "estate.agenda_not_offered",
            Self::NoPendingDiet => "estate.no_pending_diet",
            Self::InteractionNotAllowed => "estate.interaction_not_allowed",
            Self::InteractionOnCooldown => "estate.interaction_on_cooldown",
            Self::UnknownInteraction => "estate.unknown_interaction",
            Self::CannotRevoke => "estate.cannot_revoke",
            Self::LoyaltyBelowInfluence => "estate.loyalty_below_influence",
            Self::PrivilegeOnCooldown => "estate.privilege_on_cooldown",
            Self::PrivilegeNotGranted => "estate.privilege_not_granted",
            Self::PrivilegeNotAllowed => "estate.privilege_not_allowed",
            Self::InsufficientCrownLand => "estate.insufficient_crown_land",
            Self::PrivilegeSlotsFull => "estate.privilege_slots_full",
            Self::PrivilegeAlreadyGranted => "estate.privilege_already_granted",
            Self::UnknownPrivilege => "estate.unknown_privilege",
            Self::EstateInactive => "estate.estate_inactive",
            Self::UnknownEstate => "estate.unknown_estate",
            Self::UnknownCountry => "estate.unknown_country",
        }
    }
}

impl CountryEstateSlot {
    pub(crate) fn exempt(&self, rules: &EstateRules) -> bool {
        self.privileges.iter().any(|p| {
            rules
                .privileges
                .get(&p.id)
                .is_some_and(|d| d.mechanics.contains("exempt_from_seize_land"))
        })
    }
}
impl CountryEstateState {
    /// Keep the crown and estate shares conserved, even when the transfer
    /// cannot be divided evenly. BTreeMap order resolves rounding ties.
    pub(crate) fn transfer_land(&mut self, rules: &EstateRules, estate: &str, delta: i32) {
        let eligible = self
            .slots
            .iter_mut()
            .filter(|(id, slot)| {
                if estate != "all" {
                    return id.as_str() == estate;
                }
                delta >= 0 || !slot.exempt(rules)
            })
            .map(|(_, slot)| slot)
            .collect::<Vec<_>>();
        if eligible.is_empty() {
            return;
        }
        if delta >= 0 {
            let amount = self.crown_land_milli.min(delta as u32);
            let n = eligible.len() as u32;
            self.crown_land_milli -= amount;
            let rem = (amount % n) as usize;
            for (index, slot) in eligible.into_iter().enumerate() {
                slot.land_share_milli += amount / n + u32::from(index < rem);
            }
        } else {
            let total = eligible
                .iter()
                .map(|s| u64::from(s.land_share_milli))
                .sum::<u64>();
            let amount = total.min(u64::from(delta.unsigned_abs()));
            if amount == 0 {
                return;
            }
            self.crown_land_milli += amount as u32;
            let mut left = amount;
            let mut remainders = Vec::with_capacity(eligible.len());
            for slot in eligible {
                let numerator = u64::from(slot.land_share_milli) * amount;
                let take = numerator / total;
                slot.land_share_milli -= take as u32;
                left -= take;
                remainders.push((numerator % total, slot));
            }
            // Stable sorting keeps estate ID order for equal remainders.
            remainders.sort_by_key(|(remainder, _)| std::cmp::Reverse(*remainder));
            for (_, slot) in remainders.into_iter().take(left as usize) {
                slot.land_share_milli -= 1;
            }
        }
        debug_assert_eq!(
            self.crown_land_milli + self.slots.values().map(|s| s.land_share_milli).sum::<u32>(),
            100_000
        );
    }
}

impl EstateState {
    /// Read-only diagnostic counter; the authoritative stream itself is never synchronized.
    pub fn rng_count(&self) -> u64 {
        self.rng.count()
    }

    /// Read-only diagnostic seed; the authoritative stream itself is never synchronized.
    pub fn rng_state(&self) -> u64 {
        self.rng.state()
    }
}
