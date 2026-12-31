// SPDX-License-Identifier: GPL-3.0-only

use super::{BTreeMap, Money, RegimentClass, Serialize, World};
use crate::SpecialShip;

/// 内容规则，随开局规则参与校验。倍率为千分比增量，航速为绝对加数。
#[derive(Clone, Debug, Default, Serialize)]
pub struct UnitEffects {
    pub regiments: BTreeMap<RegimentClass, RegimentEffects>,
    pub ships: BTreeMap<SpecialShip, ShipEffects>,
    pub land_musketeers: bool,
    pub hussars_per_development: Money,
    pub land_mamluks: bool,
    pub capital_qizilbash: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct RegimentEffects {
    pub discipline: i64,
    pub cavalry_shock: i64,
    pub maintenance: i64,
    pub drill_gain: i64,
    pub reinforce_speed: i64,
    pub morale_damage: i64,
    pub fire_received: i64,
    pub morale_received: i64,
    pub shock_received: i64,
    pub fire: i64,
    pub reinforce_cost: i64,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct ShipEffects {
    pub power: i64,
    pub durability: i64,
    pub hull: i64,
    pub cannons: i64,
    pub morale_damage: i64,
    pub trade_power: i64,
    pub transport: bool,
    pub speed: Money,
    pub attrition: i64,
}

impl ShipEffects {
    pub fn factor(rate: i64) -> Money {
        Money::new((1000 + rate).max(0), 3)
    }
}

impl UnitEffects {
    pub fn ship(&self, class: Option<SpecialShip>) -> ShipEffects {
        class
            .and_then(|c| self.ships.get(&c))
            .copied()
            .unwrap_or_default()
    }
}

impl World {
    /// 只取本体增量。革命卫队继续由专用的操练和战斗规则处理。
    pub fn regiment_effects(&self, class: RegimentClass) -> RegimentEffects {
        if !class.is_special_construction() {
            return RegimentEffects::default();
        }
        self.guard_rules()
            .unit_effects
            .regiments
            .get(&class)
            .copied()
            .unwrap_or_default()
    }
    pub fn ship_effects(&self, id: u32) -> ShipEffects {
        self.guard_rules()
            .unit_effects
            .ship(self.special_ship_class(id))
    }
}
