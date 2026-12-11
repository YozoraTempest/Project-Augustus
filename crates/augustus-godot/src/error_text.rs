// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    ArmyOrganizationError, AutonomyAction, Command, CommandError, ConstructionError,
    DiplomacyError, EconomyError, MAX_AUTONOMY_MILLI, MonarchPowerKind, Money, MovementError,
    PeaceError, PoliticsError, RETREAT_LOCK_DAYS, RecruitmentError, SaveCodecError, TreatyError,
    WarActionError, WarError,
};
use augustus_eu4::{
    interface::{InterfaceColors, RichSegment, compile_eu4_rich_text},
    world::OpeningWorld,
};

pub(crate) enum CommandSubject {
    None,
    Province(u32, Option<AutonomyAction>),
    Construction(u32, String),
    Country(String),
    Army(u32),
}

impl CommandSubject {
    pub(crate) fn from_command(world: &OpeningWorld, command: &Command) -> Self {
        match command {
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
            | Command::SetFortMothballed { province, .. } => Self::Province(*province, None),
            Command::ChangeAutonomy {
                province, action, ..
            } => Self::Province(*province, Some(*action)),
            Command::DeclareWar { defender, .. }
            | Command::DeclareWarWithOptions { defender, .. }
            | Command::DeclareWarQuoted { defender, .. } => Self::Country(defender.clone()),
            Command::CallToArms { ally, .. } => Self::Country(ally.clone()),
            Command::MakePeaceWithDucats { target, .. }
            | Command::MakePeaceTreaty { target, .. }
            | Command::NegotiatePeace { target, .. }
            | Command::DemandVassalization { target, .. }
            | Command::ReleaseSubject { target, .. }
            | Command::SendInsult { target, .. }
            | Command::SendScornfulInsult { target, .. }
            | Command::JoinCoalition { target, .. }
            | Command::LeaveCoalition { target, .. }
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
                        .armies()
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
        (CommandError::Construction(error), CommandSubject::Construction(id, building)) => Some(
            crate::construction::error_reason(world, player, *id, building, error),
        ),
        (CommandError::Recruitment(error), CommandSubject::Province(id, _)) => Some(
            crate::military::recruitment_error_reason(world, player, *id, error),
        ),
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
        _ => None,
    };
    text.filter(|text| !text.trim().is_empty())
        .map_or_else(|| command(error), |text| plain(world, &text))
}

pub(crate) fn player_treaty(world: &OpeningWorld, target: &str, error: &TreatyError) -> String {
    treaty_source(world, target, error).map_or_else(|| treaty(error), |text| plain(world, &text))
}

fn render(world: &OpeningWorld, key: &str, fields: &[(&str, &str)]) -> Option<String> {
    let mut text = world.loaded_text(key)?.to_owned();
    for (field, value) in fields {
        text = text.replace(field, value);
    }
    Some(text)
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
                &[("$VAL|2Y$", &required.to_string())],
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
        PeaceError::TributeOverLimit => loc("CANNOT_OFFER_TOO_HIGH_WARSCORE", &[]),
        PeaceError::InvalidDucatsLoans { ducats_loans } => {
            let loans = loc("LEDGER_LOANS", &[])?;
            Some(format!("{loans}: {ducats_loans} (0–5)"))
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

pub(crate) fn command(error: &CommandError) -> String {
    match error {
        CommandError::Idea(error) => error.to_string(),
        CommandError::Technology(error) => error.to_string(),
        CommandError::UnitSelection(error) => error.to_string(),
        CommandError::Construction(error) => construction(error),
        CommandError::Naval(error) => naval(error),
        CommandError::Recruitment(error) => recruitment(error),
        CommandError::Movement(error) => movement(error),
        CommandError::Organization(error) => organization(error),
        CommandError::War(error) => war(error),
        CommandError::Peace(error) => error.to_string(),
        CommandError::Politics(error) => politics(error),
        CommandError::Culture(error) => error.to_string(),
        CommandError::Trade(error) => error.to_string(),
        CommandError::Conversion(error) => error.to_string(),
        CommandError::Economy(error) => economy(error),
        CommandError::Diplomacy(error) => diplomacy(error),
        CommandError::Leader(error) => match error {
            augustus_core::LeaderError::Politics(error) => politics(error),
            augustus_core::LeaderError::Army => "这支军队不归本国指挥".to_owned(),
            augustus_core::LeaderError::Unavailable => {
                "军队须停止行军且不在战斗、撤退、流亡或敌境中".to_owned()
            }
            augustus_core::LeaderError::General => "这名将领不属于本国".to_owned(),
            augustus_core::LeaderError::Assigned => "这名将领已在指挥另一支军队".to_owned(),
            augustus_core::LeaderError::Limit => "不能再招募将领".to_owned(),
        },
    }
}

fn treaty(error: &TreatyError) -> String {
    match error {
        TreatyError::Peace(error) => error.to_string(),
        TreatyError::NotWarLeader => "只有战争领袖可以单独媾和".to_owned(),
        TreatyError::SubjectSeparatePeace => "附庸不能单独媾和".to_owned(),
        TreatyError::CoalitionSeparatePeace => "包围网战争不能单独媾和".to_owned(),
        TreatyError::InvalidAllianceAnnulment => "拆盟条款必须针对对方的独立同盟".to_owned(),
        TreatyError::InvalidCoreReturn => "归还核心条款无效".to_owned(),
        TreatyError::NoDiplomat => "没有空闲外交官".to_owned(),
    }
}

pub(crate) fn diplomacy(error: &DiplomacyError) -> String {
    match error {
        DiplomacyError::Treaty(error) => treaty(error),
        DiplomacyError::WarAction(error) => match error {
            WarActionError::Declaration(error) => war(error),
            WarActionError::FriendlyTarget => "不能向盟友或同一阵营国家宣战".to_owned(),
            WarActionError::SubjectRestricted => "附庸不能独立宣战".to_owned(),
            WarActionError::UnavailableCasusBelli => "该宣战理由不可用".to_owned(),
            WarActionError::DeclarationCostChanged => "宣战代价已变化，请重新确认".to_owned(),
            WarActionError::UnknownWar => "找不到这场战争".to_owned(),
            WarActionError::NotWarLeader => "只有战争领袖可以召集盟友".to_owned(),
            WarActionError::AlreadyParticipating => "该国家已经参战".to_owned(),
            WarActionError::ParticipationConflict => "该国家不能加入这方战争".to_owned(),
            WarActionError::CallRefused => "该国家拒绝参战".to_owned(),
        },
        DiplomacyError::UnknownCountry => "请选择有效的国家".to_owned(),
        DiplomacyError::InvalidClaimTarget => "造宣称目标必须是相邻的外国省份".to_owned(),
        DiplomacyError::DuplicateClaim => "该省份已经拥有宣称或正在造宣称".to_owned(),
        DiplomacyError::SameCountry => "不能对同一个国家进行外交行动".to_owned(),
        DiplomacyError::NoDiplomat => "没有空闲外交官".to_owned(),
        DiplomacyError::ReturnDateOutOfRange => "外交官无法在游戏历法内返回".to_owned(),
        DiplomacyError::SubjectRestricted => "附庸不能独立执行该外交行动".to_owned(),
        DiplomacyError::AlreadyAllied => "两国已经结盟".to_owned(),
        DiplomacyError::AllianceCooldown { until } => format!("同盟须等到 {until} 才能重新建立"),
        DiplomacyError::CoalitionIneligible => "当前不满足加入包围网的条件".to_owned(),
        DiplomacyError::AlreadyInCoalition => "已经加入该包围网".to_owned(),
        DiplomacyError::NotInCoalition => "尚未加入该包围网".to_owned(),
        DiplomacyError::NotAllied => "两国不是盟友".to_owned(),
        DiplomacyError::AlreadyHasAccess => "已经拥有军事通行权".to_owned(),
        DiplomacyError::NoAccess => "尚未拥有军事通行权".to_owned(),
        DiplomacyError::AlreadyImproving => "外交官已经在改善与该国的关系".to_owned(),
        DiplomacyError::NotImproving => "没有外交官在改善与该国的关系".to_owned(),
        DiplomacyError::AlreadySubject => "该国已经有宗主国".to_owned(),
        DiplomacyError::NotOverlord => "该国不是本国的附庸".to_owned(),
        DiplomacyError::InsultCooldown { until } => format!("须等到 {until} 才能再次侮辱该国"),
        DiplomacyError::InsufficientPrestige => "威望不足".to_owned(),
        DiplomacyError::Refused => "外交行动被拒绝".to_owned(),
    }
}

fn politics(error: &PoliticsError) -> String {
    match error {
        PoliticsError::UnknownCountry => "请选择有效的国家".to_owned(),
        PoliticsError::InvalidProvince => "只能在地图上的陆地省份操作".to_owned(),
        PoliticsError::NotOwnedAndControlled => "只能在本国拥有并控制的省份操作".to_owned(),
        PoliticsError::AlreadyMaxStability => "稳定度已达上限".to_owned(),
        PoliticsError::InsufficientMonarchPower {
            kind,
            required,
            available,
        } => {
            let name = match kind {
                MonarchPowerKind::Adm => "行政",
                MonarchPowerKind::Dip => "外交",
                MonarchPowerKind::Mil => "军事",
            };
            format!("{name}点数不足，需要 {required}，当前只有 {available}")
        }
        PoliticsError::AlreadyCore => "该省份已是本国核心".to_owned(),
        PoliticsError::AlreadyCoring => "该省份正在造核".to_owned(),
        PoliticsError::NotCoring => "该省份没有进行中的造核项目".to_owned(),
        PoliticsError::CoringBlockedByWar => "与该省份的核心持有国交战期间无法造核".to_owned(),
        PoliticsError::AutonomyAtLimit => "该省份的自治度无法继续向该方向调整".to_owned(),
        PoliticsError::AutonomyOnCooldown { until } => format!("自治度须等到 {until} 才能再次调整"),
        PoliticsError::DateOutOfRange => "内政操作日期超出游戏历法范围".to_owned(),
    }
}

fn economy(error: &EconomyError) -> String {
    match error {
        EconomyError::UnknownCountry => "请选择有效的国家".to_owned(),
        EconomyError::InvalidProvince => "只能在地图上的陆地省份操作".to_owned(),
        EconomyError::NotOwnedAndControlled => "只能在本国拥有并控制的省份操作".to_owned(),
        EconomyError::NoMaintainableFort => "该省份没有可停用的要塞建筑".to_owned(),
        EconomyError::InvalidMaintenanceRatio { .. } => "陆军维护比例须为 0% 至 100%".to_owned(),
        EconomyError::LoanLimitReached { max_loans } => format!("贷款已达 {max_loans} 笔上限"),
        EconomyError::UnknownLoan { loan_id } => format!("找不到第 {loan_id} 笔贷款"),
        EconomyError::InsufficientFunds {
            required,
            available,
        } => format!("国库不足，需要 {required}，当前只有 {available}"),
        EconomyError::AlreadyBankrupt => "国家仍处于破产状态".to_owned(),
        EconomyError::NoLoansToBankrupt => "没有未偿还的贷款，无法宣布破产".to_owned(),
        EconomyError::DateOutOfRange => "财政操作日期超出游戏历法范围".to_owned(),
    }
}

pub(crate) fn construction(error: &ConstructionError) -> String {
    match error {
        ConstructionError::UnknownCountry => "请选择有效的国家".to_owned(),
        ConstructionError::InvalidProvince => "只能在地图上的陆地省份操作".to_owned(),
        ConstructionError::NotOwnedAndControlled => "只能在本国拥有并控制的省份操作".to_owned(),
        ConstructionError::UnavailableBuilding => "该建筑当前不可建造".to_owned(),
        ConstructionError::AlreadyBuilt => "该建筑或其升级已经建成".to_owned(),
        ConstructionError::NoMatchingConstruction => "该省份已没有这项建造工程".to_owned(),
        ConstructionError::RefundChanged => "退款已变化，请确认新的金额。".to_owned(),
        ConstructionError::NotPlayerConstruction => "只能取消由本国下单的工程".to_owned(),
        ConstructionError::AlreadyConstructing => "该省份已有进行中的建造项目".to_owned(),
        ConstructionError::NoBuildingSlots => "该省份没有空余建筑槽位".to_owned(),
        ConstructionError::Technology { branch, level } => {
            let name = ["行政", "外交", "军事"][*branch];
            format!("需要{name}科技 {level} 级")
        }
        ConstructionError::InsufficientFunds { cost, available } => {
            format!("国库不足，需要 {cost}，当前只有 {available}")
        }
        ConstructionError::DateOutOfRange => "建造完成日期超出游戏历法范围".to_owned(),
        ConstructionError::OrderIdsExhausted => "该省份已用完建造订单编号".to_owned(),
    }
}

pub(crate) fn naval(error: &augustus_core::NavalError) -> String {
    use augustus_core::NavalError::*;
    match error {
        Country => "请选择有效的国家".to_owned(),
        Port => "只能在港口建造舰船".to_owned(),
        Control => "只能在本国拥有并控制的港口造舰".to_owned(),
        Technology => "当前外交科技尚未解锁这一类舰船".to_owned(),
        Funds { cost, available } => format!(
            "需要 {} 金币，国库只有 {}",
            cost.normalize(),
            available.normalize()
        ),
        Sailors { cost, available } => format!("需要 {cost} 水手，目前只有 {available}"),
        Fleet => "找不到可指挥的舰队".to_owned(),
        Route => "没有可用的海路通往该目的地".to_owned(),
        Army => "找不到符合运输条件的本国陆军".to_owned(),
        TransportMoving => "舰队须先停航".to_owned(),
        EmbarkPort => "陆军与舰队必须停在同一本国拥有并控制的港口".to_owned(),
        Capacity {
            required,
            available,
        } => format!("需要 {required} 个运输位，目前可用 {available} 个"),
        Landing => "只能从当前海区登陆可进入的相邻海岸，或在当前友港下船".to_owned(),
        Stationary => "须待舰队停下后，才能合并同一地点的舰队、拆分或改派正在靠港的舰队".to_owned(),
        Engaged => "舰队正在交战或撤退".to_owned(),
        Split => "请选择要从舰队中分出的部分舰船".to_owned(),
        Queue => "该港口已有其他国家的造舰队列".to_owned(),
        Limit => "造舰或航行命令超出游戏限制".to_owned(),
    }
}

pub(crate) fn recruitment(error: &RecruitmentError) -> String {
    match error {
        RecruitmentError::UnknownCountry => "请选择有效的国家".to_owned(),
        RecruitmentError::InvalidProvince => "只能在地图上的陆地省份操作".to_owned(),
        RecruitmentError::NotOwnedAndControlled => "只能在本国拥有并控制的省份操作".to_owned(),
        RecruitmentError::ForeignQueue => "该省份已有其他国家的招募队列".to_owned(),
        RecruitmentError::NotRecruiting => "该省份没有进行中的招募".to_owned(),
        RecruitmentError::UnknownOrder => "找不到该招募订单".to_owned(),
        RecruitmentError::NotPlayerRecruitment => "只能取消本国的招募订单".to_owned(),
        RecruitmentError::RecruitmentNotActive => "该招募订单已经完成".to_owned(),
        RecruitmentError::InsufficientFunds { cost, available } => {
            format!("国库不足，需要 {cost}，当前只有 {available}")
        }
        RecruitmentError::InsufficientManpower { cost, available } => {
            format!("人力不足，需要 {cost}，当前只有 {available}")
        }
        RecruitmentError::DateOutOfRange => "招募完成日期超出游戏历法范围".to_owned(),
        RecruitmentError::ArmyLimit => "军队编号已达到上限".to_owned(),
        RecruitmentError::NoUnit {
            country,
            group,
            level,
            kind,
        } => format!("国家 {country} 的 {group} 科技组等级 {level} 没有可用的 {kind} 兵种"),
    }
}

fn movement(error: &MovementError) -> String {
    match error {
        MovementError::UnknownCountry => "请选择有效的国家".to_owned(),
        MovementError::UnknownArmy => "请选择有效的军队".to_owned(),
        MovementError::NotPlayerArmy => "只能操作本国军队".to_owned(),
        MovementError::NotMoving => "军队当前没有行军".to_owned(),
        MovementError::SameProvince => "军队已经在目标省份".to_owned(),
        MovementError::InvalidDestination => "目标不是有效的陆地省份".to_owned(),
        MovementError::NoAccess => "军队无法进入目标省份".to_owned(),
        MovementError::NoRoute => "没有通往目标省份的可通行陆路".to_owned(),
        MovementError::FortZone => "敌方要塞控制区阻断了通往目标省份的路线".to_owned(),
        MovementError::StraitBlockade => "敌方舰队封锁了海峡".to_owned(),
        MovementError::DateOutOfRange => "行军到达日期超出游戏历法范围".to_owned(),
        MovementError::InBattle => "军队正在交战，不能下达该命令".to_owned(),
        MovementError::Retreating => "军队正在撤退，到达前不能接受命令".to_owned(),
        MovementError::NotInBattle => "军队不在战斗中".to_owned(),
        MovementError::RetreatLocked => "战斗未满十二天，不能主动撤退".to_owned(),
        MovementError::NoRetreatRoute => "没有合法的撤退路线".to_owned(),
        MovementError::ExileDestination => "流放军队必须返回本国省份".to_owned(),
        MovementError::Exiled => "流放军队不能取消返回行军".to_owned(),
    }
}

fn organization(error: &ArmyOrganizationError) -> String {
    match error {
        ArmyOrganizationError::UnknownCountry => "请选择有效的国家".to_owned(),
        ArmyOrganizationError::UnknownArmy => "请选择有效的军队".to_owned(),
        ArmyOrganizationError::NotPlayerArmy => "只能操作本国军队".to_owned(),
        ArmyOrganizationError::ArmyMoving => "请先让军队驻扎".to_owned(),
        ArmyOrganizationError::InBattle => "军队正在交战，不能进行编组".to_owned(),
        ArmyOrganizationError::DifferentProvince => "参与编组的军队必须驻扎在同一省份".to_owned(),
        ArmyOrganizationError::NothingToMerge => "请选择要合并的军队".to_owned(),
        ArmyOrganizationError::DuplicateArmy => "同一支军队只能参与一次编组".to_owned(),
        ArmyOrganizationError::InvalidRegimentCount => {
            "拆分数量必须至少为 1 团，且原军队至少保留 1 团".to_owned()
        }
        ArmyOrganizationError::InvalidRegimentIndices => {
            "所选团重复或已不在参与编组的军队中".to_owned()
        }
        ArmyOrganizationError::ArmyLimit => "军队编号已达到上限".to_owned(),
    }
}

fn war(error: &WarError) -> String {
    match error {
        WarError::UnknownCountry => "请选择有效的国家".to_owned(),
        WarError::SelfTarget => "不能向自己宣战".to_owned(),
        WarError::AlreadyAtWar => "已与该国交战".to_owned(),
        WarError::WarLimit => "战争编号已达到上限".to_owned(),
        WarError::Truce { until } => format!("停战协议有效至 {until}，目前不能宣战"),
    }
}

pub(crate) fn save(error: &SaveCodecError) -> String {
    match error {
        SaveCodecError::UnsupportedSchemaVersion { found, expected } => {
            format!("不支持的存档版本 {found}，需要版本 {expected}")
        }
        SaveCodecError::Encode(_) => "无法编码存档".to_owned(),
        SaveCodecError::Decode(_) => "无法解析存档 JSON".to_owned(),
        SaveCodecError::Io { operation, .. } if *operation == "read" => "无法打开存档".to_owned(),
        SaveCodecError::Io { operation, .. }
            if matches!(*operation, "write" | "sync" | "replace") =>
        {
            "无法保存存档".to_owned()
        }
        SaveCodecError::Io { operation, .. } => format!("存档操作失败：{operation}"),
    }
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

    pub(crate) fn message(&self) -> String {
        match self {
            Self::NotStarted => "请先开始游戏".to_owned(),
            Self::UnknownCommand => "不支持的游戏命令".to_owned(),
            Self::InvalidArgument(name) => format!("命令参数无效：{name}"),
        }
    }

    pub(crate) fn peace_message(&self, world: Option<&OpeningWorld>) -> String {
        match self {
            Self::NotStarted => "Start a game before negotiating peace.".to_owned(),
            Self::InvalidArgument("target") => world
                .and_then(|world| world.loaded_text("FE_NO_COUNTRY_SELECTED"))
                .unwrap_or("No country selected")
                .to_owned(),
            Self::InvalidArgument("ducats_loans") => {
                let loans = world
                    .and_then(|world| world.loaded_text("LEDGER_LOANS"))
                    .unwrap_or("Loans");
                format!("{loans}: 0–5")
            }
            Self::InvalidArgument(name) => format!("Invalid peace argument: {name}"),
            Self::UnknownCommand => "Unknown peace command.".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use augustus_core::{
        ArmyOrganizationError, CommandError, ConstructionError, GameDate, MovementError,
        PeaceError, RecruitmentError, SaveCodecError, WarError,
    };

    use super::{BridgeCommandError, command, save};

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn vanilla_command_feedback_preserves_actual_values() {
        use super::{CommandSubject, player_command, player_treaty};
        use augustus_core::{MonarchPowerKind, PoliticsError};
        use augustus_eu4::world::OpeningWorld;

        let game_dir = std::env::var("AUGUSTUS_EU4_DIR").expect("设置 AUGUSTUS_EU4_DIR");
        let world = OpeningWorld::load(game_dir).expect("EU4 开局");
        let message = player_command(
            &world,
            "FRA",
            &CommandSubject::None,
            &PoliticsError::InsufficientMonarchPower {
                kind: MonarchPowerKind::Adm,
                required: 108,
                available: 19,
            }
            .into(),
        );
        assert!(message.contains("Administrative Power"), "{message}");
        assert!(
            message.contains("108") && message.contains("19"),
            "{message}"
        );
        assert!(!message.contains(['§', '$', '£']), "{message}");

        let error = world
            .state()
            .peace_treaty_sheet("FRA", "MNG", world.start_date())
            .unwrap_err();
        assert_eq!(error.error_code(), "peace.not_at_war");
        assert_eq!(
            player_treaty(&world, "MNG", &error),
            format!("Not at war with {}.", world.display_name("MNG")),
        );

        let message = player_command(
            &world,
            "FRA",
            &CommandSubject::Province(183, None),
            &RecruitmentError::InsufficientManpower {
                cost: 1000,
                available: 23,
            }
            .into(),
        );
        assert!(
            message.contains("1000") && message.contains("23"),
            "{message}"
        );
        assert!(message.contains("Manpower"), "{message}");
        assert!(!message.contains(['§', '$', '£']), "{message}");
    }

    #[test]
    fn politics_errors_have_player_text() {
        use augustus_core::{MonarchPowerKind, PoliticsError::*};

        let until = GameDate::new(1450, 1, 1).unwrap();
        for (error, expected) in [
            (UnknownCountry, "请选择有效的国家".to_owned()),
            (InvalidProvince, "只能在地图上的陆地省份操作".to_owned()),
            (
                NotOwnedAndControlled,
                "只能在本国拥有并控制的省份操作".to_owned(),
            ),
            (AlreadyMaxStability, "稳定度已达上限".to_owned()),
            (
                InsufficientMonarchPower {
                    kind: MonarchPowerKind::Adm,
                    required: 100,
                    available: 20,
                },
                "行政点数不足，需要 100，当前只有 20".to_owned(),
            ),
            (AlreadyCore, "该省份已是本国核心".to_owned()),
            (AlreadyCoring, "该省份正在造核".to_owned()),
            (NotCoring, "该省份没有进行中的造核项目".to_owned()),
            (
                CoringBlockedByWar,
                "与该省份的核心持有国交战期间无法造核".to_owned(),
            ),
            (
                AutonomyAtLimit,
                "该省份的自治度无法继续向该方向调整".to_owned(),
            ),
            (
                AutonomyOnCooldown { until },
                format!("自治度须等到 {until} 才能再次调整"),
            ),
            (DateOutOfRange, "内政操作日期超出游戏历法范围".to_owned()),
        ] {
            assert_eq!(command(&CommandError::Politics(error)), expected);
        }
    }

    #[test]
    fn economy_errors_have_player_text() {
        use augustus_core::{EconomyError::*, Money};

        for (error, expected) in [
            (UnknownCountry, "请选择有效的国家"),
            (InvalidProvince, "只能在地图上的陆地省份操作"),
            (NotOwnedAndControlled, "只能在本国拥有并控制的省份操作"),
            (NoMaintainableFort, "该省份没有可停用的要塞建筑"),
            (
                InvalidMaintenanceRatio {
                    ratio_permille: 1001,
                },
                "陆军维护比例须为 0% 至 100%",
            ),
            (LoanLimitReached { max_loans: 5 }, "贷款已达 5 笔上限"),
            (UnknownLoan { loan_id: 4 }, "找不到第 4 笔贷款"),
            (
                InsufficientFunds {
                    required: Money::TEN,
                    available: Money::ONE,
                },
                "国库不足，需要 10，当前只有 1",
            ),
            (AlreadyBankrupt, "国家仍处于破产状态"),
            (NoLoansToBankrupt, "没有未偿还的贷款，无法宣布破产"),
            (DateOutOfRange, "财政操作日期超出游戏历法范围"),
        ] {
            assert_eq!(command(&CommandError::Economy(error)), expected);
        }
    }

    #[test]
    fn bridge_errors_have_stable_codes_and_player_text() {
        for (error, code, message) in [
            (
                BridgeCommandError::NotStarted,
                "session.not_started",
                "请先开始游戏",
            ),
            (
                BridgeCommandError::UnknownCommand,
                "command.unknown_kind",
                "不支持的游戏命令",
            ),
            (
                BridgeCommandError::InvalidArgument("provinces"),
                "command.invalid_argument",
                "命令参数无效：provinces",
            ),
        ] {
            assert_eq!(error.code(), code);
            assert_eq!(error.message(), message);
        }
    }

    fn assert_player_text(error: CommandError, code: &str, context: &str) {
        assert_eq!(error.error_code(), code);
        let text = command(&error);
        assert!(!text.trim().is_empty());
        assert!(
            text.contains(context),
            "{text:?} does not contain {context:?}"
        );
    }

    #[test]
    fn formats_every_command_error_family_with_stable_codes() {
        assert_player_text(
            ConstructionError::InsufficientFunds {
                cost: "12".parse().unwrap(),
                available: "3".parse().unwrap(),
            }
            .into(),
            "construction.insufficient_funds",
            "12",
        );
        assert_player_text(
            RecruitmentError::InsufficientManpower {
                cost: 100,
                available: 20,
            }
            .into(),
            "recruitment.insufficient_manpower",
            "100",
        );
        assert_player_text(
            MovementError::NoRoute.into(),
            "movement.no_route",
            "目标省份",
        );
        assert_player_text(
            ArmyOrganizationError::InvalidRegimentCount.into(),
            "organization.invalid_regiment_count",
            "1",
        );
        assert_player_text(
            WarError::Truce {
                until: GameDate::new(1450, 1, 1).unwrap(),
            }
            .into(),
            "war.truce",
            "1450",
        );
        assert_player_text(
            PeaceError::InsufficientScore {
                score: "10.000".to_owned(),
                cost: "20.000".to_owned(),
            }
            .into(),
            "peace.insufficient_score",
            "20.000",
        );
    }

    #[test]
    fn formats_save_errors_with_version_and_operation_context() {
        let version = save(&SaveCodecError::UnsupportedSchemaVersion {
            found: 10,
            expected: 1,
        });
        assert!(version.contains("10"));
        assert!(version.contains("1"));
        assert!(!version.trim().is_empty());
        assert!(
            !save(&SaveCodecError::Decode(
                serde_json::from_str::<serde_json::Value>("{").unwrap_err()
            ))
            .is_empty()
        );
        assert_eq!(
            SaveCodecError::UnsupportedSchemaVersion {
                found: 0,
                expected: 1
            }
            .error_code(),
            "save.unsupported_schema_version"
        );
    }
}
