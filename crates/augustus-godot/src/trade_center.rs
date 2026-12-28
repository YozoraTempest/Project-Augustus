// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{ConstructionError, GameDate, Money, TradeCenterModifier, TradeCenterTier};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::text_role::Role;
use crate::tooltip::{eu4_text, modifier_value_text};

pub(crate) fn append(
    info: &mut VarDictionary,
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) {
    let state = world.state();
    let level = state.trade_center_level(id);
    if level == 0 {
        return;
    }
    let coastal = state.port_sea(id).is_some();
    let upgrade = player.map(|tag| state.quote_trade_center(tag, id, true, date));
    let downgrade = player.map(|tag| state.quote_trade_center(tag, id, false, date));
    let mut lines = Vec::new();
    if let Some(tier) = state.trade_center_tier(id, level) {
        let name = world.display_name(&tier.id);
        let title = eu4_text(
            world,
            "COT_DESCRIPTION_SHORT",
            &[
                ("NAME", &name),
                ("LEVEL", &level.to_string()),
                (
                    "TYPE",
                    &world.display_name(if coastal { "COT_COASTAL" } else { "COT_INLAND" }),
                ),
            ],
        )
        .unwrap_or_else(|| Role::Highlight.paint(&name));
        let description = world
            .loaded_text(&format!("{}_desc", tier.id))
            .unwrap_or("");
        let effects = effects(world, tier);
        lines.push(title);
        if let Some(details) = eu4_text(
            world,
            "COT_DESCRIPTION",
            &[
                ("NAME", &name),
                ("DESCRIPTION", description),
                ("MODIFIERS", &effects),
            ],
        ) {
            lines.push(details);
        }
        for (up, quote) in [(false, &downgrade), (true, &upgrade)] {
            let Some(quote) = quote else { continue };
            match quote {
                Ok(quote) => {
                    let Some(target) = state.trade_center_tier(id, quote.level) else {
                        continue;
                    };
                    let name = world.display_name(&target.id);
                    let (key, cost) = if up {
                        ("COT_CLICK_TO_UPGRADE", quote.cost.normalize().to_string())
                    } else {
                        (
                            "COT_RIGHT_CLICK_TO_DOWNGRADE",
                            format!("{:.2}", Money::new(i64::from(quote.prestige_milli), 3)),
                        )
                    };
                    if let Some(text) = eu4_text(world, key, &[("NAME", &name), ("COST", &cost)]) {
                        lines.push(text);
                    }
                }
                Err(ConstructionError::TradeCenter { reason }) => {
                    let target = level
                        .checked_add(1)
                        .and_then(|next| state.trade_center_tier(id, next));
                    let target_name = target
                        .map(|next| world.display_name(&next.id))
                        .unwrap_or_default();
                    let needed = target.map_or(0, |next| next.development);
                    let development = state
                        .province(id)
                        .and_then(|p| p.development.total())
                        .unwrap_or(0);
                    let centers = player
                        .filter(|_| *reason == "COT_MAX_LEVEL_IN_COUNTRY")
                        .map_or(0, |tag| state.top_trade_center_count(tag));
                    let area = state
                        .trade_center_area(id)
                        .map(|key| world.display_name(key))
                        .unwrap_or_default();
                    if let Some(text) = eu4_text(
                        world,
                        reason,
                        &[
                            ("UPGRADE_NAME", &target_name),
                            ("NEED", &needed.to_string()),
                            ("CURR", &development.to_string()),
                            ("NUM_CENTERS", &centers.to_string()),
                            ("STATE", &area),
                        ],
                    ) && !lines.contains(&text)
                    {
                        lines.push(text);
                    }
                }
                Err(_) => {}
            }
        }
        let funds = match &upgrade {
            Some(Err(ConstructionError::InsufficientFunds { cost, available })) => {
                Some((*cost, *available))
            }
            Some(Err(ConstructionError::TradeCenter {
                reason: "COT_NOT_ENOUGH_DEVELOPMENT",
            })) => {
                let target = level
                    .checked_add(1)
                    .and_then(|next| state.trade_center_tier(id, next));
                target
                    .and_then(|tier| state.trade_center_upgrade_cost(id, tier))
                    .zip(
                        player
                            .and_then(|tag| state.country(tag))
                            .map(|c| c.finances.treasury()),
                    )
            }
            _ => None,
        };
        if let Some((cost, available)) = funds.filter(|(cost, available)| available < cost) {
            lines.extend(eu4_text(
                world,
                "COT_NOT_ENOUGH_MONEY",
                &[
                    ("REQUIRED", &format!("{cost:.2}")),
                    ("AVAILABLE", &format!("{available:.2}")),
                ],
            ));
        }
    }
    let tooltip = lines
        .iter()
        .map(|line| line.trim())
        .collect::<Vec<_>>()
        .join("\n\n");
    info.set(
        "trade_center",
        &vdict! {
            "level" => i64::from(level),
            "coastal" => coastal,
            "can_upgrade" => upgrade.is_some_and(|q| q.is_ok()),
            "can_downgrade" => downgrade.is_some_and(|q| q.is_ok()),
            "tooltip" => tooltip.as_str(),
        },
    );
}

fn effects(world: &OpeningWorld, tier: &TradeCenterTier) -> String {
    [
        ("COT_PROVINCE_MODIFIER", &tier.province),
        ("COT_STATE_MODIFIER", &tier.area),
        ("COT_GLOBAL_MODIFIER", &tier.country),
    ]
    .into_iter()
    .filter_map(|(key, group)| {
        let lines: Vec<_> = group
            .iter()
            .filter_map(|modifier| {
                let label = effect_label(world, modifier)?;
                let value = if let Some((key, effect)) = modifier.effect {
                    modifier_value_text(key, effect)
                } else {
                    match modifier.key.as_str() {
                        "allowed_num_of_buildings" => {
                            Role::compare(modifier.amount, Money::ZERO, false, Role::Highlight)
                                .paint(format_args!("{:+}", modifier.amount))
                        }
                        "navy_tradition_decay" => {
                            Role::compare(modifier.amount, Money::ZERO, true, Role::Highlight)
                                .paint(format_args!(
                                    "{:+}%",
                                    (modifier.amount * Money::from(100)).normalize()
                                ))
                        }
                        _ => return None,
                    }
                };
                Some(format!("{label}: {value}"))
            })
            .collect();
        (!lines.is_empty())
            .then(|| eu4_text(world, key, &[("MODIFIER", &lines.join("\n"))]))
            .flatten()
    })
    .collect::<Vec<_>>()
    .join("\n")
}

fn effect_label<'a>(world: &'a OpeningWorld, modifier: &TradeCenterModifier) -> Option<&'a str> {
    let key = match modifier.key.as_str() {
        "province_trade_power_value" => "TRADE_POWER",
        "local_development_cost" => "LOCAL_DEVELOPMENT_COST",
        "local_manpower_modifier" => "LOCAL_MANPOWER",
        "local_sailors_modifier" => "LOCAL_SAILORS",
        "allowed_num_of_buildings" => "MODIFIER_ALLOWED_NUM_OF_BUILDINGS",
        "navy_tradition_decay" => "YEARLY_NAVY_TRADITION_DECAY",
        _ => modifier
            .effect
            .and_then(|(key, _)| crate::tooltip::modifier_key(key))?,
    };
    crate::tooltip::english(world, key)
}
