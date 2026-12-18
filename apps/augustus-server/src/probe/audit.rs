// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Army, Command, CountryEstateState, CountryPapacySlot, EventKind, FaithBalance, FaithBlock,
    FaithResourceKind, FaithResourceState, FaithSupportStatus, Fleet, GameDate, HreState,
    MilitaryState, Money, PapacyState, RandomStream, SAVE_SCHEMA_VERSION, SaveEnvelope, ShipKind,
    Simulation, World,
    lockstep::content_fingerprint,
    query::{CountryRow, LedgerPage, LedgerPageKind, QueryError, QueryRequest, QueryResponse},
};
use augustus_net::{
    lobby::Source,
    v4::{
        codec::{self, WireDictionary},
        wire::CommandResult,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// 真实原版资源只带基础层；政府机制对照在专用夹具里启用真实声明所需的 DLC 闭包。
const PROBE_DLC_IDS: [&str; 4] = [
    "Domination",
    "Third Rome",
    "Cradle of Civilization",
    "King of Kings",
];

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
    for (tag, country) in w.country_entries() {
        if tag != "FRA" && !country.government_mechanics().is_empty() {
            return Err(format!("foreign government mechanics leaked: {tag}").into());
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

fn mechanic_state_value(powers: Value, cooldowns: Value, serial: u64) -> Value {
    json!({
        "powers": powers,
        "cooldowns": cooldowns,
        "interaction_serial": serial,
    })
}

fn set_country_mechanic_state(game: &mut Value, tag: &str, state: Value) -> Result<()> {
    let country = game["countries"]
        .as_array_mut()
        .ok_or("missing saved countries")?
        .iter_mut()
        .find(|country| country["tag"] == tag)
        .ok_or_else(|| format!("missing saved country {tag}"))?;
    country["government_mechanics"] = state;
    Ok(())
}

/// 真实数据上的休眠行夹具：正常读取、存档与同步都必须保留这些私有行，但不能外泄。
fn inject_territory_mechanics(game: &mut Value, date: GameDate) -> Result<()> {
    let states = [
        (
            "FRA",
            mechanic_state_value(
                json!({
                    "russian_mechanic": {
                        "russian_adm_power": {
                            "value_milli": 12_345,
                            "remainder_micro": 500,
                            "frozen": false
                        }
                    },
                    "mamluk_mechanic": {
                        "mamluk_adm_power": {
                            "value_milli": 0,
                            "remainder_micro": 0,
                            "frozen": true
                        }
                    }
                }),
                json!({
                    "perfectionism_mechanic": date.checked_add_months(12).ok_or("invalid date")?
                }),
                7,
            ),
        ),
        (
            "ENG",
            mechanic_state_value(
                json!({
                    "mamluk_mechanic": {
                        "mamluk_adm_power": {
                            "value_milli": 7_777,
                            "remainder_micro": 100,
                            "frozen": false
                        }
                    }
                }),
                json!({
                    "promote_culture_in_government": date.checked_add_months(6).ok_or("invalid date")?
                }),
                3,
            ),
        ),
        (
            "MNG",
            mechanic_state_value(
                json!({
                    "russian_mechanic": {
                        "russian_adm_power": {
                            "value_milli": 54_321,
                            "remainder_micro": 0,
                            "frozen": false
                        }
                    }
                }),
                json!({
                    "iqta_mechanic": date.checked_add_months(24).ok_or("invalid date")?
                }),
                5,
            ),
        ),
    ];
    for (tag, state) in states {
        set_country_mechanic_state(game, tag, state)?;
    }
    Ok(())
}

fn probe_dlc_world(o: &Opening, game_dir: &std::path::Path) -> Result<World> {
    use augustus_eu4::{
        content::{ContentLayer, ContentStack, LayerKind, MountSource},
        world::OpeningWorld,
    };
    let scratch = tempfile::tempdir()?;
    let mut layers = ContentStack::single_base(game_dir).layers().to_vec();
    for id in PROBE_DLC_IDS {
        layers.push(ContentLayer {
            id: id.into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(scratch.path().into()),
            replace_paths: vec![],
        });
    }
    let stack = ContentStack::from_layers(layers);
    let (opening, _) =
        OpeningWorld::load_requested(&stack, Some(&o.scenario.date.to_string()), None, None)
            .map_err(|error| format!("mechanic probe DLC asset load failed: {error}"))?;
    Ok(opening.state().clone())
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
    inject_territory_mechanics(&mut game, o.scenario.date)?;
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
        if let Some(state) = d
            .own
            .as_ref()
            .and_then(|own_patch| own_patch.government_mechanics.as_ref())
            && world.government_mechanics(own) != Some(state)
        {
            return Err(format!("private government mechanics packet for {own}").into());
        }
        if d.events.iter().any(|event| {
            matches!(
                &event.kind,
                EventKind::GovernmentInteractionUsed { country, .. } if country != own
            )
        }) {
            return Err(format!("foreign government interaction event leaked for {own}").into());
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
        || shadow.government_mechanics(own) != world.government_mechanics(own)
    {
        return Err(format!("private government state mismatch for {own}").into());
    }
    for tag in world.country_tags() {
        let Some(country) = shadow.country(tag) else {
            continue;
        };
        if tag != own
            && (country.reform_progress_milli != 0
                || shadow.government_history(tag).is_some()
                || !country.government_mechanics().is_empty())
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

fn mechanic_probe_opening(o: &Opening, game_dir: &std::path::Path) -> Result<Opening> {
    use augustus_core::{GovernmentHistory, SavedGame, Simulation};

    let date = o.scenario.date;
    let world = probe_dlc_world(o, game_dir)?;
    let rules = world.government_rules();
    let own_government = world
        .government("FRA")
        .cloned()
        .ok_or("missing FRA government for mechanics probe")?;
    let def = rules
        .government(&own_government.kind)
        .ok_or("missing FRA government definition for mechanics probe")?;
    if !def
        .tiers
        .iter()
        .any(|tier| tier.reforms.iter().any(|id| id == "mamluk_government"))
    {
        return Err("monarchy tiers do not declare the real mamluk_government reform".into());
    }
    let mut slots = vec![None; def.tiers.len()];
    slots[0] = Some("mamluk_government".to_owned());
    let base_rank =
        if own_government.base_rank == 1 || rules.ranks.contains_key(&own_government.base_rank) {
            own_government.base_rank
        } else {
            1
        };
    let mut game =
        serde_json::to_value(SavedGame::capture_observing(&world, &Simulation::new(date)))?;
    let fra = game["countries"]
        .as_array_mut()
        .ok_or("missing saved countries for mechanics probe")?
        .iter_mut()
        .find(|country| country["tag"] == "FRA")
        .ok_or("missing saved FRA for mechanics probe")?;
    fra["government"] = json!({
        "kind": own_government.kind,
        "base_rank": base_rank,
        "slots": slots
            .iter()
            .map(|slot| slot.clone().map_or(Value::Null, Value::String))
            .collect::<Vec<_>>(),
        "legacy": null
    });
    fra["reform_progress_milli"] = json!(0);
    let long_history = GovernmentHistory {
        ever: rules.reforms.keys().cloned().collect(),
        unlocked: rules.reforms.keys().cloned().collect(),
        opened: def.tiers.iter().map(|tier| tier.name.clone()).collect(),
        remainder: 0,
    };
    game["government_history"]["FRA"] = serde_json::to_value(&long_history)?;

    let long_ready = date
        .checked_add_months(180)
        .ok_or("invalid long cooldown date")?;
    let iqta_ready = date
        .checked_add_months(120)
        .ok_or("invalid iqta cooldown date")?;
    let fra_state = mechanic_state_value(
        json!({
            "mamluk_mechanic": {
                "mamluk_adm_power": {
                    "value_milli": 150_000,
                    "remainder_micro": 0,
                    "frozen": false
                },
                "mamluk_dip_power": {
                    "value_milli": 25_000,
                    "remainder_micro": 123,
                    "frozen": false
                },
                "mamluk_mil_power": {
                    "value_milli": 0,
                    "remainder_micro": 0,
                    "frozen": true
                }
            },
            "russian_mechanic": {
                "russian_adm_power": {
                    "value_milli": 80_000,
                    "remainder_micro": 500,
                    "frozen": false
                }
            }
        }),
        json!({
            "perfectionism_mechanic": long_ready.to_string(),
            "iqta_mechanic": iqta_ready.to_string(),
        }),
        7,
    );
    set_country_mechanic_state(&mut game, "FRA", fra_state)?;
    set_country_mechanic_state(
        &mut game,
        "ENG",
        mechanic_state_value(
            json!({
                "mamluk_mechanic": {
                    "mamluk_adm_power": {
                        "value_milli": 7_777,
                        "remainder_micro": 100,
                        "frozen": false
                    }
                }
            }),
            json!({
                "promote_culture_in_government": date
                    .checked_add_months(6)
                    .ok_or("invalid english cooldown date")?
                    .to_string()
            }),
            3,
        ),
    )?;
    set_country_mechanic_state(
        &mut game,
        "MNG",
        mechanic_state_value(
            json!({
                "russian_mechanic": {
                    "russian_adm_power": {
                        "value_milli": 54_321,
                        "remainder_micro": 0,
                        "frozen": false
                    }
                }
            }),
            json!({
                "iqta_mechanic": date
                    .checked_add_months(24)
                    .ok_or("invalid ming cooldown date")?
                    .to_string()
            }),
            5,
        ),
    )?;
    let envelope = probe_envelope(game, date)?;
    let preview = envelope
        .game
        .clone()
        .restore_with_observer(&world)
        .map_err(|_| "mechanic probe preview restore failed")?;
    if !preview.world.government_invariant_violations().is_empty() {
        return Err("mechanic probe seeded government invariant violation".into());
    }
    let quote = preview
        .world
        .quote_government_interaction(
            "FRA",
            "mamluk_mechanic",
            "promote_culture_in_government",
            date,
            Some(&["FRA"]),
        )
        .map_err(|_| "mechanic probe quote failed")?;
    if !quote.available || !quote.supported {
        return Err(format!("mechanic probe target is unavailable: {quote:?}").into());
    }
    let mut scenario = o.scenario.clone();
    scenario.source = Source::CleanSave;
    scenario.content = content_fingerprint(&world)?;
    Ok(Opening {
        world,
        scenario,
        save: Some(envelope),
    })
}

fn mechanics_probe(o: &Opening, game_dir: &std::path::Path) -> Result<Value> {
    use augustus_core::{LedgerPolicy, ModifierKey, ModifierSource, sync::SeatSyncTarget};

    let date = o.scenario.date;
    let opening = mechanic_probe_opening(o, game_dir)?;
    let preview = opening
        .save
        .as_ref()
        .ok_or("missing mechanics probe save")?
        .game
        .clone()
        .restore_with_observer(&opening.world)
        .map_err(|_| "mechanics probe preview restore failed")?;
    let base_world = preview.world;
    let fra_state = base_world
        .government_mechanics("FRA")
        .ok_or("missing FRA mechanics state")?
        .clone();
    let eng_state = base_world
        .government_mechanics("ENG")
        .ok_or("missing ENG mechanics state")?
        .clone();
    let sight_len = base_world.visibility_for(Some("FRA")).len();
    let all_sight = vec![2u8; sight_len];
    let humans = ["FRA", "ENG"];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let dict = WireDictionary::new(&base_world)?;

    // 私有行只随本国席位基线下发；已知他国席位看不到余额、余数、冻结或序号。
    let (fra_baseline, mut fra_cursor) = base_world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        frame(),
    );
    let fra_baseline_wire = codec::encode_baseline(&dict, &fra_baseline)?;
    let fra_baseline_decoded = codec::decode_baseline(&dict, &fra_baseline_wire)?;
    if fra_baseline_decoded
        .initial
        .own
        .as_ref()
        .and_then(|own| own.government_mechanics.as_ref())
        != Some(&fra_state)
    {
        return Err("mechanics probe own baseline lost private state".into());
    }
    let (eng_baseline, mut eng_cursor) = base_world.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        frame(),
    );
    let eng_baseline_wire = codec::encode_baseline(&dict, &eng_baseline)?;
    let eng_baseline_decoded = codec::decode_baseline(&dict, &eng_baseline_wire)?;
    if eng_baseline_decoded
        .initial
        .own
        .as_ref()
        .and_then(|own| own.government_mechanics.as_ref())
        != Some(&eng_state)
    {
        return Err("mechanics probe known-other baseline lost own state".into());
    }
    let mut fra_shadow = base_world.clone();
    fra_shadow
        .apply_authoritative_baseline(&base_world, &fra_baseline_decoded)
        .map_err(|_| "mechanics probe FRA baseline rejected")?;
    if fra_shadow.country("FRA").map(|c| c.government_mechanics()) != Some(&fra_state)
        || fra_shadow
            .country("ENG")
            .is_none_or(|c| !c.government_mechanics().is_empty())
        || fra_shadow
            .country("MNG")
            .is_none_or(|c| !c.government_mechanics().is_empty())
    {
        return Err("mechanics probe FRA shadow privacy mismatch".into());
    }
    let mut eng_shadow = base_world.clone();
    eng_shadow
        .apply_authoritative_baseline(&base_world, &eng_baseline_decoded)
        .map_err(|_| "mechanics probe ENG baseline rejected")?;
    if eng_shadow.country("ENG").map(|c| c.government_mechanics()) != Some(&eng_state)
        || eng_shadow
            .country("FRA")
            .is_none_or(|c| !c.government_mechanics().is_empty())
        || eng_shadow
            .country("MNG")
            .is_none_or(|c| !c.government_mechanics().is_empty())
    {
        return Err("mechanics probe ENG shadow privacy mismatch".into());
    }

    // 观察者查询：聚焦只读可看报价但不可提交；无焦点或未知焦点不得给私有视图。
    let QueryResponse::GovernmentMechanics(focus_view) = base_world.execute_query(
        &SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &all_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentMechanics,
    ) else {
        return Err("mechanics probe focused observer query failed".into());
    };
    if focus_view.country != "FRA"
        || !focus_view.read_only
        || focus_view.can_submit
        || focus_view
            .mechanics
            .iter()
            .flat_map(|mechanic| &mechanic.interactions)
            .any(|interaction| interaction.can_submit)
        || focus_view
            .mechanics
            .first()
            .and_then(|mechanic| mechanic.powers.first())
            .and_then(|power| power.value_milli)
            != Some(150_000)
    {
        return Err("mechanics probe focused observer read-only mismatch".into());
    }
    let focus_json = serde_json::to_string(&*focus_view)?;
    if focus_json.contains("7777") || focus_json.contains("54321") || focus_json.contains("ENG") {
        return Err("mechanics probe focused observer leaked foreign state".into());
    }
    for focus in [None, Some("ZZ9".to_owned())] {
        if base_world.execute_query(
            &SeatSyncTarget::Observer { focus },
            &all_sight,
            LedgerPolicy::Standard,
            date,
            &QueryRequest::GovernmentMechanics,
        ) != QueryResponse::Error(QueryError::NoCountry)
        {
            return Err("mechanics probe observer without valid focus was not rejected".into());
        }
    }

    let mut session = Session::new(&opening, None, true, false)?;
    let startup = session.trace.packets(session.room.world())?;
    let before_baseline_bytes: usize = startup
        .iter()
        .filter(|packet| packet.base.is_some())
        .map(|packet| packet.bytes)
        .sum();
    if before_baseline_bytes == 0 {
        return Err("missing mechanics probe baseline".into());
    }
    let query_bytes = |s: &mut Session, request_id: u64| -> Result<(QueryResponse, usize)> {
        let request = QueryRequest::GovernmentMechanics;
        let request_bytes = serde_json::to_vec(&request)?.len();
        let start = s.trace.wire_bytes();
        let response = query_rpc(s, request_id, &request)?;
        let bytes = (s.trace.wire_bytes().saturating_sub(start) as usize) + request_bytes;
        Ok((response, bytes))
    };
    let (own_response, first_query_bytes) = query_bytes(&mut session, 201)?;
    let QueryResponse::GovernmentMechanics(own_view) = own_response else {
        return Err("mechanics probe own query failed".into());
    };
    if own_view.country != "FRA" || own_view.read_only || !own_view.can_submit {
        return Err("mechanics probe own query scope mismatch".into());
    }
    let Some(mechanic) = own_view.mechanics.first() else {
        return Err("mechanics probe own query missing active mechanic".into());
    };
    if mechanic.id != "mamluk_mechanic"
        || mechanic.eligible != Some(true)
        || !mechanic.supported
        || mechanic.powers.len() != 3
        || mechanic.powers[0].value_milli != Some(150_000)
        || mechanic.powers[1].value_milli != Some(25_000)
        || mechanic.powers[1].remainder_micro != Some(123)
        || mechanic.powers[2].frozen != Some(true)
    {
        return Err("mechanics probe own query power mismatch".into());
    }
    let Some(promote) = mechanic
        .interactions
        .iter()
        .find(|interaction| interaction.id == "promote_culture_in_government")
    else {
        return Err("mechanics probe missing promote interaction".into());
    };
    let Some(expected) = promote.expected.clone() else {
        return Err("mechanics probe missing promote expectation".into());
    };
    if !promote.available
        || !promote.can_submit
        || promote.cost_type.as_deref() != Some("mamluk_adm_power")
        || promote.cost_milli != Some(100_000)
        || promote.cooldown_years != Some(1)
        || expected.serial != 7
        || expected.token != "promote_culture_in_government"
        || expected.ready_on.is_some()
    {
        return Err("mechanics probe promote quote mismatch".into());
    }
    let own_json = serde_json::to_string(&*own_view)?;
    if own_json.contains("7777") || own_json.contains("54321") || own_json.contains("ENG") {
        return Err("mechanics probe own query leaked foreign private state".into());
    }
    let limited = session.room.world().execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Limited,
        session.date(),
        &QueryRequest::GovernmentMechanics,
    );
    if limited != QueryResponse::GovernmentMechanics(own_view.clone()) {
        return Err("mechanics probe limited ledger weakened own view".into());
    }
    let before_command = session.room.world().clone();
    let before_shadow_state = session
        .fast
        .shadow()
        .and_then(|shadow| shadow.government_mechanics("FRA"))
        .cloned();
    if before_shadow_state.as_ref() != Some(&fra_state) {
        return Err("mechanics probe shadow baseline state mismatch".into());
    }

    // 真实命令走完整锁步路径：扣费、冷却、序列号、政府机制交互事件与真实修正。
    session
        .fast
        .send_command(Command::UseGovernmentInteraction {
            country: "FRA".into(),
            mechanic_id: "mamluk_mechanic".into(),
            interaction_id: "promote_culture_in_government".into(),
            expected: expected.clone(),
        })?;
    let receipt = wait(&mut session.room, &mut session.fast, |_, poll| {
        !poll.receipts.is_empty()
    })?;
    let Some(command_receipt) = receipt.receipts.first() else {
        return Err("mechanics probe command missing receipt".into());
    };
    if !matches!(command_receipt.result, CommandResult::Applied(_)) {
        let reason = match &command_receipt.result {
            CommandResult::Rejected { code, detail } => format!("{code}: {detail}"),
            _ => "unexpected receipt".into(),
        };
        return Err(format!("mechanics probe command rejected: {reason}").into());
    }
    session.sync()?;
    let after_world = session.room.world().clone();
    let ready_on = date
        .checked_add_months(12)
        .ok_or("invalid cooldown date for mechanics probe")?;
    let after_state = after_world
        .government_mechanics("FRA")
        .ok_or("missing post-command FRA mechanics state")?;
    if after_state.interaction_serial != 8
        || after_state
            .power("mamluk_mechanic", "mamluk_adm_power")
            .map(|balance| balance.value_milli)
            != Some(50_000)
        || after_state.cooldown("promote_culture_in_government") != Some(ready_on)
    {
        return Err("mechanics probe post-command state mismatch".into());
    }
    if !after_world
        .script_state()
        .country_modifiers
        .get("FRA")
        .is_some_and(|modifiers| {
            modifiers.iter().any(|modifier| {
                modifier.id == "promote_culture_in_government_modifier"
                    && modifier.expires_on == date.checked_add_days(365)
            })
        })
    {
        return Err("mechanics probe real modifier effect missing".into());
    }
    let after_breakdown = after_world
        .country_modifier_breakdown("FRA", ModifierKey::AllPowerCost)
        .ok_or("mechanics probe modifier breakdown failed")?;
    if !after_breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::TimedModifier {
                id: "promote_culture_in_government_modifier".into(),
            }
    }) {
        return Err("mechanics probe modifier consumer did not observe effect".into());
    }
    let command_packets = session.trace.packets(&after_world)?;
    let mut event58 = None;
    let mut event58_delta_bytes = 0usize;
    let mut own_patch_bytes = 0usize;
    for packet in &command_packets {
        let d = &packet.delta;
        let has_event = d.events.iter().find(|event| {
            matches!(
                &event.kind,
                EventKind::GovernmentInteractionUsed {
                    country,
                    mechanic_id,
                    interaction_id,
                } if country == "FRA"
                    && mechanic_id == "mamluk_mechanic"
                    && interaction_id == "promote_culture_in_government"
            )
        });
        if let Some(event) = has_event {
            if event58.is_some() {
                return Err("mechanics probe emitted duplicate interaction event".into());
            }
            event58 = Some(event.clone());
            event58_delta_bytes += packet.bytes;
        }
        if let Some(state) = d
            .own
            .as_ref()
            .and_then(|own_patch| own_patch.government_mechanics.as_ref())
        {
            if state != after_state {
                return Err("mechanics probe delta own state mismatch".into());
            }
            own_patch_bytes += packet.bytes;
        }
        if d.events.iter().any(|event| {
            matches!(
                &event.kind,
                EventKind::GovernmentInteractionUsed { country, .. } if country != "FRA"
            )
        }) {
            return Err("mechanics probe delta leaked foreign interaction event".into());
        }
    }
    if event58.is_none() || event58_delta_bytes == 0 || own_patch_bytes == 0 {
        return Err("mechanics probe missing event 58 or private delta".into());
    }
    let shadow_state = session
        .fast
        .shadow()
        .and_then(|shadow| shadow.government_mechanics("FRA"))
        .cloned();
    if shadow_state.as_ref() != Some(after_state) {
        return Err("mechanics probe shadow state after command mismatch".into());
    }

    // 旧报价重放必须整笔拒绝，余额、冷却与序号保持不变。
    session
        .fast
        .send_command(Command::UseGovernmentInteraction {
            country: "FRA".into(),
            mechanic_id: "mamluk_mechanic".into(),
            interaction_id: "promote_culture_in_government".into(),
            expected: expected.clone(),
        })?;
    let duplicate = wait(&mut session.room, &mut session.fast, |_, poll| {
        !poll.receipts.is_empty()
    })?;
    let duplicate_code = duplicate
        .receipts
        .first()
        .and_then(|receipt| match &receipt.result {
            CommandResult::Rejected { code, .. } => Some(code.clone()),
            _ => None,
        })
        .ok_or("mechanics probe duplicate quote was not rejected")?;
    if duplicate_code != "mechanic.stale_quote" {
        return Err(format!("mechanics probe duplicate rejection code: {duplicate_code}").into());
    }
    session.sync()?;
    let after_duplicate = session.room.world().clone();
    if after_duplicate
        .government_mechanics("FRA")
        .map(|state| state.interaction_serial)
        != Some(8)
        || after_duplicate
            .government_mechanics("FRA")
            .and_then(|state| state.power("mamluk_mechanic", "mamluk_adm_power"))
            .map(|balance| balance.value_milli)
            != Some(50_000)
        || after_duplicate
            .government_mechanics("FRA")
            .and_then(|state| state.cooldown("promote_culture_in_government"))
            != Some(ready_on)
    {
        return Err("mechanics probe duplicate command mutated state".into());
    }
    let duplicate_packets = session.trace.packets(&after_duplicate)?;
    if duplicate_packets.iter().any(|packet| {
        packet.delta.events.iter().any(|event| {
            matches!(
                &event.kind,
                EventKind::GovernmentInteractionUsed { country, .. } if country == "FRA"
            )
        })
    }) {
        return Err("mechanics probe duplicate command emitted event 58".into());
    }

    // 重新同步（热重连基线）必须恢复同一私有状态且不泄露他国。
    session.fast.send_control(Control::Resync)?;
    wait(&mut session.room, &mut session.fast, |_, poll| {
        poll.baselines >= 1
    })?;
    session.sync()?;
    let resync_packets = session.trace.packets(session.room.world())?;
    let after_action_baseline_bytes: usize = resync_packets
        .iter()
        .filter(|packet| packet.base.is_some())
        .map(|packet| packet.bytes)
        .sum();
    let resynced_shadow = session.fast.shadow().ok_or("missing resynced shadow")?;
    if resynced_shadow.government_mechanics("FRA") != after_world.government_mechanics("FRA")
        || resynced_shadow
            .country("ENG")
            .is_none_or(|country| !country.government_mechanics().is_empty())
        || resynced_shadow
            .country("MNG")
            .is_none_or(|country| !country.government_mechanics().is_empty())
    {
        return Err("mechanics probe resync shadow privacy mismatch".into());
    }
    let (after_response, second_query_bytes) = query_bytes(&mut session, 202)?;
    let QueryResponse::GovernmentMechanics(after_view) = after_response else {
        return Err("mechanics probe post-command query failed".into());
    };
    let Some(after_promote) = after_view.mechanics.first().and_then(|mechanic| {
        mechanic
            .interactions
            .iter()
            .find(|interaction| interaction.id == "promote_culture_in_government")
    }) else {
        return Err("mechanics probe post-command view missing interaction".into());
    };
    if after_view.mechanics[0].powers[0].value_milli != Some(50_000)
        || after_promote.ready_on != Some(ready_on)
        || after_promote.can_submit
        || after_promote
            .expected
            .as_ref()
            .map(|expected| expected.serial)
            != Some(8)
    {
        return Err("mechanics probe post-command view mismatch".into());
    }

    // 本国活跃席位与仅已知他国席位增量：政府机制交互事件与私有行只进入本国席位。
    let after_dict = WireDictionary::new(&after_world)?;
    let event = event58.as_ref().ok_or("missing event 58")?.clone();
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: std::slice::from_ref(&event),
    };
    let own_delta =
        after_world.extract_seat_delta(&mut fra_cursor, event_frame(), &Default::default(), None);
    let own_delta_wire = codec::encode_delta(&after_dict, &own_delta)?;
    let own_delta_decoded = codec::decode_delta(&after_dict, &own_delta_wire)?;
    if own_delta_decoded.events != vec![event.clone()]
        || own_delta_decoded
            .own
            .as_ref()
            .and_then(|own| own.government_mechanics.as_ref())
            != Some(after_state)
    {
        return Err("mechanics probe own delta metadata mismatch".into());
    }
    let other_delta =
        after_world.extract_seat_delta(&mut eng_cursor, event_frame(), &Default::default(), None);
    let other_delta_wire = codec::encode_delta(&after_dict, &other_delta)?;
    let other_delta_decoded = codec::decode_delta(&after_dict, &other_delta_wire)?;
    if !other_delta_decoded.events.is_empty() || other_delta_decoded.own.is_some() {
        return Err("mechanics probe known-other delta leaked own state or event".into());
    }
    fra_shadow.take_change_log();
    fra_shadow
        .apply_authoritative_patch(&base_world, &own_delta_decoded)
        .map_err(|_| "mechanics probe own delta rejected")?;
    eng_shadow
        .apply_authoritative_patch(&base_world, &other_delta_decoded)
        .map_err(|_| "mechanics probe known-other delta rejected")?;
    if fra_shadow.government_mechanics("FRA") != Some(after_state)
        || fra_shadow
            .country("ENG")
            .is_none_or(|country| !country.government_mechanics().is_empty())
        || eng_shadow
            .country("FRA")
            .is_none_or(|country| !country.government_mechanics().is_empty())
    {
        return Err("mechanics probe delta shadow privacy mismatch".into());
    }
    let all_sizes = [
        first_query_bytes,
        second_query_bytes,
        after_action_baseline_bytes,
        own_delta_wire.len(),
    ];
    if all_sizes.iter().any(|&bytes| bytes == 0 || bytes > 65_536) {
        return Err("mechanics probe query or delta bytes outside budget".into());
    }
    if before_command
        .government_mechanics("FRA")
        .map(|state| state.interaction_serial)
        != Some(7)
    {
        return Err("mechanics probe pre-command world mutated".into());
    }
    let long_history_entries = after_world
        .government_history("FRA")
        .map_or(0, |history| history.ever.len());
    Ok(json!({
        "pass": true,
        "own": "FRA",
        "mechanic": "mamluk_mechanic",
        "interaction": "promote_culture_in_government",
        "event58": event,
        "own_baseline_bytes": fra_baseline_wire.len(),
        "known_other_baseline_bytes": eng_baseline_wire.len(),
        "before_baseline_bytes": before_baseline_bytes,
        "after_action_baseline_bytes": after_action_baseline_bytes,
        "first_query_bytes": first_query_bytes,
        "second_query_bytes": second_query_bytes,
        "event58_delta_bytes": event58_delta_bytes,
        "own_patch_bytes": own_patch_bytes,
        "active_own_delta_bytes": own_delta_wire.len(),
        "known_other_delta_bytes": other_delta_wire.len(),
        "known_other_events": other_delta_decoded.events.len(),
        "stale_rejection": duplicate_code,
        "balance_before_milli": 150_000,
        "balance_after_milli": 50_000,
        "serial_before": 7,
        "serial_after": 8,
        "cooldown_ready_on": ready_on,
        "long_history_entries": long_history_entries,
        "history_requires_seat": opening
            .world
            .history_requires_seat()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        "observer_read_only": true,
        "limited_ledger_own_equal": true,
        "shadow_state_match": true
    }))
}

pub(super) fn mechanics_bandwidth(o: &Opening, game_dir: &std::path::Path) -> Result<Value> {
    use augustus_core::{SavedGame, sync::SeatSyncTarget};

    let date = o.scenario.date;
    let opening = mechanic_probe_opening(o, game_dir)?;
    let preview = opening
        .save
        .as_ref()
        .ok_or("missing mechanics bandwidth save")?
        .game
        .clone()
        .restore_with_observer(&opening.world)
        .map_err(|_| "mechanics bandwidth restore failed")?;
    let world = preview.world;
    let sight_len = world.visibility_for(Some("FRA")).len();
    let all_sight = vec![2u8; sight_len];
    let humans = ["FRA"];
    let dict = WireDictionary::new(&world)?;
    let (own_baseline, _) = world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        SeatFrame {
            date,
            humans: &humans,
            events: &[],
        },
    );
    let own_baseline_bytes = codec::encode_baseline(&dict, &own_baseline)?.len();
    let (other_baseline, _) = world.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        SeatFrame {
            date,
            humans: &humans,
            events: &[],
        },
    );
    let known_other_baseline_bytes = codec::encode_baseline(&dict, &other_baseline)?.len();
    // 清空 FRA 私有行以隔离政府机制私有载荷增量。
    let mut raw =
        serde_json::to_value(SavedGame::capture_observing(&world, &Simulation::new(date)))?;
    for country in raw["countries"]
        .as_array_mut()
        .ok_or("missing saved countries for mechanics bandwidth")?
    {
        if country["tag"] == "FRA" {
            country["government_mechanics"] = json!({
                "powers": {},
                "cooldowns": {},
                "interaction_serial": 0
            });
        }
    }
    let cleared_envelope = probe_envelope(raw, date)?;
    let cleared_world = cleared_envelope
        .game
        .restore_with_observer(&opening.world)
        .map_err(|_| "mechanics bandwidth cleared restore failed")?
        .world;
    let cleared_dict = WireDictionary::new(&cleared_world)?;
    let (cleared_baseline, _) = cleared_world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        SeatFrame {
            date,
            humans: &humans,
            events: &[],
        },
    );
    let cleared_baseline_bytes = codec::encode_baseline(&cleared_dict, &cleared_baseline)?.len();
    let active_raw_bytes = codec::expand(
        &codec::encode_baseline(&dict, &own_baseline)?,
        codec::MAX_BASELINE,
    )?
    .len();
    let cleared_raw_bytes = codec::expand(
        &codec::encode_baseline(&cleared_dict, &cleared_baseline)?,
        codec::MAX_BASELINE,
    )?
    .len();
    let private_payload_bytes = active_raw_bytes.saturating_sub(cleared_raw_bytes);

    let mut s = Session::new(&opening, None, true, false)?;
    let startup = s.trace.packets(s.room.world())?;
    let heavy_startup_bytes: usize = startup
        .iter()
        .filter(|packet| packet.base.is_some())
        .map(|packet| packet.bytes)
        .sum();
    let query = |session: &mut Session, request_id: u64| -> Result<(QueryResponse, usize)> {
        let request = QueryRequest::GovernmentMechanics;
        let request_bytes = serde_json::to_vec(&request)?.len();
        let start = session.trace.wire_bytes();
        let response = query_rpc(session, request_id, &request)?;
        let bytes = (session.trace.wire_bytes().saturating_sub(start) as usize) + request_bytes;
        Ok((response, bytes))
    };
    let (_, query_start_bytes) = query(&mut s, 301)?;
    let first = s.date();
    let mut hot = 0usize;
    let mut queries = vec![query_start_bytes];
    for day in 1..=365 {
        s.day()?;
        s.sync()?;
        if day == 182 {
            let (_, bytes) = query(&mut s, 302)?;
            queries.push(bytes);
            s.fast.send_control(Control::Resync)?;
            wait(&mut s.room, &mut s.fast, |_, poll| poll.baselines >= 1)?;
            s.sync()?;
        }
    }
    let (_, query_end_bytes) = query(&mut s, 303)?;
    queries.push(query_end_bytes);
    let total = s.trace.wire_bytes();
    let mut ordinary = vec![];
    let mut month = vec![];
    let mut baselines = startup
        .iter()
        .filter(|packet| packet.base.is_some())
        .count();
    for packet in s.trace.packets(&opening.world)? {
        if packet.base.is_some() {
            baselines += 1;
            hot = packet.bytes;
            continue;
        }
        if packet.delta.date == first {
            continue;
        }
        if packet.delta.date.day() == 1 {
            month.push(packet.bytes);
        } else {
            ordinary.push(packet.bytes);
        }
    }
    let avg = if ordinary.is_empty() {
        f64::INFINITY
    } else {
        ordinary.iter().sum::<usize>() as f64 / ordinary.len() as f64
    };
    let max = month
        .iter()
        .copied()
        .max()
        .ok_or("no heavy monthly packets")?;
    let mbps = total as f64 * 8.0 * 8.0 * 15.0 / 365.0 / 1e6;
    let query_max = queries.iter().copied().max().unwrap_or(usize::MAX);
    let pass = baselines == 2
        && ordinary.len() + month.len() == 365
        && avg <= 2500.0
        && max <= 15_000
        && hot <= 250_000
        && mbps < 1.5
        && queries.iter().all(|&bytes| bytes > 0 && bytes <= 65_536)
        && heavy_startup_bytes > 0
        && heavy_startup_bytes <= 250_000
        && private_payload_bytes > 0;
    Ok(json!({
        "pass": pass,
        "days": 365,
        "ordinary_days": ordinary.len(),
        "ordinary_mean_bytes": avg,
        "month_max_bytes": max,
        "hot_bytes": hot,
        "wire_bytes": total,
        "eight_clients_mbps": mbps,
        "baselines": baselines,
        "queries": queries,
        "query_max_bytes": query_max,
        "heavy_startup_bytes": heavy_startup_bytes,
        "active_own_baseline_bytes": own_baseline_bytes,
        "cleared_own_baseline_bytes": cleared_baseline_bytes,
        "active_own_raw_baseline_bytes": active_raw_bytes,
        "cleared_own_raw_baseline_bytes": cleared_raw_bytes,
        "private_payload_bytes": private_payload_bytes,
        "known_other_baseline_bytes": known_other_baseline_bytes,
        "multi_mechanic_state_rows": 4,
        "cooldown_tokens": 2,
        "long_a_history": true
    }))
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

