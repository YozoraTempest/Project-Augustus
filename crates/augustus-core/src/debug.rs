// SPDX-License-Identifier: GPL-3.0-only

//! Opt-in session controls, separate from the normal gameplay command dispatcher.

pub mod protocol;

use serde::Serialize;
use serde_json::Value;

pub use crate::MonarchPowerKind as PowerKind;
use crate::{
    EventSink, GameDate, MAX_STABILITY, MIN_STABILITY, ModifierKey, Money, Simulation,
    SimulationEvent, World,
};

pub const MAX_ADVANCE_DAYS: u32 = 3650;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugCommand {
    Event {
        event_id: String,
        target: Option<String>,
    },
    CountryFlag {
        country: Option<String>,
        flag: String,
        set: bool,
    },
    Tag {
        country: String,
    },
    Observe,
    AdvanceDays {
        days: u32,
    },
    SetDate {
        date: GameDate,
    },
    AddCash {
        country: Option<String>,
        amount: Money,
    },
    AddPower {
        country: Option<String>,
        kind: PowerKind,
        amount: i32,
    },
    AddManpower {
        country: Option<String>,
        amount: i64,
    },
    SetStability {
        country: Option<String>,
        value: i8,
    },
    OwnProvince {
        province: u32,
        country: Option<String>,
        with_core: bool,
    },
    AddCore {
        province: u32,
        country: Option<String>,
    },
    RemoveCore {
        province: u32,
        country: String,
    },
    /// An empty attacker represents the current player in console shorthand.
    ForceWar {
        attacker: String,
        defender: String,
    },
    /// An empty country_a represents the current player in console shorthand.
    ForcePeace {
        country_a: String,
        country_b: String,
        white_peace: bool,
    },
    Yesman {
        enabled: bool,
    },
    AddOpinion {
        from: String,
        to: String,
        delta: i32,
    },
    AddAe {
        from: String,
        to: String,
        amount: u32,
    },
    ForceAlliance {
        country_a: String,
        country_b: String,
    },
    Help {
        topic: Option<String>,
    },
    Inspect {
        target: InspectTarget,
    },
    SetAiEnabled {
        enabled: bool,
    },
    SetFogOfWar {
        enabled: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectTarget {
    Country(String),
    Province(u32),
    Army(u32),
    War(u32),
    CountryModifiers { country: String, key: ModifierKey },
    ProvinceModifiers { province: u32, key: ModifierKey },
}

/// The session grants debug access by constructing this context after checking its opt-in flag.
pub struct DebugContext<'a> {
    pub world: &'a mut World,
    pub simulation: &'a mut Simulation,
    pub player: &'a mut Option<String>,
    pub debug_tainted: &'a mut bool,
}

impl<'a> DebugContext<'a> {
    pub fn when_enabled(
        enabled: bool,
        world: &'a mut World,
        simulation: &'a mut Simulation,
        player: &'a mut Option<String>,
        debug_tainted: &'a mut bool,
    ) -> Result<Self, DebugError> {
        if !enabled {
            return Err(DebugError::Disabled);
        }
        world.set_ai_trace_enabled(true);
        Ok(Self {
            world,
            simulation,
            player,
            debug_tainted,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DebugOutcome {
    Applied,
    PlayerChanged {
        country: Option<String>,
    },
    Advanced {
        days: u32,
        date: GameDate,
        event_count: u64,
        events: Vec<SimulationEvent>,
    },
    WarDeclared {
        war_id: u32,
    },
    PeaceSigned {
        truce_until: GameDate,
    },
    Help {
        usage: Vec<&'static str>,
    },
    Inspect {
        data: Value,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "argument", rename_all = "snake_case")]
pub enum DebugError {
    #[error("debug access is disabled")]
    Disabled,
    #[error("invalid command syntax")]
    InvalidSyntax,
    #[error("unknown debug command: {0}")]
    UnknownCommand(String),
    #[error("unknown country: {0}")]
    UnknownCountry(String),
    #[error("unknown province: {0}")]
    UnknownProvince(u32),
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),
    #[error("debug command is not implemented")]
    NotImplemented,
}

impl DebugError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Disabled => "debug.disabled",
            Self::InvalidSyntax => "debug.invalid_syntax",
            Self::UnknownCommand(_) => "debug.unknown_command",
            Self::UnknownCountry(_) => "debug.unknown_country",
            Self::UnknownProvince(_) => "debug.unknown_province",
            Self::InvalidArgument(_) => "debug.invalid_argument",
            Self::NotImplemented => "debug.not_implemented",
        }
    }
}

const USAGE: &[&str] = &[
    "event <event_id> [tag|province_id]",
    "setflag <flag> [country]",
    "clrflag <flag> [country]",
    "tag <country>",
    "observe",
    "advance <days>",
    "date <YYYY.MM.DD>",
    "cash [amount] [country]",
    "adm [amount] [country]",
    "dip [amount] [country]",
    "mil [amount] [country]",
    "manpower [amount] [country]",
    "stability <value> [country]",
    "own <province> [country]",
    "own_core <province> [country]",
    "core <province> [country]",
    "rm_core <province> <country>",
    "war [attacker] <defender>",
    "peace [country_a] <country_b>",
    "yesman <on|off>",
    "add_opinion <from> <to> <delta>",
    "add_ae <from> <to> <amount>",
    "force_alliance <country_a> <country_b>",
    "inspect <country|province|army|war> <id>",
    "inspect modifiers <country|province> <id> <key>",
    "help [command]",
    "ai <on|off>",
    "fog_of_war <on|off>",
];

/// Canonical console commands for prefix completion, sourced from the help grammar.
pub fn console_commands() -> impl Iterator<Item = &'static str> {
    USAGE
        .iter()
        .filter_map(|line| line.split_whitespace().next())
}

