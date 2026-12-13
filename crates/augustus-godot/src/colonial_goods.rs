// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    info::{money, number, text},
    tooltip,
};
use augustus_core::{ColonistTask, ColonyError, GameDate, Money};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn append_chances(colony: &mut VarDictionary, world: &OpeningWorld, id: u32) {
    let mut chances = Array::<VarDictionary>::new();
    let goods = world.colonial_trade_good_chances(id);
    colony.set(
        "resource_tooltip",
        tooltip::colonial_resource(world, id, &goods).as_str(),
    );
    for (good, chance) in goods {
        let mut row = VarDictionary::new();
        row.set("id", good);
        row.set("name", world.display_name(good).as_str());
        row.set("chance", chance);
        chances.push(&row);
    }
    colony.set("trade_good_chances", &chances);

    let mut latent = Array::<GString>::new();
    if let Some(history) = world.colony_history(id) {
        for good in &history.latent_trade_goods {
            latent.push(&GString::from(world.display_name(good).as_str()));
        }
    }
    colony.set("latent_trade_goods", &latent);
}

fn assignment(task: ColonistTask) -> (&'static str, u32, Option<GameDate>) {
    match task {
        ColonistTask::Traveling {
            target, arrives_on, ..
        } => ("traveling", target, Some(arrives_on)),
        ColonistTask::Settling { target } => ("settling", target, None),
        ColonistTask::Returning {
            from, arrives_on, ..
        } => ("returning", from, Some(arrives_on)),
    }
}

pub(crate) fn country(opening: &OpeningWorld, tag: &str, maintenance: Money) -> VarDictionary {
    let world = opening.state();
    let tasks = world.colonies().tasks(tag);
    let capacity = world.colonist_capacity(tag);
    let free = capacity.saturating_sub(tasks.len() as u32);
    let range = world.effective_colonial_range(tag);
    let count = world
        .colonies()
        .active_colonies
        .values()
        .filter(|c| c.owner == tag)
        .count() as i64;
    let mut result = vdict! {"free"=>free,"capacity"=>capacity,"range"=>range,"active"=>count};
    money(&mut result, "maintenance", Some(maintenance));
    let mut rows = Array::<VarDictionary>::new();
    let mut tip = tooltip::colonist_summary(opening, free, capacity, range, count, maintenance);
    for &task in tasks {
        let (state, id, arrival) = assignment(task);
        let mut row = vdict! {"state"=>state,"province_id"=>id};
        text(
            &mut row,
            "arrives_on",
            arrival.map(|d| d.to_string()).as_deref(),
        );
        rows.push(&row);
        tip.push('\n');
        tip.push_str(&tooltip::colonist_task(opening, state, id, arrival));
    }
    result.set("tasks", &rows);
    result.set("tooltip", tip.as_str());
    result
}

pub(crate) fn province(
    out: &mut VarDictionary,
    opening: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) {
    let world = opening.state();
    number(
        out,
        "native_portrait_frame",
        opening.native_portrait_frame(id).map(u64::from),
    );
    number(
        out,
        "unknown_trade_good_frame",
        opening.trade_good_frame("unknown").map(u64::from),
    );
    let colony = world.colonies().active_colonies.get(&id);
    let owned = player.is_some_and(|tag| world.colonies().owned(tag, id));
    let population = colony.map_or(0, |c| c.population);
    let growth = world.colony_annual_growth(id).unwrap_or_default();
    let chance = world.placement_chance_bp(id).unwrap_or_default();
    out.set("owned_by_player", owned);
    out.set("population", population);
    out.set("annual_growth", growth);
    out.set("placement_chance_percent", chance as f64 / 100.);
    let task = player.and_then(|tag| {
        world
            .colonies()
            .tasks(tag)
            .iter()
            .copied()
            .find(|t| t.target() == Some(id))
    });
    let (state, _, arrival) = task.map(assignment).unwrap_or(("none", id, None));
    out.set("colonist_state", state);
    text(
        out,
        "colonist_arrives_on",
        arrival.map(|d| d.to_string()).as_deref(),
    );
    let quote = player
        .ok_or(ColonyError::Target)
        .and_then(|tag| world.quote_colonize(tag, id))
        .and_then(|q| {
            date.checked_add_days(q.travel_days)
                .map(|_| q)
                .ok_or(ColonyError::Date)
        });
    let (elapsed, days) = match task {
        Some(ColonistTask::Traveling {
            started_on,
            arrives_on,
            ..
        }) => (
            started_on.days_until(date),
            Some(started_on.days_until(arrives_on) as u32),
        ),
        _ => (0, quote.ok().map(|q| q.travel_days)),
    };
    number(out, "travel_days", days.map(u64::from));
    out.set("elapsed_days", elapsed);
    out.set("can_send", quote.is_ok());
    out.set("can_recall", task.is_some());
    out.set("can_abandon", owned);
    let status = tooltip::colonist_task(opening, state, id, arrival);
    out.set("colonist_text", status.as_str());
    let time = tooltip::colonist_duration(opening, days);
    out.set("time_text", time.as_str());
    let tip = if task.is_some() {
        tooltip::colonist_recall(opening, &status)
    } else {
        tooltip::colonist_send(opening, quote, &time)
    };
    out.set("send_tooltip", tip.as_str());
    out.set(
        "growth_tooltip",
        tooltip::colonial_growth(opening, id, growth).as_str(),
    );
    out.set(
        "chance_tooltip",
        tooltip::colonial_chance(opening, chance).as_str(),
    );
    out.set(
        "abandon_tooltip",
        tooltip::abandon_colony(opening, player.filter(|_| owned)).as_str(),
    );
}
