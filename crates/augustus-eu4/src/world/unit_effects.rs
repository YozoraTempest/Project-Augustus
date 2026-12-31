// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Money, SpecialShip as Ship,
    revolution::guard::{RegimentClass as Land, UnitEffects},
};

#[derive(Clone, Copy)]
pub enum Block {
    Land(Land),
    Ship(Ship),
    Province,
    Development,
    Capital,
}

enum Slot<'a> {
    Rate(&'a mut i64),
    Flat(&'a mut Money),
    Flag(&'a mut bool),
}

impl Block {
    pub fn identify(name: &str) -> Option<Self> {
        Some(match name {
            "mamluks_regiment" => Self::Land(Land::Mamluks),
            "qizilbash_regiment" => Self::Land(Land::Qizilbash),
            "in_capital_state" => Self::Capital,
            "streltsy_regiment" => Self::Land(Land::Streltsy),
            "carolean_regiment" => Self::Land(Land::Carolean),
            "cossacks_regiment" => Self::Land(Land::Cossacks),
            "rajput_regiment" => Self::Land(Land::Rajput),
            "janissary_regiment" => Self::Land(Land::Janissary),
            "cawa_regiment" => Self::Land(Land::Cawa),
            "banner_regiment" => Self::Land(Land::Banner),
            "marine_regiment" => Self::Land(Land::Marine),
            "hussars_regiment" => Self::Land(Land::Hussars),
            "development" => Self::Development,
            "land_province" => Self::Province,
            "samurai_regiment" => Self::Land(Land::Samurai),
            "tercio_regiment" => Self::Land(Land::Tercio),
            "musketeer_regiment" => Self::Land(Land::Musketeer),
            "geobukseon_ship" => Self::Ship(Ship::Geobukseon),
            "galleass_ship" => Self::Ship(Ship::Galleass),
            "voc_indiamen_ship" => Self::Ship(Ship::VocIndiamen),
            "galleon_ship" => Self::Ship(Ship::Galleon),
            "caravel_ship" => Self::Ship(Ship::Caravel),
            "man_of_war_ship" => Self::Ship(Ship::ManOfWar),
            _ => return None,
        })
    }

    pub(super) fn reset(self, rules: &mut UnitEffects) {
        match self {
            Self::Land(c) => {
                rules.regiments.remove(&c);
            }
            Self::Ship(c) => {
                rules.ships.remove(&c);
            }
            Self::Province => {
                rules.land_musketeers = false;
                rules.land_streltsy = false;
                rules.land_mamluks = false;
            }
            Self::Capital => rules.capital_qizilbash = false,
            Self::Development => {
                rules.hussars_per_development = Money::ZERO;
                rules.banner_per_development = Money::ZERO;
                rules.cawa_per_development = Money::ZERO;
                rules.carolean_per_development = Money::ZERO;
            }
        }
    }

    fn slot<'a>(self, rules: &'a mut UnitEffects, key: &str) -> Option<Slot<'a>> {
        use Slot::*;
        Some(match self {
            Self::Province if key == "local_has_streltsy" => Flag(&mut rules.land_streltsy),
            Self::Development if key == "local_amount_of_carolean" => {
                Flat(&mut rules.carolean_per_development)
            }
            Self::Province if key == "local_has_musketeers" => Flag(&mut rules.land_musketeers),
            Self::Province if key == "local_has_mamluks" => Flag(&mut rules.land_mamluks),
            Self::Capital if key == "local_has_qizilbash" => Flag(&mut rules.capital_qizilbash),
            Self::Development if key == "local_amount_of_banners" => {
                Flat(&mut rules.banner_per_development)
            }
            Self::Development if key == "local_amount_of_cawa" => {
                Flat(&mut rules.cawa_per_development)
            }
            Self::Development if key == "local_amount_of_hussars" => {
                Flat(&mut rules.hussars_per_development)
            }
            Self::Development | Self::Province | Self::Capital => return None,
            Self::Land(c) => {
                let r = rules.regiments.entry(c).or_default();
                match (c, key) {
                    (Land::Janissary, "assault_fort_ability") => Rate(&mut r.assault_fort_ability),
                    (Land::Marine, "regiment_disembark_speed") => Rate(&mut r.disembark_speed),
                    (Land::Cawa, "land_attrition") => Rate(&mut r.attrition),
                    (Land::Banner, "regiment_manpower_usage") => Rate(&mut r.manpower_usage),
                    (Land::Banner | Land::Qizilbash, "land_maintenance_modifier") => {
                        Rate(&mut r.maintenance)
                    }
                    (
                        Land::Janissary | Land::Streltsy | Land::Qizilbash,
                        "fire_damage_received",
                    ) => Rate(&mut r.fire_received),
                    (Land::Janissary | Land::Mamluks, "drill_gain_modifier") => {
                        Rate(&mut r.drill_gain)
                    }
                    (Land::Hussars, "cavalry_shock") => Rate(&mut r.cavalry_shock),
                    (Land::Cossacks, "shock_damage") => Rate(&mut r.shock),
                    (Land::Rajput, "land_morale") => Rate(&mut r.morale),
                    (Land::Carolean | Land::Rajput, "drill_decay_modifier") => {
                        Rate(&mut r.drill_decay)
                    }
                    (Land::Carolean | Land::Mamluks | Land::Hussars, "morale_damage") => {
                        Rate(&mut r.morale_damage)
                    }
                    (
                        Land::Banner | Land::Cawa | Land::Mamluks | Land::Hussars,
                        "reinforce_speed",
                    ) => Rate(&mut r.reinforce_speed),
                    (Land::Banner | Land::Samurai, "discipline") => Rate(&mut r.discipline),
                    (Land::Samurai, "morale_damage_received") => Rate(&mut r.morale_received),
                    (Land::Janissary | Land::Rajput | Land::Samurai, "reinforce_cost_modifier") => {
                        Rate(&mut r.reinforce_cost)
                    }
                    (
                        Land::Janissary | Land::Cawa | Land::Marine | Land::Tercio,
                        "shock_damage_received",
                    ) => Rate(&mut r.shock_received),
                    (Land::Streltsy | Land::Musketeer, "fire_damage") => Rate(&mut r.fire),
                    _ => return None,
                }
            }
            Self::Ship(c) => {
                let s = rules.ships.entry(c).or_default();
                match (c, key) {
                    (Ship::Geobukseon, "ship_durability") => Rate(&mut s.durability),
                    (Ship::Geobukseon | Ship::Galleass, "galley_power")
                    | (Ship::Galleon, "heavy_ship_power") => Rate(&mut s.power),
                    (Ship::ManOfWar, "naval_morale_damage") => Rate(&mut s.morale_damage),
                    (Ship::Galleon, "hull_size_modifier") => Rate(&mut s.hull),
                    (Ship::Caravel, "movement_speed_in_fleet_modifier") => Flat(&mut s.speed),
                    (Ship::Caravel, "naval_attrition") => Rate(&mut s.attrition),
                    (Ship::VocIndiamen | Ship::Caravel, "ship_trade_power_modifier") => {
                        Rate(&mut s.trade_power)
                    }
                    (Ship::VocIndiamen, "number_of_cannons_modifier") => Rate(&mut s.cannons),
                    (Ship::VocIndiamen, "can_transport_units") => Flag(&mut s.transport),
                    _ => return None,
                }
            }
        })
    }

    pub(super) fn assign(
        self,
        rules: &mut UnitEffects,
        key: &str,
        raw: Option<&str>,
    ) -> Option<bool> {
        let Some(slot) = self.slot(rules, key) else {
            return Some(false);
        };
        let raw = raw?;
        match slot {
            Slot::Flag(f) => {
                *f = match raw {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                }
            }
            Slot::Rate(r) => {
                *r = i64::from(
                    i32::try_from(
                        raw.parse::<Money>()
                            .ok()?
                            .checked_mul(Money::from(1000))?
                            .trunc(),
                    )
                    .ok()?,
                )
            }
            Slot::Flat(f) => {
                let value = raw.parse::<Money>().ok()?;
                i32::try_from(value.trunc()).ok()?;
                *f = value;
            }
        }
        Some(true)
    }
}

