// SPDX-License-Identifier: GPL-3.0-only

use super::query_cache::{read, stamped};
use super::*;
use augustus_core::AdvisorQuote;
use tooltip::{english, eu4_text, label};

fn current(session: &AugustusSession) -> Option<Arc<QueryResponse>> {
    session.simulation.as_ref()?;
    let country = session.player_country.as_deref()?;
    if let Some(room) = &session.room
        && (room.observer || room.controlled_country.as_deref() != Some(country))
    {
        return None;
    }
    let date = session.world_date(session.world.as_ref()?);
    let response = read(session, QueryRequest::Advisors)?;
    let QueryResponse::Advisors(quotes) = response.as_ref() else {
        return None;
    };
    quotes
        .iter()
        .all(|q| q.country == country && q.date == date)
        .then_some(response)
}

fn order(session: &AugustusSession, q: &AdvisorQuote) -> Option<Value> {
    stamped(session, q, json!({"power":q.power.id(), "id":q.id}))
}

pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
) -> Option<Command> {
    let response = current(session)?;
    let QueryResponse::Advisors(quotes) = response.as_ref() else {
        return None;
    };
    let power = args.get("power")?.try_to::<GString>().ok()?.to_string();
    let id = u32::try_from(args.get("id")?.try_to::<i64>().ok()?).ok()?;
    let q = quotes
        .iter()
        .find(|q| q.power.id() == power && q.id == id)?;
    // 只接受点击时的完整报价，包括席位、日期、人员修订、费用和任职状态。
    if &json_dict(&order(session, q)?) != args {
        return None;
    }
    let country = q.country.clone();
    let expected = q.clone();
    match kind {
        "hire_advisor" if !q.employed && q.can_hire => {
            Some(Command::HireAdvisor { country, expected })
        }
        "dismiss_advisor" if q.employed => Some(Command::DismissAdvisor { country, expected }),
        _ => None,
    }
}

fn row(
    session: &AugustusSession,
    w: &OpeningWorld,
    q: &AdvisorQuote,
    occupied: bool,
) -> Option<Value> {
    let role = english(w, &q.kind)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| label(w, "ADVISOR"));
    let name = q
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(role);
    let category = label(
        w,
        match q.power {
            augustus_core::MonarchPowerKind::Adm => "MON_ADM_LONG",
            augustus_core::MonarchPowerKind::Dip => "MON_DIP_LONG",
            augustus_core::MonarchPowerKind::Mil => "MON_MIL_LONG",
        },
    );
    let monthly = format!("{}¤", q.monthly.normalize());
    let salary = eu4_text(w, "X_PER_MONTH", &[("X", &monthly)])?;
    let action = label(
        w,
        if q.employed {
            "ADVISOR_FIRE"
        } else {
            "RECRUIT_ADVISOR"
        },
    );
    let identity = if name == role {
        role.to_owned()
    } else {
        format!("{name} ({role})")
    };
    let mut tip = format!(
        "{identity}\n{category} · {}: {}",
        label(w, "LEDGER_SKILL"),
        q.skill
    );
    let mut item = json!({
        "key":format!("{}:{}",q.power.id(),q.id), "power":q.power.id(),
        "name":name, "role":role, "skill":q.skill, "salary":salary,
        "sprite":format!("GFX_advisor_{}",q.kind), "title":action, "employed":q.employed
    });
    if !q.employed {
        let price = format!("{}¤", q.hiring.normalize());
        tip.push_str(&format!("\n{}: {price}", label(w, "ONE_TIME_COST")));
        item["price"] = json!(price);
    }
    tip.push_str(&format!("\n{}: {monthly}", label(w, "MONTHLY_COST")));
    if q.employed || q.can_hire {
        item["order"] = order(session, q)?;
    } else {
        let reason = if occupied {
            "AUG_ADVISOR_OCCUPIED"
        } else {
            "CANNOT_AFFORD"
        };
        tip.push_str(&format!("\n{}", label(w, reason)));
    }
    item["tip"] = json!(tip);
    Some(item)
}

pub(super) fn overview(session: &AugustusSession) -> Option<VarDictionary> {
    let response = current(session)?;
    let QueryResponse::Advisors(quotes) = response.as_ref() else {
        return None;
    };
    let w = session.world.as_ref()?;
    let occupied: Vec<_> = quotes
        .iter()
        .filter(|q| q.employed)
        .map(|q| q.power)
        .collect();
    let rows = quotes
        .iter()
        .map(|q| row(session, w, q, occupied.contains(&q.power)))
        .collect::<Option<Vec<_>>>()?;
    Some(json_dict(&json!({
        "country":session.player_country, "epoch":session.get_ui_read_version().get("epoch")?.try_to::<i64>().ok()?,
        "rows": rows, "empty":label(w,"NO_ADVISOR"), "select":label(w,"SELECT_ADVISOR"),
        "none":label(w,"NO_ADVISORS")
    })))
}
