// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Programs,
    hlsl_lower::{function_body, without_comments},
    translate_expression,
};
use augustus_eu4::{
    content::ContentStack,
    interface::fx::{FxLoadError, FxSource},
};
use std::path::Path;

/// 从原版 terrain 效果的包含链取得战争迷雾透光函数，绑定项目已有的云图和视野输入。
pub fn war_fog_source(content: &ContentStack) -> Result<Option<String>, String> {
    const MAP_FX: &str = "gfx/FX/pdxmap.shader";
    let source = match FxSource::load(content, MAP_FX) {
        Ok(source) => source,
        Err(FxLoadError::Missing(path)) if path == Path::new(MAP_FX) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !source
        .effect("terrain")
        .and_then(|effect| effect.pixel)
        .is_some_and(|pixel| pixel.contains("ApplyDistanceFog"))
    {
        return Err("pdxmap 的 terrain 效果没有调用原版迷雾函数".into());
    }
    source
        .shared_code()
        .find_map(translate_war_fog)
        .map(|mut fog| {
            if let Some(occupation) = Programs(&source).occupation_color() {
                fog.push_str(&occupation);
            }
            Some(fog)
        })
        .ok_or_else(|| "standardfuncsgfx.fxh 的 GetFoW 超出已接入的标量表达式".into())
}

// shortcut: 地图视野及采样坐标仍由项目提供；原版 GetFoW 的标量透光运算由共享 FX 转译。
fn translate_war_fog(code: &str) -> Option<String> {
    let statements = without_comments(function_body(code, "float GetFoW(")?)?;
    let mut phase = None;
    let mut shade = None;
    let mut output = None;
    for statement in statements.split(';').map(str::trim) {
        if let Some(expression) = statement.strip_prefix("return ") {
            output = translate_expression(
                expression,
                &[
                    ("vShade", "shade"),
                    ("vIsFow", "visible_amount"),
                    ("vFoWOpacity_Time.x", "opacity"),
                ],
            );
        } else if let Some((left, expression)) = statement.split_once('=') {
            match left.trim() {
                "vFoWDiffuse" => {
                    phase = translate_expression(
                        expression,
                        &[("vFoWDiffuse", "cloud"), ("vFoWOpacity_Time.y", "clock")],
                    )
                }
                "float vShade" => {
                    shade = translate_expression(expression, &[("vFoWDiffuse", "cloud_phase")])
                }
                _ => {}
            }
        }
    }
    Some(format!(
        "float eu4_fog_transmission(float cloud, float clock, float visible_amount, float opacity) {{\n\tfloat cloud_phase = {};\n\tfloat shade = {};\n\treturn {};\n}}\n",
        phase?, shade?, output?
    ))
}
