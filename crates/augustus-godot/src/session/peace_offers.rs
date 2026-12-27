// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{CovertTerm, PeaceOffer, revolution::treaty::RevolutionTerm};
use godot::classes::TranslationServer;
use tooltip::{english, eu4_text, fill_eu4, label};

fn recipient(session: &AugustusSession) -> Option<(&OpeningWorld, &str)> {
    let player = session.player_country.as_deref()?;
    if let Some(room) = &session.room
        && (room.observer || room.controlled_country.as_deref() != Some(player))
    {
        return None;
    }
    Some((session.world.as_ref()?, player))
}

fn term_name(w: &OpeningWorld, key: &str, fallback: &str) -> String {
    english(w, key).map_or_else(
        || {
            TranslationServer::singleton()
                .translate(&StringName::from(fallback))
                .to_string()
        },
        str::to_owned,
    )
}

fn covert_text(
    w: &OpeningWorld,
    term: &CovertTerm,
    (payer_tag, payer): (&str, &str),
    (receiver_tag, receiver): (&str, &str),
) -> String {
    let name = |key, fallback| term_name(w, key, fallback);
    let text = |key, args: &[(&str, &str)]| eu4_text(w, key, args);
    let beneficiary = w.state().country(receiver_tag);
    match term {
        CovertTerm::EnforceRebelDemands { faction } => {
            let mut rebels = english(w, "REB").map_or_else(
                || format!("#{faction}"),
                |label| format!("{label} #{faction}"),
            );
            if let Some(faction) = w.state().rebels().factions.get(faction)
                && faction.owner_country == payer_tag
                && let Some(kind) = w.loaded_text(&format!("{}_title", faction.kind))
            {
                rebels = format!("{rebels} ({kind})");
            }
            text(
                "ENFORCE_REBEL_DEMANDS_DESC",
                &[("FROM", payer), ("REBELS", &rebels)],
            )
            .unwrap_or_else(|| {
                format!(
                    "{}: {payer} · {rebels}",
                    name("ENFORCE_REBEL_DEMANDS", "AUG_PO_ENFORCE_REBEL_DEMANDS")
                )
            })
        }
        CovertTerm::ForceTributary => {
            text("BECOME_TRIBUTARY", &[("WHO", payer), ("BOSS", receiver)]).unwrap_or_else(|| {
                format!(
                    "{}: {payer} → {receiver}",
                    name("they_forced_tributary", "AUG_PO_SUBJUGATE_TRIBUTARY_STATE")
                )
            })
        }
        CovertTerm::EstablishEyalet => english(w, "po_establish_eyalet_desc")
            .map(|s| {
                s.replace("[From.GetName]", payer)
                    .replace("[Root.GetName]", receiver)
            })
            .unwrap_or_else(|| {
                format!(
                    "{}: {payer} → {receiver}",
                    name(term.id(), "AUG_PO_ESTABLISH_EYALET")
                )
            }),
        CovertTerm::ChangeReligion => {
            let title = name("PEACE_FORCE_RELIGION", "AUG_PO_CHANGE_RELIGION");
            if let Some(faith) = beneficiary
                .and_then(|country| country.religion.as_deref())
                .and_then(|key| w.loaded_text(key))
            {
                format!("{title}: {payer} · {faith}")
            } else {
                format!("{title}: {receiver} → {payer}")
            }
        }
        CovertTerm::ChangeCulture | CovertTerm::ChangeRelatedCulture => {
            let fallback = if matches!(term, CovertTerm::ChangeCulture) {
                "AUG_PO_CHANGE_CULTURE"
            } else {
                "AUG_PO_CHANGE_CULTURE_SAME_CULTURE_GROUP"
            };
            let title = name(term.id(), fallback);
            let culture = beneficiary
                .and_then(|country| country.primary_culture.as_deref())
                .and_then(|key| w.loaded_text(key));
            match (culture, english(w, &format!("{}_desc", term.id()))) {
                (Some(culture), Some(template)) => template
                    .replace("[From.GetName]", payer)
                    .replace("[Root.Culture.GetName]", culture),
                (Some(culture), None) => format!("{title}: {payer} · {culture}"),
                (None, _) => format!("{title}: {receiver} → {payer}"),
            }
        }
        CovertTerm::TransferTrade => {
            let share = w.state().diplomacy_rules().covert.trade_share_permille;
            let percent = tooltip::points_milli(i64::from(share) * 100);
            format!(
                "{}: {payer} → {receiver} ({percent}%)",
                name("PEACE_TRANSFER_TRADE_POWER", "AUG_PO_TRADE_POWER")
            )
        }
        CovertTerm::SteerTrade => text("STEER_TRADE_TO_DESC", &[("FROM", payer), ("TO", receiver)])
            .unwrap_or_else(|| {
                format!(
                    "{}: {payer} → {receiver}",
                    name("PEACE_STEER_TRADE", "AUG_PO_STEER_TRADE")
                )
            }),
        CovertTerm::ConcedeDefeat => {
            text("CONCEDE_DEFEAT", &[("WHO", payer)]).unwrap_or_else(|| {
                format!(
                    "{}: {payer}",
                    name("PEACE_CONCEDE_DEFEAT", "AUG_PO_CONCEDE_DEFEAT")
                )
            })
        }
        CovertTerm::RevokeCore { province } => {
            let province = w.province_name(*province);
            let adj = w.loaded_text(&format!("{payer_tag}_ADJ")).unwrap_or(payer);
            text(
                "PEACEOFFER_REVOKE_CORES_ON",
                &[("ADJ", adj), ("PROV", &province)],
            )
            .unwrap_or_else(|| {
                format!(
                    "{}: {payer} · {province}",
                    name(term.id(), "AUG_PO_REVOKE_CORES")
                )
            })
        }
        CovertTerm::ReleaseVassal { subject } => {
            let subject = w.display_name(subject);
            text(
                "RELEASE_VASSAL_TOOLTIP",
                &[("VASSAL", &subject), ("OVERLORD", payer)],
            )
            .unwrap_or_else(|| {
                format!(
                    "{}: {subject} · {payer}",
                    name("PEACETREATY_RELEASE_VASSAL", "AUG_PO_RELEASE_VASSALS")
                )
            })
        }
    }
}

