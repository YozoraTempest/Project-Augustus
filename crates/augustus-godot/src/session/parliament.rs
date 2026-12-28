// SPDX-License-Identifier: GPL-3.0-only

mod actions;

use super::query_cache::{read, stamped};
use super::*;
use augustus_core::query::{
    ParliamentEligibility, ParliamentPhaseView, ParliamentSeatQuoteView, ParliamentView,
    QueryRequest, QueryResponse,
};
use augustus_core::{ParliamentModifier, SeatVote};
use tooltip::{english, eu4_text, label};

fn current<'a>(
    session: &AugustusSession,
    response: &'a QueryResponse,
) -> Option<&'a ParliamentView> {
    let QueryResponse::Parliament(view) = response else {
        return None;
    };
    (view.country == session.player_country.as_deref()?
        && view.as_of == session.world_date(session.world.as_ref()?)
        && view.read_only == session.room.as_ref().is_some_and(|room| room.observer))
    .then_some(view)
}

fn name<'a>(opening: &'a OpeningWorld, tag: &str) -> &'a str {
    english(opening, &format!("{tag}_parliament_name"))
        .unwrap_or_else(|| label(opening, "default_parliament_name"))
}

fn title(opening: &OpeningWorld, tag: &str, name: &str) -> String {
    let adj = english(opening, &format!("{tag}_ADJ")).unwrap_or(tag);
    eu4_text(opening, "PARL_TITLE_TEXT", &[("ADJ", adj), ("NAME", name)])
        .unwrap_or_else(|| format!("{adj} {name}"))
}

/// 提供小地图入口的标题和席位数。联机资格来自当前席位的权威议会查询。
pub(super) fn entrance(session: &AugustusSession) -> Option<VarDictionary> {
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let seat_count = if session.room.is_some() {
        let response = read(session, QueryRequest::Parliament)?;
        let view = current(session, &response)?;
        (view.eligibility == ParliamentEligibility::Ordinary).then_some(view.seat_count)?
    } else {
        let state = opening.state();
        state
            .ordinary_parliament_status(tag, session.world_date(opening), Some(&[tag]))
            .ok()?;
        u32::try_from(state.country(tag)?.parliament().seats.len()).ok()?
    };
    Some(vdict! {
        "title" => title(opening, tag, name(opening, tag)),
        "seat_count" => i64::from(seat_count),
    })
}

fn seat_totals(opening: &OpeningWorld, view: &ParliamentView) -> String {
    let Some(plan) = &view.seat_plan else {
        return view
            .seat_plan_error
            .as_deref()
            .map_or_else(String::new, |code| project(code, &[]));
    };
    eu4_text(
        opening,
        "AUG_PARLIAMENT_SEAT_TOTALS",
        &[
            ("COUNT", &view.seat_count.to_string()),
            ("REQUIRED", &plan.required_seats.to_string()),
            ("MISSING", &plan.missing_seats.to_string()),
        ],
    )
    .unwrap_or_default()
}

pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let Some(response) = read(session, QueryRequest::Parliament) else {
        return VarDictionary::new();
    };
    let (Some(opening), Some(view)) = (&session.world, current(session, &response)) else {
        return VarDictionary::new();
    };
    let tag = view.country.as_str();
    let date = view.as_of;
    let eligible = view.eligibility == ParliamentEligibility::Ordinary;
    let mut data = json!({"country":tag, "read_only":view.read_only, "eligible":eligible});
    if !eligible {
        return json_dict(&data);
    }
    data["seat_totals"] = json!(seat_totals(opening, view));
    let name = name(opening, tag);
    data["title"] = json!(title(opening, tag, name));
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
                        actions::concession(session, opening, view, id, key, &mut row);
                    }
                }
                row
            })
            .collect(),
    );
    match &view.phase {
        ParliamentPhaseView::Offered { .. } => {
            data["issues"] = Value::Array(
                view.issue_quotes
                    .iter()
                    .map(|row| actions::issue(session, opening, view, row))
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
            data["debate"] = json!(issue_name(opening, issue_id));
            data["started_on"] = json!(started_on.to_string());
            data["backing_count"] = json!(backing_count);
            actions::debate(opening, view, &mut data);
        }
        // 联机查询可先返回上次应答，不能跨过本地已知的排他截止日。
        ParliamentPhaseView::Enacted {
            issue_id,
            passed_on,
            until,
            modifiers,
        } if *passed_on <= date && date < *until => {
            data["enacted"] = json!(issue_name(opening, issue_id));
            data["until"] = json!(until.to_string());
            data["modifiers"] = json!(modifier_lines(opening, modifiers));
            data["country_name"] = json!(label(opening, tag));
        }
        ParliamentPhaseView::Enacted { .. } | ParliamentPhaseView::Idle => {}
    }
    json_dict(&data)
}

fn issue_name(opening: &OpeningWorld, id: &str) -> String {
    let title = label(opening, id);
    let mut result = title.to_owned();
    for key in title
        .split('$')
        .skip(1)
        .step_by(2)
        .filter(|key| key.starts_with("ESTATE_"))
    {
        if let Some(name) = english(opening, &key.to_ascii_lowercase()) {
            result = result.replace(&format!("${key}$"), name);
        }
    }
    result
}

