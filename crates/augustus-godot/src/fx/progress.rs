// SPDX-License-Identifier: GPL-3.0-only

use super::{Programs, hlsl_lower::without_comments, translate_expression};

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

    /// 将 linechart 入口的顶点线段挤出与像素颜色入口转换为画布程序。
    /// 顶点以 UV.x/UV.y 提供点序号与邻点方向、COLOR.r 提供线段两侧；缺少入口或声明不符返回空。
    pub fn linechart_shader(&self) -> Option<String> {
        let effect = self.effect("linechart")?;
        if !effect.defines.is_empty() {
            return None;
        }
        let code = without_comments(&self.units.last()?.text)?;
        let uniforms = linechart_uniforms(&code)?;
        let vertex = without_comments(effect.vertex?)?;
        let vertex = main_body(&vertex)?;
        let bindings = [
            ("nOffsetInt", "nOffsetInt"),
            ("vColorHeight", "vColorHeight"),
            ("vScreenPosWidthHeight", "vScreenPosWidthHeight"),
            ("vHalfLineWidthScale", "vHalfLineWidthScale"),
            ("vHeight", "vHeight"),
            ("vOtherHeight", "vOtherHeight"),
            ("vLineVec", "vLineVec"),
            ("vCenterPoint", "vCenterPoint"),
            ("UV.x", "UV.x"),
            ("UV.y", "UV.y"),
            ("COLOR.r", "COLOR.r"),
            ("InverseView", "mat4(1.0)"),
        ];
        let mut body = String::new();
        let mut declared_offset = false;
        let mut position = false;
        let mut color = false;
        for statement in vertex
            .split(';')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            let statement = statement
                .replace("v.nOffset.x", "UV.x")
                .replace("v.nOffset.y", "UV.y")
                .replace("v.nOffset.z", "(COLOR.r * 2.0 - 1.0)")
                .replace("v.nOffset.w", "0.0");
            if statement == "VS_OUTPUT Out" || statement == "return Out" {
                continue;
            }
            if let Some(value) = statement.strip_prefix("Out.vPosition =") {
                let expr = translate_expression(value, &bindings)?;
                body.push_str(&format!("    VERTEX = ({expr}).xy;\n"));
                position = true;
                continue;
            }
            if let Some(value) = statement.strip_prefix("Out.vColor =") {
                let expr = translate_expression(value, &bindings)?;
                body.push_str(&format!("    eu4_line_color = {expr};\n"));
                color = true;
                continue;
            }
            let (left, right) = statement.split_once('=')?;
            let right = translate_expression(right, &bindings)?;
            let left = left.trim();
            if let Some((operator, target)) = left
                .strip_suffix(['+', '-', '*', '/'])
                .map(|target| (&left[left.len() - 1..], target.trim()))
            {
                let target = translate_expression(target, &bindings)?;
                body.push_str(&format!("    {target} {operator}= {right};\n"));
                continue;
            }
            let parts: Vec<_> = left.split_whitespace().collect();
            if let [ty, name] = parts.as_slice()
                && let Some(glsl) = linechart_type(ty)
                && identifier_text(name)
            {
                body.push_str(&format!("    {glsl} {name} = {right};\n"));
                if *name == "nOffsetInt" {
                    declared_offset = true;
                }
                continue;
            }
            if let Some(target) = linechart_target(left) {
                let target = translate_expression(target, &bindings)?;
                body.push_str(&format!("    {target} = {right};\n"));
                continue;
            }
            return None;
        }
        if !declared_offset || !position || !color {
            return None;
        }
        let (input, expression) = pixel_return(effect.pixel?)?;
        let binding = format!("{input}.vColor");
        let color = translate_expression(&expression, &[(binding.as_str(), "eu4_line_color")])?;
        Some(format!(
            "shader_type canvas_item;\nrender_mode unshaded;\n{uniforms}\
             varying vec3 eu4_line_color;\n\
             vec4 mul(vec4 value, mat4 matrix) {{ return matrix * value; }}\n\
             void vertex() {{\n{body}}}\n\
             void fragment() {{\n    COLOR = {color};\n}}\n"
        ))
    }
}

fn linechart_uniforms(code: &str) -> Option<String> {
    let start = code.find("ConstantBuffer")?;
    let open = code[start..].find('{')? + start;
    let close = matching_brace(code, open)?;
    let mut output = String::new();
    let mut found = std::collections::BTreeSet::new();
    for declaration in code[open + 1..close]
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let mut tokens = declaration.split_whitespace();
        let ty = tokens.next()?;
        let name = tokens.next()?;
        let (name, array) = match name.split_once('[') {
            Some((name, rest)) => {
                let count = rest.strip_suffix(']')?;
                if count.is_empty() || !count.chars().all(|ch| ch.is_ascii_digit()) {
                    return None;
                }
                (name, Some(count))
            }
            None => (name, None),
        };
        let glsl = match (name, ty, array) {
            ("InverseView", "float4x4", None) => "mat4",
            ("vColorHeight", "float4", Some(_)) => "vec4",
            ("vScreenPosWidthHeight", "float4", None) => "vec4",
            ("vHalfLineWidthScale", "float2", None) => "vec2",
            _ => continue,
        };
        if !identifier_text(name) || name == "InverseView" {
            continue;
        }
        found.insert(name);
        match array {
            Some(count) => output.push_str(&format!("uniform {glsl} {name}[{count}];\n")),
            None => output.push_str(&format!("uniform {glsl} {name};\n")),
        }
    }
    found
        .contains("vColorHeight")
        .then_some(output)
        .filter(|_| {
            found.contains("vScreenPosWidthHeight") && found.contains("vHalfLineWidthScale")
        })
}

fn matching_brace(code: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (offset, ch) in code[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn main_body(source: &str) -> Option<&str> {
    let source = source.trim();
    let open = source.find('{')?;
    let close = source.rfind('}')?;
    (open < close && source[close + 1..].trim().is_empty()).then(|| &source[open + 1..close])
}

fn linechart_type(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "float" => "float",
        "float2" => "vec2",
        "float3" => "vec3",
        "float4" => "vec4",
        "int" => "int",
        "int2" => "ivec2",
        "int3" => "ivec3",
        "int4" => "ivec4",
        _ => return None,
    })
}

fn linechart_target(target: &str) -> Option<&str> {
    matches!(
        target,
        "vLineVec" | "vCenterPoint" | "vCenterPoint.x" | "vCenterPoint.y" | "vLineVec.xy"
    )
    .then_some(target)
}

fn identifier_text(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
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
