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
        Tag { country: tag } => {
            let tag = country(world, Some(&tag))?;
            if ctx.player.as_deref() != Some(&tag) {
                world.change_log.mark(D::CLOCK);
            }
            world.track_player_visibility(Some(&tag));
            *ctx.player = Some(tag);
            return Ok(DebugOutcome::PlayerChanged {
                country: ctx.player.clone(),
            });
        }
        Observe => {
            if ctx.player.take().is_some() {
                world.change_log.mark(D::CLOCK);
            }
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
            world.transfer_debug_province(province, &tag, with_core, date);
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
                .armies()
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::save::codec_tests::rules;
    use crate::{
        BuildingDefinition, Country, Development, Province, ProvinceKind, SAVE_SCHEMA_VERSION,
        SaveCodec, SaveEnvelope, SavedGame,
    };
    use std::collections::BTreeMap;

    pub(crate) fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    pub(crate) fn world() -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        aaa.monarch_power.adm = 300;
        aaa.finances.refund(Money::from(500));
        let mut bbb = Country::new("BBB");
        bbb.capital = Some(2);
        let land = |tag: &str| {
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = Some(tag.into());
            province.controller = Some(tag.into());
            province.development = Development {
                tax: Some(3),
                production: Some(3),
                manpower: Some(3),
            };
            province
        };
        World::new(
            [aaa, bbb],
            BTreeMap::from([
                (1, land("AAA")),
                (2, land("BBB")),
                (3, land("BBB")),
                (4, land("AAA")),
                (5, land("BBB")),
                (6, Province::new(ProvinceKind::Sea)),
                (7, Province::new(ProvinceKind::Land)),
            ]),
            1..=7,
            [BuildingDefinition {
                id: "workshop".into(),
                cost: Money::from(10),
                months: 1,
                tax_modifier: Money::ZERO,
                local_production_efficiency: Money::ZERO,
                land_forcelimit: Money::ZERO,
                local_regiment_cost: Money::ZERO,
                regiment_recruit_speed: Money::ZERO,
                fort_level: 0,
                replaces: None,
                constructible: true,
            }],
            rules(),
            [],
        )
        .unwrap()
    }

    pub(crate) struct Game {
        pub world: World,
        pub sim: Simulation,
        pub player: Option<String>,
        pub tainted: bool,
    }

    impl Game {
        pub(crate) fn new() -> Self {
            Self {
                world: world(),
                sim: Simulation::new(date()),
                player: Some("AAA".into()),
                tainted: false,
            }
        }
        pub(crate) fn exec(&mut self, line: &str) -> Result<DebugOutcome, DebugError> {
            let mut ctx = DebugContext::when_enabled(
                true,
                &mut self.world,
                &mut self.sim,
                &mut self.player,
                &mut self.tainted,
            )?;
            execute_debug(&mut ctx, parse_console_line(line)?)
        }
    }

    macro_rules! parses {
        ($name:ident, $command:literal, $expected:expr) => {
            #[test]
            fn $name() {
                assert_eq!(parse_console_line($command).unwrap(), $expected);
            }
        };
    }
    use DebugCommand::*;
    parses!(
        parses_tag,
        " tag BBB ",
        Tag {
            country: "BBB".into()
        }
    );
    parses!(parses_obs, "obs", Observe);
    parses!(parses_step, "step 3650", AdvanceDays { days: 3650 });
    parses!(
        parses_date,
        "date 1444.12.01",
        SetDate {
            date: GameDate::new(1444, 12, 1).unwrap()
        }
    );
    parses!(
        parses_default_cash,
        "cash",
        AddCash {
            country: None,
            amount: Money::from(1000)
        }
    );
    parses!(
        parses_decimal_cash,
        "cash -1.25 BBB",
        AddCash {
            country: Some("BBB".into()),
            amount: Money::new(-125, 2)
        }
    );
    parses!(
        parses_adm,
        "adm",
        AddPower {
            country: None,
            kind: PowerKind::Adm,
            amount: 100
        }
    );
    parses!(
        parses_dip,
        "dip -5 BBB",
        AddPower {
            country: Some("BBB".into()),
            kind: PowerKind::Dip,
            amount: -5
        }
    );
    parses!(
        parses_mil,
        "mil +5",
        AddPower {
            country: None,
            kind: PowerKind::Mil,
            amount: 5
        }
    );
    parses!(
        parses_default_manpower,
        "manpower",
        AddManpower {
            country: None,
            amount: 5000
        }
    );
    parses!(
        parses_stability,
        "stab -3",
        SetStability {
            country: None,
            value: -3
        }
    );
    parses!(
        parses_own,
        "own 2",
        OwnProvince {
            province: 2,
            country: None,
            with_core: false
        }
    );
    parses!(
        parses_integrate,
        "integrate_prov 2 BBB",
        OwnProvince {
            province: 2,
            country: Some("BBB".into()),
            with_core: true
        }
    );
    parses!(
        parses_add_core,
        "add_core 1 BBB",
        AddCore {
            province: 1,
            country: Some("BBB".into())
        }
    );
    parses!(
        parses_rm_core,
        "rm_core 1 BBB",
        RemoveCore {
            province: 1,
            country: "BBB".into()
        }
    );
    parses!(
        parses_war_shorthand,
        "war BBB",
        ForceWar {
            attacker: String::new(),
            defender: "BBB".into()
        }
    );
    parses!(
        parses_peace,
        "peace AAA BBB",
        ForcePeace {
            country_a: "AAA".into(),
            country_b: "BBB".into(),
            white_peace: true
        }
    );
    parses!(
        parses_help,
        "? obs",
        Help {
            topic: Some("obs".into())
        }
    );
    parses!(
        parses_inspect_prov,
        "i prov 1",
        Inspect {
            target: InspectTarget::Province(1)
        }
    );
    parses!(
        parses_inspect_modifiers,
        "inspect modifiers country BBB garrison_size_modifier",
        Inspect {
            target: InspectTarget::CountryModifiers {
                country: "BBB".into(),
                key: ModifierKey::GarrisonSizeModifier
            }
        }
    );
    parses!(
        parses_ai,
        "set_ai_enabled off",
        SetAiEnabled { enabled: false }
    );
    parses!(parses_fog, "fow on", SetFogOfWar { enabled: true });
    parses!(parses_yesman, "yesman on", Yesman { enabled: true });

    #[test]
    fn debug_context_enables_peace_ai_trace() {
        let mut game = Game::new();
        assert!(!game.world.ai_trace_enabled());
        game.exec("help").unwrap();
        assert!(game.world.ai_trace_enabled());
    }

    #[test]
    fn diplomacy_debug_commands_change_state() {
        let mut game = Game::new();
        let before = game.world.opinion_milli("AAA", "BBB").unwrap();
        game.exec("add_opinion AAA BBB 20").unwrap();
        assert_eq!(
            game.world.opinion_milli("AAA", "BBB"),
            Some(before + 20_000)
        );
        game.exec("add_ae AAA BBB 50").unwrap();
        assert_eq!(
            game.world
                .diplomacy()
                .aggressive_expansion_milli("AAA", "BBB"),
            50_000
        );
        game.exec("add_ae AAA BBB 2147483647").unwrap();
        assert_eq!(
            game.world
                .diplomacy()
                .aggressive_expansion_milli("AAA", "BBB"),
            crate::diplomacy::MAX_AE_MILLI
        );
        assert!(game.exec("force_alliance AAA AAA").is_err());
        game.exec("force_alliance AAA BBB").unwrap();
        assert!(game.world.diplomacy().allied("AAA", "BBB"));
        assert!(game.tainted);
    }

    #[test]
    fn diplomacy_debug_rejects_self_without_changing_save() {
        let mut game = Game::new();
        let encode = |game: &Game| {
            SaveCodec::encode_json(&SaveEnvelope {
                debug_tainted: game.tainted,
                schema_version: SAVE_SCHEMA_VERSION,
                module_id: "test".into(),
                content_root: "test".into(),
                opening_date: date(),
                game: SavedGame::capture(&game.world, &game.sim, "AAA"),
            })
            .unwrap()
        };
        let before = encode(&game);
        for line in ["add_opinion AAA AAA 20", "add_ae AAA AAA 50"] {
            assert_eq!(
                game.exec(line).unwrap_err(),
                DebugError::InvalidArgument("to")
            );
        }
        let after = encode(&game);
        assert_eq!(after, before);
        let loaded = SaveCodec::decode_json(&after).unwrap();
        loaded.game.restore(&world()).unwrap();
    }

    #[test]
    fn yesman_forces_diplomatic_quote_and_command() {
        let mut game = Game::new();
        let quote = |game: &Game| {
            game.world.quote_diplomatic_action(
                "AAA",
                "BBB",
                crate::DiplomaticAction::OfferAlliance,
                date(),
            )
        };
        assert!(!game.world.yesman_enabled());
        let normal = quote(&game);
        assert!(normal.allowed && !normal.accepted);
        game.exec("yesman on").unwrap();
        let forced = quote(&game);
        assert!(forced.allowed && forced.accepted);
        assert_eq!(forced.score, normal.score + 1_000);
        game.exec("yesman off").unwrap();
        assert_eq!(quote(&game), normal);

        game.exec("yesman on").unwrap();
        assert_eq!(
            game.world.execute(
                crate::Command::OfferAlliance {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                date(),
            ),
            Ok(crate::CommandOutcome::Applied)
        );
        assert!(game.world.diplomacy().allied("AAA", "BBB"));
    }

    #[test]
    fn yesman_is_runtime_only_and_resets_when_loading_a_save() {
        let mut game = Game::new();
        game.exec("yesman on").unwrap();
        assert!(game.world.yesman_enabled());
        game.exec("yesman off").unwrap();
        assert!(!game.world.yesman_enabled());
        game.exec("yesman on").unwrap();
        let saved = SavedGame::capture(&game.world, &game.sim, "AAA");
        let restored = saved.restore(&game.world).unwrap();
        assert!(!restored.world.yesman_enabled());
    }

    #[test]
    fn errors_distinguish_syntax_command_and_argument() {
        for input in ["", "tag", "observe BBB", "cash 1 AAA BBB", "rm_core 1", "i"] {
            assert_eq!(
                parse_console_line(input).unwrap_err().error_code(),
                "debug.invalid_syntax",
                "{input}"
            );
        }
        for input in [
            "date 1444.2.30",
            "cash pennies",
            "advance -1",
            "ai never",
            "own three",
        ] {
            assert_eq!(
                parse_console_line(input).unwrap_err().error_code(),
                "debug.invalid_argument",
                "{input}"
            );
        }
        assert_eq!(
            parse_console_line("unknown").unwrap_err().error_code(),
            "debug.unknown_command"
        );
    }

    #[test]
    fn disabled_session_cannot_acquire_debug_context() {
        let mut game = Game::new();
        assert!(matches!(
            DebugContext::when_enabled(
                false,
                &mut game.world,
                &mut game.sim,
                &mut game.player,
                &mut game.tainted
            ),
            Err(DebugError::Disabled)
        ));
    }

    #[test]
    fn write_commands_taint_only_after_success() {
        for line in [
            "cash",
            "adm",
            "dip",
            "mil",
            "manpower",
            "stab -2",
            "own 3",
            "own_core 3",
            "core 4",
            "rm_core 1 AAA",
            "war BBB",
        ] {
            let mut game = Game::new();
            game.exec(line).unwrap();
            assert!(game.tainted, "{line}");
        }
        let mut game = Game::new();
        assert!(game.exec("cash 1 ZZZ").is_err());
        assert!(game.exec("peace BBB").is_err());
        assert!(game.exec("own 999").is_err());
        assert!(game.exec("own 6").is_err());
        assert_eq!(
            game.exec("own_core 7").unwrap_err(),
            DebugError::InvalidArgument("missing_development")
        );
        assert!(game.exec("stab 4").is_err());
        assert!(!game.tainted);
    }

    #[test]
    fn spend_and_clamp_resources() {
        let mut game = Game::new();
        game.exec("cash -500.25").unwrap();
        assert_eq!(
            game.world.country("AAA").unwrap().finances.treasury(),
            Money::new(-25, 2)
        );
        game.exec("adm 2147483647").unwrap();
        let pool = &game.world.country("AAA").unwrap().monarch_power;
        assert_eq!(pool.adm, pool.cap);
        game.exec("adm -2147483648").unwrap();
        assert_eq!(game.world.country("AAA").unwrap().monarch_power.adm, 0);
        game.exec("manpower -9223372036854775808").unwrap();
        assert_eq!(game.world.country_manpower("AAA").unwrap().available, 0);
        game.exec("manpower 9223372036854775807").unwrap();
        let manpower = game.world.country_manpower("AAA").unwrap();
        assert_eq!(manpower.available, manpower.capacity);
        game.exec("stability -3 BBB").unwrap();
        assert_eq!(game.world.country("BBB").unwrap().stability, -3);
    }

    #[test]
    fn read_only_commands_serialize_and_keep_the_save_clean() {
        let mut game = Game::new();
        for line in [
            "tag BBB",
            "observe",
            "help",
            "? obs",
            "i country BBB",
            "inspect province 1",
            "inspect modifiers province 1 local_tax_modifier",
            "advance 1",
            "date 1444.11.13",
        ] {
            let payload = serde_json::to_value(game.exec(line).unwrap()).unwrap();
            assert!(payload["type"].is_string(), "{line}");
        }
        for line in ["ai off", "fow on"] {
            assert_eq!(game.exec(line).unwrap_err(), DebugError::NotImplemented);
        }
        assert!(game.player.is_none());
        assert_eq!(
            game.exec("cash").unwrap_err().error_code(),
            "debug.invalid_argument"
        );
        assert!(!game.tainted);
    }

    #[test]
    fn date_rejects_a_jump_one_day_beyond_the_advance_limit() {
        let target = date().checked_add_days(MAX_ADVANCE_DAYS + 1).unwrap();
        assert_eq!(
            Game::new().exec(&format!("date {target}")).unwrap_err(),
            DebugError::InvalidArgument("date")
        );
    }

    #[test]
    fn date_and_advance_share_calendar_settlements() {
        let mut jump = Game::new();
        let mut step = Game::new();
        assert_eq!(
            jump.exec("advance 3651").unwrap_err().error_code(),
            "debug.invalid_argument"
        );
        assert_eq!(
            jump.exec("date 1444.11.10").unwrap_err().error_code(),
            "debug.invalid_argument"
        );
        assert_eq!(
            jump.exec("date 1444.11.11").unwrap_err().error_code(),
            "debug.invalid_argument"
        );
        jump.exec("date 1445.1.1").unwrap();
        step.exec("advance 51").unwrap();
        assert_eq!(
            serde_json::to_value(SavedGame::capture(&jump.world, &jump.sim, "AAA")).unwrap(),
            serde_json::to_value(SavedGame::capture(&step.world, &step.sim, "AAA")).unwrap()
        );
    }

    #[test]
    fn core_changes_reindex_overextension() {
        let mut game = Game::new();
        let before = game.world.country_overextension_permille("AAA").unwrap();
        game.exec("core 4").unwrap();
        assert!(game.world.country_overextension_permille("AAA").unwrap() < before);
        game.exec("rm_core 4 AAA").unwrap();
        assert_eq!(
            game.world.country_overextension_permille("AAA").unwrap(),
            before
        );
    }

    fn check_capital_cession(line: &str, core: bool) {
        let content = world();
        let mut game = Game::new();
        assert!(game.world.province(2).unwrap().garrison.is_some());
        game.exec(line).unwrap();
        assert!(game.world.take_control_changed());
        assert_eq!(game.world.country("BBB").unwrap().capital, Some(3));
        assert!(game.world.province(3).unwrap().garrison.is_some());
        let envelope = SaveEnvelope {
            debug_tainted: game.tainted,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            opening_date: date(),
            game: SavedGame::capture(&game.world, &game.sim, "AAA"),
        };
        let decoded = SaveCodec::decode_json(&SaveCodec::encode_json(&envelope).unwrap()).unwrap();
        assert!(decoded.debug_tainted);
        let restored = decoded.game.restore(&content).unwrap().world;
        let province = restored.province(2).unwrap();
        assert_eq!(province.owner.as_deref(), Some("AAA"));
        assert_eq!(province.controller.as_deref(), Some("AAA"));
        assert_eq!(province.cores.contains("AAA"), core);
        assert!(province.garrison.is_none());
        assert!(province.siege.is_none());
    }

    #[test]
    fn own_former_capital_preserves_save() {
        check_capital_cession("own 2", false);
    }
    #[test]
    fn own_core_former_capital_preserves_save() {
        check_capital_cession("own_core 2", true);
    }

    #[test]
    fn peace_sets_standard_truce_and_war_ignores_it() {
        let mut game = Game::new();
        game.exec("war BBB").unwrap();
        assert!(game.exec("war BBB").is_err());
        let standard = game
            .world
            .quote_peace("AAA", "BBB", &[], date())
            .unwrap()
            .truce_until;
        game.tainted = false;
        game.exec("peace BBB").unwrap();
        assert!(game.tainted);
        assert!(!game.world.at_war("AAA", "BBB"));
        assert_eq!(
            game.world.truce_between("AAA", "BBB").unwrap().until(),
            standard
        );
        assert!(game.world.declaration_error("AAA", "BBB", date()).is_err());
        game.exec("war BBB").unwrap();
        assert!(game.world.at_war("AAA", "BBB"));
        assert!(game.world.truce_between("AAA", "BBB").is_none());
    }
}
