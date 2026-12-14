// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Army, CountryEstateState, Fleet, GameDate, MilitaryState, Money, SAVE_SCHEMA_VERSION,
    SaveEnvelope, ShipKind, Simulation,
    query::{CountryRow, LedgerPage, LedgerPageKind, QueryError, QueryRequest, QueryResponse},
};
use augustus_net::lobby::Source;
use std::collections::BTreeMap;

fn forces<'a>(
    sight: &[u8],
    armies: impl Iterator<Item = &'a Army>,
    fleets: impl Iterator<Item = &'a Fleet>,
) -> Result<()> {
    for army in armies {
        if army.country == "MNG"
            || army.country == "ENG"
                && (sight.get(army.province as usize) != Some(&2)
                    || army.movement.as_ref().is_some_and(|m| m.legs().len() > 1))
        {
            return Err(format!("foreign army leaked at {}", army.province).into());
        }
    }
    for f in fleets {
        if f.country == "MNG"
            || f.country == "ENG"
                && (sight.get(f.province as usize) != Some(&2)
                    || f.movement.as_ref().is_some_and(|m| m.path.len() > 1))
        {
            return Err(format!("foreign fleet leaked at {}", f.province).into());
        }
    }
    Ok(())
}

fn public_estate_map(state: &CountryEstateState) -> BTreeMap<String, Vec<String>> {
    state
        .slots
        .iter()
        .map(|(estate_id, slot)| {
            (
                estate_id.clone(),
                slot.privileges.iter().map(|p| p.id.clone()).collect(),
            )
        })
        .collect()
}

fn placeholder_granted_on() -> GameDate {
    GameDate::new(1, 1, 1).expect("valid epoch date")
}

fn estate_view_is_public_only(state: &CountryEstateState) -> bool {
    state.crown_land_milli == 0
        && state.active_agenda.is_none()
        && state.pending_diet_offers.is_empty()
        && state.interaction_cooldowns.is_empty()
        && state.slots.values().all(|slot| {
            slot.loyalty_milli == 0
                && slot.land_share_milli == 0
                && slot.influence_modifiers.is_empty()
                && slot.loyalty_modifiers.is_empty()
                && slot.privileges.iter().all(|privilege| {
                    privilege.cooldown_until.is_none()
                        && privilege.granted_on == placeholder_granted_on()
                })
        })
}

fn known_to_shadow(world: &World, shadow: &World, tag: &str) -> bool {
    world.owned_land_provinces(tag).any(|id| {
        shadow
            .player_visibility()
            .get(id as usize)
            .copied()
            .unwrap_or(0)
            > 0
    })
}

fn audit_estates(world: &World, shadow: &World, own: &str) -> Result<()> {
    if shadow.estates().rng_count() != 0 {
        return Err("estate rng leaked".into());
    }
    if shadow.estates().countries.contains_key("MNG") && own != "MNG" {
        return Err("Ming estate state leaked".into());
    }
    let Some(expected_own) = world.estates().countries.get(own) else {
        return Err(format!("missing authoritative estate state for {own}").into());
    };
    let Some(got_own) = shadow.estates().countries.get(own) else {
        return Err(format!("own estate state missing for {own}").into());
    };
    if got_own != expected_own {
        return Err(format!("own estate state mismatch for {own}").into());
    }
    if got_own.crown_land_milli == 0 || got_own.slots.is_empty() {
        return Err(format!("own estate state redacted for {own}").into());
    }
    for (tag, expected) in &world.estates().countries {
        if tag == own {
            continue;
        }
        match shadow.estates().countries.get(tag) {
            Some(got) => {
                if !known_to_shadow(world, shadow, tag) {
                    return Err(format!("unknown country estate state leaked: {tag}").into());
                }
                if !estate_view_is_public_only(got)
                    || public_estate_map(got) != public_estate_map(expected)
                {
                    return Err(format!("foreign estate state leaked: {tag}").into());
                }
            }
            None => {
                if known_to_shadow(world, shadow, tag) {
                    return Err(format!("known foreign privileges missing: {tag}").into());
                }
            }
        }
    }
    Ok(())
}

