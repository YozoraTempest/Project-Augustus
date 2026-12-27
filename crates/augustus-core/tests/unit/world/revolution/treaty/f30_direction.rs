// SPDX-License-Identifier: GPL-3.0-only

use super::super::{
    coverage::Administration,
    examples::country,
    war::{Declaration, RevolutionCb, WarRules},
};
use super::*;
use RevolutionTerm::{Dismantle, Extinguish, Spread};

fn nation(tag: &str, revolutionary: bool) -> Belligerent {
    Belligerent {
        country: country(tag),
        revolutionary,
        revision: 1,
    }
}

fn open(id: u32, cb: RevolutionCb, sides: Leaders<'_>) -> RevolutionWar {
    let facts = Declaration {
        attacker_is_player: true,
        independent_diplomacy: true,
        adjacent: true,
        ..Default::default()
    };
    RevolutionWar::declare(id, cb, sides, facts, WarRules::default()).unwrap()
}

fn province(owner: &Belligerent, development: u64, progress: Progress) -> LandFact {
    LandFact {
        owner: owner.country.clone(),
        administration: Administration::State,
        development,
        progress,
    }
}

fn demand<'a>(
    from: &'a Belligerent,
    to: &'a Belligerent,
    term: RevolutionTerm,
) -> Proposal<'a> {
    Proposal {
        proposer: &from.country,
        opponent: &to.country,
        terms: PeaceTerms::default(),
        revolution: Some(term),
        white_peace: false,
        is_make_subject: false,
        other_cost_milli: 0,
    }
}

#[test]
fn both_war_goals_price_demands_and_reverse_offers_for_the_actual_recipient() {
    let royal = nation("AAA", false);
    let rebel = nation("BBB", true);
    let land = BTreeMap::from([
        (1, province(&royal, 8, Progress::ZERO)),
        (2, province(&royal, 50, Progress::COMPLETE)),
        (3, province(&rebel, 30, Progress::ZERO)),
    ]);
    let rules = TreatyRules::default();
    for (cb, attacker, defender) in [
        (RevolutionCb::Spread, &rebel, &royal),
        (RevolutionCb::Crush, &royal, &rebel),
    ] {
        let leaders = Leaders { attacker, defender };
        let war = open(1, cb, leaders);
        let ctx = TreatyContext {
            active_war: Some(&war),
            leaders,
            revolution_target: Some(&rebel.country),
            land: &land,
        };
        if cb == RevolutionCb::Spread {
            assert_eq!(
                ctx.quote(demand(&royal, &rebel, Extinguish), &rules),
                Err(TreatyBlock::TermNotAllowed)
            );
        }
        for (winner, loser, term, wrong) in [
            (&royal, &rebel, Dismantle, Spread),
            (&rebel, &royal, Spread, Dismantle),
        ] {
            let ask = demand(winner, loser, term);
            let mut offer = demand(loser, winner, term);
            offer.terms.offer = true;
            let quote = ctx.quote(ask, &rules).unwrap();
            let conceded = ctx.quote(offer, &rules).unwrap();
            assert_eq!(
                (&conceded.beneficiary, &conceded.subject_of_term),
                (winner, loser)
            );
            assert_eq!(quote.revolution, conceded.revolution);
            assert_eq!(
                ctx.quote(demand(winner, loser, wrong), &rules),
                Err(TreatyBlock::TermNotAllowed)
            );
            let detail = quote.revolution.unwrap();
            if term == Spread {
                assert_eq!((detail.cost_milli, detail.prestige_milli), (30_000, 150));
                assert_eq!(
                    detail.effect,
                    Effect::SetProgress {
                        provinces: vec![1],
                        value: Progress::COMPLETE
                    }
                );
                assert_eq!(detail.net_spread_development, 8);
                assert_eq!(
                    (detail.beneficiary_power, detail.subject_power),
                    ([8; 3], [-8; 3])
                );
            } else {
                assert_eq!((detail.cost_milli, detail.prestige_milli), (50_000, 37_500));
                assert_eq!(detail.effect, Effect::Dismantle { was_target: true });
            }
            offer.terms.provinces = &[4];
            offer.other_cost_milli = 50_000;
            assert!(ctx.quote(offer, &rules).is_ok());
            offer.revolution = None;
            let plain = ctx.quote(offer, &rules);
            match cb {
                RevolutionCb::Spread => assert!(plain.is_ok()),
                RevolutionCb::Crush => {
                    assert_eq!(plain, Err(TreatyBlock::RequiredForProvinces))
                }
            }
        }
    }
}