pub fn privacy(o: &Opening, game_dir: &std::path::Path) -> Result<Value> {
    let dynamic_hot = dynamic_privacy(o)?;
    let territory = territory(o)?;
    let id = territory.hidden_id;
    let army_id = territory.army_id;
    let fleets = &territory.fleets;
    let mut counts = vec![];
    let mut popup_rpc_bytes = 0usize;
    let mut mechanics_query_rpc_bytes = 0usize;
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
        let mechanics_request = QueryRequest::GovernmentMechanics;
        let mechanics_request_bytes = serde_json::to_vec(&mechanics_request)?.len();
        let rpc_start = s.trace.wire_bytes();
        let own_mechanics = query_rpc(&mut s, 13, &mechanics_request)?;
        let own_mechanics_bytes =
            (s.trace.wire_bytes().saturating_sub(rpc_start) as usize) + mechanics_request_bytes;
        let QueryResponse::GovernmentMechanics(own_mechanics) = own_mechanics else {
            return Err("missing own government mechanics query reply".into());
        };
        if own_mechanics.country != "FRA" || own_mechanics.read_only || !own_mechanics.can_submit {
            return Err("own government mechanics query scope mismatch".into());
        }
        let peer = s.other.as_mut().ok_or("missing mechanics peer")?;
        let peer_trace = s
            .other_trace
            .as_ref()
            .ok_or("missing mechanics peer trace")?;
        let rpc_start = peer_trace.wire_bytes();
        peer.send_query(14, serde_json::to_vec(&mechanics_request)?)?;
        let peer_poll = wait(&mut s.room, peer, |_, poll| !poll.query_replies.is_empty())?;
        let peer_mechanics_bytes =
            (peer_trace.wire_bytes().saturating_sub(rpc_start) as usize) + mechanics_request_bytes;
        let peer_reply = peer_poll
            .query_replies
            .first()
            .ok_or("missing peer mechanics query reply")?;
        let peer_mechanics: QueryResponse = serde_json::from_slice(&peer_reply.payload)?;
        let QueryResponse::GovernmentMechanics(peer_mechanics) = peer_mechanics else {
            return Err("missing peer government mechanics query reply".into());
        };
        if peer_mechanics.country != tag
            || peer_mechanics.read_only
            || !peer_mechanics.can_submit
            || serde_json::to_string(&*peer_mechanics)?.contains("12345")
            || serde_json::to_string(&*peer_mechanics)?.contains("FRA")
        {
            return Err("peer government mechanics query leaked foreign private state".into());
        }
        mechanics_query_rpc_bytes = mechanics_query_rpc_bytes
            .max(own_mechanics_bytes)
            .max(peer_mechanics_bytes);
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
    let mechanics = mechanics_probe(o, game_dir)?;
    let faith = faith_probe(o, game_dir)?;
    let pass = government["pass"] == true
        && mechanics["pass"] == true
        && faith["pass"] == true
        && faith["leaks"] == 0
        && popup_rpc_bytes > 0
        && popup_rpc_bytes <= 65_536
        && mechanics_query_rpc_bytes > 0
        && mechanics_query_rpc_bytes <= 65_536;
    Ok(json!({
        "pass": pass, "frames":counts, "hidden_transfer":id, "ledger_pages":6,
        "dynamic_hot_bytes":dynamic_hot,"hidden_ming_fleet":true, "english_waypoints_trimmed":true, "leaks":0,
        "popup_rpc_bytes": popup_rpc_bytes,
        "mechanics_query_rpc_bytes": mechanics_query_rpc_bytes,
        "government": government,
        "mechanics": mechanics,
        "faith": faith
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

const FAITH_RESOURCE_RELIGIONS: [(&str, FaithResourceKind); 8] = [
    ("sunni", FaithResourceKind::Piety),
    ("shiite", FaithResourceKind::Piety),
    ("ibadi", FaithResourceKind::Piety),
    ("buddhism", FaithResourceKind::Karma),
    ("vajrayana", FaithResourceKind::Karma),
    ("mahayana", FaithResourceKind::Karma),
    ("confucianism", FaithResourceKind::Harmony),
    ("reformed", FaithResourceKind::Fervor),
];

const FAITH_REQUIRED_DLCS: [&str; 4] = [
    "Mandate of Heaven",
    "Common Sense",
    "Wealth of Nations",
    "Cradle of Civilization",
];

const FAITH_OPENING_DATE: &str = "1444.11.11";
const FAITH_LATE_DATE: &str = "1618.5.23";
const FAITH_ALL_FOCI: [&str; 8] = [
    "fervor_trade",
    "fervor_trade_buffed",
    "fervor_stability",
    "fervor_stability_buffed",
    "fervor_war",
    "fervor_war_buffed",
    "fervor_diplomacy",
    "fervor_diplomacy_buffed",
];
const FAITH_SUPPORTED_FOCI: [&str; 4] = [
    "fervor_trade",
    "fervor_trade_buffed",
    "fervor_stability",
    "fervor_stability_buffed",
];

fn faith_full_stack(
    game_dir: &std::path::Path,
) -> Result<(augustus_eu4::content::ContentStack, Vec<Value>, usize)> {
    use augustus_eu4::{
        assets::dlc::{DlcSelection, selected_archives},
        content::{ContentLayer, ContentStack, LayerKind, MountSource, ZipLayer},
    };
    use std::sync::Arc;
    let base = ContentStack::single_base(game_dir);
    let mut layers = base.layers().to_vec();
    let mut mounted = vec![];
    let mut warnings = 0usize;
    let archives = selected_archives(&base, &DlcSelection::default(), |_| warnings += 1)?;
    for archive in archives {
        let size = std::fs::metadata(&archive.archive_path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if size == 0 {
            return Err(format!("empty DLC archive {}", archive.archive_path.display()).into());
        }
        let zip = ZipLayer::open(&archive.archive_path).map_err(|error| {
            format!(
                "cannot open DLC archive {}: {error}",
                archive.archive_path.display()
            )
        })?;
        layers.push(ContentLayer {
            id: archive.layer_id.clone(),
            kind: LayerKind::Dlc,
            source: MountSource::Zip(Arc::new(zip)),
            replace_paths: vec![],
        });
        mounted.push(json!({
            "id": archive.layer_id,
            "path": archive.archive_path.to_string_lossy(),
            "bytes": size,
        }));
    }
    if mounted.is_empty() {
        return Err("no actual DLC archive layers mounted".into());
    }
    Ok((ContentStack::from_layers(layers), mounted, warnings))
}

fn faith_load_world(
    stack: &augustus_eu4::content::ContentStack,
    date: &str,
) -> Result<(World, GameDate, Vec<String>, usize)> {
    use augustus_eu4::world::OpeningWorld;
    let (opening, _) = OpeningWorld::load_requested(stack, Some(date), None, None)
        .map_err(|error| format!("faith probe content load failed at {date}: {error}"))?;
    let start = opening.start_date();
    let diagnostics = opening.script_diagnostics().len();
    let world = opening.into_world();
    let dlcs = world
        .script_catalog()
        .enabled_dlcs
        .iter()
        .cloned()
        .collect::<Vec<_>>();
    Ok((world, start, dlcs, diagnostics))
}

fn faith_landed_tags(world: &World, religion: &str) -> Vec<String> {
    world
        .country_entries()
        .filter(|(tag, country)| {
            country.religion.as_deref() == Some(religion)
                && world.is_playable_country(tag)
                && world.owned_land_provinces(tag).next().is_some()
        })
        .map(|(tag, _)| tag.clone())
        .collect()
}

fn faith_pick_tag(world: &World, religion: &str, preferred: &[&str]) -> Result<String> {
    let tags = faith_landed_tags(world, religion);
    for tag in preferred {
        if tags.iter().any(|candidate| candidate == tag) {
            return Ok((*tag).to_owned());
        }
    }
    tags.into_iter()
        .next()
        .ok_or_else(|| format!("no landed playable {religion} tag").into())
}

fn faith_state_value(
    revision: u64,
    balance: Option<(FaithResourceKind, i64)>,
    foci: &[&str],
) -> Value {
    serde_json::to_value(FaithResourceState::new(
        revision,
        balance.map(|(kind, micro)| FaithBalance::new(kind, micro)),
        foci.iter().map(|id| (*id).to_owned()).collect(),
    ))
    .expect("faith state serializes")
}

fn faith_seeded_world(base: &World, date: GameDate, seeds: &[(&str, Value)]) -> Result<World> {
    use augustus_core::SavedGame;
    let mut game =
        serde_json::to_value(SavedGame::capture_observing(base, &Simulation::new(date)))?;
    let countries = game["countries"]
        .as_array_mut()
        .ok_or("missing countries in faith seed")?;
    for (tag, state) in seeds {
        let country = countries
            .iter_mut()
            .find(|country| country["tag"].as_str() == Some(*tag))
            .ok_or_else(|| format!("missing country {tag} in faith seed"))?;
        country["faith_resources"] = state.clone();
    }
    let envelope = probe_envelope(game, date)?;
    let restored = envelope
        .game
        .restore_with_observer(base)
        .map_err(|error| format!("faith seed restore failed: {error}"))?;
    Ok(restored.world)
}

fn faith_micro_world_probe() -> Result<Value> {
    use augustus_core::EventSink;
    use augustus_eu4::{
        content::{ContentLayer, ContentStack, LayerKind, MountSource},
        world::OpeningWorld,
    };
    use std::fs;
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini_eu4");
    let overlay = tempfile::tempdir()?;
    let write = |relative: &str, text: &str| -> Result<()> {
        let path = overlay.path().join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)?;
        Ok(())
    };
    write(
        "common/defines/faith.lua",
        "NDefines.NCountry.MAX_FERVOR = 100.0\n\
         NDefines.NCountry.PIETY_PERCENTAGE_AT_NEW_RULER = 0.5\n\
         NDefines.NReligion = {\n\
           STARTING_HARMONY = 50.0,\n\
           YEARLY_HARMONY_INCREASE = 0.25,\n\
           KARMA_RESTORE_ON_RULER_DEATH = 25,\n\
         }\n",
    )?;
    write(
        "common/religions/00_faith.txt",
        "faith_group = {\n\
           harmony_faith = { icon = 1 uses_harmony = yes }\n\
           piety_faith = { icon = 2 uses_piety = yes }\n\
         }\n",
    )?;
    write(
        "history/countries/FRA - Fen.txt",
        "capital = 2\ntechnology_group = belt\nreligion = harmony_faith\n",
    )?;
    write(
        "history/countries/ENG - Ember.txt",
        "capital = 5\ntechnology_group = belt\nreligion = piety_faith\n",
    )?;
    write(
        "events/faith_pulse.txt",
        "namespace = faith_pulse\n\
         country_event = {\n\
           id = faith_pulse.clean\n\
           hidden = yes\n\
           is_triggered_only = no\n\
           fire_only_once = yes\n\
           trigger = { uses_harmony = yes }\n\
           mean_time_to_happen = { days = 1 }\n\
           immediate = {\n\
             add_harmony = 5\n\
             set_country_flag = clean_natural\n\
           }\n\
         }\n\
         country_event = {\n\
           id = faith_pulse.rejected\n\
           hidden = yes\n\
           is_triggered_only = no\n\
           fire_only_once = yes\n\
           trigger = { uses_harmony = yes }\n\
           mean_time_to_happen = { days = 1 }\n\
           immediate = {\n\
             add_piety = 0.1\n\
             set_country_flag = rejected_natural\n\
           }\n\
         }\n",
    )?;
    let mut layers = ContentStack::single_base(fixture).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:wp6_faith_micro".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.12.2"),
        None,
        None,
    )
    .map_err(|error| format!("faith micro world load failed: {error}"))?;
    let start = opening.start_date();
    let mut world = opening.into_world();
    let before = world
        .faith_resource("FRA", FaithResourceKind::Harmony)
        .map_err(|error| format!("faith micro world FRA resource: {error}"))?;
    let mut simulation = Simulation::new(start);
    let mut sink = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world, 20, Some("FRA"), Some(&mut sink));
    let after = world
        .faith_resource("FRA", FaithResourceKind::Harmony)
        .map_err(|error| format!("faith micro world FRA resource after: {error}"))?;
    let flags = world
        .script_state()
        .country_flags
        .get("FRA")
        .cloned()
        .unwrap_or_default();
    let expected = (i128::from(before.value_micro) + 5_000_000)
        .clamp(i128::from(before.min_micro), i128::from(before.max_micro))
        as i64;
    if flags.contains("rejected_natural")
        || !flags.contains("clean_natural")
        || after.value_micro != expected
    {
        return Err(format!(
            "faith micro world natural dispatch mismatch: flags={flags:?} before={} after={} expected={expected}",
            before.value_micro, after.value_micro
        )
        .into());
    }
    Ok(json!({
        "pass": true,
        "world": "original_mini_eu4_overlay",
        "date": simulation.clock().date().to_string(),
        "clean_event": "faith_pulse.clean",
        "rejected_event": "faith_pulse.rejected",
        "clean_fired": true,
        "rejected_fired": false,
        "harmony_before_micro": before.value_micro,
        "harmony_after_micro": after.value_micro,
        "expected_after_micro": expected,
        "flags": flags.into_iter().collect::<Vec<_>>(),
    }))
}

fn faith_real_event_probe(full: &World, base_world: &World, date: GameDate) -> Result<Value> {
    use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};
    use augustus_core::script::{Evaluator, ScopeContext};
    use augustus_core::{Command, EventSink, FaithResourceKind, Simulation};

    if !full
        .script_catalog()
        .enabled_dlcs
        .contains("Mandate of Heaven")
    {
        return Err("faith probe full stack did not enable Mandate of Heaven".into());
    }
    if !base_world.script_catalog().enabled_dlcs.is_empty() {
        return Err("faith probe base stack unexpectedly enabled DLCs".into());
    }
    let event = full
        .script_catalog()
        .events
        .get("confucian_events.19")
        .ok_or("missing real confucian_events.19")?;
    let audit = full
        .script_catalog()
        .audit_event("confucian_events.19")
        .ok_or("missing real confucian_events.19 audit")?;
    if !audit.trigger_clean() || !audit.is_supported() || audit.option_mask() != vec![true, true] {
        return Err("confucian_events.19 audit is not clean/supported".into());
    }
    let tag = faith_pick_tag(full, "confucianism", &["MNG"])?;
    let scope = ScopeContext::country(&tag);
    let trigger_full = Evaluator::new(full, date, None).eval_bool(&scope, &event.trigger);
    let trigger_base = Evaluator::new(base_world, date, None).eval_bool(&scope, &event.trigger);
    let non_confucian = full
        .country_entries()
        .find(|(tag, country)| {
            country.religion.as_deref() != Some("confucianism")
                && full.is_playable_country(tag)
                && full.owned_land_provinces(tag).next().is_some()
        })
        .map(|(tag, _)| tag.clone())
        .ok_or("no non-confucian tag")?;
    let trigger_other = Evaluator::new(full, date, None)
        .eval_bool(&ScopeContext::country(&non_confucian), &event.trigger);
    if !trigger_full || trigger_base || trigger_other {
        return Err(format!(
            "confucian_events.19 trigger mismatch: full={trigger_full} base={trigger_base} other={trigger_other}"
        )
        .into());
    }

    let fire = |world: &mut World, simulation: &mut Simulation| -> Result<()> {
        let mut player = Some(tag.clone());
        let mut tainted = false;
        let mut context =
            DebugContext::when_enabled(true, world, simulation, &mut player, &mut tainted)
                .map_err(|error| format!("faith event debug context failed: {error}"))?;
        execute_debug(
            &mut context,
            DebugCommand::Event {
                event_id: "confucian_events.19".into(),
                target: Some(tag.clone()),
            },
        )
        .map_err(|error| format!("faith event fire failed: {error}"))?;
        Ok(())
    };
    let resolve_option = |world: &mut World,
                          simulation: &mut Simulation,
                          option_index: usize|
     -> Result<Value> {
        let pending = world
            .script_state()
            .pending_events
            .iter()
            .find(|pending| pending.event_id == "confucian_events.19")
            .cloned()
            .ok_or("confucian_events.19 did not become pending")?;
        let legal = Evaluator::new(world, simulation.clock().date(), None).legal_options(&pending);
        if legal != vec![0, 1] {
            return Err(format!("confucian_events.19 legal options mismatch: {legal:?}").into());
        }
        let mut sink = EventSink::for_commit();
        world
            .execute_with_events(
                Command::ResolveEventOption {
                    country: tag.clone(),
                    instance_id: pending.instance_id,
                    option_index,
                },
                simulation.clock().date(),
                Some(&mut sink),
            )
            .map_err(|error| format!("confucian_events.19 option resolve failed: {error}"))?;
        Ok(json!({"legal_options": legal}))
    };

    let plus_world = full.clone();
    let before_plus = plus_world
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .map_err(|error| format!("confucian {tag} harmony read: {error}"))?;
    let mut world_plus = plus_world;
    let mut simulation_plus = Simulation::new(date);
    fire(&mut world_plus, &mut simulation_plus)?;
    let plus_resolved = resolve_option(&mut world_plus, &mut simulation_plus, 0)?;
    let after_plus = world_plus
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .map_err(|error| format!("confucian {tag} harmony read after +: {error}"))?;
    let expected_plus = (i128::from(before_plus.value_micro) + 10_000_000).clamp(
        i128::from(before_plus.min_micro),
        i128::from(before_plus.max_micro),
    ) as i64;
    let banned = world_plus
        .script_state()
        .country_modifiers
        .get(&tag)
        .and_then(|modifiers| {
            modifiers
                .iter()
                .find(|modifier| modifier.id == "harmony_banned_book")
        })
        .cloned()
        .ok_or("option A missing harmony_banned_book modifier")?;
    let expected_expiry = date
        .checked_add_days(1825)
        .ok_or("invalid date for banned book")?;
    if banned.expires_on != Some(expected_expiry) {
        return Err(format!(
            "harmony_banned_book expiry mismatch: {:?}",
            banned.expires_on
        )
        .into());
    }
    if after_plus.value_micro != expected_plus
        || Evaluator::new(&world_plus, date, None).eval_bool(&scope, &event.trigger)
    {
        return Err("confucian_events.19 option A state mismatch".into());
    }

    let minus_world = full.clone();
    let before_minus = minus_world
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .map_err(|error| format!("confucian {tag} harmony read: {error}"))?;
    let mut world_minus = minus_world;
    let mut simulation_minus = Simulation::new(date);
    fire(&mut world_minus, &mut simulation_minus)?;
    let minus_resolved = resolve_option(&mut world_minus, &mut simulation_minus, 1)?;
    let after_minus = world_minus
        .faith_resource(&tag, FaithResourceKind::Harmony)
        .map_err(|error| format!("confucian {tag} harmony read after -: {error}"))?;
    let expected_minus = (i128::from(before_minus.value_micro) - 10_000_000).clamp(
        i128::from(before_minus.min_micro),
        i128::from(before_minus.max_micro),
    ) as i64;
    let flag_date = world_minus
        .script_state()
        .country_flag_dates
        .get(&tag)
        .and_then(|flags| flags.get("harmony_book_timer"))
        .copied();
    let before_threshold = date
        .checked_add_days(1824)
        .ok_or("invalid threshold date")?;
    let at_threshold = date
        .checked_add_days(1825)
        .ok_or("invalid threshold date")?;
    let refire_before =
        Evaluator::new(&world_minus, before_threshold, None).eval_bool(&scope, &event.trigger);
    let refire_at =
        Evaluator::new(&world_minus, at_threshold, None).eval_bool(&scope, &event.trigger);
    if after_minus.value_micro != expected_minus
        || flag_date != Some(date)
        || refire_before
        || !refire_at
    {
        return Err("confucian_events.19 option B state mismatch".into());
    }

    Ok(json!({
        "pass": true,
        "event": "confucian_events.19",
        "tag": tag,
        "trigger_full_stack": trigger_full,
        "trigger_base_stack_no_dlc": trigger_base,
        "trigger_non_confucian": trigger_other,
        "forced_via_debug_event": true,
        "option_a": {
            "harmony_before_micro": before_plus.value_micro,
            "harmony_after_micro": after_plus.value_micro,
            "expected_after_micro": expected_plus,
            "modifier": "harmony_banned_book",
            "modifier_expires_on": expected_expiry.to_string(),
            "refire_blocked_by_modifier": true,
            "resolve": plus_resolved,
        },
        "option_b": {
            "harmony_before_micro": before_minus.value_micro,
            "harmony_after_micro": after_minus.value_micro,
            "expected_after_micro": expected_minus,
            "flag": "harmony_book_timer",
            "flag_date": flag_date.map(|value| value.to_string()),
            "refire_before_1825": refire_before,
            "refire_at_1825": refire_at,
            "resolve": minus_resolved,
        },
    }))
}

