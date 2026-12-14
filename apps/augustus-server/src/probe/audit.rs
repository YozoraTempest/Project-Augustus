// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Army, Fleet, MilitaryState, SAVE_SCHEMA_VERSION, SaveEnvelope, ShipKind, Simulation,
    query::{CountryRow, LedgerPage, LedgerPageKind, QueryRequest, QueryResponse},
};
use augustus_net::lobby::Source;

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
fn territory(o: &Opening) -> Result<(Opening, u32, u32)> {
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
    let p = &mut game["provinces"][id.to_string()];
    p["owner"] = json!("KOR");
    p["controller"] = json!("KOR");
    // The historical loader spawns armies only. Exercise the naval filter
    // with a legal Ming ship in an undiscovered home port.
    let port = w
        .owned_land_provinces("MNG")
        .find(|&p| p != id && sight[p as usize] == 0 && w.port_sea(p).is_some())
        .ok_or("missing Ming port")?;
    let ship = ShipKind::ALL
        .into_iter()
        .find_map(|kind| w.ship_model("MNG", kind))
        .ok_or("missing Ming ship model")?;
    game["naval"]["fleets"]["1"] =
        json!({"country":"MNG","province":port,"ships":{"2":ship.id},"movement":null});
    game["naval"]["last_id"] = json!(2);
    // Station the English army in Caux for the second run. The first run
    // leaves it at its historical station outside French line of sight.
    let army_id = *w
        .armies()
        .iter()
        .find(|(_, a)| a.country == "ENG" && sight[a.province as usize] < 2)
        .ok_or("missing hidden English army")?
        .0;
    game["military"]["armies"][army_id.to_string()]["province"] = json!(167);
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
        let state = &mut game["ages"]["countries"][tag];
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
            game["disasters"]["active"][tag] =
                json!({"id": disaster, "started_on": o.scenario.date});
        }
        game["disasters"]["progress"][tag][disaster.as_str()] = json!(points * 1000);
    }
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: String::new(),
        opening_date: o.scenario.date,
        debug_tainted: false,
        game: serde_json::from_value(game)?,
    };
    let mut scenario = o.scenario.clone();
    scenario.source = Source::CleanSaveV7;
    Ok((
        Opening {
            world: w.clone(),
            scenario,
            save: Some(save),
        },
        id,
        army_id,
    ))
}

fn audit_country(
    world: &World,
    shadow: &World,
    own: &str,
    packets: &[capture::Packet],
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
        {
            return Err(format!("foreign age or disaster data for {own}").into());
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
    Ok(())
}

pub fn privacy(o: &Opening) -> Result<Value> {
    let (changed, id, army_id) = territory(o)?;
    let mut counts = vec![];
    for (opening, tag, limited) in [(o, "MNG", false), (&changed, "ENG", true)] {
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
        let mut packets = Vec::new();
        let mut peer_packets = 0;
        for i in 0..=25 {
            if i != 0 {
                s.day()?;
                s.sync()?;
            }
            let shadow = s.fast.shadow().ok_or("no FRA shadow")?;
            memory(shadow)?;
            let batch = s.trace.packets(&o.world)?;
            audit_country(s.room.world(), shadow, "FRA", &batch)?;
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
                .packets(&o.world)?;
            audit_country(s.room.world(), peer, tag, &batch)?;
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
