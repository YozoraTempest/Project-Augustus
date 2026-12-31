// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Money, SpecialShip as Ship,
    revolution::guard::{RegimentClass as Land, UnitEffects},
};

#[derive(Clone, Copy)]
pub(super) enum Block {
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
    pub(super) fn identify(name: &str) -> Option<Self> {
        Some(match name {
            "mamluks_regiment" => Self::Land(Land::Mamluks),
            "qizilbash_regiment" => Self::Land(Land::Qizilbash),
            "in_capital_state" => Self::Capital,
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
                rules.land_mamluks = false;
            }
            Self::Capital => rules.capital_qizilbash = false,
            Self::Development => rules.hussars_per_development = Money::ZERO,
        }
    }

    fn slot<'a>(self, rules: &'a mut UnitEffects, key: &str) -> Option<Slot<'a>> {
        use Slot::*;
        Some(match self {
            Self::Province if key == "local_has_musketeers" => Flag(&mut rules.land_musketeers),
            Self::Province if key == "local_has_mamluks" => Flag(&mut rules.land_mamluks),
            Self::Capital if key == "local_has_qizilbash" => Flag(&mut rules.capital_qizilbash),
            Self::Development if key == "local_amount_of_hussars" => {
                Flat(&mut rules.hussars_per_development)
            }
            Self::Development | Self::Province | Self::Capital => return None,
            Self::Land(c) => {
                let r = rules.regiments.entry(c).or_default();
                match (c, key) {
                    (Land::Qizilbash, "land_maintenance_modifier") => Rate(&mut r.maintenance),
                    (Land::Qizilbash, "fire_damage_received") => Rate(&mut r.fire_received),
                    (Land::Mamluks, "drill_gain_modifier") => Rate(&mut r.drill_gain),
                    (Land::Hussars, "cavalry_shock") => Rate(&mut r.cavalry_shock),
                    (Land::Mamluks | Land::Hussars, "morale_damage") => Rate(&mut r.morale_damage),
                    (Land::Mamluks | Land::Hussars, "reinforce_speed") => {
                        Rate(&mut r.reinforce_speed)
                    }
                    (Land::Samurai, "discipline") => Rate(&mut r.discipline),
                    (Land::Samurai, "morale_damage_received") => Rate(&mut r.morale_received),
                    (Land::Samurai, "reinforce_cost_modifier") => Rate(&mut r.reinforce_cost),
                    (Land::Tercio, "shock_damage_received") => Rate(&mut r.shock_received),
                    (Land::Musketeer, "fire_damage") => Rate(&mut r.fire),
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
