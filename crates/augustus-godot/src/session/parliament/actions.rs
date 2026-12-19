// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::ParliamentReward;
use augustus_core::query::{ParliamentBribeView, ParliamentIssueView};

fn issue_order(
    session: &AugustusSession,
    view: &ParliamentView,
    row: &ParliamentIssueView,
) -> Option<Value> {
    let ParliamentPhaseView::Offered { issues, drawn_on } = &view.phase else {
        return None;
    };
    let quote = row.expected.as_ref()?;
    if view.read_only
        || !row.can_submit
        || row.preview.is_none()
        || row.error_code.is_some()
        || !issues.contains(&row.issue_id)
        || quote.issue_id != row.issue_id
        || quote.country != view.country
        || quote.revision != view.revision
        || quote.date != view.as_of
        || quote.drawn_on != *drawn_on
    {
        return None;
    }
    stamped(session, quote, json!({"issue_id": row.issue_id}))
}

fn concession_order(
    session: &AugustusSession,
    view: &ParliamentView,
    province: u32,
    row: &ParliamentBribeView,
) -> Option<Value> {
    let ParliamentPhaseView::Debating {
        issue_id,
        started_on,
        votes,
        ..
    } = &view.phase
    else {
        return None;
    };
    let SeatVote::Opposed { bribe_id: Some(id) } = votes.get(&province)? else {
        return None;
    };
    let quote = row.expected.as_ref()?;
    if view.read_only
        || !row.can_submit
        || row.preview.is_none()
        || row.error_code.is_some()
        || *id != row.bribe_id
        || quote.bribe_id != *id
        || quote.province != province
        || quote.issue_id != *issue_id
        || quote.started_on != *started_on
        || quote.country != view.country
        || quote.revision != view.revision
        || quote.date != view.as_of
    {
        return None;
    }
    stamped(
        session,
        quote,
        json!({"province_id": province, "bribe_id": id}),
    )
}

// 只从当前授权应答构造命令，回传的凭据仅用于核对玩家点击时看到的那份报价。
pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
) -> Option<Command> {
    let response = read(session, QueryRequest::Parliament)?;
    let view = current(session, &response)?;
    if view.eligibility != ParliamentEligibility::Ordinary {
        return None;
    }
    match kind {
        "start_parliament_debate" => {
            let id = args.get("issue_id")?.try_to::<GString>().ok()?.to_string();
            let row = view.issue_quotes.iter().find(|row| row.issue_id == id)?;
            if &json_dict(&issue_order(session, view, row)?) != args {
                return None;
            }
            Some(Command::StartParliamentDebate {
                country: view.country.clone(),
                issue_id: id,
                expected: row.expected.clone()?,
            })
        }
        "concede_parliament_seat" => {
            let province = u32::try_from(args.get("province_id")?.try_to::<i64>().ok()?).ok()?;
            let row = view.debate.as_ref()?.bribes.get(&province)?;
            if &json_dict(&concession_order(session, view, province, row)?) != args {
                return None;
            }
            Some(Command::ConcedeParliamentSeat {
                country: view.country.clone(),
                province,
                bribe_id: row.bribe_id.clone(),
                expected: row.expected.clone()?,
            })
        }
        _ => None,
    }
}

pub(super) fn issue(
    session: &AugustusSession,
    opening: &OpeningWorld,
    view: &ParliamentView,
    row: &ParliamentIssueView,
) -> Value {
    let mut item = json!({"id": row.issue_id, "name": issue_name(opening,&row.issue_id)});
    let mut lines = Vec::new();
    if let Some(code) = &row.error_code {
        lines.push(project(code, &[]));
    }
    if let Some(preview) = &row.preview {
        lines.push(reward(opening, &preview.reward));
        lines.push(text(
            opening,
            "AUG_PARLIAMENT_EARLIEST",
            &[("DATE", &preview.earliest.to_string())],
        ));
        if !row.modifiers.is_empty() {
            lines.push(text(
                opening,
                "PI_GRANTS",
                &[
                    ("DURATION", &preview.effect_years.to_string()),
                    ("MOD", &modifier_lines(opening, &row.modifiers)),
                ],
            ));
        }
    }
    item["effect"] = json!(lines.join("\n"));
    if let Some(order) = issue_order(session, view, row) {
        item["order"] = order;
    }
    item
}

