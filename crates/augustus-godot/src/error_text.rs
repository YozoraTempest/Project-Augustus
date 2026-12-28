// SPDX-License-Identifier: GPL-3.0-only

use std::{path::Path, sync::LazyLock};

use augustus_core::{
    ArmyOrganizationError, AutonomyAction, Command, CommandError, ConstructionError,
    ConversionError, CultureError, DiplomacyError, EconomyError, LeaderError, MAX_AUTONOMY_MILLI,
    MonarchPowerKind, Money, MovementError, NavalError, PeaceError, PoliticsError,
    RETREAT_LOCK_DAYS, RecruitmentError, SaveCodecError, TechnologyError, TradeError, TreatyError,
    WarActionError, WarError,
};
use augustus_eu4::{
    interface::{
        InterfaceColors, LocalisationCatalog, RichSegment, compile_eu4_rich_text,
        parse_localisation_bytes,
    },
    world::OpeningWorld,
};

pub(crate) enum CommandSubject {
    None,
    Province(u32, Option<AutonomyAction>),
    Construction(u32, String),
    Country(String),
    Rival(String, String),
    SubjectUpgrade(String),
    Army(u32),
    GeneralAssignment(u32),
    CelestialReform,
    FleetMove,
    FleetMerge,
    FleetSplit,
}

impl CommandSubject {
    pub(crate) fn from_command(world: &OpeningWorld, command: &Command) -> Self {
        match command {
            Command::ChangeRival { current, next, .. } => {
                Self::Rival(current.clone(), next.clone())
            }
            Command::UpgradeSubject { id, .. } => Self::SubjectUpgrade(id.clone()),
            Command::EnactCelestialReform { .. } => Self::CelestialReform,
            Command::StartConstruction {
                province, building, ..
            }
            | Command::CancelConstruction {
                province, building, ..
            } => Self::Construction(*province, building.clone()),
            Command::StartCoring { province, .. }
            | Command::CancelCoring { province, .. }
            | Command::StartRecruitment { province, .. }
            | Command::CancelRecruitment { province, .. }
            | Command::StartConversion { province, .. }
            | Command::CancelConversion { province, .. }
            | Command::StartCultureConversion { province, .. }
            | Command::SetFortMothballed { province, .. } => Self::Province(*province, None),
            Command::BuildShip { province, .. } => Self::Province(*province, None),
            Command::MoveFleet { .. } => Self::FleetMove,
            Command::MergeFleets { .. } => Self::FleetMerge,
            Command::SplitFleet { .. } => Self::FleetSplit,
            Command::AssignGeneral {
                general: Some(id), ..
            } => Self::GeneralAssignment(*id),
            Command::ChangeAutonomy {
                province, action, ..
            } => Self::Province(*province, Some(*action)),
            Command::DeclareWar { defender, .. }
            | Command::DeclareWarWithOptions { defender, .. }
            | Command::DeclareWarQuoted { defender, .. } => Self::Country(defender.clone()),
            Command::CallToArms { ally, .. } => Self::Country(ally.clone()),
            Command::MakePeaceWithDucats { target, .. }
            | Command::DemandMandate { target, .. }
            | Command::MakePeaceTreaty { target, .. }
            | Command::NegotiatePeace { target, .. }
            | Command::DemandVassalization { target, .. }
            | Command::ReleaseSubject { target, .. }
            | Command::SendInsult { target, .. }
            | Command::SendScornfulInsult { target, .. }
            | Command::JoinCoalition { target, .. }
            | Command::LeaveCoalition { target, .. }
            | Command::OfferTributary { target, .. }
            | Command::AskForTributary { target, .. }
            | Command::BreakTributary { target, .. }
            | Command::OfferAlliance { target, .. }
            | Command::BreakAlliance { target, .. }
            | Command::RequestMilitaryAccess { target, .. }
            | Command::CancelMilitaryAccess { target, .. }
            | Command::SendImproveRelations { target, .. }
            | Command::RecallDiplomat { target, .. }
            | Command::FabricateClaim { target, .. } => Self::Country(target.clone()),
            Command::DisbandArmy { army_id, .. } | Command::SplitArmy { army_id, .. } => {
                Self::Army(*army_id)
            }
            Command::MergeArmies {
                target, sources, ..
            } => Self::moving_army(world, *target, sources.iter().copied()),
            Command::ReorganizeArmy {
                source_id,
                target_id,
                ..
            } => Self::moving_army(world, *source_id, (*target_id != 0).then_some(*target_id)),
            _ => Self::None,
        }
    }

    fn moving_army(
        world: &OpeningWorld,
        first: u32,
        others: impl IntoIterator<Item = u32>,
    ) -> Self {
        Self::Army(
            std::iter::once(first)
                .chain(others)
                .find(|id| {
                    world
                        .state()
                        .army_rows()
                        .get(id)
                        .is_some_and(|army| army.movement.is_some() || army.is_retreating())
                })
                .unwrap_or(first),
        )
    }
}

