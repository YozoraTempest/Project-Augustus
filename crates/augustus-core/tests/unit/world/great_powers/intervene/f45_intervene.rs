// SPDX-License-Identifier: GPL-3.0-only

use super::super::influence_debt::examples::*;
use super::*;
use crate::{OpeningWarSpec, SubjectKind};

fn war(attack: &[&str], defend: &[&str]) -> OpeningWarSpec {
    let side = |tags: &[&str]| tags.iter().map(|&t| (t.to_owned(), date())).collect();
    OpeningWarSpec {
        started_on: date(),
        casus_belli: CasusBelli::NoCb,
        attackers: side(attack),
        defenders: side(defend),
    }
}

#[test]
fn only_the_outnumbered_leader_can_receive_a_conflict_free_intervention() {
    let opening = war(&["BBB", "CCC"], &["DDD", "EEE"]);
    let mut w = world().with_opening_wars(vec![opening.clone()], vec![]);
    let offer = |w: &World, leader| w.quote_intervene_in_war("AAA", leader, 1, date());
    assert_eq!(offer(&w, "BBB"), Err(ActionError::NotWeaker));
    assert_eq!(offer(&w, "EEE"), Err(ActionError::WrongLeader));
    let tied = world().with_opening_wars(vec![war(&["BBB"], &["DDD"])], vec![]);
    assert_eq!(offer(&tied, "DDD"), Err(ActionError::NotWeaker));
    let quote = offer(&w, "DDD").unwrap();
    let mut changed = world().with_opening_wars(vec![war(&["BBB", "CCC"], &["DDD"])], vec![]);
    assert_eq!(
        changed.intervene_in_war(&quote, date()),
        Err(ActionError::StaleQuote)
    );
    let mut truce = w.clone().with_opening_wars(
        vec![],
        vec![(
            "AAA".into(),
            "CCC".into(),
            date().checked_add_days(1).unwrap(),
        )],
    );
    assert_eq!(
        truce.intervene_in_war(&quote, date()),
        Err(ActionError::Truce)
    );
    let mut conflict =
        world().with_opening_wars(vec![opening, war(&["AAA", "CCC"], &["FFF"])], vec![]);
    assert_eq!(
        conflict.intervene_in_war(&quote, date()),
        Err(ActionError::ParticipationConflict)
    );
    let mut subject = w.clone();
    subject
        .diplomacy
        .add_subject("AAA", "CCC", SubjectKind::Vassal);
    assert_eq!(
        subject.intervene_in_war(&quote, date()),
        Err(ActionError::ParticipationConflict)
    );
    w.intervene_in_war(&quote, date()).unwrap();
    assert!(w.at_war("AAA", "CCC") && w.war_allies("AAA", "DDD"));
    assert_eq!(w.war_leader(1, WarSide::Defender), Some("DDD"));
    assert_eq!(w.war(1).unwrap().defenders()["AAA"].role, WarRole::Ally);
    assert_eq!(
        w.intervene_in_war(&quote, date()),
        Err(ActionError::ParticipationConflict)
    );
}
