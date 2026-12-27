// SPDX-License-Identifier: GPL-3.0-only
use super::economy::modifier_values;
use crate::{
    Defines, Error,
    content::{ContentStack, ordered_files},
    encoding::Eu4Tape,
    script,
};
use augustus_core::{CapitalRules, TradeCenter};

pub(super) fn load(stack: &ContentStack, d: &Defines) -> Result<CapitalRules, Error> {
    let mut r = CapitalRules::default();
    for (key, slot) in [
        ("PS_MOVE_CAPITAL", &mut r.base),
        ("PS_MOVE_CAPITAL_EXTRA", &mut r.extra),
        ("PS_MOVE_CAPITAL_DISTANCE", &mut r.distance),
        ("PS_MOVE_CAPITAL_DISTANCE_CAP", &mut r.distance_cap),
        ("PS_MOVE_TRADE_PORT", &mut r.port),
    ] {
        if let Some(v) = d.u32("NCountry", key)? {
            *slot = v
        }
    }
    for file in ordered_files(stack, "common/centers_of_trade", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (name, op, v) in tape.eu4_reader().fields() {
            let name = name.read_str();
            script::equal(&file, op, &name)?;
            let invalid = || Error::invalid(&file.path, format!("invalid center of trade {name}"));
            let obj = v.read_object().map_err(|_| invalid())?;
            let mut center = TradeCenter {
                name: name.to_string(),
                ..Default::default()
            };
            let mut level = None;
            let mut coastal = None;
            for (k, op, v) in obj.fields() {
                let k = k.read_str();
                script::equal(&file, op, &k)?;
                let raw = || v.read_str().map_err(|_| invalid());
                let modifiers = || modifier_values(&file, &v.read_object().map_err(|_| invalid())?);
                match k.as_ref() {
                    "level" => level = Some(raw()?.parse().map_err(|_| invalid())?),
                    "type" => {
                        coastal = Some(match raw()?.as_ref() {
                            "coastal" => true,
                            "inland" => false,
                            _ => return Err(invalid()),
                        })
                    }
                    "cost" => center.cost = raw()?.parse().map_err(|_| invalid())?,
                    "development" => center.development = raw()?.parse().map_err(|_| invalid())?,
                    "province_modifiers" => center.province = modifiers()?,
                    "state_modifiers" => center.state = modifiers()?,
                    "global_modifiers" => center.global = modifiers()?,
                    _ => {}
                }
            }
            r.centers.insert(
                (coastal.ok_or_else(invalid)?, level.ok_or_else(invalid)?),
                center,
            );
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{ModifierKey as K, ModifierValue as V, Money};

    #[test]
    fn trade_center_overlay_and_defines() {
        let base = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        let (_dir, stack) = crate::script::trade_investments::trade_overlay(
            &base,
            &[
                (
                    "common/defines/a5.lua",
                    "NDefines.NCountry.PS_MOVE_TRADE_PORT = 152\nNDefines.NCountry.PS_MOVE_CAPITAL_EXTRA = 35",
                ),
                (
                    "common/centers_of_trade/a5.txt",
                    "wharf = { type = coastal level = 2 development = 14 cost = 170 province_modifiers = { local_development_cost = -0.03 province_trade_power_value = 9 } }",
                ),
            ],
        );
        let r = load(&stack, &Defines::load(&stack).unwrap()).unwrap();
        assert_eq!((r.port, r.extra), (152, 35));
        let row = &r.centers[&(true, 2)];
        assert_eq!((row.cost, row.development), (170, 14));
        assert_eq!(row.province[&K::LocalDevelopmentCost], V::Permille(-30));
        assert_eq!(
            row.province[&K::ProvinceTradePowerValue],
            V::Flat(Money::from(9))
        );
    }
    #[test]
    #[ignore = "requires EU4_GAME_DIR with 1.37.5"]
    fn trade_center_vanilla_1375() {
        use crate::assets::{
            dlc::{RulesPreset, assemble_rules},
            mods::ModCatalog,
        };
        use augustus_core::CapitalAction::{MoveTradePort, UpgradeTradeCenter};
        let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
        let installation = assemble_rules(
            &root,
            &ModCatalog::default(),
            RulesPreset::Base1375Free.selection(),
        )
        .unwrap();
        let opening = installation
            .opening(Some("1444.11.11"), None, None)
            .unwrap();
        let w = opening.state();
        assert!(!w.capital_action_enabled(MoveTradePort));
        assert!(!w.capital_action_enabled(UpgradeTradeCenter));
        assert!(w.trade_center_ids().any(|&id| {
            w.province_trade_power(id)
                .is_some_and(|power| power.flat >= Money::from(5))
        }));
        let stack = installation.stack;
        let rules = load(&stack, &Defines::load(&stack).unwrap()).unwrap();
        assert_eq!(
            (
                rules.base,
                rules.extra,
                rules.distance,
                rules.distance_cap,
                rules.port
            ),
            (200, 20, 10, 300, 200)
        );
        assert_eq!(rules.centers.len(), 6);
        for coastal in [true, false] {
            for (level, flat, dev, cost) in [(1, 5, 0, 0), (2, 10, 10, 200), (3, 25, 25, 1000)] {
                let c = &rules.centers[&(coastal, level)];
                assert_eq!((c.development, c.cost), (dev, cost));
                assert_eq!(
                    c.province[&K::ProvinceTradePowerValue],
                    V::Flat(Money::from(flat))
                );
                if level == 2 {
                    assert_eq!(c.province[&K::LocalDevelopmentCost], V::Permille(-50));
                    assert_eq!(
                        c.province.get(&K::LocalInstitutionSpread).copied(),
                        coastal.then_some(V::Permille(100))
                    );
                }
                if level == 3 {
                    assert_eq!(c.province[&K::LocalInstitutionSpread], V::Permille(300));
                    assert_eq!(c.state[&K::AllowedNumOfBuildings], V::Flat(Money::ONE));
                    assert_eq!(c.state[&K::LocalDevelopmentCost], V::Permille(-100));
                    if coastal {
                        assert_eq!(c.state[&K::LocalSailorsModifier], V::Permille(1000));
                        assert_eq!(c.global[&K::NavyTraditionDecay], V::Permille(-2));
                    } else {
                        assert_eq!(c.state[&K::LocalManpowerModifier], V::Permille(330));
                    }
                }
            }
        }
    }
}