fn canonical_command(name: &str) -> &str {
    match name {
        "obs" => "observe",
        "step" => "advance",
        "stab" => "stability",
        "integrate_prov" => "own_core",
        "add_core" => "core",
        "remove_core" => "rm_core",
        "i" => "inspect",
        "?" => "help",
        "force_war" => "war",
        "force_peace" => "peace",
        "set_ai_enabled" => "ai",
        "fow" | "set_fog_of_war" => "fog_of_war",
        _ => name,
    }
}

fn parse<T: std::str::FromStr>(value: &str, argument: &'static str) -> Result<T, DebugError> {
    value
        .parse()
        .map_err(|_| DebugError::InvalidArgument(argument))
}

fn resource_args<T: std::str::FromStr>(
    args: &[&str],
    default: T,
) -> Result<(T, Option<String>), DebugError> {
    Ok(match args {
        [] => (default, None),
        [amount] => (parse(amount, "amount")?, None),
        [amount, country] => (parse(amount, "amount")?, Some((*country).into())),
        _ => return Err(DebugError::InvalidSyntax),
    })
}

pub fn parse_console_line(input: &str) -> Result<DebugCommand, DebugError> {
    use DebugCommand::*;
    let tokens: Vec<_> = input.split_whitespace().collect();
    let Some((name, args)) = tokens.split_first() else {
        return Err(DebugError::InvalidSyntax);
    };
    let name = name.to_ascii_lowercase();
    let name = canonical_command(&name);
    Ok(match (name, args) {
        ("event", [id] | [id, _]) => Event {
            event_id: (*id).into(),
            target: args.get(1).map(|v| (*v).into()),
        },
        ("setflag" | "clrflag", [flag] | [flag, _]) => CountryFlag {
            country: args.get(1).map(|v| (*v).into()),
            flag: (*flag).into(),
            set: name == "setflag",
        },
        ("tag", [country]) => Tag {
            country: (*country).into(),
        },
        ("observe", []) => Observe,
        ("advance", [days]) => AdvanceDays {
            days: parse(days, "days")?,
        },
        ("date", [date]) => {
            let parts: Vec<_> = date.split('.').collect();
            let [year, month, day] = parts[..] else {
                return Err(DebugError::InvalidArgument("date"));
            };
            SetDate {
                date: GameDate::new(
                    parse(year, "date")?,
                    parse(month, "date")?,
                    parse(day, "date")?,
                )
                .ok_or(DebugError::InvalidArgument("date"))?,
            }
        }
        ("cash", args) => {
            let (amount, country) = resource_args(args, Money::from(1000))?;
            AddCash { country, amount }
        }
        ("adm" | "dip" | "mil", args) => {
            let (amount, country) = resource_args(args, 100)?;
            let kind = match name {
                "adm" => PowerKind::Adm,
                "dip" => PowerKind::Dip,
                _ => PowerKind::Mil,
            };
            AddPower {
                country,
                kind,
                amount,
            }
        }
        ("manpower", args) => {
            let (amount, country) = resource_args(args, 5000)?;
            AddManpower { country, amount }
        }
        ("stability", [value] | [value, _]) => SetStability {
            country: args.get(1).map(|tag| (*tag).into()),
            value: parse(value, "stability")?,
        },
        ("own" | "own_core" | "core", [province] | [province, _]) => {
            let province = parse(province, "province")?;
            let country = args.get(1).map(|tag| (*tag).into());
            if name == "core" {
                AddCore { province, country }
            } else {
                OwnProvince {
                    province,
                    country,
                    with_core: name == "own_core",
                }
            }
        }
        ("rm_core", [province, country]) => RemoveCore {
            province: parse(province, "province")?,
            country: (*country).into(),
        },
        ("add_opinion", [from, to, delta]) => AddOpinion {
            from: (*from).into(),
            to: (*to).into(),
            delta: parse(delta, "delta")?,
        },
        ("add_ae", [from, to, amount]) => AddAe {
            from: (*from).into(),
            to: (*to).into(),
            amount: parse(amount, "amount")?,
        },
        ("force_alliance", [country_a, country_b]) => ForceAlliance {
            country_a: (*country_a).into(),
            country_b: (*country_b).into(),
        },
        ("war" | "peace", [right] | [_, right]) => {
            let left = if args.len() == 2 {
                args[0].to_owned()
            } else {
                String::new()
            };
            if name == "war" {
                ForceWar {
                    attacker: left,
                    defender: (*right).into(),
                }
            } else {
                ForcePeace {
                    country_a: left,
                    country_b: (*right).into(),
                    white_peace: true,
                }
            }
        }
        ("help", [] | [_]) => Help {
            topic: args.first().map(|name| (*name).into()),
        },
        ("inspect", args) => Inspect {
            target: parse_inspect(args)?,
        },
        ("ai" | "fog_of_war" | "yesman", [value]) => {
            let enabled = match *value {
                "on" | "true" | "1" => true,
                "off" | "false" | "0" => false,
                _ => return Err(DebugError::InvalidArgument("enabled")),
            };
            match name {
                "ai" => SetAiEnabled { enabled },
                "yesman" => Yesman { enabled },
                _ => SetFogOfWar { enabled },
            }
        }
        _ if USAGE
            .iter()
            .any(|usage| usage.split_whitespace().next() == Some(name)) =>
        {
            return Err(DebugError::InvalidSyntax);
        }
        _ => return Err(DebugError::UnknownCommand(name.into())),
    })
}