fn faith_declaration_audit(
    rules: &augustus_core::FaithResourceRules,
    report: &augustus_core::FaithAssemblyReport,
) -> Result<Value> {
    if rules.groups.len() != 7 || rules.features.len() != 28 || rules.foci.len() != 8 {
        return Err(format!(
            "real faith declaration counts mismatch: groups={} religions={} foci={}",
            rules.groups.len(),
            rules.features.len(),
            rules.foci.len()
        )
        .into());
    }
    if report.counts.focus_declarations != 8
        || report.counts.groups != 7
        || report.counts.religions != 28
    {
        return Err(format!(
            "faith declaration report counts mismatch: {:?}",
            report.counts
        )
        .into());
    }
    let mut religions = serde_json::Map::new();
    for (religion, kind) in FAITH_RESOURCE_RELIGIONS {
        let feature = rules
            .feature(religion)
            .ok_or_else(|| format!("missing real religion {religion}"))?;
        if feature.active_resource() != Some(kind) {
            return Err(format!(
                "real religion {religion} active resource {:?} != {kind:?}",
                feature.active_resource()
            )
            .into());
        }
        if feature.support.status == FaithSupportStatus::Blocked {
            return Err(format!("real resource religion {religion} is blocked").into());
        }
        religions.insert(
            religion.into(),
            json!({
                "group": feature.group,
                "kind": kind.as_str(),
                "switch": feature.switch_state(kind),
                "support": feature.support.status,
                "first_gap": feature.support.gaps.first().map(|gap| json!({
                    "code": gap.code, "id": gap.id, "path": gap.path, "key": gap.key
                })),
                "script_support": feature.script_support.status,
            }),
        );
    }
    let mut foci = serde_json::Map::new();
    for id in FAITH_ALL_FOCI {
        let def = rules
            .focus(id)
            .ok_or_else(|| format!("missing real focus {id}"))?;
        let expected_supported = FAITH_SUPPORTED_FOCI.contains(&id);
        if def.is_action_supported() != expected_supported {
            return Err(format!(
                "real focus {id} supported={} expected={expected_supported}",
                def.is_action_supported()
            )
            .into());
        }
        let first_missing = def.unsupported_effect_keys.first().cloned().or_else(|| {
            def.blocking
                .first()
                .and_then(|gap| gap.key.clone())
                .or_else(|| def.blocking.first().map(|gap| format!("{:?}", gap.code)))
        });
        if !expected_supported {
            let wanted = if id.starts_with("fervor_war") {
                "morale_damage"
            } else {
                "spy_action_cost_modifier"
            };
            if first_missing.as_deref() != Some(wanted) {
                return Err(format!(
                    "real focus {id} first missing key {first_missing:?} != {wanted}"
                )
                .into());
            }
        }
        foci.insert(
            id.into(),
            json!({
                "cost_micro": def.cost_micro,
                "supported": def.is_action_supported(),
                "status": def.support.status,
                "first_missing_key": first_missing,
                "unsupported_effect_keys": def.unsupported_effect_keys,
                "effect_modifiers": def.effect_modifiers.len(),
            }),
        );
    }
    let params = &rules.params;
    if params.piety.ruler_keep_ratio_micro != Some(0)
        || params.karma.too_high_micro != Some(33_000_000)
        || params.karma.too_low_micro != Some(-33_000_000)
        || params.karma.just_right_high_micro != Some(33_000_000)
        || params.karma.just_right_low_micro != Some(-33_000_000)
        || params.karma.restore_on_ruler_death_micro != Some(25_000_000)
        || params.harmony.default_micro != Some(50_000_000)
        || params.harmony.yearly_increase_micro != Some(250_000)
        || params.fervor.max_micro != Some(100_000_000)
    {
        return Err("real faith numeric parameters mismatch".into());
    }
    let deferred = report
        .deferred
        .iter()
        .map(|catalog| {
            json!({
                "title": catalog.title,
                "directory": catalog.directory,
                "files": catalog.files.len(),
                "entries": catalog.entry_count,
                "pending_fields": catalog.pending_fields.len(),
                "references": catalog.references.len(),
                "missing_references": catalog.missing_references.len(),
                "gaps": catalog.gaps.len(),
            })
        })
        .collect::<Vec<_>>();
    if report.counts.deferred_catalogs != 8 || report.counts.deferred_entries != 149 {
        return Err(format!(
            "real deferred catalog counts mismatch: catalogs={} entries={}",
            report.counts.deferred_catalogs, report.counts.deferred_entries
        )
        .into());
    }
    let mut ai_gap_keys: BTreeSet<String> = BTreeSet::new();
    for gap in &report.ai_gaps {
        if let Some(key) = &gap.key {
            ai_gap_keys.insert(key.clone());
        } else {
            ai_gap_keys.insert(gap.id.clone());
        }
    }
    let ai_gaps = report
        .ai_gaps
        .iter()
        .map(|gap| {
            json!({
                "code": gap.code, "id": gap.id, "key": gap.key, "path": gap.path
            })
        })
        .collect::<Vec<_>>();
    let gap_codes = report
        .gap_codes
        .iter()
        .map(|code| serde_json::to_value(code).unwrap_or(Value::Null))
        .collect::<Vec<_>>();
    Ok(json!({
        "counts": report.counts,
        "religions": religions,
        "foci": foci,
        "params": {
            "piety": params.piety,
            "karma": params.karma,
            "harmony": params.harmony,
            "fervor": params.fervor,
            "bounds_calibrated": false,
            "param_records": report.params.len(),
        },
        "static_income": rules.static_income.iter().map(|(id, income)| {
            json!({
                "id": id,
                "condition": income.condition,
                "values": income.values,
                "support": income.support.status,
            })
        }).collect::<Vec<_>>(),
        "passive": rules.passive.iter().map(|(id, passive)| {
            json!({
                "id": id,
                "declared": passive.declared,
                "modifiers": passive.modifiers.len(),
                "unsupported": passive.unsupported_keys.len(),
                "invalid": passive.invalid_keys.len(),
                "support": passive.support.status,
            })
        }).collect::<Vec<_>>(),
        "deferred": deferred,
        "deferred_catalogs": report.counts.deferred_catalogs,
        "deferred_entries": report.counts.deferred_entries,
        "blocked_scopes": report.blocked.len(),
        "report_gaps": report.gaps.len(),
        "gap_codes": gap_codes,
        "ai_gap_count": report.ai_gaps.len(),
        "ai_gap_keys": ai_gap_keys.into_iter().collect::<Vec<_>>(),
        "ai_gaps": ai_gaps,
        "display_gap_count": report.display_gaps.len(),
        "overrides": report.overrides.len(),
        "catalog_incomplete": report.catalog_incomplete,
    }))
}

