// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn icons_only_show_current_countrys_visible_unexpired_modifiers() {
    let today = GameDate::new(1450, 1, 1).unwrap();
    let item = |id: &str, hidden, expires_on| TimedModifier {
        id: id.to_owned(),
        hidden,
        expires_on,
    };
    let mut state = ScriptState::default();
    state.country_modifiers.insert(
        "AAA".into(),
        vec![
            item("ended", false, Some(today)),
            item("hidden", true, None),
            item("current", false, GameDate::new(1450, 1, 2)),
            item("permanent", false, None),
        ],
    );
    state
        .country_modifiers
        .insert("BBB".into(), vec![item("other", false, None)]);
    let ids: Vec<_> = visible(&state, "AAA", today)
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(ids, ["current", "permanent"]);
    assert_eq!(visible(&state, "", today).count(), 0);
}

#[test]
fn flat_and_percentage_keep_their_units_and_benefit_colors() {
    let mut data = ModifierBreakdown::default();
    assert!(amounts(AdvisorCost, &data, &|_| None).is_empty());
    data.permille_total = -100;
    assert_eq!(amounts(AdvisorCost, &data, &|_| None), "§G-10.0%§!");
    data.permille_total = 100;
    assert_eq!(amounts(InfantryCost, &data, &|_| None), "§R+10.0%§!");
    assert_eq!(icon_key(InfantryCost), "infantry_cost");
    assert_eq!(tooltip::modifier_key(InfantryCost), Some("INFANTRY_COST"));
    for (key, icon, label) in [
        (MercenaryCost, "mercenary_cost", "MERCENARY_COST"),
        (
            FortMaintenanceModifier,
            "fort_maintenance_modifier",
            "FORT_MAINTENANCE_MODIFIER",
        ),
        (
            EmbracementCost,
            "embracement_cost",
            "MODIFIER_EMBRACEMENT_COST",
        ),
    ] {
        assert_eq!(amounts(key, &data, &|_| None), "§R+10.0%§!");
        assert_eq!(icon_key(key), icon);
        assert_eq!(tooltip::modifier_key(key), Some(label));
    }
    data.permille_total = -100;
    data.flat_total = Money::ONE;
    let both = amounts(AdvisorCost, &data, &|_| None);
    assert_eq!(both, "§R+1§! / §G-10.0%§!");
}

#[test]
fn overview_distinguishes_counts_points_and_percentages() {
    for (key, input, expected) in [
        (Diplomats, ModifierValue::Flat(Money::from(3)), "§G+3§!"),
        (
            DiplomaticReputation,
            ModifierValue::Flat(Money::ONE),
            "§G+1.00§!",
        ),
        (
            GoverningCapacity,
            ModifierValue::Flat(Money::from(550)),
            "§G+550§!",
        ),
        (Discipline, ModifierValue::Permille(50), "§G+5.0%§!"),
        (HeirChance, ModifierValue::Permille(1000), "§G+100.0%§!"),
        (CavToInfRatio, ModifierValue::Permille(600), "§G+60.0%§!"),
        (UnjustifiedDemands, ModifierValue::Permille(25), "§R+2.5%§!"),
    ] {
        assert_eq!(amount(key, input, &|_| None), expected, "{key:?}");
    }
}

#[test]
fn multiple_permissions_still_display_one_localised_answer() {
    let data = ModifierBreakdown {
        flat_total: Money::from(2),
        ..ModifierBreakdown::default()
    };
    let answer = amounts(HasMarines, &data, &|name| {
        (name == "LEDGER_YES").then_some("Allowed")
    });
    assert_eq!(answer, "§GAllowed§!");
}
