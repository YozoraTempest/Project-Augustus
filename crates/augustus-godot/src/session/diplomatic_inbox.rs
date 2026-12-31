// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::script::{ScopeContext, ScopeTarget};
use augustus_core::{DiplomaticAction as A, DiplomaticOfferKind as Kind};
use tooltip::{eu4_text, label};

/// 按会话日期返回当前可控制国家收到的有效外交提案字典。
/// 旁观者、其他席位及没有提案的玩家收到空字典。
pub(super) fn inbox(session: &AugustusSession) -> VarDictionary {
    let (Some(world), Some(player)) = (&session.world, session.player_country.as_deref()) else {
        return VarDictionary::new();
    };
    if session
        .room
        .as_ref()
        .is_some_and(|room| room.observer || room.controlled_country.as_deref() != Some(player))
    {
        return VarDictionary::new();
    }

    let mut inbox = world
        .state()
        .diplomatic_inbox(player, session.world_date(world))
        .peekable();
    if inbox.peek().is_none() {
        return VarDictionary::new();
    }
    let scripts = session.scripts();
    let generic = scripts
        .as_ref()
        .and_then(|scripts| scripts.text("MENU_MESSAGES_DIPLOMACY"))
        .unwrap_or_else(|| label(world, "AUG_MP_DIPLOMACY"));
    let epoch = session.get_ui_read_version().at("epoch").to::<i64>();
    let offers: Vec<_> = inbox
        .map(|offer| {
            let sender = world.display_name(&offer.actor);
            let (title, detail) = match &offer.kind {
                Kind::Native(action) => {
                    let (title, detail) = match action {
                        A::OfferKnowledgeSharing => {
                            ("KNOWLEDGE_SHARING_TITLE", "OFFER_KNOWLEDGESHAREDESC")
                        }
                        A::OfferAlliance => ("ALLIANCETITLE", "ALLIANCEREQDESC"),
                        A::RoyalMarriage => ("MARREQTITLE", "MARREQDESC"),
                        A::OfferMilitaryAccess => ("OFFERMILACCTITLE", "MILACC_OFFER_REQ_DESC"),
                        A::RequestMilitaryAccess => ("MILACCTITLE", "MILACCREQDESC"),
                        A::DemandVassalization => ("VASSALREQTITLE", "VASSALREQDESC"),
                        _ => ("MENU_MESSAGES_DIPLOMACY", ""),
                    };
                    (
                        tooltip::english(world, title).unwrap_or(generic).to_owned(),
                        eu4_text(world, detail, &[("ACTOR", &sender), ("COUNTRY", &sender)])
                            .unwrap_or_default(),
                    )
                }
                Kind::DefenderCall { .. } => (
                    tooltip::english(world, "CALLTITLE")
                        .unwrap_or(generic)
                        .to_owned(),
                    label(world, "CALL_DEFENDER_OF_FAITH_DECLINE_PENALTY").to_owned(),
                ),
                Kind::Scripted(id) => {
                    let mut scope = ScopeContext::country(&offer.actor);
                    scope.from = ScopeTarget::Country(player.to_owned());
                    let render = |suffix: &str| {
                        let scripts = scripts.as_ref()?;
                        let key = format!("{id}_{suffix}");
                        scripts.text(&key).filter(|text| !text.is_empty())?;
                        Some(scripts.script_text(&scope, &key))
                    };
                    (
                        render("title").unwrap_or_else(|| generic.to_owned()),
                        render("dialog").unwrap_or_default(),
                    )
                }
            };
            json!({
                "response": "respond_diplomatic_offer", "offer_id": offer.id.to_string(),
                "actor": offer.actor, "target": player, "date": offer.sent_on.to_string(),
                "epoch": epoch, "title": format!("{sender} · {title}"), "detail": detail,
                "accept": label(world, "ACCEPT"), "decline": label(world, "DECLINE"),
            })
        })
        .collect();
    json_dict(&json!({"offers": offers}))
}