fn modifier_lines(opening: &OpeningWorld, items: &[ParliamentModifier]) -> String {
    items
        .iter()
        .map(|m| modifier(opening, m))
        .collect::<Vec<_>>()
        .join("\n")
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

// 只为选中的本国省份取报价。总览里的 can_submit 仅表示玩家身份。
fn with_seat<T>(
    session: &AugustusSession,
    province: u32,
    present: impl FnOnce(&ParliamentView, &ParliamentSeatQuoteView) -> Option<T>,
) -> Option<T> {
    let tag = session.player_country.as_deref()?;
    let state = session.world.as_ref()?.state();
    if state.province(province)?.owner.as_deref() != Some(tag) {
        return None;
    }
    let overview = read(session, QueryRequest::Parliament)?;
    let view = current(session, &overview)?;
    if view.eligibility != ParliamentEligibility::Ordinary {
        return None;
    }
    let quote = read(session, QueryRequest::ParliamentSeatQuote { province })?;
    let QueryResponse::ParliamentSeatQuote(q) = quote.as_ref() else {
        return None;
    };
    if q.country != view.country
        || q.province != province
        || q.as_of != view.as_of
        || q.revision != view.revision
        || q.read_only != view.read_only
    {
        return None;
    }
    present(view, q)
}

pub(super) fn seat(session: &AugustusSession, province: u32) -> Option<VarDictionary> {
    let opening = session.world.as_ref()?;
    with_seat(session, province, |view, q| {
        let mut result = seat_preview(opening, view, q)?;
        if let Some(order) = seat_order(session, view, q) {
            result.set("order", &order);
        }
        Some(result)
    })
}

fn seat_preview(
    opening: &OpeningWorld,
    view: &ParliamentView,
    q: &ParliamentSeatQuoteView,
) -> Option<VarDictionary> {
    let province = q.province;
    let seated = view.seats.contains(&province);
    let parliament = name(opening, &view.country);
    let province_name = opening.province_name(province);
    let title = eu4_text(
        opening,
        if seated {
            "SEAT_IN_PARLIAMENT"
        } else {
            "ADD_SEAT_IN_PARLIAMENT_SHORT"
        },
        &[
            ("NAME", if seated { &province_name } else { parliament }),
            ("PARL", parliament),
        ],
    )?;
    let mut lines = vec![seat_totals(opening, view)];
    if !seated {
        if let Some(code) = q.error_code.as_deref() {
            if view.seat_plan_error.as_deref() != Some(code) {
                lines.push(project(code, &[]));
            }
        } else if let (Some(balance), Some(delta), Some(after)) = (
            q.absolutism_milli,
            q.absolutism_delta_milli,
            q.national_bribes_after,
        ) {
            lines.push(
                eu4_text(
                    opening,
                    "ADD_SEAT_PARL_EFFECT",
                    &[("NAME", &province_name), ("PARL", parliament)],
                )?
                .trim()
                .to_owned(),
            );
            lines.push(eu4_text(
                opening,
                "AUG_PARLIAMENT_ABSOLUTISM",
                &[
                    ("VALUE", &tooltip::points_milli(i64::from(balance))),
                    ("DELTA", &tooltip::points_milli(delta)),
                ],
            )?);
            lines.push(
                label(
                    opening,
                    if after {
                        "AUG_PARLIAMENT_NATIONAL_BRIBES"
                    } else {
                        "AUG_PARLIAMENT_LOCAL_BRIBES"
                    },
                )
                .to_owned(),
            );
        }
    }
    if q.read_only {
        lines.push(label(opening, "OBSERVER").to_owned());
    }
    Some(json_dict(&json!({
        "country": view.country,
        "province": province,
        "seated": seated,
        "title": title,
        "detail": lines.join("\n"),
        "read_only": q.read_only
    })))
}

fn seat_order(
    session: &AugustusSession,
    view: &ParliamentView,
    q: &ParliamentSeatQuoteView,
) -> Option<VarDictionary> {
    let expected = q.expected.as_ref()?;
    if q.read_only
        || !q.can_submit
        || view.seats.contains(&q.province)
        || !view.seat_plan.as_ref()?.assignable.contains(&q.province)
        || expected.owner != view.country
        || expected.province != q.province
        || expected.date != view.as_of
        || expected.revision != view.revision
    {
        return None;
    }
    Some(json_dict(&stamped(
        session,
        expected,
        json!({"province_id": q.province}),
    )?))
}

// 使用字符串保存完整凭据，避免 u64、枚举或空值经 Variant 拆装时失真。
pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
) -> Option<Command> {
    if kind != "assign_parliament_seat" {
        return actions::command(session, kind, args);
    }
    let province = u32::try_from(args.get("province_id")?.try_to::<i64>().ok()?).ok()?;
    with_seat(session, province, |view, q| {
        if &seat_order(session, view, q)? != args {
            return None;
        }
        Some(Command::AssignParliamentSeat {
            country: q.country.clone(),
            province,
            expected: q.expected.clone()?,
        })
    })
}
