// SPDX-License-Identifier: GPL-3.0-only

//! 革命战争的开战资格与和谈方向。开战双方固定，和谈按仍在交战的当前领袖判定。

use super::treaty::RevolutionTerm;
use crate::{WarSide, revolution_types::CountryInstance};

/// 内容层仅将传播、粉碎两种宣战理由映射到这里。革命国间的兼并有独立目标。
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RevolutionCb {
    Spread,
    Crush,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevolutionGoal {
    Superiority,
    TakeCapital,
}

impl RevolutionCb {
    /// 夺都由战争域读取实际首都，优势战读取战斗分。
    pub fn id(self) -> &'static str {
        match self {
            Self::Spread => "cb_spread_the_revolution",
            Self::Crush => "cb_crush_the_revolution",
        }
    }
    pub fn goal(self) -> RevolutionGoal {
        match self {
            Self::Spread => RevolutionGoal::Superiority,
            Self::Crush => RevolutionGoal::TakeCapital,
        }
    }

    pub fn terms(self, beneficiary: WarSide) -> &'static [RevolutionTerm] {
        use RevolutionTerm::{Dismantle, Extinguish, Spread};
        match (self, beneficiary) {
            (Self::Spread, WarSide::Attacker) | (Self::Crush, WarSide::Defender) => &[Spread],
            (Self::Spread, WarSide::Defender) => &[Dismantle],
            (Self::Crush, WarSide::Attacker) => &[Dismantle, Extinguish],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WarRules {
    pub border_distance_exclusive: u32,
}

impl Default for WarRules {
    fn default() -> Self {
        Self {
            border_distance_exclusive: 200,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Belligerent {
    pub country: CountryInstance,
    pub revolutionary: bool,
    /// 每次革命身份变化均递增，含同日退出后再进入。
    pub revision: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Leaders<'a> {
    pub attacker: &'a Belligerent,
    pub defender: &'a Belligerent,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Declaration<'a> {
    pub attacker_is_subject: bool,
    pub attacker_is_player: bool,
    pub capital_in_europe: bool,
    pub revolution_target: Option<&'a CountryInstance>,
    pub defender_is_own_subject: bool,
    pub independent_diplomacy: bool,
    pub truce: bool,
    pub adjacent: bool,
    pub border_distance: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevolutionWar {
    pub war_id: u32,
    pub cb: RevolutionCb,
    pub attacker: CountryInstance,
    pub defender: CountryInstance,
}

impl RevolutionWar {
    /// 仅处理宣战理由的额外条件。通用宣战限制归战争域。
    pub fn declare(
        war_id: u32,
        cb: RevolutionCb,
        sides: Leaders<'_>,
        facts: Declaration<'_>,
        rules: WarRules,
    ) -> Option<Self> {
        let Leaders { attacker, defender } = sides;
        if facts.attacker_is_subject || attacker.country == defender.country {
            return None;
        }
        let eligible = match cb {
            RevolutionCb::Spread => {
                attacker.revolutionary
                    && !defender.revolutionary
                    && !facts.defender_is_own_subject
                    && (facts.attacker_is_player
                        || facts.capital_in_europe
                        || facts.revolution_target == Some(&attacker.country))
            }
            RevolutionCb::Crush => {
                !attacker.revolutionary
                    && defender.revolutionary
                    && facts.independent_diplomacy
                    && !facts.truce
                    && (facts.adjacent
                        || facts
                            .border_distance
                            .is_some_and(|d| d < rules.border_distance_exclusive))
            }
        };
        eligible.then(|| Self {
            war_id,
            cb,
            attacker: attacker.country.clone(),
            defender: defender.country.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Parties<'a> {
    pub beneficiary_side: WarSide,
    pub beneficiary: &'a Belligerent,
    pub subject_of_term: &'a Belligerent,
}

impl<'a> Leaders<'a> {
    /// 只开放双方现任领袖之间的全面和平，单独和谈的特殊条款尚未确认。
    pub fn parties(
        self,
        proposer: &CountryInstance,
        opponent: &CountryInstance,
        offer: bool,
    ) -> Option<Parties<'a>> {
        let (recipient, payer) = if offer {
            (opponent, proposer)
        } else {
            (proposer, opponent)
        };
        let attacker = &self.attacker.country;
        let defender = &self.defender.country;
        if recipient == attacker && payer == defender {
            Some(Parties {
                beneficiary_side: WarSide::Attacker,
                beneficiary: self.attacker,
                subject_of_term: self.defender,
            })
        } else if recipient == defender && payer == attacker {
            Some(Parties {
                beneficiary_side: WarSide::Defender,
                beneficiary: self.defender,
                subject_of_term: self.attacker,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod f30_direction {
    use super::super::examples::country;
    use super::*;

    #[test]
    fn secondary_revolutionaries_can_be_attacked_but_annexation_is_distinct() {
        let mut royal = Belligerent {
            country: country("AAA"),
            revolutionary: false,
            revision: 0,
        };
        let rebel = Belligerent {
            country: country("BBB"),
            revolutionary: true,
            revision: 1,
        };
        let crush = |facts| {
            RevolutionWar::declare(
                7,
                RevolutionCb::Crush,
                Leaders {
                    attacker: &royal,
                    defender: &rebel,
                },
                facts,
                WarRules::default(),
            )
        };
        let near = Declaration {
            independent_diplomacy: true,
            border_distance: Some(199),
            ..Default::default()
        };
        assert_eq!(crush(near).unwrap().cb.goal(), RevolutionGoal::TakeCapital);
        let far = Declaration {
            border_distance: Some(200),
            ..near
        };
        assert!(crush(far).is_none());
        assert!(
            crush(Declaration {
                adjacent: true,
                ..far
            })
            .is_some()
        );
        assert!(
            crush(Declaration {
                truce: true,
                ..near
            })
            .is_none()
        );
        assert!(
            crush(Declaration {
                attacker_is_subject: true,
                ..near
            })
            .is_none()
        );
        assert!(
            crush(Declaration {
                independent_diplomacy: false,
                ..near
            })
            .is_none()
        );

        let spread = |facts| {
            RevolutionWar::declare(
                8,
                RevolutionCb::Spread,
                Leaders {
                    attacker: &rebel,
                    defender: &royal,
                },
                facts,
                WarRules::default(),
            )
        };
        let player = Declaration {
            attacker_is_player: true,
            ..Default::default()
        };
        assert_eq!(
            spread(player).unwrap().cb.goal(),
            RevolutionGoal::Superiority
        );
        assert!(spread(Declaration::default()).is_none());
        assert!(
            spread(Declaration {
                revolution_target: Some(&rebel.country),
                ..Default::default()
            })
            .is_some()
        );
        assert!(
            spread(Declaration {
                capital_in_europe: true,
                ..Default::default()
            })
            .is_some()
        );
        assert!(
            spread(Declaration {
                defender_is_own_subject: true,
                ..player
            })
            .is_none()
        );
        assert!(
            spread(Declaration {
                attacker_is_subject: true,
                ..player
            })
            .is_none()
        );

        royal.revolutionary = true;
        let both = Leaders {
            attacker: &royal,
            defender: &rebel,
        };
        for cb in [RevolutionCb::Spread, RevolutionCb::Crush] {
            assert!(
                RevolutionWar::declare(
                    9,
                    cb,
                    both,
                    Declaration {
                        attacker_is_player: true,
                        ..near
                    },
                    WarRules::default()
                )
                .is_none()
            );
        }
    }
}
