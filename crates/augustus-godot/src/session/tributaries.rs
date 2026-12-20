// SPDX-License-Identifier: GPL-3.0-only

use super::{query_cache::read, *};
use augustus_core::{DiplomaticAction as A, query::DiplomacyTarget};
use tooltip::{eu4_text, label, points_milli};

pub(super) const ACTIONS: [(&str, A); 3] = [
    ("offer_tributary", A::OfferTributary),
    ("ask_for_tributary", A::AskForTributary),
    ("break_tributary", A::BreakTributary),
];

fn controlled(session: &AugustusSession) -> Option<&str> {
    let player = session.player_country.as_deref()?;
    if !session
        .world
        .as_ref()?
        .state()
        .script_catalog()
        .celestial_rules
        .enabled
    {
        return None;
    }
    if session
        .room
        .as_ref()
        .is_some_and(|r| r.observer || r.controlled_country.as_deref() != Some(player))
    {
        return None;
    }
    Some(player)
}

fn epoch(session: &AugustusSession) -> i64 {
    session.get_ui_read_version().at("epoch").to::<i64>()
}

fn target_view(session: &AugustusSession, target: &str) -> Option<Arc<QueryResponse>> {
    controlled(session)?;
    read(
        session,
        QueryRequest::DiplomacyTarget {
            target: target.into(),
        },
    )
}

fn expected(player: &str, target: &str, action: A, view: &DiplomacyTarget) -> Option<String> {
    let row = view.actions.iter().find(|row| row.action == action)?;
    serde_json::to_string(&(
        player,
        target,
        action,
        &view.tributary_exit,
        row.quote.accepted,
        &row.quote.error_code,
    ))
    .ok()
}

pub(super) fn actions(session: &AugustusSession, target: &str) -> VarDictionary {
    let mut result = VarDictionary::new();
    let (Some(w), Some(player)) = (&session.world, controlled(session)) else {
        return result;
    };
    let Some(reply) = target_view(session, target) else {
        return vdict! {"loading"=>true};
    };
    let QueryResponse::DiplomacyTarget(view) = reply.as_ref() else {
        return result;
    };
    let other = w.display_name(target);
    for (key, action) in ACTIONS {
        let Some(row) = view.actions.iter().find(|r| r.action == action) else {
            continue;
        };
        let q = &row.quote;
        let (title, desc) = match action {
            A::OfferTributary => ("TRIBUTARYTITLE", "TRIBUTARYDESC"),
            A::AskForTributary => ("ASKFORTRIBUTARYTITLE", "ASKFORTRIBUTARYDESC"),
            A::BreakTributary => ("CANCELTRIBUTARYTITLE", "CANCELTRIBUTARYDESC"),
            _ => unreachable!(),
        };
        if !q.allowed
            && matches!(
                q.error_code.as_deref(),
                Some("diplomacy.tributary_unavailable" | "diplomacy_not_overlord")
            )
        {
            continue;
        }
        let manual =
            action.needs_acceptance() && q.allowed && !q.accepted && q.error_code.is_none();
        let mut lines = vec![format!("{}\n{}", other, label(w, desc))];
        if action == A::BreakTributary {
            let Some(exit) = &view.tributary_exit else {
                continue;
            };
            if exit.subject_leaves
                && let Some(text) = eu4_text(
                    w,
                    "TRIBUTARYSUBJECTBREAKDESC",
                    &[
                        ("COUNTRY", &other),
                        ("STAB", &exit.stability.unsigned_abs().to_string()),
                    ],
                )
            {
                lines[0] = text;
            }
            if exit.opinion_milli != 0 {
                lines.push(format!(
                    "{} · {} {}",
                    other,
                    label(w, "OPINION"),
                    points_milli(i64::from(exit.opinion_milli))
                ));
            }
            if exit.trust != 0 {
                lines.push(format!(
                    "{} · {} {:+}",
                    other,
                    label(w, "TRUST"),
                    exit.trust
                ));
            }
            if let Some(until) = exit.truce_until
                && let Some(t) = eu4_text(
                    w,
                    "TRUCE_DIPVIEW_IRO",
                    &[("WHO", &other), ("DATE", &until.to_string())],
                )
            {
                lines.push(t);
            }
        }
        let ai = action.needs_acceptance() && q.allowed && !manual;
        let scored = ai && (row.positive != 0 || row.negative != 0);
        if manual {
            lines.push(label(w, "HUMAN_PLAYER_RESPONSE").to_owned());
        } else if ai && !scored {
            lines.push(
                label(
                    w,
                    if q.accepted {
                        "DIPLOMACYACTION_ACCEPT"
                    } else {
                        "DIPLOMACYACTION_NOACCEPT"
                    },
                )
                .to_owned(),
            );
        }
        let Some(token) = expected(player, target, action, view) else {
            continue;
        };
        let error = q.error_code.as_deref().unwrap_or_default();
        let mut quote = json_dict(&json!({
            "title":label(w,title),"description":lines.join("\n"),"allowed":q.allowed,"accepted":q.accepted,
            "needs_acceptance":scored,
            "positive":row.positive,"negative":row.negative,"error_code":error,
            "args":{"target":target,"epoch":epoch(session),"expected":token}
        }));
        if !q.allowed && !error.is_empty() {
            let reason = match error {
                "diplomacy_no_diplomat" => tooltip::english(w, "NODIPLOMATS"),
                "diplomacy.at_war" => tooltip::english(w, "ATWARWITHUS"),
                _ => None,
            }
            .map(str::to_owned)
            .unwrap_or_else(|| project(error, &[]));
            quote.set("reason", reason.as_str());
        }
        result.set(key, &quote);
    }
    result
}

