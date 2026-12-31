// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    HreError, HreReformBranch, HreReformDef, HreReformTrack, ModifierKey, ModifierValue,
    can_dismantle_hre, elector_vote_score, monthly_imperial_authority_milli, reform_support_counts,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreScoreEntry {
    pub desc_key: String,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreScoreView {
    pub score: i32,
    pub breakdown: Vec<HreScoreEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreElectorView {
    pub elector: String,
    pub vote: Option<String>,
    pub vote_score: Option<HreScoreView>,
    pub own_score: Option<HreScoreView>,
    pub is_own: bool,
    pub vote_cooldown_until: Option<GameDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreReformView {
    pub id: String,
    pub branch: HreReformBranch,
    pub required_reform: Option<String>,
    pub disabled_by: Option<String>,
    pub enacted: bool,
    pub can_enact: bool,
    pub error_code: Option<String>,
    pub yes_votes: usize,
    pub no_votes: usize,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreMemberView {
    pub tag: String,
    pub is_emperor: bool,
    pub is_elector: bool,
    pub is_free_city: bool,
    pub is_heretic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreOverview {
    pub dissolved: bool,
    pub emperor: Option<String>,
    pub authority_milli: i32,
    pub monthly_authority_milli: i32,
    pub authority_breakdown: Vec<HreScoreEntry>,
    pub dominant_religion: String,
    pub religion_locked: bool,
    pub religion_treaty: bool,
    pub internal_peace: bool,
    pub inheritable: bool,
    pub reform_track: HreReformTrack,
    pub own_is_elector: bool,
    pub own_vote_cooldown_until: Option<GameDate>,
    pub electors: Vec<HreElectorView>,
    pub reforms: Vec<HreReformView>,
    pub free_cities: Vec<String>,
    pub members: Vec<HreMemberView>,
    pub can_join: bool,
    pub join_error_code: Option<String>,
    pub can_leave: bool,
    pub leave_error_code: Option<String>,
    pub can_dismantle: bool,
    pub dismantle_error_code: Option<String>,
    pub can_add_all_provinces: bool,
    pub add_all_provinces_error_code: Option<String>,
}

fn score_view(w: &World, elector: &str, candidate: &str) -> HreScoreView {
    let (score, parts) = elector_vote_score(w, elector, candidate);
    HreScoreView {
        score,
        breakdown: parts
            .into_iter()
            .map(|(desc_key, value)| HreScoreEntry {
                desc_key: desc_key.to_owned(),
                value,
            })
            .collect(),
    }
}

fn opposite_branch(branch: HreReformBranch) -> Option<HreReformBranch> {
    match branch {
        HreReformBranch::LeftBranch => Some(HreReformBranch::RightBranch),
        HreReformBranch::RightBranch => Some(HreReformBranch::LeftBranch),
        HreReformBranch::NoDlc | HreReformBranch::Mainline => None,
    }
}

fn enacted_branch(w: &World, enacted: &[String], branch: HreReformBranch) -> bool {
    let rules = w.hre_rules();
    enacted.iter().any(|id| {
        rules
            .nodlc_reforms
            .iter()
            .chain(&rules.emperor_reforms)
            .any(|def| def.id == *id && def.branch == branch)
    })
}

fn reform_error(
    w: &World,
    tag: &str,
    def: &HreReformDef,
    yes_votes: usize,
    no_votes: usize,
) -> Option<HreError> {
    let hre = &w.hre;
    if hre.dissolved {
        return Some(HreError::Dissolved);
    }
    if hre.emperor.as_deref() != Some(tag) {
        return Some(HreError::NotEmperor);
    }
    if hre.enacted_reforms.contains(&def.id) {
        return Some(HreError::ReformAlreadyEnacted);
    }
    if def
        .required_reform
        .as_ref()
        .is_some_and(|required| !hre.enacted_reforms.contains(required))
    {
        return Some(HreError::ReformPrerequisiteMissing);
    }
    if def
        .disabled_by
        .as_ref()
        .is_some_and(|disabled| hre.enacted_reforms.contains(disabled))
        || opposite_branch(def.branch)
            .is_some_and(|branch| enacted_branch(w, &hre.enacted_reforms, branch))
    {
        return Some(HreError::ReformBranchLocked);
    }
    if hre.authority_milli < w.hre_rules().reform_cost_milli {
        return Some(HreError::InsufficientAuthority);
    }
    if yes_votes <= no_votes {
        return Some(HreError::InsufficientSupport);
    }
    None
}

impl View<'_> {
    pub(super) fn hre_overview(&self, tag: &str) -> HreOverview {
        let w = self.world;
        let hre = &w.hre;
        let rules = w.hre_rules();
        let (monthly_authority_milli, parts) = monthly_imperial_authority_milli(w);
        let authority_breakdown = parts
            .into_iter()
            .map(|(desc_key, value)| HreScoreEntry {
                desc_key: desc_key.to_owned(),
                value,
            })
            .collect();
        let electors = hre
            .electors
            .iter()
            .filter(|elector| self.known(elector))
            .map(|elector| {
                let vote = hre
                    .elector_votes
                    .get(elector)
                    .filter(|candidate| self.known(candidate))
                    .cloned();
                let vote_score = vote
                    .as_deref()
                    .map(|candidate| score_view(w, elector, candidate));
                let own_score = (w.country(tag).is_some() && !hre.dissolved)
                    .then(|| score_view(w, elector, tag));
                HreElectorView {
                    elector: elector.clone(),
                    vote,
                    vote_score,
                    own_score,
                    is_own: elector == tag,
                    vote_cooldown_until: (elector == tag)
                        .then(|| hre.vote_cooldowns.get(elector).copied())
                        .flatten(),
                }
            })
            .collect();
        let defs = match hre.reform_track {
            HreReformTrack::Standard => &rules.nodlc_reforms,
            HreReformTrack::Emperor => &rules.emperor_reforms,
        };
        let reforms = defs
            .iter()
            .map(|def| {
                let (yes_votes, no_votes) = reform_support_counts(w, &def.id);
                let error = reform_error(w, tag, def, yes_votes, no_votes);
                let modifiers = def
                    .province_modifiers
                    .iter()
                    .chain(&def.emperor_modifiers)
                    .chain(&def.member_modifiers)
                    .chain(&def.all_modifiers)
                    .chain(&def.emperor_per_prince_modifiers)
                    .chain(&def.elector_per_prince_modifiers)
                    .copied()
                    .collect();
                HreReformView {
                    id: def.id.clone(),
                    branch: def.branch,
                    required_reform: def.required_reform.clone(),
                    disabled_by: def.disabled_by.clone(),
                    enacted: hre.enacted_reforms.contains(&def.id),
                    can_enact: error.is_none(),
                    error_code: error.map(|error| error.error_code().to_owned()),
                    yes_votes,
                    no_votes,
                    modifiers,
                }
            })
            .collect();
        let free_cities: Vec<_> = w
            .active_free_cities()
            .filter(|tag| self.known(tag))
            .cloned()
            .collect();
        let members = w
            .hre_members()
            .into_iter()
            .filter(|member| self.known(member))
            .map(|member| HreMemberView {
                tag: member.to_owned(),
                is_emperor: hre.emperor.as_deref() == Some(member),
                is_elector: hre.electors.contains(member),
                is_free_city: free_cities.iter().any(|city| city == member),
                is_heretic: w
                    .country(member)
                    .and_then(|country| country.religion.as_ref())
                    .is_some_and(|religion| religion != &hre.dominant_religion),
            })
            .collect();
        let join_error = if hre.dissolved {
            Some(HreError::Dissolved)
        } else if w.is_hre_member(tag) {
            Some(HreError::AlreadyMember)
        } else if w.country(tag).and_then(|country| country.capital).is_none()
            || w.owned_land_provinces(tag).next().is_none()
        {
            Some(HreError::CannotJoin)
        } else {
            None
        };
        let leave_error = if hre.dissolved {
            Some(HreError::Dissolved)
        } else if !w.is_hre_member(tag) {
            Some(HreError::NotMember)
        } else {
            None
        };
        let dismantle_error = can_dismantle_hre(w, tag).err();
        let add_all_error = if hre.dissolved {
            Some(HreError::Dissolved)
        } else if !w.is_hre_member(tag) {
            Some(HreError::NotMember)
        } else if !w
            .owned_land_provinces(tag)
            .any(|id| w.province(id).is_some_and(|province| !province.hre))
        {
            Some(HreError::ProvinceNotEligible)
        } else {
            None
        };
        HreOverview {
            dissolved: hre.dissolved,
            emperor: hre.emperor.clone(),
            authority_milli: hre.authority_milli,
            monthly_authority_milli,
            authority_breakdown,
            dominant_religion: hre.dominant_religion.clone(),
            religion_locked: hre.religion_locked,
            religion_treaty: hre.religion_treaty,
            internal_peace: hre.internal_peace,
            inheritable: hre.inheritable,
            reform_track: hre.reform_track,
            own_is_elector: hre.electors.contains(tag),
            own_vote_cooldown_until: hre.vote_cooldowns.get(tag).copied(),
            electors,
            reforms,
            free_cities,
            members,
            can_join: join_error.is_none(),
            join_error_code: join_error.map(|error| error.error_code().to_owned()),
            can_leave: leave_error.is_none(),
            leave_error_code: leave_error.map(|error| error.error_code().to_owned()),
            can_dismantle: dismantle_error.is_none(),
            dismantle_error_code: dismantle_error.map(|error| error.error_code().to_owned()),
            can_add_all_provinces: add_all_error.is_none(),
            add_all_provinces_error_code: add_all_error.map(|error| error.error_code().to_owned()),
        }
    }
}