/// 只表示已接入单体结算的声明，招募仍需内容包、配额与地方许可。
pub fn supports_unit_effect(block: &str, key: &str) -> bool {
    Block::identify(block).is_some_and(|b| b.slot(&mut UnitEffects::default(), key).is_some())
}

/// 早期兵种并非统一前缀。人员与士气无专属倍率时沿用兵种本身的定义。
pub(super) fn install_enlistment(
    world: &mut augustus_core::World,
    defines: &crate::Defines,
) -> Result<(), crate::Error> {
    use augustus_core::revolution::guard::ConstructionTerms;
    let military = |k: &str| defines.money("NMilitary", k);
    for (class, stem, packs) in [
        (
            Land::Streltsy,
            "STRELTSY",
            &["Third Rome", "Domination"][..],
        ),
        (
            Land::Marine,
            "MARINES",
            &["Golden Century", "Rule Britannia"][..],
        ),
        (Land::Carolean, "CAROLEAN", &["Lions of the North"][..]),
        (Land::Cossacks, "COSSACKS", &["The Cossacks"][..]),
        (Land::Rajput, "RAJPUT", &["Dharma"][..]),
    ] {
        if !packs
            .iter()
            .any(|&id| world.script_catalog().enabled_dlcs.contains(id))
        {
            continue;
        }
        let read = |key: &str| military(&format!("{stem}_{key}"));
        if read("USES_CONSTRUCTION")? != Some(Money::ONE) {
            continue;
        }
        let price = if class == Land::Marine {
            Some(Money::ONE)
        } else if class == Land::Cossacks {
            military("COSSACK_BASE_COST_MODIFIER")?
        } else {
            read("BASE_COST_MODIFIER")?
        };
        let strength = if class == Land::Streltsy {
            military("STRELSKY_STARTING_STRENGTH")?
        } else {
            read("STARTING_STRENGTH")?
        };
        let personnel = if class == Land::Streltsy {
            read("MANPOWER_COST_MODIFIER")?
        } else {
            Some(Money::ONE)
        };
        let estate = matches!(class, Land::Cossacks | Land::Rajput);
        let morale = if estate || class == Land::Marine {
            Some(Money::ONE)
        } else {
            read("STARTING_MORALE")?
        };
        let (Some(cost), Some(personnel), Some(strength), Some(morale)) =
            (price, personnel, strength, morale)
        else {
            continue;
        };
        if cost < Money::ZERO
            || personnel < Money::ZERO
            || !(Money::new(1, 3)..=Money::ONE).contains(&strength)
            || !(Money::ZERO..=Money::ONE).contains(&morale)
        {
            continue;
        }
        let rules = world.guard_rules_mut();
        if estate {
            let Some(cap) = read("MAXIMUM_RATIO")? else {
                continue;
            };
            if cap < Money::ZERO
                || military("SPECIAL_REGIMENT_ESTATE_LOYALTY_COST")? != Some(Money::ZERO)
            {
                continue;
            }
            rules.unit_effects.max_fraction.insert(class, cap);
        }
        if class == Land::Carolean {
            rules
                .unit_effects
                .reform_permits
                .insert(class, "allow_carolean".into());
        }
        rules.special_construction.insert(
            class.id().into(),
            ConstructionTerms {
                cost,
                personnel,
                strength,
                morale,
            },
        );
    }
    Ok(())
}

