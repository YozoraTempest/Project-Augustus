// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Army, CountryEstateState, CountryPapacySlot, Fleet, GameDate, HreState, MilitaryState, Money,
    PapacyState, RandomStream, SAVE_SCHEMA_VERSION, SaveEnvelope, ShipKind, Simulation,
    query::{CountryRow, LedgerPage, LedgerPageKind, QueryError, QueryRequest, QueryResponse},
};
use augustus_net::lobby::Source;
use std::collections::{BTreeMap, BTreeSet};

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

fn audit_hre(world: &World, shadow: &World, own: &str) -> Result<()> {
    let expected = world.hre();
    let got = shadow.hre();
    let known = |tag: &str| tag == own || known_to_shadow(world, shadow, tag);
    let electors: BTreeSet<String> = expected
        .electors
        .iter()
        .filter(|tag| known(tag))
        .cloned()
        .collect();
    let elector_votes: BTreeMap<String, String> = expected
        .elector_votes
        .iter()
        .filter(|(elector, candidate)| known(elector) && known(candidate))
        .map(|(elector, candidate)| (elector.clone(), candidate.clone()))
        .collect();
    let free_cities: BTreeSet<String> = expected
        .free_cities
        .iter()
        .filter(|tag| known(tag))
        .cloned()
        .collect();
    let catholic_league: BTreeSet<String> = expected
        .catholic_league
        .iter()
        .filter(|tag| known(tag))
        .cloned()
        .collect();
    let protestant_league: BTreeSet<String> = expected
        .protestant_league
        .iter()
        .filter(|tag| known(tag))
        .cloned()
        .collect();
    if got.dissolved != expected.dissolved
        || got.emperor != expected.emperor
        || got.authority_milli != expected.authority_milli
        || got.reform_track != expected.reform_track
        || got.enacted_reforms != expected.enacted_reforms
        || got.electors != electors
        || got.elector_votes != elector_votes
        || got.free_cities != free_cities
        || got.dominant_religion != expected.dominant_religion
        || got.religion_locked != expected.religion_locked
        || got.religion_treaty != expected.religion_treaty
        || got.internal_peace != expected.internal_peace
        || got.inheritable != expected.inheritable
        || got.catholic_league != catholic_league
        || got.protestant_league != protestant_league
    {
        return Err(format!("HRE public state mismatch for {own}").into());
    }
    if got.vote_cooldowns.get(own).copied() != expected.vote_cooldowns.get(own).copied() {
        return Err(format!("own vote cooldown mismatch for {own}").into());
    }
    if got.vote_cooldowns.keys().any(|tag| tag != own) {
        return Err(format!("foreign vote cooldown leaked for {own}").into());
    }
    Ok(())
}

