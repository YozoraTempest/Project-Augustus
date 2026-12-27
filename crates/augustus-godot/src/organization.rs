// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::ArmyOrganizationError;
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn disband_info(world: &OpeningWorld, id: u32, player: &str) -> VarDictionary {
    let mut info = VarDictionary::new();
    match world.state().quote_disband_army(player, id) {
        Ok(quote) => {
            let army = &world.state().army_rows()[&id];
            info.set("error", "");
            info.set("id", i64::from(id));
            info.set("name", crate::military::army_name(world, army).as_str());
            info.set("province_name", world.province_name(army.province).as_str());
            info.set("regiment_count", quote.regiment_count as i64);
            info.set("strength", quote.strength as i64);
            crate::info::money(
                &mut info,
                "monthly_maintenance",
                Some(quote.monthly_maintenance),
            );
            info.set("manpower_returned", quote.manpower_returned as i64);
        }
        Err(error) => info.set("error", error_message(world, id, &error).as_str()),
    }
    info
}

pub(crate) fn info(world: &OpeningWorld, id: u32, player: Option<&str>) -> VarDictionary {
    let mut info = VarDictionary::new();
    let state = world.state();
    let Some(army) = state.army_rows().get(&id).filter(|army| {
        player == Some(army.country.as_str())
            && army.movement.is_none()
            && army.battle_id().is_none()
    }) else {
        return info;
    };
    info.set("id", i64::from(id));
    info.set("regiment_count", army.regiments.len() as i64);
    let mut candidates: Array<VarDictionary> = Array::new();
    for candidate in state.army_rows().values().filter(|candidate| {
        candidate.id() != id
            && !state.is_mercenary_army(id)
            && !state.is_mercenary_army(candidate.id())
            && candidate.country == army.country
            && candidate.province == army.province
            && candidate.movement.is_none()
            && candidate.battle_id().is_none()
    }) {
        let mut details = VarDictionary::new();
        details.set("id", i64::from(candidate.id()));
        details.set(
            "name",
            crate::military::army_name(world, candidate).as_str(),
        );
        details.set("regiment_count", candidate.regiments.len() as i64);
        details.set("strength", candidate.strength() as i64);
        details.set(
            "composition",
            &crate::military::composition(world, candidate),
        );
        candidates.push(&details);
    }
    info.set("candidates", &candidates);
    let quote = state.quote_split_army(&army.country, id, 1);
    let reason = quote
        .as_ref()
        .err()
        .map_or_else(String::new, |error| error_message(world, id, error));
    info.set("can_split", quote.is_ok());
    info.set("split_reason", reason.as_str());
    info
}

pub(crate) fn error_message(
    world: &OpeningWorld,
    id: u32,
    error: &ArmyOrganizationError,
) -> String {
    let key = match error {
        ArmyOrganizationError::UnknownCountry => "FE_NO_COUNTRY_SELECTED",
        ArmyOrganizationError::UnknownArmy => "ARMY_NONE",
        ArmyOrganizationError::InBattle => "UNIT_IN_BATTLE",
        ArmyOrganizationError::Mercenary => "CANT_SPLIT_MERCENARY_COMPANY",
        ArmyOrganizationError::DifferentProvince => "NO_REORGANISE_UNITS_DIFFERENT_LOCATION",
        ArmyOrganizationError::NothingToMerge => "NO_REORGANISE_SINGLE_UNIT",
        ArmyOrganizationError::ArmyMoving => {
            if let Some(army) = world.state().army_rows().get(&id) {
                if army.is_retreating() {
                    "UNIT_MOVEMENT_RETREATING"
                } else if let Some(movement) = &army.movement {
                    if let Some(source) = world.loaded_text("UNIT_RELOCATION") {
                        return source
                            .replace("$PROVINCE$", &world.province_name(movement.destination()))
                            .replace("$DATE$", &movement.arrives_on().to_string());
                    }
                    "UNIT_MOVEMENT_LABEL"
                } else {
                    "UNIT_MOVEMENT_LABEL"
                }
            } else {
                "ARMY_NONE"
            }
        }
        ArmyOrganizationError::NotPlayerArmy
        | ArmyOrganizationError::DuplicateArmy
        | ArmyOrganizationError::InvalidRegimentCount
        | ArmyOrganizationError::InvalidRegimentIndices
        | ArmyOrganizationError::ArmyLimit => {
            return crate::error_text::project(error.error_code(), &[]);
        }
    };
    world.loaded_text(key).map_or_else(
        || crate::error_text::project(error.error_code(), &[]),
        str::to_owned,
    )
}

pub(crate) fn split_result(result: Result<u32, String>) -> VarDictionary {
    let mut info = VarDictionary::new();
    let (id, error) = match result {
        Ok(id) => (id, String::new()),
        Err(error) => (0, error),
    };
    info.set("army_id", i64::from(id));
    info.set("error", error.as_str());
    info
}
