// SPDX-License-Identifier: GPL-3.0-only

//! Shared JSON vocabulary for live and headless game sessions.

use super::{
    DebugContext, DebugError, DebugOutcome, MAX_ADVANCE_DAYS, execute_debug, parse_console_line,
};
use crate::{
    CommandOutcome, EventSink, EventType, ModifierKey, PeaceAiDecision, Simulation,
    SimulationEvent, WarAiDecision, World,
};
use command_args::Args;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub mod command_args;
mod console;
mod legal;
pub mod state_reports;
use state_reports as report;

const HISTORY: usize = 512;

pub type Result<T = Value> = std::result::Result<T, Failure>;

#[derive(Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    pub fn new(code: &'static str, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
        }
    }

    pub fn not_started() -> Self {
        Self::new("session.not_started", "Start a game session first")
    }
}

#[derive(Serialize)]
pub struct Reply {
    pub data: Value,
    #[serde(rename = "events_delta")]
    pub events: Vec<SimulationEvent>,
}

impl From<Value> for Reply {
    fn from(data: Value) -> Self {
        Self {
            data,
            events: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct AiRecord {
    seq: u64,
    #[serde(flatten)]
    decision: AiDecision,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "phase", content = "decision", rename_all = "snake_case")]
enum AiDecision {
    Peace(PeaceAiDecision),
    War(WarAiDecision),
}

impl AiDecision {
    fn country(&self) -> &str {
        match self {
            Self::Peace(decision) => &decision.country,
            Self::War(decision) => &decision.country,
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct SessionEvents {
    pub events: EventSink,
    decisions: VecDeque<AiRecord>,
    pub ai_seq: u64,
}

impl SessionEvents {
    pub fn execute(
        &mut self,
        world: &mut World,
        simulation: &Simulation,
        player: Option<&str>,
        kind: &str,
        args: &Map<String, Value>,
    ) -> Result<Reply> {
        let actor = current_player(player)?;
        let command = command_args::decode(kind, args, actor)?;
        let vis = world.visibility_for(Some(actor));
        if matches!(&command,crate::Command::DynasticAction{target,..} if !world.owned_land_provinces(target).any(|id|vis.get(id as usize).is_some_and(|v|*v>0)))
            || !command.rivalry_targets_visible(|t| {
                world
                    .owned_land_provinces(t)
                    .any(|id| vis.get(id as usize).is_some_and(|v| *v > 0))
            })
            || !world.commerce_order_visible(actor, &vis, simulation.clock().date(), &command)
            || !command.administration_targets_visible(|id| {
                vis.get(id as usize).is_some_and(|&v| v > 0)
                    && world
                        .province(id)
                        .is_some_and(|p| p.owner.as_deref() == Some(actor))
            })
        {
            return Err(Failure::new("command.unavailable", "Unavailable target"));
        }
        let since = self.events.latest_seq();
        let outcome = world
            .execute_with_seats(
                command,
                simulation.clock().date(),
                Some(&mut self.events),
                Some(player.as_slice()),
            )
            .map_err(|error| Failure::new(error.error_code(), error))?;
        let data = match outcome {
            CommandOutcome::Applied => json!({}),
            CommandOutcome::IdeaGroupSelected { group } => json!({"group": group}),
            CommandOutcome::IdeaBought {
                group,
                idea,
                branch,
                paid,
            } => json!({"group": group, "idea": idea, "branch": branch, "paid": paid}),
            CommandOutcome::TechnologyAdvanced {
                branch,
                level,
                paid,
            } => json!({"branch": branch, "level": level, "paid": paid}),
            CommandOutcome::FleetSplit { new_fleet_id } => json!({"new_fleet_id": new_fleet_id}),
            CommandOutcome::ArmySplit { new_army_id } => json!({"new_army_id": new_army_id}),
            CommandOutcome::ArmyReorganized {
                army_id,
                left_army_id,
                changed,
            } => json!({"army_id": army_id, "left_army_id": left_army_id, "changed": changed}),
        };
        Ok(Reply {
            data,
            events: self.events.query(since, None, None).cloned().collect(),
        })
    }

    pub fn advance(
        &mut self,
        world: &mut World,
        simulation: &mut Simulation,
        player: Option<&str>,
        days: u32,
        stop_on: &[EventType],
    ) -> Result<Reply> {
        if days > MAX_ADVANCE_DAYS {
            return Err(Failure::new(
                "advance.invalid_days",
                format!("Advance accepts at most {MAX_ADVANCE_DAYS} days"),
            ));
        }
        let mut advanced = 0;
        let mut events = Vec::new();
        let mut reason = json!("completed");
        while advanced < days {
            let mut daily = daily_events(world);
            let result = match player {
                Some(player) => {
                    simulation.advance_days_with_events(world, 1, Some(player), Some(&mut daily))
                }
                None => simulation.advance_days_observe_with_events(world, 1, Some(&mut daily)),
            };
            if result.days == 0 {
                reason = json!("calendar_limit");
                break;
            }
            advanced += result.days;
            let mut matched = None;
            for event in daily.query(0, None, None) {
                let kind = event.kind.event_type();
                if stop_on.contains(&kind) {
                    matched.get_or_insert(kind);
                }
                self.events.push(event.date, event.kind.clone());
                events.push(SimulationEvent {
                    seq: self.events.latest_seq(),
                    ..event.clone()
                });
            }
            for decision in result
                .peace_decisions
                .into_iter()
                .map(AiDecision::Peace)
                .chain(result.decisions.into_iter().map(AiDecision::War))
            {
                self.ai_seq += 1;
                if self.decisions.len() == HISTORY {
                    self.decisions.pop_front();
                }
                self.decisions.push_back(AiRecord {
                    seq: self.ai_seq,
                    decision,
                });
            }
            if let Some(kind) = matched {
                reason = json!(kind);
                break;
            }
        }
        Ok(Reply {
            data: json!({"days": advanced, "stop_reason": reason, "clock": report::clock_report(simulation),
            "latest_seq": self.events.latest_seq(), "latest_ai_seq": self.ai_seq}),
            events,
        })
    }

    pub fn poll(
        &self,
        since_seq: u64,
        since_ai_seq: u64,
        country: Option<&str>,
        types: &[EventType],
    ) -> Reply {
        let oldest_seq = self
            .events
            .query(0, None, None)
            .next()
            .map(|event| event.seq);
        let oldest_ai_seq = self.decisions.front().map(|record| record.seq);
        let events = self
            .events
            .query(since_seq, country, None)
            .filter(|event| types.is_empty() || types.contains(&event.kind.event_type()))
            .cloned()
            .collect();
        let decisions: Vec<_> = self
            .decisions
            .iter()
            .filter(|record| {
                record.seq > since_ai_seq
                    && country.is_none_or(|tag| record.decision.country() == tag)
            })
            .collect();
        Reply {
            data: json!({"latest_seq": self.events.latest_seq(), "oldest_seq": oldest_seq,
            "events_truncated": oldest_seq.is_some_and(|oldest| since_seq < oldest - 1),
            "latest_ai_seq": self.ai_seq, "oldest_ai_seq": oldest_ai_seq,
            "ai_decisions_truncated": oldest_ai_seq.is_some_and(|oldest| since_ai_seq < oldest - 1),
            "ai_decisions": decisions}),
            events,
        }
    }

    pub fn debug_exec(
        &mut self,
        mut ctx: DebugContext<'_>,
        line: Option<&str>,
        kind: Option<&str>,
        args: &Map<String, Value>,
    ) -> Result<Reply> {
        let command = match (line, kind) {
            (Some(line), None) if args.is_empty() => {
                parse_console_line(line).map_err(debug_failure)?
            }
            (None, Some(kind)) => console::decode(kind, args)?,
            _ => return Err(debug_failure(DebugError::InvalidSyntax)),
        };
        let outcome = execute_debug(&mut ctx, command).map_err(debug_failure)?;
        let mut reply = Reply::from(
            json!({"outcome": outcome, "debug_tainted": *ctx.debug_tainted, "country": *ctx.player}),
        );
        if let DebugOutcome::Advanced {
            event_count,
            events,
            ..
        } = outcome
        {
            // Core debug steps return their own bounded event history. Reassign retained
            // events to this session's sequence before exposing them to poll_events.
            reply.data["events_truncated"] = json!(event_count > events.len() as u64);
            reply.events = events
                .into_iter()
                .map(|event| {
                    self.events.push(event.date, event.kind.clone());
                    SimulationEvent {
                        seq: self.events.latest_seq(),
                        ..event
                    }
                })
                .collect();
            let report = &mut reply.data["outcome"];
            report
                .as_object_mut()
                .expect("debug outcome is an object")
                .remove("events");
        }
        Ok(reply)
    }
}

pub struct SessionRead<'a> {
    pub world: &'a World,
    pub simulation: &'a Simulation,
    pub player: Option<&'a str>,
    pub events: Option<&'a EventSink>,
    pub status: Value,
    pub country_name: &'a dyn Fn(&str) -> String,
    pub province_name: &'a dyn Fn(u32) -> String,
}

impl SessionRead<'_> {
    fn commerce_read(&self, kind: &str, values: &Map<String, Value>) -> Result {
        let player = self.player()?;
        let mut data = values.clone();
        if data.insert("kind".into(), json!(kind)).is_some() {
            return Err(Failure::new("query.invalid_argument", "kind"));
        }
        let query = serde_json::from_value(Value::Object(data))
            .map_err(|e| Failure::new("query.invalid_argument", e))?;
        match self.world.execute_query(
            &crate::sync::SeatSyncTarget::Country(player.into()),
            &self.world.visibility_for(Some(player)),
            crate::LedgerPolicy::Limited,
            self.simulation.clock().date(),
            &crate::QueryRequest::Commerce(query),
        ) {
            crate::QueryResponse::Commerce(view) => Ok(json!(view)),
            _ => Err(Failure::new(
                "query.unavailable_target",
                "Unavailable target",
            )),
        }
    }
    fn administration_read(&self, kind: &str, values: &Map<String, Value>) -> Result {
        use crate::{QueryRequest as Q, QueryResponse as R};
        let player = self.player()?;
        let args = Args::new(values, "query.invalid_argument");
        let company = kind == "trade_companies";
        if let Some(k) = values.keys().find(|k| {
            !matches!(k.as_str(), "province_id" | "area")
                && !(company && matches!(k.as_str(), "region" | "offset"))
        }) {
            return Err(args.invalid(k));
        }
        let province = args.optional("province_id")?;
        let area: Option<String> = args.optional("area")?;
        let q = if company {
            if let Some(province) = province {
                Q::CompanyProvince { province }
            } else if let Some(a) = area {
                let province = self
                    .world
                    .owned_land_provinces(player)
                    .find(|&id| self.world.area_of(id) == Some(a.as_str()))
                    .ok_or_else(|| args.invalid("area"))?;
                Q::CompanyProvince { province }
            } else {
                Q::CompanyRegionPage {
                    region: args.optional("region")?,
                    offset: args.optional("offset")?.unwrap_or_default(),
                }
            }
        } else {
            Q::Administration { province, area }
        };
        match self.world.execute_query(
            &crate::sync::SeatSyncTarget::Country(player.into()),
            &self.world.visibility_for(Some(player)),
            crate::LedgerPolicy::Limited,
            self.simulation.clock().date(),
            &q,
        ) {
            R::Administration(view) if kind == "core_grades" => Ok(json!(view.provinces)),
            R::Administration(view) => Ok(json!(view)),
            R::CompanyProvince(view) => Ok(json!(view)),
            R::CompanyRegionPage(page) => Ok(json!(page)),
            _ => Err(Failure::new(
                "query.unavailable_target",
                "Unavailable target",
            )),
        }
    }

    fn parliament_view(&self) -> Result<Box<crate::query::ParliamentView>> {
        let player = self.player()?;
        match self.world.execute_query(
            &crate::sync::SeatSyncTarget::Country(player.into()),
            &[],
            crate::LedgerPolicy::Limited,
            self.simulation.clock().date(),
            &crate::QueryRequest::Parliament,
        ) {
            crate::QueryResponse::Parliament(view) => Ok(view),
            _ => Err(Failure::new(
                "parliament.invalid_scope",
                "No playable country",
            )),
        }
    }

    fn player(&self) -> Result<&str> {
        current_player(self.player)
    }

    fn country(&self, tag: &str) -> Result {
        let mut data = report::country_report(self.world, tag, &(self.country_name)(tag))
            .map_err(|e| Failure::new("query.unknown_country", e))?;
        let date = self.simulation.clock().date();
        data["government"] =
            report::government_report(self.world, tag, self.player == Some(tag), date)
                .map_err(|e| Failure::new("query.unknown_country", e))?;
        if let Some(summary) =
            report::government_mechanics_report(self.world, tag, self.player == Some(tag), date)
        {
            data["government_mechanics"] = summary;
        }
        if let Some(summary) =
            report::faith_resources_report(self.world, tag, self.player == Some(tag))
        {
            data["faith_resources"] = summary;
        }
        if let Some(summary) =
            report::policies_report(self.world, tag, self.player == Some(tag), date)
        {
            data["policies"] = summary;
        }
        if self.player == Some(tag)
            && let Some(country) = self.world.country(tag)
        {
            let state = country.parliament();
            data["parliament"] = json!({
                "revision": state.revision,
                "seat_count": state.seats.len(),
                "block": self.world.ordinary_parliament_status(tag, date, Some(&[tag]))
                    .err().map(crate::ParliamentBlock::error_code),
            });
        }
        for branch in crate::TECHNOLOGY_BRANCHES {
            if let Ok(quote) =
                self.world
                    .quote_technology(tag, branch, self.simulation.clock().date())
            {
                data["technology"][branch.id()] = serde_json::json!(quote);
            }
        }
        Ok(data)
    }

    pub fn observe(&self) -> Value {
        let world = self.world;
        let player = self.player;
        let mut uncored = Vec::new();
        let mut neighbors = BTreeSet::new();
        if let Some(tag) = player {
            for (&id, province) in world
                .provinces()
                .iter()
                .filter(|(_, province)| province.owner.as_deref() == Some(tag))
            {
                if !province.cores.contains(tag) {
                    uncored.push(json!({"province_id": id, "coring": province.coring}));
                }
                for neighbor in world
                    .land_neighbors(id)
                    .into_iter()
                    .flat_map(|edges| edges.keys())
                {
                    if let Some(owner) = world
                        .province(*neighbor)
                        .and_then(|p| p.owner.as_deref())
                        .filter(|owner| *owner != tag)
                    {
                        neighbors.insert(owner);
                    }
                }
            }
        }
        let mut hints = Vec::new();
        if let Some(tag) = player {
            if let Some(budget) = world
                .country_monthly_budget(tag)
                .filter(|budget| budget.balance() < crate::Money::ZERO)
            {
                hints.push(json!({"code": "budget.deficit", "monthly_balance": budget.balance()}));
            }
            if !uncored.is_empty() {
                hints.push(json!({"code": "province.uncored", "count": uncored.len()}));
            }
            let idle: Vec<_> = world
                .army_rows()
                .iter()
                .filter(|(_, army)| {
                    army.country == tag && army.movement.is_none() && army.battle_id().is_none()
                })
                .map(|(&id, _)| id)
                .collect();
            if !idle.is_empty() {
                hints.push(json!({"code": "army.idle", "army_ids": idle}));
            }
        }
        let mut event_counts = BTreeMap::new();
        for event in self
            .events
            .into_iter()
            .flat_map(|events| events.query(0, player, None))
        {
            *event_counts
                .entry(event_type_name(event.kind.event_type()))
                .or_insert(0usize) += 1;
        }
        let wars: Vec<_> = match player {
            Some(tag) => world.wars_of(tag).map(report::war_value).collect(),
            None => world
                .countries()
                .keys()
                .flat_map(|tag| world.wars_of(tag).filter(move |war| war.attacker() == tag))
                .map(report::war_value)
                .collect(),
        };
        let battles: Vec<_> = world
            .battles()
            .values()
            .filter(|battle| {
                player.is_none_or(|tag| {
                    (0..=1).flat_map(|side| battle.side_armies(side)).any(|id| {
                        world
                            .army_rows()
                            .get(id)
                            .is_some_and(|army| army.country == tag)
                    })
                })
            })
            .map(report::battle_value)
            .collect();
        json!({"session": self.status, "player": player.and_then(|tag| self.country(tag).ok()), "wars": wars,
            "battles": battles, "neighbors": neighbors, "uncored_provinces": uncored, "recent_event_counts": event_counts, "hints": hints})
    }

    fn known_country(&self, tag: &str) -> Result<bool> {
        let actor = self.player()?;
        let states = self.world.visibility_for(Some(actor));
        Ok(actor == tag
            || self
                .world
                .owned_land_provinces(tag)
                .any(|id| states.get(id as usize).is_some_and(|v| *v > 0)))
    }
    pub fn query(&self, kind: &str, values: &Map<String, Value>) -> Result {
        let world = &self.world;
        let date = self.simulation.clock().date();
        let args = Args::new(values, "query.invalid_argument");
        let tag = || -> Result<String> {
            args.optional("tag")?
                .map_or_else(|| self.player().map(str::to_owned), Ok)
        };
        let eval = crate::script::Evaluator::new(world, date, Some(self.player.as_slice()));
        match kind {
            "court" | "succession" => {
                use crate::{SuccessionOutcome as O, court::Role};
                let t = tag()?;
                if !self.known_country(&t)? {
                    return Err(args.invalid("tag"));
                }
                let actor = self.player()?;
                let role = |role| {
                    world.officeholder(&t, role).map(|p| {
                        let mut row = json!({"id":world.person_id(&t,role),"profile":p.profile()});
                        if role == Role::Ruler || actor == t {
                            row["traits"] = json!(p.office.traits.keys().collect::<Vec<_>>());
                        }
                        if actor == t {
                            row["office"] = json!(p.office);
                        }
                        row
                    })
                };
                if kind == "court" {
                    return Ok(
                        json!({"ruler":role(Role::Ruler),"heir":role(Role::Heir),"consort":role(Role::Consort),"regency":world.has_regency(&t)}),
                    );
                }
                let plan = world.succession_plan(&world.succession_actor(&t, &[actor]), date);
                let (result, source) = match plan.outcome {
                    O::Union(s) => ("union", Some(s)),
                    O::Inherited(s) => ("inherited", Some(s)),
                    O::ForeignDynasty(s) => ("foreign_dynasty", Some(s)),
                    O::Heir => ("heir", None),
                    O::Regency => ("regency", None),
                    O::LocalNoble => ("local_noble", None),
                    O::Election => ("election", None),
                    O::Break => ("break", None),
                    O::Continue => ("continue", None),
                };
                let known = |s: &String| self.known_country(s).unwrap_or(false);
                let challenge = world
                    .succession_challenge(actor, date)
                    .filter(|x| known(&x.defender) && known(&x.junior))
                    .map(|x| json!({"defender":x.defender,"junior":x.junior,"expires":x.expires}));
                Ok(
                    json!({"outcome":result,"source":source.filter(known),"challenge":challenge,"married":world.diplomacy().married(actor,&t),"claim":world.throne_claim(actor,&t)}),
                )
            }
            "mercenaries" | "admirals" => {
                let mut result = self.legal(kind, values)?;
                if kind == "admirals" {
                    let tag = self.player()?;
                    result["admirals"] = json!(
                        world
                            .generals()
                            .iter()
                            .filter(|(_, g)| g.country == tag && g.is_admiral)
                            .collect::<std::collections::BTreeMap<_, _>>()
                    );
                }
                Ok(result)
            }
            "blockade" => {
                let tag = self.player()?;
                let id: u32 = args.required("province_id")?;
                let own = world.province(id).and_then(|p| p.owner.as_deref()) == Some(tag);
                if (!own && world.visibility_for(Some(tag)).get(id as usize) != Some(&2))
                    || world.port_sea(id).is_none()
                {
                    return Err(args.invalid("province_id"));
                }
                Ok(
                    json!({"province_id":id,"coverage":world.blockade_coverage(id),"total_blockaded":own.then(||world.total_blockaded(tag)),"devastation":own.then(||world.province_devastation(id))}),
                )
            }
            "capital_actions" => {
                let actor = self.player()?;
                let province = args.required("province_id")?;
                if world
                    .province_owner(province)
                    .is_none_or(|c| c.tag() != actor)
                {
                    return Err(args.invalid("province_id"));
                }
                use crate::CapitalAction::*;
                let orders: Vec<_> = [MoveCapital, MoveTradePort, UpgradeTradeCenter]
                    .into_iter()
                    .filter_map(|action| {
                        let quoted_cost = world.quote_capital_action(actor, province, action)?;
                        Some(crate::Command::CapitalAction {
                            country: actor.into(),
                            province,
                            action,
                            quoted_cost,
                        })
                    })
                    .collect();
                Ok(
                    json!({"main_trade_port":world.main_trade_port(actor),"trade_center_level":world.trade_center_level(province),"orders":orders}),
                )
            }
            "rivalry"
            | "great_powers"
            | "own_great_power"
            | "great_power_actions"
            | "province_revolution"
            | "revolution"
            | "revolution_quote"
            | "revolutionary_guard"
            | "french_revolution" => {
                use crate::{QueryRequest as Q, QueryResponse as R};
                let actor = self.player()?;
                let target = crate::sync::SeatSyncTarget::Country(actor.into());
                let visibility = world.visibility_for(Some(actor));
                let request = match kind {
                    "rivalry" => Q::Rivalry {
                        target: args.optional("target")?,
                    },
                    "great_powers" => Q::GreatPowersPage {
                        offset: args.optional("offset")?.unwrap_or(0),
                        limit: args.optional("limit")?.unwrap_or(50),
                    },
                    "own_great_power" => Q::OwnGreatPower,
                    "great_power_actions" => Q::GreatPowerActions {
                        target: args.identifier("target")?,
                    },
                    "province_revolution" => Q::ProvinceRevolution {
                        province: args.required("province_id")?,
                    },
                    "revolution_quote" => Q::RevolutionQuote {
                        claim: args.optional("claim")?.unwrap_or(false),
                    },
                    "french_revolution" => return Ok(report::pending_events(eval, actor)),
                    "revolutionary_guard" => {
                        return Ok(
                            json!({"quota":world.guard_quota(actor),"professionalism":world.army_professionalism(actor),"armies":world.armies().values().filter(|a|a.country==actor).map(|a|json!({"army_id":a.id(),"drilling":world.army_drill(a.id()).drilling(),"regiments":a.regiments.iter().map(|r|json!({"class":r.class,"drill_milli":r.drill_milli()})).collect::<Vec<_>>()})).collect::<Vec<_>>()}),
                        );
                    }
                    _ => Q::RevolutionOverview,
                };
                match world.execute_query(
                    &target,
                    &visibility,
                    crate::LedgerPolicy::Limited,
                    date,
                    &request,
                ) {
                    R::Rivalry(p) => Ok(json!(p)),
                    R::GreatPowersPage(p) => Ok(json!(p)),
                    R::OwnGreatPower(p) => Ok(json!(p)),
                    R::GreatPowerActions(rows) => Ok(json!({"actions":rows})),
                    R::ProvinceRevolution(p) => Ok(json!(p)),
                    R::RevolutionOverview(p) => Ok(json!(p)),
                    R::RevolutionQuote(p) => Ok(json!(p)),
                    _ => Err(Failure::new(
                        "query.unavailable_target",
                        "Unavailable target",
                    )),
                }
            }
            "revolution_peace"
            | "covert_peace"
            | "traditions"
            | "company_investments"
            | "trading_policies"
            | "trade_propagation"
            | "espionage_overview"
            | "covert_targets"
            | "covert_quote"
            | "covert_effects"
            | "technology_quote" => self.commerce_read(kind, values),
            "administration" | "core_grades" | "trade_companies" => {
                self.administration_read(kind, values)
            }
            "colonies" => Ok(report::colonies(world, &tag()?)),
            "missions" => Ok(json!(eval.mission_tree(&tag()?))),
            "was_tag" | "ideas" => {
                let actor = self.player()?;
                if tag()? != actor {
                    return Err(args.invalid("tag"));
                }
                if kind == "was_tag" {
                    let old = args.identifier("old_tag")?;
                    return Ok(
                        json!({"tag":actor,"old_tag":old,"was_tag":world.was_tag(actor,&old)}),
                    );
                }
                Ok(
                    json!({"national":world.effective_national_ideas(actor).map(|n|&n.id),"progress":world.national_idea_progress(actor),"groups":world.country(actor).map(|c|c.idea_groups())}),
                )
            }
            "decisions" => Ok(report::decisions(eval, &tag()?)),
            "pending_events" => Ok(report::pending_events(eval, &tag()?)),
            "rebels" => {
                let owner = tag()?;
                let state = world.rebels();
                let factions = state
                    .factions
                    .iter()
                    .filter(|(_, f)| f.owner_country == owner)
                    .map(|(&id, f)| {
                        let members = |map: &std::collections::BTreeMap<u32, u32>| {
                            map.iter()
                                .filter_map(|(&key, &n)| (n == id).then_some(key))
                                .collect::<Vec<_>>()
                        };
                        json!({
                        "faction_id":id,
                        "faction":f,
                        "harsh_treatment_cost":world.quote_harsh_treatment(&owner,id),
                        "army_ids":members(&state.army_factions),
                        "occupied":members(&state.province_occupiers)
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!(factions))
            }
            "script_state" => Ok(json!(world.script_state())),
            "custom_gui" => Ok(report::custom_gui(
                eval,
                &tag()?,
                args.required("widget_names")?,
                args.optional::<String>("scope_country")?.as_deref(),
                args.optional("scope_province")?,
            )),
            "government" => {
                let tag = tag()?;
                report::government_report(world, &tag, self.player == Some(tag.as_str()), date)
                    .map_err(|e| Failure::new("query.unknown_country", e))
            }
            "government_mechanics" => {
                if let Some(key) = values.keys().next() {
                    return Err(Failure::new(
                        "query.invalid_argument",
                        format!("Invalid argument: {key}"),
                    ));
                }
                let player = self.player()?;
                let humans = [player];
                let view = crate::query::build_government_mechanics(
                    world,
                    player,
                    date,
                    Some(&humans),
                    false,
                );
                serde_json::to_value(view).map_err(|error| Failure::new("query.serialize", error))
            }
            "war_taxes" => {
                let tag = self.player()?;
                Ok(
                    json!({"monthly_mil":world.war_taxes_monthly_cost(tag),"enabled":world.war_taxes_enabled(tag),"active":world.war_taxes_active(tag),"due":world.war_taxes_due(tag)}),
                )
            }
            "faith_resources" => {
                if let Some(key) = values.keys().next() {
                    return Err(Failure::new(
                        "query.invalid_argument",
                        format!("Invalid argument: {key}"),
                    ));
                }
                let player = self.player()?;
                let humans = [player];
                let view =
                    crate::query::build_faith_resources(world, player, date, Some(&humans), false);
                serde_json::to_value(view).map_err(|error| Failure::new("query.serialize", error))
            }
            "parliament" => {
                if let Some(key) = values.keys().next() {
                    return Err(args.invalid(key));
                }
                serde_json::to_value(self.parliament_view()?)
                    .map_err(|error| Failure::new("query.serialize", error))
            }
            "policies" => {
                if let Some(key) = values.keys().next() {
                    return Err(Failure::new(
                        "query.invalid_argument",
                        format!("Invalid argument: {key}"),
                    ));
                }
                let player = self.player()?;
                let humans = [player];
                let view =
                    crate::query::build_policies(world, player, date, Some(&humans), false, None);
                serde_json::to_value(view).map_err(|error| Failure::new("query.serialize", error))
            }
            "clock" => Ok(report::clock_report(self.simulation)),
            "country" => self.country(&tag()?),
            "province" => {
                let id: u32 = args.required("id")?;
                report::province_report(world, id, &(self.province_name)(id), date)
                    .map_err(|e| Failure::new("query.unknown_province", e))
            }
            "armies" => match args.optional("id")? {
                Some(id) => report::army_report(world, id, date)
                    .map_err(|e| Failure::new("query.unknown_army", e)),
                None => {
                    report::armies_report(world, args.optional::<String>("tag")?.as_deref(), date)
                        .map_err(|e| Failure::new("query.unknown_country", e))
                }
            },
            "battles" => match args.optional("id")? {
                Some(id) => report::battle_report(world, id)
                    .map_err(|e| Failure::new("query.unknown_battle", e)),
                None => Ok(report::battles_report(world)),
            },
            "peace" => world
                .peace_treaty_sheet(&tag()?, &args.required::<String>("enemy")?, date)
                .map(|sheet| report::peace_value(&sheet))
                .map_err(|e| Failure::new(e.error_code(), e)),
            "diplomacy" => {
                let country = tag()?;
                world.diplomacy_report(&country).ok_or_else(|| {
                    Failure::new(
                        "query.unknown_country",
                        format!("Unknown country: {country}"),
                    )
                })
            }
            "modifiers" => {
                let key: ModifierKey = args.required("key")?;
                match args.optional("province_id")? {
                    Some(id) => {
                        let province = world.province(id).ok_or_else(|| {
                            Failure::new(
                                "query.unknown_province",
                                format!("Unknown province: {id}"),
                            )
                        })?;
                        let own = self
                            .player
                            .is_some_and(|player| province.owner.as_deref() == Some(player));
                        let breakdown =
                            world.province_modifier_breakdown(id, key).ok_or_else(|| {
                                Failure::new(
                                    "query.unknown_province",
                                    format!("Unknown province: {id}"),
                                )
                            })?;
                        modifier_breakdown_value(key, breakdown, !own)
                    }
                    None => {
                        let country = tag()?;
                        let own = self.player == Some(country.as_str());
                        let breakdown = world
                            .country_modifier_breakdown(&country, key)
                            .ok_or_else(|| {
                                Failure::new(
                                    "query.unknown_country",
                                    format!("Unknown country: {country}"),
                                )
                            })?;
                        modifier_breakdown_value(key, breakdown, !own)
                    }
                }
            }
            "world_summary" => {
                let wars = world
                    .countries()
                    .keys()
                    .flat_map(|tag| world.wars_of(tag).filter(move |war| war.attacker() == tag))
                    .count();
                Ok(
                    json!({"clock": report::clock_report(self.simulation), "countries": world.countries().len(),
                    "provinces": world.provinces().len(), "armies": world.army_rows().len(), "battles": world.battles().len(), "wars": wars}),
                )
            }
            _ => Err(Failure::new(
                "query.unknown_kind",
                format!("Unsupported query: {kind}"),
            )),
        }
    }
}

pub fn debug_failure(error: DebugError) -> Failure {
    Failure::new(error.error_code(), error)
}

pub fn event_type_name(kind: EventType) -> String {
    match json!(kind) {
        Value::String(name) => name,
        _ => unreachable!("event types are strings"),
    }
}

pub fn daily_events(world: &World) -> EventSink {
    let capacity =
        4 * world.provinces().len() + 8 * world.countries().len() + 4 * world.army_rows().len();
    EventSink::new(capacity.max(512))
}

pub fn event_types(names: &[String]) -> Result<Vec<EventType>> {
    names
        .iter()
        .map(|name| {
            serde_json::from_value(json!(name)).map_err(|error| {
                Failure::new(
                    "event.unknown_type",
                    format!("Unknown event type: {name} ({error})"),
                )
            })
        })
        .collect()
}

fn current_player(player: Option<&str>) -> Result<&str> {
    player.ok_or_else(|| {
        Failure::new(
            "session.no_player",
            "Select a player country to perform this action",
        )
    })
}

/// 非本人视角不暴露私有来源明细：先剔除私有来源，再由允许条目重新累计小计，
/// 不返回包含私有贡献的合计，也不以被删除条目的计数暴露对方是否持有焦点。
fn modifier_breakdown_value(
    key: ModifierKey,
    breakdown: crate::ModifierBreakdown,
    restricted: bool,
) -> Result {
    let value = if restricted {
        let mut accumulator = crate::ModifierAccumulator::new(key);
        for entry in breakdown.entries {
            if !matches!(
                entry.source,
                crate::ModifierSource::Campaign { .. }
                    | crate::ModifierSource::WarTaxes
                    | crate::ModifierSource::TotalBlockaded
                    | crate::ModifierSource::Blockaded
                    | crate::ModifierSource::Inflation
                    | crate::ModifierSource::FaithResource { .. }
                    | crate::ModifierSource::FervorFocus { .. }
                    | crate::ModifierSource::GovernmentPower { .. }
                    | crate::ModifierSource::CelestialReform { .. }
                    | crate::ModifierSource::CelestialDecree { .. }
                    | crate::ModifierSource::Policy { .. }
                    | crate::ModifierSource::ParliamentIssue { .. }
                    | crate::ModifierSource::ParliamentSeat { .. }
            ) {
                accumulator.push(entry);
            }
        }
        let mut value = serde_json::to_value(accumulator.finish())
            .map_err(|error| Failure::new("query.serialize", error))?;
        value["restricted"] = json!(true);
        value
    } else {
        let mut value = serde_json::to_value(&breakdown)
            .map_err(|error| Failure::new("query.serialize", error))?;
        value["restricted"] = json!(false);
        value
    };
    Ok(value)
}
