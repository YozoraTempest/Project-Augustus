// SPDX-License-Identifier: GPL-3.0-only
use super::ui_reader::version;
use super::*;
use augustus_core::{MerchantAssignment, MerchantRoute, ModifierKey, Money, TradeProjection};
use std::cell::RefMut;

/// 当前本地席位的完整贸易投影与按需生成的面板总览。
pub(super) struct CachedTrade {
    version: (u64, u64, u64),
    country: String,
    projection: TradeProjection,
    overview: Option<Arc<QueryResponse>>,
}

fn local_cache<'a>(
    session: &'a AugustusSession,
    world: &OpeningWorld,
    tag: &str,
    date: GameDate,
) -> RefMut<'a, CachedTrade> {
    let version = version(session, world, date);
    let mut cache = session.ui_trade.borrow_mut();
    if cache
        .as_ref()
        .is_none_or(|hit| hit.version != version || hit.country != tag)
    {
        *cache = Some(CachedTrade {
            version,
            country: tag.to_owned(),
            projection: world.state().trade_projection(),
            overview: None,
        });
    }
    RefMut::map(cache, |entry| entry.as_mut().unwrap())
}

/// 为本地地图借用当前日期及席位的贸易投影；地图仍按节点锚点筛选可见行。
pub(super) fn local_projection<'a>(
    session: &'a AugustusSession,
    world: &OpeningWorld,
    tag: &str,
    date: GameDate,
) -> RefMut<'a, TradeProjection> {
    RefMut::map(local_cache(session, world, tag, date), |cache| {
        &mut cache.projection
    })
}

/// 日结时整批发布同一快照，避免把新商人和旧流量拼在一起。与贸易面板共用投影。
pub(super) fn read_map(handle: &Gd<AugustusSession>) -> Variant {
    let session = handle.bind();
    let (Some(world), Some(tag)) = (&session.world, session.player_country.as_deref()) else {
        return VarDictionary::new().to_variant();
    };
    let key = version(&session, world, session.world_date(world));
    if session.room.is_some()
        || session
            .ui_trade
            .borrow()
            .as_ref()
            .is_some_and(|hit| hit.version == key && hit.country == tag)
    {
        return session.get_map_icons(true).to_variant();
    }
    let poll = ui_reader::local(
        handle,
        |state, _, date| (state.clone(), date, state.trade_projection()),
        move |session, world, player, current, (state, date, projection)| {
            let rows = session.trade_map_icons(world, &state, player, date, &projection);
            if current {
                *session.ui_trade.borrow_mut() = Some(CachedTrade {
                    version: key,
                    country: player.to_owned(),
                    projection,
                    overview: None,
                });
            }
            rows
        },
    );
    poll.map_or_else(
        || session.get_map_icons(true).to_variant(),
        |read| read.to_variant(),
    )
}

type ShipFlags = BTreeMap<String, BTreeMap<String, String>>;

fn visible_sources(session: &AugustusSession, sources: &PackedStringArray) -> Vec<String> {
    let (Some(world), Some(_)) = (&session.world, &session.player_country) else {
        return Vec::new();
    };
    sources
        .as_slice()
        .iter()
        .map(ToString::to_string)
        .filter(|id| session.visible_trade_site(world, id).is_some())
        .collect()
}

/// 每条转运支路取力量最高的商人。空键为没有商人的支路保留节点第一名。
fn rank_flags(state: &augustus_core::World, sources: &[String]) -> ShipFlags {
    let nodes = sources.iter().map(String::as_str).collect();
    let mut flags = ShipFlags::new();
    for (id, tags) in state.trade_power_rankings(&nodes) {
        let Some(&first) = tags.first() else { continue };
        let mut branch = BTreeMap::from([(String::new(), first.to_owned())]);
        for tag in tags {
            if let Some(MerchantAssignment::Steer { target }) = state
                .country(tag)
                .and_then(|country| country.merchants.get(id))
            {
                branch
                    .entry(target.clone())
                    .or_insert_with(|| tag.to_owned());
            }
        }
        flags.insert(id.to_owned(), branch);
    }
    flags
}

fn flag_rows(flags: ShipFlags) -> VarDictionary {
    let mut rows = VarDictionary::new();
    for (id, tags) in flags {
        let mut branch = VarDictionary::new();
        for (target, tag) in tags {
            branch.set(target.as_str(), tag.as_str());
        }
        rows.set(id.as_str(), &branch);
    }
    rows
}

pub(super) fn ship_flags(session: &AugustusSession, sources: &PackedStringArray) -> VarDictionary {
    let names = visible_sources(session, sources);
    session
        .world
        .as_ref()
        .map_or_else(VarDictionary::new, |world| {
            flag_rows(rank_flags(world.state(), &names))
        })
}

