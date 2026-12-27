// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::tradition::{Branch, MICRO_PER_POINT, SavedTraditions, TraditionSource, TraditionState};
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, REBEL_TAG,
};

impl World {
    /// 仅权威世界持有完整账本。无历史的国家从零开始。
    pub fn traditions(&self, tag: &str) -> Option<TraditionState> {
        if self.shadow_target.is_some() || tag == REBEL_TAG {
            return None;
        }
        self.country(tag)?;
        Some(self.traditions.get(tag).copied().unwrap_or_default())
    }

    pub fn capture_traditions(&self) -> Option<SavedTraditions> {
        self.shadow_target.is_none().then(|| {
            SavedTraditions(
                self.country_tags()
                    .filter_map(|tag| Some((tag.clone(), self.traditions(tag)?)))
                    .collect(),
            )
        })
    }

    /// 在恢复国家和生效规则之后、恢复军队之前调用。旧档不推演历史。
    pub fn restore_traditions(
        &mut self,
        saved: Option<SavedTraditions>,
        date: GameDate,
    ) -> Result<(), String> {
        let Some(SavedTraditions(accounts)) = saved else {
            self.traditions = Default::default();
            return Ok(());
        };
        if !accounts
            .keys()
            .eq(self.country_tags().filter(|tag| tag.as_str() != REBEL_TAG))
        {
            return Err("game.traditions: invalid country roster".into());
        }
        for (tag, state) in &accounts {
            for (name, account) in [("army", state.army), ("navy", state.navy)] {
                if !account.valid(date) {
                    return Err(format!("game.traditions.{tag}.{name}: invalid account"));
                }
            }
        }
        self.traditions = accounts.into();
        Ok(())
    }

    pub(crate) fn settle_traditions(&mut self, date: GameDate) {
        if self.shadow_target.is_some() || date.day() != 1 {
            return;
        }
        self.retire_admirals(date);
        let updates: Vec<_> = self
            .landed_country_tags()
            .filter_map(|tag| {
                let mut state = self.traditions(tag)?;
                let income = |key| {
                    let points = self.country_flat(tag, key);
                    i64::try_from((points * Money::from(MICRO_PER_POINT)).trunc()).unwrap_or(
                        if points.is_sign_negative() {
                            i64::MIN
                        } else {
                            i64::MAX
                        },
                    )
                };
                state
                    .army
                    .settle(date, income(ModifierKey::ArmyTradition), 0);
                state.navy.settle(
                    date,
                    income(ModifierKey::NavyTradition),
                    self.country_rate(tag, ModifierKey::NavyTraditionDecay),
                );
                Some((tag.clone(), state))
            })
            .collect();
        for (tag, state) in updates {
            self.set_traditions(&tag, state);
        }
    }

    /// 脚本、战果与攻陷均即时记账，不改写已经结算的年度来源。
    pub fn change_tradition(
        &mut self,
        tag: &str,
        branch: Branch,
        amount_micro: i64,
        source: TraditionSource,
        date: GameDate,
    ) -> Option<i64> {
        let mut state = self.traditions(tag)?;
        let account = match branch {
            Branch::Army => &mut state.army,
            Branch::Navy => &mut state.navy,
        };
        let applied = account.change(date, source, amount_micro);
        self.set_traditions(tag, state);
        Some(applied)
    }

    fn set_traditions(&mut self, tag: &str, state: TraditionState) {
        let old = self.traditions.get(tag).copied().unwrap_or_default();
        if old == state {
            return;
        }
        self.traditions.insert(tag.to_owned(), state);
        let mut dirty = D::MILITARY;
        if old.army.balance_micro != state.army.balance_micro {
            dirty = dirty | D::MANPOWER | D::MODIFIERS;
            if state.army.balance_micro < old.army.balance_micro {
                self.clamp_country_army_morale(tag);
            }
        }
        if old.navy.balance_micro != state.navy.balance_micro {
            dirty = dirty | D::MODIFIERS;
        }
        self.change_log.country(dirty, tag);
    }

