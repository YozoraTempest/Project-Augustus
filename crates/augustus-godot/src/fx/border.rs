// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Programs,
    hlsl_lower::{assigned, function_body, returned, without_comments},
    translate_expression,
};

impl Programs<'_> {
    /// 从 border 像素入口读取笔带贴图坐标、双色遮罩、发光和阴影强度。
    /// 地图提供两岸颜色、贴图值和高亮状态；未识别的输入表达式返回空。
    pub fn selection_border(&self) -> Option<String> {
        let pixel = without_comments(self.effect("border")?.pixel?)?;
        let (_, body) = pixel.split_once('{')?;
        let bindings = [
            ("GLOW_AMOUNT", "amount"),
            ("GLOW_COLOR", "selection"),
            ("across", "across"),
            ("vGlowFactor", "glow"),
            ("vColor", "ink"),
            ("TI", "0.0"),
        ];
        let expression = |target: &str| {
            let value = assigned(body, target)?;
            translate_expression(&value.replace("Input.uv.x", "across"), &bindings)
        };
        let glow = expression("float vGlowFactor")?;
        let rgb = expression("vColor.rgb")?;
        let output = body.split(';').find_map(|statement| {
            statement
                .trim()
                .strip_prefix("return float4")?
                .trim()
                .strip_prefix('(')?
                .trim()
                .strip_suffix(')')
        })?;
        let mut depth = 0;
        let (_, alpha) = output.split_once(|c| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            c == ',' && depth == 0
        })?;
        let alpha = translate_expression(alpha, &bindings)?;
        let tile = self.layer_constant("BORDER_TILE")?;
        let uv = assigned(body, "float4 vColor")?
            .trim()
            .strip_prefix("tex2D")?
            .trim()
            .strip_prefix('(')?
            .split_once(',')?
            .1
            .trim()
            .strip_suffix(')')?
            .replace("Input.uv.y", "along")
            .replace("Input.uv.x", "across");
        let uv = translate_expression(
            &uv,
            &[
                ("along", "along"),
                ("across", "across"),
                ("BORDER_TILE", &tile),
            ],
        )?;
        let shadow = self.layer_shadow_weight(body)?;
        let shadow_rgb = translate_expression(
            assigned(body, "vColor.rgb *")?,
            &[("fShadowTerm", "shadow")],
        )?;
        let tint_expression = |target| {
            let value = ["left", "left", "left", "right", "right", "right"]
                .into_iter()
                .enumerate()
                .fold(
                    assigned(body, target)?.to_owned(),
                    |value, (index, bank)| value.replace(&format!("COLOR_TINT[{index}]"), bank),
                );
            translate_expression(
                &value,
                &[("left", "left"), ("right", "right"), ("vData", "data")],
            )
        };
        let tint = tint_expression("vColor.rgb +")?;
        let opacity = tint_expression("vColor.a *")?;
        Some(format!(
            "const float EU4_BORDER_SHADOW_WEIGHT = {shadow};\n\
             vec2 eu4_border_uv(float along, float across) {{ return {uv}; }}\n\
             vec4 eu4_border_tint(vec4 diffuse, vec4 data, vec4 left, vec4 right) {{\n\
             diffuse.rgb += {tint};\n\
             diffuse.a *= {opacity};\n\
             return diffuse;\n}}\n\
             float eu4_border_shade(float shadow) {{ return {shadow_rgb}; }}\n\
             vec4 eu4_selection_border(vec4 ink, vec4 selection, float amount, float across, float shadow, out float glow) {{\n\
             glow = {glow};\n\
             ink.rgb = {rgb};\n\
             ink.rgb *= eu4_border_shade(shadow);\n\
             return vec4(ink.rgb, {alpha});\n}}\n"
        ))
    }

    /// 从历史政治地图的占领入口提取条纹采样坐标及颜色混合。
    /// 地图提供世界坐标、占领者颜料和贴图遮罩；入口缺失或表达式超出范围时返回空。
    pub fn occupation_color(&self) -> Option<String> {
        let body = self
            .shared_code()
            .find_map(|code| function_body(code, "float3 calculate_secondary("))?;
        let body = without_comments(body)?;
        let sample = assigned(&body, "float4 vMask")?.trim();
        let uv = sample
            .strip_prefix("tex2D")?
            .trim()
            .strip_prefix('(')?
            .split_once(',')?
            .1
            .trim()
            .strip_suffix(".rgba")?
            .trim()
            .strip_suffix(')')?;
        let uv = translate_expression(uv, &[("vPos", "position")])?;
        let paint = translate_expression(
            returned(&body)?,
            &[
                ("vColor", "color"),
                ("vSample", "occupation"),
                ("vMask", "mask"),
            ],
        )?;
        Some(format!(
            "#define SOURCE_OCCUPATION\n\
             vec2 eu4_occupation_uv(vec2 position) {{ return {uv}; }}\n\
             vec3 eu4_occupation_color(vec3 color, vec4 occupation, vec4 mask) {{ return {paint}; }}\n"
        ))
    }
}
