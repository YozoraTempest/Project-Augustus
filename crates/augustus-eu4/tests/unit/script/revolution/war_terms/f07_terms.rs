// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    content::ContentStack,
    script::revolution::{compile, files},
};
use augustus_core::Money;

#[test]
fn countervictory_uses_its_own_terms_and_only_live_requirements() {
    let base = files(&[
        (
            "common/cb_types/conflicts.txt",
            r#"
            cb_spread_the_revolution = {
                valid_for_subject = no war_goal = rally
                prerequisites_self = { is_revolutionary = yes }
                prerequisites = { FROM = { is_revolutionary = no } }
            }
            cb_annex_the_revolution = { war_goal = annex }
            cb_crush_the_revolution = {
                valid_for_subject = no war_goal = siege
                prerequisites_self = { is_revolutionary = no }
                prerequisites = { NOT = { truce_with = FROM } }
            }"#,
        ),
        (
            "common/wargoal_types/conflicts.txt",
            r#"
            rally = {
                type = superiority
                attacker = {
                    prestige_factor = 2 badboy_factor = 1 peace_cost_factor = 0.75
                    # required_treaty_to_take_provinces = { po_spread_revolution }
                    peace_options = { po_gold po_spread_revolution }
                }
                defender = {
                    prestige_factor = 3 badboy_factor = 1 peace_cost_factor = 0.25
                    peace_options = { po_dismantle_revolution }
                }
            }
            siege = {
                type = take_capital
                attacker = {
                    prestige_factor = 1 badboy_factor = 2 peace_cost_factor = 1
                    peace_options = { po_extinguish_the_revolution po_dismantle_revolution po_gold }
                    required_treaty_to_take_provinces = { po_dismantle_revolution po_extinguish_the_revolution }
                }
                defender = {
                    prestige_factor = 2 badboy_factor = 3 peace_cost_factor = 1
                    required_treaty_to_take_provinces = { po_spread_revolution }
                    peace_options = { po_gold po_spread_revolution }
                }
            }"#,
        ),
    ]);
    let rules = compile(&ContentStack::single_base(base.path()));
    let war = rules.war;
    assert!(!war.casus_belli.contains_key("cb_annex_the_revolution"));
    let spread = &war.casus_belli["cb_spread_the_revolution"];
    assert!(!spread.valid_for_subject);
    let rally = &war.goals[&spread.war_goal];
    assert_eq!(
        rally.attacker.peace_options,
        ["po_gold", "po_spread_revolution"]
    );
    assert!(rally.attacker.required_treaty_to_take_provinces.is_empty());
    assert_eq!(rally.defender.peace_options, ["po_dismantle_revolution"]);
    assert_eq!(rally.defender.peace_cost_factor, Money::new(25, 2));
    let siege = &war.goals[&war.casus_belli["cb_crush_the_revolution"].war_goal];
    assert_eq!(
        siege.attacker.required_treaty_to_take_provinces,
        ["po_dismantle_revolution", "po_extinguish_the_revolution"]
    );
    assert_eq!(
        siege.defender.required_treaty_to_take_provinces,
        ["po_spread_revolution"]
    );
    assert_eq!(
        siege.defender.peace_options,
        ["po_gold", "po_spread_revolution"]
    );
    assert!(war.extinguish.is_none());
}

#[test]
fn standalone_treaty_distinguishes_direct_clear_from_extra_effects() {
    let source = r#"po_extinguish_the_revolution = {
        warscore_cost = { all_provinces = 0 no_provinces = 40 }
        warscore_cap = 47 requires_is_allowed = yes
        requires_demand_independence = no is_make_subject = yes
        is_allowed = { always = yes }
        is_visible = { FROM = { is_revolutionary = no } }
        effect = {
            add_mil_power = 9 add_adm_power = 7 add_dip_power = 8
            FROM = { every_owned_province = {
                limit = { has_revolution_in_province = yes }
                set_revolution_in_province = no
            } }
        }
    }"#;
    let read = |text: &str| {
        let base = files(&[("common/peace_treaties/compact.txt", text)]);
        compile(&ContentStack::single_base(base.path()))
            .war
            .extinguish
            .unwrap()
    };
    let term = read(source);
    assert!(term.bare_clear && term.is_make_subject && term.requires_is_allowed);
    assert!(!term.requires_demand_independence);
    assert_eq!(term.warscore_cost["no_provinces"], Money::from(40));
    assert_eq!(term.warscore_cap, Money::from(47));
    assert_eq!(
        [term.add_adm_power, term.add_dip_power, term.add_mil_power],
        [7, 8, 9].map(Money::from)
    );
    let protected = read(&source.replace(
        "set_revolution_in_province = no",
        "set_revolution_in_province = no add_province_modifier = { name = respite duration = 5 }",
    ));
    assert!(!protected.bare_clear);
}
