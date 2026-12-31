// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ModifierKey, ModifierValue, Money};

// 仅扩展政策入口，避免为未接入同一结算路径的脚本领域宣告能力。
pub(super) fn modifier(key: &str) -> Option<ModifierKey> {
    use ModifierKey::*;
    Some(match key {
        "leader_land_fire" => LeaderLandFire,
        "leader_land_shock" => LeaderLandShock,
        "leader_land_manuever" => LeaderLandManeuver,
        "leader_siege" => LeaderSiege,
        "leader_naval_fire" => LeaderNavalFire,
        "leader_naval_shock" => LeaderNavalShock,
        "leader_naval_manuever" => LeaderNavalManeuver,
        "heavy_ship_power" => HeavyShipPower,
        "galley_power" => GalleyPower,
        "morale_damage_received" => MoraleDamageReceived,
        _ => return None,
    })
}

pub(super) fn parse_value(
    target: ModifierKey,
    key: &str,
    raw: &str,
) -> Option<(ModifierKey, ModifierValue)> {
    use ModifierKey::*;
    match target {
        LeaderLandFire | LeaderLandShock | LeaderLandManeuver | LeaderSiege | LeaderNavalFire
        | LeaderNavalShock | LeaderNavalManeuver => {
            let amount = raw.parse::<Money>().ok()?;
            (amount == amount.trunc()).then_some((target, ModifierValue::Flat(amount)))
        }
        _ => super::modifier_value(target, key, raw),
    }
}
