// SPDX-License-Identifier: GPL-3.0-only

use super::{
    query_cache::{read, stamped},
    *,
};
use augustus_core::{CasusBelli, DeclarationCost};
use tooltip::{label, points_milli};

fn actor(session: &AugustusSession) -> Option<&str> {
    let player = session.player_country.as_deref()?;
    (session.has_started_game()
        && !session.room.as_ref().is_some_and(|room| {
            room.observer || room.controlled_country.as_deref() != Some(player)
        }))
    .then_some(player)
}

fn declaration(
    session: &AugustusSession,
    target: &str,
    selected: Option<u64>,
    allies: &[String],
) -> Result<(u64, DeclarationCost), VarDictionary> {
    let player = actor(session).ok_or_else(unavailable)?;
    let request = QueryRequest::MandateDeclaration {
        target: target.to_owned(),
        reign: selected,
        call_allies: allies.to_vec(),
    };
    let Some(response) = read(session, request) else {
        return Err(vdict! {"ok"=>false,"loading"=>true,"message"=>"…"});
    };
    match response.as_ref() {
        QueryResponse::MandateDeclaration(q)
            if q.attacker == player
                && q.target == target
                && selected.is_none_or(|reign| reign == q.reign)
                && q.call_allies == allies =>
        {
            Ok((q.reign, q.cost))
        }
        _ => Err(unavailable()),
    }
}

fn war_order(
    session: &AugustusSession,
    target: &str,
    reign: u64,
    allies: &[String],
    cost: DeclarationCost,
) -> Option<VarDictionary> {
    let args = json!({"attacker":actor(session)?, "target":target, "reign":reign.to_string(),
        "call_allies":allies, "date":session.world_date(session.world.as_ref()?)});
    Some(json_dict(&stamped(session, &cost, args)?))
}

pub(super) fn preview(
    session: &AugustusSession,
    target: &str,
    goal: Option<CasusBelli>,
    allies: &[String],
) -> VarDictionary {
    let (Some(world), Some(player)) = (&session.world, session.player_country.as_deref()) else {
        return crate::declaration::error(
            &project("session.not_started", &[]),
            "session.not_started",
        );
    };
    let selected = match goal {
        Some(CasusBelli::TakeMandate { reign }) => Some(reign),
        _ => None,
    };
    let quote = declaration(session, target, selected, allies);
    if let Some(reign) = selected {
        let cost = match quote {
            Ok((_, cost)) => cost,
            Err(error) => return error,
        };
        let mut data = if session.room.is_some() {
            crate::declaration::remote_mandate(world, player, target, allies, reign, cost)
        } else {
            crate::declaration::preview(
                world,
                player,
                target,
                goal,
                allies,
                session.world_date(world),
                Some(reign),
            )
        };
        if data.get("ok").is_none_or(|v| !v.to::<bool>()) {
            return data;
        }
        let Some(order) = war_order(session, target, reign, allies, cost) else {
            return unavailable();
        };
        data.set("order", &order);
        return data;
    }
    crate::declaration::preview(
        world,
        player,
        target,
        goal,
        allies,
        session.world_date(world),
        quote.ok().map(|(reign, _)| reign),
    )
}

pub(super) fn unavailable() -> VarDictionary {
    let code = "war.unavailable_casus_belli";
    crate::declaration::error(&project(code, &[]), code)
}