#[test]
fn only_the_current_target_can_demand_new_spread_within_the_peace_budget() {
    let royal = nation("AAA", false);
    let rebel = nation("BBB", true);
    let leaders = Leaders {
        attacker: &royal,
        defender: &rebel,
    };
    let war = open(1, RevolutionCb::Crush, leaders);
    let land = BTreeMap::from([(1, province(&royal, 1000, Progress::ZERO))]);
    let target = country("CCC");
    let mut ctx = TreatyContext {
        active_war: Some(&war),
        leaders,
        revolution_target: Some(&target),
        land: &land,
    };
    let mut ask = demand(&rebel, &royal, Spread);
    let mut rules = TreatyRules::default();
    assert_eq!(
        ctx.quote(ask, &rules),
        Err(TreatyBlock::NotRevolutionTarget)
    );
    ctx.revolution_target = Some(&rebel.country);
    let quote = ctx.quote(ask, &rules).unwrap();
    assert_eq!(
        quote.revolution.as_ref().unwrap().beneficiary_power,
        [999; 3]
    );
    let ended = TreatyContext {
        active_war: None,
        ..ctx
    };
    assert_eq!(
        ended.revalidate(ask, &rules, &quote),
        Err(TreatyBlock::WarEnded)
    );
    rules.power_per_development_milli = 500;
    rules.spread_power_cap = [400, 600, 700];
    assert_eq!(
        ctx.quote(ask, &rules)
            .unwrap()
            .revolution
            .unwrap()
            .subject_power,
        [-400, -500, -500]
    );
    let complete = BTreeMap::from([(1, province(&royal, 1000, Progress::COMPLETE))]);
    assert_eq!(
        TreatyContext {
            land: &complete,
            ..ctx
        }
        .quote(ask, &rules),
        Err(TreatyBlock::NoEligibleProvinces)
    );
    let new_leader = nation("DDD", true);
    let changed = Leaders {
        defender: &new_leader,
        ..leaders
    };
    let successor = TreatyContext {
        leaders: changed,
        revolution_target: Some(&new_leader.country),
        ..ctx
    };
    assert_eq!(
        successor.quote(ask, &rules),
        Err(TreatyBlock::NotCurrentLeaders)
    );
    assert!(
        successor
            .quote(demand(&new_leader, &royal, Spread), &rules)
            .is_ok()
    );
    ask.other_cost_milli = 70_001;
    assert_eq!(ctx.quote(ask, &rules), Err(TreatyBlock::CostOutOfRange));
    ask.other_cost_milli = 0;
    ask.white_peace = true;
    assert_eq!(
        ctx.quote(ask, &rules),
        Err(TreatyBlock::WhitePeaceWithTerms)
    );
    ask.revolution = None;
    assert_eq!(ctx.quote(ask, &rules).unwrap().total_cost_milli, 0);
    ask.terms.ducats_loans = 1;
    assert_eq!(
        ctx.quote(ask, &rules),
        Err(TreatyBlock::WhitePeaceWithTerms)
    );
}

#[test]
fn concurrent_crush_wars_can_only_extinguish_after_the_first_dismantlement() {
    let first = nation("AAA", false);
    let second = nation("BBB", false);
    let rebel = nation("CCC", true);
    let a = Leaders {
        attacker: &first,
        defender: &rebel,
    };
    let b = Leaders {
        attacker: &second,
        defender: &rebel,
    };
    let war_a = open(1, RevolutionCb::Crush, a);
    let war_b = open(2, RevolutionCb::Crush, b);
    let land = BTreeMap::from([
        (1, province(&rebel, 6, Progress::COMPLETE)),
        (2, province(&rebel, 8, Progress::ZERO)),
        (3, province(&second, 5, Progress::COMPLETE)),
        (4, province(&rebel, 10, Progress::COMPLETE)),
    ]);
    let rules = TreatyRules::default();
    let ctx = TreatyContext {
        active_war: Some(&war_a),
        leaders: a,
        revolution_target: None,
        land: &land,
    };
    let mut parallel = TreatyContext {
        active_war: Some(&war_b),
        leaders: b,
        ..ctx
    };
    let ask_a = demand(&first, &rebel, Dismantle);
    let ask_b = demand(&second, &rebel, Dismantle);
    let old = parallel.quote(ask_b, &rules).unwrap();
    let mut fallback = demand(&second, &rebel, Extinguish);
    assert_eq!(
        parallel.quote(fallback, &rules),
        Err(TreatyBlock::StillRevolutionary)
    );
    let other = TreatyContext {
        active_war: Some(&war_a),
        ..parallel
    };
    assert_eq!(
        other.revalidate(ask_b, &rules, &old),
        Err(TreatyBlock::StaleQuote)
    );
    let deal = ctx.quote(ask_a, &rules).unwrap();
    let settled = ctx.revalidate(ask_a, &rules, &deal).unwrap();
    assert_eq!(
        settled.revolution.unwrap().effect,
        Effect::Dismantle { was_target: false }
    );

    let restored = Belligerent {
        revolutionary: false,
        revision: 2,
        ..rebel.clone()
    };
    parallel.leaders.defender = &restored;
    assert_eq!(
        parallel.quote(ask_b, &rules),
        Err(TreatyBlock::NotRevolutionary)
    );
    assert_eq!(
        parallel.revalidate(ask_b, &rules, &old),
        Err(TreatyBlock::NotRevolutionary)
    );
    let again = Belligerent {
        revision: 3,
        ..rebel.clone()
    };
    let renewed = TreatyContext {
        leaders: Leaders {
            defender: &again,
            ..b
        },
        ..parallel
    };
    assert_eq!(
        renewed.revalidate(ask_b, &rules, &old),
        Err(TreatyBlock::StaleQuote)
    );

    fallback.terms.provinces = &[2];
    let empty = BTreeMap::new();
    let cleared = TreatyContext {
        land: &empty,
        ..parallel
    };
    assert_eq!(
        cleared.quote(fallback, &rules),
        Err(TreatyBlock::NoEligibleProvinces)
    );
    let fallback_quote = parallel
        .quote(fallback, &rules)
        .unwrap()
        .revolution
        .unwrap();
    assert_eq!(
        fallback_quote.effect,
        Effect::SetProgress {
            provinces: vec![1, 4],
            value: Progress::ZERO
        }
    );
    assert_eq!(
        (
            fallback_quote.cost_milli,
            fallback_quote.net_spread_development
        ),
        (40_000, -16)
    );
    assert_eq!(
        (
            fallback_quote.beneficiary_power,
            fallback_quote.subject_power
        ),
        ([100; 3], [0; 3])
    );
    fallback.is_make_subject = true;
    assert_eq!(
        parallel.quote(fallback, &rules),
        Err(TreatyBlock::SubjectConflict)
    );
    fallback.is_make_subject = false;
    fallback.terms.independence = true;
    assert_eq!(
        parallel.quote(fallback, &rules),
        Err(TreatyBlock::SubjectConflict)
    );
}
