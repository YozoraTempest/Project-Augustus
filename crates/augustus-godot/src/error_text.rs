// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    ArmyOrganizationError, CommandError, ConstructionError, MovementError, PeaceError,
    RecruitmentError, SaveCodecError, WarError,
};

pub(crate) fn command(error: &CommandError) -> String {
    match error {
        CommandError::Construction(error) => construction(error),
        CommandError::Recruitment(error) => recruitment(error),
        CommandError::Movement(error) => movement(error),
        CommandError::Organization(error) => organization(error),
        CommandError::War(error) => war(error),
        CommandError::Peace(error) => peace(error),
        CommandError::Politics(error) => error.to_string(),
        CommandError::Economy(error) => error.to_string(),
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

fn peace(error: &PeaceError) -> String {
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