pub(crate) fn player_command(
    world: &OpeningWorld,
    player: &str,
    subject: &CommandSubject,
    error: &CommandError,
) -> String {
    let loc = |key: &str, fields: &[(&str, &str)]| render(world, key, fields);
    let text = match (error, subject) {
        (CommandError::Rival(reason), _) => {
            let (old, new) = match subject {
                CommandSubject::Rival(old, new) => (old.as_str(), new.as_str()),
                _ => ("", ""),
            };
            let state = world.state();
            let (target, until) = match *reason {
                "NOT_ADD_RIVAL_UNTIL" => (new, state.diplomacy().rival_banned_until(player, new)),
                "NOT_REMOVE_RIVAL_UNTIL"
                | "NOT_REMOVE_RIVAL_AT_WAR"
                | "CANT_AFFORD_RIVAL_REMOVE" => (old, state.rival_lock_until(player, old)),
                _ => (new, None),
            };
            Some(crate::session::diplomacy_choices::rival_reason(
                world,
                player,
                target,
                reason,
                state.rival_change_cost(player),
                until,
            ))
        }
        (CommandError::SubjectUpgrade(block), _) => {
            let cost = match subject {
                CommandSubject::SubjectUpgrade(id) => world
                    .state()
                    .diplomacy_rules()
                    .subject_upgrades
                    .get(id)
                    .map(|rule| rule.cost)
                    .unwrap_or_default(),
                _ => Default::default(),
            };
            Some(crate::session::diplomacy_choices::subject_reason(
                world,
                block.error_code(),
                cost,
            ))
        }
        (
            CommandError::Celestial(augustus_core::CelestialBlock::NotEmperor),
            CommandSubject::CelestialReform,
        ) => Some(
            loc("CELESTIAL_DECISION_NOT_EMPEROR", &[])
                .unwrap_or_else(|| project(error.error_code(), &[])),
        ),
        (CommandError::Construction(ConstructionError::TradeCenter { reason }), _) => {
            loc(reason, &[])
        }
        (CommandError::Construction(error), CommandSubject::Construction(id, building)) => Some(
            crate::construction::error_reason(world, player, *id, building, error),
        ),
        (CommandError::Recruitment(error @ RecruitmentError::NoUnit { .. }), _) => {
            Some(recruitment_in_world(world, error))
        }
        (CommandError::Recruitment(error), CommandSubject::Province(id, _)) => Some(
            crate::military::recruitment_error_reason(world, player, *id, error),
        ),
        (CommandError::Naval(error), _) => naval_source(world, player, subject, error),
        (CommandError::Organization(error), CommandSubject::Army(id))
            if matches!(
                error,
                ArmyOrganizationError::ArmyMoving
                    | ArmyOrganizationError::InBattle
                    | ArmyOrganizationError::DifferentProvince
            ) =>
        {
            Some(crate::organization::error_message(world, *id, error))
        }
        (CommandError::Politics(error), _) => politics_source(world, player, subject, error),
        (CommandError::Economy(error), _) => economy_source(world, player, subject, error),
        (CommandError::Movement(error), _) => match error {
            MovementError::UnknownCountry => loc("FE_NO_COUNTRY_SELECTED", &[]),
            MovementError::UnknownArmy => loc("ARMY_NONE", &[]),
            MovementError::NotMoving => loc("UNIT_MOVEMENT_STANDING", &[]),
            MovementError::NoAccess => loc("ARMY_NO_ACCESS", &[]),
            MovementError::StraitBlockade => world
                .loaded_text("BLOCKED")
                .and_then(|status| loc("STRAITSTATUS_DESC", &[("$STRAITSTATUS$", status)])),
            MovementError::InBattle => loc("UNIT_IN_BATTLE", &[]),
            MovementError::Retreating => loc("UNIT_MOVEMENT_RETREATING", &[]),
            MovementError::RetreatLocked => loc(
                "MAY_NOT_RETREAT_DELAYED",
                &[("$DAYS$", &RETREAT_LOCK_DAYS.to_string())],
            ),
            _ => None,
        },
        (CommandError::War(WarError::Truce { until }), CommandSubject::Country(target)) => loc(
            "TRUCE_DIPVIEW_IRO",
            &[
                ("$WHO$", &world.display_name(target)),
                ("$DATE$", &until.to_string()),
            ],
        ),
        (CommandError::War(WarError::AlreadyAtWar), CommandSubject::Country(target)) => {
            loc("ATWARWITH", &[("$LIST$", &world.display_name(target))])
        }
        (CommandError::Peace(error), CommandSubject::Country(target)) => {
            peace_source(world, target, error)
        }
        (
            CommandError::Diplomacy(DiplomacyError::Treaty(error)),
            CommandSubject::Country(target),
        ) => treaty_source(world, target, error),
        (CommandError::Diplomacy(error), _) => diplomacy_source(world, player, subject, error),
        (CommandError::War(WarError::UnknownCountry), _)
        | (CommandError::Organization(ArmyOrganizationError::UnknownCountry), _) => {
            loc("FE_NO_COUNTRY_SELECTED", &[])
        }
        (CommandError::Organization(ArmyOrganizationError::UnknownArmy), _) => {
            loc("ARMY_NONE", &[])
        }
        (CommandError::Organization(ArmyOrganizationError::NothingToMerge), _) => {
            loc("NO_REORGANISE_SINGLE_UNIT", &[])
        }
        (CommandError::Technology(TechnologyError::MaximumLevel), _) => {
            loc("CV_TECH_RESEARCH_MAXED", &[])
        }
        (CommandError::Trade(TradeError::Capacity), _) => loc("COTNOMERCHANT", &[]),
        (CommandError::Trade(TradeError::NoMerchant), _) => loc("NO_MERCHANT_HERE", &[]),
        (CommandError::Trade(TradeError::MerchantAlreadyAssigned), _) => {
            loc("TRADER_ALLREADY_THERE", &[])
        }
        (CommandError::Conversion(ConversionError::Capacity), _) => loc("NOMISS", &[]),
        (
            CommandError::Conversion(ConversionError::AlreadyAssigned),
            CommandSubject::Province(id, _),
        ) => loc(
            "MISSIONARY_WORKING",
            &[("$PROVINCE$", &world.province_name(*id))],
        ),
        (CommandError::Conversion(ConversionError::Strength), CommandSubject::Province(id, _)) => {
            loc(
                "MISSIONARY_NO_END_DATE",
                &[("$NAME$", &world.province_name(*id))],
            )
        }
        (CommandError::Culture(CultureError::Active), CommandSubject::Province(id, _)) => loc(
            "CULTURE_WORKING",
            &[("$PROVINCE$", &world.province_name(*id))],
        ),
        (CommandError::Leader(LeaderError::Assigned), CommandSubject::GeneralAssignment(id)) => {
            world
                .state()
                .army_rows()
                .values()
                .find(|army| army.general_id() == Some(*id))
                .and_then(|army| {
                    let name = crate::military::army_name(world, army);
                    (!name.is_empty())
                        .then(|| loc("LEADER_ASSIGNED_TO_UNIT", &[("$NAME|Y$", &name)]))
                        .flatten()
                })
        }
        (
            CommandError::Conversion(ConversionError::Ownership | ConversionError::Occupied),
            CommandSubject::Province(id, _),
        ) => ownership_source(world, player, *id),
        _ => None,
    };
    text.map(|text| plain(world, &text))
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| command(world, error))
}