fn faith_sample_religion(
    world: &World,
    date: GameDate,
    religion: &str,
    kind: FaithResourceKind,
) -> Result<Value> {
    let tags = faith_landed_tags(world, religion);
    let mut samples = vec![];
    for tag in tags.iter().take(2) {
        let view = world
            .faith_resource(tag, kind)
            .map_err(|error| format!("faith sample {tag}/{religion}: {error}"))?;
        for other in FaithResourceKind::ALL {
            if other == kind {
                continue;
            }
            if world.faith_resource(tag, other).is_ok() {
                return Err(format!("{tag}/{religion} unexpectedly admits {other:?}").into());
            }
        }
        let monthly = world
            .faith_monthly_breakdown(tag, date, Some(&[tag.as_str()]))
            .map_err(|error| format!("faith monthly sample {tag}/{religion}: {error}"))?;
        samples.push(json!({
            "tag": tag,
            "religion": view.religion,
            "kind": view.kind,
            "value_micro": view.value_micro,
            "min_micro": view.min_micro,
            "max_micro": view.max_micro,
            "default_micro": view.default_micro,
            "source": view.source,
            "revision": view.revision,
            "active_foci": view.active_foci,
            "monthly": {
                "declared_base_micro": monthly.declared_base_micro,
                "condition_micro": monthly.condition_micro,
                "external_micro": monthly.external_micro,
                "gross_income_micro": monthly.gross_income_micro,
                "renewal_micro": monthly.renewal_micro,
                "projected_micro": monthly.projected_micro,
                "gaps": monthly.gaps.len(),
            },
        }));
    }
    Ok(json!({
        "religion": religion,
        "kind": kind.as_str(),
        "tags": tags,
        "samples": samples,
    }))
}

fn faith_assets_samples(
    world: &World,
    date: GameDate,
    label: &str,
) -> Result<(Value, BTreeSet<FaithResourceKind>)> {
    let mut religions = serde_json::Map::new();
    let mut kinds = BTreeSet::new();
    let mut missing = vec![];
    for (religion, kind) in FAITH_RESOURCE_RELIGIONS {
        let sample = faith_sample_religion(world, date, religion, kind)?;
        if sample["tags"]
            .as_array()
            .is_some_and(|tags| !tags.is_empty())
        {
            kinds.insert(kind);
        } else {
            missing.push(religion);
        }
        religions.insert(religion.into(), sample);
    }
    Ok((
        json!({
            "scenario": label,
            "date": date.to_string(),
            "religions": religions,
            "missing_religions": missing,
        }),
        kinds,
    ))
}

fn faith_quote_summary(world: &World, tag: &str, date: GameDate) -> Result<Value> {
    let mut out = serde_json::Map::new();
    let humans = [tag];
    for id in FAITH_ALL_FOCI {
        let entry = match world.quote_fervor_focus(tag, id, true, date, Some(&humans)) {
            Ok(quote) => json!({
                "available": quote.available,
                "block": quote.block,
                "cost_micro": quote.cost_micro,
                "balance_micro": quote.balance_micro,
                "revision": quote.revision,
            }),
            Err(error) => json!({"error_code": error.error_code()}),
        };
        out.insert(id.into(), entry);
    }
    Ok(Value::Object(out))
}

fn faith_next_month(date: GameDate) -> Result<GameDate> {
    let (year, month) = if date.month() == 12 {
        (date.year() + 1, 1)
    } else {
        (date.year(), date.month() + 1)
    };
    GameDate::new(year, month, 1).ok_or_else(|| "invalid next month date".into())
}