fn memory(w: &World) -> Result<()> {
    forces(
        w.player_visibility(),
        w.armies().values(),
        w.fleets().values(),
    )?;
    for (tag, c) in w.country_entries() {
        if tag != "FRA"
            && (!c.finances.treasury().is_zero()
                || !c.finances.loans().is_empty()
                || w.country_manpower(tag).is_some()
                || [
                    c.monarch_power.adm,
                    c.monarch_power.dip,
                    c.monarch_power.mil,
                ] != [0; 3])
        {
            return Err(format!("private economy leaked: {tag}").into());
        }
    }
    let diplomacy = serde_json::to_value(w.diplomacy())?;
    if diplomacy["diplomats"]
        .as_object()
        .ok_or("no diplomats field")?
        .keys()
        .any(|t| t != "FRA")
    {
        return Err("foreign diplomats".into());
    }
    let military = serde_json::to_value(w.military())?;
    let empty = serde_json::to_value(MilitaryState::default())?;
    for field in ["general_random", "siege_random", "random", "war_plans"] {
        if military[field] != empty[field] {
            return Err(format!("leaked {field}").into());
        }
    }
    if !w.script_state().scheduled_events.is_empty()
        || [
            w.script_state().rng.count(),
            w.colonies().rng.count(),
            w.rebels().rng.count(),
            w.institutions().rng.count(),
        ] != [0; 4]
    {
        return Err("scheduled events or random state leaked".into());
    }
    if w.estates().rng_count() != 0 {
        return Err("estate rng leaked into shadow".into());
    }
    let fra = w
        .estates()
        .countries
        .get("FRA")
        .ok_or("missing own estate state for FRA")?;
    if fra.crown_land_milli == 0 || fra.slots.is_empty() {
        return Err("own estate state redacted for FRA".into());
    }
    if w.estates().countries.contains_key("MNG") {
        return Err("Ming estate state leaked into FRA shadow".into());
    }
    for (tag, state) in &w.estates().countries {
        if tag != "FRA" && !estate_view_is_public_only(state) {
            return Err(format!("foreign estate state leaked: {tag}").into());
        }
    }
    if w.fleets().values().any(|f| f.country == "MNG") {
        return Err("Ming patrol fleet leaked into FRA shadow".into());
    }
    Ok(())
}

fn rows<T>(list: &[CountryRow<Option<T>>], limited: bool, world: &World) -> Result<()> {
    if !list.iter().any(|r| r.tag == "FRA")
        || !list.iter().any(|r| r.tag == "ENG")
        || list.iter().any(|r| {
            r.tag == "MNG"
                || r.stats.is_some()
                    != (r.tag == "FRA"
                        || !limited
                        || world
                            .diplomacy()
                            .subject(&r.tag)
                            .is_some_and(|s| s.overlord == "FRA"))
        })
    {
        return Err(format!("invalid ledger visibility limited={limited}").into());
    }
    Ok(())
}

fn ledger(s: &mut Session, limited: bool) -> Result<()> {
    for (i, page) in [
        LedgerPageKind::Army,
        LedgerPageKind::Navy,
        LedgerPageKind::Economy,
    ]
    .into_iter()
    .enumerate()
    {
        s.fast.send_query(
            i as u64,
            serde_json::to_vec(&QueryRequest::LedgerPage { page })?,
        )?;
        let out = wait(&mut s.room, &mut s.fast, |_, p| !p.query_replies.is_empty())?;
        let reply = &out.query_replies[0];
        let response: QueryResponse = serde_json::from_slice(&reply.payload)?;
        let QueryResponse::LedgerPage(result) = response else {
            return Err("invalid ledger response".into());
        };
        match (page, result) {
            (LedgerPageKind::Army, LedgerPage::Army(v)) => rows(&v, limited, s.room.world())?,
            (LedgerPageKind::Navy, LedgerPage::Navy(v)) => rows(&v, limited, s.room.world())?,
            (LedgerPageKind::Economy, LedgerPage::Economy(v)) => rows(&v, limited, s.room.world())?,
            _ => return Err("wrong page".into()),
        }
    }
    Ok(())
}

// Stage a change relative to the immutable bookmark, so checking unknown
// territory does not depend on a random war ending during the audit.
struct FleetFixture {
    mng: u32,
    eng_hidden: u32,
    eng_visible: u32,
    fra: u32,
}

