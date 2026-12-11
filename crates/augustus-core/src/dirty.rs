// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::ops::BitOr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirtyDomains(u32);

impl DirtyDomains {
    pub const EMPTY: Self = Self(0);
    pub const CLOCK: Self = Self(1 << 0);
    pub const TREASURY: Self = Self(1 << 1);
    pub const MONARCH_PWR: Self = Self(1 << 2);
    pub const MANPOWER: Self = Self(1 << 3);
    pub const PROVINCE_ECO: Self = Self(1 << 4);
    pub const CONSTRUCTION: Self = Self(1 << 5);
    pub const MILITARY: Self = Self(1 << 6);
    pub const DIPLOMACY: Self = Self(1 << 7);
    pub const MODIFIERS: Self = Self(1 << 8);
    pub const MAP_CONTROL: Self = Self(1 << 9);
    pub const TRADE: Self = Self(1 << 10);
    pub const ALL: Self = Self((1 << 11) - 1);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn is_empty(self) -> bool {
        self == Self::EMPTY
    }

    /// 返回用于跨语言传输的变化域位掩码。
    pub fn bits(self) -> u32 {
        self.0
    }
}

impl BitOr for DirtyDomains {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// Transient changes collected since the last drain. The revision survives a drain.
#[derive(Debug, Clone, Default)]
pub struct WorldChangeLog {
    pub revision: u64,
    pub domains: DirtyDomains,
    pub countries: BTreeSet<String>,
    pub provinces: BTreeSet<u32>,
    pub armies: BTreeSet<u32>,
    pub month_ticked: bool,
}

impl WorldChangeLog {
    pub(crate) fn mark(&mut self, domains: DirtyDomains) {
        self.domains.insert(domains);
        self.revision += 1;
    }

    pub(crate) fn country(&mut self, domains: DirtyDomains, tag: &str) {
        self.mark(domains);
        if !self.countries.contains(tag) {
            self.countries.insert(tag.to_owned());
        }
    }

    pub(crate) fn province(&mut self, domains: DirtyDomains, id: u32, owner: Option<&str>) {
        if let Some(tag) = owner {
            self.country(domains, tag);
        } else {
            self.mark(domains);
        }
        self.provinces.insert(id);
    }

    pub(crate) fn army(&mut self, domains: DirtyDomains, id: u32, country: &str) {
        self.country(domains, country);
        self.armies.insert(id);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, GameDate, Money, SavedGame, Simulation, UnitKind,
        debug::tests::{Game, date, world},
    };

    fn assert_change(
        log: &WorldChangeLog,
        domains: DirtyDomains,
        tags: &[&str],
        provinces: &[u32],
    ) {
        assert_eq!(log.domains, domains);
        assert_eq!(
            log.countries.iter().map(String::as_str).collect::<Vec<_>>(),
            tags
        );
        assert_eq!(log.provinces.iter().copied().collect::<Vec<_>>(), provinces);
        assert!(log.revision > 0);
    }