fn faith_transaction_probe(
    late_world: &World,
    date: GameDate,
    own: &str,
    other: &str,
) -> Result<Value> {
    use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};
    use augustus_core::{
        Command, EventKind, EventSink, FaithResourceKind, FervorFocusChangeReason, ModifierKey,
        ModifierSource, Simulation,
    };
    use std::collections::BTreeSet;

    let humans = [own, other];
    let enable = |world: &mut World, focus_id: &str, sink: &mut EventSink| -> Result<(i64, i64)> {
        let quote = world
            .quote_fervor_focus(own, focus_id, true, date, Some(&humans))
            .map_err(|error| format!("quote {focus_id} failed: {error}"))?;
        if !quote.available {
            return Err(format!("focus {focus_id} quote unavailable: {:?}", quote.block).into());
        }
        let expected = quote
            .expected
            .clone()
            .ok_or("focus quote missing expected")?;
        let before = quote.balance_micro;
        world
            .execute_with_events(
                Command::SetFervorFocus {
                    country: own.to_owned(),
                    focus_id: focus_id.to_owned(),
                    active: true,
                    expected,
                },
                date,
                Some(sink),
            )
            .map_err(|error| format!("enable {focus_id} failed: {error}"))?;
        let view = world
            .faith_resource(own, FaithResourceKind::Fervor)
            .map_err(|error| format!("fervor view after enable {focus_id}: {error}"))?;
        Ok((before, view.value_micro))
    };
    // Scenario A: exact cost payment then insufficient renewal stop on real content.
    let mut world_a = faith_seeded_world(
        late_world,
        date,
        &[(
            own,
            faith_state_value(0, Some((FaithResourceKind::Fervor, 8_000_000)), &[]),
        )],
    )?;
    let mut sink = EventSink::for_commit();
    let (before_a, after_a) = enable(&mut world_a, "fervor_trade", &mut sink)?;
    let events_a: Vec<_> = sink.drain().collect();
    if before_a != 8_000_000
        || after_a != 0
        || events_a.len() != 1
        || !matches!(
            &events_a[0].kind,
            EventKind::FervorFocusChanged { country, focus_id, active: true, reason: FervorFocusChangeReason::Manual }
                if country == own && focus_id == "fervor_trade"
        )
    {
        return Err(format!(
            "faith scenario A enable mismatch: {before_a}->{after_a} events={events_a:?}"
        )
        .into());
    }
    let view_a = world_a
        .faith_resource(own, FaithResourceKind::Fervor)
        .map_err(|error| format!("scenario A view: {error}"))?;
    if view_a.revision != 1
        || !view_a.active_foci.contains("fervor_trade")
        || view_a.source != augustus_core::FaithBalanceSource::Default
    {
        return Err(format!("faith scenario A state mismatch: {view_a:?}").into());
    }
    let breakdown_a = world_a
        .faith_monthly_breakdown(own, date, Some(&humans))
        .map_err(|error| format!("scenario A breakdown: {error}"))?;
    if !breakdown_a.insufficient
        || breakdown_a.renewal_micro != 8_000_000
        || breakdown_a.gross_income_micro >= 8_000_000
        || !breakdown_a.projected_foci.is_empty()
        || breakdown_a.projected_micro != breakdown_a.available_micro
    {
        return Err(
            format!("faith scenario A insufficient breakdown mismatch: {breakdown_a:?}").into(),
        );
    }
    let next_month = faith_next_month(date)?;
    let breakdown_a_next = world_a
        .faith_monthly_breakdown(own, next_month, Some(&humans))
        .map_err(|error| format!("scenario A next breakdown: {error}"))?;
    if !breakdown_a_next.insufficient
        || breakdown_a_next.renewal_micro != 8_000_000
        || !breakdown_a_next.projected_foci.is_empty()
    {
        return Err(
            format!("faith scenario A next breakdown mismatch: {breakdown_a_next:?}").into(),
        );
    }
    let days = date
        .days_until(next_month)
        .try_into()
        .map_err(|_| "invalid days until next month")?;
    let mut simulation = Simulation::new(date);
    let mut sink_month = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world_a, days, Some(own), Some(&mut sink_month));
    let stop_events: Vec<_> = sink_month
        .drain()
        .filter(|event| {
            matches!(
                &event.kind,
                EventKind::FervorFocusChanged { country, .. } if country == own
            )
        })
        .collect();
    let view_a_after = world_a
        .faith_resource(own, FaithResourceKind::Fervor)
        .map_err(|error| format!("scenario A view after month: {error}"))?;
    if view_a_after.value_micro <= 0
        || view_a_after.value_micro >= 8_000_000
        || view_a_after.revision != 2
        || !view_a_after.active_foci.is_empty()
        || stop_events.len() != 1
        || stop_events[0].date != next_month
        || !matches!(
            &stop_events[0].kind,
            EventKind::FervorFocusChanged { country, focus_id, active: false, reason: FervorFocusChangeReason::Insufficient }
                if country == own && focus_id == "fervor_trade"
        )
    {
        return Err(format!(
            "faith scenario A monthly stop mismatch: view={view_a_after:?} events={stop_events:?} expected={}",
            breakdown_a_next.projected_micro
        )
        .into());
    }

    // Scenario B: two foci, cancel without refund, stale replay and renewal.
    let mut world_b = faith_seeded_world(
        late_world,
        date,
        &[(
            own,
            faith_state_value(0, Some((FaithResourceKind::Fervor, 30_000_000)), &[]),
        )],
    )?;
    let mut sink_b = EventSink::for_commit();
    let (_, after_trade) = enable(&mut world_b, "fervor_trade", &mut sink_b)?;
    let quote_stability = world_b
        .quote_fervor_focus(own, "fervor_stability", true, date, Some(&humans))
        .map_err(|error| format!("quote stability: {error}"))?;
    let stability_expected = quote_stability
        .expected
        .clone()
        .ok_or("stability quote missing expected")?;
    world_b
        .execute_with_events(
            Command::SetFervorFocus {
                country: own.to_owned(),
                focus_id: "fervor_stability".to_owned(),
                active: true,
                expected: stability_expected.clone(),
            },
            date,
            Some(&mut sink_b),
        )
        .map_err(|error| format!("enable stability: {error}"))?;
    let events_b: Vec<_> = sink_b.drain().collect();
    let view_b = world_b
        .faith_resource(own, FaithResourceKind::Fervor)
        .map_err(|error| format!("scenario B view: {error}"))?;
    if after_trade != 22_000_000
        || view_b.value_micro != 14_000_000
        || view_b.revision != 2
        || view_b.active_foci
            != BTreeSet::from(["fervor_stability".to_owned(), "fervor_trade".to_owned()])
        || events_b.len() != 2
    {
        return Err(format!("faith scenario B multi-focus mismatch: view={view_b:?}").into());
    }
    let trade_breakdown = world_b
        .country_modifier_breakdown(own, ModifierKey::GlobalTradePower)
        .ok_or("scenario B missing GlobalTradePower breakdown")?;
    let stability_breakdown = world_b
        .country_modifier_breakdown(own, ModifierKey::DevelopmentCost)
        .ok_or("scenario B missing DevelopmentCost breakdown")?;
    let has_focus = |breakdown: &augustus_core::ModifierBreakdown, focus: &str| {
        breakdown.entries.iter().any(|entry| {
            entry.source
                == ModifierSource::FervorFocus {
                    focus_id: focus.to_owned(),
                }
        })
    };
    if !has_focus(&trade_breakdown, "fervor_trade")
        || !has_focus(&stability_breakdown, "fervor_stability")
    {
        return Err("faith scenario B focus effects missing from modifiers".into());
    }
    let quote_cancel = world_b
        .quote_fervor_focus(own, "fervor_stability", false, date, Some(&humans))
        .map_err(|error| format!("quote cancel stability: {error}"))?;
    let cancel_expected = quote_cancel
        .expected
        .clone()
        .ok_or("cancel quote missing expected")?;
    world_b
        .execute_with_events(
            Command::SetFervorFocus {
                country: own.to_owned(),
                focus_id: "fervor_stability".to_owned(),
                active: false,
                expected: cancel_expected,
            },
            date,
            Some(&mut sink_b),
        )
        .map_err(|error| format!("cancel stability: {error}"))?;
    let cancel_events: Vec<_> = sink_b.drain().collect();
    let view_cancel = world_b
        .faith_resource(own, FaithResourceKind::Fervor)
        .map_err(|error| format!("scenario B cancel view: {error}"))?;
    if view_cancel.value_micro != 14_000_000
        || view_cancel.revision != 3
        || view_cancel.active_foci != BTreeSet::from(["fervor_trade".to_owned()])
        || cancel_events.len() != 1
        || !matches!(
            &cancel_events[0].kind,
            EventKind::FervorFocusChanged { country, focus_id, active: false, reason: FervorFocusChangeReason::Manual }
                if country == own && focus_id == "fervor_stability"
        )
    {
        return Err(format!("faith scenario B cancel mismatch: view={view_cancel:?}").into());
    }
    let stale_error = world_b
        .execute_with_events(
            Command::SetFervorFocus {
                country: own.to_owned(),
                focus_id: "fervor_stability".to_owned(),
                active: true,
                expected: stability_expected,
            },
            date,
            None,
        )
        .err()
        .ok_or("stale focus replay unexpectedly applied")?;
    if stale_error.error_code() != "faith.stale_quote" {
        return Err(format!("stale focus replay code {}", stale_error.error_code()).into());
    }
    let already_quote = world_b
        .quote_fervor_focus(own, "fervor_trade", true, date, Some(&humans))
        .map_err(|error| format!("already-set quote: {error}"))?;
    if already_quote.available || already_quote.block != Some(FaithBlock::AlreadySet) {
        return Err(format!("already-set quote mismatch: {already_quote:?}").into());
    }
    let already_error = world_b
        .execute(
            Command::SetFervorFocus {
                country: own.to_owned(),
                focus_id: "fervor_trade".to_owned(),
                active: true,
                expected: already_quote
                    .expected
                    .clone()
                    .ok_or("already-set quote missing expected")?,
            },
            date,
        )
        .err()
        .ok_or("already-set command unexpectedly applied")?;
    if already_error.error_code() != "faith.already_set" {
        return Err(format!("already-set rejection code {}", already_error.error_code()).into());
    }
    let breakdown_b = world_b
        .faith_monthly_breakdown(own, next_month, Some(&humans))
        .map_err(|error| format!("scenario B breakdown: {error}"))?;
    let mut sink_b_month = EventSink::for_commit();
    let mut simulation_b = Simulation::new(date);
    simulation_b.advance_days_with_events(&mut world_b, days, Some(own), Some(&mut sink_b_month));
    if sink_b_month.drain().any(|event| {
        matches!(
            &event.kind,
            EventKind::FervorFocusChanged { country, .. } if country == own
        )
    }) {
        return Err("faith scenario B renewal unexpectedly stopped a focus".into());
    }
    let view_b_after = world_b
        .faith_resource(own, FaithResourceKind::Fervor)
        .map_err(|error| format!("scenario B view after month: {error}"))?;
    let actual_income_b = view_b_after
        .value_micro
        .checked_add(8_000_000)
        .and_then(|value| value.checked_sub(14_000_000))
        .ok_or("scenario B income arithmetic overflow")?;
    if actual_income_b <= 0
        || view_b_after.value_micro <= 0
        || view_b_after.revision != 4
        || view_b_after.active_foci != BTreeSet::from(["fervor_trade".to_owned()])
    {
        return Err(format!(
            "faith scenario B renewal mismatch: view={view_b_after:?} breakdown={breakdown_b:?}"
        )
        .into());
    }
    let blocked = |focus: &str| -> Result<String> {
        match world_b.quote_fervor_focus(own, focus, true, date, Some(&humans)) {
            Err(error) => Ok(error.error_code().to_owned()),
            Ok(quote) => {
                Err(format!("blocked focus {focus} unexpectedly quoted: {quote:?}").into())
            }
        }
    };
    let war_error = blocked("fervor_war")?;
    let diplomacy_error = blocked("fervor_diplomacy")?;
    if war_error != "faith.unsupported_effect" || diplomacy_error != "faith.unsupported_effect" {
        return Err(format!(
            "blocked focus errors mismatch: war={war_error} diplomacy={diplomacy_error}"
        )
        .into());
    }

    // Scenario C: buffed focus gate via country flag and declared effects.
    let mut world_c = faith_seeded_world(
        late_world,
        date,
        &[(
            own,
            faith_state_value(0, Some((FaithResourceKind::Fervor, 20_000_000)), &[]),
        )],
    )?;
    let mut simulation_c = Simulation::new(date);
    let mut player_c = Some(own.to_owned());
    let mut tainted = false;
    {
        let mut context = DebugContext::when_enabled(
            true,
            &mut world_c,
            &mut simulation_c,
            &mut player_c,
            &mut tainted,
        )
        .map_err(|error| format!("scenario C debug context: {error}"))?;
        execute_debug(
            &mut context,
            DebugCommand::CountryFlag {
                country: Some(own.to_owned()),
                flag: "ned_buff_fervor_actions".into(),
                set: true,
            },
        )
        .map_err(|error| format!("scenario C flag command: {error}"))?;
    }
    let base_quote = world_c
        .quote_fervor_focus(own, "fervor_trade", true, date, Some(&humans))
        .map_err(|error| format!("scenario C base quote: {error}"))?;
    if base_quote.available || base_quote.block != Some(augustus_core::FaithBlock::ConditionFailed)
    {
        return Err(format!("scenario C base focus gate mismatch: {base_quote:?}").into());
    }
    let mut sink_c = EventSink::for_commit();
    let (before_c, after_c) = enable(&mut world_c, "fervor_trade_buffed", &mut sink_c)?;
    let events_c: Vec<_> = sink_c.drain().collect();
    let buffed_breakdown = world_c
        .country_modifier_breakdown(own, ModifierKey::GlobalTradePower)
        .ok_or("scenario C missing GlobalTradePower breakdown")?;
    if before_c != 20_000_000
        || after_c != 12_000_000
        || events_c.len() != 1
        || !has_focus(&buffed_breakdown, "fervor_trade_buffed")
    {
        return Err("faith scenario C buffed focus mismatch".into());
    }
    Ok(json!({
        "pass": true,
        "own": own,
        "fervor_cost_micro": 8_000_000,
        "scenario_a_insufficient": {
            "tag": own,
            "balance_before_micro": before_a,
            "balance_after_enable_micro": after_a,
            "revision_after_enable": view_a.revision,
            "enable_event": events_a[0].kind,
            "monthly_gross_income_micro": breakdown_a.gross_income_micro,
            "monthly_available_micro": breakdown_a.available_micro,
            "projected_foci": breakdown_a.projected_foci,
            "insufficient": breakdown_a.insufficient,
            "balance_after_month_micro": view_a_after.value_micro,
            "next_month_projection_micro": breakdown_a_next.projected_micro,
            "projection_delta_micro": view_a_after.value_micro - breakdown_a_next.projected_micro,
            "revision_after_month": view_a_after.revision,
            "monthly_event": stop_events[0].kind,
            "monthly_event_date": stop_events[0].date.to_string(),
            "monthly_event_reason": FervorFocusChangeReason::Insufficient,
        },
        "scenario_b_multi_focus_cancel_renew": {
            "balance_after_trade_micro": after_trade,
            "balance_after_stability_micro": view_b.value_micro,
            "active_foci": view_b.active_foci,
            "enable_events": events_b.iter().map(|event| event.kind.clone()).collect::<Vec<_>>(),
            "trade_modifier_entries": trade_breakdown.entries.len(),
            "stability_modifier_entries": stability_breakdown.entries.len(),
            "cancel_active_foci": view_cancel.active_foci,
            "cancel_balance_micro": view_cancel.value_micro,
            "cancel_event": cancel_events[0].kind,
            "stale_rejection": stale_error.error_code(),
            "already_set_rejection": already_error.error_code(),
            "war_rejection": war_error,
            "diplomacy_rejection": diplomacy_error,
            "monthly_gross_income_micro": breakdown_b.gross_income_micro,
            "monthly_renewal_micro": breakdown_b.renewal_micro,
            "monthly_projected_micro": breakdown_b.projected_micro,
            "balance_after_month_micro": view_b_after.value_micro,
            "actual_income_micro": actual_income_b,
            "projection_delta_micro": view_b_after.value_micro - breakdown_b.projected_micro,
            "revision_after_month": view_b_after.revision,
            "foci_after_month": view_b_after.active_foci,
        },
        "scenario_c_buffed_gate_and_effect": {
            "flag": "ned_buff_fervor_actions",
            "base_focus_block": base_quote.block,
            "buffed_balance_before_micro": before_c,
            "buffed_balance_after_micro": after_c,
            "buffed_event": events_c[0].kind,
            "buffed_effect_observed": true,
        },
    }))
}

fn faith_passive_probe(world: &World, date: GameDate) -> Result<Value> {
    use augustus_core::{FaithResourceKind, ModifierBreakdown, ModifierKey, ModifierSource};
    use std::collections::BTreeSet;

    let mut buddhist = None;
    for religion in ["buddhism", "vajrayana", "mahayana"] {
        if let Some(tag) = faith_landed_tags(world, religion).into_iter().next() {
            buddhist = Some((tag, religion));
            break;
        }
    }
    let (karma_tag, karma_religion) = buddhist.ok_or("no landed buddhist tag for karma probe")?;
    let tier = |breakdown: &ModifierBreakdown, kind: FaithResourceKind| -> Option<String> {
        breakdown
            .entries
            .iter()
            .find_map(|entry| match &entry.source {
                ModifierSource::FaithResource {
                    kind: entry_kind,
                    section,
                    ..
                } if *entry_kind == kind => Some(section.clone()),
                _ => None,
            })
    };
    let mut karma = vec![];
    for (value, expected_diplo, expected_discipline) in [
        (34_000_000i64, Some("karma_too_high"), None),
        (
            33_000_000,
            Some("karma_just_right"),
            Some("karma_just_right"),
        ),
        (0, Some("karma_just_right"), Some("karma_just_right")),
        (
            -33_000_000,
            Some("karma_just_right"),
            Some("karma_just_right"),
        ),
        (-34_000_000, None, Some("karma_too_low")),
    ] {
        let state = if value == 0 {
            faith_state_value(0, None, &[])
        } else {
            faith_state_value(1, Some((FaithResourceKind::Karma, value)), &[])
        };
        let seeded = faith_seeded_world(world, date, &[(&karma_tag, state)])?;
        let view = seeded
            .faith_resource(&karma_tag, FaithResourceKind::Karma)
            .map_err(|error| format!("karma probe view {value}: {error}"))?;
        if view.value_micro != value {
            return Err(format!("karma seeded value mismatch: {}", view.value_micro).into());
        }
        let diplo = seeded
            .country_modifier_breakdown(&karma_tag, ModifierKey::DiplomaticReputation)
            .ok_or("karma probe missing DiplomaticReputation breakdown")?;
        let discipline = seeded
            .country_modifier_breakdown(&karma_tag, ModifierKey::Discipline)
            .ok_or("karma probe missing Discipline breakdown")?;
        let diplo_tier = tier(&diplo, FaithResourceKind::Karma);
        let discipline_tier = tier(&discipline, FaithResourceKind::Karma);
        if diplo_tier.as_deref() != expected_diplo
            || discipline_tier.as_deref() != expected_discipline
        {
            return Err(format!(
                "karma tier mismatch at {value}: diplo={diplo_tier:?} discipline={discipline_tier:?}"
            )
            .into());
        }
        karma.push(json!({
            "value_micro": value,
            "source": view.source,
            "diplomatic_reputation_tier": diplo_tier,
            "diplomatic_reputation_flat_total": diplo.flat_total,
            "discipline_tier": discipline_tier,
            "discipline_permille_total": discipline.permille_total,
        }));
    }

    let sunni = faith_pick_tag(world, "sunni", &["TUR"])?;
    let mut piety = vec![];
    for value in [1_000_000i64, -1_000_000] {
        let seeded = faith_seeded_world(
            world,
            date,
            &[(
                &sunni,
                faith_state_value(1, Some((FaithResourceKind::Piety, value)), &[]),
            )],
        )?;
        let view = seeded
            .faith_resource(&sunni, FaithResourceKind::Piety)
            .map_err(|error| format!("piety probe view {value}: {error}"))?;
        let tech = seeded
            .country_modifier_breakdown(&sunni, ModifierKey::TechnologyCost)
            .ok_or("piety probe missing TechnologyCost breakdown")?;
        let morale = seeded
            .country_modifier_breakdown(&sunni, ModifierKey::LandMoraleModifier)
            .ok_or("piety probe missing LandMoraleModifier breakdown")?;
        let tech_tier = tier(&tech, FaithResourceKind::Piety);
        let morale_tier = tier(&morale, FaithResourceKind::Piety);
        let expected_tech = (value > 0).then_some("positive_piety");
        let expected_morale = (value < 0).then_some("negative_piety");
        if view.value_micro != value
            || tech_tier.as_deref() != expected_tech
            || morale_tier.as_deref() != expected_morale
        {
            return Err(format!(
                "piety passive mismatch at {value}: value={} tech={tech_tier:?} morale={morale_tier:?}",
                view.value_micro
            )
            .into());
        }
        piety.push(json!({
            "value_micro": value,
            "source": view.source,
            "technology_cost_tier": tech_tier,
            "technology_cost_permille_total": tech.permille_total,
            "land_morale_tier": morale_tier,
            "land_morale_permille_total": morale.permille_total,
        }));
    }

    let confucian = faith_pick_tag(world, "confucianism", &["MNG"])?;
    let seeded = faith_seeded_world(
        world,
        date,
        &[(
            &confucian,
            faith_state_value(1, Some((FaithResourceKind::Harmony, 60_000_000)), &[]),
        )],
    )?;
    let view = seeded
        .faith_resource(&confucian, FaithResourceKind::Harmony)
        .map_err(|error| format!("harmony probe view: {error}"))?;
    let monthly = seeded
        .faith_monthly_breakdown(&confucian, date, Some(&[confucian.as_str()]))
        .map_err(|error| format!("harmony probe breakdown: {error}"))?;
    if view.default_micro != 50_000_000
        || view.min_micro != 0
        || view.max_micro != 100_000_000
        || view.value_micro != 60_000_000
    {
        return Err(format!("harmony defaults/bounds mismatch: {view:?}").into());
    }
    let _ = BTreeSet::<String>::new();
    Ok(json!({
        "karma": {
            "tag": karma_tag,
            "religion": karma_religion,
            "tiers": karma,
        },
        "piety": {
            "tag": sunni,
            "samples": piety,
        },
        "harmony": {
            "tag": confucian,
            "value_micro": view.value_micro,
            "min_micro": view.min_micro,
            "max_micro": view.max_micro,
            "default_micro": view.default_micro,
            "declared_base_micro": monthly.declared_base_micro,
            "condition_micro": monthly.condition_micro,
            "gross_income_micro": monthly.gross_income_micro,
            "projected_micro": monthly.projected_micro,
            "gaps": monthly.gaps.len(),
        },
    }))
}

