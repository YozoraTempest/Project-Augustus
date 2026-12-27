// SPDX-License-Identifier: GPL-3.0-only

//! 两个陆军入口都用本席位的同一份报价。命令确认时由核心重新报价。
use crate::session::AugustusSession;
use augustus_core::{GameDate, RecruitmentError, RecruitmentQuote, UnitKind, World};
use godot::{builtin::vdict, prelude::*};

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AugustusGuardView {}

fn date(text: GString) -> Option<GameDate> {
    serde_json::from_value(serde_json::Value::String(text.to_string())).ok()
}

fn province_offer(
    world: &World,
    tag: &str,
    id: u32,
    kind: UnitKind,
    date: GameDate,
) -> Result<RecruitmentQuote, RecruitmentError> {
    world.quote_guard_recruitment(tag, id, kind, date)
}

fn macro_offer(
    world: &World,
    tag: &str,
    id: u32,
    key: &str,
    date: GameDate,
) -> Result<RecruitmentQuote, RecruitmentError> {
    if let Some(kind) = key
        .strip_suffix(":regular")
        .and_then(crate::military::parse_unit_kind)
    {
        return world.quote_recruitment(tag, id, kind, date);
    }
    let kind = key
        .strip_suffix(":revolutionary_guard")
        .and_then(crate::military::parse_unit_kind)
        .ok_or(RecruitmentError::GuardUnavailable)?;
    province_offer(world, tag, id, kind, date)
}

fn remote_offer(
    row: &mut VarDictionary,
    data: &augustus_core::query::revolution::GuardDetails,
    id: u32,
    kind: UnitKind,
) {
    row.set("free", data.quota.free() as i64);
    row.set("cap", data.quota.cap as i64);
    if let Some((_, number, _)) = data
        .orders
        .iter()
        .rev()
        .find(|(p, _, k)| *p == id && *k == kind)
    {
        row.set("order_id", *number);
        row.set("state", 3_i64);
    }
}
fn guard_row(
    opening: &augustus_eu4::world::OpeningWorld,
    tag: &str,
    id: u32,
    kind: UnitKind,
    class: &str,
    day: GameDate,
    quote: Result<RecruitmentQuote, RecruitmentError>,
) -> VarDictionary {
    let world = opening.state();
    let quota = world.guard_quota(tag);
    let (price, men) = if class == "regular" {
        (
            world.recruitment_terms(id, kind).0,
            world.military_rules().manpower_cost(kind),
        )
    } else {
        world.guard_recruitment_terms(tag, id, kind)
    };
    let mut row = vdict! {
        "id" => i64::from(id),
        "kind_id" => kind.id(),
        "class" => class,
        "free" => quota.free() as i64,
        "cap" => quota.cap as i64,
        "can_queue" => quote.is_ok(),
        "can_recruit" => quote.is_ok(),
        "state" => if quote.is_ok() { 1_i64 } else { 4 },
        "cost" => price.normalize().to_string().as_str(),
        "days" => world.recruitment_terms(id,kind).1,
        "manpower_cost" => men as i64,
        "reason" => "",
    };
    match quote {
        Ok(q) => {
            let delta = world.projected_army_maintenance(tag, Some((q.kind, q.class)), None)
                - world.projected_army_maintenance(tag, None, None);
            row.set(
                "monthly",
                delta.round_dp(3).normalize().to_string().as_str(),
            );
            row.set("cost", q.cost.normalize().to_string().as_str());
            row.set("manpower_cost", q.manpower as i64);
            row.set("days", q.started_on.days_until(q.completes_on));
            row.set("ready", q.completes_on.to_string().as_str());
            row.set("completes_on", q.completes_on.to_string().as_str());
            row.set("unit", q.unit.as_str());
            row.set(
                "expected",
                serde_json::to_string(&q)
                    .expect("recruitment quote")
                    .as_str(),
            );
        }
        Err(e) => {
            let reason = if e == RecruitmentError::GuardFull {
                format!(
                    "{} · {}/{}",
                    opening
                        .loaded_text("REGCAT_revolutionary_guard")
                        .unwrap_or("REGCAT_revolutionary_guard"),
                    quota.free(),
                    quota.cap
                )
            } else {
                crate::military::recruitment_error_reason(opening, tag, id, &e)
            };
            row.set("reason", reason.as_str());
        }
    }
    if let Some(order) = world
        .recruitment_queue(id)
        .iter()
        .rev()
        .find(|o| o.country == tag && o.kind == kind && o.class.id() == class)
        && world
            .quote_cancel_recruitment(tag, id, order.id(), day)
            .is_ok()
    {
        row.set("order_id", order.id());
        row.set("state", 3_i64);
    }
    row
}

