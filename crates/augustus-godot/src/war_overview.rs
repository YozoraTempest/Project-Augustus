// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::{CasusBelli, UnitKind, War, WarRole, WarSide};
use augustus_eu4::world::OpeningWorld;
use godot::{builtin::vdict, prelude::*};

pub(crate) fn player_wars(world: &OpeningWorld, player: &str) -> Array<VarDictionary> {
    let state = world.state();
    let mut rows = Array::new();
    for war in state.wars_of(player) {
        if let (Some(side), Some(score)) = (war.side_of(player), state.war_score(player, war.id()))
        {
            rows.push(&summary(world, war, side, score.total_milli));
        }
    }
    rows
}

pub(crate) fn overview(world: &OpeningWorld, player: &str, id: u32) -> VarDictionary {
    let state = world.state();
    let Some(war) = state.war(id) else {
        return VarDictionary::new();
    };
    let (Some(side), Some(score)) = (war.side_of(player), state.war_score(player, id)) else {
        return VarDictionary::new();
    };
    let target = war.leader(side.opposite());
    let mut data = summary(world, war, side, score.total_milli);
    let (cb_kind, cb_key, goal_key, _, goal_province) = war_labels(world, war);
    data.set("cb_kind", cb_kind);
    data.set("cb_name", world.loaded_text(cb_key).unwrap_or(""));
    data.set("goal_name", world.loaded_text(goal_key).unwrap_or(""));
    if let Some(province) = goal_province {
        data.set("goal_province", i64::from(province));
        data.set("goal_province_name", world.province_name(province).as_str());
    }
    let started_on = war.started_on();
    data.set("started_on", started_on.to_string().as_str());
    data.set("player_attacking", side == WarSide::Attacker);
    data.set("attacker", war.attacker());
    data.set("defender", war.defender());
    data.set("peace_target", target);
    data.set("occupation_milli", score.occupation_milli);
    data.set("battle_milli", score.battle_milli);

    let mut armies = BTreeMap::<&str, [i64; 3]>::new();
    for army in state.army_rows().values() {
        if war.side_of(&army.country).is_some() {
            let strength = armies.entry(&army.country).or_default();
            for regiment in &army.regiments {
                let index = match regiment.kind {
                    UnitKind::Infantry => 0,
                    UnitKind::Cavalry => 1,
                    UnitKind::Artillery => 2,
                };
                strength[index] += i64::from(regiment.strength);
            }
        }
    }
    let mut battles: Array<VarDictionary> = Array::new();
    let mut known_losses = [0_u64; 2];
    for battle in score.battles {
        let won = battle.milli > 0;
        known_losses[usize::from(won)] += battle.losses;
        battles.push(&vdict! {
            "province" => i64::from(battle.province),
            "name" => world.province_name(battle.province).as_str(),
            "on" => battle.on.to_string().as_str(),
            "kind" => "land",
            "loser" => battle.loser.as_str(),
            "losses" => battle.losses as i64,
            "won" => won,
            "score_milli" => battle.milli,
        });
    }
    data.set("battles", &battles);

    let mut peace_targets: Array<VarDictionary> = Array::new();
    for (war_side, rows_key) in [
        (WarSide::Attacker, "attackers"),
        (WarSide::Defender, "defenders"),
    ] {
        let ours = war_side == side;
        let participants = war.participants(war_side);
        let leader = war.leader(war_side);
        let tags = std::iter::once(leader).chain(
            participants
                .keys()
                .map(String::as_str)
                .filter(|&tag| tag != leader),
        );
        let mut rows: Array<VarDictionary> = Array::new();
        let mut total = [0; 3];
        for tag in tags {
            let name = world.display_name(tag);
            let participant = &participants[tag];
            let joined_on = participant.joined_on.to_string();
            let [infantry, cavalry, artillery] = armies.get(tag).copied().unwrap_or_default();
            total[0] += infantry;
            total[1] += cavalry;
            total[2] += artillery;
            let mut row = vdict! {
                "tag" => tag,
                "name" => name.as_str(),
                "role" => role_name(participant.role),
                "joined_on" => joined_on.as_str(),
                "infantry" => infantry,
                "cavalry" => cavalry,
                "artillery" => artillery,
                "can_negotiate" => false,
            };
            if let Some(country) = state.country(tag) {
                row.set("stability", i64::from(country.stability));
                row.set(
                    "exhaustion",
                    f64::from(country.war_exhaustion_milli) / 1000.0,
                );
            }
            if !ours {
                let availability = state.check_peace_negotiation_in_war(id, player, tag);
                let can_negotiate = availability.is_ok();
                let error = availability.err().map_or_else(String::new, |error| {
                    crate::error_text::player_treaty(world, tag, &error)
                });
                row.set("can_negotiate", can_negotiate);
                row.set("peace_error", error.as_str());
                peace_targets.push(&vdict! {
                    "tag" => tag,
                    "name" => name.as_str(),
                    "can_negotiate" => can_negotiate,
                    "peace_error" => error.as_str(),
                });
                if tag == target {
                    data.set("can_negotiate", can_negotiate);
                    data.set("peace_error", error.as_str());
                }
            }
            rows.push(&row);
        }
        data.set(rows_key, &rows);
        data.set(
            if ours { "our_forces" } else { "enemy_forces" },
            &vdict! {
                "infantry" => total[0],
                "cavalry" => total[1],
                "artillery" => total[2],
                "known_battle_losses" => known_losses[usize::from(!ours)] as i64,
            },
        );
    }
    data.set("peace_targets", &peace_targets);
    data
}

