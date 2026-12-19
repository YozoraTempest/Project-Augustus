// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::query::{
    ParliamentEligibility, ParliamentPhaseView, QueryRequest, QueryResponse,
};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{LedgerPolicy, ParliamentModifier, SeatVote};
use tooltip::{english, eu4_text, label};

pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let (Some(opening), Some(tag)) = (&session.world, session.player_country.as_deref()) else {
        return VarDictionary::new();
    };
    let date = session.world_date(opening);
    let req = QueryRequest::Parliament;
    let response = if session.room.is_some() {
        let Some(response) = session.query(req) else {
            return VarDictionary::new();
        };
        response
    } else {
        let state = opening.state();
        Arc::new(state.execute_query(
            &SeatSyncTarget::Country(tag.to_owned()),
            state.player_visibility(),
            LedgerPolicy::Standard,
            date,
            &req,
        ))
    };
    let QueryResponse::Parliament(view) = response.as_ref() else {
        return VarDictionary::new();
    };
    if view.country != tag
        || view.read_only != session.room.as_ref().is_some_and(|room| room.observer)
    {
        return VarDictionary::new();
    }
    let eligible = view.eligibility == ParliamentEligibility::Ordinary;
    let mut data = json!({"country":tag, "read_only":view.read_only, "eligible":eligible});
    if !eligible {
        return json_dict(&data);
    }
    let name = english(opening, &format!("{tag}_parliament_name"))
        .unwrap_or_else(|| label(opening, "default_parliament_name"));
    let adj = english(opening, &format!("{tag}_ADJ")).unwrap_or(tag);
    data["title"] = json!(
        eu4_text(opening, "PARL_TITLE_TEXT", &[("ADJ", adj), ("NAME", name)])
            .unwrap_or_else(|| format!("{adj} {name}"))
    );
    data["seats"] = Value::Array(
        view.seats
            .iter()
            .map(|&id| {
                let mut row = json!({"id":id, "province":opening.province_name(id)});
                if let ParliamentPhaseView::Debating { votes, .. } = &view.phase
                    && let Some(vote) = votes.get(&id)
                {
                    row["backing"] = json!(matches!(vote, SeatVote::Backing));
                    if let SeatVote::Opposed {
                        bribe_id: Some(key),
                    } = vote
                    {
                        row["concession"] = json!(label(opening, key));
                    }
                }
                row
            })
            .collect(),
    );
    match &view.phase {
        ParliamentPhaseView::Offered { issues, .. } => {
            data["issues"] = Value::Array(
                issues
                    .iter()
                    .map(|id| json!({"id":id,"name":label(opening,id)}))
                    .collect(),
            );
            data["picker_title"] = json!(
                eu4_text(opening, "PARL_ISSUE_TITLE", &[("NAME", name)])
                    .unwrap_or_else(|| name.to_owned())
            );
        }
        ParliamentPhaseView::Debating {
            issue_id,
            started_on,
            backing_count,
            ..
        } => {
            data["debate"] = json!(label(opening, issue_id));
            data["started_on"] = json!(started_on.to_string());
            data["backing_count"] = json!(backing_count);
        }
        // 联机查询可先返回上次应答，不能跨过本地已知的排他截止日。
        ParliamentPhaseView::Enacted {
            issue_id,
            passed_on,
            until,
            modifiers,
        } if *passed_on <= date && date < *until => {
            data["enacted"] = json!(label(opening, issue_id));
            data["until"] = json!(until.to_string());
            data["modifiers"] = json!(
                modifiers
                    .iter()
                    .map(|m| modifier(opening, m))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            data["country_name"] = json!(label(opening, tag));
        }
        ParliamentPhaseView::Enacted { .. } | ParliamentPhaseView::Idle => {}
    }
    json_dict(&data)
}

fn modifier(opening: &OpeningWorld, item: &ParliamentModifier) -> String {
    if let Some((key, value)) = item.linked {
        return tooltip::modifier_line(opening, key, value);
    }
    let name = english(opening, &format!("MODIFIER_{}", item.key.to_uppercase()))
        .unwrap_or_else(|| label(opening, &item.key));
    match item.amount {
        Some(value) => format!("{name}: {}", value.normalize()),
        None => name.to_owned(),
    }
}
