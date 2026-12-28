// SPDX-License-Identifier: GPL-3.0-only

use super::{
    query_cache::{read, stamped},
    *,
};
use crate::text_role::Role;
use augustus_core::{
    CelestialBlock, CelestialClause, CelestialDeclaration, CelestialModifier, CelestialReformQuote,
    CelestialScope, CelestialSource, ModifierSource, StrengthenResource as Resource,
    query::{CelestialIncome, CelestialSeatView, CelestialView, QueryRequest, QueryResponse},
    script::{Evaluator, ScopeContext, TriBool},
};
use tooltip::{english, eu4_text, label};

fn current<'a>(
    session: &AugustusSession,
    response: &'a QueryResponse,
) -> Option<&'a CelestialView> {
    let QueryResponse::Celestial(view) = response else {
        return None;
    };
    let country = session.player_country.as_deref()?;
    if let Some(room) = &session.room
        && !room.observer
        && room.controlled_country.as_deref() != Some(country)
    {
        return None;
    }
    (view.focus == country
        && view.as_of == session.world_date(session.world.as_ref()?)
        && view.read_only == session.room.as_ref().is_some_and(|r| r.observer)
        && !(view.read_only && view.private.is_some()))
    .then_some(view)
}

fn reform_order(
    session: &AugustusSession,
    view: &CelestialView,
    id: &str,
    q: &CelestialReformQuote,
) -> Option<Value> {
    if !matches!(&view.seat, CelestialSeatView::Held { holder, .. } if holder == &view.focus)
        || q.country != view.focus
        || q.date != view.as_of
        || q.reform_id != id
    {
        return None;
    }
    stamped(session, q, json!({"id":id}))
}

pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
) -> Option<Command> {
    let response = read(session, QueryRequest::Celestial)?;
    let view = current(session, &response)?;
    let private = view.private.as_ref()?;
    let country = view.focus.clone();
    match kind {
        "enact_celestial_reform" => {
            let id = args.get("id")?.try_to::<GString>().ok()?.to_string();
            let expected = private.reforms.get(&id)?.as_ref().ok()?;
            (&json_dict(&reform_order(session, view, &id, expected)?) == args).then(|| {
                Command::EnactCelestialReform {
                    country,
                    expected: expected.clone(),
                }
            })
        }
        "enact_celestial_decree" => {
            let id = args.get("id")?.try_to::<GString>().ok()?.to_string();
            let expected = private.decrees.get(&id)?.as_ref().ok()?;
            (expected.country == country
                && expected.date == view.as_of
                && expected.decree_id == id
                && &json_dict(&stamped(session, expected, json!({"id":id}))?) == args)
                .then(|| Command::EnactCelestialDecree {
                    country,
                    expected: expected.clone(),
                })
        }
        "strengthen_government" => {
            let expected = private.strengthen.as_ref().ok()?;
            if expected.country != country
                || expected.date != view.as_of
                || &json_dict(&stamped(session, expected, json!({}))?) != args
            {
                return None;
            }
            let expected = expected.clone();
            Some(if expected.resource == Resource::RevolutionaryZeal {
                Command::StrengthenRevolutionaryZeal { country, expected }
            } else {
                Command::StrengthenGovernment { country, expected }
            })
        }
        _ => None,
    }
}

fn reason(w: &OpeningWorld, tag: &str, block: CelestialBlock) -> String {
    player_command(
        w,
        tag,
        &CommandSubject::None,
        &augustus_core::CommandError::Celestial(block),
    )
}

fn monthly(w: &OpeningWorld, amount: &str) -> String {
    eu4_text(w, "X_PER_MONTH", &[("X", amount)])
        .unwrap_or_else(|| format!("{amount} {}", label(w, "AUG_CELESTIAL_MONTH")))
}