pub(crate) fn player_treaty(world: &OpeningWorld, target: &str, error: &TreatyError) -> String {
    treaty_source(world, target, error)
        .map_or_else(|| treaty(world, error), |text| plain(world, &text))
}

pub(crate) fn render(world: &OpeningWorld, key: &str, fields: &[(&str, &str)]) -> Option<String> {
    let text = LocalisationCatalog::substitute(world.loaded_text(key)?, fields);
    (!text.trim().is_empty() && !text.contains('$')).then_some(text)
}

pub(crate) fn plain(world: &OpeningWorld, text: &str) -> String {
    let colors = InterfaceColors::default();
    let text = text
        .replace("£adm£", world.loaded_text("ADM_POWER").unwrap_or("£adm£"))
        .replace(
            "£adm ",
            &format!("{} ", world.loaded_text("ADM_POWER").unwrap_or("£adm")),
        )
        .replace(
            "£icon_manpower£",
            world
                .loaded_text("PW_MANPOWER")
                .unwrap_or("£icon_manpower£"),
        );
    compile_eu4_rich_text(&text, &colors, None)
        .into_iter()
        .filter_map(|segment| match segment {
            RichSegment::Plain(text) => Some(text),
            RichSegment::ConceptLink { label, .. } => Some(label),
            _ => None,
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn ownership_source(world: &OpeningWorld, player: &str, id: u32) -> Option<String> {
    let name = world.province_name(id);
    if world.state().province(id)?.owner.as_deref() == Some(player) {
        render(world, "MACRO_NOT_CONTROLLED", &[("$PROV$", &name)])
    } else {
        render(
            world,
            "MACRO_NOT_OWNER",
            &[
                ("$LAND$", &world.display_name(player)),
                ("$PROVINCE$", &name),
            ],
        )
    }
}

fn politics_source(
    world: &OpeningWorld,
    player: &str,
    subject: &CommandSubject,
    error: &PoliticsError,
) -> Option<String> {
    let loc = |key: &str, fields: &[(&str, &str)]| render(world, key, fields);
    match (error, subject) {
        (PoliticsError::UnknownCountry, _) => loc("FE_NO_COUNTRY_SELECTED", &[]),
        (PoliticsError::NotOwnedAndControlled, CommandSubject::Province(id, _)) => {
            ownership_source(world, player, *id)
        }
        (PoliticsError::AlreadyMaxStability, _) => loc("STABILITY_BOOST_MAXED", &[]),
        (PoliticsError::AlreadyCore, _) => loc("NOMC_ALREADYCORE", &[]),
        (PoliticsError::AlreadyCoring, CommandSubject::Province(id, _)) => loc(
            "ALREADY_BUILDING_CORE",
            &[("$PROVINCE$", &world.province_name(*id))],
        ),
        (PoliticsError::CoringBlockedByWar, CommandSubject::Province(id, _)) => {
            let enemies = world
                .state()
                .province(*id)?
                .cores
                .iter()
                .filter(|holder| world.state().at_war(player, holder))
                .map(|holder| world.display_name(holder))
                .collect::<Vec<_>>();
            (!enemies.is_empty())
                .then(|| loc("NOMC_WAR_WITH_CORE", &[("$WHO$", &enemies.join(", "))]))
                .flatten()
        }
        (
            PoliticsError::InsufficientMonarchPower {
                kind: MonarchPowerKind::Adm,
                required,
                available,
            },
            _,
        ) => {
            let required = required.to_string();
            let available = available.to_string();
            if matches!(subject, CommandSubject::Province(_, _)) {
                loc(
                    "NOMC_NO_POINTS",
                    &[
                        ("$COST|Y$", &format!("{required} ")),
                        ("$VAL|Y$", &available),
                    ],
                )
            } else {
                loc(
                    "STABILITY_BOOST_NOPOWER",
                    &[
                        ("$POWER_COST$", &required),
                        ("$POWER_AVAILABLE$", &available),
                    ],
                )
            }
        }
        (PoliticsError::AutonomyAtLimit, CommandSubject::Province(id, Some(action)))
            if world.state().country(player)?.capital != Some(*id) =>
        {
            let (key, limit) = match action {
                AutonomyAction::Raise => ("AUTONOMY_INC_NO_EFFECT", MAX_AUTONOMY_MILLI),
                AutonomyAction::Lower => (
                    "AUTONOMY_DEC_NO_EFFECT",
                    world.state().province_effective_autonomy_milli(*id)?,
                ),
            };
            loc(
                key,
                &[(
                    "$MAX$",
                    &Money::new(i64::from(limit), 3).normalize().to_string(),
                )],
            )
        }
        _ => None,
    }
}

fn economy_source(
    world: &OpeningWorld,
    player: &str,
    subject: &CommandSubject,
    error: &EconomyError,
) -> Option<String> {
    let loc = |key: &str, fields: &[(&str, &str)]| render(world, key, fields);
    match error {
        EconomyError::UnknownCountry => loc("FE_NO_COUNTRY_SELECTED", &[]),
        EconomyError::NotOwnedAndControlled => match subject {
            CommandSubject::Province(id, _) => ownership_source(world, player, *id),
            _ => None,
        },
        EconomyError::LoanLimitReached { max_loans } => {
            let count = world.state().country(player)?.finances.loans().len();
            (count >= *max_loans as usize)
                .then(|| {
                    loc(
                        "NO_MORE_BANKLOANS_TOO_MANY",
                        &[
                            ("$LOANNUM|Y$", &count.to_string()),
                            ("$MAXNUM|Y$", &max_loans.to_string()),
                        ],
                    )
                })
                .flatten()
        }
        EconomyError::InsufficientFunds {
            required,
            available,
        } => {
            let reason = loc(
                "CV_ECONOMY_LOAN_REPAY_CANT_AFFORD_DESC",
                &[("VAL", &required.to_string())],
            )?;
            let balance = loc("LEDGER_TREASURY_TIP", &[("$VAL$", &available.to_string())])?;
            Some(format!("{reason}\n{balance}"))
        }
        EconomyError::AlreadyBankrupt => loc(
            "IN_DEBT_BANKRUPT",
            &[("$WHO$", &world.display_name(player))],
        ),
        EconomyError::NoLoansToBankrupt => loc("VOLUNTEER_BANKRUPT_NO_LOANS", &[]),
        _ => None,
    }
}

fn diplomacy_source(
    world: &OpeningWorld,
    player: &str,
    subject: &CommandSubject,
    error: &DiplomacyError,
) -> Option<String> {
    let loc = |key: &str, fields: &[(&str, &str)]| render(world, key, fields);
    match (error, subject) {
        (DiplomacyError::NoDiplomat, _) => loc("NODIPLOMATS", &[]),
        (DiplomacyError::UnknownCountry, _) => loc("FE_NO_COUNTRY_SELECTED", &[]),
        (DiplomacyError::AlreadyAllied, CommandSubject::Country(target)) => loc(
            "DIPIRO_ALLIED_WITH",
            &[("$NAME$", &world.display_name(target))],
        ),
        (DiplomacyError::AlreadyInCoalition, CommandSubject::Country(target)) => loc(
            "COALITION_WHY_ALREADY",
            &[("$WHO$", &world.display_name(target))],
        ),
        (DiplomacyError::InsultCooldown { until }, _) => loc(
            "ALREADYINSULT_NOT_POSS",
            &[("$DATE|Y$", &until.to_string())],
        ),
        (DiplomacyError::AlreadyImproving, CommandSubject::Country(target)) => loc(
            "IMPROVING_RELATIONS_WE",
            &[("$LIST$", &world.display_name(target))],
        ),
        (DiplomacyError::NotAllied, CommandSubject::Country(target)) => loc(
            "BLOCK_OFFENSIVE_WARS_CANNOT_NOT_ALLY",
            &[("$COUNTRY$", &world.display_name(target))],
        ),
        (DiplomacyError::AlreadyHasAccess, CommandSubject::Country(target)) => loc(
            "MILITARY_ACCESS",
            &[
                ("$TARGET|Y$", &world.display_name(target)),
                ("$TAG|Y$", &world.display_name(player)),
            ],
        ),
        (DiplomacyError::NoAccess, CommandSubject::Country(target)) => {
            let reason = loc("ARMY_NO_ACCESS", &[])?;
            Some(format!("{}: {reason}", world.display_name(target)))
        }
        (DiplomacyError::Refused, CommandSubject::Country(target)) => loc(
            "BREAKALLIANCE_FAVOR_DECLINED_LOG",
            &[("$RECIPIENT$", &world.display_name(target))],
        ),
        (
            DiplomacyError::WarAction(WarActionError::FriendlyTarget),
            CommandSubject::Country(target),
        ) if world.state().diplomacy().allied(player, target) => loc("NO_WAR_ALLIED", &[]),
        (
            DiplomacyError::WarAction(WarActionError::FriendlyTarget),
            CommandSubject::Country(target),
        ) if world.state().war_allies(player, target) => loc("NO_WAR_FIGHTING_WAR_TOGETHER", &[]),
        _ => None,
    }
}

fn peace_source(world: &OpeningWorld, target: &str, error: &PeaceError) -> Option<String> {
    let loc = |key: &str, fields: &[(&str, &str)]| render(world, key, fields);
    match error {
        PeaceError::UnknownCountry => loc("FE_NO_COUNTRY_SELECTED", &[]),
        PeaceError::NotAtWar => loc(
            "ALLIED_OBJECTIVE_NO_WAR",
            &[("$ENEMY$", &world.display_name(target))],
        ),
        PeaceError::InsufficientScore { score, cost } => {
            let reason = loc("PV_SEND_NO_WARSCORE", &[])?;
            let current = loc("CURRENT_WARSCORE_IRO", &[])?;
            let offer = loc("PEACE_OFFER_WARSCORE", &[])?;
            Some(format!("{reason}\n{current}: {score}% · {offer} {cost}%"))
        }
        PeaceError::InsufficientTribute { offered, required } => {
            let reason = loc("PEACE_WILL_NOT_ACCEPT", &[])?;
            let offer = loc("PEACE_OFFER_WARSCORE", &[])?;
            let minimum = loc("WARSCORE_COST_MIN_COST", &[("$VALUE$", required)])?;
            Some(format!("{reason}\n{offer} {offered}%\n{minimum}"))
        }
        PeaceError::TributeOverLimit | PeaceError::DemandOverLimit => {
            let key = if matches!(error, PeaceError::TributeOverLimit) {
                "CANNOT_OFFER_TOO_HIGH_WARSCORE"
            } else {
                "CANNOT_DEMAND_TOO_HIGH_WARSCORE"
            };
            let cap = Money::new(world.state().peace_cost_cap_milli(), 3).normalize();
            Some(loc(key, &[])?.replace("100%", &format!("{cap}%")))
        }
        PeaceError::InvalidDucatsLoans { ducats_loans } => {
            let loans = loc("LEDGER_LOANS", &[])?;
            let max = world.state().diplomacy_rules().peace.max_ducats_loans;
            Some(format!("{loans}: {ducats_loans} (0–{max})"))
        }
        _ => None,
    }
}

fn treaty_source(world: &OpeningWorld, target: &str, error: &TreatyError) -> Option<String> {
    let loc = |key| render(world, key, &[]);
    match error {
        TreatyError::Peace(error) => peace_source(world, target, error),
        TreatyError::NotWarLeader => loc("NO_SEPARATE_PEACE"),
        TreatyError::SubjectSeparatePeace => loc("LESSER_CANT_PEACE"),
        TreatyError::CoalitionSeparatePeace => {
            let coalition = loc("DIPLO_COALITION_WAR")?;
            let reason = render(
                world,
                "WAR_OVERVIEW_NO_PEACE",
                &[("$COUNTRY$", &world.display_name(target))],
            )?;
            Some(format!("{coalition}{reason}"))
        }
        TreatyError::NoDiplomat => loc("NODIPLOMATS"),
        _ => None,
    }
}

const PROJECT_ENGLISH_PATH: &str = "command_errors_l_english.yml";
static PROJECT_ENGLISH: LazyLock<LocalisationCatalog> = LazyLock::new(|| {
    let mut catalog = LocalisationCatalog::english();
    parse_localisation_bytes(
        Path::new(PROJECT_ENGLISH_PATH),
        include_bytes!("command_errors_l_english.yml"),
        &mut catalog,
    )
    .expect("bundled English command errors must be UTF-8");
    catalog
});

pub(crate) fn project(code: &str, fields: &[(&str, &str)]) -> String {
    let key = format!(
        "AUGUSTUS_ERROR_{}",
        code.replace('.', "_").to_ascii_uppercase()
    );
    LocalisationCatalog::substitute(
        PROJECT_ENGLISH
            .raw(&key)
            .unwrap_or_else(|| panic!("missing English command message for {code}")),
        fields,
    )
}

/// 渲染政府改革报价/命令的结构化英文错误；核心政府错误码均已在英文回退表登记。
pub(crate) fn government_error(code: &str) -> String {
    project(code, &[])
}

fn command(world: &OpeningWorld, error: &CommandError) -> String {
    use augustus_core::IdeaError;

    let code = error.error_code();
    match error {
        CommandError::Celestial(block) => {
            use augustus_core::CelestialBlock;
            let params = &world.state().script_catalog().celestial_rules.parameters;
            match block {
                CelestialBlock::NotEmperor => render(world, "ENACT_DECREE_NOT_EMPEROR", &[]),
                CelestialBlock::AlreadyPassed => {
                    render(world, "CELESTIAL_DECISION_ALREADY_ENACTED", &[])
                }
                CelestialBlock::BelowReformMinimum => params.reform_min_mandate.and_then(|min| {
                    render(
                        world,
                        "CELESTIAL_DECISION_MINIMUM_TO_ENACT",
                        &[("$MINVALUE|Y$", &min.normalize().to_string())],
                    )
                }),
                CelestialBlock::InsufficientStability => {
                    params.reform_stability_cost.and_then(|cost| {
                        render(
                            world,
                            "CELESTIAL_DECISION_NOT_ENOUGH_STABILITY",
                            &[
                                ("$STABILITYCOST|Y$", &cost.normalize().to_string()),
                                (
                                    "$MINIMUMSTABILITY|Y$",
                                    &augustus_core::MIN_STABILITY.to_string(),
                                ),
                            ],
                        )
                    })
                }
                CelestialBlock::ActiveDecree => render(world, "ENACT_DECREE_ONLY_ONE", &[]),
                CelestialBlock::FullMeritocracy => {
                    render(world, "STR_GOV_ALREADY_MAX_MERITOCRACY", &[])
                }
                CelestialBlock::FullGovernmentResource(resource) => {
                    use augustus_core::StrengthenResource::*;
                    let key = match resource {
                        Legitimacy => "STR_GOV_ALREADY_MAX_LEGITIMACY",
                        RepublicanTradition => "STR_GOV_ALREADY_MAX_REP_TRAD",
                        Devotion => "STR_GOV_ALREADY_MAX_DEVOTION",
                        HordeUnity => "STR_GOV_ALREADY_MAX_HORDE_UNIT",
                        Meritocracy => "STR_GOV_ALREADY_MAX_MERITOCRACY",
                        RevolutionaryZeal => "MODIFIER_MAX_REVOLUTIONARY_ZEAL",
                    };
                    render(world, key, &[])
                        .or_else(|| crate::tooltip::eu4_text(world, "AUG_CELESTIAL_DISABLED", &[]))
                }
                _ => None,
            }
            .unwrap_or_else(|| project(code, &[]))
        }
        CommandError::Colony(_) => project(code, &[]),
        CommandError::RebelAction => render(world, "AUGUSTUS_ERROR_REBELS_UNAVAILABLE", &[])
            .unwrap_or_else(|| project(code, &[])),
        CommandError::Age(error) => project(error.error_code(), &[]),
        CommandError::Institution(error) => project(error.error_code(), &[]),
        CommandError::Script(error) => project(error.error_code(), &[]),
        CommandError::Construction(error) => construction(error),
        CommandError::Recruitment(error) => recruitment_in_world(world, error),
        CommandError::Naval(error) => naval_fallback(error),
        CommandError::Peace(error) => peace(world, error),
        CommandError::Diplomacy(DiplomacyError::Treaty(error)) => treaty(world, error),
        CommandError::War(WarError::Truce { until })
        | CommandError::Diplomacy(DiplomacyError::WarAction(WarActionError::Declaration(
            WarError::Truce { until },
        )))
        | CommandError::Diplomacy(
            DiplomacyError::AllianceCooldown { until } | DiplomacyError::InsultCooldown { until },
        )
        | CommandError::Politics(PoliticsError::AutonomyOnCooldown { until }) => {
            project(code, &[("$UNTIL$", &until.to_string())])
        }
        CommandError::Movement(MovementError::RetreatLocked) => {
            project(code, &[("$DAYS$", &RETREAT_LOCK_DAYS.to_string())])
        }
        CommandError::Politics(PoliticsError::InsufficientMonarchPower {
            kind,
            required,
            available,
        })
        | CommandError::Leader(LeaderError::Politics(PoliticsError::InsufficientMonarchPower {
            kind,
            required,
            available,
        })) => {
            let (key, fallback) = match kind {
                MonarchPowerKind::Adm => ("ADM_POWER", "Administrative Power"),
                MonarchPowerKind::Dip => ("DIP_POWER", "Diplomatic Power"),
                MonarchPowerKind::Mil => ("MIL_POWER", "Military Power"),
            };
            project(
                code,
                &[
                    ("$POWER$", world.loaded_text(key).unwrap_or(fallback)),
                    ("$REQUIRED$", &required.to_string()),
                    ("$AVAILABLE$", &available.to_string()),
                ],
            )
        }
        CommandError::Idea(IdeaError::InsufficientPower {
            required,
            available,
        })
        | CommandError::Technology(TechnologyError::InsufficientPower {
            required,
            available,
        }) => project(
            code,
            &[
                ("$REQUIRED$", &required.to_string()),
                ("$AVAILABLE$", &available.to_string()),
            ],
        ),
        CommandError::Idea(IdeaError::PriceChanged { quoted, actual })
        | CommandError::Technology(TechnologyError::PriceChanged { quoted, actual }) => project(
            code,
            &[
                ("$QUOTED$", &quoted.to_string()),
                ("$ACTUAL$", &actual.to_string()),
            ],
        ),
        CommandError::Economy(EconomyError::InsufficientFunds {
            required,
            available,
        }) => funds(code, *required, *available),
        CommandError::Economy(EconomyError::LoanLimitReached { max_loans }) => {
            project(code, &[("$LIMIT$", &max_loans.to_string())])
        }
        CommandError::Economy(EconomyError::UnknownLoan { loan_id }) => {
            project(code, &[("$ID$", &loan_id.to_string())])
        }
        _ => project(code, &[]),
    }
}

fn treaty(world: &OpeningWorld, error: &TreatyError) -> String {
    match error {
        TreatyError::Peace(error) => peace(world, error),
        _ => project(error.error_code(), &[]),
    }
}

fn peace(world: &OpeningWorld, error: &PeaceError) -> String {
    let code = error.error_code();
    match error {
        PeaceError::InsufficientScore { score, cost } => {
            project(code, &[("$SCORE$", score), ("$COST$", cost)])
        }
        PeaceError::InsufficientTribute { offered, required } => {
            project(code, &[("$OFFERED$", offered), ("$REQUIRED$", required)])
        }
        PeaceError::TributeOverLimit | PeaceError::DemandOverLimit => {
            let cap = Money::new(world.state().peace_cost_cap_milli(), 3).normalize();
            project(code, &[("$LIMIT$", &cap.to_string())])
        }
        PeaceError::InvalidDucatsLoans { ducats_loans } => {
            let max = world.state().diplomacy_rules().peace.max_ducats_loans;
            project(
                code,
                &[
                    ("$VALUE$", &ducats_loans.to_string()),
                    ("$LIMIT$", &max.to_string()),
                ],
            )
        }
        _ => project(code, &[]),
    }
}

fn funds(code: &str, required: Money, available: Money) -> String {
    project(
        code,
        &[
            ("$REQUIRED$", &required.normalize().to_string()),
            ("$AVAILABLE$", &available.normalize().to_string()),
        ],
    )
}

pub(crate) fn construction(error: &ConstructionError) -> String {
    let code = error.error_code();
    match error {
        ConstructionError::TradeCenter { .. } => project("construction.trade_center", &[]),
        ConstructionError::Technology { branch, level } => {
            let name = [
                "Administrative Technology",
                "Diplomatic Technology",
                "Military Technology",
            ][*branch];
            project(code, &[("$TECH$", name), ("$LEVEL$", &level.to_string())])
        }
        ConstructionError::InsufficientFunds { cost, available } => funds(code, *cost, *available),
        _ => project(code, &[]),
    }
}

fn naval_source(
    world: &OpeningWorld,
    player: &str,
    subject: &CommandSubject,
    error: &NavalError,
) -> Option<String> {
    match (error, subject) {
        (NavalError::Country, _) => render(world, "FE_NO_COUNTRY_SELECTED", &[]),
        (NavalError::Fleet, _) => render(world, "NAVY_NONE", &[]),
        (NavalError::Stationary, CommandSubject::FleetMove) => Some(project("naval.docking", &[])),
        (NavalError::Stationary, CommandSubject::FleetMerge) => {
            Some(project("naval.merge_location", &[]))
        }
        (NavalError::Stationary, CommandSubject::FleetSplit) => {
            Some(project("naval.split_moving", &[]))
        }
        (
            NavalError::Capacity {
                required,
                available,
            },
            CommandSubject::FleetSplit,
        ) => Some(project(
            "naval.split_capacity",
            &[
                ("$REQUIRED$", &required.to_string()),
                ("$AVAILABLE$", &available.to_string()),
            ],
        )),
        (NavalError::Control, CommandSubject::Province(id, _)) => {
            ownership_source(world, player, *id)
        }
        (NavalError::Funds { cost, available }, _) => {
            let reason = render(
                world,
                "MACRO_NO_MONEY",
                &[("$NEEDED|0$", &cost.normalize().to_string())],
            )?;
            let balance = render(
                world,
                "LEDGER_TREASURY_TIP",
                &[("$VAL$", &available.normalize().to_string())],
            )?;
            Some(format!("{reason}\n{balance}"))
        }
        _ => None,
    }
}

pub(crate) fn naval(
    world: &OpeningWorld,
    player: &str,
    port: Option<u32>,
    error: &NavalError,
) -> String {
    let subject = port.map_or(CommandSubject::None, |id| {
        CommandSubject::Province(id, None)
    });
    naval_source(world, player, &subject, error)
        .map_or_else(|| naval_fallback(error), |text| plain(world, &text))
}

fn naval_fallback(error: &NavalError) -> String {
    let code = error.error_code();
    match error {
        NavalError::Funds { cost, available } => funds(code, *cost, *available),
        NavalError::Sailors { cost, available } => project(
            code,
            &[
                ("$REQUIRED$", &cost.to_string()),
                ("$AVAILABLE$", &available.to_string()),
            ],
        ),
        NavalError::Capacity {
            required,
            available,
        } => project(
            code,
            &[
                ("$REQUIRED$", &required.to_string()),
                ("$AVAILABLE$", &available.to_string()),
            ],
        ),
        _ => project(code, &[]),
    }
}

fn recruitment_in_world(world: &OpeningWorld, error: &RecruitmentError) -> String {
    if let RecruitmentError::NoUnit {
        country,
        group,
        level,
        kind,
    } = error
        && let Some(country) = world.loaded_text(country)
        && let Some(group) = world.loaded_text(group)
        && let Some(unit) = world.loaded_text(&kind.to_ascii_uppercase())
    {
        return project(
            "recruitment.no_unit_context",
            &[
                ("$COUNTRY$", country),
                ("$GROUP$", group),
                ("$UNIT$", unit),
                ("$LEVEL$", &level.to_string()),
            ],
        );
    }
    recruitment(error)
}

pub(crate) fn recruitment(error: &RecruitmentError) -> String {
    let code = error.error_code();
    match error {
        RecruitmentError::InsufficientFunds { cost, available } => funds(code, *cost, *available),
        RecruitmentError::InsufficientManpower { cost, available } => project(
            code,
            &[
                ("$REQUIRED$", &cost.to_string()),
                ("$AVAILABLE$", &available.to_string()),
            ],
        ),
        RecruitmentError::NoUnit { level, kind, .. } => {
            project(code, &[("$UNIT$", kind), ("$LEVEL$", &level.to_string())])
        }
        _ => project(code, &[]),
    }
}

pub(crate) fn room_error(code: &str) -> String {
    if code == "net.save" {
        let expected = augustus_core::SAVE_SCHEMA_VERSION.to_string();
        project(code, &[("$EXPECTED$", &expected)])
    } else {
        project(code, &[])
    }
}

pub(crate) fn save(error: &SaveCodecError) -> String {
    let code = match error {
        SaveCodecError::UnsupportedSchemaVersion { found, expected } => {
            return project(
                "save.unsupported_version",
                &[
                    ("$FOUND$", &found.to_string()),
                    ("$EXPECTED$", &expected.to_string()),
                ],
            );
        }
        SaveCodecError::Encode(_) => "save.encode",
        SaveCodecError::Decode(_) => "save.decode",
        SaveCodecError::Io {
            operation: "read", ..
        } => "save.read",
        SaveCodecError::Io {
            operation: "write" | "sync" | "replace",
            ..
        } => "save.write",
        SaveCodecError::Io { .. } => "save.io",
    };
    project(code, &[])
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BridgeCommandError {
    NotStarted,
    UnknownCommand,
    InvalidArgument(&'static str),
}

impl BridgeCommandError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::NotStarted => "session.not_started",
            Self::UnknownCommand => "command.unknown_kind",
            Self::InvalidArgument(_) => "command.invalid_argument",
        }
    }

    pub(crate) fn message(&self, world: Option<&OpeningWorld>) -> String {
        let vanilla = match self {
            Self::InvalidArgument("province_id" | "goal_province") => Some("SELECT_PROVINCE"),
            Self::InvalidArgument("army_id" | "source_id" | "target_id" | "sources") => {
                Some("ARMY_NONE")
            }
            _ => None,
        };
        if let Some((world, key)) = world.zip(vanilla)
            && let Some(text) = render(world, key, &[])
        {
            return text;
        }
        let key = match self {
            Self::InvalidArgument("destination") => "command.invalid_destination",
            Self::InvalidArgument("province_id" | "goal_province") => "command.invalid_province",
            Self::InvalidArgument("target" | "defender" | "ally") => "command.invalid_target",
            Self::InvalidArgument("army_id" | "source_id" | "target_id" | "sources") => {
                "command.invalid_army"
            }
            Self::InvalidArgument("fleet_id" | "other") => "command.invalid_fleet",
            Self::InvalidArgument("ships") => "command.invalid_ships",
            Self::InvalidArgument("general_id") => "command.invalid_general",
            Self::InvalidArgument("count") => "organization.invalid_regiment_count",
            Self::InvalidArgument("recruitment_order") => "recruitment.unknown_order",
            Self::InvalidArgument("regiment_kind") => "command.invalid_regiment_kind",
            _ => self.code(),
        };
        project(key, &[])
    }

    pub(crate) fn peace_message(&self, world: Option<&OpeningWorld>) -> String {
        match self {
            Self::NotStarted => project("peace.start_game", &[]),
            Self::InvalidArgument("target") => world
                .and_then(|world| render(world, "FE_NO_COUNTRY_SELECTED", &[]))
                .unwrap_or_else(|| self.message(world)),
            Self::InvalidArgument("ducats_loans") => project("peace.invalid_loan_count", &[]),
            Self::InvalidArgument("war_id") => project("peace.invalid_war", &[]),
            Self::InvalidArgument("provinces") => project("peace.invalid_provinces", &[]),
            Self::InvalidArgument(_) => self.message(world),
            Self::UnknownCommand => project("peace.unknown_command", &[]),
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/error_text.rs"]
mod tests;