pub(super) fn read_ship_flags(
    handle: &Gd<AugustusSession>,
    sources: &PackedStringArray,
) -> Variant {
    let session = handle.bind();
    let names = visible_sources(&session, sources);
    if names.is_empty() {
        return vdict! { "nodes" => &VarDictionary::new() }.to_variant();
    }
    let poll = ui_reader::local(
        handle,
        move |state, _, _| rank_flags(state, &names),
        |_, _, _, _, flags| vdict! { "nodes" => &flag_rows(flags) },
    );
    poll.map_or_else(
        || vdict! { "nodes" => &ship_flags(&session, sources) }.to_variant(),
        |read| read.to_variant(),
    )
}

/// 返回当前席位的贸易总览；本地按版本复用投影，联机沿用权威响应缓存。
pub(super) fn read_overview(session: &AugustusSession) -> Option<Arc<QueryResponse>> {
    if session.room.is_some() {
        return query_cache::read(session, QueryRequest::TradeOverview);
    }
    let world = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let date = session.world_date(world);
    let mut cache = local_cache(session, world, tag, date);
    let CachedTrade {
        projection,
        overview,
        ..
    } = &mut *cache;
    Some(Arc::clone(overview.get_or_insert_with(|| {
        Arc::new(QueryResponse::TradeOverview(
            world.state().local_trade_overview(tag, date, projection),
        ))
    })))
}

pub(super) fn overview(session: &AugustusSession) -> VarArray {
    let read = read_overview(session);
    let tag = session.player_country.as_deref().unwrap_or_default();
    rows(read.as_deref(), tag, &TravelTimes::new())
}

type TravelTimes = BTreeMap<String, BTreeMap<String, u32>>;

/// 只给可下令的节点报价。空出发地表示首都，在任节点的空键表示召回。
fn travel_times(state: &augustus_core::World, tag: &str, read: &QueryResponse) -> TravelTimes {
    let mut times = TravelTimes::new();
    let (QueryResponse::TradeOverview(nodes), Some(country)) = (read, state.country(tag)) else {
        return times;
    };
    let free = country.busy_merchants() < state.merchant_capacity(tag).unwrap_or_default();
    for node in nodes {
        let id = &node.summary.id;
        if node.can_recall {
            let days = state.merchant_travel_days(tag, Some(id), None);
            times
                .entry(id.clone())
                .or_default()
                .insert(String::new(), days);
        } else if !node.assignments.is_empty() {
            let quotes = times.entry(id.clone()).or_default();
            if free {
                quotes.insert(
                    String::new(),
                    state.merchant_travel_days(tag, None, Some(id)),
                );
            }
            for from in country.merchants.keys() {
                quotes.insert(
                    from.clone(),
                    state.merchant_travel_days(tag, Some(from), Some(id)),
                );
            }
        }
    }
    times
}

fn rows(read: Option<&QueryResponse>, tag: &str, times: &TravelTimes) -> VarArray {
    let Some(QueryResponse::TradeOverview(nodes)) = read else {
        return VarArray::new();
    };
    let mut rows = VarArray::new();
    for (index, node) in nodes.iter().enumerate() {
        let mut actions = VarArray::new();
        for assignment in &node.assignments {
            match assignment {
                MerchantAssignment::Collect => actions.push("collect"),
                MerchantAssignment::Steer { target } => {
                    actions.push(&GString::from(&format!("steer:{target}")));
                }
            }
        }
        if node.can_recall {
            actions.push("recall");
        }
        let (mission, target) = match &node.mission {
            Some(MerchantAssignment::Collect) => ("collect", ""),
            Some(MerchantAssignment::Steer { target }) => ("steer", target.as_str()),
            None => ("", ""),
        };
        let summary = &node.summary;
        let display = |v: Money| {
            if summary.complete {
                v.to_string()
            } else {
                "—".into()
            }
        };
        let own_power = node.countries.get(tag).map_or(Money::ZERO, |s| s.power);
        let transferred = if matches!(&node.mission, Some(MerchantAssignment::Steer { .. })) {
            node.transferred.to_string()
        } else {
            display(node.transferred)
        };
        let mut row = vdict! {
            "id" => summary.id.as_str(), "mission" => mission, "target" => target,
            "declaration_order" => index as i64,
            "home" => node.home, "toward_collection" => node.toward_collection, "in_range" => node.in_range,
            "leader" => summary.leader.as_deref().unwrap_or_default(), "province" => i64::from(summary.fallback_province),
            "value" => display(summary.value).as_str(),
            "collection" => node.collection.to_string().as_str(),
            "privateer_income" => node.privateer_income.to_string().as_str(),
            "privateer_power" => node.privateer_power.to_string().as_str(),
            "transferred" => transferred.as_str(),
            "propagating" => display(node.propagating).as_str(),
            "total_power" => display(summary.power).as_str(),
            "current_power" => display(own_power).as_str(), "actions" => &actions,
        };
        if let Some(quotes) = times.get(&summary.id) {
            let mut days = VarDictionary::new();
            for (source, &duration) in quotes {
                days.set(source.as_str(), i64::from(duration));
            }
            row.set("travel_days", &days);
        }
        rows.push(&row.to_variant());
    }
    rows
}

