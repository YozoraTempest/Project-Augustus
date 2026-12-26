// SPDX-License-Identifier: GPL-3.0-only
use crate::{GameDate, espionage::CovertWarGoal as Goal, query::OwnedPeaceTerms};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarGoalTerms {
    pub name: String,
    pub options: BTreeSet<String>,
    pub disabled: BTreeSet<String>,
    pub required_for_land: BTreeSet<String>,
    pub cost_permille: u32,
    pub prestige_permille: u32,
    pub trade_cost_permille: u32,
    pub defender_cost_permille: u32,
    pub defender_prestige_permille: u32,
    pub defender_options: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CovertTreatyRules {
    pub goals: BTreeMap<String, WarGoalTerms>,
    pub superiority_threshold_milli: u32,
    pub spy_months: u32,
    pub enforce_milli: u32,
    pub conversion_permille: u32,
    pub tributary_cap_milli: u32,
    pub eyalet_permille: u32,
    pub eyalet_cap_milli: u32,
    pub concede_milli: u32,
    pub concede_prestige_milli: u32,
    pub trade_milli: u32,
    pub steer_milli: u32,
    pub trade_share_permille: u32,
    pub revoke_permille: u32,
    pub release_permille: u32,
    pub culture_permille: [u32; 2],
}
impl Default for CovertTreatyRules {
    fn default() -> Self {
        let mut goals = BTreeMap::new();
        for goal in Goal::ALL {
            let spread = goal == Goal::SpreadFaith;
            let mut defender_options: BTreeSet<_> = ["po_demand_provinces".to_string()].into();
            if spread {
                defender_options.insert("po_release_vassals".into());
            }
            goals.insert(
                goal.reason().into(),
                WarGoalTerms {
                    name: goal.war_goal().into(),
                    options: goal
                        .attacker_terms()
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                    disabled: Default::default(),
                    required_for_land: if goal == Goal::EstablishEyalet {
                        ["po_establish_eyalet".to_owned()].into()
                    } else {
                        Default::default()
                    },
                    cost_permille: match goal {
                        Goal::SpreadFaith => 250,
                        Goal::SpyDiscovered => 750,
                        Goal::EnforceRebelDemands { .. } | Goal::ForceTributary => 500,
                        _ => 1000,
                    },
                    prestige_permille: if matches!(
                        goal,
                        Goal::EstablishEyalet | Goal::BlockadePorts
                    ) {
                        1000
                    } else {
                        2000
                    },
                    trade_cost_permille: if goal == Goal::BlockadePorts {
                        500
                    } else {
                        1000
                    },
                    defender_cost_permille: if spread { 500 } else { 1000 },
                    defender_prestige_permille: if spread { 2000 } else { 1000 },
                    defender_options,
                },
            );
        }
        Self {
            goals,
            superiority_threshold_milli: 10000,
            spy_months: 12,
            enforce_milli: 50000,
            conversion_permille: 800,
            tributary_cap_milli: 80000,
            eyalet_permille: 750,
            eyalet_cap_milli: 60000,
            concede_milli: 10000,
            concede_prestige_milli: 10000,
            trade_milli: 30000,
            steer_milli: 60000,
            trade_share_permille: 500,
            revoke_permille: 400,
            release_permille: 400,
            culture_permille: [1000, 500],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "id", rename_all = "snake_case", deny_unknown_fields)]
pub enum CovertTerm {
    #[serde(rename = "po_enforce_rebel_demands")]
    EnforceRebelDemands { faction: u32 },
    #[serde(rename = "po_subjugate_tributary_state")]
    ForceTributary,
    #[serde(rename = "po_establish_eyalet")]
    EstablishEyalet,
    #[serde(rename = "po_change_religion")]
    ChangeReligion,
    #[serde(rename = "po_change_culture")]
    ChangeCulture,
    #[serde(rename = "po_change_culture_same_culture_group")]
    ChangeRelatedCulture,
    #[serde(rename = "po_trade_power")]
    TransferTrade,
    #[serde(rename = "po_steer_trade")]
    SteerTrade,
    #[serde(rename = "po_concede_defeat")]
    ConcedeDefeat,
    #[serde(rename = "po_revoke_cores")]
    RevokeCore { province: u32 },
    #[serde(rename = "po_release_vassals")]
    ReleaseVassal { subject: String },
}
impl CovertTerm {
    pub fn id(&self) -> &'static str {
        match self {
            Self::EnforceRebelDemands { .. } => "po_enforce_rebel_demands",
            Self::ForceTributary => "po_subjugate_tributary_state",
            Self::EstablishEyalet => "po_establish_eyalet",
            Self::ChangeReligion => "po_change_religion",
            Self::ChangeCulture => "po_change_culture",
            Self::ChangeRelatedCulture => "po_change_culture_same_culture_group",
            Self::TransferTrade => "po_trade_power",
            Self::SteerTrade => "po_steer_trade",
            Self::ConcedeDefeat => "po_concede_defeat",
            Self::RevokeCore { .. } => "po_revoke_cores",
            Self::ReleaseVassal { .. } => "po_release_vassals",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CovertPeaceOrder {
    pub proposer: String,
    pub target: String,
    pub war_id: u32,
    pub goal: Goal,
    pub date: GameDate,
    pub terms: OwnedPeaceTerms,
    pub score_milli: i64,
    pub cost_milli: i64,
    pub support: Option<u64>,
    pub religions: [Option<String>; 2],
    pub cultures: [Option<String>; 2],
    pub governments: [Option<String>; 2],
    pub capitals: [Option<u32>; 2],
    pub founded: [Option<GameDate>; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradeObligation {
    pub recipient: String,
    pub share_permille: u32,
    pub steer: bool,
}