pub(super) fn install_levies(
    world: &mut augustus_core::World,
    defines: &crate::Defines,
) -> Result<(), crate::Error> {
    use augustus_core::revolution::guard::{ConstructionTerms, LevyCost};
    for (class, stem, packs, flag) in [
        (Land::Cawa, "CAWA", &["Origins"][..], "allow_cawa"),
        (
            Land::Janissary,
            "JANISSARIES",
            &["Cradle of Civilization", "Domination"][..],
            "has_janissaries",
        ),
        (
            Land::Banner,
            "BANNER",
            &["Mandate of Heaven"][..],
            "allow_banners",
        ),
    ] {
        if !packs
            .iter()
            .any(|&id| world.script_catalog().enabled_dlcs.contains(id))
        {
            continue;
        }
        let read = |k: &str| defines.money("NMilitary", &format!("{stem}_{k}"));
        if read("USES_CONSTRUCTION")? != Some(Money::ZERO) {
            continue;
        }
        let Some(strength) =
            read("STARTING_STRENGTH")?.filter(|v| (Money::new(1, 3)..=Money::ONE).contains(v))
        else {
            continue;
        };
        let (payment, morale) = if class == Land::Banner {
            let Some(amount) = defines
                .money("NCountry", "CORRUPTION_FROM_BANNERS")?
                .filter(|v| (Money::ZERO..=Money::from(100)).contains(v))
            else {
                continue;
            };
            let Some(age) = read("AGE_MULTIPLIER")? else {
                continue;
            };
            world.guard_rules_mut().unit_effects.banner_per_age = age;
            (
                LevyCost::CorruptionMicro(
                    i64::try_from((amount * Money::from(1_000_000)).trunc()).unwrap(),
                ),
                Money::ONE,
            )
        } else {
            let Some(points) = defines.u32("NMilitary", &format!("CREATE_{stem}_MIL_COST"))? else {
                continue;
            };
            let Some(morale) =
                read("STARTING_MORALE")?.filter(|v| (Money::ZERO..=Money::ONE).contains(v))
            else {
                continue;
            };
            (LevyCost::Military(points), morale)
        };
        let rules = world.guard_rules_mut();
        rules.unit_effects.reform_permits.insert(class, flag.into());
        rules.unit_effects.levies.insert(class, payment);
        rules.special_construction.insert(
            class.id().into(),
            ConstructionTerms {
                cost: Money::ZERO,
                personnel: Money::ZERO,
                strength,
                morale,
            },
        );
    }
    Ok(())
}

impl Block {
    /// The offline reader uses the same typed slot and precision as installation.
    pub fn effect_value(
        self,
        rules: &UnitEffects,
        key: &str,
    ) -> Option<augustus_core::ModifierValue> {
        use augustus_core::ModifierValue;
        let mut values = rules.clone();
        Some(match self.slot(&mut values, key)? {
            Slot::Rate(v) => ModifierValue::Permille(*v),
            Slot::Flat(v) => ModifierValue::Flat(*v),
            Slot::Flag(v) => ModifierValue::Flat(Money::from(u32::from(*v))),
        })
    }

    pub fn declared_effect(self, key: &str, raw: &str) -> Option<augustus_core::ModifierValue> {
        let mut rules = UnitEffects::default();
        self.assign(&mut rules, key, Some(raw))?;
        self.effect_value(&rules, key)
    }
}