#[godot_api]
impl AugustusGuardView {
    #[func]
    fn companies(
        session: Gd<AugustusSession>,
        province: u32,
        when: GString,
    ) -> Array<VarDictionary> {
        let session = session.bind();
        let (Some((opening, Some(tag))), Some(day)) = (session.map_context(), date(when)) else {
            return Array::new();
        };
        let world = opening.state();
        let Some(country) = world.country(tag) else {
            return Array::new();
        };
        let province = if province == 0 {
            country.capital.unwrap_or_default()
        } else {
            province
        };
        let quotes = if session.remote_session() {
            session.remote_companies(province).unwrap_or_default()
        } else {
            world
                .script_catalog()
                .mercenaries
                .templates
                .keys()
                .filter_map(|id| world.quote_mercenary(tag, id, province, day).ok())
                .collect()
        };
        let mut offers = Array::new();
        for quote in quotes {
            let id = &quote.template_id;
            let template = &world.script_catalog().mercenaries.templates[id];
            let [infantry, cavalry, artillery] = quote.units;
            let location = format!("PROV{province}");
            let home = format!("PROV{}", template.home_province.unwrap_or(province));
            let enabled = country.finances.treasury() >= quote.cost;
            let expected = serde_json::to_string(&quote).expect("company quote");
            let reason = if enabled {
                ""
            } else {
                opening
                    .loaded_text("MACRO_NOT_ENOUGH_DUCATS")
                    .unwrap_or("¤")
            };
            let leader = if quote.leader {
                opening.loaded_text("GENERAL").unwrap_or("★")
            } else {
                "—"
            };
            let row = vdict! {
                "name"=>opening.loaded_text(id).unwrap_or(id.as_str()),
                "location"=>opening.loaded_text(&location).unwrap_or(location.as_str()),
                "home"=>opening.loaded_text(&home).unwrap_or(home.as_str()),
                "expected"=>expected.as_str(),"ready"=>quote.task.completes_on.to_string().as_str(),
                "enabled"=>enabled,"reason"=>reason,"leader"=>leader,
                "cost"=>quote.cost.normalize().to_string().as_str(),
                "monthly"=>quote.monthly.round_dp(3).normalize().to_string().as_str(),
                "manpower"=>if session.remote_session(){quote.capacity as i64}else{world.company_reserve(&quote) as i64},
                "infantry"=>infantry,"cavalry"=>cavalry,"artillery"=>artillery
            };
            offers.push(&row);
        }
        offers
    }

    #[func]
    fn recruitment(session: Gd<AugustusSession>, province: u32, when: GString) -> VarDictionary {
        let session = session.bind();
        let (Some((opening, Some(tag))), Some(day)) = (session.map_context(), date(when)) else {
            return VarDictionary::new();
        };
        let world = opening.state();
        if world.province(province).and_then(|p| p.owner.as_deref()) != Some(tag) {
            return VarDictionary::new();
        }
        if session.remote_session() {
            let Some(data) = session.remote_guard(Some(province), None, None) else {
                return VarDictionary::new();
            };
            let rows = data
                .kinds
                .iter()
                .map(|&kind| {
                    let quote = data
                        .offers
                        .iter()
                        .find(|q| q.kind == kind)
                        .cloned()
                        .ok_or(RecruitmentError::GuardUnavailable);
                    let mut row = guard_row(
                        opening,
                        tag,
                        province,
                        kind,
                        "revolutionary_guard",
                        day,
                        quote,
                    );
                    remote_offer(&mut row, &data, province, kind);
                    row
                })
                .collect::<Array<VarDictionary>>();
            let orders = data
                .orders
                .iter()
                .map(|(_, id, _)| i64::from(*id))
                .collect::<PackedInt64Array>();
            return vdict! {"offers"=>&rows,"orders"=>&orders};
        }
        let rows = world
            .guard_kinds(tag)
            .iter()
            .map(|&kind| {
                guard_row(
                    opening,
                    tag,
                    province,
                    kind,
                    "revolutionary_guard",
                    day,
                    province_offer(world, tag, province, kind, day),
                )
            })
            .collect::<Array<VarDictionary>>();
        let orders = world
            .recruitment_queue(province)
            .iter()
            .filter(|o| o.country == tag && o.class.id() == "revolutionary_guard")
            .map(|o| i64::from(o.id()))
            .collect::<PackedInt64Array>();
        vdict! {"offers"=>&rows,"orders"=>&orders}
    }