fn income(w: &OpeningWorld, account: &CelestialIncome) -> String {
    let describe = |entry: &augustus_core::query::CelestialStatement| {
        let mut text = format!("{:+.3}", entry.credited);
        for item in &entry.sources {
            let name = match &item.source {
                CelestialSource::PositiveStability => label(w, "positive_stability"),
                CelestialSource::ProsperousStates => label(w, "prosperity"),
                CelestialSource::DevastatedDevelopment => label(w, "devastation"),
                CelestialSource::LoanGroups => label(w, "AUG_CELESTIAL_LOANS"),
                CelestialSource::TributaryDevelopment => label(w, "AUG_CELESTIAL_TRIBUTARY"),
                CelestialSource::Modifier(ModifierSource::Advisor { .. }) => {
                    label(w, "EXPENSECOURT")
                }
                CelestialSource::Modifier(ModifierSource::CelestialDecree { decree_id }) => {
                    label(w, decree_id)
                }
                CelestialSource::Modifier(ModifierSource::Celestial { id })
                    if id == "base_values" =>
                {
                    label(w, "AUG_CELESTIAL_BASE")
                }
                CelestialSource::Modifier(
                    ModifierSource::Celestial { id } | ModifierSource::TimedModifier { id },
                ) => english(w, id).unwrap_or_else(|| label(w, "AUG_CELESTIAL_MODIFIER")),
                _ => label(w, "AUG_CELESTIAL_MODIFIER"),
            };
            let amount = format!("{:+}", item.amount().normalize());
            let rate = if item.yearly {
                format!("{amount} {}", label(w, "AUG_CELESTIAL_YEAR"))
            } else {
                monthly(w, &amount)
            };
            text.push_str(&format!("\n  {name} {rate}"));
        }
        text
    };
    let last = account
        .last
        .as_ref()
        .map(describe)
        .unwrap_or_else(|| "—".into());
    let next = account
        .next
        .as_ref()
        .map(describe)
        .unwrap_or_else(|| "—".into());
    eu4_text(
        w,
        "AUG_CELESTIAL_INCOME",
        &[("LAST", &last), ("NEXT", &next)],
    )
    .unwrap_or_default()
}

fn title(w: &OpeningWorld, id: &str) -> String {
    english(w, &format!("{id}_title"))
        .or_else(|| english(w, id))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| label(w, "AUG_CELESTIAL_UNKNOWN"))
        .to_owned()
}

