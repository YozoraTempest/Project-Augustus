// SPDX-License-Identifier: GPL-3.0-only

use super::{AugustusSession, json_dict, query_cache};
use crate::error_text::project;
use augustus_core::{
    DiplomacyError,
    query::{QueryRequest, QueryResponse},
    script::{ScopeContext, ScopeTarget},
};
use godot::{builtin::vdict, prelude::*};
use serde_json::json;

/// 返回指定国家的可见脚本外交行动；联机报价等候主机响应时不返回可执行行。
pub(super) fn actions(session: &AugustusSession, target: &str) -> VarDictionary {
    let (Some(world), Some(actor), Some(scripts)) = (
        &session.world,
        session.player_country.as_deref(),
        session.scripts(),
    ) else {
        return VarDictionary::new();
    };
    if actor == target
        || world
            .state()
            .script_catalog()
            .scripted_diplomatic_actions
            .is_empty()
        || session
            .room
            .as_ref()
            .is_some_and(|room| room.observer || room.controlled_country.as_deref() != Some(actor))
    {
        return VarDictionary::new();
    }
    let Some(response) = query_cache::read(
        session,
        QueryRequest::ScriptedActions {
            target: target.to_owned(),
        },
    ) else {
        return vdict! {"loading" => true};
    };
    let QueryResponse::ScriptedActions(quotes) = response.as_ref() else {
        return VarDictionary::new();
    };
    let mut scope = ScopeContext::country(actor);
    scope.from = ScopeTarget::Country(target.to_owned());
    let local = |key: &str| {
        scripts.text(key).filter(|text| !text.is_empty())?;
        Some(scripts.script_text(&scope, key))
    };
    let rows: Vec<_> = quotes.iter().map(|quote| {
        let text = |suffix| local(&format!("{}_{suffix}", quote.id));
        let title = text("title").unwrap_or_else(|| quote.id.replace('_', " "));
        let mut description = text("desc").or_else(|| text("tooltip")).unwrap_or_default();
        let tooltip = text("tooltip").unwrap_or_else(|| description.clone());
        let needs_acceptance = quote.allowed && quote.require_acceptance && quote.score.is_some();
        let accepted = needs_acceptance
            && quote.reason.as_deref() != Some(DiplomacyError::Refused.error_code());
        if quote.allowed && quote.require_acceptance && quote.score.is_none()
            && let Some(human) = local("HUMAN_PLAYER_RESPONSE")
        {
            if !description.is_empty() {
                description.push_str("\n\n");
            }
            description.push_str(&human);
        }
        let reason = if quote.allowed {
            String::new()
        } else {
            match quote.reason.as_deref() {
                Some("diplomacy_no_diplomat") => local("NODIPLOMATS")
                    .unwrap_or_else(|| project("diplomacy_no_diplomat", &[])),
                Some(code @ ("diplomacy.pending_offer" | "diplomacy_return_date_out_of_range")) =>
                    project(code, &[]),
                _ => project("script.unavailable", &[]),
            }
        };
        let mut positive = 0.0;
        let mut negative = 0.0;
        let mut reasons = Vec::new();
        if needs_acceptance {
            for (key, amount) in &quote.factors {
                let score = amount.mantissa() as f64 / 10_f64.powi(amount.scale() as i32);
                if score >= 0.0 {
                    positive += score;
                } else {
                    negative += score;
                }
                if let Some(label) = local(key) {
                    reasons.push(json!({"label": label, "score": score}));
                }
            }
        }
        json!({
            "id": quote.id, "category": quote.category, "title": title,
            "description": description, "tooltip": tooltip, "reason": reason,
            "allowed": quote.allowed, "accepted": accepted, "needs_acceptance": needs_acceptance,
            "positive": positive, "negative": negative, "reasons": reasons,
        })
    }).collect();
    json_dict(&json!({"rows": rows}))
}
