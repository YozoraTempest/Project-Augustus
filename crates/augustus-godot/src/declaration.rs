// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{CasusBelli, GameDate, UnitKind, WarRole, WarSide};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn parse_goal(kind: &str, province: i64) -> Option<CasusBelli> {
    match (kind, province) {
        ("colonial_independence", 0) => Some(CasusBelli::ColonialIndependence),
        ("no_cb", 0) => Some(CasusBelli::NoCb),
        ("coalition", 0) => Some(CasusBelli::Coalition),
        ("insult", 0) => Some(CasusBelli::Insult),
        ("conquest", 1..) => Some(CasusBelli::Conquest {
            province: u32::try_from(province).ok()?,
        }),
        ("reconquest", 1..) => Some(CasusBelli::Reconquest {
            province: u32::try_from(province).ok()?,
        }),
        _ => None,
    }
}

pub(crate) fn error(message: &str, code: &str) -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("ok", false);
    result.set("message", message);
    result.set("code", code);
    result
}

pub(crate) fn preview(
    world: &OpeningWorld,
    player: &str,
    target: &str,
    goal: Option<CasusBelli>,
    allies: &[String],
    date: GameDate,
) -> VarDictionary {
    let state = world.state();
    let plan = match state.quote_declaration(player, target, goal, allies, date) {
        Ok(plan) => plan,
        Err(err) => {
            return error(
                &crate::error_text::player_command(
                    world,
                    player,
                    &crate::error_text::CommandSubject::Country(target.to_owned()),
                    &err,
                ),
                err.error_code(),
            );
        }
    };
    let mut data = VarDictionary::new();
    let mut goals: Array<VarDictionary> = Array::new();
    for candidate in state.available_casus_belli(player, target) {
        let (kind, province) = match candidate {
            CasusBelli::ImperialBan { province } => ("imperial_ban", province),
            CasusBelli::Excommunication => ("excommunication", 0),
            CasusBelli::Crusade => ("crusade", 0),
            CasusBelli::ColonialIndependence => ("colonial_independence", 0),
            CasusBelli::NoCb => ("no_cb", 0),
            CasusBelli::Conquest { province } => ("conquest", province),
            CasusBelli::Reconquest { province } => ("reconquest", province),
            CasusBelli::Coalition => ("coalition", 0),
            CasusBelli::Insult => ("insult", 0),
        };
        let mut row = VarDictionary::new();
        row.set("kind", kind);
        row.set("province", i64::from(province));
        if province != 0 {
            row.set("province_name", world.province_name(province).as_str());
        }
        if candidate == plan.war.casus_belli() {
            data.set("selected", &row);
        }
        goals.push(&row);
    }

    data.set("ok", true);
    data.set("attacker", player);
    data.set("defender", target);
    data.set("attacker_name", world.display_name(player).as_str());
    data.set("defender_name", world.display_name(target).as_str());
    data.set("goals", &goals);
    data.set("stability_delta", i64::from(plan.cost.stability_delta));
    data.set(
        "war_exhaustion_milli",
        i64::from(plan.cost.war_exhaustion_milli),
    );
    data.set("ae_milli", i64::from(plan.cost.aggressive_expansion_milli));
    data.set("breaks_truce", plan.cost.breaks_truce);
    let mut reasons: Array<VarDictionary> = Array::new();
    for (points, key) in plan.stability_costs() {
        let mut reason = VarDictionary::new();
        reason.set("delta", -i64::from(points));
        reason.set("key", key);
        reasons.push(&reason);
    }
    data.set("stability_reasons", &reasons);
    for (index, (key, side)) in [
        ("allies", WarSide::Attacker),
        ("enemies", WarSide::Defender),
    ]
    .into_iter()
    .enumerate()
    {
        let participants = plan.war.participants(side);
        let mut rows: Array<VarDictionary> = Array::new();
        let mut forces = VarDictionary::new();
        for (tag, participant) in participants {
            if participant.role != WarRole::Leader {
                let can_call = side == WarSide::Attacker && participant.role == WarRole::Ally;
                rows.push(&ally(world, tag, true, can_call, true, participant.role));
            }
        }
        if side == WarSide::Attacker {
            for (tag, accepted) in &plan.attacker_allies {
                if !participants.contains_key(tag) {
                    rows.push(&ally(
                        world,
                        tag,
                        *accepted,
                        *accepted,
                        false,
                        WarRole::Ally,
                    ));
                }
            }
        } else {
            for tag in &plan.defender_refusals {
                rows.push(&ally(world, tag, false, false, false, WarRole::Ally));
            }
        }

        let mut infantry = 0;
        let mut cavalry = 0;
        let mut artillery = 0;
        for regiment in state
            .armies()
            .values()
            .filter(|army| participants.contains_key(&army.country))
            .flat_map(|army| &army.regiments)
        {
            match regiment.kind {
                UnitKind::Infantry => infantry += i64::from(regiment.strength),
                UnitKind::Cavalry => cavalry += i64::from(regiment.strength),
                UnitKind::Artillery => artillery += i64::from(regiment.strength),
            }
        }
        forces.set("infantry", infantry);
        forces.set("cavalry", cavalry);
        forces.set("artillery", artillery);
        forces.set("manpower", plan.manpower[index] as i64);
        data.set(key, &rows);
        data.set(format!("{key}_forces").as_str(), &forces);
    }
    data
}

fn ally(
    world: &OpeningWorld,
    tag: &str,
    accepted: bool,
    toggle: bool,
    included: bool,
    role: WarRole,
) -> VarDictionary {
    let mut row = VarDictionary::new();
    row.set("tag", tag);
    row.set("name", world.display_name(tag).as_str());
    row.set("accepted", accepted);
    row.set("toggle", toggle);
    row.set("included", included);
    row.set("subject", role == WarRole::Subject);
    row.set("co_belligerent", role == WarRole::CoBelligerent);
    row
}