fn reform_effects(w: &OpeningWorld, d: &CelestialDeclaration) -> String {
    d.clauses
        .iter()
        .filter_map(|clause| match clause {
            CelestialClause::Modifier {
                scope: CelestialScope::Emperor,
                value: CelestialModifier::Mapped(key, amount),
            } => Some(tooltip::modifier_line(w, *key, *amount)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn reform_row(
    session: &AugustusSession,
    w: &OpeningWorld,
    view: &CelestialView,
    d: &CelestialDeclaration,
) -> Value {
    let name = title(w, &d.id);
    let mut row = json!({"id":d.id,"title":name,"tip":label(w,"AUG_CELESTIAL_DISABLED")});
    let Some(quote) = view.private.as_ref().and_then(|p| p.reforms.get(&d.id)) else {
        return row;
    };
    match quote {
        Err(block) => {
            let mut text = reason(w, &view.focus, *block);
            if *block == CelestialBlock::AlreadyPassed {
                row["enacted"] = json!(true);
                text.push_str(&format!("\n{}", reform_effects(w, d)));
            } else if *block == CelestialBlock::ReformConflict {
                row["conflict"] = json!(true);
            }
            row["tip"] = json!(text);
        }
        Ok(q) => {
            let Some(order) = reform_order(session, view, &d.id, q) else {
                return row;
            };
            let minimum = tooltip::fill_eu4(
                label(w, "CELESTIAL_DECISION_MINIMUM_TO_ENACT"),
                &[("MINVALUE", &q.min_mandate.normalize().to_string())],
            );
            let cost = tooltip::fill_eu4(
                label(w, "ENACT_REFORM_COST_DESC"),
                &[
                    ("STABILITY", &q.stability_cost.to_string()),
                    ("MANDATE", &q.cost.normalize().to_string()),
                    ("EFFECTS", &reform_effects(w, d)),
                ],
            );
            let text = format!(
                "{minimum}\n{}: {} → {}\n{}: {} → {}\n{cost}",
                label(w, "CELESTIAL_MANDATE"),
                q.mandate.normalize(),
                q.mandate_after.normalize(),
                label(w, "stability"),
                q.stability,
                q.stability_after
            );
            let prompt = tooltip::fill_eu4(
                label(w, "ARE_YOU_SURE_PASS_REFORM"),
                &[("REFORMTITLE", &name)],
            );
            row["confirm"] = json!(format!("{}\n{text}", prompt.trim()));
            row["tip"] = json!(text);
            row["order"] = order;
        }
    }
    row
}

pub(super) fn overview(session: &AugustusSession, details: bool) -> Option<VarDictionary> {
    let w = session.world.as_ref()?;
    let response = read(session, QueryRequest::Celestial)?;
    let view = current(session, &response)?;
    let mut result =
        json!({"focus":view.focus,"read_only":view.read_only,"date":view.as_of.to_string()});
    if let Some(private) = &view.private
        && let Some(balance) = private.meritocracy
    {
        result["meritocracy"] = json!(balance.normalize().to_string());
        if let Some(month) = &private.meritocracy_income {
            result["merit_tip"] = json!(format!(
                "{}: {}\n{}",
                label(w, "meritocracy"),
                balance.normalize(),
                income(w, month)
            ));
        }
    }
    if let Some(private) = &view.private
        && private.strengthen != Err(CelestialBlock::NoMeritocracy)
    {
        let mut action = json!({"title":label(w,"STRENGTHEN_GOVERNMENT")});
        match (&private.strengthen, private.revolutionary_zeal) {
            (Ok(q), _) => {
                let cost = q.cost.to_string();
                let gain = q.gain.normalize().to_string();
                let tip = if q.resource == Resource::RevolutionaryZeal
                    && let Some(payment) =
                        eu4_text(w, "MIL_POWER_COST_EFFECT", &[("AMOUNT", &cost)])
                    && let Some(effect) = eu4_text(w, "COUNTRY_ZEAL_GAIN", &[("ZEAL", &gain)])
                {
                    format!("{}\n{effect}", payment.trim_end())
                } else {
                    let (key, resource) = match q.resource {
                        Resource::Legitimacy => ("STR_LEGITIMACY", "legitimacy"),
                        Resource::RepublicanTradition => ("STR_REPUBLIC", "republican_tradition"),
                        Resource::Devotion => ("STR_DEVOITION", "devotion"),
                        Resource::HordeUnity => ("STR_HORDE_UNITY", "horde_unity"),
                        Resource::Meritocracy => ("STR_MERITOCRACY", "meritocracy"),
                        Resource::RevolutionaryZeal => {
                            ("COUNTRY_ZEAL_GAIN", "COUNTRY_REVOLUTIONARY_ZEAL_MODIFIER")
                        }
                    };
                    let effect = eu4_text(w, key, &[("VAL", &gain), ("ZEAL", &gain)])
                        .unwrap_or_else(|| format!("+{gain} {}", label(w, resource)));
                    let values = [("COST", cost.as_str()), ("EFFECT", effect.as_str())];
                    eu4_text(w, "STR_GOV_DO_IT", &values)
                        .or_else(|| eu4_text(w, "AUG_CELESTIAL_STRENGTHEN", &values))?
                };
                action["tip"] = json!(tip);
                action["order"] = stamped(session, q, json!({}))?;
            }
            (
                Err(CelestialBlock::FullGovernmentResource(Resource::RevolutionaryZeal)),
                Some(zeal),
            ) => {
                action["tip"] = json!(format!(
                    "{}: {}",
                    label(w, "MODIFIER_MAX_REVOLUTIONARY_ZEAL"),
                    tooltip::points_milli(zeal.0.into())
                ));
            }
            (Err(block), _) => {
                let hint = private.shortfall.as_ref().and_then(|s| {
                    eu4_text(
                        w,
                        "STR_GOV_NO_POINTS",
                        &[
                            ("COST", &s.cost.to_string()),
                            ("VAL", &s.military_power.to_string()),
                        ],
                    )
                });
                action["tip"] = json!(hint.unwrap_or_else(|| reason(w, &view.focus, *block)));
            }
        }
        result["strengthen"] = action;
    }
    if let CelestialSeatView::Held {
        holder,
        mandate,
        decree,
        tributaries,
    } = &view.seat
    {
        result["holder"] = json!(holder);
        result["title"] = json!(label(w, "CELESTIAL_CELESTIAL"));
        result["mandate"] = json!(format!("{mandate:.2}"));
        if details {
            let state = w.state();
            // 单机用完整朝廷名单；联机继续使用服务器裁剪后的关系和收入。
            let local = session.room.is_none();
            let monarch = state
                .country(holder)
                .and_then(|country| country.monarch.as_ref())
                .map(|monarch| match monarch.dynasty.as_deref() {
                    Some(dynasty) if !dynasty.is_empty() => format!("{} {dynasty}", monarch.name),
                    _ => monarch.name.clone(),
                })
                .unwrap_or_else(|| w.display_name(holder));
            result["emperor"] = json!(
                eu4_text(w, "CELESTIAL_EMPEROR", &[("EMPERORNAME", &monarch)]).unwrap_or(monarch)
            );
            let shields: Vec<_> = if local {
                state.direct_tributaries(holder).collect()
            } else {
                tributaries.iter().map(String::as_str).collect()
            };
            result["tributes"] = json!(
                eu4_text(
                    w,
                    "CELESTIAL_TRIBUTARIES",
                    &[("NUM", &shields.len().to_string())]
                )
                .unwrap_or_default()
            );
            result["shields"] = Value::Array(
                shields
                    .into_iter()
                    .map(|tag| json!({"id":tag,"name":w.display_name(tag)}))
                    .collect(),
            );
            let private_month = view
                .private
                .as_ref()
                .and_then(|p| p.mandate_income.as_ref());
            if let Some(month) = private_month {
                result["mandate_tip"] = json!(income(w, month));
            }
            let projected = private_month
                .and_then(|month| month.next.as_ref())
                .map(|next| next.credited)
                .or_else(|| {
                    local
                        .then(|| state.next_mandate_month())
                        .flatten()
                        .map(|next| next.credited)
                });
            if let Some(value) = projected {
                result["growth"] = json!(
                    Role::compare(value, Money::ZERO, false, Role::Plain)
                        .paint(format_args!("{value:+.2}"))
                );
            }
            if local
                && view.focus != *holder
                && let Some(balance) = state.meritocracy(holder)
            {
                result["meritocracy"] = json!(format!("{balance:.0}"));
            }
            let rules = &state.script_catalog().celestial_rules;
            let disabled = label(w, "AUG_CELESTIAL_DISABLED");
            result["reforms"] = Value::Array(
                rules
                    .reforms
                    .iter()
                    .map(|d| reform_row(session, w, view, d))
                    .collect(),
            );
            let mut rows = Vec::new();
            let humans = [view.focus.as_str()];
            let holder_eval = (local && view.focus != *holder)
                .then(|| Evaluator::new(state, view.as_of, Some(&humans)));
            let holder_scope = ScopeContext::country(holder);
            for d in &rules.decrees {
                let active = decree.as_ref().filter(|a| a.decree_id == d.id);
                if active.is_none()
                    && holder_eval.as_ref().is_some_and(|eval| {
                        d.clauses.iter().any(|clause| {
                            matches!(clause,
                            CelestialClause::Potential(expr)
                                if eval.eval_tri(&holder_scope, expr) == TriBool::False)
                        })
                    })
                {
                    continue;
                }
                if view.focus == *holder
                    && view
                        .private
                        .as_ref()
                        .is_some_and(|p| !p.decrees.contains_key(&d.id))
                {
                    continue;
                }
                let mut row = json!({"id":d.id,"title":title(w,&d.id),"tip":disabled});
                let expiry = |date: GameDate| {
                    let formatted = date.to_string();
                    let args = [("DATE", formatted.as_str())];
                    eu4_text(w, "EXPIRES_ON", &args)
                        .or_else(|| eu4_text(w, "AUG_CELESTIAL_EXPIRY", &args))
                        .unwrap_or_default()
                };
                if let Some(active) = active {
                    row["active"] = json!(true);
                    row["tip"] = json!(expiry(active.expires_on));
                } else if let Some(quote) = view.private.as_ref().and_then(|p| p.decrees.get(&d.id))
                {
                    match quote {
                        Ok(q) => {
                            row["order"] = stamped(session, q, json!({"id":d.id}))?;
                            row["tip"] = json!(eu4_text(
                                w,
                                "AUG_CELESTIAL_COST",
                                &[
                                    ("RESOURCE", label(w, "meritocracy")),
                                    ("BALANCE", &q.meritocracy.normalize().to_string()),
                                    ("COST", &q.cost.normalize().to_string()),
                                    ("UNTIL", &expiry(q.expires_on))
                                ]
                            )?);
                        }
                        Err(block) => row["tip"] = json!(reason(w, &view.focus, *block)),
                    }
                }
                if row.get("order").is_some() || row.get("active").is_some() {
                    let mut text = row["tip"].as_str()?.to_owned();
                    for c in &d.clauses {
                        if let CelestialClause::Modifier { value, .. } = c {
                            let line = match value {
                                CelestialModifier::Mapped(k, v) => {
                                    tooltip::modifier_line(w, *k, *v)
                                }
                                CelestialModifier::MonthlyMandate(n) => format!(
                                    "{} {}",
                                    label(w, "CELESTIAL_MANDATE"),
                                    monthly(w, &format!("{:+}", n.normalize()))
                                ),
                                _ => continue,
                            };
                            text.push_str(&format!("\n{line}"));
                        }
                    }
                    if row.get("order").is_some()
                        && let Some(prompt) = eu4_text(
                            w,
                            "ARE_YOU_SURE_PASS_DECREE",
                            &[("TITLE", row["title"].as_str()?)],
                        )
                    {
                        row["confirm"] = json!(format!(
                            "{}
{text}",
                            prompt.trim()
                        ));
                    }
                    row["tip"] = json!(text);
                }
                rows.push(row);
            }
            result["decrees"] = Value::Array(rows);
        }
    }
    Some(json_dict(&result))
}