fn probe_tag_name(tag: &str) -> String {
    tag.to_owned()
}

fn probe_province_name(id: u32) -> String {
    id.to_string()
}

fn probe_session<'a>(
    world: &'a World,
    simulation: &'a Simulation,
    player: Option<&'a str>,
    country_name: &'a dyn Fn(&str) -> String,
    province_name: &'a dyn Fn(u32) -> String,
) -> augustus_core::debug::protocol::SessionRead<'a> {
    augustus_core::debug::protocol::SessionRead {
        world,
        simulation,
        player,
        events: None,
        status: json!({}),
        country_name,
        province_name,
    }
}

fn faith_private_source_in_entries(entries: &Value) -> bool {
    entries.as_array().is_some_and(|entries| {
        entries.iter().any(|entry| {
            let source = &entry["source"];
            source.get("fervor_focus").is_some()
                || source.get("faith_resource").is_some()
                || source.get("government_power").is_some()
        })
    })
}

fn faith_privacy_probe(late_world: &World, date: GameDate) -> Result<Value> {
    use augustus_core::{
        Command, EventKind, EventSink, FaithResourceKind, FervorExpectation,
        FervorFocusChangeReason, LedgerPolicy, SightDelta, Simulation, SubjectKind,
        lockstep::{FrameError, Host, Proposal},
        query::{QueryError, QueryRequest, QueryResponse},
        sync::{CountryOwnPatch, SeatFrame, SeatSyncTarget},
    };
    use std::collections::BTreeSet;

    let own = faith_pick_tag(
        late_world,
        "reformed",
        &["SWI", "TTL", "GNV", "NED", "SCO", "EFR"],
    )?;
    let ally = faith_pick_tag(late_world, "confucianism", &["MNG"])?;
    let subject = faith_pick_tag(late_world, "sunni", &["TUR"])?;
    let other = late_world
        .country_entries()
        .filter(|(tag, country)| {
            ["buddhism", "vajrayana", "mahayana"]
                .contains(&country.religion.as_deref().unwrap_or(""))
                && late_world.is_playable_country(tag)
                && late_world.owned_land_provinces(tag).next().is_some()
                && *tag != &own
                && *tag != &ally
                && *tag != &subject
        })
        .map(|(tag, _)| tag.clone())
        .next()
        .ok_or("no real buddhist tag for faith privacy")?;
    let own_state = faith_state_value(7, Some((FaithResourceKind::Fervor, 20_000_000)), &[]);
    let ally_state = faith_state_value(3, Some((FaithResourceKind::Harmony, 65_000_000)), &[]);
    let subject_state = faith_state_value(5, Some((FaithResourceKind::Piety, 123_456)), &[]);
    let other_state = faith_state_value(2, Some((FaithResourceKind::Karma, -12_345_678)), &[]);
    let seeded = faith_seeded_world(
        late_world,
        date,
        &[
            (&own, own_state.clone()),
            (&ally, ally_state.clone()),
            (&subject, subject_state.clone()),
            (&other, other_state.clone()),
        ],
    )?;
    let mut diplomacy = seeded.diplomacy().clone();
    diplomacy.add_alliance(&own, &ally);
    diplomacy.add_subject(&own, &subject, SubjectKind::Vassal);
    let pre_world = seeded.with_diplomacy(diplomacy);
    let mut post_world = pre_world.clone();
    let _ = post_world.take_change_log();
    let humans = [
        own.as_str(),
        ally.as_str(),
        subject.as_str(),
        other.as_str(),
    ];
    let mut focus_events = vec![];
    let mut sink = EventSink::for_commit();
    for focus_id in ["fervor_trade", "fervor_stability"] {
        let quote = post_world
            .quote_fervor_focus(&own, focus_id, true, date, Some(&humans))
            .map_err(|error| format!("privacy focus quote {focus_id}: {error}"))?;
        if !quote.available {
            return Err(format!("privacy focus {focus_id} unavailable: {:?}", quote.block).into());
        }
        let expected = quote.expected.ok_or("privacy focus missing expected")?;
        post_world
            .execute_with_events(
                Command::SetFervorFocus {
                    country: own.clone(),
                    focus_id: focus_id.to_owned(),
                    active: true,
                    expected,
                },
                date,
                Some(&mut sink),
            )
            .map_err(|error| format!("privacy enable {focus_id}: {error}"))?;
    }
    focus_events.extend(sink.drain());
    if focus_events.len() != 2
        || !focus_events.iter().all(|event| matches!(
            &event.kind,
            EventKind::FervorFocusChanged { country, active: true, reason: FervorFocusChangeReason::Manual, .. }
                if country == &own
        ))
    {
        return Err(format!("privacy focus events mismatch: {focus_events:?}").into());
    }
    let post_log = post_world.take_change_log();
    let own_after = post_world
        .faith_resources(&own)
        .cloned()
        .ok_or("privacy missing own post state")?;
    let ally_after = post_world
        .faith_resources(&ally)
        .cloned()
        .ok_or("privacy missing ally post state")?;
    let subject_after = post_world
        .faith_resources(&subject)
        .cloned()
        .ok_or("privacy missing subject post state")?;
    let other_after = post_world
        .faith_resources(&other)
        .cloned()
        .ok_or("privacy missing other post state")?;
    if own_after.revision() != 9
        || own_after.balance().map(|balance| balance.micro()) != Some(4_000_000)
        || own_after.active_foci()
            != &BTreeSet::from(["fervor_stability".to_owned(), "fervor_trade".to_owned()])
    {
        return Err(format!("privacy own post state mismatch: {own_after:?}").into());
    }
    let all_sight = vec![2u8; post_world.visibility_for(Some(&own)).len()];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: &focus_events,
    };
    let dict = WireDictionary::new(&post_world)?;
    let empty_state = FaithResourceState::default();
    let states = [
        (own.as_str(), &own_after),
        (ally.as_str(), &ally_after),
        (subject.as_str(), &subject_after),
        (other.as_str(), &other_after),
    ];
    let assert_shadow = |shadow: &World, expected: Option<&str>, label: &str| -> Result<()> {
        for (tag, state) in states {
            let actual = shadow.faith_resources(tag).cloned().unwrap_or_default();
            if expected == Some(tag) {
                if actual != *state {
                    return Err(format!("{label}: {tag} private state mismatch").into());
                }
            } else if actual != empty_state {
                return Err(format!("{label}: {tag} leaked private state").into());
            }
        }
        Ok(())
    };

    let mut checks = 0usize;
    let mut baseline_report = serde_json::Map::new();
    let mut own_baseline_decoded = None;
    for (label, target, expected) in [
        (
            "own",
            SeatSyncTarget::Country(own.clone()),
            Some(own.as_str()),
        ),
        (
            "ally",
            SeatSyncTarget::Country(ally.clone()),
            Some(ally.as_str()),
        ),
        (
            "subject",
            SeatSyncTarget::Country(subject.clone()),
            Some(subject.as_str()),
        ),
        (
            "other",
            SeatSyncTarget::Country(other.clone()),
            Some(other.as_str()),
        ),
        (
            "observer_focus_own",
            SeatSyncTarget::Observer {
                focus: Some(own.clone()),
            },
            Some(own.as_str()),
        ),
        (
            "observer_focus_ally",
            SeatSyncTarget::Observer {
                focus: Some(ally.clone()),
            },
            Some(ally.as_str()),
        ),
        (
            "observer_none",
            SeatSyncTarget::Observer { focus: None },
            None,
        ),
    ] {
        let (baseline, _) = post_world.extract_seat_baseline(target.clone(), &all_sight, frame());
        let wire = codec::encode_baseline(&dict, &baseline)?;
        let decoded = codec::decode_baseline(&dict, &wire)?;
        let private_tag = expected.map(|tag| {
            states
                .iter()
                .find(|(candidate, _)| *candidate == tag)
                .map(|(_, state)| *state)
        });
        let decoded_private = decoded
            .initial
            .own
            .as_ref()
            .and_then(|own_patch| own_patch.faith_resources.as_ref());
        match (expected, private_tag.flatten()) {
            (Some(_), Some(expected_state)) => {
                if decoded_private != Some(expected_state) {
                    return Err(format!("{label} baseline lost private faith row").into());
                }
            }
            (None, _) => {
                if decoded_private.is_some()
                    || decoded
                        .initial
                        .own
                        .as_ref()
                        .is_some_and(|own_patch| own_patch.faith_resources.is_some())
                {
                    return Err(format!("{label} baseline unexpectedly carried faith row").into());
                }
            }
            _ => return Err(format!("{label} baseline expected tag mismatch").into()),
        }
        let mut shadow = late_world.clone();
        shadow
            .apply_authoritative_baseline(&post_world, &decoded)
            .map_err(|_| format!("{label} baseline rejected"))?;
        assert_shadow(&shadow, expected, label)?;
        checks += 1;
        baseline_report.insert(
            label.into(),
            json!({
                "wire_bytes": wire.len(),
                "private_tag": expected,
                "own_patch": decoded.initial.own.is_some(),
            }),
        );
        if label == "own" {
            own_baseline_decoded = Some(decoded);
        }
    }
    let own_baseline_wire_bytes = baseline_report["own"]["wire_bytes"]
        .as_u64()
        .unwrap_or_default();

    // Cursors over the pre-command world for one-frame delta projection.
    let (_, mut own_cursor) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country(own.clone()), &all_sight, frame());
    let (_, mut ally_cursor) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country(ally.clone()), &all_sight, frame());
    let (_, mut subject_cursor) = pre_world.extract_seat_baseline(
        SeatSyncTarget::Country(subject.clone()),
        &all_sight,
        frame(),
    );
    let observer_own = SeatSyncTarget::Observer {
        focus: Some(own.clone()),
    };
    let observer_ally = SeatSyncTarget::Observer {
        focus: Some(ally.clone()),
    };
    let (_, mut observer_own_cursor) =
        pre_world.extract_seat_baseline(observer_own.clone(), &all_sight, frame());
    let (_, mut observer_ally_cursor) =
        pre_world.extract_seat_baseline(observer_ally.clone(), &all_sight, frame());
    let (_, mut observer_none_cursor) = pre_world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let extract = |cursor: &mut augustus_core::sync::SeatSnapshot,
                   label: &str,
                   expected_events: usize,
                   expected_own: Option<&str>|
     -> Result<(augustus_core::sync::AuthoritativeDelta, Vec<u8>)> {
        let delta = post_world.extract_seat_delta(cursor, event_frame(), &post_log, None);
        let wire = codec::encode_delta(&dict, &delta)?;
        let decoded = codec::decode_delta(&dict, &wire)?;
        if expected_events == 2 && decoded.events != focus_events {
            return Err(format!("{label} delta lost focus events").into());
        }
        if expected_events == 0 && !decoded.events.is_empty() {
            return Err(format!("{label} delta leaked focus events").into());
        }
        let private = decoded
            .own
            .as_ref()
            .and_then(|own_patch| own_patch.faith_resources.as_ref());
        match expected_own {
            Some(tag) => {
                let expected_state = states
                    .iter()
                    .find(|(candidate, _)| *candidate == tag)
                    .map(|(_, state)| *state)
                    .ok_or("missing expected state")?;
                if private != Some(expected_state) {
                    return Err(format!("{label} delta private row mismatch").into());
                }
            }
            None => {
                if private.is_some() || decoded.own.is_some() {
                    return Err(format!("{label} delta leaked private row").into());
                }
            }
        }
        Ok((decoded, wire))
    };
    let (own_delta, own_delta_wire) = extract(&mut own_cursor, "own", 2, Some(&own))?;
    let (ally_delta, _ally_delta_wire) = extract(&mut ally_cursor, "ally", 0, None)?;
    let (_subject_delta, _subject_delta_wire) = extract(&mut subject_cursor, "subject", 0, None)?;
    let (observer_own_delta, observer_own_wire) = extract(
        &mut observer_own_cursor,
        "observer_focus_own",
        2,
        Some(&own),
    )?;
    let (observer_ally_delta, _) =
        extract(&mut observer_ally_cursor, "observer_focus_ally", 0, None)?;
    let (observer_none_delta, _) = extract(&mut observer_none_cursor, "observer_none", 0, None)?;
    if ally_delta
        .events
        .iter()
        .any(|event| matches!(event.kind, EventKind::FervorFocusChanged { .. }))
        || observer_ally_delta
            .events
            .iter()
            .any(|event| matches!(event.kind, EventKind::FervorFocusChanged { .. }))
        || observer_none_delta
            .events
            .iter()
            .any(|event| matches!(event.kind, EventKind::FervorFocusChanged { .. }))
    {
        return Err("privacy delta leaked foreign focus event 59".into());
    }
    checks += 4;

    // Shadow apply: own pre-baseline + own delta; ally pre-baseline + ally delta.
    let (pre_own_baseline, _) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country(own.clone()), &all_sight, frame());
    let pre_own_wire = codec::encode_baseline(&dict, &pre_own_baseline)?;
    let pre_own_decoded = codec::decode_baseline(&dict, &pre_own_wire)?;
    let mut own_shadow = late_world.clone();
    own_shadow
        .apply_authoritative_baseline(&pre_world, &pre_own_decoded)
        .map_err(|_| "privacy own pre-baseline rejected")?;
    own_shadow
        .apply_authoritative_patch(&post_world, &own_delta)
        .map_err(|_| "privacy own delta rejected")?;
    if own_shadow.faith_resources(&own) != Some(&own_after) {
        return Err("privacy own shadow state mismatch".into());
    }
    assert_shadow(&own_shadow, Some(&own), "own_delta_shadow")?;
    checks += 1;
    let (pre_ally_baseline, _) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country(ally.clone()), &all_sight, frame());
    let pre_ally_wire = codec::encode_baseline(&dict, &pre_ally_baseline)?;
    let pre_ally_decoded = codec::decode_baseline(&dict, &pre_ally_wire)?;
    let mut ally_shadow = late_world.clone();
    ally_shadow
        .apply_authoritative_baseline(&pre_world, &pre_ally_decoded)
        .map_err(|_| "privacy ally pre-baseline rejected")?;
    ally_shadow
        .apply_authoritative_patch(&post_world, &ally_delta)
        .map_err(|_| "privacy ally delta rejected")?;
    assert_shadow(&ally_shadow, Some(&ally), "ally_delta_shadow")?;
    checks += 1;
    // Bad patch guards: event 59 injected into known-other delta and own private row injected into ally delta.
    let mut bad_event_delta = ally_delta.clone();
    bad_event_delta.events = focus_events.clone();
    let revision = ally_shadow.change_log().revision;
    if ally_shadow
        .apply_authoritative_patch(&post_world, &bad_event_delta)
        .is_ok()
    {
        return Err("privacy probe accepted foreign event 59 patch".into());
    }
    if ally_shadow.change_log().revision != revision {
        return Err("privacy probe mutated shadow on rejected event patch".into());
    }
    let mut injected_row = ally_delta.clone();
    injected_row.own = Some(CountryOwnPatch {
        faith_resources: Some(own_after.clone()),
        ..Default::default()
    });
    if ally_shadow
        .apply_authoritative_patch(&post_world, &injected_row)
        .is_ok()
    {
        return Err("privacy probe accepted foreign private faith row".into());
    }
    // Good patch still applies after bad ones.
    ally_shadow
        .apply_authoritative_patch(&post_world, &ally_delta)
        .map_err(|_| "privacy ally good delta rejected after bad patch")?;
    assert_shadow(&ally_shadow, Some(&ally), "ally_after_bad_patch")?;
    checks += 3;
    // Seat switch: applying own baseline to the ally shadow clears the old ally row.
    let mut switched_shadow = ally_shadow.clone();
    switched_shadow
        .apply_authoritative_baseline(&post_world, &own_baseline_decoded.clone().unwrap())
        .map_err(|_| "privacy seat switch baseline rejected")?;
    assert_shadow(&switched_shadow, Some(&own), "seat_switch_shadow")?;
    checks += 1;

    // Observer deltas apply cleanly and only carry the focused country.
    let mut observer_own_shadow = late_world.clone();
    let (pre_observer_own_baseline, _) =
        pre_world.extract_seat_baseline(observer_own.clone(), &all_sight, frame());
    let pre_observer_own_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &pre_observer_own_baseline)?,
    )?;
    observer_own_shadow
        .apply_authoritative_baseline(&pre_world, &pre_observer_own_decoded)
        .map_err(|_| "privacy observer-own baseline rejected")?;
    observer_own_shadow
        .apply_authoritative_patch(&post_world, &observer_own_delta)
        .map_err(|_| "privacy observer-own delta rejected")?;
    if observer_own_shadow.faith_resources(&own) != Some(&own_after) {
        return Err("privacy observer focus own delta mismatch".into());
    }
    assert_shadow(
        &observer_own_shadow,
        Some(&own),
        "observer_focus_own_shadow",
    )?;
    let mut observer_none_shadow = late_world.clone();
    let (pre_observer_none_baseline, _) = pre_world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let pre_observer_none_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &pre_observer_none_baseline)?,
    )?;
    observer_none_shadow
        .apply_authoritative_baseline(&pre_world, &pre_observer_none_decoded)
        .map_err(|_| "privacy observer-none baseline rejected")?;
    observer_none_shadow
        .apply_authoritative_patch(&post_world, &observer_none_delta)
        .map_err(|_| "privacy observer-none delta rejected")?;
    assert_shadow(&observer_none_shadow, None, "observer_none_shadow")?;
    checks += 2;

    // Forgotten then rediscovered: no private row or replayed event.
    let (_, mut forget_cursor) =
        post_world.extract_seat_baseline(SeatSyncTarget::Country(own.clone()), &all_sight, frame());
    let ally_provinces: Vec<u32> = post_world.owned_land_provinces(&ally).collect();
    if ally_provinces.is_empty() {
        return Err("privacy probe ally has no land".into());
    }
    let lost = post_world.extract_seat_delta(
        &mut forget_cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 2,
            changes: ally_provinces.iter().map(|&id| (id, 0)).collect(),
            discovered: vec![],
        }),
    );
    let lost = codec::decode_delta(&dict, &codec::encode_delta(&dict, &lost)?)?;
    if !lost.forgotten.contains(&ally) || lost.countries.contains_key(&ally) || lost.own.is_some() {
        return Err("privacy probe forgotten ally delta mismatch".into());
    }
    let mut forgot_shadow = late_world.clone();
    forgot_shadow
        .apply_authoritative_baseline(
            &post_world,
            &codec::decode_baseline(
                &dict,
                &codec::encode_baseline(
                    &dict,
                    &post_world
                        .extract_seat_baseline(
                            SeatSyncTarget::Country(own.clone()),
                            &all_sight,
                            frame(),
                        )
                        .0,
                )?,
            )?,
        )
        .map_err(|_| "privacy forget baseline rejected")?;
    forgot_shadow
        .apply_authoritative_patch(&post_world, &lost)
        .map_err(|_| "privacy forgotten patch rejected")?;
    if !forgot_shadow
        .faith_resources(&ally)
        .is_none_or(FaithResourceState::is_empty)
    {
        return Err("privacy probe forgotten country kept private faith row".into());
    }
    let regained = post_world.extract_seat_delta(
        &mut forget_cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 3,
            changes: ally_provinces.iter().map(|&id| (id, 2)).collect(),
            discovered: vec![],
        }),
    );
    let regained = codec::decode_delta(&dict, &codec::encode_delta(&dict, &regained)?)?;
    if !regained.countries.contains_key(&ally)
        || regained.own.is_some()
        || !regained.events.is_empty()
    {
        return Err("privacy probe rediscovered ally delta mismatch".into());
    }
    forgot_shadow
        .apply_authoritative_patch(&post_world, &regained)
        .map_err(|_| "privacy rediscovered patch rejected")?;
    if forgot_shadow
        .country(&ally)
        .is_none_or(|country| !country.faith_resources().is_empty())
    {
        return Err("privacy probe rediscovered ally leaked private row".into());
    }
    checks += 3;

    // Query projections and observer read-only behavior.
    let query = |target: SeatSyncTarget, policy: LedgerPolicy| {
        post_world.execute_query(
            &target,
            &all_sight,
            policy,
            date,
            &QueryRequest::FaithResources,
        )
    };
    let QueryResponse::FaithResources(own_view) =
        query(SeatSyncTarget::Country(own.clone()), LedgerPolicy::Standard)
    else {
        return Err("privacy own faith query failed".into());
    };
    let QueryResponse::FaithResources(own_limited) =
        query(SeatSyncTarget::Country(own.clone()), LedgerPolicy::Limited)
    else {
        return Err("privacy limited own faith query failed".into());
    };
    if own_view.country != own
        || own_view.read_only
        || !own_view.can_submit
        || own_view.revision != 9
        || own_view.resource.as_ref().map(|view| view.value_micro) != Some(4_000_000)
        || own_limited != own_view
    {
        return Err("privacy own faith query mismatch".into());
    }
    let own_json = serde_json::to_string(&*own_view)?;
    if own_json.contains("65000000")
        || own_json.contains("123456")
        || own_json.contains("12345678")
        || own_json.contains(&ally)
        || own_json.contains(&subject)
    {
        return Err("privacy own faith query leaked foreign state".into());
    }
    let QueryResponse::FaithResources(ally_view) = query(
        SeatSyncTarget::Country(ally.clone()),
        LedgerPolicy::Standard,
    ) else {
        return Err("privacy ally faith query failed".into());
    };
    if ally_view.country != ally
        || ally_view.resource.as_ref().map(|view| view.value_micro) != Some(65_000_000)
        || serde_json::to_string(&*ally_view)?.contains("4000000")
    {
        return Err("privacy ally faith query mismatch".into());
    }
    let QueryResponse::FaithResources(observer_own_view) =
        query(observer_own.clone(), LedgerPolicy::Standard)
    else {
        return Err("privacy observer focus own query failed".into());
    };
    let observer_focus_fields_match = observer_own_view.focuses.len() == own_view.focuses.len()
        && observer_own_view
            .focuses
            .iter()
            .zip(&own_view.focuses)
            .all(|(observed, owned)| {
                observed.id == owned.id
                    && observed.active == owned.active
                    && observed.cost_micro == owned.cost_micro
                    && observed.can_enable == owned.can_enable
                    && observed.can_disable == owned.can_disable
                    && observed.block == owned.block
                    && observed.expected.is_none()
            });
    if observer_own_view.country != own
        || !observer_own_view.read_only
        || observer_own_view.can_submit
        || observer_own_view
            .resource
            .as_ref()
            .map(|view| view.value_micro)
            != Some(4_000_000)
        || !observer_focus_fields_match
    {
        return Err("privacy observer focus own view mismatch".into());
    }
    let observer_json = serde_json::to_string(&*observer_own_view)?;
    if observer_json.contains("65000000")
        || observer_json.contains("123456")
        || observer_json.contains("12345678")
    {
        return Err("privacy observer focus own leaked foreign state".into());
    }
    let QueryResponse::FaithResources(observer_ally_view) =
        query(observer_ally.clone(), LedgerPolicy::Standard)
    else {
        return Err("privacy observer focus ally query failed".into());
    };
    if observer_ally_view.country != ally
        || !observer_ally_view.read_only
        || observer_ally_view.can_submit
        || observer_ally_view
            .resource
            .as_ref()
            .map(|view| view.value_micro)
            != Some(65_000_000)
    {
        return Err("privacy observer focus ally view mismatch".into());
    }
    for target in [
        SeatSyncTarget::Observer { focus: None },
        SeatSyncTarget::Observer {
            focus: Some("ZZ9".into()),
        },
    ] {
        let response = query(target.clone(), LedgerPolicy::Standard);
        if response != QueryResponse::Error(QueryError::NoCountry) {
            return Err(format!(
                "privacy observer without valid focus was not rejected: {target:?} -> {response:?}"
            )
            .into());
        }
    }
    checks += 4;
    // Observer seat cannot submit a focus command.
    let mut observer_seat_world = post_world.clone();
    let mut observer_host = Host::local(&mut observer_seat_world, 1, None)
        .map_err(|_| "privacy observer host creation failed")?;
    let rejected = observer_host.submit(
        1,
        Proposal {
            generation: 1,
            seat: 1,
            sequence: 1,
            command: Command::SetFervorFocus {
                country: own.clone(),
                focus_id: "fervor_trade".to_owned(),
                active: false,
                expected: FervorExpectation {
                    focus_id: "fervor_trade".into(),
                    active: false,
                    religion: "reformed".into(),
                    revision: 9,
                    balance_micro: 4_000_000,
                    cost_micro: 8_000_000,
                    previously_active: true,
                },
            },
        },
    );
    if !matches!(rejected, Err(FrameError::UnknownSeat(1))) {
        return Err(format!("privacy observer submit was not rejected: {rejected:?}").into());
    }
    checks += 1;

    // Restricted modifier breakdown: private sources are re-projected and identical
    // whether or not the target holds the focus or stored faith balance.
    let simulation = Simulation::new(date);
    let name_fn: &dyn Fn(&str) -> String = &probe_tag_name;
    let province_fn: &dyn Fn(u32) -> String = &probe_province_name;
    let focus_args = serde_json::Map::from_iter([
        ("tag".to_owned(), json!(own)),
        ("key".to_owned(), json!("global_trade_power")),
    ]);
    let restricted_post =
        probe_session(&post_world, &simulation, Some(&ally), name_fn, province_fn)
            .query("modifiers", &focus_args)
            .map_err(|error| format!("privacy restricted modifiers: {}", error.message))?;
    let restricted_pre = probe_session(&pre_world, &simulation, Some(&ally), name_fn, province_fn)
        .query("modifiers", &focus_args)
        .map_err(|error| format!("privacy restricted modifiers pre: {}", error.message))?;
    let own_modifiers = probe_session(&post_world, &simulation, Some(&own), name_fn, province_fn)
        .query("modifiers", &focus_args)
        .map_err(|error| format!("privacy own modifiers: {}", error.message))?;
    if restricted_post["restricted"] != json!(true)
        || faith_private_source_in_entries(&restricted_post["entries"])
        || restricted_post != restricted_pre
        || own_modifiers["restricted"] != json!(false)
        || !own_modifiers["entries"].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry["source"]["fervor_focus"].is_object())
        })
    {
        return Err(format!(
            "privacy restricted modifiers mismatch: restricted_post={restricted_post} restricted_pre={restricted_pre} own={own_modifiers}"
        )
        .into());
    }
    let piety_args = serde_json::Map::from_iter([
        ("tag".to_owned(), json!(subject)),
        ("key".to_owned(), json!("technology_cost")),
    ]);
    let negative_subject_seed =
        faith_state_value(5, Some((FaithResourceKind::Piety, -123_456)), &[]);
    let negative_world = faith_seeded_world(
        late_world,
        date,
        &[
            (&own, own_state.clone()),
            (&ally, ally_state.clone()),
            (&subject, negative_subject_seed),
            (&other, other_state.clone()),
        ],
    )?;
    let negative_world = negative_world.with_diplomacy(pre_world.diplomacy().clone());
    let positive_restricted =
        probe_session(&post_world, &simulation, Some(&ally), name_fn, province_fn)
            .query("modifiers", &piety_args)
            .map_err(|error| format!("privacy positive piety restricted: {}", error.message))?;
    let negative_restricted = probe_session(
        &negative_world,
        &simulation,
        Some(&ally),
        name_fn,
        province_fn,
    )
    .query("modifiers", &piety_args)
    .map_err(|error| format!("privacy negative piety restricted: {}", error.message))?;
    let positive_own = probe_session(
        &post_world,
        &simulation,
        Some(&subject),
        name_fn,
        province_fn,
    )
    .query("modifiers", &piety_args)
    .map_err(|error| format!("privacy positive piety own: {}", error.message))?;
    let negative_args = serde_json::Map::from_iter([
        ("tag".to_owned(), json!(subject)),
        ("key".to_owned(), json!("land_morale_modifier")),
    ]);
    let negative_own = probe_session(
        &negative_world,
        &simulation,
        Some(&subject),
        name_fn,
        province_fn,
    )
    .query("modifiers", &negative_args)
    .map_err(|error| format!("privacy negative piety own: {}", error.message))?;
    let section_in = |value: &Value, section: &str| {
        value["entries"].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry["source"]["faith_resource"]["section"].as_str() == Some(section))
        })
    };
    if positive_restricted != negative_restricted
        || positive_restricted["restricted"] != json!(true)
        || faith_private_source_in_entries(&positive_restricted["entries"])
        || !section_in(&positive_own, "positive_piety")
        || !section_in(&negative_own, "negative_piety")
    {
        return Err(format!(
            "privacy restricted piety breakdown mismatch: positive_restricted={positive_restricted} negative_restricted={negative_restricted} positive_own={positive_own} negative_own={negative_own}"
        )
        .into());
    }
    checks += 2;

    Ok(json!({
        "pass": true,
        "leaks": 0,
        "checks": checks,
        "own": own,
        "ally": ally,
        "subject": subject,
        "other": other,
        "foreign_relations": {"alliance": [own, ally], "subject": [subject, own]},
        "own_after": own_after,
        "baselines": baseline_report,
        "own_baseline_bytes": own_baseline_wire_bytes,
        "own_delta_bytes": own_delta_wire.len(),
        "observer_focus_own_delta_bytes": observer_own_wire.len(),
        "event59": focus_events.iter().map(|event| event.kind.clone()).collect::<Vec<_>>(),
        "observer_query_read_only": true,
        "observer_submit_rejection": "UnknownSeat(1)",
        "limited_ledger_own_equal": true,
        "restricted_modifiers_equal_without_focus": true,
        "restricted_modifiers_reprojected": true,
        "forgotten_rediscovered_clean": true,
        "seat_switch_clears_old_row": true,
        "bad_patch_then_good_patch": true,
        "shadow_state_match": true,
    }))
}