    #[test]
    fn stability_marks_power_treasury_and_modifiers() {
        let mut world = world();
        world
            .execute(
                Command::BoostStability {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        assert_change(
            world.change_log(),
            DirtyDomains::MONARCH_PWR | DirtyDomains::TREASURY | DirtyDomains::MODIFIERS,
            &["AAA"],
            &[],
        );
    }

    #[test]
    fn construction_start_marks_the_queue_and_country_treasury() {
        let mut world = world();
        world
            .execute(
                Command::StartConstruction {
                    country: "AAA".into(),
                    province: 1,
                    building: "workshop".into(),
                },
                date(),
            )
            .unwrap();
        assert_change(
            world.change_log(),
            DirtyDomains::CONSTRUCTION | DirtyDomains::TREASURY,
            &["AAA"],
            &[1],
        );
    }

    #[test]
    fn recruitment_changes_manpower_and_treasury() {
        let mut world = world();
        world
            .execute(
                Command::StartRecruitment {
                    country: "AAA".into(),
                    province: 1,
                    kind: UnitKind::Infantry,
                },
                date(),
            )
            .unwrap();
        assert_change(
            world.change_log(),
            DirtyDomains::MANPOWER | DirtyDomains::TREASURY | DirtyDomains::MILITARY,
            &["AAA"],
            &[1],
        );
        let order_id = world.recruitment_queue(1)[0].id();
        let before = world.take_change_log();
        world
            .execute(
                Command::CancelRecruitment {
                    country: "AAA".into(),
                    province: 1,
                    order_id: order_id.into(),
                },
                date(),
            )
            .unwrap();
        assert_eq!(world.change_log().domains, before.domains);
        assert!(world.change_log().revision > before.revision);
    }

    #[test]
    fn loan_marks_only_borrower_treasury() {
        let mut world = world();
        world
            .execute(
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        assert_change(world.change_log(), DirtyDomains::TREASURY, &["AAA"], &[]);
    }

    #[test]
    fn war_and_white_peace_mark_both_countries() {
        let mut game = Game::new();
        game.world
            .execute(
                Command::DeclareWar {
                    attacker: "AAA".into(),
                    defender: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        let domains = DirtyDomains::DIPLOMACY | DirtyDomains::MODIFIERS;
        assert_change(
            &game.world.take_change_log(),
            domains | DirtyDomains::TREASURY,
            &["AAA", "BBB"],
            &[],
        );
        game.exec("peace AAA BBB").unwrap();
        assert_change(game.world.change_log(), domains, &["AAA", "BBB"], &[]);
    }

    #[test]
    fn rejected_command_and_debug_inspection_leave_revision_alone() {
        let mut game = Game::new();
        assert!(
            game.world
                .execute(
                    Command::TakeLoan {
                        country: "ZZZ".into()
                    },
                    date()
                )
                .is_err()
        );
        game.exec("inspect country AAA").unwrap();
        assert_eq!(game.world.change_log().revision, 0);
        assert!(game.world.change_log().domains.is_empty());
    }

    #[test]
    fn debug_cash_marks_explicit_country_only() {
        let mut game = Game::new();
        game.exec("cash 7 BBB").unwrap();
        assert_change(
            game.world.change_log(),
            DirtyDomains::TREASURY,
            &["BBB"],
            &[],
        );
    }

    #[test]
    fn debug_core_marks_the_province_and_holder() {
        let mut game = Game::new();
        let domains = DirtyDomains::PROVINCE_ECO
            | DirtyDomains::MODIFIERS
            | DirtyDomains::MANPOWER
            | DirtyDomains::TREASURY;
        for command in ["add_core 4 AAA", "rm_core 4 AAA"] {
            game.exec(command).unwrap();
            assert_change(&game.world.take_change_log(), domains, &["AAA"], &[4]);
        }
    }

    #[test]
    fn foreign_core_does_not_change_owner_treasury_or_manpower() {
        let mut game = Game::new();
        game.exec("add_core 4 BBB").unwrap();
        assert_change(
            game.world.change_log(),
            DirtyDomains::PROVINCE_ECO | DirtyDomains::MODIFIERS,
            &["AAA", "BBB"],
            &[4],
        );
    }

    #[test]
    fn transfer_reports_previous_and_new_owners_and_map_flag_consumes_once() {
        let mut game = Game::new();
        game.exec("own 3 AAA").unwrap();
        let change = game.world.change_log();
        assert!(
            change
                .domains
                .contains(DirtyDomains::MAP_CONTROL | DirtyDomains::PROVINCE_ECO)
        );
        assert_eq!(
            change.countries,
            BTreeSet::from(["AAA".into(), "BBB".into()])
        );
        assert_eq!(change.provinces, BTreeSet::from([3]));
        let revision = change.revision;
        assert!(game.world.take_control_changed());
        assert!(!game.world.take_control_changed());
        let drained = game.world.take_change_log();
        assert!(
            drained
                .domains
                .contains(DirtyDomains::MAP_CONTROL | DirtyDomains::PROVINCE_ECO)
        );
        assert_eq!(drained.revision, revision);
        assert!(game.world.change_log().domains.is_empty());
        assert_eq!(game.world.change_log().revision, revision);
    }

    #[test]
    fn draining_the_change_log_preserves_the_map_refresh_flag() {
        let mut game = Game::new();
        game.exec("own 3 AAA").unwrap();
        assert!(
            game.world
                .take_change_log()
                .domains
                .contains(DirtyDomains::MAP_CONTROL)
        );
        assert!(game.world.take_change_log().domains.is_empty());
        assert!(game.world.take_control_changed());
        assert!(!game.world.take_control_changed());
    }

    #[test]
    fn ordinary_day_marks_only_clock() {
        let mut world = world();
        Simulation::new(date()).advance_days(&mut world, 1, None);
        assert_change(world.change_log(), DirtyDomains::CLOCK, &[], &[]);
        assert!(!world.change_log().month_ticked);
    }

    #[test]
    fn month_tick_collects_finances_and_power_and_drain_clears_month_flag() {
        let mut world = world();
        let mut sim = Simulation::new(GameDate::new(1444, 11, 30).unwrap());
        sim.advance_days(&mut world, 1, None);
        let month = world.take_change_log();
        assert!(month.month_ticked);
        assert!(
            month
                .domains
                .contains(DirtyDomains::CLOCK | DirtyDomains::TREASURY | DirtyDomains::MONARCH_PWR)
        );
        assert_eq!(
            month.countries,
            BTreeSet::from(["AAA".into(), "BBB".into()])
        );
        sim.advance_days(&mut world, 1, None);
        assert!(!world.change_log().month_ticked);
        assert!(world.change_log().revision > month.revision);
    }

    #[test]
    fn completed_building_reports_only_the_affected_province_on_an_ordinary_day() {
        let mut world = world();
        let mut sim = Simulation::new(date());
        world
            .execute(
                Command::StartConstruction {
                    country: "AAA".into(),
                    province: 1,
                    building: "workshop".into(),
                },
                date(),
            )
            .unwrap();
        sim.advance_days(&mut world, 29, None);
        world.take_change_log();
        sim.advance_days(&mut world, 1, None);
        let change = world.change_log();
        assert!(change.domains.contains(
            DirtyDomains::CLOCK | DirtyDomains::CONSTRUCTION | DirtyDomains::PROVINCE_ECO
        ));
        assert_eq!(change.provinces, BTreeSet::from([1]));
        assert_eq!(change.countries, BTreeSet::from(["AAA".into()]));
    }

    #[test]
    fn tracking_does_not_change_saved_bytes_or_restore_the_revision() {
        let mut game = Game::new();
        let base = game.world.clone();
        game.exec("cash 10").unwrap();
        game.exec("cash -10").unwrap();
        assert_eq!(
            game.world.country("AAA").unwrap().finances.treasury(),
            Money::from(500)
        );
        let bytes = |w| serde_json::to_vec(&SavedGame::capture(w, &game.sim, "AAA")).unwrap();
        let untouched = bytes(&base);
        assert_eq!(bytes(&game.world), untouched);
        let restored = serde_json::from_slice::<SavedGame>(&untouched)
            .unwrap()
            .restore(&base)
            .unwrap();
        assert_eq!(restored.world.change_log().revision, 0);
        assert_eq!(bytes(&restored.world), untouched);
    }
}
