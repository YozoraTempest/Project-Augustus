// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Country, LedgerPolicy, Province, ProvinceKind, TimedEstateModifier};

mod fixtures {
    #![allow(dead_code)]
    use crate as augustus_core;

    include!("../../common/mod.rs");
}

#[test]
fn estate_outliner_matches_overview_order_and_tooltip_inputs() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let mut state = crate::EstateState::default();
    state.countries.insert(
        "AAA".into(),
        CountryEstateState {
            crown_land_milli: 30_000,
            slots: [
                ("old_estate".into(), CountryEstateSlot::default()),
                ("artisans".into(), CountryEstateSlot::default()),
                (
                    "guild".into(),
                    CountryEstateSlot {
                        loyalty_milli: 63_000,
                        land_share_milli: 70_000,
                        loyalty_modifiers: vec![
                            TimedEstateModifier {
                                desc_key: "active_bonus".into(),
                                value_milli: 5_000,
                                expires_on: date.checked_add_days(1).unwrap(),
                            },
                            TimedEstateModifier {
                                desc_key: "expired_bonus".into(),
                                value_milli: 12_000,
                                expires_on: date,
                            },
                        ],
                        ..Default::default()
                    },
                ),
            ]
            .into(),
            ..Default::default()
        },
    );
    let rules = EstateRules {
        definitions: ["guild", "artisans"]
            .map(|id| EstateDef {
                id: id.into(),
                base_influence_milli: 20_000,
                ..Default::default()
            })
            .into(),
        default_loyalty_milli: 50_000,
        happy_threshold_milli: 60_000,
        ..Default::default()
    };
    let world = World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        fixtures::military_rules(),
        [],
    )
    .unwrap()
    .with_estates(rules, state);
    let rows = world.estate_outliner_rows("AAA", date);
    let QueryResponse::EstatesOverview(overview) = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        world.player_visibility(),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::EstatesOverview,
    ) else {
        panic!("missing estates overview");
    };
    assert_eq!(
        rows.iter()
            .map(|row| row.estate_id.as_str())
            .collect::<Vec<_>>(),
        ["guild", "artisans", "old_estate"],
    );
    assert_eq!(rows[0].loyalty_equilibrium_milli, 55_000);
    assert_eq!(rows.len(), overview.estates.len());
    for (sidebar, full) in rows.iter().zip(&overview.estates) {
        assert_eq!(sidebar.estate_id, full.estate_id);
        assert_eq!(sidebar.loyalty_milli, full.loyalty_milli);
        assert_eq!(
            sidebar.loyalty_equilibrium_milli,
            full.loyalty_equilibrium_milli
        );
        assert_eq!(sidebar.loyalty_breakdown, full.loyalty_breakdown);
        assert_eq!(sidebar.influence_milli, full.influence_milli);
        assert_eq!(sidebar.land_share_milli, full.land_share_milli);
        assert_eq!(sidebar.tier, full.tier);
    }
}
