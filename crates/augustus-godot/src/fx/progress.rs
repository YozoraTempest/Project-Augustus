// SPDX-License-Identifier: GPL-3.0-only

use super::{Programs, translate_expression};

impl Programs<'_> {
    /// 将原版进度条选中的颜色或纹理入口转换为 Godot 画布程序。
    /// 参数为是否使用两张进度纹理、是否纵向填充；缺少入口或不支持的写法返回空。
    pub fn progress_shader(&self, textured: bool, vertical: bool) -> Option<String> {
        if !self.path.file_stem()?.eq_ignore_ascii_case("progress") {
            return None;
        }
        let effect = self.effect(match (textured, vertical) {
            (true, false) => "Texture",
            (true, true) => "TextureVertical",
            (false, false) => "Color",
            (false, true) => "ColorVertical",
        })?;
        if !effect.defines.is_empty() {
            return None;
        }
        let vertex = without_line_comments(effect.vertex?).replace(char::is_whitespace, "");
        let (y, tail) = vertex
            .split_once("Out.vTexCoord0=v.vTexCoord;Out.vTexCoord0.y=")?
            .1
            .split_once(';')?;
        if tail != "returnOut;}" {
            return None;
        }
        let y = translate_expression(y, &[("Out.vTexCoord0", "eu4_vertex_uv")])?;
        let (input, expression) = pixel_return(effect.pixel?)?;
        let coord = format!("{input}.vTexCoord0");
        let vars = [
            (coord.as_str(), "eu4_pdx_uv"),
            ("CurrentState", "eu4_progress"),
            ("TextureOne", "eu4_fill"),
            ("TextureTwo", "eu4_empty"),
            ("vFirstColor", "eu4_first_color"),
            ("vSecondColor", "eu4_second_color"),
        ];
        let (condition, branches) = expression.split_once('?')?;
        let (filled, empty) = branches.split_once(':')?;
        let condition = comparison(condition, &vars)?;
        let branch = |source| {
            translate_expression(source, &vars)
                .map(|value| value.replace("texture(", "eu4_sample("))
        };
        let filled = branch(filled)?;
        let empty = branch(empty)?;
        // Canvas textures have a top-left origin; vertical meters fill from their lower edge.
        let (vertex_y, sample_y) = if vertical {
            ("1.0 - UV.y", "1.0 + uv.y")
        } else {
            ("UV.y", "-uv.y")
        };
        Some(format!(
            "shader_type canvas_item;
render_mode unshaded;
uniform float eu4_progress;
uniform sampler2D eu4_fill : source_color, filter_nearest, repeat_enable;
uniform sampler2D eu4_empty : source_color, filter_nearest, repeat_enable;
uniform vec4 eu4_first_color : source_color;
uniform vec4 eu4_second_color : source_color;
vec4 eu4_sample(sampler2D art, vec2 uv) {{
    return texture(art, vec2(uv.x, {sample_y}));
}}
void fragment() {{
    vec2 eu4_vertex_uv = vec2(UV.x, {vertex_y});
    vec2 eu4_pdx_uv = vec2(eu4_vertex_uv.x, {y});
    COLOR *= ({condition}) ? {filled} : {empty};
}}
"
        ))
    }
}

fn without_line_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n")
}

// shortcut: Progress pixel entries have one ternary return; branching and helper functions
// need a stage translator when an active effect uses them.
fn pixel_return(source: &str) -> Option<(String, String)> {
    let source = without_line_comments(source);
    let (signature, tail) = source.trim().split_once('{')?;
    let (body, tail) = tail.split_once('}')?;
    if !tail.trim().is_empty() {
        return None;
    }
    let (header, tail) = signature.split_once('(')?;
    let (arguments, suffix) = tail.split_once(')')?;
    let mut arguments = arguments.split_whitespace();
    if header.split_whitespace().collect::<Vec<_>>() != ["float4", "main"]
        || suffix.trim().strip_prefix(':')?.trim() != "PDX_COLOR"
        || arguments.next()? != "VS_OUTPUT"
    {
        return None;
    }
    let input = arguments.next()?;
    if arguments.next().is_some() {
        return None;
    }
    let expression = body
        .trim()
        .strip_prefix("return")?
        .split_once(char::is_whitespace)?
        .1
        .trim()
        .strip_suffix(';')?;
    Some((input.to_owned(), expression.to_owned()))
}

fn comparison(source: &str, vars: &[(&str, &str)]) -> Option<String> {
    let pos = source.find(['<', '>', '=', '!'])?;
    let (left, rest) = source.split_at(pos);
    let op = ["<=", ">=", "==", "!=", "<", ">"]
        .into_iter()
        .find(|op| rest.starts_with(op))?;
    Some(format!(
        "{} {op} {}",
        translate_expression(left, vars)?,
        translate_expression(rest.strip_prefix(op)?, vars)?
    ))
}
