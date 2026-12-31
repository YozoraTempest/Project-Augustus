// SPDX-License-Identifier: GPL-3.0-only

use super::scan::{Block, Field};
use augustus_core::{ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money, World};
use augustus_eu4::world::static_modifiers::{StaticBinding, parse_value, resolve_binding};
use serde_json::{Value, json};

fn binding(block: &Block, field: &Field) -> Option<StaticBinding> {
    resolve_binding(&block.name, &field.raw_key, scope(block))
}

fn scope(block: &Block) -> ModifierScope {
    use augustus_eu4::world::static_modifiers::{weather_block, yield_source};
    if weather_block(&block.name) || yield_source(&block.name).is_some() {
        return ModifierScope::Province;
    }
    if matches!(
        block.name.as_str(),
        "expanded_infrastructure"
            | "city"
            | "land_province"
            | "core"
            | "non_core"
            | "colonial_core"
            | "territory_core"
            | "territory_non_core"
            | "capital_city"
            | "manpower"
            | "blockaded"
            | "occupied"
            | "under_siege"
            | "devastation"
            | "prosperity"
            | "non_accepted_culture"
            | "same_culture_group"
            | "non_accepted_culture_republic"
            | "autonomy_increased"
            | "autonomy_decreased"
            | "tolerance"
            | "intolerance"
    ) {
        ModifierScope::Province
    } else {
        ModifierScope::Country
    }
}

fn parsed(field: &Field) -> Option<ModifierValue> {
    parse_value(&field.raw_key, field.raw.as_deref()?).map(|(_, v)| v)
}

// 只在已知读取器的范围内标记覆盖。块序即 VFS 路径序，分层读取器再按层排序。
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Policy {
    LayerKey,
    LayerBlockFirst,
    LayerBlockLast,
    PathBlockLast,
    PathBlockAll,
}

fn policy(block: &Block, route: StaticBinding) -> Option<Policy> {
    use ModifierKey::*;
    use StaticBinding::*;
    match (block.name.as_str(), route) {
        ("base_values", Modifier(_) | Base(Missionaries)) => Some(Policy::LayerKey),
        ("base_values", Base(NumOfParliamentIssues)) => Some(Policy::LayerBlockFirst),
        ("inflation", Modifier(_) | Settlement(StateMaintenanceModifier))
        | (
            "stability"
            | "positive_stability"
            | "negative_stability"
            | "prestige"
            | "bankruptcy"
            | "over_extension"
            | "army_tradition"
            | "navy_tradition"
            | "same_culture_group"
            | "non_accepted_culture"
            | "non_accepted_culture_republic"
            | "autonomy_increased"
            | "autonomy_decreased"
            | "tolerance"
            | "intolerance",
            Modifier(_),
        )
        | ("all_nations", Settlement(GlobalTaxIncome))
        | (
            "war_exhaustion",
            Modifier(
                ManpowerRecoverySpeed
                | SailorsRecoverySpeed
                | GlobalRegimentRecruitSpeed
                | GlobalShipRecruitSpeed
                | CoreCreationCost
                | SiegeAbility,
            ),
        )
        | ("occupied" | "devastation", Modifier(LocalManpowerModifier | LocalSailorsModifier))
        | (
            "devastation",
            Modifier(
                LocalDevelopmentCost
                | SupplyLimitModifier
                | LocalFriendlyMovementSpeed
                | LocalHostileMovementSpeed,
            ),
        )
        | ("prosperity", Modifier(LocalDevelopmentCost | MonthlyAutonomyChange))
        | ("occupied" | "under_siege" | "devastation", Modifier(LocalInstitutionSpread))
        | ("occupied", Modifier(LocalTaxModifier))
        | ("occupied" | "under_siege", Modifier(ProvinceTradePowerModifier))
        | (
            "occupied" | "under_siege" | "devastation" | "prosperity",
            Modifier(GoodsProducedModifier),
        )
        | ("war_exhaustion", Modifier(GlobalUnrest | GoodsProducedModifier)) => {
            Some(Policy::LayerBlockLast)
        }
        ("subject_nation", Settlement(_)) => Some(Policy::LayerBlockLast),
        ("subject_nation", Modifier(_)) => Some(Policy::PathBlockAll),
        ("peace", Modifier(_)) => Some(Policy::LayerBlockLast),
        ("legitimacy", Modifier(_)) => Some(Policy::PathBlockLast),
        _ => None,
    }
}

