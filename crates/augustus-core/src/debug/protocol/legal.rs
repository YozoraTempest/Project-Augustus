// SPDX-License-Identifier: GPL-3.0-only

use crate::{DiplomaticAction, GameDate, PeaceError, UnitKind, format_warscore_milli};
use serde_json::{Map, Value, json};

use super::command_args::{self, Args};
use super::{Failure, Result, SessionRead};

fn action(kind: &str, args: Value, quote: Result) -> Value {
    let (quote, error) = match quote {
        Ok(quote) => (quote, None),
        Err(error) => (Value::Null, Some(error)),
    };
    json!({"kind": kind, "args": args, "quote": quote, "available": error.is_none(),
        "error_code": error.as_ref().map(|error| error.code), "message": error.map(|error| error.message)})
}

fn faith_focus_action(
    world: &crate::World,
    country: &str,
    focus_id: &str,
    active: bool,
    date: GameDate,
    humans: Option<&[&str]>,
) -> Value {
    let quote = world.quote_fervor_focus(country, focus_id, active, date, humans);
    let mut action_args = json!({"focus_id": focus_id, "active": active});
    let (available, error_code, message, quote_value) = match &quote {
        Ok(quote) => {
            if let Some(expected) = &quote.expected {
                action_args["expected"] = json!(expected);
            }
            match quote.block {
                Some(block) if !quote.available => (
                    false,
                    Some(block.error_code()),
                    Some(block.to_string()),
                    json!(quote),
                ),
                None if quote.available => (true, None, None, json!(quote)),
                _ => {
                    let block = crate::FaithBlock::UnsupportedRule;
                    (
                        false,
                        Some(block.error_code()),
                        Some(block.to_string()),
                        json!(quote),
                    )
                }
            }
        }
        Err(error) => (
            false,
            Some(error.error_code()),
            Some(error.to_string()),
            Value::Null,
        ),
    };
    let result = match (available, error_code, message) {
        (true, _, _) => Ok(json!({})),
        (false, Some(code), message) => Err(Failure::new(code, message.unwrap_or_default())),
        (false, None, _) => {
            let block = crate::FaithBlock::UnsupportedRule;
            Err(Failure::new(block.error_code(), block.to_string()))
        }
    };
    let mut entry = action("set_fervor_focus", action_args, result);
    entry["quote"] = quote_value;
    entry
}

fn debate_action(
    kind: &str,
    mut args: Value,
    preview: impl serde::Serialize,
    expected: Option<impl serde::Serialize>,
    error: Option<String>,
) -> Value {
    let available = expected.is_some();
    if let Some(expected) = expected {
        args["expected"] = json!(expected);
    }
    json!({"kind":kind,"args":args,"available":available,"can_submit":available,
        "error_code":error,"message":error,"quote":preview})
}

