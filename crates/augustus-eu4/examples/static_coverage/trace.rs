// SPDX-License-Identifier: GPL-3.0-only
//! 每条记录只核对当前来源。作用域、提供者与终点独立于旧版登记。
use super::{
    Block, Field, ModifierScope, ModifierSource, ModifierValue, Money, Value, World, json,
    parse_value,
};
use augustus_core::GameDate;
#[path = "conditions.rs"]
mod conditions;
#[path = "dynamic.rs"]
mod dynamic;
#[path = "infrastructure.rs"]
mod infrastructure;
#[path = "live.rs"]
mod live;
#[path = "powers.rs"]
mod powers;
#[path = "quotes.rs"]
mod quotes;
#[path = "routes.rs"]
mod routes;
#[path = "samples.rs"]
mod samples;
#[path = "scalars.rs"]
mod scalars;
#[path = "settlement.rs"]
mod settlement;
#[path = "subjects.rs"]
mod subjects;
#[path = "tables.rs"]
mod tables;
#[path = "units.rs"]
mod units;

#[derive(Clone, Copy, Debug)]
enum Order {
    PathKey,
    LayerKey,
    LayerKeyFirst,
    LayerBlockFirst,
    LayerBlockLast,
    LayerBlockAll,
    PathBlockFirstValid,
    PathBlockLast,
    PathBlockAll,
    LayerBlockLastMapped,
    PathBlockLastMapped,
}

struct Reader {
    order: Order,
    provider: &'static str,
    scope: &'static str,
    unit: &'static str,
    actual: Value,
    matches: Option<bool>,
    endpoint: Option<&'static str>,
    blocked: Option<&'static str>,
}

impl Reader {
    fn endpoint(mut self, endpoint: &'static str) -> Self {
        self.endpoint = Some(endpoint);
        self
    }
    fn gate(mut self, blocked: bool, reason: &'static str) -> Self {
        if blocked {
            self.blocked = Some(reason);
        }
        self
    }
}