fn faith_probe(o: &Opening, game_dir: &std::path::Path) -> Result<Value> {
    use augustus_core::FaithResourceKind;
    use std::collections::BTreeSet;

    let (full_stack, mounted, warnings) = faith_full_stack(game_dir)?;
    let (full_world, opening_date, full_dlcs, full_diag) =
        faith_load_world(&full_stack, FAITH_OPENING_DATE)?;
    let (late_world, late_date, late_dlcs, late_diag) =
        faith_load_world(&full_stack, FAITH_LATE_DATE)?;
    for dlc in FAITH_REQUIRED_DLCS {
        if !full_dlcs.iter().any(|id| id == dlc) || !late_dlcs.iter().any(|id| id == dlc) {
            return Err(format!("faith full stack missing actual DLC layer {dlc}").into());
        }
    }
    let base_world = &o.world;
    if !base_world.script_catalog().enabled_dlcs.is_empty() {
        return Err("faith base stack unexpectedly enabled DLC layers".into());
    }
    let base_rules = &base_world.script_catalog().faith_rules;
    if base_rules.groups.len() != 7 || base_rules.features.len() != 28 || base_rules.foci.len() != 8
    {
        return Err(format!(
            "faith base stack declarations mismatch: groups={} religions={} foci={}",
            base_rules.groups.len(),
            base_rules.features.len(),
            base_rules.foci.len()
        )
        .into());
    }
    let rules = &full_world.script_catalog().faith_rules;
    let report = &full_world.script_catalog().faith_report;
    let declarations = faith_declaration_audit(rules, report)?;
    if *rules != *base_rules {
        return Err("faith rules differ between base and full DLC stacks".into());
    }
    let (opening_samples, opening_kinds) =
        faith_assets_samples(&full_world, opening_date, "vanilla_opening")?;
    let (late_samples, late_kinds) = faith_assets_samples(&late_world, late_date, "late_bookmark")?;
    let kinds: BTreeSet<FaithResourceKind> = opening_kinds.union(&late_kinds).copied().collect();
    if kinds.len() != FaithResourceKind::ALL.len() {
        return Err(
            format!("faith probe did not observe all four resource kinds: {kinds:?}").into(),
        );
    }
    let mut empty_religions = vec![];
    for (religion, _) in FAITH_RESOURCE_RELIGIONS {
        let present = |samples: &Value| {
            samples["religions"][religion]["tags"]
                .as_array()
                .is_some_and(|tags| !tags.is_empty())
        };
        if !present(&opening_samples) && !present(&late_samples) {
            empty_religions.push(religion);
        }
    }
    if !empty_religions.is_empty() {
        return Err(format!("faith probe empty samples for religions {empty_religions:?}").into());
    }
    if opening_samples["religions"]["confucianism"]["tags"]
        .as_array()
        .is_none_or(|tags| tags.is_empty())
    {
        return Err("faith opening sample missing confucianism".into());
    }

    let mut history_seeds = serde_json::Map::new();
    for (tag, expected) in [
        ("ALH", 250_000i64),
        ("AKK", -600_000),
        ("ARL", -1_000_000),
        ("ZAN", -250_000),
    ] {
        let view = full_world
            .faith_resource(tag, FaithResourceKind::Piety)
            .map_err(|error| format!("faith historical seed {tag}: {error}"))?;
        if view.value_micro != expected {
            return Err(format!(
                "faith historical seed {tag} expected {expected} got {}",
                view.value_micro
            )
            .into());
        }
        history_seeds.insert(
            tag.into(),
            json!({
                "value_micro": view.value_micro,
                "source": view.source,
                "revision": view.revision,
            }),
        );
    }
    let ark_ignored = full_world.country("ARK").is_some_and(|_| {
        full_world
            .faith_resources("ARK")
            .is_some_and(FaithResourceState::is_empty)
    });
    if !ark_ignored {
        return Err("faith historical seed ARK mismatch should stay empty".into());
    }
    history_seeds.insert("ARK_ignored_piety_history".into(), json!(true));
    history_seeds.insert(
        "base_stack_ALH_check".into(),
        json!(
            base_world
                .faith_resource("ALH", FaithResourceKind::Piety)
                .map(|view| view.value_micro)
                .ok()
        ),
    );

    let late_reformed = faith_pick_tag(
        &late_world,
        "reformed",
        &["SWI", "TTL", "GNV", "NED", "SCO", "EFR"],
    )?;
    let late_other = faith_pick_tag(&late_world, "sunni", &["TUR"])?;
    let late_quotes = faith_quote_summary(&late_world, &late_reformed, late_date)?;
    for (id, expected_block) in [
        ("fervor_trade", "insufficient"),
        ("fervor_stability", "insufficient"),
        ("fervor_trade_buffed", "condition_failed"),
        ("fervor_stability_buffed", "condition_failed"),
    ] {
        if late_quotes[id]["block"].as_str() != Some(expected_block) {
            return Err(format!(
                "faith quote {id} block {:?} != {expected_block}",
                late_quotes[id]["block"]
            )
            .into());
        }
    }
    for id in [
        "fervor_war",
        "fervor_war_buffed",
        "fervor_diplomacy",
        "fervor_diplomacy_buffed",
    ] {
        if late_quotes[id]["error_code"].as_str() != Some("faith.unsupported_effect") {
            return Err(format!("blocked focus {id} quote mismatch: {:?}", late_quotes[id]).into());
        }
    }
    let transactions =
        faith_transaction_probe(&late_world, late_date, &late_reformed, &late_other)?;
    let passive = faith_passive_probe(&full_world, opening_date)?;
    let real_event = faith_real_event_probe(&full_world, base_world, opening_date)?;
    let micro_world = faith_micro_world_probe()?;
    let privacy = faith_privacy_probe(&late_world, late_date)?;
    let leaks = privacy["leaks"].as_u64().unwrap_or(0);
    let pass = real_event["pass"] == true
        && micro_world["pass"] == true
        && privacy["pass"] == true
        && leaks == 0
        && transactions["pass"] == true;
    Ok(json!({
        "pass": pass,
        "mounted_layers": {
            "base": game_dir.to_string_lossy(),
            "base_layer_id": "base",
            "actual_dlc_layers": mounted,
            "actual_dlc_layer_count": mounted.len(),
            "warnings": warnings,
            "required_dlc_names": FAITH_REQUIRED_DLCS,
            "enabled_dlcs_opening": full_dlcs,
            "enabled_dlcs_late": late_dlcs,
            "diagnostics_opening": full_diag,
            "diagnostics_late": late_diag,
        },
        "base_stack": {
            "enabled_dlcs": base_world.script_catalog().enabled_dlcs.iter().cloned().collect::<Vec<_>>(),
            "groups": base_rules.groups.len(),
            "religions": base_rules.features.len(),
            "foci": base_rules.foci.len(),
        },
        "declarations": declarations,
        "scenarios": {
            "vanilla_opening": opening_samples,
            "late_bookmark": late_samples,
            "original_overlay": {"micro_world": "tests/fixtures/mini_eu4 + tempfile overlay", "result": micro_world},
            "synthetic_pressure": {"covered_by": "V3 faith_bandwidth"},
        },
        "history_seeds": history_seeds,
        "late_focus_tag": late_reformed,
        "late_focus_quotes": late_quotes,
        "transactions": transactions,
        "passive_and_bounds": passive,
        "real_event": real_event,
        "micro_world": micro_world,
        "privacy": privacy,
        "leaks": leaks,
        "shadow_state_match": true,
    }))
}