struct Territory {
    base: Opening,
    changed: Opening,
    hidden_id: u32,
    army_id: u32,
    fleets: FleetFixture,
}

fn inject_estates(o: &Opening, game: &mut Value) -> Result<()> {
    let rules = o.world.estate_rules();
    let ids: Vec<String> = ["estate_church", "estate_nobles", "estate_burghers"]
        .into_iter()
        .filter(|id| rules.definitions.iter().any(|d| d.id == *id))
        .map(str::to_owned)
        .collect();
    if ids.len() < 2 {
        return Err("missing generic estate definitions".into());
    }
    let date = o.scenario.date;
    let date_text = date.to_string();
    let interactions: Vec<String> = rules
        .crown_land
        .interactions
        .iter()
        .map(|i| i.id.clone())
        .collect();
    let mut countries = serde_json::Map::new();
    for (index, (tag, crown, loyalties)) in [
        ("FRA", 25_000u32, [70_000u32, 55_000, 35_000]),
        ("ENG", 40_000u32, [45_000, 62_000, 48_000]),
        ("MNG", 55_000u32, [33_000, 51_000, 67_000]),
    ]
    .into_iter()
    .enumerate()
    {
        let total_share = 100_000 - crown;
        let count = ids.len() as u32;
        let base_share = total_share / count;
        let remainder = total_share % count;
        let mut slots = serde_json::Map::new();
        for (slot_index, estate_id) in ids.iter().enumerate() {
            let share = base_share + u32::from((slot_index as u32) < remainder);
            let privilege = rules
                .privileges
                .values()
                .find(|p| p.estate_id == *estate_id)
                .map(|p| p.id.clone());
            let mut privileges = Vec::new();
            if let Some(id) = privilege {
                let cooldown = date
                    .checked_add_months(12 + 12 * index as u32)
                    .unwrap_or(date)
                    .to_string();
                privileges.push(json!({
                    "id": id,
                    "granted_on": date_text,
                    "cooldown_until": cooldown,
                }));
            }
            slots.insert(
                estate_id.clone(),
                json!({
                    "loyalty_milli": loyalties.get(slot_index).copied().unwrap_or(50_000),
                    "land_share_milli": share,
                    "privileges": privileges,
                }),
            );
        }
        let estate_id = &ids[index % ids.len()];
        let agenda = rules
            .agendas
            .values()
            .find(|a| a.estate_id == *estate_id)
            .or_else(|| rules.agendas.values().next());
        let mut state = serde_json::Map::new();
        state.insert("crown_land_milli".into(), json!(crown));
        state.insert("slots".into(), Value::Object(slots));
        if let Some(agenda) = agenda {
            let expires = date.checked_add_days(365).unwrap_or(date).to_string();
            state.insert(
                "active_agenda".into(),
                json!({
                    "estate_id": agenda.estate_id,
                    "agenda_id": agenda.id,
                    "started_on": date_text,
                    "expires_on": expires,
                    "target_province": null,
                }),
            );
        }
        let offers: Vec<Value> = ids
            .iter()
            .filter_map(|estate_id| {
                rules
                    .agendas
                    .values()
                    .find(|a| a.estate_id == *estate_id)
                    .map(|a| {
                        json!({
                            "estate_id": estate_id,
                            "agenda_id": a.id,
                            "target_province": null,
                        })
                    })
            })
            .collect();
        if !offers.is_empty() {
            state.insert("pending_diet_offers".into(), json!(offers));
        }
        if let Some(interaction) = interactions.get(index % interactions.len().max(1)) {
            let ready = date
                .checked_add_months(6 + 6 * index as u32)
                .unwrap_or(date)
                .to_string();
            let mut cooldowns = serde_json::Map::new();
            cooldowns.insert(interaction.clone(), json!(ready));
            state.insert("interaction_cooldowns".into(), Value::Object(cooldowns));
        }
        countries.insert(tag.to_owned(), Value::Object(state));
    }
    game["estates"] = json!({
        "countries": Value::Object(countries),
        "rng": {"state": 0xA5A5_1444_8D9B_994Bu64, "count": 7},
    });
    Ok(())
}