pub(super) fn peace(session: &AugustusSession, target: &str, war_id: u32) -> Option<VarDictionary> {
    let player = actor(session)?;
    let world = session.world.as_ref()?;
    let war = world.state().war(war_id)?;
    if war_id == 0 || war.attacker() != player || war.defender() != target {
        return None;
    }
    let (reign, union) = match war.casus_belli() {
        CasusBelli::TakeMandate { reign } => (reign, false),
        CasusBelli::ClaimThrone | CasusBelli::RestoreUnion | CasusBelli::Succession => (0, true),
        _ => return None,
    };
    let req = QueryRequest::PeaceQuote {
        war_id,
        target: target.to_owned(),
        terms: OwnedPeaceTerms {
            take_mandate: !union,
            form_union: union,
            ..Default::default()
        },
    };
    let response = read(session, req);
    let mut data = match response.as_deref() {
        None => vdict! {"loading"=>true,"ok"=>false,"can_send"=>false,"reason"=>"…"},
        Some(QueryResponse::Error(QueryError::Treaty(e))) => {
            crate::info::peace_error(&crate::error_text::player_treaty(world, target, e))
        }
        Some(QueryResponse::PeaceQuote(t))
            if t.war_id == war_id
                && t.target == target
                && !t.quote.white_peace
                && !t.quote.offer =>
        {
            let mut data = crate::info::peace_quote(&t.quote, world);
            data.set("cost", points_milli(t.quote.cost_milli).as_str());
            data.set(
                "prestige",
                points_milli(i64::from(t.quote.prestige_milli)).as_str(),
            );
            data.set("score", points_milli(t.quote.score_milli).as_str());
            if let Some(e) = &t.send_error {
                data.set(
                    "send_error",
                    crate::error_text::player_treaty(world, target, e).as_str(),
                );
            }
            if t.can_send {
                let args = json!({"proposer":player,"war_id":war_id,"target":target,"reign":reign.to_string(),
                    "date":session.world_date(world),"take_mandate":!union,"form_union":union});
                data.set("order", &json_dict(&stamped(session, t, args)?));
            }
            data.set("can_send", t.can_send);
            data
        }
        _ => return None,
    };
    if union {
        data.set("title", label(world, "DIPLO_FORM_PERSONAL_UNION"));
        data.set("tip", world.display_name(target).as_str());
        return Some(data);
    }
    data.set("title", label(world, "TAKE_MANDATE_PO_LIST_TEXT"));
    let tip = tooltip::eu4_text(
        world,
        "TAKE_MANDATE_PO_TOOLTIP",
        &[("CURRENTHOLDER", &world.display_name(target))],
    );
    data.set("tip", tip.as_deref().unwrap_or_default());
    Some(data)
}

pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
) -> Option<Command> {
    let player = actor(session)?.to_owned();
    let text = |key: &str| Some(args.get(key)?.try_to::<GString>().ok()?.to_string());
    let owner = if kind == "demand_mandate" {
        "proposer"
    } else {
        "attacker"
    };
    if text(owner)? != player
        || args.get("epoch")? != session.get_ui_read_version().get("epoch")?
        || args.get("frame")?.try_to::<i64>().ok()? != session.get_world_revision()
    {
        return None;
    }
    let target = text("target")?;
    if kind == "demand_mandate" {
        let war_id = u32::try_from(args.get("war_id")?.try_to::<i64>().ok()?).ok()?;
        let order = peace(session, &target, war_id)?
            .get("order")?
            .try_to::<VarDictionary>()
            .ok()?;
        if args.get("form_union").is_some_and(|v| v.to::<bool>()) {
            return (&order == args).then_some(Command::DemandUnion {
                war_id,
                proposer: player,
                target,
            });
        }
        return (&order == args).then_some(Command::DemandMandate {
            war_id,
            proposer: player,
            target,
        });
    }
    let reign = text("reign")?.parse().ok()?;
    let call_allies = args
        .get("call_allies")?
        .try_to::<VarArray>()
        .ok()?
        .iter_shared()
        .map(|v| v.try_to::<GString>().ok().map(|s| s.to_string()))
        .collect::<Option<Vec<_>>>()?;
    let (_, expected) = declaration(session, &target, Some(reign), &call_allies).ok()?;
    (&war_order(session, &target, reign, &call_allies, expected)? == args).then_some(
        Command::DeclareWarQuoted {
            attacker: player,
            defender: target,
            cb: CasusBelli::TakeMandate { reign },
            call_allies,
            expected,
        },
    )
}
