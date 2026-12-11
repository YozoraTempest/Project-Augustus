// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Programs,
    hlsl_lower::{assigned, function_body, returned, without_comments},
    translate_expression,
};

impl Programs<'_> {
    /// 转译 terrain 入口使用的图集、季节着色、积雪和光照。
    /// 地图提供纹理坐标、季节相位和入射光；源表达式超出支持范围时返回空。
    pub fn terrain_lighting(&self) -> Option<String> {
        let pixel = self.effect("terrain")?.pixel?;
        if !pixel.contains("CalculateMapLighting(") || !pixel.contains("TERRAIN_TILE_FREQ") {
            return None;
        }
        let constant = |name| self.layer_constant(name);
        let frequency = constant("TERRAIN_TILE_FREQ")?;
        let material = self.terrain_material(pixel)?;
        let snow = self.terrain_snow(pixel)?;
        let wrapper = self.shared_code().find_map(|code| {
            let (_, tail) = code.split_once("float3 CalculateMapLighting(")?;
            let (_, body) = tail.split_once('{')?;
            let body = body.split_once('}')?.0;
            Some(
                body.trim()
                    .strip_prefix("return ")?
                    .trim()
                    .strip_prefix("CalculateLighting")?
                    .trim()
                    .strip_prefix('(')?
                    .split_once(')')?
                    .0,
            )
        })?;
        let mut values = wrapper.split(',').map(str::trim);
        for name in ["vColor", "vNormal", "vLightDir"] {
            if values.next()? != name {
                return None;
            }
        }
        let ambient = constant(values.next()?)?;
        let diffuse = constant(values.next()?)?;
        let intensity = constant(values.next()?)?;
        if values.next().is_some() {
            return None;
        }
        let lighting = self.shared_code().find_map(|code| {
            let (_, tail) = code.split_once("float3 CalculateLighting(")?;
            let (signature, body) = tail.split_once('{')?;
            signature
                .contains("vLightIntensity")
                .then(|| body.split_once('}').map(|(body, _)| body))?
        })?;
        let mut bindings = vec![
            ("vColor", "color"),
            ("vNormal", "normal"),
            ("vLightDirection", "incoming"),
            ("vAmbient", "ambient"),
            ("vLightDiffuse", "diffuse"),
            ("vLightIntensity", "intensity"),
        ];
        let mut statements = String::new();
        let clean = lighting
            .lines()
            .map(|line| line.split("//").next().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        let mut returned = false;
        for statement in clean.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if returned {
                return None;
            }
            if let Some(expr) = statement.strip_prefix("return ") {
                let output = translate_expression(expr, &bindings)?;
                statements.push_str(&format!("    return {output};\n"));
                returned = true;
                continue;
            }
            let (target, expr) = statement.split_once('=')?;
            let output = translate_expression(expr, &bindings)?;
            let translated = match target.split_whitespace().collect::<Vec<_>>().as_slice() {
                ["float", "NdotL"] => {
                    bindings.push(("NdotL", "facing"));
                    "float facing ="
                }
                ["float", "vHalfLambert"] => {
                    bindings.push(("vHalfLambert", "lambert"));
                    "float lambert ="
                }
                ["vHalfLambert", "*"] => "lambert *=",
                ["vHalfLambert"] => "lambert =",
                _ => return None,
            };
            statements.push_str(&format!("    {translated} {output};\n"));
        }
        returned.then(|| {
            format!(
                "{material}{snow}const float EU4_TERRAIN_TILE_FREQ = {frequency};\n\
             vec3 eu4_terrain_light(vec3 color, vec3 normal, vec3 incoming) {{\n\
                 float ambient = {ambient}, intensity = {intensity};\n\
                 vec3 diffuse = {diffuse};\n\
             {statements}}}\n"
            )
        })
    }

    fn terrain_material(&self, pixel: &str) -> Option<String> {
        let pixel = without_comments(pixel)?;
        let alpha = line_expression(&pixel, "const float vAlphaFactor", &[])?;
        let atlas = |target| {
            translate_expression(
                assigned(&pixel, target)?,
                &[
                    ("vAlphaFactor", &alpha),
                    ("vFrac", "frac"),
                    ("ColorLU.a", "opacity.x"),
                    ("ColorRU.a", "opacity.y"),
                    ("vTerrainDiffuseSample.a", "opacity.z"),
                    ("ColorRD.a", "opacity.w"),
                    ("vTestFrac", "horiz"),
                    ("vTestRemainder", "opacity_weight"),
                    ("vTest", "weight"),
                    ("yWeights", "vertical"),
                ],
            )
        };
        let horiz = atlas("float4 vTestFrac")?;
        let opacity_weight = atlas("float4 vTestRemainder")?;
        let weight = atlas("float4 vTest")?;
        let vertical = atlas("float2 yWeights")?;
        let factors = atlas("float3 vBlendFactors")?;
        let season = line_expression(
            &pixel,
            "float3 TerrainColor",
            &[
                ("TerrainColorTint", "first"),
                ("TerrainColorTintSecond", "second"),
                ("Input.uv2", "uv"),
                (
                    "vBorderLookup_HeightScale_UseMultisample_SeasonLerp.w",
                    "phase",
                ),
            ],
        )?;
        let mut mixes = pixel.lines().filter_map(|line| {
            let (_, args) = assigned(line, "vTerrainDiffuseSample.rgb")?
                .trim()
                .strip_prefix("GetOverlay")?
                .split_once('(')?;
            let (_, amount) = args.trim_end().strip_suffix(')')?.rsplit_once(',')?;
            translate_expression(amount, &[])
        });
        let terrain_mix = mixes.next()?;
        let political_mix = mixes.next()?;
        let overlay = self
            .shared_code()
            .find_map(|code| function_body(code, "float3 GetOverlay("))?;
        let variables = [
            ("vColor", "color"),
            ("vOverlay", "tint"),
            ("vOverlayPercent", "amount"),
            ("res", "overlaid"),
        ];
        let mut channels = String::new();
        for channel in ["r", "g", "b"] {
            let expression = assigned(overlay, &format!("res.{channel}"))?;
            let parsed = if let Some((condition, terms)) = expression.split_once('?') {
                let (on_true, on_false) = terms.split_once(':')?;
                let (left, right) = condition.split_once('<')?;
                let left = translate_expression(left, &variables)?;
                let right = translate_expression(right, &variables)?;
                let on_true = translate_expression(on_true, &variables)?;
                let on_false = translate_expression(on_false, &variables)?;
                format!("{left} < {right} ? {on_true} : {on_false}")
            } else {
                translate_expression(expression, &variables)?
            };
            channels.push_str(&format!("    overlaid.{channel} = {parsed};\n"));
        }
        let overlay = translate_expression(returned(overlay)?, &variables)?;
        let grey = self.layer_constant("GREYIFY")?;
        let blend = line_expression(&pixel, "float2 vBlend", &[])?;
        let ink = pixel.lines().find_map(|line| {
            line_expression(
                line,
                "vOut",
                &[
                    ("vTerrainDiffuseSample.rgb", "paper"),
                    ("GREYIFY", "greyscale"),
                    ("vColorMapSample.rgb", "pigment"),
                    ("vBlend", "balance"),
                ],
            )
        })?;
        Some(format!(
            "vec4 eu4_terrain_weights(vec4 opacity, vec2 frac) {{\n\
                 vec4 horiz = {horiz};\n\
                 vec4 opacity_weight = {opacity_weight};\n\
                 vec4 weight = {weight};\n\
                 vec2 vertical = {vertical};\n\
                 vec3 factors = {factors};\n\
                 return vec4(vec2(factors.x, 1.0 - factors.x) * (1.0 - factors.z), vec2(factors.y, 1.0 - factors.y) * factors.z);\n}}\n\
             vec3 eu4_terrain_season(sampler2D first, sampler2D second, vec2 uv, float phase) {{ return {season}; }}\n\
             vec3 eu4_terrain_overlay(vec3 color, vec3 tint, bool political) {{\n\
                 float amount = political ? {political_mix} : {terrain_mix};\n\
                 vec3 overlaid;\n\
             {channels}    return {overlay};\n}}\n\
             vec3 eu4_terrain_ink(vec3 paper, vec3 pigment) {{\n\
                 vec3 greyscale = {grey};\n\
                 vec2 balance = {blend};\n\
                 return {ink};\n}}\n"
        ))
    }

    fn terrain_snow(&self, pixel: &str) -> Option<String> {
        if !pixel.contains("ApplySnow(") {
            return None;
        }
        let code = self
            .shared_code()
            .find(|code| code.contains("float GetSnow("))?;
        let snow_wrapper = code.split_once("float3 ApplySnow(")?.1.split_once('}')?.1;
        let snow_color = returned(function_body(snow_wrapper, "float3 ApplySnow(")?)?
            .rsplit_once(',')?
            .1
            .trim()
            .strip_suffix(')')?
            .trim();
        let body = without_comments(function_body(code, "float3 ApplySnow(")?)?;
        let snow_color = self.layer_constant(snow_color)?;
        let height = self.layer_constant("SNOW_START_HEIGHT")?;
        let ridge = self.layer_constant("SNOW_RIDGE_START_HEIGHT")?;
        let slope = self.layer_constant("SNOW_NORMAL_START")?;
        let state = translate_expression(
            returned(function_body(code, "float GetSnow(")?)?,
            &[("vFoWColor", "climate"), ("vFoWOpacity_Time.z", "phase")],
        )?;
        let bindings = [
            ("SNOW_START_HEIGHT", height.as_str()),
            ("SNOW_RIDGE_START_HEIGHT", ridge.as_str()),
            ("SNOW_NORMAL_START", slope.as_str()),
            ("vSnowColor", "snow_color"),
            ("vPos", "position"),
            ("vNormal", "normal"),
            ("FoWDiffuse", "weather"),
            ("vNoise", "noise"),
            ("vIsSnow", "winter"),
            ("vSnow", "snow"),
            ("vFrost", "frost"),
            ("vSnowFade", "height_fade"),
            ("vNormalFade", "slope_fade"),
            ("vSnowTexture", "crystal"),
            ("vColor", "color"),
        ];
        let part = |target| translate_expression(assigned(&body, target)?, &bindings);
        Some(format!(
            "vec3 eu4_terrain_snow(vec3 color, vec3 position, inout vec3 normal, vec4 climate, float phase, sampler2D weather) {{\n\
                 vec3 snow_color = {snow_color};\n\
                 float winter = {state};\n\
                 float height_fade = {};\n\
                 float slope_fade = {};\n\
                 float noise = {};\n\
                 float crystal = {};\n\
                 noise += {};\n\
                 noise = {};\n\
                 float snow = {};\n\
                 float frost = {};\n\
                 color = {};\n\
                 normal.y += {};\n\
                 normal = {};\n\
                 return {};\n}}\n",
            part("float vSnowFade")?,
            part("float vNormalFade")?,
            part("float vNoise")?,
            part("float vSnowTexture")?,
            part("vNoise +")?,
            part("vNoise")?,
            part("float vSnow")?,
            part("float vFrost")?,
            part("vColor")?,
            part("vNormal.y +")?,
            part("vNormal")?,
            translate_expression(returned(&body)?, &bindings)?,
        ))
    }
}

fn line_expression(source: &str, target: &str, bindings: &[(&str, &str)]) -> Option<String> {
    source
        .lines()
        .find_map(|line| translate_expression(assigned(line, target)?, bindings))
}