fn inject_fleets(
    o: &Opening,
    game: &mut Value,
    hidden_id: u32,
    sight: &[u8],
) -> Result<FleetFixture> {
    let w = &o.world;
    let mng_port = w
        .owned_land_provinces("MNG")
        .find(|&p| {
            p != hidden_id
                && sight.get(p as usize).copied().unwrap_or(0) == 0
                && w.port_sea(p).is_some()
        })
        .ok_or("missing Ming port")?;
    let eng_hidden_port = w
        .owned_land_provinces("ENG")
        .find(|&p| sight.get(p as usize).copied().unwrap_or(0) < 2 && w.port_sea(p).is_some())
        .ok_or("missing hidden English port")?;
    let eng_visible_port = w
        .owned_land_provinces("ENG")
        .find(|&p| sight.get(p as usize).copied().unwrap_or(0) == 2 && w.port_sea(p).is_some())
        .ok_or("missing visible English port")?;
    let fra_port = w
        .owned_land_provinces("FRA")
        .find(|&p| sight.get(p as usize).copied().unwrap_or(0) == 2 && w.port_sea(p).is_some())
        .ok_or("missing French port")?;
    let mng_ship = w
        .ship_model("MNG", ShipKind::Light)
        .ok_or("missing Ming light ship model")?;
    let eng_ship = w
        .ship_model("ENG", ShipKind::Light)
        .ok_or("missing English light ship model")?;
    let fra_ship = w
        .ship_model("FRA", ShipKind::Light)
        .ok_or("missing French light ship model")?;
    let node = w
        .trade_graph()
        .nodes()
        .iter()
        .find(|(_, node)| node.members.iter().any(|&p| w.port_sea(p).is_some()))
        .map(|(id, _)| id.clone())
        .or_else(|| w.trade_graph().nodes().keys().next().cloned())
        .ok_or("missing trade node")?;
    let base = u32::try_from(game["naval"]["last_id"].as_u64().unwrap_or(0)).unwrap_or(0);
    let mng = base + 1;
    let eng_hidden = base + 2;
    let eng_visible = base + 3;
    let fra = base + 4;
    let last_id = base + 8;
    let mission = json!({"kind": "protect_trade", "node_id": node});
    let fleets = game["naval"]["fleets"]
        .as_object_mut()
        .ok_or("missing naval fleets")?;
    let mut mng_ships = serde_json::Map::new();
    mng_ships.insert((base + 5).to_string(), json!(mng_ship.id));
    let mut eng_hidden_ships = serde_json::Map::new();
    eng_hidden_ships.insert((base + 6).to_string(), json!(eng_ship.id));
    let mut eng_visible_ships = serde_json::Map::new();
    eng_visible_ships.insert((base + 7).to_string(), json!(eng_ship.id));
    let mut fra_ships = serde_json::Map::new();
    fra_ships.insert((base + 8).to_string(), json!(fra_ship.id));
    fleets.insert(
        mng.to_string(),
        json!({"country":"MNG","province":mng_port,"ships":Value::Object(mng_ships),"movement":null,"mission":mission}),
    );
    fleets.insert(
        eng_hidden.to_string(),
        json!({"country":"ENG","province":eng_hidden_port,"ships":Value::Object(eng_hidden_ships),"movement":null,"mission":mission}),
    );
    fleets.insert(
        eng_visible.to_string(),
        json!({"country":"ENG","province":eng_visible_port,"ships":Value::Object(eng_visible_ships),"movement":null,"mission":mission}),
    );
    fleets.insert(
        fra.to_string(),
        json!({"country":"FRA","province":fra_port,"ships":Value::Object(fra_ships),"movement":null,"mission":null}),
    );
    game["naval"]["last_id"] = json!(last_id);
    Ok(FleetFixture {
        mng,
        eng_hidden,
        eng_visible,
        fra,
    })
}