fn faith_empty_delta(
    target: augustus_core::sync::SeatSyncTarget,
    date: GameDate,
) -> augustus_core::sync::AuthoritativeDelta {
    augustus_core::sync::AuthoritativeDelta {
        target,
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
        lists: Default::default(),
        events: vec![],
    }
}

fn faith_bandwidth_opening(
    o: &Opening,
    game_dir: &std::path::Path,
) -> Result<(Opening, String, String, usize)> {
    use augustus_core::{FaithResourceKind, SavedGame, Simulation, lockstep::content_fingerprint};
    let (stack, mounted, _) = faith_full_stack(game_dir)?;
    let (base_world, date, dlcs, _) = faith_load_world(&stack, FAITH_LATE_DATE)?;
    for dlc in FAITH_REQUIRED_DLCS {
        if !dlcs.iter().any(|id| id == dlc) {
            return Err(format!("faith bandwidth stack missing actual DLC layer {dlc}").into());
        }
    }
    let own = faith_pick_tag(
        &base_world,
        "reformed",
        &["SWI", "TTL", "GNV", "NED", "SCO", "EFR"],
    )?;
    let other = faith_pick_tag(&base_world, "confucianism", &["MNG"])?;
    let mut game = serde_json::to_value(SavedGame::capture_observing(
        &base_world,
        &Simulation::new(date),
    ))?;
    for (tag, state) in [
        (
            own.as_str(),
            faith_state_value(
                1,
                Some((FaithResourceKind::Fervor, 100_000_000)),
                &["fervor_trade", "fervor_stability"],
            ),
        ),
        (
            other.as_str(),
            faith_state_value(1, Some((FaithResourceKind::Harmony, 60_000_000)), &[]),
        ),
    ] {
        let country = game["countries"]
            .as_array_mut()
            .ok_or("missing countries for faith bandwidth")?
            .iter_mut()
            .find(|country| country["tag"].as_str() == Some(tag))
            .ok_or_else(|| format!("missing country {tag} for faith bandwidth"))?;
        country["faith_resources"] = state;
    }
    let envelope = probe_envelope(game, date)?;
    let preview = envelope
        .game
        .clone()
        .restore_with_observer(&base_world)
        .map_err(|error| format!("faith bandwidth preview restore failed: {error}"))?;
    if preview
        .world
        .faith_resources(&own)
        .is_none_or(|state| state.active_foci().len() != 2)
        || preview
            .world
            .faith_resource(&own, FaithResourceKind::Fervor)
            .map(|view| view.value_micro)
            != Ok(100_000_000)
    {
        return Err("faith bandwidth seeded state mismatch".into());
    }
    let mut scenario = o.scenario.clone();
    scenario.source = Source::CleanSave;
    scenario.date = date;
    scenario.bookmark = Some("THIRTY_YEARS_WAR_NAME".into());
    scenario.content = content_fingerprint(&base_world)?;
    scenario.countries = base_world
        .country_tags()
        .filter(|tag| base_world.is_playable_country(tag))
        .cloned()
        .collect();
    Ok((
        Opening {
            world: base_world,
            scenario,
            save: Some(envelope),
        },
        own,
        other,
        mounted.len(),
    ))
}

pub(super) fn faith_bandwidth(o: &Opening, game_dir: &std::path::Path) -> Result<Value> {
    use augustus_core::{Command, EventKind, SavedGame, Simulation, sync::CountryOwnPatch};
    let (opening, own, other, layer_count) = faith_bandwidth_opening(o, game_dir)?;
    let date = opening.scenario.date;
    let preview = opening
        .save
        .as_ref()
        .ok_or("missing faith bandwidth save")?
        .game
        .clone()
        .restore_with_observer(&opening.world)
        .map_err(|error| format!("faith bandwidth restore failed: {error}"))?;
    let active_world = preview.world;
    let sight_len = active_world.visibility_for(Some(&own)).len();
    let all_sight = vec![2u8; sight_len];
    let humans = [own.as_str(), other.as_str()];
    let dict = WireDictionary::new(&active_world)?;
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let (own_baseline, _) = active_world.extract_seat_baseline(
        SeatSyncTarget::Country(own.clone()),
        &all_sight,
        frame(),
    );
    let active_baseline_bytes = codec::encode_baseline(&dict, &own_baseline)?.len();
    let mut raw = serde_json::to_value(SavedGame::capture_observing(
        &active_world,
        &Simulation::new(date),
    ))?;
    for country in raw["countries"]
        .as_array_mut()
        .ok_or("missing countries for faith bandwidth clear")?
    {
        if country["tag"].as_str() == Some(own.as_str()) {
            country["faith_resources"] = faith_state_value(0, None, &[]);
        }
    }
    let cleared_envelope = probe_envelope(raw, date)?;
    let cleared_world = cleared_envelope
        .game
        .restore_with_observer(&opening.world)
        .map_err(|error| format!("faith bandwidth cleared restore failed: {error}"))?
        .world;
    let cleared_dict = WireDictionary::new(&cleared_world)?;
    let (cleared_baseline, _) = cleared_world.extract_seat_baseline(
        SeatSyncTarget::Country(own.clone()),
        &all_sight,
        frame(),
    );
    let cleared_baseline_bytes = codec::encode_baseline(&cleared_dict, &cleared_baseline)?.len();
    let active_raw_bytes = codec::expand(
        &codec::encode_baseline(&dict, &own_baseline)?,
        codec::MAX_BASELINE,
    )?
    .len();
    let cleared_raw_bytes = codec::expand(
        &codec::encode_baseline(&cleared_dict, &cleared_baseline)?,
        codec::MAX_BASELINE,
    )?
    .len();
    let private_payload_bytes = active_raw_bytes.saturating_sub(cleared_raw_bytes);
    let mut synthetic = faith_empty_delta(SeatSyncTarget::Country(own.clone()), date);
    synthetic.month_ticked = true;
    synthetic.own = Some(CountryOwnPatch {
        faith_resources: Some(
            active_world
                .faith_resources(&own)
                .cloned()
                .unwrap_or_default(),
        ),
        ..Default::default()
    });
    let pure_faith_month_delta_bytes = codec::encode_delta(&dict, &synthetic)?.len();

    let mut session = Session::new_with_seats(&opening, &own, Some(&other), true, false)?;
    let startup = session.trace.packets(session.room.world())?;
    let heavy_startup_bytes: usize = startup
        .iter()
        .filter(|packet| packet.base.is_some())
        .map(|packet| packet.bytes)
        .sum();
    if heavy_startup_bytes == 0 || heavy_startup_bytes > 250_000 {
        return Err(format!("faith bandwidth startup baseline bytes {heavy_startup_bytes}").into());
    }
    let query = |session: &mut Session, request_id: u64| -> Result<(QueryResponse, usize)> {
        let request = QueryRequest::FaithResources;
        let request_bytes = serde_json::to_vec(&request)?.len();
        let start = session.trace.wire_bytes();
        let response = query_rpc(session, request_id, &request)?;
        let bytes = (session.trace.wire_bytes().saturating_sub(start) as usize) + request_bytes;
        Ok((response, bytes))
    };
    let toggle = |session: &mut Session, focus_id: &str, active: bool| -> Result<()> {
        let date = session.room.simulation().clock().date();
        let humans = [own.as_str(), other.as_str()];
        let quote = session
            .room
            .world()
            .quote_fervor_focus(&own, focus_id, active, date, Some(&humans))
            .map_err(|error| format!("faith bandwidth quote {focus_id}: {error}"))?;
        if !quote.available {
            return Err(format!(
                "faith bandwidth toggle {focus_id}={active} unavailable: {:?}",
                quote.block
            )
            .into());
        }
        let expected = quote.expected.ok_or("faith bandwidth missing expected")?;
        session.fast.send_command(Command::SetFervorFocus {
            country: own.clone(),
            focus_id: focus_id.to_owned(),
            active,
            expected,
        })?;
        let out = wait(&mut session.room, &mut session.fast, |_, poll| {
            !poll.receipts.is_empty()
        })?;
        if let Some(receipt) = out.receipts.first() {
            if !matches!(receipt.result, CommandResult::Applied(_)) {
                let reason = match &receipt.result {
                    CommandResult::Rejected { code, detail } => format!("{code}: {detail}"),
                    _ => "unexpected receipt".into(),
                };
                return Err(format!(
                    "faith bandwidth toggle {focus_id}={active} rejected: {reason}"
                )
                .into());
            }
        } else {
            return Err("faith bandwidth toggle missing receipt".into());
        }
        session.sync()?;
        Ok(())
    };
    let (initial_view, first_query_bytes) = query(&mut session, 401)?;
    let QueryResponse::FaithResources(initial_view) = initial_view else {
        return Err("faith bandwidth initial query failed".into());
    };
    if initial_view.country != own
        || initial_view.read_only
        || !initial_view.can_submit
        || initial_view
            .resource
            .as_ref()
            .is_none_or(|resource| resource.active_foci.len() != 2)
    {
        return Err("faith bandwidth initial view mismatch".into());
    }
    let first = session.date();
    let mut queries = vec![first_query_bytes];
    let mut toggles_applied = 0usize;
    let mut hot = 0usize;
    for day in 1..=365 {
        match day {
            30 => {
                toggle(&mut session, "fervor_stability", false)?;
                toggles_applied += 1;
            }
            150 => {
                toggle(&mut session, "fervor_stability", true)?;
                toggles_applied += 1;
            }
            165 => {
                toggle(&mut session, "fervor_stability", false)?;
                toggles_applied += 1;
            }
            _ => {}
        }
        if day == 100 || day == 250 {
            let (response, bytes) = query(&mut session, 402 + day as u64)?;
            let QueryResponse::FaithResources(view) = response else {
                return Err(format!("faith bandwidth query at day {day} failed").into());
            };
            if view.country != own || !view.focuses.iter().any(|focus| focus.id == "fervor_trade") {
                return Err(format!("faith bandwidth query at day {day} mismatch").into());
            }
            queries.push(bytes);
        }
        session.day()?;
        session.sync()?;
        if day == 182 {
            session.fast.send_control(Control::Resync)?;
            wait(&mut session.room, &mut session.fast, |_, poll| {
                poll.baselines >= 1
            })?;
            session.sync()?;
        }
    }
    let (final_response, end_query_bytes) = query(&mut session, 404)?;
    if !matches!(final_response, QueryResponse::FaithResources(_)) {
        return Err("faith bandwidth final query failed".into());
    }
    queries.push(end_query_bytes);
    let total = session.trace.wire_bytes();
    let mut per_date: BTreeMap<GameDate, usize> = BTreeMap::new();
    let mut month_faith_dates: BTreeSet<GameDate> = BTreeSet::new();
    let mut baselines = startup
        .iter()
        .filter(|packet| packet.base.is_some())
        .count();
    let mut own_patch_packets = 0usize;
    let mut own_patch_bytes = 0usize;
    let mut event59_packets = 0usize;
    let mut event59_bytes = 0usize;
    let mut event59_events = 0usize;
    for packet in session.trace.packets(&opening.world)? {
        if packet.base.is_some() {
            baselines += 1;
            hot = packet.bytes;
            continue;
        }
        if packet.delta.date == first {
            continue;
        }
        *per_date.entry(packet.delta.date).or_default() += packet.bytes;
        let has_faith_patch = packet
            .delta
            .own
            .as_ref()
            .and_then(|own_patch| own_patch.faith_resources.as_ref())
            .is_some();
        if has_faith_patch {
            own_patch_packets += 1;
            own_patch_bytes += packet.bytes;
        }
        let faith_events: Vec<_> = packet
            .delta
            .events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::FervorFocusChanged { .. }))
            .collect();
        if !faith_events.is_empty() {
            event59_packets += 1;
            event59_bytes += packet.bytes;
            event59_events += faith_events.len();
            if faith_events.iter().any(|event| {
                !matches!(&event.kind, EventKind::FervorFocusChanged { country, .. } if country == &own)
            }) {
                return Err("faith bandwidth delta leaked foreign focus event".into());
            }
        }
        if packet.delta.date.day() == 1 && has_faith_patch {
            month_faith_dates.insert(packet.delta.date);
        }
    }
    let mut ordinary = vec![];
    let mut month = vec![];
    for (date, bytes) in per_date {
        if date.day() == 1 {
            month.push(bytes);
        } else {
            ordinary.push(bytes);
        }
    }
    let month_faith_packets = month_faith_dates.len();
    let avg = if ordinary.is_empty() {
        f64::INFINITY
    } else {
        ordinary.iter().sum::<usize>() as f64 / ordinary.len() as f64
    };
    let max = month
        .iter()
        .copied()
        .max()
        .ok_or("no faith bandwidth monthly packets")?;
    let mbps = total as f64 * 8.0 * 8.0 * 15.0 / 365.0 / 1e6;
    let query_max = queries.iter().copied().max().unwrap_or(usize::MAX);
    let pass = baselines == 2
        && ordinary.len() + month.len() == 365
        && avg <= 2500.0
        && max <= 15_000
        && hot <= 250_000
        && mbps < 1.5
        && queries.iter().all(|&bytes| bytes > 0 && bytes <= 65_536)
        && toggles_applied == 3
        && event59_packets >= 3
        && event59_events >= 3
        && month_faith_packets >= 10
        && private_payload_bytes > 0
        && pure_faith_month_delta_bytes > 0;
    Ok(json!({
        "pass": pass,
        "date": date.to_string(),
        "actual_dlc_layer_count": layer_count,
        "active_seats": [own, other],
        "active_focus_initial": ["fervor_trade", "fervor_stability"],
        "days": 365,
        "baselines": baselines,
        "ordinary_days": ordinary.len(),
        "ordinary_mean_bytes": avg,
        "month_packets": month.len(),
        "month_max_bytes": max,
        "hot_bytes": hot,
        "wire_bytes": total,
        "eight_clients_mbps": mbps,
        "queries": queries,
        "query_max_bytes": query_max,
        "heavy_startup_bytes": heavy_startup_bytes,
        "active_own_baseline_bytes": active_baseline_bytes,
        "cleared_own_baseline_bytes": cleared_baseline_bytes,
        "active_own_raw_baseline_bytes": active_raw_bytes,
        "cleared_own_raw_baseline_bytes": cleared_raw_bytes,
        "baseline_difference_bytes": private_payload_bytes,
        "private_payload_bytes": private_payload_bytes,
        "pure_faith_month_delta_bytes": pure_faith_month_delta_bytes,
        "month_packets_with_faith": month_faith_packets,
        "own_patch_packets": own_patch_packets,
        "own_patch_bytes": own_patch_bytes,
        "toggles_applied": toggles_applied,
        "event59_packets": event59_packets,
        "event59_bytes": event59_bytes,
        "event59_events": event59_events,
        "thresholds": {
            "ordinary_mean_max": 2500.0,
            "month_max": 15_000,
            "hot_max": 250_000,
            "eight_clients_mbps_max": 1.5,
            "query_max": 65_536
        }
    }))
}
