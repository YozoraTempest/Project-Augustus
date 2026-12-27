// SPDX-License-Identifier: GPL-3.0-only

use super::query_cache::{read, stamped};
use super::*;
use crate::text_role::Role;
use augustus_core::{AdvisorQuote, ModifierKey, ModifierValue, Money};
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

fn order(session: &AugustusSession, q: &AdvisorQuote, kind: &str) -> Option<Value> {
    stamped(session, q, json!({"power":q.power.id(), "id":q.id, "kind":kind}))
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
    if &json_dict(&order(session, q, kind)?) != args {
        return None;
    }
    let country = q.country.clone();
    let expected = q.clone();
    match kind {
        "hire_advisor" if !q.employed && q.can_hire => {
            Some(Command::HireAdvisor { country, expected })
        }
        "dismiss_advisor" if q.employed => Some(Command::DismissAdvisor { country, expected }),
        "remove_advisor_candidate" if q.can_retire => {
            Some(Command::RemoveAdvisorCandidate { country, expected })
        }
        "promote_advisor" if q.can_promote => Some(Command::PromoteAdvisor { country, expected }),
        _ => None,
    }
}

fn effect(w: &OpeningWorld, key: ModifierKey, value: ModifierValue) -> Value {
    let icon = match key {
        ModifierKey::YearlyPrestige => json!("prestige"),
        ModifierKey::LandMoraleModifier => json!("land_morale"),
        ModifierKey::NavalMoraleModifier => json!("naval_morale"),
        ModifierKey::ColonialRange => json!("range"),
        _ => json!(key),
    };
    let (amount, text) = match value {
        ModifierValue::Flat(n) => (n, format!("{:+}", n.normalize())),
        ModifierValue::Permille(n) => (Money::from(n), format!("{:+.1}%", Money::new(n, 1))),
    };
    let text = Role::compare(amount, Money::ZERO, key.lower_is_better(), Role::White).paint(text);
    let title = super::ages::modifier_label(w, key);
    json!({"key":icon, "text":format!("{title}: {text}")})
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
    let monthly = format!("{:.2}¤", q.monthly);
    let salary = match english(w, "COUVIEW_MCOST") {
        Some(unit) => format!("{monthly} {unit}"),
        None => eu4_text(w, "X_PER_MONTH", &[("X", &monthly)])?,
    };
    let age = eu4_text(w, "ADVISOR_DESC", &[("AGE", &q.age.to_string())]).unwrap_or_default();
    let home = if q.location == 0 {
        String::new()
    } else {
        eu4_text(w, "BORN_IN", &[("COUNTRY", &w.province_name(q.location))]).unwrap_or_default()
    };
    let culture = english(w, &q.culture).unwrap_or_default();
    let religion = english(w, &q.religion).unwrap_or_default();
    let heritage = if culture.is_empty() || religion.is_empty() {
        format!("{culture} {religion}").trim().to_owned()
    } else {
        eu4_text(
            w,
            "ADVISOR_CULTURE_RELIGION",
            &[("NAME", name), ("CUL", culture), ("REL", religion)],
        )
        .unwrap_or_else(|| format!("{culture} {religion}"))
    };
    let world = w.state();
    let primary = world.country(&q.country)?.primary_culture.as_deref();
    let culture_frame = if q.culture.is_empty() {
        1
    } else if primary == Some(q.culture.as_str()) {
        5
    } else if q.accepted_culture {
        4
    } else if world.culture_group_of(&q.culture).is_some_and(|group| {
        !group.is_empty() && primary.and_then(|id| world.culture_group_of(id)) == Some(group)
    }) {
        3
    } else {
        2
    };
    let portrait = session
        .surface_details
        .as_ref()
        .and_then(|surface| surface.settlements.styles.get(&q.culture))
        .map(|gfx| format!("GFX_advisor_{gfx}_{}", q.kind))
        .unwrap_or_default();
    let effects: Vec<_> = q
        .modifiers
        .iter()
        .map(|(&k, &v)| effect(w, k, v))
        .collect();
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
    for effect in &effects {
        tip.push('\n');
        tip.push_str(effect["text"].as_str()?);
    }
    for detail in [&age, &home, &heritage] {
        if !detail.is_empty() {
            tip.push('\n');
            tip.push_str(detail);
        }
    }
    let mut item = json!({
        "key":format!("{}:{}",q.power.id(),q.id), "power":q.power.id(),
        "name":name, "role":role, "skill":q.skill, "salary":salary,
        "bonus":Role::Positive.paint(format_args!("+{}", q.skill)), "effects":effects, "age":age, "home":home,
        "heritage":heritage, "religion_frame":w.religion_icon(&q.religion).unwrap_or_default(),
        "culture_frame":culture_frame, "portrait":portrait,
        "sprite":format!("GFX_advisor_{}",q.kind), "title":action, "employed":q.employed
    });
    if !q.employed {
        let price = format!("{}¤", q.hiring.normalize());
        tip.push_str(&format!("\n{}: {price}", label(w, "ONE_TIME_COST")));
        item["price"] = json!(format!("{:.1}¤", q.hiring));
        item["purchase"] =
            json!(english(w, "COUVIEW_PCOST").unwrap_or_else(|| label(w, "ONE_TIME_COST")));
    }
    if q.retirement_enabled {
        let cost = q.hiring.normalize().to_string();
        let size = q.capacity.to_string();
        let fields = [("COST", cost.as_str()), ("SIZE", size.as_str())];
        let reason = if q.can_retire {
            "DISMISS_ADVISOR_INFO"
        } else {
            "DISMISS_ADVISOR_NOT_AFFORD"
        };
        let info = eu4_text(w, reason, &fields)
            .unwrap_or_else(|| format!("{}: {cost}¤", label(w, "DISMISS_ADVISOR")));
        let mut retire = json!({
            "title":label(w, "CONFIRMDISMISSTITLE"),
            "tip":info,
        });
        if q.can_retire {
            retire["order"] = order(session, q, "remove_advisor_candidate")?;
            if let Some(body) = eu4_text(w, "CONFIRMDISMISSDESC", &fields) {
                retire["confirm"] = json!(format!("{identity}\n{body}"));
            }
        }
        item["retire"] = retire;
    }
    if let Some(cost) = q.promotion_cost {
        let cost = cost.normalize().to_string();
        let wage = q
            .promoted_monthly
            .map(|v| v.normalize().to_string())
            .unwrap_or_default();
        let fields = [
            ("PROMOTE_COST", cost.as_str()),
            ("NEW_WAGE_COST", wage.as_str()),
            ("NAME", name),
        ];
        let reason = if q.promoted_monthly.is_none() {
            "CANT_PROMOTE_ADVISOR_MAX_SKILL"
        } else if !q.accepted_culture {
            "CANT_PROMOTE_ADVISOR_WRONG_CULTURE"
        } else if !q.can_promote {
            "CANT_PROMOTE_ADVISOR_NO_FUNDS"
        } else {
            "PROMOTE_ADVISOR"
        };
        let mut promote = json!({
            "title":label(w, "CONFIRM_PROMOTE_ADVISOR_TITLE"),
            "tip":eu4_text(w, reason, &fields).unwrap_or_else(|| format!("{identity}: {cost}¤")),
        });
        if q.can_promote {
            promote["order"] = order(session, q, "promote_advisor")?;
            if let Some(body) = eu4_text(w, "CONFIRM_PROMOTE_ADVISOR", &fields) {
                promote["confirm"] = json!(body);
            }
        }
        item["promote"] = promote;
    }
    tip.push_str(&format!(
        "\n{}: {}¤",
        label(w, "MONTHLY_COST"),
        q.monthly.normalize()
    ));
    if q.employed || q.can_hire {
        let kind = if q.employed {
            "dismiss_advisor"
        } else {
            "hire_advisor"
        };
        item["order"] = order(session, q, kind)?;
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
