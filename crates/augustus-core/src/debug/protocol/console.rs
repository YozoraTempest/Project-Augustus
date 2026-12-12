// SPDX-License-Identifier: GPL-3.0-only

use crate::Money;
use crate::debug::{DebugCommand, DebugError, InspectTarget, PowerKind, parse_console_line};
use serde_json::{Map, Value};

use super::command_args::Args;
use super::{Result, debug_failure};

/// Structured names and fields mirror the core DebugCommand variants.
pub fn decode(kind: &str, values: &Map<String, Value>) -> Result<DebugCommand> {
    use DebugCommand::*;
    let args = Args::new(values, "debug.invalid_argument");
    let country = || args.optional::<String>("country");
    let province = || args.required::<u32>("province");
    Ok(match kind {
        "event" => Event {
            event_id: args.required("event_id")?,
            target: args
                .optional("target")?
                .or(country()?)
                .or(args.optional::<u32>("province")?.map(|p| p.to_string())),
        },
        "setflag" | "clrflag" => CountryFlag {
            country: country()?,
            flag: args.required("flag")?,
            set: kind == "setflag",
        },
        "tag" => Tag {
            country: args.required("country")?,
        },
        "observe" => Observe,
        "advance_days" => AdvanceDays {
            days: args.required("days")?,
        },
        "set_date" => {
            let date = args.required::<String>("date")?;
            if date.split_whitespace().count() != 1 {
                return Err(args.invalid("date"));
            }
            return parse_console_line(&format!("date {date}")).map_err(debug_failure);
        }
        "add_cash" => AddCash {
            country: country()?,
            amount: args.required::<Money>("amount")?,
        },
        "add_power" => AddPower {
            country: country()?,
            kind: match args.required::<String>("kind")?.as_str() {
                "adm" => PowerKind::Adm,
                "dip" => PowerKind::Dip,
                "mil" => PowerKind::Mil,
                _ => return Err(args.invalid("kind")),
            },
            amount: args.required("amount")?,
        },
        "add_manpower" => AddManpower {
            country: country()?,
            amount: args.required("amount")?,
        },
        "set_stability" => SetStability {
            country: country()?,
            value: args.required("value")?,
        },
        "own_province" => OwnProvince {
            province: province()?,
            country: country()?,
            with_core: args.optional("with_core")?.unwrap_or(false),
        },
        "add_core" => AddCore {
            province: province()?,
            country: country()?,
        },
        "remove_core" => RemoveCore {
            province: province()?,
            country: args.required("country")?,
        },
        "force_war" => ForceWar {
            attacker: args.optional("attacker")?.unwrap_or_default(),
            defender: args.required("defender")?,
        },
        "force_peace" => ForcePeace {
            country_a: args.optional("country_a")?.unwrap_or_default(),
            country_b: args.required("country_b")?,
            white_peace: args.optional("white_peace")?.unwrap_or(true),
        },
        "yesman" => Yesman {
            enabled: args.required("enabled")?,
        },
        "add_opinion" => AddOpinion {
            from: args.required("from")?,
            to: args.required("to")?,
            delta: args.required("delta")?,
        },
        "add_ae" => AddAe {
            from: args.required("from")?,
            to: args.required("to")?,
            amount: args.required("amount")?,
        },
        "force_alliance" => ForceAlliance {
            country_a: args.required("country_a")?,
            country_b: args.required("country_b")?,
        },
        "help" => Help {
            topic: args.optional("topic")?,
        },
        "inspect" => Inspect {
            target: match args.required::<String>("target")?.as_str() {
                "country" => InspectTarget::Country(args.required("country")?),
                "province" => InspectTarget::Province(province()?),
                "army" => InspectTarget::Army(args.required("id")?),
                "war" => InspectTarget::War(args.required("id")?),
                "country_modifiers" => InspectTarget::CountryModifiers {
                    country: args.required("country")?,
                    key: args.required("key")?,
                },
                "province_modifiers" => InspectTarget::ProvinceModifiers {
                    province: province()?,
                    key: args.required("key")?,
                },
                _ => return Err(args.invalid("target")),
            },
        },
        "set_ai_enabled" => SetAiEnabled {
            enabled: args.required("enabled")?,
        },
        "set_fog_of_war" => SetFogOfWar {
            enabled: args.required("enabled")?,
        },
        _ => return Err(debug_failure(DebugError::UnknownCommand(kind.into()))),
    })
}