impl SessionRead<'_> {
    fn parliament_actions(
        &self,
        values: &Map<String, Value>,
        country: &str,
        date: GameDate,
    ) -> Result<Vec<Value>> {
        let args = Args::new(values, "legal.invalid_argument");
        if let Some(key) = values
            .keys()
            .find(|k| !matches!(k.as_str(), "province" | "issue_id" | "bribe_id"))
        {
            return Err(args.invalid(key));
        }
        let filter = |k| args.has(k).then(|| args.identifier(k)).transpose();
        let issue = filter("issue_id")?;
        let bribe = filter("bribe_id")?;
        let province = args
            .has("province")
            .then(|| args.required::<u32>("province"))
            .transpose()?;
        if province == Some(0) {
            return Err(args.invalid("province"));
        }
        if issue.is_some() && (bribe.is_some() || province.is_some()) {
            return Err(args.invalid("issue_id"));
        }
        let world = self.world;
        let view = self.parliament_view()?;
        let mut actions = Vec::new();
        if let Some(debate) = view.debate {
            if issue.is_none() {
                for (id, row) in debate.bribes {
                    if province.is_some_and(|p| p != id)
                        || bribe.as_ref().is_some_and(|b| b != &row.bribe_id)
                    {
                        continue;
                    }
                    actions.push(debate_action(
                        "concede_parliament_seat",
                        json!({"province":id, "bribe_id":row.bribe_id}),
                        row.preview,
                        row.expected,
                        row.error_code,
                    ));
                }
            }
        } else if bribe.is_none() {
            if province.is_none() {
                for row in view.issue_quotes {
                    if issue.as_ref().is_some_and(|i| i != &row.issue_id) {
                        continue;
                    }
                    actions.push(debate_action(
                        "start_parliament_debate",
                        json!({"issue_id":row.issue_id}),
                        row.preview,
                        row.expected,
                        row.error_code,
                    ));
                }
            }
            if issue.is_some() {
                return Ok(actions);
            }
            let provinces = match province {
                Some(id) => vec![id],
                None => view
                    .seat_plan
                    .map(|plan| plan.assignable)
                    .unwrap_or_default(),
            };
            for province in provinces {
                let mut params = json!({"province": province});
                let quote = world
                    .quote_parliament_seat(country, province, date, Some(&[country]))
                    .map(|expected| {
                        params["expected"] = json!(expected);
                        json!({
                            "absolutism_milli": expected.absolutism_milli,
                            "absolutism_delta_milli": expected.absolutism_delta_milli,
                            "national_bribes_after": expected.national_bribes_after,
                        })
                    })
                    .map_err(|block| Failure::new(block.error_code(), block.error_code()));
                let mut entry = action("assign_parliament_seat", params, quote);
                entry["can_submit"] = entry["available"].clone();
                actions.push(entry);
            }
        }
        Ok(actions)
    }

    pub fn legal(&self, scope: &str, values: &Map<String, Value>) -> Result {
        let country = self.player()?;
        let world = self.world;
        let date = self.simulation.clock().date();
        let args = Args::new(values, "legal.invalid_argument");
        let mut actions = Vec::new();
        if scope == "mercenaries" {
            let province = args
                .optional("province_id")?
                .or_else(|| world.country(country)?.capital)
                .ok_or_else(|| args.invalid("province_id"))?;
            if world.province(province).and_then(|p| p.owner.as_deref()) != Some(country) {
                return Err(args.invalid("province_id"));
            }
            for k in world.script_catalog().mercenaries.templates.keys() {
                if let Ok(q) = world.quote_mercenary(country, k, province, date) {
                    let mut row = action("hire_mercenary", json!({"expected":q}), Ok(json!(q)));
                    row["available"] =
                        json!(world.country(country).unwrap().finances.treasury() >= q.cost);
                    actions.push(row);
                }
            }
            for (&id, a) in world.armies() {
                if a.country == country && world.is_mercenary_army(id) {
                    let quote = world
                        .quote_disband_army(country, id)
                        .map(|q| json!({"regiments":q.regiment_count,"strength":q.strength}))
                        .map_err(|e| Failure::new(e.error_code(), e));
                    let mut row = action("disband_army", json!({"army_id":id}), quote);
                    row["reserve"] = json!(world.mercenary_pool(id).map(|p| p.men()));
                    actions.push(row);
                }
            }
        } else if scope == "fleet_missions" {
            let fleet_id = args.required("fleet_id")?;
            let crate::QueryResponse::FleetTradeMissionQuote(rows) = world.execute_query(
                &crate::sync::SeatSyncTarget::Country(country.into()),
                &world.visibility_for(Some(country)),
                crate::LedgerPolicy::Limited,
                date,
                &crate::QueryRequest::FleetTradeMissionQuote { fleet_id },
            ) else {
                return Err(args.invalid("fleet_id"));
            };
            let fleet = &world.fleets()[&fleet_id];
            if fleet.mission.is_some() && !fleet.retreating && !world.fleet_engaged(fleet_id) {
                actions.push(action(
                    "cancel_fleet_mission",
                    json!({"fleet_id":fleet_id}),
                    Ok(json!(fleet.mission)),
                ));
            }
            for row in rows {
                if let Some(quote) = row.privateer {
                    actions.push(action(
                        "assign_fleet_privateer",
                        json!({"fleet_id":fleet_id,"node_id":row.node_id}),
                        Ok(json!(quote)),
                    ));
                }
            }
        } else if scope == "admirals" {
            actions.push(action(
                "recruit_admiral",
                json!({}),
                world
                    .quote_admiral(country)
                    .map(|cost| json!({"cost":cost}))
                    .map_err(|e| Failure::new(e.error_code(), e)),
            ));
            let filter: Option<u32> = args.optional("fleet_id")?;
            for (&id, f) in world.fleets() {
                if f.country != country || filter.is_some_and(|i| i != id) {
                    continue;
                }
                for admiral in world
                    .generals()
                    .iter()
                    .filter(|(_, g)| g.country == country && g.is_admiral)
                    .map(|(&id, _)| Some(id))
                    .chain(f.admiral.map(|_| None))
                {
                    let mut params = json!({"fleet_id":id});
                    if let Some(g) = admiral {
                        params["admiral_id"] = json!(g);
                    }
                    actions.push(action(
                        "assign_admiral",
                        params,
                        world
                            .quote_admiral_assignment(country, id, admiral)
                            .map(|()| json!({"current":f.admiral}))
                            .map_err(|e| Failure::new(e.error_code(), e)),
                    ));
                }
            }
        } else if matches!(
            scope,
            "administration"
                | "core_grades"
                | "trade_companies"
                | "covert_peace"
                | "revolution_peace"
                | "traditions"
                | "company_investments"
                | "trading_policies"
                | "trade_propagation"
                | "espionage_overview"
                | "covert_targets"
                | "covert_quote"
                | "covert_effects"
                | "technology_quote"
        ) {
            let view = self.query(
                if scope == "core_grades" {
                    "administration"
                } else {
                    scope
                },
                values,
            )?;
            for row in view["actions"].as_array().into_iter().flatten() {
                let result = if row["available"] == true {
                    Ok(row["expected"].clone())
                } else {
                    Err(Failure::new("command.unavailable", &row["reason"]))
                };
                actions.push(action(
                    row["kind"].as_str().unwrap(),
                    json!({"expected":row["expected"]}),
                    result,
                ));
            }
        } else if matches!(scope, "rivalry" | "capital_actions") {
            let response = self.query(scope, values)?;
            for order in response["orders"].as_array().into_iter().flatten() {
                if let Some(kind) = order.as_object().and_then(|m| m.keys().next()) {
                    actions.push(action(kind, json!({"expected":order}), Ok(order.clone())));
                }
            }
        } else if scope == "great_power_actions" {
            let response = self.query(scope, values)?;
            for row in response["actions"].as_array().into_iter().flatten() {
                if let Some((kind, fields)) = row.as_object().and_then(|m| m.iter().next()) {
                    actions.push(action(
                        kind,
                        json!({"expected":fields["expected"]}),
                        Ok(fields["expected"].clone()),
                    ));
                }
            }
        } else if scope == "revolution" {
            for (kind, claim) in [
                ("embrace_revolution", false),
                ("claim_revolution_target", true),
            ] {
                let q = self.query(
                    "revolution_quote",
                    json!({"claim":claim}).as_object().unwrap(),
                )?;
                let result = if q["executable"] == true {
                    Ok(q.clone())
                } else {
                    Err(Failure::new("revolution.unavailable", &q["blocked_by"]))
                };
                actions.push(action(kind, json!({"expected":q["expected"]}), result));
            }
            if world.uses_revolutionary_zeal(country)
                && let Ok(q) = world.quote_strengthen_government(country, date)
            {
                actions.push(action(
                    "strengthen_revolutionary_zeal",
                    json!({"expected":q}),
                    Ok(json!(q)),
                ));
            }
        } else if scope == "special_units" {
            use crate::revolution::guard::RegimentClass;
            let id = args.required::<u32>("province_id")?;
            if let Some(cost) = world.quote_assault(country, id) {
                actions.push(action(
                    "assault_fort",
                    json!({"province_id":id}),
                    Ok(json!({"mil":cost})),
                ));
            } else if world.province_owner(id).is_none_or(|c| c.tag() != country) {
                return Err(args.invalid("province_id"));
            }
            for class in RegimentClass::SPECIAL_CONSTRUCTION {
                for kind in [crate::UnitKind::Infantry, crate::UnitKind::Cavalry] {
                    if let Ok(q) = world.quote_regiment(country, id, kind, class, date) {
                        actions.push(action(
                            "start_recruitment",
                            json!({"province_id":id,"kind":kind.id(),"class":class,"expected":q}),
                            Ok(json!(q)),
                        ));
                    }
                }
            }
            for kind in crate::ShipKind::ALL {
                if let Ok(q) = world.quote_flagship(country, id, kind, date) {
                    actions.push(action("build_flagship",json!({"province_id":id,"kind":kind.id()}),Ok(json!({"model":q.model,"cost":q.cost,"sailors":q.sailors,"completes_on":q.task.completes_on}))));
                }
            }
            for class in crate::SpecialShip::ALL {
                if let Ok(q) = world.quote_special_ship(country, id, class, date) {
                    actions.push(action("build_special_ship",json!({"province_id":id,"class":class}),Ok(json!({"model":q.model,"cost":q.cost,"sailors":q.sailors,"completes_on":q.task.completes_on}))));
                }
            }
            for o in world.ship_queue(id).iter().filter(|o| {
                o.country == country
                    && (o.flagship_payment.is_some() || world.special_ship_class(o.id).is_some())
            }) {
                actions.push(action(
                    "cancel_special_ship",
                    json!({"province_id":id,"order_id":o.id}),
                    Ok(json!({"model":o.model})),
                ));
            }
        } else if scope == "revolutionary_guard" {
            if let Some(id) = args.optional::<u32>("province_id")?
                && world.province_owner(id).is_some_and(|c| c.tag() == country)
            {
                for &kind in world.guard_kinds(country) {
                    if let Ok(q) = world.quote_guard_recruitment(country, id, kind, date) {
                        actions.push(action(
                            "start_guard_recruitment",
                            json!({"province_id":id,"kind":kind.id(),"class":q.class,"expected":q}),
                            Ok(json!(q)),
                        ));
                    }
                }
                for o in world
                    .recruitment_queue(id)
                    .iter()
                    .filter(|o| o.country == country)
                {
                    if let Ok(refund) = world.quote_cancel_recruitment(country, id, o.id(), date) {
                        actions.push(action(
                            "cancel_recruitment",
                            json!({"province_id":id,"order_id":o.id(),"class":o.class}),
                            Ok(json!({"cost":refund.cost,"manpower":refund.manpower})),
                        ));
                    }
                }
            }
            for a in world.armies().values().filter(|a| a.country == country) {
                let enabled = !world.army_drill(a.id()).drilling();
                if let Some(q) = world.quote_army_drill(country, a.id(), enabled, date) {
                    actions.push(action(
                        "set_army_drill",
                        json!({"army_id":a.id(),"enabled":enabled,"expected":q}),
                        Ok(json!(q)),
                    ));
                }
            }
        } else if scope == "french_revolution" {
            let ev = crate::script::Evaluator::new(world, date, Some(self.player.as_slice()));
            for p in world
                .script_state()
                .pending_events
                .iter()
                .filter(|p| p.target_country == country && world.revolution_event(&p.event_id))
            {
                for i in ev.legal_options(p) {
                    actions.push(action(
                        "resolve_event_option",
                        json!({"instance_id":p.instance_id,"option_index":i}),
                        Ok(json!({"event_id":p.event_id})),
                    ));
                }
            }
        } else if scope == "ideas" {
            for slot in world
                .country(country)
                .into_iter()
                .flat_map(|c| c.idea_groups())
            {
                let quote = world.quote_abandon_idea_group(country, &slot.group, date);
                let args = json!({"expected":quote.as_ref().ok()});
                actions.push(action(
                    "abandon_idea_group",
                    args,
                    quote
                        .map(|q| json!(q))
                        .map_err(|e| Failure::new(e.error_code(), e)),
                ));
            }
        } else if scope == "country" {
            for def in &world.institution_rules().definitions {
                actions.push(action(
                    "embrace_institution",
                    json!({"institution":def.id}),
                    world
                        .quote_embrace_institution(country, &def.id, date)
                        .and_then(|cost| {
                            if world.country(country).unwrap().finances.treasury() < cost {
                                return Err(crate::InstitutionError::Funds);
                            }
                            Ok(json!({"ducats":cost}))
                        })
                        .map_err(|e| Failure::new(e.error_code(), e)),
                ));
            }
            let ev = crate::script::Evaluator::new(world, date, Some(self.player.as_slice()));
            for node in ev.mission_tree(country) {
                if node.status == crate::MissionStatus::Available {
                    actions.push(action(
                        "complete_mission",
                        json!({"mission_id":node.mission_id}),
                        Ok(json!({})),
                    ));
                }
            }
            for d in world
                .script_catalog()
                .decisions
                .values()
                .filter(|d| ev.decision_status(country, d).1)
            {
                actions.push(action(
                    "enact_decision",
                    json!({"decision_id":d.id}),
                    Ok(json!({})),
                ));
            }
            for p in world
                .script_state()
                .pending_events
                .iter()
                .filter(|p| p.target_country == country)
            {
                for i in ev.legal_options(p) {
                    actions.push(action(
                        "resolve_event_option",
                        json!({"instance_id":p.instance_id,"option_index":i}),
                        Ok(json!({})),
                    ));
                }
            }
            for policy in crate::NativePolicy::ALL {
                actions.push(action(
                    "set_native_policy",
                    json!({"policy":policy}),
                    world
                        .native_policy_cost(country, policy)
                        .map(|cost| json!({"stability":cost}))
                        .map_err(|e| Failure::new(e.error_code(), e)),
                ));
            }
            actions.push(action(
                "boost_stability",
                json!({}),
                world
                    .quote_stability(country)
                    .map(|cost| json!({"adm": cost}))
                    .map_err(|e| Failure::new(e.error_code(), e)),
            ));
        } else if let Some(id) = scope.strip_prefix("province:") {
            let id = id.parse().map_err(|_| args.invalid("scope"))?;
            let colony_args = json!({"province_id":id});
            let unavailable = |e: crate::ColonyError| Failure::new(e.error_code(), e);
            actions.push(action(
                "send_colonist",
                colony_args.clone(),
                world
                    .quote_colonize(country, id)
                    .map(|q| json!(q))
                    .map_err(unavailable),
            ));
            actions.push(action(
                "recall_colonist",
                colony_args.clone(),
                world
                    .colonies()
                    .tasks(country)
                    .iter()
                    .any(|t| t.target() == Some(id))
                    .then(|| json!({}))
                    .ok_or_else(|| unavailable(crate::ColonyError::Unassigned)),
            ));
            actions.push(action(
                "abandon_colony",
                colony_args,
                world
                    .colonies()
                    .owned(country, id)
                    .then(|| json!({}))
                    .ok_or_else(|| unavailable(crate::ColonyError::Target)),
            ));
            if let Some(state) = world.infrastructure(country, id) {
                for expand in [true, false] {
                    let quote = world.quote_infrastructure(country, id, expand);
                    let args = json!({"expected":quote.as_ref().ok()});
                    let mut row = action(
                        "change_infrastructure",
                        args,
                        quote
                            .map(|q| json!(q))
                            .map_err(|e| Failure::new(e.error_code(), e)),
                    );
                    row["state"] = json!(state);
                    row["effective_levels"] = json!(world.effective_infrastructure(country, id));
                    row["expand"] = json!(expand);
                    actions.push(row);
                }
            }
            use crate::{DevelopmentKind::*, MonarchPowerKind::*};
            for (kind, power) in [(Tax, Adm), (Production, Dip), (Manpower, Mil)] {
                let quote = world
                    .quote_develop_province(country, id, kind)
                    .map_err(|e| Failure::new(e.error_code(), e))
                    .and_then(|cost| {
                        let mut pool = world.country(country).unwrap().monarch_power.clone();
                        pool.spend(power, cost)
                            .map_err(|e| Failure::new(e.error_code(), e))?;
                        Ok(json!({"power":power,"cost":cost}))
                    });
                actions.push(action(
                    "develop_province",
                    json!({"province_id":id,"kind":kind}),
                    quote,
                ));
            }
            actions.push(action(
                "start_coring",
                json!({"province_id": id}),
                world
                    .quote_coring(country, id, date)
                    .map(|quote| json!({"adm": quote.paid_adm, "task": quote.task}))
                    .map_err(|e| Failure::new(e.error_code(), e)),
            ));
            let building = args.optional::<String>("building")?;
            let buildings: Vec<&str> = building.as_deref().map_or_else(
                || {
                    world
                        .building_definitions()
                        .values()
                        .filter(|definition| definition.constructible)
                        .map(|definition| definition.id.as_str())
                        .collect()
                },
                |id| vec![id],
            );
            for building in buildings {
                actions.push(action("start_construction", json!({"province_id": id, "building": building}),
                    world.quote_construction(country, id, building, date)
                        .map(|quote| json!({"ducats": quote.cost, "completes_on": quote.completes_on,
                            "monthly_tax_before": quote.monthly_tax_before, "monthly_tax_after": quote.monthly_tax_after}))
                        .map_err(|e| Failure::new(e.error_code(), e))));
            }
            let unit = args.optional::<String>("kind")?;
            let kinds = if let Some(unit) = unit {
                vec![command_args::unit_kind(&unit).ok_or_else(|| args.invalid("kind"))?]
            } else {
                UnitKind::ALL.to_vec()
            };
            for kind in kinds {
                actions.push(action(
                    "start_recruitment",
                    json!({"province_id": id, "kind": kind.id()}),
                    world
                        .quote_recruitment(country, id, kind, date)
                        .map(|quote| {
                            json!({"ducats": quote.cost, "manpower": quote.manpower,
                            "completes_on": quote.completes_on})
                        })
                        .map_err(|e| Failure::new(e.error_code(), e)),
                ));
            }
        } else if let Some(target) = scope
            .strip_prefix("diplomacy:")
            .filter(|tag| !tag.trim().is_empty())
        {
            use DiplomaticAction as A;
            for (kind, diplomatic_action) in [
                ("royal_marriage", A::RoyalMarriage),
                ("break_marriage", A::BreakMarriage),
                ("claim_throne", A::ClaimThrone),
                ("accept_succession", A::AcceptSuccession),
                ("decline_succession", A::DeclineSuccession),
                ("offer_alliance", A::OfferAlliance),
                ("break_alliance", A::BreakAlliance),
                ("request_military_access", A::RequestMilitaryAccess),
                ("cancel_military_access", A::CancelMilitaryAccess),
                ("improve_relations", A::SendImproveRelations),
                ("recall_diplomat", A::RecallDiplomat),
                ("demand_vassalization", A::DemandVassalization),
                ("release_subject", A::ReleaseSubject),
                ("start_annexation", A::StartAnnexation),
                ("cancel_annexation", A::CancelAnnexation),
                ("send_insult", A::SendInsult),
                ("send_scornful_insult", A::SendScornfulInsult),
            ] {
                if diplomatic_action.is_dynastic() && !self.known_country(target)? {
                    continue;
                }
                let quote = world.quote_diplomatic_action_with_seats(
                    country,
                    target,
                    diplomatic_action,
                    date,
                    Some(&[country]),
                );
                let result = if quote.allowed {
                    Ok(Value::Null)
                } else {
                    Err(Failure::new(
                        quote.error_code.unwrap_or("diplomacy.invalid"),
                        "Diplomatic action is unavailable",
                    ))
                };
                let mut entry = action(kind, json!({"target": target}), result);
                entry["quote"] = json!({
                    "allowed": quote.allowed,
                    "accepted": quote.accepted,
                    "needs_acceptance": diplomatic_action.needs_acceptance(),
                    "score": quote.score,
                    "reasons": quote.reasons.iter().map(|reason| json!({
                        "factor": format!("{:?}", reason.factor), "score": reason.score
                    })).collect::<Vec<_>>(),
                    "error_code": quote.error_code,
                });
                actions.push(entry);
            }
        } else if let Some(enemy) = scope
            .strip_prefix("war:")
            .filter(|tag| !tag.trim().is_empty())
        {
            if world
                .war_between(country, enemy)
                .is_some_and(|war| matches!(war.casus_belli(), crate::CasusBelli::Covert(_)))
            {
                let options =
                    self.legal("covert_peace", json!({"target":enemy}).as_object().unwrap())?;
                actions.extend(options["actions"].as_array().into_iter().flatten().cloned());
            }
            if let Some(war) = world
                .war_between(country, enemy)
                .filter(|w| matches!(w.casus_belli(), crate::CasusBelli::Revolution(_)))
            {
                let options = self.legal(
                    "revolution_peace",
                    json!({"war_id":war.id(),"target":enemy})
                        .as_object()
                        .unwrap(),
                )?;
                actions.extend(options["actions"].as_array().into_iter().flatten().cloned());
            }
            for cb in world.available_casus_belli(country, enemy) {
                if let crate::CasusBelli::Revolution(cb) = cb {
                    actions.push(action(
                        "declare_war",
                        json!({"defender":enemy,"cb":cb.id()}),
                        world
                            .declaration_error(country, enemy, date)
                            .map(|()| json!(cb))
                            .map_err(|e| Failure::new(e.error_code(), e)),
                    ));
                }
            }
            let declare = world
                .declaration_error(country, enemy, date)
                .map(|()| Value::Null)
                .map_err(|e| Failure::new(e.error_code(), e));
            actions.push(action("declare_war", json!({"defender": enemy}), declare));
            if world.war_between(country, enemy).is_some_and(|w| {
                w.attacker() == country
                    && w.defender() == enemy
                    && w.casus_belli() == crate::CasusBelli::ColonialIndependence
            }) {
                let quote = world
                    .quote_peace_order(
                        country,
                        enemy,
                        crate::PeaceTerms {
                            independence: true,
                            ..Default::default()
                        },
                        date,
                    )
                    .map_err(|e| Failure::new(e.error_code(), e))
                    .and_then(|q| {
                        if q.accepted {
                            Ok(json!(q))
                        } else {
                            let error = PeaceError::InsufficientScore {
                                score: format_warscore_milli(q.score_milli),
                                cost: format_warscore_milli(q.cost_milli),
                            };
                            Err(Failure::new(error.error_code(), error))
                        }
                    });
                actions.push(action(
                    "demand_independence",
                    json!({"target":enemy}),
                    quote,
                ));
            }
            let peace_args = json!({"target": enemy,
                "provinces": args.optional::<Vec<u32>>("provinces")?.unwrap_or_default(),
                "ducats_loans": args.optional::<u32>("ducats_loans")?.unwrap_or(0)});
            let crate::Command::MakePeaceWithDucats {
                provinces,
                ducats_loans,
                ..
            } = command_args::decode("make_peace", peace_args.as_object().unwrap(), country)?
            else {
                unreachable!()
            };
            let quote = world.quote_peace_order(
                country,
                enemy,
                crate::PeaceTerms {
                    provinces: &provinces,
                    ducats_loans,
                    ..Default::default()
                },
                date,
            );
            let quote = match quote {
                Ok(quote) => {
                    let error = (!quote.accepted).then(|| PeaceError::InsufficientScore {
                        score: format_warscore_milli(quote.score_milli),
                        cost: format_warscore_milli(quote.cost_milli),
                    });
                    let mut result = action(
                        "make_peace",
                        peace_args,
                        error.map_or(Ok(Value::Null), |e| Err(Failure::new(e.error_code(), e))),
                    );
                    result["quote"] = json!({"ducats": quote.ducats, "score_milli": quote.score_milli,
                        "cost_milli": quote.cost_milli, "truce_until": quote.truce_until});
                    result
                }
                Err(e) => action(
                    "make_peace",
                    peace_args,
                    Err(Failure::new(e.error_code(), e)),
                ),
            };
            actions.push(quote);
        } else if scope == "government" {
            if !world.is_playable_country(country) {
                return Err(Failure::new(
                    crate::GovernmentReformBlock::NoPermission.error_code(),
                    "Country cannot change its government",
                ));
            }
            let filter = args.optional::<String>("reform_id")?;
            if filter.as_deref().is_some_and(|id| id.trim().is_empty()) {
                return Err(args.invalid("reform_id"));
            }
            let humans = [country];
            let candidates = match &filter {
                Some(id) => vec![id.trim().to_owned()],
                None => crate::query::visible_reform_ids(world, country, date, Some(&humans)),
            };
            for reform_id in candidates {
                let quote = world.quote_government_reform(country, &reform_id, date, Some(&humans));
                let action_args = json!({
                    "reform_id": reform_id,
                    "expected_government": quote.expected_government.clone(),
                    "expected_current": quote.expected_current.clone(),
                    "expected_cost_milli": quote.expected_cost_milli,
                });
                let result = if quote.available {
                    Ok(json!({}))
                } else {
                    let code = quote.error_code().unwrap_or("government.unavailable");
                    Err(Failure::new(code, code))
                };
                let mut entry = action("enact_government_reform", action_args, result);
                entry["quote"] = json!(quote);
                actions.push(entry);
            }
            if filter.is_none()
                && let Ok(quote) = world.quote_government_rank_upgrade(country, date)
            {
                let result = match quote.reason {
                    Some(block) => Err(Failure::new(block.error_code(), block.error_code())),
                    None => Ok(json!({})),
                };
                let mut entry = action(
                    "upgrade_government_rank",
                    json!({"expected": quote}),
                    result,
                );
                entry["quote"] = json!(quote);
                actions.push(entry);
            }
        } else if scope == "government_mechanics" {
            if !world.is_playable_country(country) {
                return Err(Failure::new(
                    crate::MechanicBlock::NoPermission.error_code(),
                    "Country cannot use government mechanics",
                ));
            }
            for key in values.keys() {
                if key != "mechanic_id" {
                    return Err(args.invalid(key));
                }
            }
            let filter = args.optional::<String>("mechanic_id")?;
            if filter.as_deref().is_some_and(|id| id.trim().is_empty()) {
                return Err(args.invalid("mechanic_id"));
            }
            let humans = [country];
            let view = crate::query::build_government_mechanics(
                world,
                country,
                date,
                Some(&humans),
                false,
            );
            for mechanic in view.mechanics {
                if filter
                    .as_deref()
                    .is_some_and(|id| id != mechanic.id.as_str())
                {
                    continue;
                }
                for interaction in mechanic.interactions {
                    let mut action_args = json!({
                        "mechanic_id": &mechanic.id,
                        "interaction_id": &interaction.id,
                    });
                    if let Some(expected) = &interaction.expected {
                        action_args["expected"] = json!(expected);
                    }
                    let available = interaction.available && interaction.can_submit;
                    let result = if available {
                        Ok(json!({}))
                    } else {
                        let code = interaction
                            .block
                            .map(|block| block.error_code())
                            .unwrap_or("mechanic.unsupported_effect");
                        Err(Failure::new(code, code))
                    };
                    let mut entry = action("use_government_interaction", action_args, result);
                    entry["quote"] = interaction
                        .quote
                        .as_ref()
                        .map_or(Value::Null, |quote| json!(quote));
                    entry["can_submit"] = json!(available);
                    actions.push(entry);
                }
            }
        } else if scope == "parliament" {
            actions = self.parliament_actions(values, country, date)?;
        } else if scope == "policies" {
            use crate::PolicyBlock;
            if !world.is_playable_country(country) {
                return Err(Failure::new(
                    PolicyBlock::InvalidScope.error_code(),
                    "Country cannot use policies",
                ));
            }
            for key in values.keys() {
                if key != "policy_id" {
                    return Err(args.invalid(key));
                }
            }
            let filter = match values.get("policy_id") {
                None => None,
                Some(Value::String(id)) if !id.trim().is_empty() && id.trim() == id => {
                    Some(id.clone())
                }
                Some(_) => return Err(args.invalid("policy_id")),
            };
            let humans = [country];
            let view = crate::query::build_policies(
                world,
                country,
                date,
                Some(&humans),
                false,
                filter.as_deref(),
            );
            for policy in view.policies {
                let crate::query::PolicyEntryView {
                    id,
                    enable,
                    disable,
                    ..
                } = policy;
                for action_view in [enable, disable] {
                    let mut action_args = json!({
                        "policy_id": id,
                        "active": action_view.active,
                    });
                    if let Some(expected) = &action_view.expected {
                        action_args["expected"] = json!(expected);
                    }
                    let available = action_view.can_submit && action_view.available;
                    let result = if available {
                        Ok(json!({}))
                    } else {
                        let code = action_view
                            .block
                            .map(|block| block.error_code())
                            .unwrap_or("policy.unsupported");
                        Err(Failure::new(code, code))
                    };
                    let mut entry = action("set_policy", action_args, result);
                    entry["quote"] = json!(action_view.quote);
                    entry["available"] = json!(available);
                    entry["can_submit"] = json!(action_view.can_submit);
                    entry["block"] = json!(action_view.block);
                    actions.push(entry);
                }
            }
        } else if scope == "faith_resources" {
            if !world.is_playable_country(country) {
                return Err(Failure::new(
                    crate::FaithBlock::Inactive.error_code(),
                    "Country cannot use faith resources",
                ));
            }
            for key in values.keys() {
                if key != "focus_id" {
                    return Err(args.invalid(key));
                }
            }
            let filter = args.optional::<String>("focus_id")?;
            if filter
                .as_deref()
                .is_some_and(|id| id.trim().is_empty() || id.trim() != id)
            {
                return Err(args.invalid("focus_id"));
            }
            let humans = [country];
            let view =
                crate::query::build_faith_resources(world, country, date, Some(&humans), false);
            if filter.is_none() {
                for row in &view.aspects {
                    let mut entry = action(
                        "change_church_aspect",
                        json!({"action":row.action,"revision":view.revision}),
                        Ok(json!(row)),
                    );
                    entry["available"] = json!(row.block.is_none() && view.can_submit);
                    actions.push(entry);
                }
            }
            let selected: Vec<&str> = match filter.as_deref() {
                Some(id) => view
                    .focuses
                    .iter()
                    .filter(|focus| focus.id == id)
                    .map(|focus| focus.id.as_str())
                    .collect(),
                None => view.focuses.iter().map(|focus| focus.id.as_str()).collect(),
            };
            if selected.is_empty() {
                if let Some(id) = filter.as_deref() {
                    actions.push(faith_focus_action(
                        world,
                        country,
                        id,
                        true,
                        date,
                        Some(&humans),
                    ));
                }
            } else {
                for focus_id in selected {
                    for active in [true, false] {
                        actions.push(faith_focus_action(
                            world,
                            country,
                            focus_id,
                            active,
                            date,
                            Some(&humans),
                        ));
                    }
                }
            }
        } else {
            return Err(args.invalid("scope"));
        }
        Ok(json!({"scope": scope, "actions": actions}))
    }
}