    // 按存量缩放静态规则，五个消费者及其预览共用修正汇总；年度收入键不经过缩放。
    pub(super) fn collect_tradition_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        use ModifierKey::*;
        let (branch, maximum) = match key {
            LandMoraleModifier => (Branch::Army, 250),
            ManpowerRecoverySpeed | RecoverArmyMoraleSpeed => (Branch::Army, 100),
            SiegeAbility => (Branch::Army, 50),
            NavalMoraleModifier => (Branch::Navy, 250),
            _ => return,
        };
        let Some(state) = self.traditions(tag) else {
            return;
        };
        let account = match branch {
            Branch::Army => state.army,
            Branch::Navy => state.navy,
        };
        let rate = account.balance_micro * maximum / (100 * MICRO_PER_POINT);
        if rate != 0 {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Permille(rate),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{EffectStmt, ModifierDef, ScopeContext, ScopeTarget, ScriptCatalog};
    use crate::{
        Country, Development, EconomyRules, Fleet, LandConnection, NavalRules, NodeSiegeModifiers,
        OpeningWarSpec, Province, ProvinceKind, ShipDefinition, ShipKind, Simulation, TradeGraph,
        TradeNode,
    };
    use std::collections::BTreeMap;

    mod common {
        use crate as augustus_core;
        include!("../../tests/common/mod.rs");
    }

    mod leader_contracts {
        include!("leaders/contracts.rs");
    }
    fn date() -> GameDate {
        GameDate::new(1450, 12, 31).unwrap()
    }

    fn world() -> World {
        let mut rules = common::military_rules();
        rules.base_land_forcelimit = Money::from(6);
        rules.supply_base = 4;
        rules.starting_army_size = Money::ONE;
        let countries = [("AAA", 1), ("BBB", 2)].map(|(tag, id)| {
            let mut country = Country::new(tag);
            country.capital = Some(id);
            country.monarch_power.mil = 100;
            country.dip_tech = Some(1);
            country
        });
        let provinces = (1..=4)
            .map(|id| {
                let mut p = Province::new(ProvinceKind::Land);
                let tag = if id % 2 == 1 { "AAA" } else { "BBB" };
                p.owner = Some(tag.into());
                p.controller = p.owner.clone();
                p.cores.insert(tag.into());
                p.development = Development {
                    tax: Some(1),
                    production: Some(1),
                    manpower: Some(1),
                };
                (id, p)
            })
            .collect();
        let connections = [(1, 3), (3, 4), (4, 2)].map(|(from, to)| LandConnection {
            from,
            to,
            distance: 10,
        });
        let mut w = World::new(countries, provinces, 1..=4, [], rules, connections)
            .unwrap()
            .with_age_rules(common::age_rules(), date());
        w.spawn_starting_armies();
        w
    }

    fn war() -> World {
        world().with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date(),
                casus_belli: Default::default(),
                attackers: vec![("AAA".into(), date())],
                defenders: vec![("BBB".into(), date())],
            }],
            vec![],
        )
    }

    fn source(w: World, key: ModifierKey, value: ModifierValue) -> World {
        let mut catalog = ScriptCatalog::default();
        catalog.modifiers.insert(
            "benefit".into(),
            ModifierDef {
                id: "benefit".into(),
                values: BTreeMap::from([(key, value)]),
                power_values: vec![],
                unsupported_keys: vec![],
                invalid_keys: vec![],
            },
        );
        w.with_script_catalog(catalog)
    }

    fn toggle(w: &mut World, target: ScopeTarget, enabled: bool) {
        let effect = if enabled {
            EffectStmt::AddModifier {
                id: "benefit".into(),
                duration: None,
                hidden: false,
            }
        } else {
            EffectStmt::RemoveModifier("benefit".into())
        };
        w.script_change(&ScopeContext::new(target), &effect, date(), None)
            .unwrap();
    }

    #[test]
    fn supply_threshold_changes_next_month_attrition_only_in_the_target_province() {
        let mut w = source(
            world(),
            ModifierKey::SupplyLimitModifier,
            ModifierValue::Permille(250),
        );
        let before = w.supply_forecast(1, date()).unwrap();
        assert_eq!((before.supply_limit, before.regiment_count), (5, 6));
        assert!(before.loss > 0);
        toggle(&mut w, ScopeTarget::Province(1), true);
        let after = w.supply_forecast(1, date()).unwrap();
        assert_eq!((after.supply_limit, after.loss), (6, 0));
        assert_eq!(w.supply_forecast(2, date()).unwrap().loss, before.loss);
        Simulation::new(date()).advance_days(&mut w, 1, None);
        assert_eq!(w.armies()[&1].strength(), 6000);
        assert_eq!(w.armies()[&2].strength(), 6000 - u64::from(before.loss));
    }

    fn cutter() -> ShipDefinition {
        ShipDefinition {
            id: "cutter".into(),
            kind: ShipKind::Light,
            dip_tech: 0,
            cost: Money::ZERO,
            days: 1,
            sailors: 50,
            speed: Money::ONE,
            annual_maintenance: Money::ZERO,
            hull: 100,
            cannons: 10,
            trade_power: Money::ZERO,
        }
    }

    #[test]
    fn global_sailors_preserve_stock_through_growth_recovery_and_revocation() {
        let rules = NavalRules {
            ships: BTreeMap::from([("cutter".into(), cutter())]),
            ports: BTreeMap::from([(1, 5), (3, 5)]),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        };
        let mut w = source(
            world().with_naval_rules(rules),
            ModifierKey::GlobalSailors,
            ModifierValue::Flat(Money::from(400)),
        );
        let change = |w: &mut World, tag: &str, enabled| {
            toggle(w, ScopeTarget::Country(tag.into()), enabled);
        };
        let (old, cap) = w.sailors("AAA");
        assert!(cap > 0 && old == cap);
        change(&mut w, "AAA", true);
        assert_eq!(w.sailors("AAA"), (old, cap + 400));
        change(&mut w, "BBB", true);
        assert_eq!(w.sailors("BBB"), (0, 400));
        w.recover_sailors();
        assert!(w.sailors("AAA").0 > old);
        assert_eq!(w.sailors("BBB"), (40, 400));
        change(&mut w, "AAA", false);
        assert_eq!(w.sailors("AAA"), (old, cap));
        change(&mut w, "AAA", true);
        assert_eq!(w.sailors("AAA"), (old, cap + 400));
        w.start_ship("AAA", 1, ShipKind::Light, date()).unwrap();
        change(&mut w, "AAA", false);
        assert_eq!(w.sailors("AAA"), (old - 50, cap));
        w.change_sailor_capacity("AAA", |w| change(w, "AAA", true));
        assert_eq!(w.sailors("AAA"), (old - 50, cap + 400));
    }

    #[test]
    fn sailors_reach_capacity_without_reissuing_expired_or_stacked_bonuses() {
        let mut w = source(
            world().with_naval_rules(NavalRules {
                ports: BTreeMap::from([(1, 5)]),
                sailors_per_development: 100,
                recovery_months: 2,
                ..Default::default()
            }),
            ModifierKey::GlobalSailors,
            ModifierValue::Flat(Money::from(400)),
        );
        let mut rules = EconomyRules::default();
        rules.base_modifiers.insert(
            ModifierKey::GlobalSailors,
            ModifierValue::Flat(Money::from(100)),
        );
        w = w.with_economy_rules(rules.clone());
        assert_eq!(w.sailors("AAA"), (300, 400));
        assert_eq!(w.sailors("BBB"), (0, 100));
        w.recover_sailors();
        assert_eq!(w.sailors("AAA"), (400, 400));
        assert_eq!(w.sailors("BBB"), (50, 100));
        let scope = ScopeContext::country("AAA");
        let bonus = EffectStmt::AddModifier {
            id: "benefit".into(),
            duration: Some(1),
            hidden: false,
        };
        w.script_change(&scope, &bonus, date(), None).unwrap();
        assert_eq!(w.sailors("AAA"), (400, 800));
        w.script_change(&scope, &EffectStmt::AddSailors(400), date(), None)
            .unwrap();
        assert_eq!(w.sailors("AAA"), (800, 800));
        let tomorrow = date().checked_add_days(1).unwrap();
        w.expire_script_modifiers(tomorrow, None);
        assert_eq!(w.sailors("AAA"), (400, 400));
        w.script_change(&scope, &bonus, tomorrow, None).unwrap();
        assert_eq!(w.sailors("AAA"), (400, 800));

        w.expire_script_modifiers(tomorrow.checked_add_days(1).unwrap(), None);
        w = w.with_economy_rules(EconomyRules::default());
        assert_eq!(w.sailors("AAA"), (300, 300));
        w = w.with_economy_rules(rules);
        assert_eq!(w.sailors("AAA"), (300, 400));
    }

    #[test]
    fn shadow_world_does_not_inherit_opening_tradition_modifiers() {
        use crate::sync::{SeatFrame, SeatSyncTarget};
        let mut opening = world();
        for branch in [Branch::Army, Branch::Navy] {
            opening.change_tradition(
                "AAA",
                branch,
                100 * MICRO_PER_POINT,
                TraditionSource::Script,
                date(),
            );
        }
        let (base, _) = opening.extract_seat_baseline(
            SeatSyncTarget::Country("BBB".into()),
            &[0, 2, 2, 2, 2],
            SeatFrame {
                date: date(),
                humans: &["BBB"],
                events: &[],
            },
        );
        let mut shadow = opening.clone();
        shadow
            .apply_authoritative_baseline(&opening, &base)
            .unwrap();
        assert!(shadow.traditions("AAA").is_none());
        for key in [
            ModifierKey::LandMoraleModifier,
            ModifierKey::NavalMoraleModifier,
        ] {
            assert_eq!(opening.country_rate("AAA", key), 250);
            assert_eq!(shadow.country_rate("AAA", key), 0);
        }
    }

    #[test]
    fn tradition_small_annual_income_survives_year_end_restore_and_removal() {
        let mut w = source(
            world(),
            ModifierKey::ArmyTradition,
            ModifierValue::Flat(Money::new(25, 3)),
        );
        toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
        let mut sim = Simulation::new(date());
        sim.advance_days(&mut w, 1, None);
        assert_eq!(w.traditions("AAA").unwrap().army.balance_micro, 2083);
        for year in 1451..=1452 {
            for month in 1..=12 {
                w.settle_traditions(GameDate::new(year, month, 1).unwrap());
            }
            if year == 1451 {
                let saved = w.capture_traditions();
                assert_eq!(w.traditions("AAA").unwrap().army.balance_micro, 24434);
                w.restore_traditions(None, date()).unwrap();
                w.restore_traditions(saved, GameDate::new(year, 12, 1).unwrap())
                    .unwrap();
            }
        }
        let state = w.traditions("AAA").unwrap();
        assert_eq!(state.army.balance_micro, 47675);
        assert_eq!(state.navy.balance_micro, 0);
        assert_eq!(w.traditions("BBB").unwrap().army.balance_micro, 0);
        toggle(&mut w, ScopeTarget::Country("AAA".into()), false);
        w.settle_traditions(GameDate::new(1453, 1, 1).unwrap());
        assert!((1..47675).contains(&w.traditions("AAA").unwrap().army.balance_micro));
        let mut invalid = w.capture_traditions().unwrap();
        invalid.0.get_mut("AAA").unwrap().army.balance_micro = 101 * MICRO_PER_POINT;
        assert!(
            w.restore_traditions(Some(invalid), GameDate::new(1453, 1, 1).unwrap())
                .is_err()
        );
    }

    #[test]
    fn tradition_recruitment_respects_script_and_morale_and_manpower_recover_at_scaled_rates() {
        let mut w = world();
        w.country_mut("AAA")
            .unwrap()
            .manpower
            .as_mut()
            .unwrap()
            .available = 0;
        let recovery = w.country_manpower("AAA").unwrap().monthly_recovery;
        let mut control = w.clone();
        w.change_tradition(
            "AAA",
            Branch::Army,
            101 * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        );
        let max = w.country_morale_milli("AAA");
        let current = |w: &World| w.armies()[&1].average_morale(w.country_morale_milli("AAA"));
        assert_eq!((current(&w), max), (2000, 2500));
        for regiment in &mut w.military.armies.get_mut(&1).unwrap().regiments {
            regiment.morale = 0;
        }
        w.recover_monthly_morale();
        assert_eq!(current(&w), 550);
        for _ in 0..4 {
            w.recover_monthly_morale();
        }
        assert_eq!(current(&w), 2500);
        w.recover_monthly_manpower();
        assert!(w.country_manpower("AAA").unwrap().available > recovery);
        let script = |w: &mut World, points| {
            w.script_change(
                &ScopeContext::country("AAA"),
                &EffectStmt::CreateGeneral(points),
                date(),
                None,
            )
            .unwrap()
        };
        w.quote_general("AAA").unwrap();
        w.recruit_leader("AAA", false, date()).unwrap();
        script(&mut control, 100);
        assert_eq!(w.generals(), control.generals());
        script(&mut w, 0);
        control.recruit_leader("AAA", false, date()).unwrap();
        assert_eq!(w.generals(), control.generals());
        w.settle_traditions(GameDate::new(1451, 1, 1).unwrap());
        assert!(w.country_morale_milli("AAA") < max);
        assert_eq!(current(&w), w.country_morale_milli("AAA"));
        w.change_tradition(
            "AAA",
            Branch::Army,
            -101 * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        );
        assert_eq!(current(&w), 2000);
        assert_eq!(w.traditions("AAA").unwrap().army.remainder, 0);
    }

    #[test]
    fn naval_tradition_decays_independently_and_reduces_morale_damage_in_combat() {
        let ship = cutter();
        let mut w = war().with_naval_rules(NavalRules {
            ships: BTreeMap::from([(ship.id.clone(), ship)]),
            sea_edges: BTreeMap::from([(5, BTreeMap::new())]),
            ..Default::default()
        });
        for (id, tag) in [(1, "AAA"), (2, "BBB")] {
            w.naval.fleets.insert(
                id,
                Fleet {
                    admiral: None,
                    country: tag.into(),
                    mission: None,
                    province: 5,
                    ships: BTreeMap::from([(id, "cutter".into())]),
                    movement: None,
                    condition: Default::default(),
                    retreating: false,
                },
            );
        }
        w.change_tradition(
            "AAA",
            Branch::Navy,
            100 * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        );
        w.change_tradition(
            "BBB",
            Branch::Army,
            100 * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        );
        w.settle_traditions(GameDate::new(1451, 1, 1).unwrap());
        let state = w.traditions("AAA").unwrap();
        assert_eq!(state.navy.balance_micro, 99_583_334);
        assert_eq!(state.army.balance_micro, 0);
        w.advance_navy(GameDate::new(1451, 1, 1).unwrap());
        let left = w.fleets()[&1].ship_condition(1);
        let right = w.fleets()[&2].ship_condition(2);
        assert_eq!(left.hull, right.hull);
        assert!(left.morale > right.morale && left.morale < 1000);
    }

    #[test]
    fn combat_tradition_is_paid_once_per_country_on_wipe_and_retreat() {
        let mut single = war();
        single.military.armies.get_mut(&1).unwrap().province = 4;
        let defender = single.military.armies.get_mut(&2).unwrap();
        defender.province = 4;
        defender.regiments.truncate(1);
        defender.regiments[0].strength = 100;
        let mut split = single.clone();
        split.split_army("AAA", 1, 3).unwrap();
        for w in [&mut single, &mut split] {
            w.resolve_battles(date(), None);
            assert!(w.battle_report(4).is_some());
            assert!(!w.armies().contains_key(&2));
            for tag in ["AAA", "BBB"] {
                assert!(w.traditions(tag).unwrap().army.balance_micro > 0);
            }
        }
        assert_eq!(split.capture_traditions(), single.capture_traditions());

        let mut w = war();
        for id in [1, 2] {
            w.military.armies.get_mut(&id).unwrap().province = 4;
        }
        for days in 0..120 {
            w.resolve_battles(date().checked_add_days(days).unwrap(), None);
            if w.battle_report(4).is_some() {
                break;
            }
        }
        assert!(w.armies().values().any(|army| army.is_retreating()));
        for tag in ["AAA", "BBB"] {
            assert!(w.traditions(tag).unwrap().army.balance_micro > 0);
        }
    }

    #[test]
    fn peace_and_disengagement_pay_recorded_battle_losses_once() {
        let mut w = war();
        for id in [1, 2] {
            w.military.armies.get_mut(&id).unwrap().province = 4;
        }
        w.resolve_battles(date(), None);
        let battle = w.battle_in_province(4).unwrap();
        let id = battle.id();
        assert!(battle.strength_lost(0) + battle.strength_lost(1) > 0);
        let mut peaceful = w.clone();
        peaceful.make_peace("AAA", "BBB", &[], date()).unwrap();
        assert!(peaceful.battle_in_province(4).is_none());
        for tag in ["AAA", "BBB"] {
            assert_eq!(w.traditions(tag).unwrap().army.balance_micro, 0);
            assert!(peaceful.traditions(tag).unwrap().army.balance_micro > 0);
        }
        w.disengage_observed(id, date(), None);
        w.disengage_observed(id, date(), None);
        assert_eq!(w.capture_traditions(), peaceful.capture_traditions());
    }

    #[test]
    fn siege_cap_and_phase_use_the_leading_attacker_and_current_node_only() {
        let mut economy = EconomyRules::default();
        let key = ModifierKey::ArtilleryLevelsAvailableVsFort;
        economy
            .base_modifiers
            .insert(key, ModifierValue::Flat(Money::from(5)));
        let graph = TradeGraph::new(BTreeMap::from([(
            "bay".into(),
            TradeNode {
                members: [2].into(),
                ..Default::default()
            },
        )]))
        .unwrap();
        let mut w = source(
            war().with_trade_graph(graph).with_economy_rules(economy),
            key,
            ModifierValue::Flat(Money::ONE),
        );
        toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
        assert_eq!(w.artillery_bonus_at_siege_for(2, 12000, Some("AAA")), 6);
        assert_eq!(w.artillery_bonus_at_siege_for(2, 12000, Some("BBB")), 5);
        assert_eq!(w.artillery_bonus_at_siege(2, 12000), 5);
        toggle(&mut w, ScopeTarget::Country("AAA".into()), false);
        w.military.armies.get_mut(&1).unwrap().province = 2;
        w.military.armies.get_mut(&2).unwrap().province = 4;
        w.tick_sieges(date(), None);
        let tiers = |w: &World| {
            [8000, 10000, 12000].map(|strength| w.artillery_bonus_at_siege(2, strength))
        };
        assert_eq!(tiers(&w), [4, 5, 5]);
        toggle(&mut w, ScopeTarget::Country("BBB".into()), true);
        assert_eq!(tiers(&w), [4, 5, 5]);
        assert_eq!(w.artillery_bonus_at_siege_for(2, 12000, Some("BBB")), 5);
        toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
        assert_eq!(tiers(&w), [4, 5, 6]);
        toggle(&mut w, ScopeTarget::Country("AAA".into()), false);
        assert_eq!(tiers(&w), [4, 5, 5]);
        w.change_tradition(
            "AAA",
            Branch::Army,
            100 * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        );
        assert_eq!(w.siege_phase_days(2), 28);
        w.set_node_siege_modifiers(
            "AAA",
            BTreeMap::from([(
                "bay".into(),
                NodeSiegeModifiers {
                    artillery_levels: 1,
                    siege_ability_permille: 150,
                },
            )]),
        );
        assert_eq!(w.siege_phase_days(2), 24);
        assert_eq!(tiers(&w), [4, 5, 6]);
        assert_eq!(w.siege_context(Some("AAA"), 1, 12000).artillery_bonus(), 5);
        w.set_node_siege_modifiers("AAA", BTreeMap::new());
        assert_eq!(w.siege_phase_days(2), 28);
        assert_eq!(tiers(&w), [4, 5, 5]);
    }

    #[test]
    fn siege_tradition_requires_a_fort_and_an_actual_change_of_control() {
        let mut w = war();
        w.military.armies.get_mut(&1).unwrap().province = 4;
        for day in 0..30 {
            w.tick_occupations(date().checked_add_days(day).unwrap());
        }
        assert_eq!(w.province(4).unwrap().controller.as_deref(), Some("AAA"));
        assert_eq!(w.traditions("AAA").unwrap().army.balance_micro, 0);
        w.military.armies.get_mut(&1).unwrap().province = 2;
        w.military.armies.get_mut(&2).unwrap().province = 3;
        w.provinces.get_mut(&2).unwrap().garrison = Some(0);
        w.tick_sieges(date().checked_add_days(30).unwrap(), None);
        assert_eq!(w.province(2).unwrap().controller.as_deref(), Some("AAA"));
        let captured = w.traditions("AAA").unwrap();
        assert!(captured.army.balance_micro > 0);
        w.tick_sieges(date().checked_add_days(31).unwrap(), None);
        assert_eq!(w.traditions("AAA").unwrap(), captured);
        assert_eq!(w.traditions("BBB").unwrap().army.balance_micro, 0);
    }
}
