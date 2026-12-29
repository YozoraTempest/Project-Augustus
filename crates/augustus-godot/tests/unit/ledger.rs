// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    query::{LedgerPage, LedgerPageKind, LedgerPolicy, QueryRequest, QueryResponse},
    sync::{SeatFrame, SeatSyncTarget},
};
use augustus_eu4::content::{ContentLayer, LayerKind, MountSource};

#[test]
fn opening_ledger_follows_same_day_war_and_keeps_fixed_tax_once() {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "history/provinces/3 - Gale.txt",
            "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
        (
            "decisions/restore.txt",
            "country_decisions = { restore = { effect = { white_peace = FRA } } }",
        ),
        (
            "common/static_modifiers/border.txt",
            "all_nations = { land_forcelimit = 6 global_tax_income = 12 } occupied = { local_tax_modifier = -0.375 }",
        ),
    ] {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "border".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(dir.path().into()),
        replace_paths: vec![],
    });
    let (game, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let mut w = game.state().clone();
    let mut cache = LedgerCache::default();
    let date = game.start_date();
    let mut check = |w: &World, annual| {
        let tax = Money::from(annual) / Money::from(12);
        assert_eq!(w.monthly_taxes(["ENG"])[0].1, tax);
        let (seat, _) = w.extract_seat_baseline(
            SeatSyncTarget::Country("ENG".into()),
            &[2; 7],
            SeatFrame {
                date,
                humans: &["ENG"],
                events: &[],
            },
        );
        // 席位给出下一笔千分位实收，首次月结前余量为零。
        assert_eq!(seat.initial.budget.unwrap().tax, tax.trunc_with_scale(3));
        let local = cache.snapshot(
            (w, game.names()),
            &HashMap::new(),
            "ENG",
            date,
            (0, w.change_log().revision, 0),
            "economy",
        );
        let row = local.rows.iter().find(|r| r.tag == "ENG").unwrap();
        assert!(row.numbers.contains(&("tax", value(tax))));
        let QueryResponse::LedgerPage(LedgerPage::Economy(rows)) = w.execute_query(
            &SeatSyncTarget::Country("ENG".into()),
            &[2; 7],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::LedgerPage {
                page: LedgerPageKind::Economy,
            },
        ) else {
            panic!("expected economy ledger")
        };
        assert_eq!(
            rows.into_iter()
                .find(|r| r.tag == "ENG")
                .unwrap()
                .stats
                .unwrap()
                .tax,
            tax
        );
    };
    check(&w, 44);
    w.declare_war("ENG", "FRA", date).unwrap();
    check(&w, 41);
    w.execute(
        augustus_core::Command::EnactDecision {
            country: "ENG".into(),
            decision_id: "restore".into(),
        },
        date,
    )
    .unwrap();
    assert_eq!(w.province(3).unwrap().controller.as_deref(), Some("FRA"));
    check(&w, 36);
}