fn wins(
    blocks: &[Block],
    index: usize,
    field: &Field,
    route: StaticBinding,
    policy: Policy,
) -> bool {
    let mut candidates = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.name == blocks[index].name);
    let same = |b: &Block, f: &Field| {
        binding(b, f) == Some(route)
            && (matches!(route, StaticBinding::Base(_)) || parsed(f).is_some())
    };
    let selected = match policy {
        Policy::LayerKey => candidates
            .filter(|(_, b)| b.fields.iter().any(|f| same(b, f)))
            .max_by_key(|(_, b)| b.layer),
        Policy::LayerBlockFirst | Policy::LayerBlockLast => candidates.max_by_key(|(_, b)| b.layer),
        Policy::PathBlockLast | Policy::PathBlockAll => candidates.next_back(),
    };
    let Some((i, b)) = selected else { return false };
    if i != index {
        return false;
    }
    let mut fields = b.fields.iter().filter(|f| same(b, f));
    match policy {
        Policy::PathBlockAll => same(b, field),
        Policy::LayerBlockFirst => fields.next().is_some_and(|f| f.ordinal == field.ordinal),
        _ => fields
            .next_back()
            .is_some_and(|f| f.ordinal == field.ordinal),
    }
}

#[path = "trace.rs"]
mod trace;

#[cfg(test)]
pub fn report(blocks: &[Block], world: Option<&World>) -> Vec<Value> {
    report_at(blocks, world, None)
}

pub fn report_at(
    blocks: &[Block],
    world: Option<&World>,
    date: Option<augustus_core::GameDate>,
) -> Vec<Value> {
    let mut rows: Vec<Value> = blocks
        .iter()
        .enumerate()
        .map(|(i, block)| {
            let mut row = serde_json::to_value(block).unwrap();
            for (field, out) in block
                .fields
                .iter()
                .zip(row["fields"].as_array_mut().unwrap())
            {
                let route = binding(block, field);
                out["scope"] = json!(route.map(|_| format!("{:?}", scope(block))));
                out["binding"] =
                    json!(route.map_or_else(|| "未登记".to_owned(), |r| format!("{r:?}")));
                out["status"] = json!("定义可见");
                out["ordinary"] = if block.name == "expanded_infrastructure" {
                    json!(
                        field
                            .raw
                            .as_deref()
                            .and_then(|v| {
                                augustus_eu4::world::static_modifiers::infrastructure_value(
                                    &field.raw_key,
                                    v,
                                )
                            })
                            .map(|(_, v)| v)
                    )
                } else {
                    json!(parsed(field))
                };
                if (block.name == "war_exhaustion" || scope(block) == ModifierScope::Province)
                    && route.is_none()
                {
                    out["scope"] = json!(format!("{:?}", scope(block)));
                    out["status"] = json!("此来源未接入");
                }
                if let Some(w) = world
                    && generated(w, blocks, i, field, out)
                {
                    continue;
                }
                let Some(route) = route else { continue };
                if route == StaticBinding::Unsupported {
                    out["status"] = json!("明确未支持");
                    continue;
                }
                let Some(rule) = policy(block, route) else {
                    continue;
                };
                out["override"] = json!(format!("{rule:?}"));
                if !matches!(route, StaticBinding::Base(_)) && parsed(field).is_none() {
                    out["status"] = json!("普通值未解析");
                    continue;
                }
                if !wins(blocks, i, field, route, rule) {
                    out["status"] = json!("已覆盖");
                    continue;
                }
                out["effective"] = json!(true);
                if let Some(world) = world {
                    observe(world, &block.name, route, field, out);
                }
            }
            row
        })
        .collect();
    trace::annotate(blocks, &mut rows, world, date);
    rows
}