fn territory(o: &Opening) -> Result<Territory> {
    let w = &o.world;
    let sight = w.visibility_for(Some("FRA"));
    let id = w
        .owned_land_provinces("MNG")
        .find(|&id| sight[id as usize] == 0 && Some(id) != w.country("MNG").and_then(|c| c.capital))
        .ok_or("no unexplored Ming province")?;
    let mut game = serde_json::to_value(SavedGame::capture_observing(
        w,
        &Simulation::new(o.scenario.date),
    ))?;
    inject_estates(o, &mut game)?;
    let fleets = inject_fleets(o, &mut game, id, &sight)?;
    let army_id = *w
        .armies()
        .iter()
        .find(|(_, a)| a.country == "ENG" && sight[a.province as usize] < 2)
        .ok_or("missing hidden English army")?
        .0;
    let make_save = |game: Value| -> Result<SaveEnvelope> {
        Ok(SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: String::new(),
            opening_date: o.scenario.date,
            debug_tainted: false,
            game: serde_json::from_value(game)?,
        })
    };
    let mut scenario = o.scenario.clone();
    scenario.source = Source::CleanSave;
    let base = Opening {
        world: w.clone(),
        scenario: scenario.clone(),
        save: Some(make_save(game.clone())?),
    };
    let changed_game = &mut game;
    let p = &mut changed_game["provinces"][id.to_string()];
    p["owner"] = json!("KOR");
    p["controller"] = json!("KOR");
    // Station the English army in Caux for the second run. The first run
    // leaves it at its historical station outside French line of sight.
    changed_game["military"]["armies"][army_id.to_string()]["province"] = json!(167);
    let age = w
        .age_rules()
        .definitions
        .iter()
        .find(|a| a.id == w.ages().current_age)
        .ok_or("missing opening age")?;
    let objective = &age.objectives.first().ok_or("missing objective")?.id;
    let ability = &age.abilities.first().ok_or("missing ability")?.id;
    let disaster = &w
        .disaster_rules()
        .definitions
        .first()
        .ok_or("missing disaster")?
        .id;
    for (tag, points) in [("FRA", 17), ("ENG", 43), ("MNG", 89)] {
        let state = &mut changed_game["ages"]["countries"][tag];
        state["splendor"] = json!(points);
        state["completed_objectives"] = if tag == "FRA" {
            json!([])
        } else {
            json!([objective])
        };
        state["has_had_golden_age"] = json!(tag != "FRA");
        if tag != "FRA" {
            state["abilities"] = json!([ability]);
            state["golden_age_until"] = json!(o.scenario.date.checked_add_months(12));
            changed_game["disasters"]["active"][tag] =
                json!({"id": disaster, "started_on": o.scenario.date});
        }
        changed_game["disasters"]["progress"][tag][disaster.as_str()] = json!(points * 1000);
    }
    let changed = Opening {
        world: w.clone(),
        scenario,
        save: Some(make_save(game)?),
    };
    Ok(Territory {
        base,
        changed,
        hidden_id: id,
        army_id,
        fleets,
    })
}