fn description(w: &OpeningWorld, offer: &PeaceOffer, sender: &str) -> String {
    let text = |key: &str, args: &[(&str, &str)]| fill_eu4(label(w, key), args);
    let terms = &offer.terms;
    let me = w.display_name(&offer.target);
    let (payer, receiver) = if terms.offer {
        (sender, me.as_str())
    } else {
        (me.as_str(), sender)
    };
    let mut lines = vec![text("PEACEOFFERDESC", &[("COUNTRY", sender)])];
    if terms.take_mandate {
        lines.push(format!("{}: {}", label(w, "cb_take_mandate"), receiver));
    }
    if terms.independence {
        lines.push(text(
            "PEACE_GRANT_INDEPENDANCE",
            &[("DEFENDER", payer), ("ATTACKER", receiver)],
        ));
    }
    if !terms.provinces.is_empty() {
        let land = terms
            .provinces
            .iter()
            .map(|&id| w.province_name(id))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(text(
            "SECEDE_PROVINCES",
            &[("WHO", payer), ("WHAT", &land), ("TO", receiver)],
        ));
    }
    if terms.ducats_loans > 0 {
        lines.push(text(
            "PAY_CASH_TO",
            &[
                ("WHO", payer),
                ("WHAT", &offer.ducats.normalize().to_string()),
                ("WHOM", receiver),
            ],
        ));
    }
    for (id, tag) in &terms.return_cores {
        lines.push(text(
            "RETURN_CORE_TOOLTIP",
            &[
                ("COUNTRY", payer),
                ("PROVINCE", &w.province_name(*id)),
                ("TO", &w.display_name(tag)),
            ],
        ));
    }
    for tag in &terms.annul_alliances {
        lines.push(text(
            "TREATIES_TO_ANNUL",
            &[("WHO", payer), ("WHAT", &w.display_name(tag))],
        ));
    }
    let (payer_tag, receiver_tag) = if terms.offer {
        (&offer.proposer, &offer.target)
    } else {
        (&offer.target, &offer.proposer)
    };
    for id in &terms.special_terms {
        lines.push(crate::info::special_peace_text(w, id, payer_tag, receiver_tag).1);
    }
    for term in &terms.covert {
        lines.push(covert_text(
            w,
            term,
            (payer_tag, payer),
            (receiver_tag, receiver),
        ));
    }
    if let Some(term) = terms.revolution {
        let (key, fallback) = match term {
            RevolutionTerm::Spread => ("SPREAD_REVOLUTION_TREATY_NAME", "AUG_SPREAD"),
            RevolutionTerm::Dismantle => ("PEACE_DISMANTLE_REVOLUTION", "AUG_DISMANTLE"),
            RevolutionTerm::Extinguish => ("PEACE_po_extinguish_the_revolution", "AUG_EXTINGUISH"),
        };
        let name = term_name(w, key, fallback);
        lines.push(if term == RevolutionTerm::Spread {
            format!("{name}: {receiver} → {payer}")
        } else {
            format!("{name}: {payer}")
        });
    }
    if offer.diplomatic_power != 0 {
        lines.push(text(
            "PEACE_OFFER_POWER_COST",
            &[
                ("WHO", receiver),
                ("COST", &offer.diplomatic_power.to_string()),
            ],
        ));
    }
    if lines.len() == 1 {
        lines.push(label(w, "WHITE_PEACE").into());
    }
    lines.join("\n")
}