fn parse_inspect(args: &[&str]) -> Result<InspectTarget, DebugError> {
    use InspectTarget::*;
    let key = |name: &str| {
        serde_json::from_value(Value::String(name.into()))
            .map_err(|_| DebugError::InvalidArgument("modifier_key"))
    };
    Ok(match args {
        ["country", tag] => Country((*tag).into()),
        ["province" | "prov", id] => Province(parse(id, "province")?),
        ["army", id] => Army(parse(id, "army")?),
        ["war", id] => War(parse(id, "war")?),
        ["modifiers", "country", tag, name] => CountryModifiers {
            country: (*tag).into(),
            key: key(name)?,
        },
        ["modifiers", "province" | "prov", id, name] => ProvinceModifiers {
            province: parse(id, "province")?,
            key: key(name)?,
        },
        _ => return Err(DebugError::InvalidSyntax),
    })
}

pub fn execute_debug(
    ctx: &mut DebugContext<'_>,
    cmd: DebugCommand,
) -> Result<DebugOutcome, DebugError> {
    use crate::DirtyDomains as D;
    use DebugCommand::*;
    let date = ctx.simulation.clock().date();
    let world = &mut *ctx.world;
    let player = ctx.player.as_deref();
    let country = |world: &World, explicit: Option<&str>| {
        let tag = explicit
            .or(player)
            .ok_or(DebugError::InvalidArgument("no_player"))?;
        world
            .country(tag)
            .map(|_| tag.to_owned())
            .ok_or_else(|| DebugError::UnknownCountry(tag.into()))
    };
    let land = |world: &World, id| {
        world.province(id).ok_or(DebugError::UnknownProvince(id))?;
        world
            .is_active_land(id)
            .then_some(())
            .ok_or(DebugError::InvalidArgument("active_land"))
    };
    let outcome = match cmd {
        Event { event_id, target } => {
            let province = target.as_ref().and_then(|v| v.parse::<u32>().ok());
            let tag = if let Some(id) = province {
                land(world, id)?;
                world
                    .province_owner(id)
                    .ok_or(DebugError::InvalidArgument("owner"))?
                    .tag()
                    .to_owned()
            } else {
                country(world, target.as_deref())?
            };
            world
                .debug_event(&event_id, &tag, province, date)
                .map_err(|e| DebugError::InvalidArgument(e.error_code()))?;
            DebugOutcome::Applied
        }
        CountryFlag {
            country: tag,
            flag,
            set,
        } => {
            let tag = country(world, tag.as_deref())?;
            let effect = if set {
                crate::script::EffectStmt::SetCountryFlag(flag)
            } else {
                crate::script::EffectStmt::ClrCountryFlag(flag)
            };
            world
                .script_change(
                    &crate::script::ScopeContext::country(&tag),
                    &effect,
                    date,
                    None,
                )
                .map_err(|e| DebugError::InvalidArgument(e.error_code()))?;
            world.reconcile_faith_focus_gates(&tag, date, None, None);
            DebugOutcome::Applied
        }
        Tag { country: tag } => {
            let tag = country(world, Some(&tag))?;
            if ctx.player.as_deref() != Some(&tag) {
                world.change_log.mark(D::CLOCK);
            }
            world.track_player_visibility(Some(&tag));
            world.set_local_control(Some(&tag));
            *ctx.player = Some(tag);
            return Ok(DebugOutcome::PlayerChanged {
                country: ctx.player.clone(),
            });
        }
        Observe => {
            if ctx.player.take().is_some() {
                world.change_log.mark(D::CLOCK);
            }
            world.set_local_control(None);
            world.track_player_visibility(None);
            return Ok(DebugOutcome::PlayerChanged { country: None });
        }
        AdvanceDays { days } if days <= MAX_ADVANCE_DAYS => return Ok(advance(ctx, days)),
        AdvanceDays { .. } => return Err(DebugError::InvalidArgument("days")),
        SetDate { date: target } => {
            let days = u32::try_from(date.days_until(target))
                .ok()
                .filter(|days| (1..=MAX_ADVANCE_DAYS).contains(days))
                .ok_or(DebugError::InvalidArgument("date"))?;
            return Ok(advance(ctx, days));
        }
        Help { topic } => {
            let normalized = topic.as_ref().map(|name| name.to_ascii_lowercase());
            let usage: Vec<_> = USAGE
                .iter()
                .copied()
                .filter(|line| {
                    normalized.as_deref().is_none_or(|topic| {
                        line.split_whitespace().next() == Some(canonical_command(topic))
                    })
                })
                .collect();
            if usage.is_empty() {
                return Err(DebugError::UnknownCommand(topic.unwrap()));
            }
            return Ok(DebugOutcome::Help { usage });
        }
        Inspect { target } => return inspect(world, target),
        SetAiEnabled { .. } | SetFogOfWar { .. } => return Err(DebugError::NotImplemented),
        AddCash {
            country: tag,
            amount,
        } => {
            let tag = country(world, tag.as_deref())?;
            let finances = &mut world.country_mut(&tag).unwrap().finances;
            finances
                .treasury()
                .checked_add(amount)
                .ok_or(DebugError::InvalidArgument("amount"))?;
            if amount != Money::ZERO {
                finances.refund(amount);
                world.change_log.country(D::TREASURY, &tag);
            }
            DebugOutcome::Applied
        }
        AddPower {
            country: tag,
            kind,
            amount,
        } => {
            let tag = country(world, tag.as_deref())?;
            let pool = &mut world.country_mut(&tag).unwrap().monarch_power;
            let cap = i64::from(pool.cap);
            let points = pool.points_mut(kind);
            let next = (i64::from(*points) + i64::from(amount)).clamp(0, cap) as u32;
            if *points != next {
                *points = next;
                world.change_log.country(D::MONARCH_PWR, &tag);
            }
            DebugOutcome::Applied
        }
        AddManpower {
            country: tag,
            amount,
        } => {
            let tag = country(world, tag.as_deref())?;
            let capacity = world.country_manpower(&tag).unwrap().capacity;
            let pool = world.country_mut(&tag).unwrap().manpower.as_mut().unwrap();
            let next = (i128::from(pool.available) + i128::from(amount))
                .clamp(0, i128::from(capacity)) as u64;
            if pool.available != next {
                pool.available = next;
                world.change_log.country(D::MANPOWER, &tag);
            }
            DebugOutcome::Applied
        }
        SetStability {
            country: tag,
            value,
        } => {
            if !(MIN_STABILITY..=MAX_STABILITY).contains(&value) {
                return Err(DebugError::InvalidArgument("stability"));
            }
            let tag = country(world, tag.as_deref())?;
            let country = world.country_mut(&tag).unwrap();
            if country.stability != value {
                country.stability = value;
                world
                    .change_log
                    .country(D::MONARCH_PWR | D::TREASURY | D::MODIFIERS, &tag);
            }
            DebugOutcome::Applied
        }
        OwnProvince {
            province,
            country: tag,
            with_core,
        } => {
            land(world, province)?;
            if world
                .province(province)
                .unwrap()
                .development
                .total()
                .is_none()
            {
                return Err(DebugError::InvalidArgument("missing_development"));
            }
            let tag = country(world, tag.as_deref())?;
            world.transfer_debug_province(province, &tag, with_core, date, None);
            DebugOutcome::Applied
        }
        AddCore {
            province,
            country: tag,
        } => {
            land(world, province)?;
            let tag = country(world, tag.as_deref())?;
            world.set_province_core(province, &tag, true);
            DebugOutcome::Applied
        }
        RemoveCore {
            province,
            country: tag,
        } => {
            land(world, province)?;
            let tag = country(world, Some(&tag))?;
            world.set_province_core(province, &tag, false);
            world.reconcile_parliament(&tag, date, None, None);
            DebugOutcome::Applied
        }
        ForceWar { attacker, defender } => {
            let attacker = country(world, (!attacker.is_empty()).then_some(attacker.as_str()))?;
            let defender = country(world, Some(&defender))?;
            DebugOutcome::WarDeclared {
                war_id: world
                    .force_war(&attacker, &defender, date)
                    .map_err(|error| DebugError::InvalidArgument(error.error_code()))?,
            }
        }
        Yesman { enabled } => {
            world.set_yesman(enabled);
            world.change_log.mark(D::DIPLOMACY);
            DebugOutcome::Applied
        }
        AddOpinion { from, to, delta } => {
            let from = country(world, Some(&from))?;
            let to = country(world, Some(&to))?;
            if from == to {
                return Err(DebugError::InvalidArgument("to"));
            }
            world.diplomacy.add_opinion_modifier(
                &from,
                &to,
                crate::OpinionModifier {
                    kind: crate::OpinionModifierKind::ImprovedRelations,
                    value_milli: delta.saturating_mul(1_000),
                    yearly_decay_milli: 0,
                    max_abs_milli: 200_000,
                },
            );
            world.change_log.country(D::DIPLOMACY, &from);
            world.change_log.country(D::DIPLOMACY, &to);
            DebugOutcome::Applied
        }
        AddAe { from, to, amount } => {
            let from = country(world, Some(&from))?;
            let to = country(world, Some(&to))?;
            if from == to {
                return Err(DebugError::InvalidArgument("to"));
            }
            let amount =
                i32::try_from(amount).map_err(|_| DebugError::InvalidArgument("amount"))?;
            let amount = amount
                .saturating_mul(1_000)
                .min(crate::diplomacy::MAX_AE_MILLI);
            world.apply_aggressive_expansion_debug(&from, &to, amount);
            DebugOutcome::Applied
        }
        ForceAlliance {
            country_a,
            country_b,
        } => {
            let left = country(world, Some(&country_a))?;
            let right = country(world, Some(&country_b))?;
            if left == right {
                return Err(DebugError::InvalidArgument("country_b"));
            }
            world.diplomacy.add_alliance(&left, &right);
            world
                .change_log
                .country(D::DIPLOMACY | D::MONARCH_PWR, &left);
            world
                .change_log
                .country(D::DIPLOMACY | D::MONARCH_PWR, &right);
            DebugOutcome::Applied
        }
        ForcePeace {
            country_a,
            country_b,
            white_peace: true,
        } => {
            let left = country(world, (!country_a.is_empty()).then_some(country_a.as_str()))?;
            let right = country(world, Some(&country_b))?;
            DebugOutcome::PeaceSigned {
                truce_until: world
                    .force_white_peace(&left, &right, date)
                    .map_err(|error| DebugError::InvalidArgument(error.error_code()))?,
            }
        }
        ForcePeace {
            white_peace: false, ..
        } => return Err(DebugError::NotImplemented),
    };
    world.reconcile_landless_spies(date);
    world.refresh_player_visibility();
    *ctx.debug_tainted = true;
    Ok(outcome)
}

