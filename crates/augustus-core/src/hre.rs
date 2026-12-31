// SPDX-License-Identifier: GPL-3.0-only

use crate::{ModifierKey, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HreReformBranch {
    #[default]
    NoDlc,
    Mainline,
    LeftBranch,
    RightBranch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HreReformTrack {
    #[default]
    Standard,
    Emperor,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct HreReformDef {
    pub id: String,
    pub branch: HreReformBranch,
    pub required_reform: Option<String>,
    pub disabled_by: Option<String>,
    pub province_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub emperor_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub member_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub all_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub emperor_per_prince_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub elector_per_prince_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub max_free_cities_bonus: i32,
    pub max_electors_bonus: i32,
    pub allows_imperial_ban: Option<bool>,
    pub disables_internal_wars: Option<bool>,
    pub makes_inheritable: bool,
    pub vassalizes_princes: bool,
    pub unifies_empire: bool,
    pub enables_realm_war: bool,
    pub on_effect: Vec<crate::script::EffectStmt>,
    pub off_effect: Vec<crate::script::EffectStmt>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct HreRules {
    pub min_num_electors_for_remove_electorate: u32,
    pub join_hre_development_cap_vassal: u32,
    pub emperor_revoke_authority_cost: crate::Money,
    pub emperor_revoke_modifier_days: u32,
    pub extend_regency_imperial_authority_penalty: crate::Money,
    pub imperial_authority_modifier_threshold: crate::Money,
    pub grant_electorate_influence: crate::Money,
    pub grant_freecity_influence: crate::Money,
    pub force_join_hre_authority_per_development: crate::Money,
    pub force_join_hre_years_bound_by_treaty: u32,
    pub imperial_realm_war_ia_cost: crate::Money,
    pub imperial_realm_war_months: u32,
    pub hre_rank: u32,
    pub hre_max_rank: u32,
    pub hre_max_rank_elector: u32,
    pub emperor_history: BTreeMap<crate::GameDate, String>,
    pub nodlc_reforms: Vec<HreReformDef>,
    pub emperor_reforms: Vec<HreReformDef>,
    pub default_dominant_religion: String,
    pub default_heretic_religion: String,
    pub desired_electors: usize,
    pub max_free_cities: usize,
    pub min_dev_free_city: u32,
    pub max_provinces_free_city: usize,
    pub prince_authority_threshold: i32,
    pub ia_from_princes_milli: i32,
    pub ia_free_city_milli: i32,
    pub ia_foreign_province_milli: i32,
    pub ia_heretic_prince_milli: i32,
    pub ia_lack_elector_milli: i32,
    pub ia_internal_peace_milli: i32,
    pub reform_cost_milli: i32,
    pub reform_ia_acceptance: i32,
    pub remove_elector_ia_cost_milli: i32,
    pub remove_free_city_ia_cost_milli: i32,
    pub voluntary_join_ia_per_dev_milli: i32,
    pub leave_ia_per_dev_milli: i32,
    pub vote_cooldown_days: u32,
    pub vote_weights: HreVoteWeights,
    pub static_modifiers: HreStaticModifiers,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreState {
    #[serde(default)]
    pub dissolved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emperor: Option<String>,
    #[serde(default)]
    pub authority_milli: i32,
    #[serde(default)]
    pub reform_track: HreReformTrack,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enacted_reforms: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub electors: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub elector_votes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vote_cooldowns: BTreeMap<String, crate::GameDate>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub free_cities: BTreeSet<String>,
    #[serde(default)]
    pub dominant_religion: String,
    #[serde(default)]
    pub heretic_religion: String,
    #[serde(default)]
    pub religion_locked: bool,
    #[serde(default)]
    pub religion_treaty: bool,
    #[serde(default)]
    pub imperial_ban_allowed: bool,
    #[serde(default)]
    pub internal_peace: bool,
    #[serde(default)]
    pub inheritable: bool,
    #[serde(default)]
    pub realm_war_enabled: bool,
    #[serde(default)]
    pub leagues_enabled: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub catholic_league: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub protestant_league: BTreeSet<String>,
}

pub type HreStaticModifiers = BTreeMap<String, Vec<(ModifierKey, crate::ModifierValue)>>;

#[derive(Debug, Clone, Default, Serialize)]
pub struct HreVoteWeights {
    pub enemy: i32,
    pub league_enemy: i32,
    pub league_leader: i32,
    pub league_leader_friend: i32,
    pub heretic: i32,
    pub overlord: i32,
    pub vassal_elector: i32,
    pub too_small: i32,
    pub big_country: i32,
    pub very_big_country: i32,
    pub non_member: i32,
    pub same_culture_group: i32,
    pub alliance: i32,
    pub royal_marriage: i32,
    pub core_claim: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HreError {
    #[error("hre.dissolved")]
    Dissolved,
    #[error("hre.not_emperor")]
    NotEmperor,
    #[error("hre.not_elector")]
    NotElector,
    #[error("hre.invalid_candidate")]
    InvalidCandidate,
    #[error("hre.vote_on_cooldown")]
    VoteOnCooldown,
    #[error("hre.unknown_reform")]
    UnknownReform,
    #[error("hre.reform_already_enacted")]
    ReformAlreadyEnacted,
    #[error("hre.reform_prerequisite_missing")]
    ReformPrerequisiteMissing,
    #[error("hre.reform_branch_locked")]
    ReformBranchLocked,
    #[error("hre.insufficient_authority")]
    InsufficientAuthority,
    #[error("hre.insufficient_support")]
    InsufficientSupport,
    #[error("hre.already_member")]
    AlreadyMember,
    #[error("hre.not_member")]
    NotMember,
    #[error("hre.cannot_join")]
    CannotJoin,
    #[error("hre.cannot_dismantle")]
    CannotDismantle,
    #[error("hre.elector_cap_reached")]
    ElectorCapReached,
    #[error("hre.free_city_cap_reached")]
    FreeCityCapReached,
    #[error("hre.invalid_free_city_target")]
    InvalidFreeCityTarget,
    #[error("hre.province_not_eligible")]
    ProvinceNotEligible,
    #[error("hre.reform_not_enacted")]
    ReformNotEnacted,
    #[error("hre.already_revoked")]
    AlreadyRevoked,
    #[error("hre.cannot_revoke")]
    CannotRevoke,
}

impl HreError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Dissolved => "hre.dissolved",
            Self::NotEmperor => "hre.not_emperor",
            Self::NotElector => "hre.not_elector",
            Self::InvalidCandidate => "hre.invalid_candidate",
            Self::VoteOnCooldown => "hre.vote_on_cooldown",
            Self::UnknownReform => "hre.unknown_reform",
            Self::ReformAlreadyEnacted => "hre.reform_already_enacted",
            Self::ReformPrerequisiteMissing => "hre.reform_prerequisite_missing",
            Self::ReformBranchLocked => "hre.reform_branch_locked",
            Self::InsufficientAuthority => "hre.insufficient_authority",
            Self::InsufficientSupport => "hre.insufficient_support",
            Self::AlreadyMember => "hre.already_member",
            Self::NotMember => "hre.not_member",
            Self::CannotJoin => "hre.cannot_join",
            Self::CannotDismantle => "hre.cannot_dismantle",
            Self::ElectorCapReached => "hre.elector_cap_reached",
            Self::FreeCityCapReached => "hre.free_city_cap_reached",
            Self::InvalidFreeCityTarget => "hre.invalid_free_city_target",
            Self::ProvinceNotEligible => "hre.province_not_eligible",
            Self::ReformNotEnacted => "hre.reform_not_enacted",
            Self::AlreadyRevoked => "hre.already_revoked",
            Self::CannotRevoke => "hre.cannot_revoke",
        }
    }
}

impl World {
    /// 成员资格取决于本国首都与皇帝身份，持有其他帝国省不自动成为成员。
    pub fn is_hre_member(&self, tag: &str) -> bool {
        !self.hre.dissolved
            && self.owned_land_provinces(tag).next().is_some()
            && (self.hre.emperor.as_deref() == Some(tag)
                || self
                    .country(tag)
                    .and_then(|c| c.capital)
                    .and_then(|id| self.province(id))
                    .is_some_and(|p| p.hre && p.owner.as_deref() == Some(tag)))
    }
    pub fn hre_members(&self) -> BTreeSet<&str> {
        self.country_tags()
            .filter(|tag| self.is_hre_member(tag))
            .map(String::as_str)
            .collect()
    }
}

/// 总分与可逐项相加的来源明细，使用稳定的来源标识。
pub type ScoreBreakdown = (i32, Vec<(&'static str, i32)>);

fn total(parts: Vec<(&'static str, i32)>) -> ScoreBreakdown {
    (parts.iter().map(|p| p.1).sum(), parts)
}

fn reputation_score(w: &World, tag: &str, weight: i32) -> i32 {
    (w.country_flat(tag, ModifierKey::DiplomaticReputation) * crate::Money::from(weight))
        .trunc()
        .try_into()
        .unwrap_or_default()
}

pub fn elector_vote_score(w: &World, elector: &str, candidate: &str) -> ScoreBreakdown {
    let (Some(e), Some(c)) = (w.country(elector), w.country(candidate)) else {
        return (0, vec![]);
    };
    let weights = &w.hre_rules.vote_weights;
    let mut parts = vec![
        (
            "opinion",
            w.opinion_milli(elector, candidate).unwrap_or_default() / 1000,
        ),
        ("diplomatic_reputation", reputation_score(w, candidate, 10)),
        (
            "legitimacy",
            if w.uses_meritocracy(candidate) {
                0
            } else {
                (c.legitimacy_milli as i32 - 50000) / 2000
            },
        ),
        ("prestige", c.prestige_milli / 10000),
    ];
    let d = w.diplomacy();
    if d.married(elector, candidate) {
        parts.push(("royal_marriage", w.diplomacy_rules().succession.vote));
    }
    let dev: u64 = w
        .owned_land_provinces(candidate)
        .filter_map(|id| w.province(id)?.development.total())
        .sum();
    let culture = |country: &crate::Country| {
        country
            .primary_culture
            .as_deref()
            .and_then(|s| w.culture_group_of(s))
    };
    let hre = &w.hre;
    let enemy_league = (hre.catholic_league.contains(elector)
        && hre.protestant_league.contains(candidate))
        || (hre.protestant_league.contains(elector) && hre.catholic_league.contains(candidate));
    let mut add = |condition, key, value| {
        if condition {
            parts.push((key, value))
        }
    };
    add(d.allied(elector, candidate), "alliance", weights.alliance);
    add(
        d.subject(elector).is_some_and(|s| s.overlord == candidate),
        "overlord",
        weights.overlord,
    );
    add(
        hre.electors
            .iter()
            .any(|t| t != elector && d.subject(t).is_some_and(|s| s.overlord == candidate)),
        "vassal_elector",
        weights.vassal_elector,
    );
    add(
        culture(e).is_some() && culture(e) == culture(c),
        "same_culture_group",
        weights.same_culture_group,
    );
    add(dev < 30, "too_small", weights.too_small);
    add(
        (100..200).contains(&dev),
        "big_country",
        weights.big_country,
    );
    add(dev >= 200, "very_big_country", weights.very_big_country);
    add(
        !w.is_hre_member(candidate),
        "non_member",
        weights.non_member,
    );
    add(e.religion != c.religion, "heretic", weights.heretic);
    add(
        e.religion.is_some() && e.religion == c.religion,
        "same_religion",
        10,
    );
    add(hre.emperor.as_deref() == Some(candidate), "emperor", 10);
    add(w.at_war(elector, candidate), "enemy", weights.enemy);
    add(enemy_league, "league_enemy", weights.league_enemy);
    add(
        elector != candidate
            && w.owned_land_provinces(candidate).any(|id| {
                d.has_claim(elector, id)
                    || w.province(id).is_some_and(|p| p.cores.contains(elector))
            }),
        "core_claim",
        weights.core_claim,
    );
    total(parts)
}

pub fn monthly_imperial_authority_milli(w: &World) -> ScoreBreakdown {
    let h = &w.hre;
    let Some(emperor) = h.emperor.as_deref().filter(|_| !h.dissolved) else {
        return (0, vec![]);
    };
    let r = &w.hre_rules;
    let members = w.hre_members();
    let threshold = r.prince_authority_threshold.max(1);
    let foreign = w
        .province_entries()
        .filter(|(_, p)| p.hre && p.owner.as_deref().is_some_and(|t| !members.contains(t)))
        .count() as i32;
    let heretics = members
        .iter()
        .filter(|t| {
            w.country(t)
                .and_then(|c| c.religion.as_ref())
                .is_some_and(|faith| faith != &h.dominant_religion)
        })
        .count() as i32;
    let war = members.iter().any(|t| {
        w.wars_of(t).any(|war| {
            war.side_of(t).is_some_and(|side| {
                war.participants(side.opposite())
                    .keys()
                    .any(|enemy| members.contains(enemy.as_str()))
            })
        })
    });
    let mut parts = vec![
        (
            "princes",
            (members.len() as i32 - threshold) * r.ia_from_princes_milli / threshold,
        ),
        (
            "free_cities",
            w.active_free_cities().count() as i32 * r.ia_free_city_milli,
        ),
        (
            "missing_electors",
            r.desired_electors.saturating_sub(h.electors.len()) as i32 * r.ia_lack_elector_milli,
        ),
        ("foreign_provinces", foreign * r.ia_foreign_province_milli),
        (
            "heretics",
            heretics * r.ia_heretic_prince_milli / if h.religion_treaty { 2 } else { 1 },
        ),
        (
            "internal_peace",
            if war { 0 } else { r.ia_internal_peace_milli },
        ),
    ];
    let positive: i64 = parts.iter().map(|p| i64::from(p.1.max(0))).sum();
    parts.push((
        "imperial_authority",
        (positive * (w.country_factor(emperor, ModifierKey::ImperialAuthority) - 1000) / 1000)
            as i32,
    ));
    parts.push((
        "imperial_authority_value",
        (w.country_flat(emperor, ModifierKey::ImperialAuthorityValue) * crate::Money::from(1000))
            .round()
            .try_into()
            .unwrap_or_default(),
    ));
    total(parts)
}

/// 正值表示赞成，非成员和当前路线外的改革没有选票。
pub fn reform_support_score(w: &World, tag: &str, reform_id: &str) -> Option<i32> {
    let h = &w.hre;
    let emperor = h.emperor.as_deref()?;
    let r = &w.hre_rules;
    let reforms = match h.reform_track {
        HreReformTrack::Standard => &r.nodlc_reforms,
        HreReformTrack::Emperor => &r.emperor_reforms,
    };
    if !w.is_hre_member(tag) || !reforms.iter().any(|def| def.id == reform_id) {
        return None;
    }
    let same = w.country(tag)?.religion == w.country(emperor)?.religion;
    Some(
        w.opinion_milli(tag, emperor).unwrap_or_default() / 4000
            + reputation_score(w, emperor, 3)
            + (h.authority_milli - r.reform_cost_milli) * r.reform_ia_acceptance / 1000
            + if same { 10 } else { -20 }
            - 20,
    )
}

pub fn reform_support_counts(w: &World, reform_id: &str) -> (usize, usize) {
    w.hre_members()
        .into_iter()
        .filter_map(|t| reform_support_score(w, t, reform_id))
        .fold((0, 0), |(yes, no), score| {
            if score > 0 {
                (yes + 1, no)
            } else {
                (yes, no + 1)
            }
        })
}

pub fn can_dismantle_hre(w: &World, actor: &str) -> Result<(), HreError> {
    let h = &w.hre;
    if h.dissolved {
        return Err(HreError::Dissolved);
    }
    let emperor = h.emperor.as_deref().ok_or(HreError::CannotDismantle)?;
    let occupied = |tag: &str| {
        let Some(controller) = w
            .country(tag)
            .and_then(|c| c.capital)
            .and_then(|id| w.province(id))
            .and_then(|p| p.controller.as_deref())
        else {
            return false;
        };
        w.wars_of(actor).any(|war| {
            war.side_of(actor).is_some_and(|side| {
                war.side_of(tag) == Some(side.opposite()) && war.side_of(controller) == Some(side)
            })
        })
    };
    if actor == emperor
        || !occupied(emperor)
        || !h.electors.iter().all(|t| {
            t == actor
                || w.diplomacy().allied(actor, t)
                || w.diplomacy()
                    .subject(t)
                    .is_some_and(|s| s.overlord == actor)
                || occupied(t)
        })
    {
        return Err(HreError::CannotDismantle);
    }
    Ok(())
}