fn audit_papacy(world: &World, shadow: &World, own: &str) -> Result<()> {
    let default_rng_state = RandomStream::default().state();
    if shadow.papacy().rng_count() != 0 || shadow.papacy().rng_state() != default_rng_state {
        return Err(format!("papacy rng leaked into {own} shadow").into());
    }
    if shadow.monarch_rng_count() != 0 || shadow.monarch_rng_state() != default_rng_state {
        return Err(format!("monarch rng leaked into {own} shadow").into());
    }
    let expected = world.papacy();
    let got = shadow.papacy();
    if got.papal_tag != expected.papal_tag
        || got.controller != expected.controller
        || got.curia_treasury != expected.curia_treasury
        || got.reform_desire_milli != expected.reform_desire_milli
        || got.reform_desire_scale_permille != expected.reform_desire_scale_permille
        || got.protestant_enabled_on != expected.protestant_enabled_on
        || got.active_golden_bull != expected.active_golden_bull
        || got.crusade_target != expected.crusade_target
        || got.crusade_until != expected.crusade_until
    {
        return Err(format!("papacy public state mismatch for {own}").into());
    }
    match (expected.countries.get(own), got.countries.get(own)) {
        (Some(expected), Some(got)) => {
            if got.invested_influence != expected.invested_influence
                || got.influence_milli != expected.influence_milli
                || got.bought_indulgence_until != expected.bought_indulgence_until
            {
                return Err(format!("own papacy state mismatch for {own}").into());
            }
        }
        (None, None) => {}
        (None, Some(got))
            if got.invested_influence == 0
                && got.influence_milli == 0
                && got.bought_indulgence_until.is_none() => {}
        _ => return Err(format!("own papacy slot mismatch for {own}").into()),
    }
    for (tag, slot) in &got.countries {
        if tag == own {
            continue;
        }
        if slot.influence_milli != 0 || slot.bought_indulgence_until.is_some() {
            return Err(format!("foreign papal private state leaked to {own}: {tag}").into());
        }
        let Some(expected_slot) = expected.countries.get(tag) else {
            return Err(format!("unknown papal slot leaked to {own}: {tag}").into());
        };
        if !known_to_shadow(world, shadow, tag) {
            return Err(format!("unknown country papal state leaked to {own}: {tag}").into());
        }
        if slot.invested_influence != expected_slot.invested_influence {
            return Err(format!("foreign invested influence mismatch for {own}: {tag}").into());
        }
    }
    for (tag, expected_slot) in &expected.countries {
        if tag == own {
            continue;
        }
        let known = known_to_shadow(world, shadow, tag);
        let present = got.countries.get(tag);
        if known && expected_slot.invested_influence > 0 {
            let Some(slot) = present else {
                return Err(
                    format!("known foreign invested state missing for {own}: {tag}").into(),
                );
            };
            if slot.invested_influence != expected_slot.invested_influence {
                return Err(format!("known foreign invested mismatch for {own}: {tag}").into());
            }
        } else if present.is_some() {
            return Err(format!("hidden or uninvested foreign papal slot leaked: {tag}").into());
        }
    }
    if own != "MNG"
        && !known_to_shadow(world, shadow, "MNG")
        && (got.excommunicated.contains_key("MNG") || got.countries.contains_key("MNG"))
    {
        return Err(format!("Ming papal state leaked into {own} shadow").into());
    }
    let expected_excommunicated: BTreeMap<_, _> = expected
        .excommunicated
        .iter()
        .filter(|(tag, _)| tag.as_str() == own || known_to_shadow(world, shadow, tag))
        .map(|(tag, until)| (tag.clone(), *until))
        .collect();
    if got.excommunicated != expected_excommunicated {
        return Err(format!("papacy excommunication visibility mismatch for {own}").into());
    }
    let explored = |id: u32| {
        shadow
            .player_visibility()
            .get(id as usize)
            .copied()
            .unwrap_or(0)
            > 0
    };
    let expected_cardinals: BTreeSet<u32> = expected
        .cardinal_provinces
        .iter()
        .copied()
        .filter(|&id| explored(id))
        .collect();
    if got.cardinal_provinces != expected_cardinals {
        return Err(format!("papacy cardinal visibility mismatch for {own}").into());
    }
    let expected_centers: BTreeMap<u32, String> = expected
        .reformation_centers
        .iter()
        .filter(|(id, _)| explored(**id))
        .map(|(id, religion)| (*id, religion.clone()))
        .collect();
    if got.reformation_centers != expected_centers {
        return Err(format!("reformation center visibility mismatch for {own}").into());
    }
    Ok(())
}

fn audit_hre_provinces(world: &World, shadow: &World, own: &str, hidden_hre: u32) -> Result<()> {
    let hidden_sight = shadow
        .player_visibility()
        .get(hidden_hre as usize)
        .copied()
        .unwrap_or(0);
    if hidden_sight == 0
        && shadow
            .province(hidden_hre)
            .is_some_and(|province| province.hre)
    {
        return Err(format!("unexplored province hre leaked to {own}: {hidden_hre}").into());
    }
    for (&id, expected) in world.province_entries() {
        let sight = shadow
            .player_visibility()
            .get(id as usize)
            .copied()
            .unwrap_or(0);
        if sight == 0 {
            continue;
        }
        let got = shadow.province(id).ok_or("missing province in shadow")?;
        if got.hre != expected.hre {
            return Err(format!("explored province hre mismatch for {own}: {id}").into());
        }
    }
    Ok(())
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
    let default_rng_state = RandomStream::default().state();
    if w.papacy().rng_count() != 0 || w.papacy().rng_state() != default_rng_state {
        return Err("papacy rng leaked into shadow".into());
    }
    if w.monarch_rng_count() != 0 || w.monarch_rng_state() != default_rng_state {
        return Err("monarch rng leaked into shadow".into());
    }
    let fra_papacy = w
        .papacy()
        .countries
        .get("FRA")
        .ok_or("missing own papal slot for FRA")?;
    if fra_papacy.influence_milli == 0 || fra_papacy.bought_indulgence_until.is_none() {
        return Err("own papal private state redacted for FRA".into());
    }
    for (tag, slot) in &w.papacy().countries {
        if tag != "FRA" && (slot.influence_milli != 0 || slot.bought_indulgence_until.is_some()) {
            return Err(format!("foreign papal private state leaked: {tag}").into());
        }
    }
    if w.papacy().countries.contains_key("MNG") || w.papacy().excommunicated.contains_key("MNG") {
        return Err("Ming papal state leaked into FRA shadow".into());
    }
    if !w.hre().vote_cooldowns.contains_key("FRA") {
        return Err("own vote cooldown redacted for FRA".into());
    }
    if w.hre().vote_cooldowns.keys().any(|tag| tag != "FRA") {
        return Err("foreign vote cooldown leaked into FRA shadow".into());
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
    hre_hidden: u32,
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
        hre_hidden: 0,
    })
}