pub(super) fn concession(
    session: &AugustusSession,
    opening: &OpeningWorld,
    view: &ParliamentView,
    province: u32,
    id: &str,
    item: &mut Value,
) {
    let Some(row) = view
        .debate
        .as_ref()
        .and_then(|d| d.bribes.get(&province))
        .filter(|r| r.bribe_id == id)
    else {
        return;
    };
    item["bribe"] = json!(label(opening, id));
    let mut lines = vec![label(opening, id).to_owned()];
    if let Some(code) = &row.error_code {
        lines.push(project(code, &[]));
    }
    if let Some(preview) = &row.preview {
        use augustus_core::ParliamentPayment;
        let (resource, cost) = match preview.payment {
            ParliamentPayment::ReformProgress { cost_milli } => {
                ("AUG_PARLIAMENT_REFORM", cost_milli)
            }
            ParliamentPayment::Prestige { cost_milli } => ("prestige", cost_milli),
        };
        lines.push(text(
            opening,
            "AUG_PARLIAMENT_PAYMENT",
            &[
                ("RESOURCE", label(opening, resource)),
                ("THRESHOLD", &tooltip::points_milli(preview.threshold_milli)),
                ("COST", &tooltip::points_milli(cost)),
                (
                    "BEFORE",
                    &tooltip::points_milli(preview.balance_before_milli),
                ),
                ("AFTER", &tooltip::points_milli(preview.balance_after_milli)),
                (
                    "HALVED",
                    label(opening, if preview.halved { "YES" } else { "NO" }),
                ),
                (
                    "EXPENSIVE",
                    label(opening, if preview.expensive { "YES" } else { "NO" }),
                ),
            ],
        ));
    }
    item["concession"] = json!(lines.join("\n"));
    if let Some(order) = concession_order(session, view, province, row) {
        item["order"] = order;
    }
}

fn text(opening: &OpeningWorld, key: &str, fields: &[(&str, &str)]) -> String {
    tooltip::fill_eu4(label(opening, key), fields)
}

fn reward(opening: &OpeningWorld, value: &ParliamentReward) -> String {
    match value {
        ParliamentReward::ReformProgress { milli } => format!(
            "{}: {}",
            label(opening, "AUG_PARLIAMENT_REFORM"),
            tooltip::points_milli(*milli)
        ),
        ParliamentReward::DipPower { amount } => {
            format!("{}: {amount}", label(opening, "DIP_POWER"))
        }
        ParliamentReward::EstateLoyalty { estate, milli } => text(
            opening,
            "AUG_PARLIAMENT_LOYALTY",
            &[
                ("ESTATE", label(opening, estate)),
                ("VALUE", &tooltip::points_milli(i64::from(*milli))),
            ],
        ),
    }
}

fn percentage(value: Money) -> String {
    value.round_dp(2).normalize().to_string()
}

pub(super) fn debate(opening: &OpeningWorld, view: &ParliamentView, data: &mut Value) {
    let Some(active) = &view.debate else { return };
    data["balances"] = json!(format!(
        "{}: {}\n{}: {}",
        label(opening, "prestige"),
        tooltip::points_milli(i64::from(view.prestige_milli)),
        label(opening, "AUG_PARLIAMENT_REFORM"),
        tooltip::points_milli(view.reform_progress_milli)
    ));
    if let Some(pass) = active.pass_pct {
        data["pass_pct"] = json!(format!("{}%", percentage(pass)));
        data["pass_tip"] = json!(text(
            opening,
            "PARLIAMENT_BACKING_PROG",
            &[
                ("CURR", &data["backing_count"].to_string()),
                ("TOTAL", &view.seat_count.to_string()),
                ("CHANCE", &percentage(pass)),
            ]
        ));
    }
    let mut lines = Vec::new();
    if let Some(date) = active.earliest {
        lines.push(text(
            opening,
            "AUG_PARLIAMENT_EARLIEST",
            &[("DATE", &date.to_string())],
        ));
        if let Some(chance) = view.debate_rules.decision_pct {
            // 最早表决日之前不参加月度结束抽签；提示仍展示生效日期和声明概率。
            let current = if view.as_of < date {
                Money::ZERO
            } else {
                chance
            };
            data["decision_pct"] = json!(format!("{}%", percentage(current)));
            data["decision_tip"] = json!(text(
                opening,
                "AUG_PARLIAMENT_MONTHLY",
                &[("DATE", &date.to_string()), ("CHANCE", &percentage(chance)),]
            ));
        }
    }
    if let Some(passage) = &active.if_passed_today {
        let mut effects = reward(opening, &passage.actual_reward);
        if passage.reward != passage.actual_reward {
            effects.push_str(&text(
                opening,
                "AUG_PARLIAMENT_NOMINAL",
                &[("REWARD", &reward(opening, &passage.reward))],
            ));
        }
        lines.push(text(
            opening,
            "AUG_PARLIAMENT_IF_PASSED",
            &[("REWARD", &effects), ("DATE", &passage.until.to_string())],
        ));
        if !active.modifiers.is_empty() {
            lines.push(modifier_lines(opening, &active.modifiers));
        }
    } else if let Some(code) = &active.passage_error {
        lines.push(project(code, &[]));
    }
    data["preview"] = json!(lines.join("\n"));
}