// 生成键依赖最终政府目录，普通 ModifierKey 无法表达资源和 Monthly/Gain 的区别。
fn generated(w: &World, blocks: &[Block], i: usize, field: &Field, out: &mut Value) -> bool {
    use augustus_core::PowerModifierValueKind::{Gain, Monthly};
    let block = &blocks[i];
    let id = block.name.as_str();
    let catalog = w.script_catalog();
    let rules = w.government_rules();
    let Some(key) = rules.resolve_generated_power_key(&field.raw_key) else {
        return false;
    };
    let power = &key.power_id;
    let mid = rules.power_occurrences()[power.as_str()][0];
    let report = catalog.power_support(mid, power);
    out["binding"] = json!(format!("GovernmentPower({:?})", key.kind));
    out["scope"] = json!(format!("{:?}", scope(block)));
    out["power_id"] = json!(power);
    out["mechanic_id"] = json!(mid);
    out["unit"] = json!(match key.kind {
        Monthly => "micro_points/month",
        Gain => "millionths",
    });
    out["first_block"] = json!(report.first_block);
    out["unverified_sources"] = json!(catalog.unverified_static_power_sources.get(&field.raw_key));
    out["country_basis"] = json!(catalog.country_power_bases.get(id));
    out["power_supported"] = json!(report.supported);
    let suppressed = key.kind == Monthly
        && rules
            .mechanic(mid)
            .and_then(|m| m.power(power))
            .is_some_and(|p| p.increases_with_global == Some(false));
    out["suppressed"] = json!(suppressed);
    let amount = field
        .raw
        .as_deref()
        .and_then(augustus_eu4::script::parse_power_modifier_amount)
        .filter(|_| field.assignment);
    out["amount_micro"] = json!(amount);
    let Some(def) = catalog.modifiers.get(id) else {
        return true;
    };
    if catalog.ambiguous_modifiers.contains(id) {
        out["status"] = json!("跨目录同名冲突");
        return true;
    }
    out["override"] = json!("LayerBlockAll");
    if blocks
        .iter()
        .enumerate()
        .any(|(j, b)| b.name == id && (b.layer, j) > (block.layer, i))
    {
        out["status"] = json!("已覆盖");
    } else if amount.is_none() || def.invalid_keys.contains(&field.raw_key) {
        out["status"] = json!("资源值非法");
    } else if def
        .power_values
        .iter()
        .any(|v| v.power_id == *power && v.kind == key.kind && Some(v.amount) == amount)
    {
        out["effective"] = json!(true);
        out["status"] = json!(if !report.supported {
            "资源阻断"
        } else if suppressed {
            "全局月增受抑制"
        } else if catalog.tradition_modifiers.contains(id) && key.kind == Monthly {
            "按传统期初值"
        } else if catalog.static_power_sources().any(|name| name == id) {
            match key.kind {
                Monthly => "按国家状态月增",
                Gain => "按国家状态主动正增",
            }
        } else if id == "over_extension" {
            "按过度扩张比例"
        } else if w.administration_rules().penalty_id.as_deref() == Some(id) {
            "按超额比例"
        } else {
            "仅声明已装配"
        });
    }
    true
}