fn advance(ctx: &mut DebugContext<'_>, days: u32) -> DebugOutcome {
    let mut sink = EventSink::default();
    let days = ctx
        .simulation
        .advance_debug_days(ctx.world, days, ctx.player.as_deref(), &mut sink)
        .days;
    DebugOutcome::Advanced {
        days,
        date: ctx.simulation.clock().date(),
        event_count: sink.latest_seq(),
        events: sink.into_events(),
    }
}

fn inspect(world: &World, target: InspectTarget) -> Result<DebugOutcome, DebugError> {
    fn value(data: impl Serialize) -> Result<Value, DebugError> {
        serde_json::to_value(data).map_err(|_| DebugError::InvalidArgument("inspection"))
    }
    use InspectTarget::*;
    let data = match target {
        Country(tag) => value(
            world
                .country(&tag)
                .ok_or_else(|| DebugError::UnknownCountry(tag.clone()))?,
        ),
        Province(id) => value(world.province(id).ok_or(DebugError::UnknownProvince(id))?),
        Army(id) => value(
            world
                .army_rows()
                .get(&id)
                .ok_or(DebugError::InvalidArgument("army"))?,
        ),
        War(id) => value(world.war(id).ok_or(DebugError::InvalidArgument("war"))?),
        CountryModifiers { country, key } => value(
            world
                .country_modifier_breakdown(&country, key)
                .ok_or(DebugError::UnknownCountry(country))?,
        ),
        ProvinceModifiers { province, key } => value(
            world
                .province_modifier_breakdown(province, key)
                .ok_or(DebugError::UnknownProvince(province))?,
        ),
    }?;
    Ok(DebugOutcome::Inspect { data })
}