    #[func]
    fn catalog(session: Gd<AugustusSession>) -> Array<VarDictionary> {
        let session = session.bind();
        let Some((opening, Some(tag))) = session.map_context() else {
            return Array::new();
        };
        let world = opening.state();
        let remote = if session.remote_session() {
            let Some(data) = session.remote_guard(None, None, None) else {
                return Array::new();
            };
            Some(data)
        } else {
            None
        };
        let quota = remote
            .as_ref()
            .map_or_else(|| world.guard_quota(tag), |d| d.quota);
        remote
            .as_ref()
            .map_or_else(|| world.guard_kinds(tag), |d| d.kinds.as_slice())
            .iter()
            .map(|&kind| {
                let queued = world
                    .recruitments()
                    .values()
                    .flatten()
                    .filter(|o| {
                        o.country == tag && o.kind == kind && o.class.id() == "revolutionary_guard"
                    })
                    .count();
                let queued = remote.as_ref().map_or(queued, |d| {
                    d.orders.iter().filter(|(_, _, k)| *k == kind).count()
                });
                let (price, men) = world.guard_recruitment_terms(tag, 0, kind);
                vdict! {
                    "id" => format!("{}:revolutionary_guard", kind.id()).as_str(),
                    "kind" => kind.id(),
                    "class" => "revolutionary_guard",
                    "cost" => price.normalize().to_string().as_str(),
                    "manpower" => men as i64,
                    "free" => quota.free() as i64,
                    "cap" => quota.cap as i64,
                    "in_production" => queued as i64,
                }
            })
            .collect()
    }

    #[func]
    fn provinces(session: Gd<AugustusSession>, subject: GString, when: GString) -> VarDictionary {
        let session = session.bind();
        let empty = || vdict! {"map_states"=>&PackedInt64Array::new(),"rows"=>&Array::<VarDictionary>::new()};
        let (Some((opening, Some(tag))), Some(day)) = (session.map_context(), date(when)) else {
            return empty();
        };
        let world = opening.state();
        let key = subject.to_string();
        let Some((kind, class)) = key.split_once(':') else {
            return empty();
        };
        let Some(kind) = crate::military::parse_unit_kind(kind) else {
            return empty();
        };
        let remote = if class == "revolutionary_guard" && session.remote_session() {
            let Some(data) = session.remote_guard(None, None, Some(kind)) else {
                return empty();
            };
            Some(data)
        } else {
            None
        };
        if remote.is_none()
            && class != "regular"
            && (class != "revolutionary_guard" || !world.guard_kinds(tag).contains(&kind))
        {
            return empty();
        }
        let mut states = PackedInt64Array::new();
        let mut rows = Array::<VarDictionary>::new();
        for id in world.owned_land_provinces(tag) {
            let mut row = guard_row(
                opening,
                tag,
                id,
                kind,
                class,
                day,
                remote.as_ref().map_or_else(
                    || macro_offer(world, tag, id, &key, day),
                    |d| {
                        d.offers
                            .iter()
                            .find(|q| q.province == id)
                            .cloned()
                            .ok_or(RecruitmentError::GuardUnavailable)
                    },
                ),
            );
            if let Some(data) = &remote {
                remote_offer(&mut row, data, id, kind);
            }
            row.set("name", opening.province_name(id).as_str());
            states.push(i64::from(id));
            states.push(row.at("state").to::<i64>());
            rows.push(&row);
        }
        vdict! {"map_states"=>&states,"rows"=>&rows}
    }

