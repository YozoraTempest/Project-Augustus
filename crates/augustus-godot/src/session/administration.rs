// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::debug::protocol::command_args;
use augustus_core::query::{QueryRequest as Q, QueryResponse as R};

#[derive(Default)]
pub(super) struct Cache {
    version: (u64, u64, u64),
    tag: String,
    entries: Vec<(Q, Arc<R>)>,
}
fn read(session: &AugustusSession, request: Q) -> Option<Arc<R>> {
    if session.room.is_some() {
        return query_cache::read(session, request);
    }
    let tag = session.player_country.as_ref()?;
    let world = session.world.as_ref()?;
    let current = session
        .ui_read_version
        .observe(core_revision(Some(world)), Some(session.world_date(world)));
    let version = (
        current.epoch,
        current.revision,
        world.state().player_visibility_revision(),
    );
    let mut cache = session.ui_administration.borrow_mut();
    if cache.version != version || cache.tag != *tag {
        cache.version = version;
        cache.tag.clone_from(tag);
        cache.entries.clear();
    }
    if let Some((_, response)) = cache.entries.iter().find(|(q, _)| q == &request) {
        return Some(response.clone());
    }
    let response = query_cache::read(session, request.clone())?;
    if cache.entries.len() >= 64 {
        cache.entries.remove(0);
    }
    cache.entries.push((request, response.clone()));
    Some(response)
}

fn ordered(session: &AugustusSession, mut data: Value) -> VarDictionary {
    for action in data["actions"].as_array_mut().unwrap() {
        if action["available"] == true {
            action["order"] =
                query_cache::stamped(session, &action["expected"], json!({})).unwrap_or_default();
        }
    }
    json_dict(&data)
}
pub(super) fn overview(session: &AugustusSession, province: i64, area: String) -> VarDictionary {
    let national = province == 0 && area.is_empty();
    let request = Q::Administration {
        province: u32::try_from(province).ok().filter(|&id| id != 0),
        area: (!area.is_empty()).then_some(area),
    };
    match read(session, request).as_deref() {
        Some(R::Administration(view)) => {
            let mut data = json!(view);
            if national
                && let Some(opening) = session.world.as_ref()
                && let Some(text) =
                    tooltip::capacity_tooltip(view, &|key| tooltip::english(opening, key))
            {
                data["capacity_tooltip"] = Value::String(text);
            }
            ordered(session, data)
        }
        _ => VarDictionary::new(),
    }
}
pub(super) fn company(session: &AugustusSession, province: i64) -> VarDictionary {
    let Ok(province) = u32::try_from(province) else {
        return VarDictionary::new();
    };
    match read(session, Q::CompanyProvince { province }).as_deref() {
        Some(R::CompanyProvince(view)) => ordered(session, json!(view)),
        _ => VarDictionary::new(),
    }
}
pub(super) fn regions(session: &AugustusSession, offset: i64) -> VarDictionary {
    let Ok(offset) = u32::try_from(offset) else {
        return VarDictionary::new();
    };
    match read(
        session,
        Q::CompanyRegionPage {
            region: None,
            offset,
        },
    )
    .as_deref()
    {
        Some(R::CompanyRegionPage(page)) => json_dict(&json!(page)),
        _ => VarDictionary::new(),
    }
}
pub(super) fn command(
    session: &AugustusSession,
    kind: &str,
    args: &VarDictionary,
    country: &str,
) -> Option<Command> {
    if args.len() != 3
        || args.get("epoch")? != session.get_ui_read_version().get("epoch")?
        || args.get("frame")?.try_to::<i64>().ok()? != session.get_world_revision()
    {
        return None;
    }
    let expected: Value =
        serde_json::from_str(&args.get("expected")?.try_to::<GString>().ok()?.to_string()).ok()?;
    command_args::decode(kind, json!({"expected":expected}).as_object()?, country).ok()
}

pub(super) fn commerce(session: &AugustusSession, request: &str) -> VarDictionary {
    let Ok(q) = serde_json::from_str(request) else {
        return VarDictionary::new();
    };
    match read(session, Q::Commerce(q)).as_deref() {
        Some(R::Commerce(view)) => ordered(session, json!(view)),
        _ => VarDictionary::new(),
    }
}
pub(super) fn technology(session: &AugustusSession) -> Option<Value> {
    let reply = read(
        session,
        Q::Commerce(augustus_core::query::CommerceQuery::TechnologyQuote),
    )?;
    match reply.as_ref() {
        R::Commerce(view) => Some(view.summary.clone()),
        _ => None,
    }
}