pub(super) fn panel(session: &AugustusSession) -> VarDictionary {
    let mut panel = header(session);
    let read = read_overview(session);
    let tag = session.player_country.as_deref().unwrap_or_default();
    let times = session
        .world
        .as_ref()
        .zip(read.as_deref())
        .map(|(world, read)| travel_times(world.state(), tag, read))
        .unwrap_or_default();
    panel.set("rows", &rows(read.as_deref(), tag, &times));
    panel
}

/// 按本次开窗时的世界计算整张表。只有同版结果可写回地图共用的缓存。
pub(super) fn read_panel(handle: &Gd<AugustusSession>) -> Variant {
    let session = handle.bind();
    let (Some(world), Some(tag)) = (&session.world, session.player_country.as_deref()) else {
        return panel(&session).to_variant();
    };
    let date = session.world_date(world);
    let key = version(&session, world, date);
    if session.room.is_some()
        || session
            .ui_trade
            .borrow()
            .as_ref()
            .is_some_and(|hit| hit.version == key && hit.country == tag)
    {
        return panel(&session).to_variant();
    }
    let mut snapshot = header(&session);
    let poll = ui_reader::local(
        handle,
        |state, country, date| {
            let projection = state.trade_projection();
            let overview = QueryResponse::TradeOverview(state.local_trade_overview(
                country,
                date,
                &projection,
            ));
            let times = travel_times(state, country, &overview);
            (projection, overview, times)
        },
        move |session, _, country, current, (projection, overview, times)| {
            snapshot.set("rows", &rows(Some(&overview), country, &times));
            if current {
                *session.ui_trade.borrow_mut() = Some(CachedTrade {
                    version: key,
                    country: country.to_owned(),
                    projection,
                    overview: Some(Arc::new(overview)),
                });
            }
            snapshot.clone()
        },
    );
    poll.map_or_else(|| panel(&session).to_variant(), |read| read.to_variant())
}

fn header(session: &AugustusSession) -> VarDictionary {
    let mut panel = VarDictionary::new();
    let (Some(world), Some(tag)) = (&session.world, session.player_country.as_deref()) else {
        return panel;
    };
    let state = world.state();
    if let Some(budget) = session.budget(world, tag, session.world_date(world)) {
        crate::info::money(&mut panel, "monthly_trade", Some(budget.trade));
        crate::info::money(&mut panel, "income", Some(budget.total_income()));
    }
    let Some(country) = state.country(tag) else {
        return panel;
    };
    let capacity = state.merchant_capacity(tag).unwrap_or_default();
    panel.set("merchant_capacity", capacity as i64);
    panel.set(
        "free_merchants",
        capacity.saturating_sub(country.busy_merchants()) as i64,
    );
    let date = session.world_date(world);
    let mut journeys = VarArray::new();
    for journey in &country.merchant_journeys {
        let (from, node, mission, target) = match &journey.route {
            MerchantRoute::Posting {
                from,
                node,
                assignment,
            } => {
                let (mission, target) = match assignment {
                    MerchantAssignment::Collect => ("collect", ""),
                    MerchantAssignment::Steer { target } => ("steer", target.as_str()),
                };
                (
                    from.as_deref().unwrap_or_default(),
                    node.as_str(),
                    mission,
                    target,
                )
            }
            MerchantRoute::Returning { from } => (from.as_str(), "", "", ""),
        };
        let due = journey.travel.completes_on;
        journeys.push(&vdict! {
            "from" => from, "node" => node, "mission" => mission, "target" => target,
            "days" => i64::from(date.days_until(due).max(0)), "arrives_on" => due.to_string().as_str(),
        }.to_variant());
    }
    panel.set("merchant_journeys", &journeys);
    let merchant_nodes = country
        .merchants
        .keys()
        .map(|node| GString::from(node.as_str()))
        .collect::<Array<GString>>();
    panel.set("merchant_nodes", &merchant_nodes);
    let mercantilism = Money::new(i64::from(country.mercantilism_milli), 3);
    panel.set("mercantilism", mercantilism.to_string().as_str());
    panel.set("trade_range", i64::from(state.merchant_range(tag)));
    panel.set(
        "inland_merchant",
        state.economy_rules().caravan_power_max.to_string().as_str(),
    );
    for (field, key) in [
        ("trade_efficiency", ModifierKey::TradeEfficiency),
        ("trade_steering", ModifierKey::TradeSteering),
        ("global_trade_power", ModifierKey::GlobalTradePower),
        ("global_tradegoods", ModifierKey::GoodsProducedModifier),
        ("privateer", ModifierKey::PrivateerEfficiency),
        ("embargo_efficiency", ModifierKey::EmbargoEfficiency),
    ] {
        let value = state
            .country_modifier_breakdown(tag, key)
            .map_or(Money::ZERO, |v| Money::new(v.permille_total, 1));
        panel.set(field, value.to_string().as_str());
    }
    panel
}