    #[func]
    fn army(session: Gd<AugustusSession>, id: u32, when: GString) -> VarDictionary {
        let session = session.bind();
        let (Some((opening, Some(tag))), Some(day)) = (session.map_context(), date(when)) else {
            return VarDictionary::new();
        };
        let world = opening.state();
        let Some(army) = world.army_rows().get(&id).filter(|a| a.country == tag) else {
            return VarDictionary::new();
        };
        if session.remote_session() {
            let Some(data) = session.remote_guard(None, Some(id), None) else {
                return VarDictionary::new();
            };
            let Some(state) = data.training else {
                return VarDictionary::new();
            };
            let units = data
                .units
                .iter()
                .map(|(class, value)| vdict! {"class"=>class.id(),"drill_milli"=>*value})
                .collect::<Array<VarDictionary>>();
            let average = data
                .units
                .iter()
                .map(|(_, value)| i64::from(*value))
                .sum::<i64>()
                .checked_div(data.units.len() as i64)
                .unwrap_or_default();
            let reserve = world
                .projected_company_reserve(id)
                .map(|n| n.to_string())
                .unwrap_or_default();
            return vdict! {"reserve"=>reserve.as_str(),"drilling"=>state.drilling(),"can_toggle"=>data.can_toggle,"average"=>average,"expected"=>serde_json::to_string(&state).expect("drill").as_str(),"units"=>&units};
        }
        let state = world.army_drill(id);
        let expected = world.quote_army_drill(tag, id, !state.drilling(), day);
        let units = army
            .regiments
            .iter()
            .map(|r| vdict! {"class"=>r.class.id(),"drill_milli"=>r.drill_milli()})
            .collect::<Array<VarDictionary>>();
        let average = army
            .regiments
            .iter()
            .map(|r| i64::from(r.drill_milli()))
            .sum::<i64>()
            .checked_div(army.regiments.len() as i64)
            .unwrap_or_default();
        let reserve = world
            .mercenary_pool(id)
            .map(|p| format!("{}/{}", p.men(), p.capacity))
            .or_else(|| world.projected_company_reserve(id).map(|v| v.to_string()))
            .unwrap_or_default();
        vdict! {"reserve"=>reserve.as_str(),"low_reserve"=>world.mercenary_low_manpower(id),"drilling"=>state.drilling(),"can_toggle"=>expected.is_some(),"average"=>average,
        "expected"=>serde_json::to_string(&expected).expect("drill expectation").as_str(),"units"=>&units}
    }
}

#[cfg(test)]
mod f42_views {
    use super::*;
    #[test]
    fn both_land_entries_requote_the_last_guard_slot() {
        let mut opening = augustus_eu4::world::OpeningWorld::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ))
        .unwrap();
        let day = opening.start_date();
        let world = opening.state_mut();
        let tag = "FRA";
        let kind = UnitKind::Infantry;
        world.take_loan(tag, day).unwrap();
        let rules = world.guard_rules_mut();
        rules.emperor = true;
        rules.max_ratio = augustus_core::Money::ONE;
        rules.allowed = vec![kind];
        rules.initial_strength = 1000;
        rules.recruitment = augustus_core::Money::TWO;
        let mut country = world.guard_country(tag);
        country.eligible = true;
        let limit = world.country_land_force_limit(tag).unwrap();
        country.fraction = augustus_core::Money::new(15, 1) / augustus_core::Money::from(limit);
        world.reconcile_guard_country(tag, country, day);
        let key = "infantry:revolutionary_guard";
        let id = world.owned_land_provinces(tag).next().unwrap();
        let offer = province_offer(world, tag, id, kind, day).unwrap();
        assert_eq!(macro_offer(world, tag, id, key, day).unwrap(), offer);
        assert_ne!(
            offer.cost,
            world.quote_recruitment(tag, id, kind, day).unwrap().cost
        );
        world.start_quoted_regiment(tag, &offer, day).unwrap();
        assert_eq!(
            macro_offer(world, tag, id, key, day),
            Err(RecruitmentError::GuardFull)
        );
        assert_eq!(
            province_offer(world, tag, id, kind, day),
            Err(RecruitmentError::GuardFull)
        );
        assert_eq!(
            macro_offer(world, tag, id, "infantry:regular", day).unwrap(),
            world.quote_recruitment(tag, id, kind, day).unwrap()
        );
        assert!(macro_offer(world, tag, id, "infantry:merc", day).is_err());
    }
}