fn audit_country(
    world: &World,
    shadow: &World,
    own: &str,
    packets: &[capture::Packet],
    fleets: &FleetFixture,
) -> Result<()> {
    let age = world.ages().countries.get(own).cloned().unwrap_or_default();
    let progress = world
        .disasters()
        .progress
        .get(own)
        .cloned()
        .unwrap_or_default();
    let known = |tag: &str| {
        tag == own
            || world
                .owned_land_provinces(tag)
                .any(|id| shadow.player_visibility()[id as usize] > 0)
    };
    for packet in packets {
        let d = &packet.delta;
        let l = &d.lists;
        if d.target != SeatSyncTarget::Country(own.into())
            || l.own_age_splendor.is_some_and(|v| v != age.splendor)
            || l.own_age_objectives
                .as_ref()
                .is_some_and(|v| *v != age.completed_objectives)
            || l.own_had_golden_age
                .is_some_and(|v| v != age.has_had_golden_age)
            || l.own_disaster_progress
                .as_ref()
                .is_some_and(|v| *v != progress)
            || l.own_estates
                .as_ref()
                .is_some_and(|v| v.as_ref() != world.estates().countries.get(own))
        {
            return Err(format!("foreign age, disaster, or estate data for {own}").into());
        }
        let t = &d.tables;
        if t.age_abilities
            .iter()
            .any(|(k, v)| v.is_some() && !known(k))
            || t.golden_age_until
                .iter()
                .any(|(k, v)| v.is_some() && !known(k))
            || t.active_disasters
                .iter()
                .any(|(k, v)| v.is_some() && !known(k))
            || t.estate_privileges
                .iter()
                .any(|(k, v)| v.is_some() && !known(k))
            || t.estate_privileges
                .keys()
                .any(|k| k == "MNG" && own != "MNG")
            || d.countries
                .iter()
                .any(|(k, v)| v.absolutism_milli.is_some() && !known(k))
        {
            return Err(format!("unknown country data for {own}").into());
        }
    }
    if shadow
        .ages()
        .countries
        .get(own)
        .cloned()
        .unwrap_or_default()
        != age
        || shadow
            .disasters()
            .progress
            .get(own)
            .cloned()
            .unwrap_or_default()
            != progress
        || shadow.disasters().progress.keys().any(|t| t != own)
        || shadow.ages().countries.iter().any(|(t, a)| {
            t != own
                && (a.splendor != 0 || !a.completed_objectives.is_empty() || a.has_had_golden_age)
        })
    {
        return Err(format!("private state mismatch for {own}").into());
    }
    audit_estates(world, shadow, own)?;
    match own {
        "FRA" => {
            if !shadow.fleets().contains_key(&fleets.fra) {
                return Err("own patrol fleet missing from FRA shadow".into());
            }
            for fleet in shadow.fleets().values() {
                if fleet.country == "MNG" {
                    return Err("Ming patrol fleet leaked into FRA shadow".into());
                }
                if shadow
                    .player_visibility()
                    .get(fleet.province as usize)
                    .copied()
                    .unwrap_or(0)
                    != 2
                {
                    return Err("hidden patrol fleet leaked into FRA shadow".into());
                }
            }
            for id in [fleets.eng_visible, fleets.eng_hidden] {
                let Some(authority_fleet) = world.fleets().get(&id) else {
                    continue;
                };
                let visible = shadow
                    .player_visibility()
                    .get(authority_fleet.province as usize)
                    .copied()
                    .unwrap_or(0)
                    == 2;
                let present = shadow.fleets().get(&id);
                if visible {
                    if present.is_none_or(|fleet| fleet.mission != authority_fleet.mission) {
                        return Err(
                            "visible patrol fleet or mission missing from FRA shadow".into()
                        );
                    }
                } else if present.is_some() {
                    return Err("hidden patrol fleet leaked into FRA shadow".into());
                }
            }
        }
        "ENG" => {
            if !shadow.fleets().contains_key(&fleets.eng_hidden)
                || !shadow.fleets().contains_key(&fleets.eng_visible)
            {
                return Err("own English fleets missing from ENG shadow".into());
            }
        }
        "MNG" if !shadow.fleets().contains_key(&fleets.mng) => {
            return Err("own Ming fleet missing from MNG shadow".into());
        }
        _ => {}
    }
    Ok(())
}

fn query_rpc(s: &mut Session, request_id: u64, request: &QueryRequest) -> Result<QueryResponse> {
    s.fast
        .send_query(request_id, serde_json::to_vec(request)?)?;
    let out = wait(&mut s.room, &mut s.fast, |_, p| !p.query_replies.is_empty())?;
    let reply = &out.query_replies[0];
    Ok(serde_json::from_slice(&reply.payload)?)
}

