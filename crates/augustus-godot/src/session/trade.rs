// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{MerchantAssignment, ModifierKey, Money, TradeProjection};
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
    let version = session
        .ui_read_version
        .observe(core_revision(Some(world)), Some(date));
    let state = world.state();
    let version = (
        version.epoch,
        version.revision,
        state.player_visibility_revision(),
    );
    let mut cache = session.ui_trade.borrow_mut();
    if cache
        .as_ref()
        .is_none_or(|hit| hit.version != version || hit.country != tag)
    {
        *cache = Some(CachedTrade {
            version,
            country: tag.to_owned(),
            projection: state.trade_projection(),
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
    let Some(QueryResponse::TradeOverview(nodes)) = read.as_deref() else {
        return VarArray::new();
    };
    let tag = session.player_country.as_deref().unwrap_or_default();
    let mut rows = VarArray::new();
    for node in nodes {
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
        rows.push(&vdict! {
            "id" => summary.id.as_str(), "mission" => mission, "target" => target,
            "home" => node.home, "toward_collection" => node.toward_collection, "in_range" => node.in_range,
            "leader" => summary.leader.as_deref().unwrap_or_default(), "province" => i64::from(summary.fallback_province),
            "value" => display(summary.value).as_str(),
            "collection" => node.collection.to_string().as_str(),
            "transferred" => display(node.transferred).as_str(),
            "total_power" => display(summary.power).as_str(),
            "current_power" => display(own_power).as_str(), "actions" => &actions,
        }.to_variant());
    }
    rows
}

pub(super) fn panel(session: &AugustusSession) -> VarDictionary {
    let mut panel = vdict! { "rows" => &overview(session) };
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
    panel.set(
        "merchant_capacity",
        state.merchant_capacity(tag).unwrap_or_default() as i64,
    );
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
        let base = state
            .country_modifier_breakdown(tag, key)
            .map_or(Money::ZERO, |v| Money::new(v.permille_total, 1));
        let value = if key == ModifierKey::EmbargoEfficiency {
            base + mercantilism * state.economy_rules().embargo_mercantilism_efficiency
                / Money::from(100)
        } else {
            base
        };
        panel.set(field, value.to_string().as_str());
    }
    panel
}