// 一次按块名分组。相同路径已由 VFS 遮盖，不对不可见文件推测。
pub(super) fn annotate(
    blocks: &[Block],
    rows: &mut [Value],
    world: Option<&World>,
    date: Option<GameDate>,
) {
    let refs = world.map(|w| dynamic::index(w, date, blocks));
    let mut accounts = std::collections::BTreeMap::new();
    let mut units = std::collections::BTreeMap::new();
    let mut groups = std::collections::BTreeMap::new();
    for (i, b) in blocks.iter().enumerate() {
        groups.entry(&b.name).or_insert_with(Vec::new).push(i);
    }
    for (i, (b, row)) in blocks.iter().zip(rows).enumerate() {
        let ids = &groups[&b.name];
        let last = *ids.iter().max_by_key(|&&j| (blocks[j].layer, j)).unwrap();
        row["last_layer_block"] = json!(i == last);
        if i == last
            && let (Some(w), Some(refs)) = (world, &refs)
        {
            dynamic::annotate(w, b, refs, row);
        }
        for (f, out) in b.fields.iter().zip(row["fields"].as_array_mut().unwrap()) {
            let mut t = json!({"selection":"未知","assembly":"未知","provider":null,"scope":null,"consumer":null,
                "eligibility":"未检查","observation":"未检查","blocker":null,"reason":"未定位此来源的读取器"});
            if let Some(w) = world {
                if out["power_id"].is_string() {
                    t["first_block"] = out["first_block"].clone();
                    t["unverified_sources"] = out["unverified_sources"].clone();
                }
                if let (Some(mid), Some(power), Some(date)) =
                    (out["mechanic_id"].as_str(), out["power_id"].as_str(), date)
                {
                    t["accounts"] = accounts
                        .entry((mid.to_owned(), power.to_owned()))
                        .or_insert_with(|| powers::accounts(w, mid, power, date))
                        .clone();
                }
                let unsupported = super::binding(b, f) == Some(super::StaticBinding::Unsupported);
                if !unsupported
                    && let Some(r) = scalars::read(w, &b.name, f).or_else(|| tables::read(w, b, f))
                {
                    let winner = selected(blocks, ids, i, f, r.order);
                    if apply(&mut t, r, winner, f.assignment) {
                        samples::observe(w, b, f, date, &mut t);
                        routes::local(w, b, date, &mut t);
                    }
                } else {
                    legacy(b, f, out, &mut t);
                    if t["selection"] == "未知" && t["blocker"].is_null() {
                        let catalog = w.script_catalog();
                        t["reason"] = json!(if !f.assignment || f.raw.is_none() {
                            "非标量赋值，未核对嵌套语义"
                        } else if out["power_id"].is_string() {
                            "生成资源有定义，未匹配本段装配条目"
                        } else if catalog
                            .modifiers
                            .get(&b.name)
                            .is_some_and(|d| d.invalid_keys.contains(&f.raw_key))
                        {
                            "脚本目录拒收，专用读取待查"
                        } else if out["ordinary"].is_null() {
                            "普通解析无值，未定位专用单位或读取器"
                        } else if !catalog.modifiers.contains_key(&b.name) {
                            "普通值可解析，未在脚本目录或已核对的专用表找到本段"
                        } else {
                            "未能把此键归到当前段的提供者"
                        });
                    }
                    if matches!(b.name.as_str(), "base_values" | "peace") && t["assembly"] == "一致"
                    {
                        conditions::observe(w, b, f, date, &mut t);
                    }
                    if b.name == "subject_nation" && t["assembly"] == "一致" {
                        samples::subject(w, b, f, &mut t);
                    }
                    if out["power_id"].is_string() && out["effective"] == true {
                        powers::observe(w, b, out, date, &mut t);
                    }
                }
                units::observe(
                    w,
                    b,
                    f,
                    date,
                    selected(blocks, ids, i, f, Order::LayerBlockLast),
                    &mut units,
                    &mut t,
                );
                live::observe(
                    w,
                    b,
                    f,
                    date,
                    |order| selected(blocks, ids, i, f, order),
                    &mut t,
                );
                subjects::observe(w, b, f, i == last, ids.last() == Some(&i), &mut t);
                if t["assembly"] == "一致" {
                    match (b.name.as_str(), f.raw_key.as_str()) {
                        ("navy_tradition", "privateer_efficiency") => {
                            t["aggregate_reader"] = json!("collect_tradition_modifiers");
                            if w.economy_rules().privateering.is_some() {
                                t["target"] = json!("privateer_weights");
                                live::privateering(w, &mut t);
                                t["reason"] = json!("私掠效率参与舰队权重计算，未核对实际分账");
                            } else {
                                t["blocker"] = json!("当前规则未启用私掠");
                                t["reason"] = json!("传统系数进入国家汇总，但当前规则没有私掠分账");
                            }
                        }
                        ("defender_of_faith", _) => {
                            t["blocker"] = json!("护教资格使用分级规则");
                            t["reason"] = json!("旧段同名值不能归到当前护教等级");
                            t["consumption"] = json!("未消费");
                        }
                        (
                            "base_values",
                            "tolerance_of_heathens_capacity" | "tolerance_of_heretics_capacity",
                        ) => conditions::capacity(w, f, &mut t),
                        _ => {}
                    }
                }
                if i == last {
                    if b.event_collision || w.script_catalog().ambiguous_modifiers.contains(&b.name)
                    {
                        t["timed_blocker"] = json!("跨目录同名，不能确认动态实例来自此声明");
                    } else {
                        samples::timed(w, b, f, date, &mut t);
                    }
                }
            } else {
                t["reason"] = json!("开局失败，未核对规则");
            }
            routes::annotate(b, f, &mut t);
            if let (Some(w), Some(day)) = (world, date)
                && t["assembly"] == "一致"
            {
                settlement::observe(w, b, f, day, &mut t);
            }
            summarize(&mut t, out);
            out["trace"] = t;
        }
    }
}