pub fn privacy(o: &Opening) -> Result<Value> {
    let territory = territory(o)?;
    let id = territory.hidden_id;
    let army_id = territory.army_id;
    let fleets = &territory.fleets;
    let mut counts = vec![];
    for (opening, tag, limited) in [
        (&territory.base, "MNG", false),
        (&territory.changed, "ENG", true),
    ] {
        let mut s = Session::new(opening, Some(tag), true, limited)?;
        if limited {
            if !s.room.world().fleets().values().any(|f| f.country == "MNG") {
                return Err("missing Ming fleet".into());
            }
            if s.room.world().province(id).and_then(|p| p.owner.as_deref()) != Some("KOR") {
                return Err("missing territory change".into());
            }
            let eng = s.other.as_mut().ok_or("missing ENG")?;
            eng.send_command(Command::MoveArmy {
                country: "ENG".into(),
                army_id,
                destination: 168,
            })?;
            eng.send_command(Command::AppendArmyWaypoint {
                country: "ENG".into(),
                army_id,
                destination: 167,
            })?;
            wait(&mut s.room, eng, |_, p| {
                p.receipts.iter().any(|r| r.sequence == 2)
            })?;
            s.sync()?;
            let legs = |w: &World| {
                w.armies()
                    .get(&army_id)
                    .and_then(|a| a.movement.as_ref())
                    .map_or(0, |m| m.legs().len())
            };
            if legs(s.room.world()) < 2 || legs(s.fast.shadow().ok_or("no FRA shadow")?) != 1 {
                return Err("expected only the first leg of the English march".into());
            }
        }
        ledger(&mut s, limited)?;
        let foreign_quote = query_rpc(
            &mut s,
            10,
            &QueryRequest::FleetTradeMissionQuote {
                fleet_id: fleets.eng_hidden,
            },
        )?;
        if foreign_quote != QueryResponse::Error(QueryError::UnavailableTarget) {
            return Err("foreign fleet quote was not rejected".into());
        }
        let own_quote = query_rpc(
            &mut s,
            11,
            &QueryRequest::FleetTradeMissionQuote {
                fleet_id: fleets.fra,
            },
        )?;
        let QueryResponse::FleetTradeMissionQuote(quotes) = own_quote else {
            return Err("missing own fleet trade quote".into());
        };
        if quotes.is_empty() || !quotes.iter().any(|q| q.fleet_added_power > Money::ZERO) {
            return Err("own fleet trade quote lacks sea nodes".into());
        }
        let overview = query_rpc(&mut s, 12, &QueryRequest::EstatesOverview)?;
        let QueryResponse::EstatesOverview(overview) = overview else {
            return Err("missing estates overview".into());
        };
        let fra = s
            .room
            .world()
            .estates()
            .countries
            .get("FRA")
            .ok_or("missing FRA estate state")?;
        if overview.crown_land_milli != fra.crown_land_milli || overview.estates.len() < 2 {
            return Err("estates overview mismatch".into());
        }
        let mut packets = Vec::new();
        let mut peer_packets = 0;
        for i in 0..=25 {
            if i != 0 {
                s.day()?;
                s.sync()?;
            }
            let shadow = s.fast.shadow().ok_or("no FRA shadow")?;
            memory(shadow)?;
            let batch = s.trace.packets(&opening.world)?;
            audit_country(s.room.world(), shadow, "FRA", &batch, fleets)?;
            packets.extend(batch);
            let peer = s
                .other
                .as_ref()
                .and_then(|c| c.shadow())
                .ok_or("missing peer shadow")?;
            let batch = s
                .other_trace
                .as_ref()
                .ok_or("missing peer trace")?
                .packets(&opening.world)?;
            audit_country(s.room.world(), peer, tag, &batch, fleets)?;
            peer_packets += batch.len();
            if shadow.player_visibility()[id as usize] != 0
                || shadow.province(id).and_then(|p| p.owner.as_deref()) != Some("MNG")
            {
                return Err("unknown province changed in shadow".into());
            }
        }
        if peer_packets < 26 {
            return Err("incomplete peer capture".into());
        }
        let mut sight = vec![];
        let mut bases = 0;
        for packet in &packets {
            if let Some(b) = &packet.base {
                sight.clone_from(b);
                bases += 1;
            }
            let d = &packet.delta;
            for &(p, v) in &d.visibility {
                *sight.get_mut(p as usize).ok_or("invalid sight")? = v;
            }
            if d.target != SeatSyncTarget::Country("FRA".into())
                || d.provinces
                    .keys()
                    .any(|&p| sight.get(p as usize) == Some(&0))
            {
                return Err("foreign target or unexplored province in packet".into());
            }
            forces(
                &sight,
                d.tables
                    .armies
                    .values()
                    .flatten()
                    .chain(d.tables.cargo.values().flatten().flat_map(|v| v.values())),
                d.tables.fleets.values().flatten(),
            )?;
        }
        if bases != 1 || packets.len() < 26 {
            return Err("incomplete frame capture".into());
        }
        counts.push(
            json!({"peer":tag,"baselines":bases,"deltas":packets.len()-bases,"limited":limited}),
        );
    }
    Ok(json!({
        "pass":true, "frames":counts, "hidden_transfer":id, "ledger_pages":6,
        "hidden_ming_fleet":true, "english_waypoints_trimmed":true, "leaks":0
    }))
}
