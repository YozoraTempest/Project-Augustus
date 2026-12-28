// SPDX-License-Identifier: GPL-3.0-only
use super::{
    query_cache::{read, stamped},
    *,
};
use augustus_core::{
    AspectChange,
    query::{QueryRequest as Q, QueryResponse as Reply},
};

struct Panel<'a> {
    session: &'a AugustusSession,
    opening: &'a OpeningWorld,
    country: String,
    government: bool,
    rows: Vec<Value>,
    commands: Vec<(Value, Command)>,
}
impl Panel<'_> {
    fn loc(&self, key: &str) -> String {
        tooltip::english(self.opening, key)
            .unwrap_or(key)
            .to_owned()
    }
    fn action(
        &mut self,
        title: String,
        icon: &str,
        cost: String,
        reason: Option<String>,
        tip: String,
        command: Option<Command>,
    ) {
        let mut item = json!({
            "title":title, "icon":icon, "cost":cost,
            "reason":reason.as_deref().unwrap_or(""), "tip":tip,
            "version":self.session.get_world_revision(),
        });
        if reason.is_none()
            && let Some(cmd) = command
            && let Some(args) = stamped(self.session, &cmd, json!({"government":self.government}))
        {
            item["order"] = args.clone();
            self.commands.push((args, cmd));
        }
        self.rows.push(item)
    }
    fn religion(&mut self) -> Option<()> {
        let response = read(self.session, Q::FaithResources)?;
        let Reply::FaithResources(v) = response.as_ref() else {
            return None;
        };
        let country = self.country.clone();
        if v.country != country {
            return None;
        }
        let title = self.loc(v.religion.as_deref().unwrap_or_default());
        let tolerance = v
            .tolerance
            .map(|n| n.map_or_else(|| "–".to_owned(), |m| m.to_string()))
            .join(" / ");
        let missionaries = v
            .missionaries
            .map_or_else(|| "–".to_owned(), |(cap, used)| format!("{used}/{cap}"));
        self.rows.push(json!({"title":title,"value":v.unity_permille,"max":1000,"tip":format!("Unity · Tolerance (true faith / heretics / heathens) {tolerance}\nMissionaries {missionaries}"),"version":v.revision}));
        if let Some(r) = &v.resource {
            let mut lines = vec![];
            if let Some(m) = &v.monthly {
                lines.push(format!(
                    "Monthly {:+.3}   Upkeep {:.3}",
                    units(m.gross_income_micro),
                    units(m.renewal_paid_micro)
                ));
                let entries = m
                    .sources
                    .iter()
                    .map(|source| augustus_core::ModifierEntry {
                        scope: augustus_core::ModifierScope::Country,
                        source: source.source.clone(),
                        value: augustus_core::ModifierValue::Flat(augustus_core::Money::new(
                            source.amount_micro,
                            6,
                        )),
                    })
                    .collect();
                lines.push(tooltip::details(
                    self.opening,
                    augustus_core::ModifierBreakdown {
                        entries,
                        ..Default::default()
                    },
                    "",
                ));
            }
            self.rows.push(json!({"title":self.loc(r.kind.as_str()),"resource":r.kind.as_str(),"min":r.min_micro,"value":r.value_micro,"max":r.max_micro,"scale":1000000,"tip":lines.join("\n"),"version":r.revision}));
        }
        for row in &v.aspects {
            let (icon, title) = match &row.action {
                AspectChange::Add(id) => (id, self.loc(id)),
                AspectChange::Remove(id) => (id, format!("− {}", self.loc(id))),
                AspectChange::Replace { old, new } => {
                    (new, format!("{} → {}", self.loc(old), self.loc(new)))
                }
                AspectChange::Unlock(_) => continue,
            };
            self.action(
                title,
                icon,
                format!("{}", units(row.cost_micro)),
                row.block.map(|b| b.to_string()),
                format!(
                    "{}\n{}\n{} days",
                    row.modifiers
                        .iter()
                        .map(|&(k, v)| tooltip::modifier_line(self.opening, k, v))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    self.loc(&format!("desc_{icon}")),
                    row.buff_days
                ),
                v.can_submit.then(|| Command::ChangeChurchAspect {
                    country: country.clone(),
                    action: row.action.clone(),
                    revision: v.revision,
                }),
            )
        }
        for row in &v.focuses {
            self.action(
                self.loc(&row.id),
                &row.id,
                row.cost_micro
                    .map(|m| units(m).to_string())
                    .unwrap_or_default(),
                row.block.map(|b| b.to_string()),
                self.loc(&format!("{}_desc", row.id)),
                row.expected
                    .clone()
                    .map(|expected| Command::SetFervorFocus {
                        country: country.clone(),
                        focus_id: row.id.clone(),
                        active: !row.active,
                        expected,
                    }),
            )
        }
        if v.religion.as_deref() == Some("catholic")
            && let Some(reply) = read(self.session, Q::PapacyOverview)
            && let Reply::PapacyOverview(p) = reply.as_ref()
            && p.own_is_catholic
        {
            self.rows.push(json!({"title":self.loc("PAPAL_INFLUENCE"),"value":p.own_influence_milli,"max":self.opening.state().papacy_rules().max_papal_influence_milli,"scale":1000,"tip":p.own_influence_breakdown.iter().map(|e|format!("{} {:+.3}",self.loc(&e.desc_key),e.value_milli as f64/1000.)).collect::<Vec<_>>().join("\n")}));
        }
        for row in &v.conversions {
            let province = row.province;
            let active = row.progress.is_some();
            let title = format!(
                "{} · {}",
                self.loc(&format!("PROV{province}")),
                self.loc(&row.religion)
            );
            let cost = row
                .progress
                .map(|p| format!("Cancel · {}%", p / 10))
                .or_else(|| row.cost.map(|c| c.to_string()))
                .unwrap_or_default();
            self.action(
                title,
                "missionary",
                cost,
                row.block.clone(),
                format!(
                    "Tolerance {}",
                    row.tolerance.map(|m| m.to_string()).unwrap_or_default()
                ),
                v.can_submit.then(|| {
                    if active {
                        Command::CancelConversion {
                            country: country.clone(),
                            province,
                        }
                    } else {
                        Command::StartConversion {
                            country: country.clone(),
                            province,
                        }
                    }
                }),
            )
        }
        Some(())
    }
    fn government(&mut self) -> Option<()> {
        let response = read(self.session, Q::GovernmentMechanics)?;
        let Reply::GovernmentMechanics(v) = response.as_ref() else {
            return None;
        };
        let country = self.country.clone();
        if v.country != country {
            return None;
        }
        for m in &v.mechanics {
            for p in &m.powers {
                let tip=p.monthly.as_ref().map(|s|format!("Monthly {:+.3}\nBase {:+.3}   Ruler {:+.3}   Development {:+.3}   Other {:+.3}",units(s.monthly_micro),units(s.base_micro),units(s.ruler_micro),units(s.development_micro),units(s.monthly_sources_micro))).unwrap_or_default();
                self.rows.push(json!({"title":self.loc(&p.name_key),"value":p.value_milli,"min":p.min_milli,"max":p.max_milli,"scale":1000,"tip":tip}));
            }
            for a in &m.interactions {
                let ready = a
                    .ready_on
                    .or(a.group_ready_on)
                    .map(|date| date.to_string())
                    .unwrap_or_default();
                self.action(
                    self.loc(&a.name_key),
                    a.icon.as_deref().unwrap_or(&a.id),
                    self.opening
                        .state()
                        .government_rules()
                        .mechanic(&m.id)
                        .and_then(|def| def.interactions.iter().find(|item| item.id == a.id))
                        .and_then(|def| def.military_purchase(&m.id))
                        .map(|(mil, gain)| format!("{mil} MIL → +{}", gain as f64 / 1000.))
                        .or_else(|| {
                            a.cost_milli.map(|v| {
                                format!(
                                    "{} {}",
                                    v as f64 / 1000.,
                                    a.cost_type.as_deref().unwrap_or_default()
                                )
                            })
                        })
                        .unwrap_or_default(),
                    a.block.map(|b| b.error_code().to_owned()),
                    format!("{}\n{ready}", self.loc(&a.desc_key)),
                    a.expected.clone().filter(|_| a.can_submit).map(|expected| {
                        Command::UseGovernmentInteraction {
                            country: country.clone(),
                            mechanic_id: m.id.clone(),
                            interaction_id: a.id.clone(),
                            expected,
                        }
                    }),
                )
            }
        }
        if let Some(reply) = read(self.session, Q::Policies)
            && let Reply::Policies(p) = reply.as_ref()
            && p.country == country
        {
            for a in p.policies.iter().filter(|a| a.active || a.executable) {
                let action = if a.active { &a.disable } else { &a.enable };
                let mut lines = a
                    .modifiers
                    .iter()
                    .filter_map(|m| {
                        let amount = match m.value? {
                            augustus_core::ModifierValue::Flat(v) => format!("{v:+}"),
                            augustus_core::ModifierValue::Permille(v) => {
                                format!("{:+.1}%", v as f64 / 10.)
                            }
                        };
                        Some(format!("{} {amount}", self.loc(&m.key)))
                    })
                    .collect::<Vec<_>>();
                if let Some(date) = a.earliest_revoke_on {
                    lines.push(date.to_string());
                }
                if let Some(q) = &action.expected {
                    lines.push(format!("{} / month  {}", q.monthly_after, q.power.id()));
                }
                self.action(
                    self.loc(&a.id),
                    &a.id,
                    if a.active { "−" } else { "+" }.into(),
                    action.error_code.clone(),
                    lines.join("\n"),
                    action
                        .expected
                        .clone()
                        .filter(|_| action.can_submit)
                        .map(|expected| Command::SetPolicy {
                            country: country.clone(),
                            policy_id: a.id.clone(),
                            active: !a.active,
                            expected,
                        }),
                );
            }
        }
        Some(())
    }
}
fn units(micro: i64) -> f64 {
    micro as f64 / 1_000_000.
}
fn panel(session: &AugustusSession, government: bool) -> Option<Panel<'_>> {
    let country = session.player_country.clone()?;
    if session
        .room
        .as_ref()
        .is_some_and(|r| !r.observer && r.controlled_country.as_ref() != Some(&country))
    {
        return None;
    }
    let mut p = Panel {
        session,
        opening: session.world.as_ref()?,
        country,
        government,
        rows: vec![],
        commands: vec![],
    };
    if government {
        p.government()?
    } else {
        p.religion()?
    }
    Some(p)
}
pub(super) fn overview(session: &AugustusSession, government: bool) -> VarDictionary {
    panel(session, government)
        .map(|p| json_dict(&json!({"rows":p.rows,"version":session.get_world_revision()})))
        .unwrap_or_default()
}
pub(super) fn command(session: &AugustusSession, args: &VarDictionary) -> Option<Command> {
    if session.room.as_ref().is_some_and(|r| r.observer) {
        return None;
    }
    let government = args.get("government")?.try_to::<bool>().ok()?;
    panel(session, government)?
        .commands
        .into_iter()
        .find_map(|(order, cmd)| (&json_dict(&order) == args).then_some(cmd))
}