fn summarize(t: &mut Value, field: &Value) {
    let old = &field["sample"];
    let subject = !old["monthly_tax_or_limit"].is_null() && t["assembly"] == "一致";
    let budget = subject && field["raw_key"] == "global_tax_income";
    // 配额、扩建和单位合同可能只在附表中有报价，不代表该系数改变了报价。
    t["related_quote"] = json!(
        t["unit_state"]["quote"].is_object()
            || t["site"]["expand"].is_object()
            || t["site"]["reduce"].is_object()
    );

    t["settlement"] = json!("未执行");
    if t["consumption"].is_null() {
        t["consumption"] = json!(if t["blocker"] == "明确未支持" {
            "明确未支持"
        } else if !t["blocker"].is_null() {
            "受限"
        } else if t["kind"] == "gain" && t["consumer"].is_string() {
            "主动正增系数"
        } else if budget
            || !old["monthly"].is_null()
            || matches!(
                t["observation"].as_str(),
                Some("月度预览" | "信仰月度预览" | "州费预算" | "报价")
            )
        {
            "预览"
        } else if subject || !t["sample"]["result"].is_null() {
            "终点已查询"
        } else {
            "待查"
        });
    }
    t["aggregate"] = json!(match t["observation"].as_str() {
        Some("来源明细" | "月度预览" | "主动增益系数" | "信仰月度预览") =>
            "已见明细",
        Some("已有明细，见 sample")
            if subject || old["matching_entries"] == 1 || old["entries"] == 1 =>
            "已见明细",
        Some("同类明细无法区分" | "同源分量无法区分") => "无法归因",
        _ => "未确认",
    });
}

fn apply(t: &mut Value, r: Reader, winner: bool, assignment: bool) -> bool {
    t["provider"] = json!(r.provider);
    t["scope"] = json!(r.scope);
    t["order"] = json!(format!("{:?}", r.order));
    t["unit"] = json!(r.unit);
    if !winner {
        t["selection"] = json!("被覆盖");
        t["assembly"] = json!("未选用");
        t["reason"] = json!("此声明未胜出");
        return false;
    }
    t["selection"] = json!("保留");
    t["blocker"] = json!(r.blocked);
    t["actual"] = r.actual;
    match r.matches.filter(|_| assignment) {
        None => {
            t["assembly"] = json!("值非法");
            t["reason"] = json!("没有可比较的赋值");
            false
        }
        Some(false) => {
            t["assembly"] = json!(if r.blocked.is_some()
                && (t["actual"].is_null() || t["actual"].as_array().is_some_and(Vec::is_empty))
            {
                "未装配"
            } else {
                "不一致"
            });
            t["reason"] = json!(if t["assembly"] == "未装配" {
                "当前配置未安装此规则"
            } else {
                "声明与规则表未能对应"
            });
            false
        }
        Some(true) => {
            t["assembly"] = json!("一致");
            t["consumer"] = json!(r.endpoint);
            t["reason"] = json!(if r.blocked.is_some() {
                "支持条件受限"
            } else if r.endpoint.is_some() {
                "已定位读取，未验证最终结算"
            } else {
                "仅核对提供者，终点待查"
            });
            r.blocked.is_none()
        }
    }
}

