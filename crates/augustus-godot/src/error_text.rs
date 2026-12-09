// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    ArmyOrganizationError, CommandError, ConstructionError, DiplomacyError, EconomyError,
    MonarchPowerKind, MovementError, PeaceError, PoliticsError, RecruitmentError, SaveCodecError,
    WarError,
};

pub(crate) fn command(error: &CommandError) -> String {
    match error {
        CommandError::Construction(error) => construction(error),
        CommandError::Recruitment(error) => recruitment(error),
        CommandError::Movement(error) => movement(error),
        CommandError::Organization(error) => organization(error),
        CommandError::War(error) => war(error),
        CommandError::Peace(error) => peace(error),
        CommandError::Politics(error) => politics(error),
        CommandError::Economy(error) => economy(error),
        CommandError::Diplomacy(error) => diplomacy(error),
    }
}

pub(crate) fn diplomacy(error: &DiplomacyError) -> String {
    match error {
        DiplomacyError::Treaty(error) => match error {
            augustus_core::TreatyError::Peace(error) => peace(error),
            augustus_core::TreatyError::NotWarLeader => "只有战争领袖可以单独媾和".to_owned(),
            augustus_core::TreatyError::SubjectSeparatePeace => "附庸不能单独媾和".to_owned(),
            augustus_core::TreatyError::CoalitionSeparatePeace => {
                "包围网战争不能单独媾和".to_owned()
            }
            augustus_core::TreatyError::InvalidAllianceAnnulment => {
                "拆盟条款必须针对对方的独立同盟".to_owned()
            }
            augustus_core::TreatyError::InvalidCoreReturn => "归还核心条款无效".to_owned(),
            augustus_core::TreatyError::NoDiplomat => "没有可用的外交官".to_owned(),
        },
        DiplomacyError::WarAction(error) => match error {
            augustus_core::WarActionError::Declaration(error) => war(error),
            augustus_core::WarActionError::FriendlyTarget => {
                "不能向盟友或同一阵营国家宣战".to_owned()
            }
            augustus_core::WarActionError::SubjectRestricted => "附庸不能独立宣战".to_owned(),
            augustus_core::WarActionError::UnavailableCasusBelli => "该宣战理由不可用".to_owned(),
            augustus_core::WarActionError::UnknownWar => "找不到这场战争".to_owned(),
            augustus_core::WarActionError::NotWarLeader => "只有战争领袖可以召集盟友".to_owned(),
            augustus_core::WarActionError::AlreadyParticipating => "该国家已经参战".to_owned(),
            augustus_core::WarActionError::ParticipationConflict => {
                "该国家不能加入这方战争".to_owned()
            }
            augustus_core::WarActionError::CallRefused => "该国家拒绝参战".to_owned(),
        },
        DiplomacyError::UnknownCountry => "请选择有效的国家".to_owned(),
        DiplomacyError::InvalidClaimTarget => "造宣称目标必须是相邻的外国省份".to_owned(),
        DiplomacyError::DuplicateClaim => "该省份已经拥有宣称或正在造宣称".to_owned(),
        DiplomacyError::SameCountry => "不能对同一个国家进行外交行动".to_owned(),
        DiplomacyError::NoDiplomat => "没有可用的外交官".to_owned(),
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

fn construction(error: &ConstructionError) -> String {
    match error {
        ConstructionError::UnknownCountry => "请选择有效的国家".to_owned(),
        ConstructionError::InvalidProvince => "只能在地图上的陆地省份操作".to_owned(),
        ConstructionError::NotOwnedAndControlled => "只能在本国拥有并控制的省份操作".to_owned(),
        ConstructionError::UnavailableBuilding => "该建筑当前不可建造".to_owned(),
        ConstructionError::AlreadyBuilt => "该建筑或其升级已经建成".to_owned(),
        ConstructionError::AlreadyConstructing => "该省份已有进行中的建造项目".to_owned(),
        ConstructionError::InsufficientFunds { cost, available } => {
            format!("国库不足，需要 {cost}，当前只有 {available}")
        }
        ConstructionError::DateOutOfRange => "建造完成日期超出游戏历法范围".to_owned(),
    }
}

fn recruitment(error: &RecruitmentError) -> String {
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
        ArmyOrganizationError::DifferentProvince => "只能合并驻扎在同一省份的军队".to_owned(),
        ArmyOrganizationError::NothingToMerge => "请选择要合并的军队".to_owned(),
        ArmyOrganizationError::DuplicateArmy => "合并列表不能包含重复军队或当前军队".to_owned(),
        ArmyOrganizationError::InvalidRegimentCount => {
            "拆分数量必须至少为 1 团，且原军队至少保留 1 团".to_owned()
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

pub(crate) fn peace(error: &PeaceError) -> String {
    match error {
        PeaceError::UnknownCountry => "请选择有效的国家".to_owned(),
        PeaceError::NotAtWar => "双方没有进行中的战争".to_owned(),
        PeaceError::NotCession => "只能割让对方拥有的陆地省份".to_owned(),
        PeaceError::InsufficientScore { score, cost } => {
            format!("战争分数不足，当前 {score}，需要 {cost}")
        }
        PeaceError::InvalidDucatsLoans { ducats_loans } => {
            format!("赔款最多为 5 份，当前为 {ducats_loans} 份")
        }
        PeaceError::DateOutOfRange => "停战日期超出游戏历法范围".to_owned(),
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
}

#[cfg(test)]
mod tests {
    use augustus_core::{
        ArmyOrganizationError, CommandError, ConstructionError, GameDate, MovementError,
        PeaceError, RecruitmentError, SaveCodecError, WarError,
    };

    use super::{BridgeCommandError, command, save};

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
