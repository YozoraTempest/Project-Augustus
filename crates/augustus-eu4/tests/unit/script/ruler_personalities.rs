// SPDX-License-Identifier: GPL-3.0-only

use super::Role;

#[test]
fn real_court_1375() {
    use crate::{
        assets::{
            dlc::{RulesPreset, assemble_rules},
            mods::ModCatalog,
        },
        world::OpeningWorld,
    };
    use augustus_core::{
        ModifierKey,
        script::{EffectStmt as E, HookAction, Metric, TriggerExpr},
    };
    let Some(root) = std::env::var_os("EU4_GAME_DIR").or_else(|| std::env::var_os("EU4_DIR"))
    else {
        return;
    };
    let mount = |preset: RulesPreset| {
        assemble_rules(
            std::path::Path::new(&root),
            &ModCatalog::default(),
            preset.selection(),
        )
        .unwrap()
    };
    let free = mount(RulesPreset::Base1375Free);
    let mut opening = OpeningWorld::load_from_stack(&free.stack).unwrap();
    let date = opening.start_date();
    let w = opening.state_mut();
    let catalog = w.script_catalog();
    assert!(catalog.enabled_dlcs.contains("Rights of Man"));
    let rules = &catalog.ruler_personalities;
    assert_eq!(rules.entries.len(), 60);
    assert_eq!(
        Role::ALL.map(|r| rules
            .entries
            .values()
            .filter(|d| d.roles.contains_key(&r))
            .count()),
        [50, 50, 49]
    );
    assert_eq!((rules.extra, rules.first, rules.interval), (2, 10, 15));
    let just = &rules.entries["just_personality"];
    for role in Role::ALL {
        let metric = if role == Role::Ruler {
            Metric::Adm
        } else {
            Metric::CourtMetric(role, 0)
        };
        assert!(
            matches!(&just.roles[&role].factors[0].0,TriggerExpr::Compare(m,_,6) if m==&metric)
        );
    }
    for (key, def) in &rules.entries {
        assert_eq!(
            def.modifiers.len(),
            def.national.len(),
            "{key} {:?}",
            def.national
        );
    }
    assert_eq!(just.ai["easy_war_chance_multiplier"], "0.5");
    assert_eq!(just.ai["fair_fights"], "yes");
    assert_eq!(just.metadata["nation_designer_cost"], "2");
    assert_eq!(just.modifiers.len(), 1);
    assert!(just.modifiers.contains_key(&ModifierKey::GlobalUnrest));
    assert!(catalog.on_actions["on_bi_yearly_pulse"].iter().any(|a|matches!(a,HookAction::RandomEvents(rows) if rows.contains(&(50,"personality_events.10".into())))));
    for id in ["personality_events.10", "9450"] {
        let e = &catalog.events[id];
        let mut gaps = Vec::new();
        e.trigger.unsupported_trigger_keys(&mut gaps);
        assert!(gaps.is_empty(), "{id} {gaps:?} {:?}", e.trigger);
        let effects = &e.options[0].effect;
        if id == "9450" {
            assert!(effects.iter().any(|x|matches!(x,E::DefinePerson(Role::Heir,d) if d.claim==Some(30)&&d.dynasty.as_deref()==Some("ROOT"))));
        } else {
            assert!(effects.iter().any(
                |x| matches!(x,E::RulerModifier(name,1825) if name=="just_settlement_modifier")
            ));
        }
    }
    // Replay the original options on the same authoritative runner with unrelated
    // subscribers excluded, so the assertions do not depend on AI option rolls.
    let mut replay = augustus_core::script::ScriptCatalog::default();
    replay.on_actions.insert(
        "on_new_monarch".into(),
        ["9450", "personality_events.10"]
            .map(|id| HookAction::Effects(catalog.events[id].options[0].effect.clone()))
            .into(),
    );
    let mut scenario = w.clone().with_script_catalog(replay);
    scenario.resolve_monarch_death("FRA", date, None).unwrap();
    let ruler = scenario.officeholder("FRA", Role::Ruler).unwrap();
    let heir = scenario.officeholder("FRA", Role::Heir).unwrap();
    assert_eq!(heir.office.claim, Some(30));
    assert_eq!(heir.dynasty_id, ruler.dynasty_id);
    assert!(
        ruler
            .modifiers
            .iter()
            .any(|m| m.id == "just_settlement_modifier"
                && m.expires_on == date.checked_add_days(1825))
    );
    assert_eq!(
        w.personality_weight("DAN", Role::Ruler, "humane_personality", date),
        0
    );
    let king = w.person_id("DAN", Role::Ruler).unwrap();
    for junior in ["SWE", "NOR"] {
        assert_eq!(w.person_id(junior, Role::Ruler), Some(king));
    }
    assert_eq!(
        w.personality_weight("DAN", Role::Ruler, "immortal_personality", date),
        0
    );
    for k in ["just_personality", "cruel_personality"] {
        w.change_personality("DAN", Role::Ruler, k, false, date);
    }
    assert!(w.personality_weight("DAN", Role::Ruler, "just_personality", date) > 0);
    assert!(w.change_personality("DAN", Role::Ruler, "cruel_personality", true, date));
    assert_eq!(
        w.personality_weight("DAN", Role::Ruler, "just_personality", date),
        0
    );
    let pure = mount(RulesPreset::PureFiles);
    let catalog = augustus_core::script::ScriptCatalog {
        enabled_dlcs: crate::script::enabled_dlcs(&pure.stack, &mut vec![]),
        ruler_personalities: w.script_catalog().ruler_personalities.clone(),
        ..Default::default()
    };

    w.change_personality("DAN", Role::Ruler, "cruel_personality", false, date);
    let pure = w.clone().with_script_catalog(catalog);
    assert_eq!(
        pure.personality_weight("DAN", Role::Ruler, "just_personality", date),
        0
    );
}
