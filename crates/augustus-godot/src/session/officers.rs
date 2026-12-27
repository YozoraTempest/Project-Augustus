// SPDX-License-Identifier: GPL-3.0-only

use super::AugustusSession;
use crate::military::{army_name, general_name, leader_stats};
use augustus_core::LeaderKind;
use godot::builtin::{Array, VarDictionary, vdict};
use std::collections::BTreeMap;

const KINDS: [(&str, LeaderKind); 4] = [
    ("general", LeaderKind::General),
    ("conquistador", LeaderKind::Conquistador),
    ("admiral", LeaderKind::Admiral),
    ("explorer", LeaderKind::Explorer),
];

/// 从当前席位的已提交世界读取将领、部队和命令报价；未开局或观战时返回空字典。
pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let (Some(world), Some(sim), Some(tag)) = (
        &session.world,
        &session.simulation,
        session.player_country.as_deref(),
    ) else {
        return VarDictionary::new();
    };
    let state = world.state();
    let Some(country) = state.country(tag) else {
        return VarDictionary::new();
    };
    let mut actions = VarDictionary::new();
    for (key, kind) in KINDS {
        let quote = state.quote_recruit_officer(tag, kind);
        let mut action = vdict! { "enabled" => quote.is_ok() };
        match quote {
            Ok(cost) => action.set("cost", cost),
            Err(error) => {
                action.set("reason", error.error_code());
                if matches!(error, augustus_core::LeaderError::Politics(_)) {
                    let message = super::player_command(
                        world,
                        tag,
                        &super::CommandSubject::None,
                        &error.into(),
                    );
                    action.set("message", message.as_str());
                }
            }
        }
        actions.set(key, &action);
    }
    for (role, person) in [("ruler", &country.monarch), ("heir", &country.heir)] {
        let quote = state.quote_court_general(tag, role == "heir", sim.clock().date());
        actions.set(
            role,
            &vdict! {
                "enabled" => quote.is_ok(),
                "name" => person.as_ref().map_or("", |person| person.name.as_str()),
            },
        );
    }

    let mut assignments = BTreeMap::new();
    let fleets = state
        .fleets()
        .iter()
        .filter(|(_, fleet)| fleet.country == tag);
    for (slot, (&id, fleet)) in fleets.clone().enumerate() {
        if let Some(leader) = fleet.admiral {
            assignments.insert(
                leader,
                vdict! {
                    "fleet_id" => id, "slot" => slot as i64,
                    "location" => world.province_name(fleet.province),
                    "can_detach" => state.quote_admiral_assignment(tag, id, None).is_ok(),
                },
            );
        }
    }
    let embarked = fleets.flat_map(|(&id, fleet)| {
        state
            .embarked_armies(id)
            .map(move |army| (army, fleet.province))
    });
    let land = state.army_rows().values().map(|army| (army, army.province));
    for (army, province) in land.chain(embarked) {
        if army.country == tag
            && let Some(leader) = army.general_id()
        {
            assignments.insert(
                leader,
                vdict! {
                    "army_id" => army.id(), "name" => army_name(world, army),
                    "location" => world.province_name(province),
                    "can_detach" => state.quote_general_assignment(tag, army.id(), None).is_ok(),
                },
            );
        }
    }
    let mut leaders = Array::<VarDictionary>::new();
    for (&id, leader) in state.generals().iter().filter(|(_, l)| l.country == tag) {
        let mut row = leader_stats(leader);
        row.set("id", id);
        row.set("name", general_name(world, id, leader).as_str());
        row.set(
            "kind",
            KINDS
                .iter()
                .find(|(_, kind)| *kind == leader.kind())
                .unwrap()
                .0,
        );
        row.set("naval", leader.is_naval());
        row.set("role", leader.court_role().unwrap_or_default());
        row.set("can_dismiss", state.quote_dismiss_officer(tag, id).is_ok());
        if let Some(unit) = assignments.remove(&id) {
            row.set("unit", &unit);
        }
        if let Some(history) = &leader.history {
            if let Some(since) = history.since {
                row.set("since", since.to_string().as_str());
            }
            if let Some(personality) = &history.personality {
                row.set("personality", personality.as_str());
            }
        }
        leaders.push(&row);
    }
    let [army, navy] = state.officer_counts(tag);
    vdict! {
        "country" => tag, "leaders" => &leaders, "actions" => &actions,
        "army" => army, "army_free" => state.free_officer_pool(tag, false),
        "navy" => navy, "navy_free" => state.free_officer_pool(tag, true),
    }
}
