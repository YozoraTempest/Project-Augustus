// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{UnitKind, revolution::guard::RegimentClass};
use augustus_eu4::world::static_modifiers::{UnitEffectSource as Source, supports_unit_effect};
use std::collections::BTreeMap;

pub(super) fn observe(
    w: &World,
    b: &Block,
    f: &Field,
    date: Option<GameDate>,
    selected: bool,
    cache: &mut BTreeMap<String, Value>,
    t: &mut Value,
) {
    let id = b.name.as_str();
    let key = f.raw_key.as_str();
    let Some(source) = Source::identify(id) else {
        return;
    };
    if !supports_unit_effect(id, key) {
        return;
    }
    let g = w.guard_rules();
    let (provider, scope, endpoint, enabled) = match source {
        Source::Land(class) => (
            "guard_rules.unit_effects.regiments",
            "Regiment",
            "regiment_effects",
            g.special_construction.contains_key(class.id()),
        ),
        Source::Ship(class) => (
            "guard_rules.unit_effects.ships",
            "Ship",
            "ship_effects",
            g.special_construction.contains_key(class.id()),
        ),
        Source::Development => (
            "guard_rules.unit_effects",
            "Province",
            "special_regiment_quota",
            true,
        ),
        _ => (
            "guard_rules.unit_effects",
            "Province",
            "special_province",
            true,
        ),
    };
    let actual = source.effect_value(&g.unit_effects, key);
    let expected = f
        .raw
        .as_deref()
        .and_then(|v| source.declared_effect(key, v));
    let reader = Reader {
        order: Order::LayerBlockLast,
        provider,
        scope,
        unit: "ModifierValue",
        actual: json!(actual),
        matches: expected.map(|v| Some(v) == actual),
        endpoint: Some(endpoint),
        blocked: None,
    }
    .gate(!enabled, "当前规则没有本类征募或造舰合同");
    *t = json!({"eligibility":"未检查","observation":"未检查","requires":"另查国家许可、地点、空余配额和支付能力"});
    let active = apply(t, reader, selected, f.assignment);
    if t["assembly"] == "一致" {
        match (id, key) {
            ("janissary_regiment", "assault_fort_ability") => {
                t["target"] = json!("quote_assault");
                t["requires"] = json!("破口强攻时实际参战步兵，骑炮不贡献");
            }
            ("marine_regiment", "regiment_disembark_speed") => {
                t["target"] = json!("landing_days");
                t["requires"] = json!("海上登陆按存活团工期，混编取最慢，进港卸载不适用");
            }
            _ => {}
        }
    }
    if !active {
        return;
    }
    if !matches!(source, Source::Land(_) | Source::Ship(_)) {
        t["reason"] = json!("仅核对地方许可或发展度基数，不证明有单位");
        return;
    }
    let report = cache
        .entry(id.into())
        .or_insert_with(|| inspect(w, source, date));
    t["unit"] = json!("ModifierValue");
    t["unit_state"] = report.clone();
    t["eligibility"] = json!(if report["quote"].is_object() {
        "有可执行报价"
    } else if report["quota"].is_object() {
        "有国家配额，未见可执行报价"
    } else {
        "无可查配额"
    });
    t["observation"] = json!("无在役样本");
    if report["serving"].is_object() {
        t["sample"] = report["serving"].clone();
        t["observation"] = json!("在役单位");
    }
    t["reason"] = json!("按团或船号取值，报价、在役身份与实际支付分列");
}

fn inspect(w: &World, source: Source, date: Option<GameDate>) -> Value {
    let mut state = json!({});
    match source {
        Source::Land(c) => {
            state["class"] = json!(c);
            state["effects"] = json!(w.regiment_effects(c));
            if let Some((army, slot)) = w
                .armies()
                .values()
                .find_map(|a| Some((a, a.regiments.iter().position(|r| r.class == c)?)))
            {
                state["serving"] =
                    json!({"country":army.country,"army":army.id(),"slot":slot,"class":c});
            }
        }
        Source::Ship(c) => {
            state["class"] = json!(c);
            if let Some((fleet, tag, id)) = w.fleets().iter().find_map(|(&i, f)| {
                Some((
                    i,
                    &f.country,
                    *f.ships
                        .keys()
                        .find(|&&s| w.special_ship_class(s) == Some(c))?,
                ))
            }) {
                state["serving"] = json!({"country":tag,"fleet":fleet,"ship":id,"class":c,"effects":w.ship_effects(id)});
            }
        }
        _ => return state,
    }
    let Some(date) = date else { return state };
    for tag in w.country_tags().filter(|tag| w.is_playable_country(tag)) {
        let quota = match source {
            Source::Land(c) => w.special_regiment_quota(tag, c),
            Source::Ship(c) => w.special_ship_quota(tag, c),
            _ => None,
        };
        let Some(q) = quota else { continue };
        let quote = if q.free() == 0 {
            None
        } else {
            w.owned_land_provinces(tag).find_map(|p|match source {
            Source::Land(c)=>{
                let kinds:&[_]=match c {
                    RegimentClass::Hussars=>&[UnitKind::Cavalry],
                    _=>&[UnitKind::Infantry,UnitKind::Cavalry],
                };
                kinds.iter().find_map(|&kind|w.quote_regiment(tag,p,kind,c,date).ok().map(|r|json!({"country":tag,"province":p,"kind":kind,"cost":r.cost,"manpower":r.manpower,"sailors":r.sailors,"levy":r.levy})))
            }
            Source::Ship(c)=>w.quote_special_ship(tag,p,c,date).ok().map(|r|json!({"country":tag,"port":p,"model":r.model,"cost":r.cost,"sailors":r.sailors})),
            _=>None,
        })
        };
        if state["quota"].is_null() || quote.is_some() {
            state["quota"] = json!({"country":tag,"cap":q.cap,"serving":q.serving,"queued":q.queued,"free":q.free()});
        }
        if let Some(quote) = quote {
            state["quote"] = quote;
            break;
        }
    }
    state
}