fn summary(world: &OpeningWorld, war: &War, side: WarSide, score_milli: i64) -> VarDictionary {
    let target = war.leader(side.opposite());
    vdict! {
        "id" => i64::from(war.id()),
        "target" => target,
        "target_name" => world.display_name(target).as_str(),
        "title" => war_title(world, war).as_str(),
        "score_milli" => score_milli,
    }
}

fn war_title(world: &OpeningWorld, war: &War) -> String {
    let (_, _, _, name_key, province) = war_labels(world, war);
    let adjective = |tag| {
        world
            .loaded_text(&format!("{tag}_ADJ"))
            .map_or_else(|| world.display_name(tag), str::to_owned)
    };
    let attacker = adjective(war.attacker());
    let defender = adjective(war.defender());
    let template = world
        .loaded_text(name_key)
        .or_else(|| world.loaded_text("NORMAL_WAR_NAME"))
        .unwrap_or("$FIRST$–$SECOND$");
    template
        .replace("$ORDER$", "")
        .replace("$FIRST$", &attacker)
        .replace("$SECOND$", &defender)
        .replace(
            "$PROVINCE$",
            &province
                .map(|id| world.province_name(id))
                .unwrap_or_default(),
        )
}

fn war_labels<'a>(
    world: &'a OpeningWorld,
    war: &War,
) -> (&'static str, &'static str, &'a str, &'a str, Option<u32>) {
    match war.casus_belli() {
        CasusBelli::ImperialBan { province } => (
            "imperial_ban",
            "cb_imperial_ban",
            "take_province_ban",
            "BAN_WAR_NAME",
            Some(province),
        ),
        CasusBelli::Excommunication => (
            "excommunication",
            "cb_excommunication",
            "take_province_excommunication",
            "EXCOM_WAR_NAME",
            None,
        ),
        CasusBelli::Crusade => (
            "crusade",
            "cb_crusade",
            "superiority_crusade",
            "CRUSADE_WAR_NAME",
            None,
        ),
        CasusBelli::TakeMandate { .. } => {
            let state = world.state();
            let rules = state.script_catalog().celestial_rules.mandate_war.as_ref();
            (
                "take_mandate",
                "cb_take_mandate",
                rules.map_or("", |r| r.war_goal.as_str()),
                rules
                    .and_then(|r| r.war_name.as_deref())
                    .unwrap_or("NORMAL_WAR_NAME"),
                state
                    .country(war.defender())
                    .and_then(|country| country.capital),
            )
        }
        CasusBelli::ColonialIndependence => (
            "colonial_independence",
            "cb_colonial_independence_war",
            "defend_capital_independence",
            "INDEPENDENCE_WAR_NAME",
            None,
        ),
        CasusBelli::NoCb => (
            "no_cb",
            "STABHIT_FROM_NO_CB",
            "nowargoal",
            "AGRESSION_WAR_NAME",
            None,
        ),
        CasusBelli::Conquest { province } => (
            "conquest",
            "cb_conquest",
            "take_claim",
            "CLAIM_WAR_NAME",
            Some(province),
        ),
        CasusBelli::Reconquest { province } => (
            "reconquest",
            "cb_core",
            "take_core",
            "CORE_WAR_NAME",
            Some(province),
        ),
        CasusBelli::Revolution(cb) => (cb.id(), cb.id(), cb.id(), "NORMAL_WAR_NAME", None),
        CasusBelli::Covert(goal) => (
            goal.reason(),
            goal.reason(),
            goal.war_goal(),
            "NORMAL_WAR_NAME",
            None,
        ),
        CasusBelli::ClaimThrone => (
            "cb_claim_throne",
            "cb_claim_throne",
            "take_capital_throne",
            "NORMAL_WAR_NAME",
            None,
        ),
        CasusBelli::RestoreUnion => (
            "cb_restore_personal_union",
            "cb_restore_personal_union",
            "take_capital_personal_union",
            "NORMAL_WAR_NAME",
            None,
        ),
        CasusBelli::Succession => (
            "succession",
            "SUCCESSION_WAR",
            "take_capital_personal_union",
            "SUCCESSION_WAR_NAME",
            None,
        ),
        CasusBelli::ForcedBreakAlliance => (
            "cb_forced_break_alliance",
            "cb_forced_break_alliance",
            "superiority_insult",
            "INSULT_WAR_NAME",
            None,
        ),
        CasusBelli::HumiliateRival => (
            "cb_humiliate_rotw",
            "cb_humiliate_rotw",
            "humiliate_rotw",
            "HUMILIATE_ROTW_WAR_NAME",
            None,
        ),
        CasusBelli::TradeWar => (
            "cb_trade_war",
            "cb_trade_war",
            "superiority_trade_mutual",
            "TRADE_WAR_NAME",
            None,
        ),
        CasusBelli::Insult => (
            "insult",
            "cb_insult",
            "superiority_insult_mutual",
            "INSULT_WAR_NAME",
            None,
        ),
        CasusBelli::Coalition => (
            "coalition",
            "cb_super_badboy",
            "superiority_punitive",
            "PUNITIVE_WAR_NAME",
            None,
        ),
    }
}

fn role_name(role: WarRole) -> &'static str {
    match role {
        WarRole::Leader => "leader",
        WarRole::CoBelligerent => "co_belligerent",
        WarRole::Ally => "ally",
        WarRole::Subject => "subject",
    }
}