fn selected(blocks: &[Block], ids: &[usize], i: usize, f: &Field, order: Order) -> bool {
    use Order::*;
    let mapped = |x: &Field| {
        x.raw
            .as_deref()
            .and_then(|raw| {
                if blocks[i].name == "expanded_infrastructure" {
                    augustus_eu4::world::static_modifiers::infrastructure_value(&x.raw_key, raw)
                } else {
                    parse_value(&x.raw_key, raw)
                }
            })
            .map(|x| x.0)
    };
    let canonical = matches!(order, LayerBlockLastMapped | PathBlockLastMapped)
        .then(|| mapped(f))
        .flatten();
    let key = |x: &Field| match canonical {
        Some(k) => x.assignment && mapped(x) == Some(k),
        None => x.raw_key == f.raw_key,
    };
    let by_key = matches!(order, LayerKey | LayerKeyFirst | PathKey);
    let by_path = matches!(
        order,
        PathKey | PathBlockAll | PathBlockFirstValid | PathBlockLast | PathBlockLastMapped
    );
    let last = ids
        .iter()
        .copied()
        .filter(|&j| !by_key || blocks[j].fields.iter().any(key))
        .max_by_key(|&j| (if by_path { 0 } else { blocks[j].layer }, j));
    if last != Some(i) {
        return false;
    }
    let mut fields = blocks[i].fields.iter().filter(|x| key(x));
    match order {
        LayerBlockAll | PathBlockAll => return true,
        LayerBlockFirst | LayerKeyFirst => fields.next(),
        PathBlockFirstValid => fields.find(|x| decimal(x).is_some()),
        _ => fields.next_back(),
    }
    .is_some_and(|x| x.ordinal == f.ordinal)
}

fn decimal(f: &Field) -> Option<Money> {
    f.raw.as_deref()?.parse().ok().filter(|_| f.assignment)
}

fn legacy(b: &Block, f: &Field, out: &Value, t: &mut Value) {
    let status = out["status"].as_str().unwrap_or_default();
    t["scope"] = out["scope"].clone();
    t["order"] = out["override"].clone();
    if status == "已覆盖" {
        t["assembly"] = json!("未选用");
        t["selection"] = json!("被覆盖");
    }
    if status == "明确未支持" || status == "跨目录同名冲突" {
        t["blocker"] = json!(status);
    }
    if out["effective"] != true {
        if status == "此来源未接入" {
            t["reason"] = json!("普通登记未接入，专用读取待查");
        } else if status != "定义可见" {
            t["reason"] = json!(status);
        }
        return;
    }
    t["selection"] = json!("保留");
    t["unit"] = out["unit"].clone();
    t["actual"] = out["observed"].clone();
    t["reason"] = json!(status);
    if status.contains("待核") || status.contains("重复") || status == "费率超出范围" {
        t["assembly"] = json!("待核");
    } else if !out["observed"].is_null() {
        t["provider"] = out["binding"].clone();
        t["assembly"] = json!("一致");
        t["reason"] = json!("已核对规则，终点待查");
        if !matches!(super::binding(b,f),Some(super::StaticBinding::Modifier(_)) if matches!(b.name.as_str(),"base_values"|"peace"|"subject_nation"))
        {
            t["consumer"] = out["consumer"].clone();
            t["reason"] = json!("已定位读取，未验证最终结算");
        }
        if b.name == "inflation"
            && let Some(super::StaticBinding::Modifier(key)) = super::binding(b, f)
        {
            use augustus_core::ModifierKey::*;
            t["provider"] = json!(match key {
                AdvisorCost => "economy_rules.advisor_cost_per_inflation",
                ColonyCostModifier => "economy_rules.colony_cost_per_inflation",
                InfantryCost | CavalryCost | ArtilleryCost | HeavyShipCost | LightShipCost
                | GalleyCost | TransportCost | FlagshipCost =>
                    "economy_rules.unit_cost_per_inflation",
                _ => "economy_rules.fee_per_inflation",
            });
            t["precision"] = json!(match key {
                AdvisorCost | BuildCost => "每点费率乘通胀后就近取整，中点取偶",
                ColonialSubjectTypeUpgradeCostModifier => "千分率向零截断，再把升级价截至毫点",
                _ => "每点费率乘通胀后向零截至千分率",
            });
        }
        if !out["sample"].is_null() {
            t["eligibility"] = json!("有样本");
            t["observation"] = json!("已有明细，见 sample");
        } else if status.contains("当前无") {
            t["eligibility"] = json!("无样本");
        }
    } else {
        t["reason"] = json!("仅旧版覆盖判定");
    }
}
