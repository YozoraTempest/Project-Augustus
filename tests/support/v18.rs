// SPDX-License-Identifier: GPL-3.0-only

pub fn remove_v24_fields(save: &mut serde_json::Value) {
    let game = save["game"].as_object_mut().unwrap();
    game.remove("lineage");
    game.remove("court");
    game.remove("church");
    for field in ["diplomacy", "diplomacy_rules"] {
        if let Some(o) = game
            .get_mut(field)
            .and_then(serde_json::Value::as_object_mut)
        {
            o.remove("succession");
        }
    }
}

/// Construct an authentic pre-administration document before injecting legacy faults.
pub fn remove_release_fields(save: &mut serde_json::Value) {
    remove_v24_fields(save);
    save.as_object_mut().unwrap().remove("rules_selection");
    let game = save["game"].as_object_mut().unwrap();
    if let Some(generals) = game
        .get_mut("military")
        .and_then(|m| m.get_mut("generals"))
        .and_then(serde_json::Value::as_object_mut)
    {
        generals.retain(|_, leader| leader["is_admiral"] != true);
        for general in generals
            .values_mut()
            .filter_map(serde_json::Value::as_object_mut)
        {
            if let Some(history) = general
                .get_mut("history")
                .and_then(serde_json::Value::as_object_mut)
            {
                history.remove("personality");
            }
            for field in ["commissioned", "personality", "earned_traits", "is_admiral"] {
                general.remove(field);
            }
        }
    }
    if let Some(fleets) = game
        .get_mut("naval")
        .and_then(|n| n.get_mut("fleets"))
        .and_then(serde_json::Value::as_object_mut)
    {
        for fleet in fleets
            .values_mut()
            .filter_map(serde_json::Value::as_object_mut)
        {
            fleet.remove("admiral");
            fleet.remove("explorer");
        }
    }
    for key in [
        "administration",
        "trade_companies",
        "traditions",
        "company_investments",
        "trading_policies",
        "trade_propagation",
        "espionage",
        "defender_of_faith",
        "identity",
        "rivalry",
        "trade_centers",
        "great_powers",
        "revolution",
        "revolutionary_guard",
    ] {
        game.remove(key);
    }
    for country in game["countries"].as_array_mut().unwrap() {
        let finances = country["finances"].as_object_mut().unwrap();
        finances.remove("state_maintenance_remainder");
        if let Some(bill) = finances
            .get_mut("last_settlement")
            .and_then(serde_json::Value::as_object_mut)
        {
            bill.remove("state_maintenance");
        }
    }
}