fn inject_hre_and_papacy(
    o: &Opening,
    game: &mut Value,
    hidden_id: u32,
    sight: &[u8],
) -> Result<()> {
    let w = &o.world;
    let date = o.scenario.date;
    if w.province(hidden_id).is_some_and(|province| province.hre) {
        return Err("hidden hre fixture province must start outside the empire".into());
    }
    // The monthly office review retains France's vote only if its capital is imperial.
    let visible_fra = w
        .country("FRA")
        .and_then(|country| country.capital)
        .filter(|&id| sight.get(id as usize).copied().unwrap_or(0) > 0)
        .ok_or("missing visible French capital")?;
    game["provinces"][visible_fra.to_string()]["hre"] = json!(true);
    game["provinces"][hidden_id.to_string()]["hre"] = json!(true);

    let mut hre: HreState = w.hre().clone();
    hre.dissolved = false;
    hre.emperor = Some("HAB".into());
    hre.authority_milli = 42_500;
    hre.electors = [
        "BOH", "BRA", "FRA", "HAB", "KOL", "MAI", "PAL", "SAX", "TRI",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    hre.elector_votes = [
        ("BOH", "FRA"),
        ("BRA", "HAB"),
        ("FRA", "HAB"),
        ("HAB", "HAB"),
        ("KOL", "FRA"),
        ("MAI", "HAB"),
        ("PAL", "HAB"),
        ("SAX", "HAB"),
        ("TRI", "HAB"),
    ]
    .into_iter()
    .map(|(elector, candidate)| (elector.to_owned(), candidate.to_owned()))
    .collect();
    hre.vote_cooldowns = BTreeMap::from([
        ("FRA".to_owned(), date.checked_add_days(30).unwrap_or(date)),
        ("HAB".to_owned(), date.checked_add_days(90).unwrap_or(date)),
    ]);
    hre.free_cities = ["ULM", "HSA"].into_iter().map(str::to_owned).collect();
    hre.enacted_reforms = w
        .hre_rules()
        .nodlc_reforms
        .first()
        .map(|reform| vec![reform.id.clone()])
        .unwrap_or_default();
    if hre.dominant_religion.is_empty() {
        hre.dominant_religion = w.hre_rules().default_dominant_religion.clone();
    }
    if hre.dominant_religion.is_empty() {
        hre.dominant_religion = "catholic".into();
    }
    hre.religion_locked = true;
    hre.religion_treaty = false;
    hre.internal_peace = true;
    hre.inheritable = false;
    hre.catholic_league = ["FRA", "HAB"].into_iter().map(str::to_owned).collect();
    hre.protestant_league = ["ENG"].into_iter().map(str::to_owned).collect();

    let mut papacy: PapacyState = w.papacy().clone();
    papacy.papal_tag = if w.papacy_rules().papal_tag.is_empty() {
        "PAP".into()
    } else {
        w.papacy_rules().papal_tag.clone()
    };
    papacy.controller = Some("PAP".into());
    papacy.curia_treasury = Money::from(987);
    papacy.reform_desire_milli = 12_345;
    papacy.protestant_enabled_on = Some(date);
    papacy.active_golden_bull = w
        .papacy_rules()
        .golden_bulls
        .first()
        .map(|bull| bull.id.clone());
    papacy.crusade_target = Some("MNG".into());
    papacy.crusade_until = date.checked_add_months(24);
    let slot = |influence_milli, invested_influence, months| CountryPapacySlot {
        influence_milli,
        invested_influence,
        bought_indulgence_until: Some(date.checked_add_months(months).unwrap_or(date)),
    };
    papacy.countries = BTreeMap::from([
        ("FRA".into(), slot(111_000, 20, 12)),
        ("HAB".into(), slot(87_000, 30, 24)),
        ("PAP".into(), slot(99_000, 40, 36)),
        ("ENG".into(), slot(65_000, 10, 18)),
        ("MNG".into(), slot(43_000, 50, 48)),
    ]);
    papacy.excommunicated = BTreeMap::from([("HAB".into(), date), ("MNG".into(), date)]);
    papacy.cardinal_provinces = [visible_fra, hidden_id].into_iter().collect();
    let reformation_religion = if w.hre_rules().default_heretic_religion.is_empty() {
        "protestant".to_owned()
    } else {
        w.hre_rules().default_heretic_religion.clone()
    };
    papacy.reformation_centers = BTreeMap::from([
        (visible_fra, reformation_religion.clone()),
        (hidden_id, reformation_religion),
    ]);

    game["hre"] = serde_json::to_value(&hre)?;
    let mut papacy_value = serde_json::to_value(&papacy)?;
    papacy_value["rng"] = json!({"state": 0x5EED_1444_0000_0011u64, "count": 19});
    game["papacy"] = papacy_value;
    game["monarch_rng"] = json!({"state": 0x5EED_1444_0000_0023u64, "count": 23});
    Ok(())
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
    let mut fleets = inject_fleets(o, &mut game, id, &sight)?;
    inject_hre_and_papacy(o, &mut game, id, &sight)?;
    fleets.hre_hidden = id;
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
        if let Some(state) = &l.hre_state
            && (state.vote_cooldowns.keys().any(|tag| tag != own)
                || state.electors.iter().any(|tag| !known(tag))
                || state
                    .elector_votes
                    .iter()
                    .any(|(elector, candidate)| !known(elector) || !known(candidate))
                || state.free_cities.iter().any(|tag| !known(tag))
                || state.catholic_league.iter().any(|tag| !known(tag))
                || state.protestant_league.iter().any(|tag| !known(tag)))
        {
            return Err(format!("HRE visibility leak packet for {own}").into());
        }
        if let Some(state) = &l.papacy_state
            && (state.excommunicated.keys().any(|tag| !known(tag))
                || state.invested_by_country.keys().any(|tag| !known(tag))
                || state.cardinal_provinces.iter().any(|&id| {
                    shadow
                        .player_visibility()
                        .get(id as usize)
                        .copied()
                        .unwrap_or(0)
                        == 0
                })
                || state.reformation_centers.keys().any(|&id| {
                    shadow
                        .player_visibility()
                        .get(id as usize)
                        .copied()
                        .unwrap_or(0)
                        == 0
                }))
        {
            return Err(format!("papacy visibility leak packet for {own}").into());
        }
        if l.own_government_history
            .as_ref()
            .is_some_and(|history| history.as_ref() != world.government_history(own))
        {
            return Err(format!("private government history packet for {own}").into());
        }
        if d.countries
            .iter()
            .any(|(tag, fields)| fields.government.is_some() && !known(tag))
        {
            return Err(format!("unknown government public packet for {own}").into());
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
    if shadow.government_history(own) != world.government_history(own)
        || shadow.government(own) != world.government(own)
    {
        return Err(format!("private government state mismatch for {own}").into());
    }
    for tag in world.country_tags() {
        let Some(country) = shadow.country(tag) else {
            continue;
        };
        if tag != own
            && (country.reform_progress_milli != 0 || shadow.government_history(tag).is_some())
        {
            return Err(format!("private foreign government state for {own}").into());
        }
    }
    audit_estates(world, shadow, own)?;
    audit_hre(world, shadow, own)?;
    audit_papacy(world, shadow, own)?;
    audit_hre_provinces(world, shadow, own, fleets.hre_hidden)?;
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

fn probe_envelope(game: Value, date: GameDate) -> Result<SaveEnvelope> {
    Ok(SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: String::new(),
        debug_tainted: false,
        opening_date: date,
        game: serde_json::from_value(game)?,
    })
}

fn government_probe(o: &Opening) -> Result<Value> {
    use augustus_core::{
        GovernmentHistory, SightDelta, WorldChangeLog,
        sync::{AuthoritativeDelta, ListPatch, SeatFrame, SeatSyncTarget},
    };
    use augustus_net::v4::{
        codec::{self, WireDictionary},
        wire::{CommandResult, Control},
    };

    let opening_world = &o.world;
    let date = o.scenario.date;
    let own = "FRA";
    let Some(own_government) = opening_world.government(own).cloned() else {
        return Ok(json!({"pass": false, "error": "missing FRA government"}));
    };
    let rules = opening_world.government_rules();
    let def = rules
        .government(&own_government.kind)
        .ok_or("missing FRA government definition")?;
    let sight = opening_world.visibility_for(Some(own));
    let dict = WireDictionary::new(opening_world)?;
    let humans = [own];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };

    let (baseline, mut cursor) =
        opening_world.extract_seat_baseline(SeatSyncTarget::Country(own.into()), &sight, frame());
    let baseline_wire = codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &baseline)?)?;
    let before_baseline_bytes = codec::encode_baseline(&dict, &baseline)?.len();
    let mut shadow = opening_world.clone();
    shadow
        .apply_authoritative_baseline(opening_world, &baseline_wire)
        .map_err(|_| "government baseline rejected")?;
    if shadow.government(own) != opening_world.government(own)
        || shadow.government_history(own) != opening_world.government_history(own)
    {
        return Err("government baseline mismatch".into());
    }

    let known = |tag: &str| {
        tag == own
            || opening_world
                .owned_land_provinces(tag)
                .any(|id| sight.get(id as usize).copied().unwrap_or(0) > 0)
    };
    let discovery_target = opening_world
        .country_tags()
        .find(|tag| {
            *tag != own
                && opening_world
                    .country(tag)
                    .and_then(|country| country.government.as_ref())
                    .is_some()
                && !known(tag)
                && opening_world
                    .owned_land_provinces(tag)
                    .any(|id| sight.get(id as usize).copied().unwrap_or(0) == 0)
        })
        .ok_or("no unknown government country")?;
    let discovery_province = opening_world
        .owned_land_provinces(discovery_target)
        .find(|id| sight.get(*id as usize).copied().unwrap_or(0) == 0)
        .ok_or("no hidden discovery province")?;
    let discovery = opening_world.extract_seat_delta(
        &mut cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 2,
            changes: vec![(discovery_province, 2)],
            discovered: vec![],
        }),
    );
    let discovery_wire = codec::encode_delta(&dict, &discovery)?;
    let discovery_decoded = codec::decode_delta(&dict, &discovery_wire)?;
    if discovery_decoded
        .countries
        .get(discovery_target)
        .and_then(|fields| fields.government.as_ref())
        .is_none()
        || discovery_decoded.own.is_some()
        || discovery_decoded.lists.own_government_history.is_some()
    {
        return Err("first discovery government projection mismatch".into());
    }
    let mut discovered_shadow = opening_world.clone();
    discovered_shadow
        .apply_authoritative_baseline(opening_world, &baseline_wire)
        .map_err(|_| "discovery baseline rejected")?;
    discovered_shadow
        .apply_authoritative_patch(opening_world, &discovery_decoded)
        .map_err(|_| "first discovery government patch rejected")?;
    if discovered_shadow.government(discovery_target) != opening_world.government(discovery_target)
        || discovered_shadow
            .country(discovery_target)
            .is_none_or(|country| country.reform_progress_milli != 0)
        || discovered_shadow
            .government_history(discovery_target)
            .is_some()
    {
        return Err("first discovery shadow mismatch".into());
    }
    let first_discovery_bytes = discovery_wire.len();

    let mut long_ever: BTreeSet<String> = rules.reforms.keys().cloned().collect();
    for id in own_government.slots.iter().flatten() {
        long_ever.insert(id.clone());
    }
    if let Some(legacy) = &own_government.legacy {
        long_ever.insert(legacy.clone());
    }
    let long_unlocked: BTreeSet<String> = rules.reforms.keys().cloned().collect();
    let long_opened: BTreeSet<String> = def.tiers.iter().map(|tier| tier.name.clone()).collect();
    let long_remainder = opening_world
        .government_history(own)
        .map_or(0, |history| history.remainder);
    let long_history = GovernmentHistory {
        ever: long_ever,
        unlocked: long_unlocked,
        opened: long_opened,
        remainder: long_remainder,
    };
    let (mut long_baseline, _long_cursor) =
        opening_world.extract_seat_baseline(SeatSyncTarget::Country(own.into()), &sight, frame());
    long_baseline.initial.lists.own_government_history = Some(Some(long_history.clone()));
    let long_baseline_wire = codec::encode_baseline(&dict, &long_baseline)?;
    let long_baseline_bytes = long_baseline_wire.len();
    let long_baseline_decoded = codec::decode_baseline(&dict, &long_baseline_wire)?;
    let mut long_shadow = opening_world.clone();
    long_shadow
        .apply_authoritative_baseline(opening_world, &long_baseline_decoded)
        .map_err(|_| "long government history baseline rejected")?;
    if long_shadow.government_history(own) != Some(&long_history) {
        return Err("long government history mismatch".into());
    }
    let history_delta = AuthoritativeDelta {
        target: SeatSyncTarget::Country(own.into()),
        date,
        month_ticked: false,
        visibility: vec![],
        provinces: Default::default(),
        province_progress: Default::default(),
        countries: Default::default(),
        forgotten: Default::default(),
        bankrupt_until: Default::default(),
        own: None,
        budget: None,
        tables: Default::default(),
        lists: ListPatch {
            own_government_history: Some(Some(long_history.clone())),
            ..Default::default()
        },
        events: vec![],
    };
    let history_delta_wire = codec::encode_delta(&dict, &history_delta)?;
    let history_delta_bytes = history_delta_wire.len();
    let history_delta_decoded = codec::decode_delta(&dict, &history_delta_wire)?;
    let mut history_shadow = opening_world.clone();
    history_shadow
        .apply_authoritative_baseline(opening_world, &baseline_wire)
        .map_err(|_| "history base rejected")?;
    history_shadow
        .apply_authoritative_patch(opening_world, &history_delta_decoded)
        .map_err(|_| "long government history delta rejected")?;
    if history_shadow.government_history(own) != Some(&long_history) {
        return Err("long government history delta mismatch".into());
    }
    let (_, mut quiet_cursor) =
        opening_world.extract_seat_baseline(SeatSyncTarget::Country(own.into()), &sight, frame());
    let quiet = opening_world.extract_seat_delta(
        &mut quiet_cursor,
        frame(),
        &WorldChangeLog {
            month_ticked: true,
            ..Default::default()
        },
        None,
    );
    let quiet_wire = codec::encode_delta(&dict, &quiet)?;
    let quiet_decoded = codec::decode_delta(&dict, &quiet_wire)?;
    if quiet_decoded.lists.own_government_history.is_some()
        || quiet_decoded
            .countries
            .values()
            .any(|fields| fields.government.is_some())
    {
        return Err("monthly settlement resent government state".into());
    }
    let quiet_month_bytes = quiet_wire.len();
    let mut quiet_shadow = opening_world.clone();
    quiet_shadow
        .apply_authoritative_baseline(opening_world, &baseline_wire)
        .map_err(|_| "quiet baseline rejected")?;
    quiet_shadow
        .apply_authoritative_patch(opening_world, &quiet_decoded)
        .map_err(|_| "quiet month delta rejected")?;

    // Run a real command through the net loop on a clean-save variant of the
    // same opening. The balance is seeded to exactly the quoted offer cost.
    let mut game = serde_json::to_value(SavedGame::capture_observing(
        opening_world,
        &Simulation::new(date),
    ))?;
    let first_tier = def.tiers.first().ok_or("monarchy has no first tier")?;
    let first_reform = first_tier
        .reforms
        .iter()
        .find(|id| rules.reform(id).is_some())
        .ok_or("monarchy first tier has no declared reform")?
        .clone();
    let mut seeded_slots = vec![None; def.tiers.len()];
    seeded_slots[0] = Some(first_reform.clone());
    let base_rank =
        if own_government.base_rank == 1 || rules.ranks.contains_key(&own_government.base_rank) {
            own_government.base_rank
        } else {
            1
        };
    game["government_history"][own] = json!({
        "ever": [first_reform],
        "unlocked": [],
        "opened": [first_tier.name],
        "remainder": 0
    });
    let set_progress = |game: &mut Value, progress: i64| -> Result<()> {
        let country = game["countries"]
            .as_array_mut()
            .ok_or("missing saved countries")?
            .iter_mut()
            .find(|country| country["tag"] == own)
            .ok_or("missing saved FRA")?;
        country["reform_progress_milli"] = json!(progress);
        country["government"] = json!({
            "kind": own_government.kind,
            "base_rank": base_rank,
            "slots": seeded_slots
                .iter()
                .map(|slot| slot.clone().map_or(Value::Null, Value::String))
                .collect::<Vec<_>>(),
            "legacy": null
        });
        Ok(())
    };
    set_progress(&mut game, 1_000_000)?;
    let preview_envelope = probe_envelope(game.clone(), date)?;
    let preview = preview_envelope
        .game
        .restore_with_observer(opening_world)
        .map_err(|_| "government probe preview restore failed")?;
    if !preview.world.government_invariant_violations().is_empty() {
        return Err("seeded government invariant violation".into());
    }
    let second_tier_ids: Vec<String> = def
        .tiers
        .get(1)
        .map(|tier| tier.reforms.clone())
        .unwrap_or_default();
    let mut candidate = None;
    for id in second_tier_ids.iter().chain(rules.reforms.keys()) {
        let quote = preview
            .world
            .quote_government_reform(own, id, date, Some(&[own]));
        if quote.available
            && quote.action == Some(augustus_core::GovernmentReformAction::Advance)
            && let Some(cost) = quote.cost_milli
            && cost > 0
        {
            candidate = Some((id.clone(), quote, cost));
            break;
        }
    }
    let (reform_id, quote, cost) = candidate.ok_or("no available second tier reform for FRA")?;
    set_progress(&mut game, cost)?;
    let final_envelope = probe_envelope(game, date)?;
    let mut scenario = o.scenario.clone();
    scenario.source = Source::CleanSave;
    let government_opening = Opening {
        world: opening_world.clone(),
        scenario,
        save: Some(final_envelope),
    };
    let mut session = Session::new(&government_opening, None, true, false)?;
    let startup = session.trace.packets(session.room.world())?;
    let session_before_baseline_bytes: usize = startup
        .iter()
        .filter(|packet| packet.base.is_some())
        .map(|packet| packet.bytes)
        .sum();
    if session_before_baseline_bytes == 0 {
        return Err("missing government probe baseline".into());
    }
    session.fast.send_command(Command::EnactGovernmentReform {
        country: own.into(),
        reform_id: reform_id.clone(),
        expected_government: quote.expected_government.clone(),
        expected_current: quote.expected_current.clone(),
        expected_cost_milli: quote.expected_cost_milli,
    })?;
    let receipt = wait(&mut session.room, &mut session.fast, |_, poll| {
        !poll.receipts.is_empty()
    })?;
    if !receipt
        .receipts
        .iter()
        .any(|receipt| matches!(receipt.result, CommandResult::Applied(_)))
    {
        return Err("second tier government command rejected".into());
    }
    session.sync()?;
    let after_command = session.trace.packets(session.room.world())?;
    let second_tier_delta_bytes: usize = after_command
        .iter()
        .filter(|packet| {
            packet
                .delta
                .countries
                .get(own)
                .is_some_and(|fields| fields.government.is_some())
        })
        .map(|packet| packet.bytes)
        .sum();
    if second_tier_delta_bytes == 0 {
        return Err("missing second tier government delta".into());
    }
    let authority = session.room.world();
    let shadow = session
        .fast
        .shadow()
        .ok_or("missing government probe shadow")?;
    if shadow.government(own) != authority.government(own)
        || shadow.government_history(own) != authority.government_history(own)
        || shadow
            .country(own)
            .map(|country| country.reform_progress_milli)
            != authority
                .country(own)
                .map(|country| country.reform_progress_milli)
    {
        return Err("second tier government shadow mismatch".into());
    }
    let progress_after = authority
        .country(own)
        .map_or(-1, |country| country.reform_progress_milli);
    let _ = session.trace.packets(authority)?;
    session.fast.send_control(Control::Resync)?;
    wait(&mut session.room, &mut session.fast, |_, poll| {
        poll.baselines >= 1
    })?;
    session.sync()?;
    let resync_packets = session.trace.packets(session.room.world())?;
    let after_reform_baseline_bytes: usize = resync_packets
        .iter()
        .filter(|packet| packet.base.is_some())
        .map(|packet| packet.bytes)
        .sum();
    let resynced_shadow = session
        .fast
        .shadow()
        .ok_or("missing resynced government shadow")?;
    if after_reform_baseline_bytes == 0
        || resynced_shadow.government(own) != session.room.world().government(own)
        || resynced_shadow.government_history(own) != session.room.world().government_history(own)
    {
        return Err("second tier government resync mismatch".into());
    }

    let pass = first_discovery_bytes > 0
        && first_discovery_bytes <= 16_384
        && second_tier_delta_bytes > 0
        && second_tier_delta_bytes <= 16_384
        && before_baseline_bytes <= 250_000
        && session_before_baseline_bytes <= 250_000
        && after_reform_baseline_bytes <= 250_000
        && long_baseline_bytes <= 250_000
        && history_delta_bytes > 0
        && history_delta_bytes <= 32_768
        && quiet_month_bytes > 0
        && quiet_month_bytes <= 1_024
        && progress_after == 0;
    Ok(json!({
        "pass": pass,
        "own": own,
        "first_discovery_country": discovery_target,
        "first_discovery_bytes": first_discovery_bytes,
        "before_baseline_bytes": before_baseline_bytes,
        "session_before_baseline_bytes": session_before_baseline_bytes,
        "second_tier_reform": reform_id,
        "second_tier_cost_milli": cost,
        "second_tier_delta_bytes": second_tier_delta_bytes,
        "after_reform_baseline_bytes": after_reform_baseline_bytes,
        "long_history_entries": long_history.ever.len(),
        "long_history_baseline_bytes": long_baseline_bytes,
        "long_history_delta_bytes": history_delta_bytes,
        "quiet_month_bytes": quiet_month_bytes,
        "progress_after_reform": progress_after
    }))
}