fn observe(w: &World, block: &str, route: StaticBinding, field: &Field, out: &mut Value) {
    use ModifierKey::*;
    use StaticBinding::*;
    let rules = w.economy_rules();
    let value = parsed(field);
    let (key, source, scope) = match (block, route) {
        (_, Base(key @ (Missionaries | NumOfParliamentIssues))) => {
            let (receiver, actual) = if key == Missionaries {
                (
                    "religion_rules.base_missionaries → missionary_capacity / state_faith",
                    Some(Money::from(w.religion_rules().base_missionaries)),
                )
            } else {
                (
                    "parliament_rules.params.issue_base → parliament_issue_pool / eligible",
                    w.script_catalog()
                        .parliament_rules
                        .params
                        .issue_base
                        .map(Money::from),
                )
            };
            out["consumer"] = json!(receiver);
            out["unit"] = json!("count");
            out["observed"] = json!(actual);
            let raw = field.raw.as_deref().and_then(|s| s.parse::<Money>().ok());
            if rules.base_modifiers.contains_key(&key) {
                out["status"] = json!("普通基础重复");
            } else if actual.is_some()
                && actual == raw.map(|n| if key == Missionaries { n.trunc() } else { n })
            {
                out["status"] = json!("已装配");
            } else {
                out["status"] = json!("专用值待核");
            }
            return;
        }
        ("inflation", Modifier(key)) => {
            let colony = key == ColonyCostModifier;
            let coefficient = if key == AdvisorCost {
                Some(rules.advisor_cost_per_inflation)
            } else if colony {
                rules.colony_cost_per_inflation
            } else {
                rules
                    .unit_cost_per_inflation
                    .get(&key)
                    .or_else(|| rules.fee_per_inflation.get(&key))
                    .copied()
            };
            let path = match key {
                BuildCost => "quote_construction → start_construction",
                AdvisorCost => "顾问雇用与月费",
                ColonialSubjectTypeUpgradeCostModifier => "殖民属国付费升级（非切换）",
                FortMaintenanceModifier => "annual_fort_maintenance → country_monthly_budget",
                EmbracementCost => "quote_embrace_institution → embrace_institution",
                MercenaryCost => "quote_mercenary → hire_mercenary",
                ColonyCostModifier => "colony_maintenance → country_monthly_budget",
                InfantryCost | CavalryCost | ArtilleryCost => {
                    "recruitment_modifiers → quote_regiment"
                }
                FlagshipCost => "quote_flagship → start_flagship",
                HeavyShipCost | LightShipCost | GalleyCost | TransportCost => {
                    "ship_build_cost → quote_ship → start_ship"
                }
                _ => return,
            };
            let consumer = format!("finances.inflation → {key:?} → {path}");
            out["unit"] = json!("permille/percentage_point");
            out["consumer"] = json!(consumer);
            out["observed"] = json!(coefficient);
            let Some(rate) = coefficient.filter(|n| Some(ModifierValue::Permille(*n)) == value)
            else {
                out["status"] = json!("系数待核");
                return;
            };
            let eligible = |tag: &str, c: &augustus_core::Country| {
                c.finances.inflation > Money::ZERO && w.is_playable_country(tag)
            };
            let sample = if colony {
                w.colonies().active_colonies.values().find_map(|site| {
                    let c = w.country(&site.owner)?;
                    eligible(&site.owner, c).then_some((&site.owner, c))
                })
            } else {
                None
            };
            let Some((tag, country)) =
                sample.or_else(|| w.country_entries().find(|(tag, c)| eligible(tag, c)))
            else {
                out["status"] = json!("系数已装配，当前无通胀");
                return;
            };
            let points = country.finances.inflation;
            let expected = if matches!(key, AdvisorCost | BuildCost) {
                country.finances.inflation_permille(rate)
            } else {
                country.finances.truncated_inflation_permille(rate)
            };
            let detail = w.country_modifier_breakdown(tag, key).unwrap();
            let entries: Vec<_> = detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::Inflation)
                .collect();
            let matches = entries
                .iter()
                .filter(|e| {
                    e.scope == ModifierScope::Country
                        && e.value == ModifierValue::Permille(expected)
                })
                .count();
            out["sample"] = json!({"country":tag, "points":points, "expected":expected, "matching_entries":matches});
            if colony {
                out["sample"]["monthly"] = json!(w.colony_maintenance(tag));
                out["sample"]["inflation_entries"] = json!(entries.len());
            }
            out["status"] = json!(if entries.len() == matches
                && matches == usize::from(expected != 0)
            {
                "已装配"
            } else {
                "索引或明细待核"
            });
            return;
        }
        (
            "war_exhaustion",
            Modifier(
                key @ (ManpowerRecoverySpeed
                | SailorsRecoverySpeed
                | GlobalRegimentRecruitSpeed
                | GlobalShipRecruitSpeed
                | CoreCreationCost
                | SiegeAbility),
            ),
        ) => {
            out["consumer"] = json!(match key {
                ManpowerRecoverySpeed =>
                    "collect_politics_country_modifiers → country_manpower → recover_monthly_manpower",
                SailorsRecoverySpeed =>
                    "collect_politics_country_modifiers → monthly_sailors → recover_sailors",
                GlobalRegimentRecruitSpeed =>
                    "recruitment_modifiers → quote_regiment → modified_days",
                GlobalShipRecruitSpeed => "quote_ship → TimedTask::append",
                CoreCreationCost => "quote_coring → paid_adm / task",
                SiegeAbility => "siege_context → phase_days_for → tick_siege",
                _ => unreachable!(),
            });
            out["unit"] = json!("permille/point");
            let observed = rules.war_exhaustion_permille.get(&key).copied();
            out["observed"] = json!(observed);
            let Some(rate) = observed.filter(|&r| Some(ModifierValue::Permille(r)) == value) else {
                out["status"] = json!("系数待核");
                return;
            };
            let Some((tag, c)) = w
                .country_entries()
                .find(|(tag, c)| c.war_exhaustion_milli > 0 && w.is_playable_country(tag))
            else {
                out["status"] = json!("系数已装配，当前无厌战");
                return;
            };
            let expected = c.war_exhaustion_permille(rate);
            let detail = w.country_modifier_breakdown(tag, key).unwrap();
            let entries: Vec<_> = detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::WarExhaustion)
                .collect();
            let matches = entries
                .iter()
                .filter(|e| {
                    e.scope == ModifierScope::Country
                        && e.value == ModifierValue::Permille(expected)
                })
                .count();
            out["sample"] = json!({"country":tag,"milli":c.war_exhaustion_milli,"matching_entries":matches,"expected":expected,"total":detail.permille_total});
            if matches!(key, ManpowerRecoverySpeed | SailorsRecoverySpeed) {
                out["sample"]["monthly_manpower"] =
                    json!(w.country_manpower(tag).map(|m| m.monthly_recovery));
                out["sample"]["sailors"] = json!(w.sailors(tag));
            }
            out["status"] = json!(if entries.len() == matches
                && matches == usize::from(expected != 0)
            {
                "已装配"
            } else {
                "索引或明细待核"
            });
            return;
        }
        ("war_exhaustion", Modifier(key @ (GlobalUnrest | GoodsProducedModifier))) => {
            let observed = if key == GoodsProducedModifier {
                out["unit"] = json!("permille/point");
                out["consumer"] = json!(
                    "war_exhaustion_milli → collect_politics_country_modifiers → goods_with_modifiers → production / trade_projection"
                );
                let rate = rules.war_exhaustion_permille.get(&key).copied();
                out["observed"] = json!(rate);
                rate.map(ModifierValue::Permille)
            } else {
                out["unit"] = json!("unrest/point");
                out["consumer"] = json!(
                    "war_exhaustion_milli → collect_politics_country_modifiers → province_unrest → refresh_factions"
                );
                out["observed"] = json!(rules.unrest_per_war_exhaustion);
                rules.unrest_per_war_exhaustion.map(ModifierValue::Flat)
            };
            let Some(rate) = observed.filter(|n| Some(*n) == value) else {
                out["status"] = json!("系数待核");
                return;
            };
            let Some((tag, country)) = w
                .country_entries()
                .find(|(tag, c)| c.war_exhaustion_milli > 0 && w.is_playable_country(tag))
            else {
                out["status"] = json!("系数已装配，当前无厌战");
                return;
            };
            let milli = country.war_exhaustion_milli;
            let (expected, nonzero) = match rate {
                ModifierValue::Flat(n) => {
                    let amount = Money::new(i64::from(milli), 3) * n;
                    (ModifierValue::Flat(amount), !amount.is_zero())
                }
                ModifierValue::Permille(n) => {
                    let amount = country.war_exhaustion_permille(n);
                    (ModifierValue::Permille(amount), amount != 0)
                }
            };
            let detail = w.country_modifier_breakdown(tag, key).unwrap();
            let entries: Vec<_> = detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::WarExhaustion)
                .collect();
            let matches = entries
                .iter()
                .filter(|e| e.scope == ModifierScope::Country && e.value == expected)
                .count();
            out["sample"] =
                json!({"country":tag,"milli":milli,"expected":expected,"matching_entries":matches});
            out["status"] = json!(
                if entries.len() == matches && matches == usize::from(nonzero) {
                    "已装配"
                } else {
                    "索引或明细待核"
                }
            );
            return;
        }
        ("all_nations", Settlement(GlobalTaxIncome)) => {
            out["consumer"] =
                json!("is_playable_country → country_modifier_breakdown → country_monthly_budget");
            out["unit"] = json!("money/year");
            out["observed"] = json!(rules.all_nations_tax);
            if rules.all_nations_tax.map(ModifierValue::Flat) != value {
                out["status"] = json!("专用值待核");
                return;
            }
            (
                GlobalTaxIncome,
                ModifierSource::BaseRule,
                ModifierScope::Country,
            )
        }
        ("subject_nation", Settlement(key)) => {
            let (unit, consumer) = match key {
                GlobalTaxIncome => (
                    "money/year",
                    "country_flat → country_budget / annual_tax_only → vassal_fee / recruit_finances",
                ),
                LandForcelimitFlat => (
                    "regiments",
                    "domestic_force_limit → country_land_force_limit → projected_army_maintenance",
                ),
                NavalForcelimitFlat => (
                    "ships",
                    "domestic_force_limit → country_naval_force_limit → annual_naval_maintenance_from",
                ),
                _ => unreachable!(),
            };
            out["unit"] = json!(unit);
            out["consumer"] = json!(format!("subject_nation_kind → SubjectStatus → {consumer}"));
            let actual = w
                .colony_rules()
                .subject_nation_modifiers
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| *v);
            out["observed"] = json!(actual);
            if actual != value {
                out["status"] = json!("属国段待核");
                return;
            }
            let mut by_type = std::collections::BTreeMap::new();
            for (tag, _) in w.country_entries() {
                let Some(rules) = w.subject_rules(tag) else {
                    continue;
                };
                let matches = w
                    .country_modifier_breakdown(tag, key)
                    .unwrap()
                    .entries
                    .iter()
                    .filter(|e| {
                        e.scope == ModifierScope::Country
                            && e.source == ModifierSource::SubjectStatus { kind: rules.kind }
                            && Some(e.value) == actual
                    })
                    .count();
                let counts = by_type.entry(&rules.type_id).or_insert([0usize; 3]);
                counts[matches.min(2)] += 1;
                if matches == 1 && out["sample"].is_null() {
                    let result = match key {
                        GlobalTaxIncome => json!(w.country_monthly_budget(tag).map(|b| b.tax)),
                        LandForcelimitFlat => json!(w.country_land_force_limit(tag)),
                        NavalForcelimitFlat => json!(w.country_naval_force_limit(tag)),
                        _ => unreachable!(),
                    };
                    out["sample"] =
                        json!({"country":tag,"type":rules.type_id,"monthly_tax_or_limit":result});
                }
            }
            out["status"] = json!(if by_type.values().any(|v| v[2] > 0) {
                "同值来源待核"
            } else if out["sample"].is_null() {
                "已装配，当前无匹配明细"
            } else {
                "已装配"
            });
            out["matching_entries_0_1_many"] = json!(by_type);
            return;
        }
        ("subject_nation", Modifier(key)) => {
            out["consumer"] = json!("普通关系既有修正，不按类型条件扩展");
            out["observed"] = json!(
                w.colony_rules()
                    .subject_nation_modifiers
                    .iter()
                    .filter(|(k, _)| *k == key)
                    .collect::<Vec<_>>()
            );
            return;
        }
        (
            "occupied" | "under_siege" | "devastation" | "prosperity",
            Modifier(key @ (GoodsProducedModifier | ProvinceTradePowerModifier)),
        ) => {
            let (source, observed) = match block {
                "occupied" => (
                    ModifierSource::Occupied,
                    rules.occupied_modifiers.get(&key).copied(),
                ),
                "under_siege" if key == ProvinceTradePowerModifier => (
                    ModifierSource::UnderSiege,
                    rules
                        .siege_trade_power_permille
                        .map(ModifierValue::Permille),
                ),
                "under_siege" => (
                    ModifierSource::UnderSiege,
                    rules.siege_goods_permille.map(ModifierValue::Permille),
                ),
                "devastation" => (
                    ModifierSource::Devastation,
                    rules
                        .devastation_goods_permille
                        .map(ModifierValue::Permille),
                ),
                _ => (
                    ModifierSource::Prosperity,
                    rules.prosperity_goods_permille.map(ModifierValue::Permille),
                ),
            };
            out["consumer"] = json!(if key == ProvinceTradePowerModifier {
                "add_local_modifiers → province_power_inputs → trade_province_inputs → trade_projection"
            } else {
                "add_local_modifiers → goods_with_modifiers → production / trade"
            });
            out["unit"] = json!("permille");
            out["observed"] = json!(observed);
            if observed != value {
                out["status"] = json!("系数待核");
                return;
            }
            out["status"] = json!("系数已装配，当前无样本");
            for (&id, p) in w.province_entries() {
                let eligible = match block {
                    "occupied" => {
                        p.owner
                            .as_ref()
                            .zip(p.controller.as_ref())
                            .is_some_and(|(o, c)| {
                                o != c
                                    && c != augustus_core::REBEL_TAG
                                    && w.is_city(id)
                                    && w.at_war(o, c)
                            })
                    }
                    "under_siege" => p.under_siege(),
                    "devastation" => w.province_devastation(id).is_some_and(|v| v > Money::ZERO),
                    _ => w.province_prosperity(id) == Some(Money::from(100)),
                };
                if !eligible {
                    continue;
                }
                let Some(detail) = w.province_modifier_breakdown(id, key) else {
                    continue;
                };
                let entries: Vec<_> = detail
                    .entries
                    .iter()
                    .filter(|e| e.scope == ModifierScope::Province && e.source == source)
                    .collect();
                out["sample"] = json!({"province":id,"matching_entries":entries.len(),"entries":entries,"goods":w.province_goods_output(id),"production":w.province_annual_production(id)});
                if key == ProvinceTradePowerModifier
                    && let Some(power) = w.province_trade_power(id)
                {
                    out["sample"]["province_power"] = json!(power.after_mercantilism);
                    out["sample"]["node"] = json!(w.trade_graph().province_node(id));
                }
                out["status"] = json!(if entries.len() == 1
                    && (block == "devastation" || Some(entries[0].value) == value)
                {
                    "已装配"
                } else {
                    "索引或明细待核"
                });
                break;
            }
            return;
        }
        ("prosperity", Modifier(key @ (LocalDevelopmentCost | MonthlyAutonomyChange))) => {
            let observed = rules.prosperity_modifiers.get(&key).copied();
            out["observed"] = json!(observed);
            let (unit, consumer) = if key == MonthlyAutonomyChange {
                ("points/month", "settle_monthly_politics")
            } else {
                ("permille", "quote_develop_province")
            };
            out["consumer"] = json!(consumer);
            out["unit"] = json!(unit);
            if observed != value {
                out["status"] = json!("系数待核");
                return;
            }
            out["status"] = json!("系数已装配，当前无样本");
            for (&id, p) in w.province_entries() {
                if w.province_prosperity(id) != Some(Money::from(100)) {
                    continue;
                }
                let detail = w.province_modifier_breakdown(id, key).unwrap();
                let rows: Vec<_> = detail
                    .entries
                    .iter()
                    .filter(|e| e.source == ModifierSource::Prosperity)
                    .collect();
                out["sample"] = json!({"province":id,"owner":p.owner,"entries":rows.len(),"flat":detail.flat_total,"permille":detail.permille_total});
                out["status"] = json!(if rows.len() == 1
                    && rows[0].scope == ModifierScope::Province
                    && Some(rows[0].value) == value
                {
                    "已装配"
                } else {
                    "索引或明细待核"
                });
                break;
            }
            return;
        }
        (
            "devastation",
            Modifier(
                key @ (LocalDevelopmentCost
                | SupplyLimitModifier
                | LocalFriendlyMovementSpeed
                | LocalHostileMovementSpeed),
            ),
        )
        | (
            "occupied" | "under_siege" | "devastation",
            Modifier(key @ (LocalManpowerModifier | LocalSailorsModifier | LocalInstitutionSpread)),
        ) => {
            out["consumer"] = json!(match key {
                LocalInstitutionSpread =>
                    "add_local_modifiers → spread_delta → institution_monthly_growth / settle_institutions",
                LocalManpowerModifier =>
                    "add_local_modifiers → province_manpower → manpower_capacity → recover_monthly_manpower",
                LocalSailorsModifier =>
                    "add_local_modifiers → province_sailors → sailors → recover_sailors",
                LocalDevelopmentCost => "quote_develop_province",
                SupplyLimitModifier => "land_supply_limit → supply_forecast",
                _ => "destination_movement_rate → leg_days",
            });
            let occupied = block == "occupied";
            let siege = block == "under_siege";
            let (observed, source) = if siege {
                (
                    rules
                        .siege_institution_spread_permille
                        .map(ModifierValue::Permille),
                    ModifierSource::UnderSiege,
                )
            } else if occupied {
                (
                    rules.occupied_modifiers.get(&key).copied(),
                    ModifierSource::Occupied,
                )
            } else {
                (
                    rules
                        .devastation_permille
                        .get(&key)
                        .copied()
                        .map(ModifierValue::Permille),
                    ModifierSource::Devastation,
                )
            };
            out["unit"] = json!(if occupied || siege {
                "permille"
            } else {
                "permille/100"
            });
            out["observed"] = json!(observed);
            if observed != value {
                out["status"] = json!("系数待核");
                return;
            }
            out["status"] = json!("系数已装配，当前无样本");
            for (&id, p) in w.province_entries() {
                let Some(owner) = p.owner.as_deref() else {
                    continue;
                };
                if key == LocalInstitutionSpread {
                    if owner == augustus_core::REBEL_TAG
                        || !w.is_active_land(id)
                        || (occupied && !w.is_city(id))
                    {
                        continue;
                    }
                } else if !w.is_city(id)
                    || (key == LocalSailorsModifier && w.port_sea(id).is_none())
                {
                    continue;
                }
                let Some(ModifierValue::Permille(rate)) = value else {
                    continue;
                };
                let expected = if siege {
                    if !p.under_siege() {
                        continue;
                    }
                    rate
                } else if occupied {
                    if !p.controller.as_deref().is_some_and(|t| {
                        t != owner && t != augustus_core::REBEL_TAG && w.at_war(owner, t)
                    }) {
                        continue;
                    }
                    rate
                } else {
                    let Some(points) = w.province_devastation(id).filter(|n| *n > Money::ZERO)
                    else {
                        continue;
                    };
                    i64::try_from((Money::from(rate) * points / Money::from(100)).round()).unwrap()
                };
                let detail = w.province_modifier_breakdown(id, key).unwrap();
                let entries: Vec<_> = detail
                    .entries
                    .iter()
                    .filter(|e| e.source == source)
                    .collect();
                let matches = entries
                    .iter()
                    .filter(|e| {
                        e.scope == ModifierScope::Province
                            && e.value == ModifierValue::Permille(expected)
                    })
                    .count();
                out["sample"] = match key {
                    LocalInstitutionSpread => {
                        json!({"province":id,"owner":owner,"matching_entries":matches,"expected":expected,"local_permille":detail.permille_total})
                    }
                    LocalManpowerModifier | LocalSailorsModifier => {
                        json!({"province":id,"owner":owner,"matching_entries":matches,"expected":expected,"manpower":w.province_manpower(id),"port":w.province_sailors(id),"capacity":w.country_manpower(owner).map(|m|m.capacity),"sailors":w.sailors(owner)})
                    }
                    _ => {
                        json!({"province":id,"owner":owner,"controller":p.controller,"matching_entries":matches,"expected":expected,"permille":detail.permille_total,"supply":w.province_supply_limit(id),"tax_cost":w.quote_develop_province(owner,id,augustus_core::DevelopmentKind::Tax).ok()})
                    }
                };
                out["status"] = json!(if entries.len() == matches
                    && matches == usize::from(occupied || siege || expected != 0)
                {
                    "已装配"
                } else {
                    "索引或明细待核"
                });
                break;
            }
            return;
        }
        ("occupied", Modifier(key)) => {
            out["consumer"] = json!("add_local_modifiers → Revenue::tax");
            out["unit"] = json!("permille");
            out["observed"] = json!(rules.occupied_modifiers.get(&key));
            if rules.occupied_modifiers.get(&key).copied() != value {
                out["status"] = json!("普通表待核");
                return;
            }
            for (&id, p) in w.province_entries() {
                let (Some(owner), Some(controller)) = (&p.owner, &p.controller) else {
                    continue;
                };
                if !w.is_city(id) || !w.at_war(owner, controller) {
                    continue;
                }
                let detail = w.province_modifier_breakdown(id, key).unwrap();
                let matches = detail
                    .entries
                    .iter()
                    .filter(|e| {
                        e.scope == ModifierScope::Province
                            && e.source == ModifierSource::Occupied
                            && Some(e.value) == value
                    })
                    .count();
                out["sample"] = json!({"province":id,"owner":owner,"controller":controller,"matching_entries":matches,"annual_tax":w.province_annual_tax(id)});
                out["status"] = json!(if matches == 1 {
                    "已装配"
                } else {
                    "索引或明细待核"
                });
                break;
            }
            return;
        }
        ("base_values", Modifier(key)) | ("peace", Modifier(key)) => {
            let (table, source, scope, consumer) = if block == "peace" {
                (
                    &rules.peace_modifiers,
                    ModifierSource::PeaceStatus,
                    ModifierScope::Country,
                    "wars_of 为空 → collect_politics_country_modifiers",
                )
            } else {
                (
                    &rules.base_modifiers,
                    ModifierSource::BaseRule,
                    ModifierScope::Global,
                    "国家 → collect_country_rule_modifiers",
                )
            };
            out["consumer"] = json!(consumer);
            out["observed"] = json!(table.get(&key));
            if table.get(&key).copied() != value {
                out["status"] = json!("普通表待核");
                return;
            }
            (key, source, scope)
        }
        _ => return,
    };
    let Some(tag) = w.countries().keys().find(|tag| {
        w.is_playable_country(tag) && (block != "peace" || w.wars_of(tag).next().is_none())
    }) else {
        return;
    };
    let detail = w.country_modifier_breakdown(tag, key).unwrap();
    let matches = detail
        .entries
        .iter()
        .filter(|e| e.scope == scope && e.source == source && Some(e.value) == value)
        .count();
    out["sample"] = json!({"country":tag,"matching_entries":matches});
    out["status"] = json!(if matches == 1 {
        "已装配"
    } else {
        "索引或明细待核"
    });
}
