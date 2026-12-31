// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, LedgerPolicy, ModifierKey::*, QueryRequest, QueryResponse, World,
    espionage::NetworkKey, sync::SeatSyncTarget,
};
use augustus_eu4::{
    assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    },
    world::OpeningWorld,
};

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn opening_imperial_benefits() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (mut game, _) =
        OpeningWorld::load_requested(&rules.stack, Some("1444.11.11"), None, None).unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let t = w.hre().emperor.as_deref().unwrap();
    let mut rules = w.hre_rules().clone();
    for role in ["emperor", "states_in_hre", "free_cities_in_hre"] {
        rules.static_modifiers.remove(role).unwrap();
    }
    let control = w.clone().with_hre(rules, w.hre().clone());
    let quotes = |w: &World| {
        let QueryResponse::Advisors(rows) = w.execute_query(
            &SeatSyncTarget::Country(t.into()),
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Advisors,
        ) else {
            panic!("advisor query failed")
        };
        rows
    };
    let advisors = |w: &World| {
        let rows = quotes(w);
        (rows.len(), rows.iter().filter(|row| row.can_hire).count())
    };
    let key = NetworkKey::new(t, "FRA");
    let summary = |w: &World| {
        (
            advisors(w),
            w.relation_slots(t),
            w.free_officer_pool(t, false),
            w.country_land_force_limit(t),
            w.country_manpower(t),
            w.political_changes(t),
            w.monthly_taxes([t]),
            w.spy_rate_breakdown(&key).growth_micro,
        )
    };
    println!("{:?} vs {:?}", summary(w), summary(&control));
    assert!(advisors(w).0 > advisors(&control).0);
    assert!(w.relation_slots(t) > control.relation_slots(t));
    assert!(w.free_leader_pool(t) > control.free_leader_pool(t));
    assert!(w.free_officer_pool(t, false) > control.free_officer_pool(t, false));
    assert!(w.country_land_force_limit(t) > control.country_land_force_limit(t));
    assert!(
        w.country_manpower(t).unwrap().capacity > control.country_manpower(t).unwrap().capacity
    );
    assert_eq!(
        w.country_manpower(t).unwrap().available,
        control.country_manpower(t).unwrap().available
    );
    assert!(w.political_changes(t).unwrap().1 > control.political_changes(t).unwrap().1);
    assert!(w.monthly_taxes([t])[0].1 > control.monthly_taxes([t])[0].1);
    assert!(
        w.spy_rate_breakdown(&key).growth_micro > control.spy_rate_breakdown(&key).growth_micro
    );
    let ordinary = quotes(&control);
    let extra = quotes(w)
        .into_iter()
        .find(|row| {
            row.can_hire
                && !ordinary
                    .iter()
                    .any(|c| (c.power, c.id) == (row.power, row.id))
        })
        .unwrap();
    let hire = Command::HireAdvisor {
        country: t.into(),
        expected: extra.clone(),
    };
    let mut hired = w.clone();
    hired.execute(hire, date).unwrap();
    let paid =
        w.country(t).unwrap().finances.treasury() - hired.country(t).unwrap().finances.treasury();
    assert_eq!(paid, extra.hiring);
    assert!(
        quotes(&hired)
            .iter()
            .any(|c| c.employed && (c.power, c.id) == (extra.power, extra.id))
    );
    println!("extra candidate hired for {paid}");
    let mut state = w.hre().clone();
    state.authority_milli = 100_000;
    let reform_id = w.hre_rules().nodlc_reforms[0].id.clone();
    state.enacted_reforms.push(reform_id.clone());
    state.imperial_ban_allowed = true;
    let mut revoked = w.clone().with_hre(w.hre_rules().clone(), state);
    let reputation = |w: &World| {
        w.country_modifier_breakdown(t, DiplomaticReputation)
            .unwrap()
            .flat_total
    };
    let before = reputation(&revoked);
    revoked
        .execute(
            Command::RevokeImperialReform {
                country: t.into(),
                reform_id,
            },
            date,
        )
        .unwrap();
    assert!(!revoked.hre().imperial_ban_allowed);
    assert!(reputation(&revoked) < before);
    println!(
        "authority {} reputation {} -> {} until {:?}",
        revoked.hre().authority_milli,
        before,
        reputation(&revoked),
        revoked.script_state().country_modifiers[t]
            .iter()
            .find(|m| m.id == "emperor_revoked_reform")
            .unwrap()
            .expires_on
    );
}