pub(super) fn inbox(session: &AugustusSession) -> VarDictionary {
    let Some((w, player)) = recipient(session) else {
        return VarDictionary::new();
    };
    let mut rows = Vec::new();
    for (id, offer) in w.state().peace_inbox(player) {
        let sender = w.display_name(&offer.proposer);
        let kind = if offer.separate {
            "separate_peace"
        } else {
            "peace"
        };
        rows.push(json!({
            "response": "respond_peace", "offer_id": id.to_string(),
            "actor": offer.proposer, "target": player, "date": offer.sent_on.to_string(),
            "epoch": session.get_ui_read_version().at("epoch").to::<i64>(),
            "title": format!("{} · {}", sender, label(w, kind)),
            "detail": description(w, offer, &sender),
            "accept": label(w, "ACCEPT"), "decline": label(w, "DECLINE"),
        }));
    }
    if rows.is_empty() {
        return VarDictionary::new();
    }
    json_dict(&json!({"offers": rows}))
}

pub(super) fn response(
    session: &AugustusSession,
    args: &VarDictionary,
    peace: bool,
) -> Option<Command> {
    let (w, actor) = recipient(session)?;
    if args.get("epoch")?.try_to::<i64>().ok()?
        != session.get_ui_read_version().at("epoch").to::<i64>()
    {
        return None;
    }
    let text = |key: &str| Some(args.get(key)?.try_to::<GString>().ok()?.to_string());
    let offer_id = text("offer_id")?.parse::<u64>().ok()?;
    let proposer = text("target")?;
    let accept = args.get("accept")?.try_to::<bool>().ok()?;
    if !peace {
        return w
            .state()
            .diplomatic_inbox(actor, session.world_date(w))
            .any(|offer| offer.id == offer_id && offer.actor == proposer)
            .then(|| Command::RespondDiplomaticOffer {
                actor: actor.into(),
                offer_id,
                accept,
            });
    }
    w.state()
        .peace_inbox(actor)
        .any(|(id, proposal)| id == offer_id && proposal.proposer == proposer)
        .then(|| Command::RespondPeace {
            actor: actor.into(),
            offer_id,
            accept,
        })
}
