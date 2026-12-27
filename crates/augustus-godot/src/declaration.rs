// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{CasusBelli, DeclarationCost, GameDate, UnitKind, WarRole, WarSide};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn parse_goal(kind: &str, province: i64) -> Option<CasusBelli> {
    use augustus_core::espionage::CovertWarGoal as Goal;
    match (kind, province) {
        ("cb_claim_throne", 0) => Some(CasusBelli::ClaimThrone),
        ("cb_restore_personal_union", 0) => Some(CasusBelli::RestoreUnion),
        ("cb_forced_break_alliance", 0) => Some(CasusBelli::ForcedBreakAlliance),
        ("cb_spread_the_revolution", 0) => Some(CasusBelli::Revolution(
            augustus_core::revolution::war::RevolutionCb::Spread,
        )),
        ("cb_crush_the_revolution", 0) => Some(CasusBelli::Revolution(
            augustus_core::revolution::war::RevolutionCb::Crush,
        )),
        ("cb_spy_discovered", 0) => Some(CasusBelli::Covert(Goal::SpyDiscovered)),
        ("cb_trade_conflict", 0) => Some(CasusBelli::Covert(Goal::BlockadePorts)),
        ("cb_support_rebels", 1..) => Some(CasusBelli::Covert(Goal::EnforceRebelDemands {
            faction: u32::try_from(province).ok()?,
        })),
        ("cb_ottoman_subjugation_war", 0) => Some(CasusBelli::Covert(Goal::EstablishEyalet)),
        ("cb_force_tributary_mission", 0) => Some(CasusBelli::Covert(Goal::ForceTributary)),
        ("cb_spread_the_true_faith", 0) => Some(CasusBelli::Covert(Goal::SpreadFaith)),
        ("colonial_independence", 0) => Some(CasusBelli::ColonialIndependence),
        ("no_cb", 0) => Some(CasusBelli::NoCb),
        ("coalition", 0) => Some(CasusBelli::Coalition),
        ("cb_humiliate_rotw", 0) => Some(CasusBelli::HumiliateRival),
        ("cb_trade_war", 0) => Some(CasusBelli::TradeWar),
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
    mandate: Option<u64>,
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
    let mut data = header(
        world,
        player,
        target,
        plan.war.casus_belli(),
        mandate,
        plan.cost,
    );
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
            .army_rows()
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

fn header(
    world: &OpeningWorld,
    player: &str,
    target: &str,
    selected: CasusBelli,
    mandate: Option<u64>,
    cost: DeclarationCost,
) -> VarDictionary {
    let state = world.state();
    let mut data = VarDictionary::new();
    let mut goals: Array<VarDictionary> = Array::new();
    for candidate in state.available_casus_belli(player, target) {
        let (kind, province) = match candidate {
            CasusBelli::ImperialBan { province } => ("imperial_ban", province),
            CasusBelli::Excommunication => ("excommunication", 0),
            CasusBelli::Crusade => ("crusade", 0),
            CasusBelli::TakeMandate { .. } => continue,
            CasusBelli::ColonialIndependence => ("colonial_independence", 0),
            CasusBelli::NoCb => ("no_cb", 0),
            CasusBelli::Conquest { province } => ("conquest", province),
            CasusBelli::Reconquest { province } => ("reconquest", province),
            CasusBelli::Coalition => ("coalition", 0),
            CasusBelli::Revolution(cb) => (cb.id(), 0),
            CasusBelli::Covert(goal) => (
                goal.reason(),
                match goal {
                    augustus_core::espionage::CovertWarGoal::EnforceRebelDemands { faction } => {
                        faction
                    }
                    _ => 0,
                },
            ),
            CasusBelli::ClaimThrone => ("cb_claim_throne", 0),
            CasusBelli::RestoreUnion => ("cb_restore_personal_union", 0),
            CasusBelli::Succession => ("succession", 0),
            CasusBelli::ForcedBreakAlliance => ("cb_forced_break_alliance", 0),
            CasusBelli::HumiliateRival => ("cb_humiliate_rotw", 0),
            CasusBelli::TradeWar => ("cb_trade_war", 0),
            CasusBelli::Insult => ("insult", 0),
        };
        let mut row = VarDictionary::new();
        row.set("kind", kind);
        row.set("province", i64::from(province));
        if province != 0 && kind != "cb_support_rebels" {
            row.set("province_name", world.province_name(province).as_str());
        }
        if candidate == selected {
            data.set("selected", &row);
        }
        goals.push(&row);
    }

    if let Some(reign) = mandate {
        let row = mandate_goal(world, reign);
        if selected == (CasusBelli::TakeMandate { reign }) {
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
    data.set("stability_delta", i64::from(cost.stability_delta));
    data.set("war_exhaustion_milli", i64::from(cost.war_exhaustion_milli));
    data.set("ae_milli", i64::from(cost.aggressive_expansion_milli));
    data.set("breaks_truce", cost.breaks_truce);
    data
}

/// 联机只展示权威费用和本国邀请选择，不从其他战争推断参战方、同意与否或兵力。
pub(crate) fn remote_mandate(
    world: &OpeningWorld,
    player: &str,
    target: &str,
    allies: &[String],
    reign: u64,
    cost: DeclarationCost,
) -> VarDictionary {
    let mut data = header(
        world,
        player,
        target,
        CasusBelli::TakeMandate { reign },
        Some(reign),
        cost,
    );
    let mut rows = Array::<VarDictionary>::new();
    let state = world.state();
    for tag in state.country_tags() {
        let included = allies.contains(tag);
        if included || (tag != target && state.diplomacy().allied(player, tag)) {
            rows.push(
                &vdict! {"name"=>world.display_name(tag).as_str(),"tag"=>tag.as_str(),
                "included"=>included,"toggle"=>true,"subject"=>false,"co_belligerent"=>false},
            );
        }
    }
    data.set("allies", &rows);
    data.set("enemies", &Array::<VarDictionary>::new());
    data.set("stability_reasons", &Array::<VarDictionary>::new());
    data.set("allies_forces", &VarDictionary::new());
    data.set("enemies_forces", &VarDictionary::new());
    data
}

fn mandate_goal(world: &OpeningWorld, reign: u64) -> VarDictionary {
    use crate::tooltip::{self, label};
    let mut description = label(world, "cb_take_mandate_desc").to_owned();
    if let Some(rule) = &world.state().script_catalog().celestial_rules.mandate_war
        && let Some(goal_text) = tooltip::english(world, &format!("{}_desc", rule.war_goal))
    {
        description.push('\n');
        description.push_str(goal_text);
    }
    vdict! {"kind"=>"take_mandate", "reign"=>reign.to_string().as_str(),
    "title"=>label(world,"cb_take_mandate"), "description"=>description.as_str()}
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