pub fn privacy(o: &Opening) -> Result<Value> {
    let dynamic_hot = dynamic_privacy(o)?;
    let territory = territory(o)?;
    let id = territory.hidden_id;
    let army_id = territory.army_id;
    let fleets = &territory.fleets;
    let mut counts = vec![];
    let mut popup_rpc_bytes = 0usize;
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
        let request_bytes = serde_json::to_vec(&QueryRequest::EstatesOverview)?.len();
        let rpc_start = s.trace.wire_bytes();
        let overview = query_rpc(&mut s, 12, &QueryRequest::EstatesOverview)?;
        popup_rpc_bytes = popup_rpc_bytes
            .max((s.trace.wire_bytes().saturating_sub(rpc_start) as usize) + request_bytes);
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
    let government = government_probe(o)?;
    let pass = government["pass"] == true && popup_rpc_bytes > 0 && popup_rpc_bytes <= 65_536;
    Ok(json!({
        "pass": pass, "frames":counts, "hidden_transfer":id, "ledger_pages":6,
        "dynamic_hot_bytes":dynamic_hot,"hidden_ming_fleet":true, "english_waypoints_trimmed":true, "leaks":0,
        "popup_rpc_bytes": popup_rpc_bytes, "government": government
    }))
}

// Use the public replication contract to stage both sides of a discovery
// without requiring a particular campaign or modifying the bookmark.
fn dynamic_privacy(o: &Opening) -> Result<usize> {
    use augustus_core::{
        AnnexationProgress, DynamicCountryKind, DynamicCountryMeta, SubjectKind, SubjectRelation,
    };
    use augustus_net::v4::codec::{self, WireDictionary};
    let base = &o.world;
    let date = o.scenario.date;
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let mut sight = base.visibility_for(Some("FRA"));
    let (_, mut cursor) =
        base.extract_seat_baseline(SeatSyncTarget::Observer { focus: None }, &sight, frame());
    let mut patch = base.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    let regions = &base.colony_rules().region_defs;
    let caribbean = regions
        .get("colonial_the_carribean")
        .ok_or("missing Caribbean")?;
    let other = regions
        .values()
        .find(|r| r.id != caribbean.id && r.provinces.iter().any(|&id| sight[id as usize] == 0))
        .ok_or("no hidden region")?;
    let mut hidden = None;
    for (tag, parent, region) in [("C00", "CAS", caribbean), ("C01", "MNG", other)] {
        let id = *region
            .provinces
            .iter()
            .find(|&&id| {
                base.province(id)
                    .is_some_and(|p| p.development.total().is_some())
                    && (tag == "C00" || sight[id as usize] == 0)
            })
            .ok_or("missing colonial land")?;
        if tag == "C00" {
            sight[id as usize] = 1;
        } else {
            hidden = Some(id);
        }
        let province = patch.provinces.entry(id).or_default();
        province.owner = Some(Some(tag.into()));
        province.controller = province.owner.clone();
        let country = patch.countries.entry(tag.into()).or_default();
        country.capital = Some(Some(id));
        country.absolutism_milli = Some(0);
        country.government = Some(None);
        patch
            .lists
            .dynamic_countries
            .get_or_insert_default()
            .insert(
                tag.into(),
                DynamicCountryMeta {
                    kind: DynamicCountryKind::ColonialNation,
                    parent_tag: parent.into(),
                    colonial_region: region.id.clone(),
                    color_rgb: region.color_rgb,
                    name_key: region
                        .names
                        .last()
                        .ok_or("missing colony name")?
                        .name_key
                        .clone(),
                    founded_on: date,
                },
            );
        patch.tables.subjects.insert(
            tag.into(),
            Some(SubjectRelation {
                overlord: parent.into(),
                kind: SubjectKind::Colony,
                established_on: Some(date),
                tariff_delta_permille: 0,
                liberty_delta: 0,
            }),
        );
    }
    for (subject, overlord) in [("ORL", "FRA"), ("SER", "TUR")] {
        patch.tables.subjects.insert(
            subject.into(),
            Some(SubjectRelation {
                overlord: overlord.into(),
                kind: SubjectKind::Vassal,
                established_on: Some(date),
                tariff_delta_permille: 0,
                liberty_delta: 0,
            }),
        );
        patch.lists.own_annexations.get_or_insert_default().insert(
            subject.into(),
            AnnexationProgress {
                overlord: overlord.into(),
                started_on: date,
                progress_dip_milli: 1000,
                total_dip_milli: 50000,
                paused: false,
            },
        );
    }
    let mut world = base.clone();
    world
        .apply_authoritative_patch(base, &patch)
        .map_err(|_| "invalid dynamic setup")?;
    let dict = WireDictionary::new(base)?;
    let (hot, _) =
        world.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &sight, frame());
    let wire = codec::encode_baseline(&dict, &hot)?;
    let decoded = codec::decode_baseline(&dict, &wire)?;
    let d = &decoded.initial;
    let progress = d
        .lists
        .own_annexations
        .as_ref()
        .ok_or("missing annexation")?;
    let colonies = d
        .lists
        .dynamic_countries
        .as_ref()
        .ok_or("missing colonies")?;
    if !d.countries.contains_key("TUR")
        || progress.len() != 1
        || progress.get("ORL") != world.diplomacy().annexations().get("ORL")
        || !colonies.contains_key("C00")
        || colonies.contains_key("C01")
        || d.countries.contains_key("C01")
        || d.provinces
            .contains_key(&hidden.ok_or("missing hidden province")?)
        || wire.len() > 250000
    {
        return Err(format!(
            "dynamic visibility or bandwidth failed ({} bytes)",
            wire.len()
        )
        .into());
    }
    let mut shadow = base.clone();
    shadow
        .apply_authoritative_baseline(base, &decoded)
        .map_err(|_| "bad dynamic baseline")?;
    if shadow.country("C00").and_then(|c| c.dynamic_meta.as_ref()) != colonies.get("C00")
        || shadow.country("C01").is_some()
    {
        return Err("dynamic shadow mismatch".into());
    }
    Ok(wire.len())
}