pub(super) fn inbox(session: &AugustusSession) -> VarDictionary {
    let (Some(w), Some(player)) = (&session.world, controlled(session)) else {
        return VarDictionary::new();
    };
    let Some(reply) = read(session, QueryRequest::TributaryInbox) else {
        return vdict! {"loading"=>true};
    };
    let QueryResponse::TributaryInbox(offers) = reply.as_ref() else {
        return VarDictionary::new();
    };
    let mut rows = Vec::new();
    for notice in offers.iter().filter(|n| n.offer.target == player) {
        let offer = &notice.offer;
        let name = w.display_name(&offer.actor);
        let invite = offer.action == A::OfferTributary;
        let title = format!("{} · {}", name, label(w, "tributary_state_title"));
        let mut detail = if invite {
            eu4_text(w, "TRIBUTARYREQDESC", &[("ACTOR", &name)]).unwrap_or_default()
        } else {
            format!("{}\n{}", name, label(w, "ICON_ASK_TRIBUTARY"))
        };
        if notice.decline_trust != 0 {
            detail.push_str(&format!(
                "\n{} · {} · {} {:+}",
                label(w, "DECLINE"),
                name,
                label(w, "TRUST"),
                notice.decline_trust
            ));
        }
        if let Some(line) = eu4_text(w, "EXPIRES_ON", &[("DATE", &offer.expires_on.to_string())]) {
            detail.push('\n');
            detail.push_str(&line);
        }
        rows.push(
            json!({"actor":offer.actor,"target":player,"offer_id":offer.id.to_string(),
            "title":title,"detail":detail,"date":offer.sent_on.to_string(),"epoch":epoch(session),
            "accept":label(w,"ACCEPT"),"decline":label(w,"DECLINE")}),
        );
    }
    json_dict(&json!({"offers":rows}))
}

pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
) -> Option<Command> {
    let actor = controlled(session)?.to_owned();
    let target = args.get("target")?.try_to::<GString>().ok()?.to_string();
    if args.get("epoch")?.try_to::<i64>().ok()? != epoch(session) {
        return None;
    }
    if kind == "respond_tributary" {
        let offer_id = args
            .get("offer_id")?
            .try_to::<GString>()
            .ok()?
            .to_string()
            .parse::<u64>()
            .ok()?;
        let accept = args.get("accept")?.try_to::<bool>().ok()?;
        let reply = read(session, QueryRequest::TributaryInbox)?;
        let QueryResponse::TributaryInbox(offers) = reply.as_ref() else {
            return None;
        };
        return offers
            .iter()
            .any(|n| n.offer.id == offer_id && n.offer.target == actor && n.offer.actor == target)
            .then_some(Command::RespondTributary {
                actor,
                offer_id,
                accept,
            });
    }
    let (_, action) = ACTIONS.into_iter().find(|(key, _)| *key == kind)?;
    let reply = target_view(session, &target)?;
    let QueryResponse::DiplomacyTarget(view) = reply.as_ref() else {
        return None;
    };
    if !view
        .actions
        .iter()
        .any(|row| row.action == action && row.quote.allowed)
        || args.get("expected")?.try_to::<GString>().ok()?.to_string()
            != expected(&actor, &target, action, view)?
    {
        return None;
    }
    Some(match action {
        A::OfferTributary => Command::OfferTributary { actor, target },
        A::AskForTributary => Command::AskForTributary { actor, target },
        A::BreakTributary => Command::BreakTributary { actor, target },
        _ => return None,
    })
}
