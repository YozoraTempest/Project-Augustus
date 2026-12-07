// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{CommandError, SaveCodecError};

pub(crate) fn command(error: &CommandError) -> String {
    match error.error_code() {
        "construction.unknown_country"
        | "recruitment.unknown_country"
        | "movement.unknown_country"
        | "organization.unknown_country"
        | "war.unknown_country"
        | "peace.unknown_country" => "请选择有效的国家".to_owned(),
        "construction.invalid_province" | "recruitment.invalid_province" => {
            "只能在地图上的陆地省份操作".to_owned()
        }
        "construction.not_owned_and_controlled" | "recruitment.not_owned_and_controlled" => {
            "只能在本国拥有并控制的省份操作".to_owned()
        }
        "construction.insufficient_funds" | "recruitment.insufficient_funds" => {
            "国库不足".to_owned()
        }
        "recruitment.insufficient_manpower" => "人力不足".to_owned(),
        "movement.unknown_army" | "organization.unknown_army" => "请选择有效的军队".to_owned(),
        "movement.not_player_army" | "organization.not_player_army" => {
            "只能操作本国军队".to_owned()
        }
        "movement.no_route" => "没有通往目标省份的可通行陆路".to_owned(),
        "movement.in_battle" | "organization.in_battle" => {
            "军队正在交战，不能下达该命令".to_owned()
        }
        "movement.retreating" => "军队正在撤退，到达前不能接受命令".to_owned(),
        "movement.not_in_battle" => "军队不在战斗中".to_owned(),
        "movement.retreat_locked" => "战斗未满十二天，不能主动撤退".to_owned(),
        "movement.no_retreat_route" => "没有合法的撤退路线".to_owned(),
        "organization.army_moving" => "请先让军队驻扎".to_owned(),
        "organization.different_province" => "只能合并驻扎在同一省份的军队".to_owned(),
        "organization.nothing_to_merge" => "请选择要合并的军队".to_owned(),
        "organization.duplicate_army" => "合并列表不能包含重复军队或当前军队".to_owned(),
        "organization.invalid_regiment_count" => {
            "拆分数量必须至少为 1 团，且原军队至少保留 1 团".to_owned()
        }
        "war.self_target" => "不能向自己宣战".to_owned(),
        "war.already_at_war" => "已与该国交战".to_owned(),
        "peace.not_at_war" => "双方没有进行中的战争".to_owned(),
        "peace.not_cession" => "只能割让对方拥有的陆地省份".to_owned(),
        "peace.insufficient_score" => "战争分数不足".to_owned(),
        _ => error.to_string(),
    }
}

pub(crate) fn save(error: &SaveCodecError) -> String {
    match error.error_code() {
        "save.unsupported_schema_version" => "不支持的存档版本".to_owned(),
        "save.read_failed" => "无法打开存档".to_owned(),
        "save.write_failed" | "save.sync_failed" | "save.replace_failed" => {
            "无法保存存档".to_owned()
        }
        "save.decode_failed" => "无法解析存档".to_owned(),
        _ => error.to_string(),
    }
}
