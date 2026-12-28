// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Programs,
    hlsl_lower::{replace_tokens, without_comments},
    translate_expression,
};

impl Programs<'_> {
    /// 翻译边界效果的泡沫颜色和透明度，岸线几何及覆盖率由地图提供。
    pub fn water_foam(&self) -> Option<String> {
        let pixel = without_line_comments(self.effect("WaterFoam")?.pixel?);
        let expression = pixel.split_once("return ")?.1.split_once(';')?.0;
        let foam = translate_expression(
            expression,
            &[("Input.uv", "at"), ("WaterFoamDiffuse", "foam_art")],
        )?;
        Some(format!(
            "vec4 eu4_water_foam(sampler2D foam_art, vec2 at) {{ return {foam}; }}\n"
        ))
    }

    /// 翻译海面或湖面的波浪、结冰和屏幕折射运算；纹理坐标与冬季权重由地图绘制器提供。
    pub fn water_surface(&self, effect: &str) -> Option<String> {
        let suffix = match effect {
            "water" => "sea",
            "PdxLake" => "lake",
            _ => return None,
        };
        let pixel =
            without_comments(&self.effect(effect)?.pixel?.replace("/*normalWaves +*/", ""))?
                .replace("GetSnow(vFoWColor)", "winter")
                .replace("Input.screen_pos.z / Input.screen_pos.w", "projected_depth");
        let (_, wave) = pixel.split_once("float3 CalcWaterNormal(")?;
        let (wave, _) = wave.split_once('}')?;
        let tile = self
            .shared_code()
            .find_map(|code| assignment(code, "static const float WATER_TILE", &[]))?;
        let speed = self
            .shared_code()
            .find_map(|code| assignment(code, "static const float WATER_TIME_SCALE", &[]))?;
        let time_scale = self
            .shared_code()
            .find_map(|code| assignment(code, "const static float vTimeScale", &[]))?;
        let wave_expr = |target| {
            assignment(
                wave,
                target,
                &[
                    ("vTime_HalfPixelOffset.x", "clock"),
                    ("vTimeSpeed", "speed"),
                    ("vScaledTime", "tick"),
                    ("vScaleUV", "tile"),
                    ("uv", "at"),
                    ("uv1", "uv1"),
                    ("uv2", "uv2"),
                    ("noiseScale", "frequency"),
                    ("time1", "time1"),
                    ("time2", "time2"),
                    ("WaterNoise", "noise"),
                    ("noiseNormal1", "wave1"),
                    ("noiseNormal2", "wave2"),
                ],
            )
        };
        let tick = wave_expr("float vScaledTime")?;
        let wave_tile = wave_expr("float vScaleUV")?;
        let time1 = wave_expr("float2 time1")?;
        let time2 = wave_expr("float2 time2")?;
        let uv1 = wave_expr("float2 uv1")?;
        let uv2 = wave_expr("float2 uv2")?;
        let frequency = wave_expr("float noiseScale")?;
        let wave1 = wave_expr("float3 noiseNormal1")?;
        let wave2 = wave_expr("float3 noiseNormal2")?;
        let normal = wave_expr("float3 normalNoise")?;
        let (_, ice) = pixel.split_once("float4 ApplyIce(")?;
        let (ice, _) = ice.split_once('}')?;
        let ice_expr = |target| {
            assignment(
                ice,
                target,
                &[
                    ("winter", "winter"),
                    ("vSnow", "snow"),
                    ("vIceFade", "ice"),
                    ("vPos", "pixel"),
                    ("FoWDiffuse", "weather"),
                    ("MAP_SIZE_Y", "map_height"),
                    ("vMapLimitFade", "latitude"),
                    ("vIceNoise", "grain"),
                    ("vNormal", "normal"),
                    ("IceNormal", "ice_normal"),
                    ("IceDiffuse", "ice_diffuse"),
                    ("vIceUV", "uv"),
                    ("vColor", "tint"),
                    ("vIceColor", "ice_color"),
                ],
            )
        };
        let snow = ice_expr("float vSnow")?;
        let ice_base = ice_expr("vIceFade")?;
        let grain = ice_expr("float vIceNoise")?;
        let latitude = ice_expr("float vMapLimitFade")?;
        let ice_level = ice
            .lines()
            .rev()
            .find_map(|line| assignment(line, "vIceFade", &[("vIceFade", "ice")]))?;
        let ice_normal = ice_expr("vNormal")?;
        let ice_color = ice_expr("float4 vIceColor")?;
        let ice_tint = ice_expr("vColor")?;
        let distortion = assignment(
            &pixel,
            "float vRefractionScale",
            &[("projected_depth", "depth")],
        )?;
        let (_, desktop) = pixel.split_once("tex2D( WaterRefraction")?;
        let (_, offset) = desktop.split_once(" - ")?;
        let offset = translate_expression(
            offset.split_once(')')?.0,
            &[("normal", "normal"), ("vRefractionScale", "scale")],
        )?;
        let opacity = if effect == "water" {
            sea_opacity(&pixel).unwrap_or_default()
        } else {
            String::new()
        };
        Some(format!(
            "{opacity}vec3 eu4_{suffix}_waves(sampler2D noise, vec2 uv, float clock) {{\n\
             vec2 at = uv * {tile};\n\
             float speed = ({time_scale}) * {speed}, tick = {tick}, tile = {wave_tile};\n\
             vec2 time1 = {time1}, time2 = {time2}, uv1 = {uv1}, uv2 = {uv2};\n\
             float frequency = {frequency};\n\
             vec3 wave1 = {wave1}, wave2 = {wave2};\n\
             return normalize({normal}).xzy;\n}}\n\
             vec3 eu4_{suffix}_ice(sampler2D weather, sampler2D ice_normal, sampler2D ice_diffuse, vec2 pixel, vec2 uv, float map_height, float winter, inout vec3 normal, vec3 color, out float ice) {{\n\
             float snow = {snow};\n\
             ice = {ice_base};\n\
             float grain = {grain}, latitude = {latitude};\n\
             ice *= grain * latitude;\n\
             ice = {ice_level};\n\
             if (ice <= 0.0) return color;\n\
             normal = {ice_normal};\n\
             vec4 tint = vec4(color, 1.0), ice_color = {ice_color};\n\
             return ({ice_tint}).rgb;\n}}\n\
             vec2 eu4_{suffix}_refraction(vec3 normal, float depth) {{\n\
             float scale = {distortion};\n\
             return {offset};\n}}\n"
        ))
    }

    /// 将指定海面或湖面入口的反射混色和高光合成表达式转换成 Godot 函数。
    /// 输入使用调用方已有的法线、光线、从相机指向水面的视线及水下颜色；无法翻译时返回空。
    pub fn water_reflection(&self, effect: &str) -> Option<String> {
        let function = match effect {
            "water" => "eu4_sea_reflection",
            "PdxLake" => "eu4_lake_reflection",
            _ => return None,
        };
        let pixel = without_line_comments(self.effect(effect)?.pixel?);
        let (_, main) = pixel.split_once("PDX_COLOR")?;
        let shadow = self
            .layer_shadow_weight(main)
            .map_or_else(String::new, |weight| {
                let prefix = function.to_ascii_uppercase();
                format!("#define {prefix}_SHADOW\nconst float {prefix}_WEIGHT = {weight};\n")
            });
        let bias = assignment(main, "float fresnelBias", &[])?;
        let facing = assignment(
            main,
            "float fresnel",
            &[("vEyeDir", "eye_ray"), ("normal", "normal")],
        )?;
        let fresnel = assignment(
            main,
            "fresnel",
            &[("fresnelBias", "bias"), ("fresnel", "facing")],
        )?;
        let ice_fresnel = assignment(main, "fresnel *", &[("vIceFade", "ice")])?;
        let refraction = assignment(
            main,
            "refractiveColor",
            &[
                ("refractiveColor", "bed_color"),
                ("waterColor.rgb", "tint"),
                ("vIceFade", "ice"),
            ],
        )?;
        let color = assignment(
            main,
            "float3 outColor",
            &[
                ("refractiveColor", "below"),
                ("reflectiveColor", "sky"),
                ("fresnel", "fresnel"),
            ],
        )?;
        let width = assignment(main, "float vSpecWidth", &[("MAP_SIZE_X", "map_width")])?;
        let gain = assignment(main, "float vSpecMultiplier", &[])?;
        let specular = assignment(
            main,
            "float specular",
            &[
                ("H", "halfway"),
                ("normal", "normal"),
                ("vSpecWidth", "width"),
                ("vSpecMultiplier", "gain"),
            ],
        )?;
        let compose = self.shared_code().find_map(|code| {
            let (_, tail) = code.split_once("float3 ComposeSpecular(")?;
            let (params, tail) = tail.split_once(')')?;
            // 原版另有一个向量重载；水面的高光值是标量。
            let params: Vec<_> = params.split_whitespace().collect();
            let ["float3", color, "float", specular] = params.as_slice() else {
                return None;
            };
            let (_, body) = tail.split_once('{')?;
            let expression = body
                .trim_start()
                .strip_prefix("return ")?
                .split_once(';')?
                .0;
            translate_expression(
                expression,
                &[(color.trim_end_matches(','), "color"), (specular, "glint")],
            )
        })?;
        Some(format!(
            "{shadow}vec3 {function}(vec3 bed_color, vec3 tint, vec3 sky, vec3 eye_ray, vec3 normal, vec3 halfway, float map_width, float ice, float shadow) {{\n\
             float bias = {bias};\n\
             float facing = {facing};\n\
             float fresnel = {fresnel};\n\
             fresnel *= {ice_fresnel};\n\
             float width = {width};\n\
             float gain = {gain};\n\
             float glint = {specular};\n\
             vec3 below = {refraction};\n\
             vec3 color = ({color}) * shadow;\n\
             return {compose};\n}}\n"
        ))
    }

    /// 将 underwater 地形入口的水深雾化和地图照明转换成函数，供折射底色使用。
    pub fn underwater_color(&self) -> Option<String> {
        let pixel = without_line_comments(self.effect("underwater")?.pixel?)
            .replace("Input.prepos.y", "height");
        let height_min = assignment(&pixel, "float vMin", &[])?;
        let height_max = assignment(&pixel, "float vMax", &[])?;
        let fog = assignment(
            &pixel,
            "float vWaterFog",
            &[("height", "height"), ("vMin", "low"), ("vMax", "high")],
        )?;
        let diffuse = assignment(
            &pixel,
            "diffuseColor",
            &[
                ("diffuseColor", "bed"),
                ("waterColorTint", "tint"),
                ("vWaterFog", "fog"),
            ],
        )?;
        let fade = assignment(
            &pixel,
            "float vFog",
            &[
                ("height", "height"),
                ("WATER_HEIGHT_RECP_SQUARED", "inverse_height_sq"),
                ("WATER_HEIGHT_RECP", "inverse_height"),
            ],
        )?;
        let constant = |kind, name, bindings: &[(&str, &str)]| {
            self.shared_code().find_map(|source| {
                ["const static", "static const"]
                    .into_iter()
                    .find_map(|decl| assignment(source, &format!("{decl} {kind} {name}"), bindings))
            })
        };
        let water_height = constant("float", "WATER_HEIGHT", &[])?;
        let clip_height = constant("float", "TERRAIN_WATER_CLIP_HEIGHT", &[])?;
        let inverse_height = constant(
            "float",
            "WATER_HEIGHT_RECP",
            &[("WATER_HEIGHT", "water_height")],
        )?;
        let inverse_height_sq = constant(
            "float",
            "WATER_HEIGHT_RECP_SQUARED",
            &[("WATER_HEIGHT_RECP", "inverse_height")],
        )?;
        let ambient = constant("float", "MAP_AMBIENT", &[])?;
        let light_color = constant("float3", "MAP_LIGHT_DIFFUSE", &[])?;
        let intensity = constant("float", "MAP_LIGHT_INTENSITY", &[])?;
        let lighting = self.shared_code().find_map(|source| {
            source
                .split_once("float3 CalculateLighting(")?
                .1
                .split_once('{')?
                .1
                .split_once('}')
                .map(|(body, _)| body)
        })?;
        let facing = assignment(
            lighting,
            "float NdotL",
            &[
                ("vNormal", "normal * light_fade"),
                ("vLightDirection", "light_ray"),
            ],
        )?;
        let lambert = assignment(lighting, "float vHalfLambert", &[("NdotL", "facing")])?;
        let square = assignment(lighting, "vHalfLambert *", &[("vHalfLambert", "lambert")])?;
        let ambient_mix = assignment(
            lighting,
            "vHalfLambert",
            &[("vAmbient", "ambient"), ("vHalfLambert", "lambert")],
        )?;
        let result = translate_expression(
            lighting.split_once("return")?.1.split_once(';')?.0,
            &[
                ("vHalfLambert", "lambert"),
                ("vColor", "diffuse"),
                ("vLightDiffuse", "light_color"),
                ("vLightIntensity", "intensity"),
            ],
        )?;
        Some(format!(
            "const float EU4_WATER_HEIGHT = {water_height};\n\
             const float EU4_TERRAIN_WATER_CLIP = {clip_height};\n\
             vec3 eu4_underwater_color(vec3 bed, vec3 tint, vec3 normal, vec3 light_ray, float height) {{\n\
             float low = {height_min}, high = {height_max};\n\
             float fog = {fog};\n\
             vec3 diffuse = {diffuse};\n\
             float water_height = {water_height}, inverse_height = {inverse_height};\n\
             float inverse_height_sq = {inverse_height_sq};\n\
             float light_fade = {fade};\n\
             float ambient = {ambient}, intensity = {intensity};\n\
             vec3 light_color = {light_color};\n\
             float facing = {facing};\n\
             float lambert = {lambert};\n\
             lambert *= {square};\n\
             lambert = {ambient_mix};\n\
             return {result};\n}}\n"
        ))
    }
}

/// 读取海面像素入口的高度归一化、岸线渐变和最终透明度；缺少高度采样时保留矢量岸线。
fn sea_opacity(pixel: &str) -> Option<String> {
    let sample = replace_tokens(pixel, "tex2D(HeightTexture, Input.uv).x", "elevation");
    let sample = sample.lines().find(|line| line.contains("elevation"))?;
    let height = assignment(sample, "float waterHeight", &[("elevation", "elevation")])?;
    let divisor = assignment(pixel, "waterHeight /", &[])?;
    let bindings = [("waterHeight", "level")];
    let level = assignment(pixel, "waterHeight", &bindings)?;
    let output = pixel.rsplit_once("return float4")?.1.split_once(';')?.0;
    let alpha = translate_expression(
        output.trim().strip_suffix(')')?.rsplit_once(',')?.1,
        &bindings,
    )?;
    Some(format!(
        "#define SOURCE_SEA_OPACITY\nfloat eu4_sea_opacity(float elevation) {{\n\
         float level = ({height}) / ({divisor});\n\
         level = {level};\n\
         return clamp({alpha}, 0.0, 1.0);\n}}\n"
    ))
}

/// 丢掉行末注释，使改过排版的赋值仍按同一套表达式规则翻译。
fn without_line_comments(source: &str) -> String {
    source
        .lines()
        .filter_map(|line| line.split("//").next())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 从像素入口的赋值取得表达式，并按给定变量绑定翻译。
fn assignment(source: &str, target: &str, bindings: &[(&str, &str)]) -> Option<String> {
    source.lines().find_map(|line| {
        let (left, right) = line.split_once('=')?;
        if !left.split_whitespace().eq(target.split_whitespace()) {
            return None;
        }
        translate_expression(right.split_once(';')?.0, bindings)
    })
}
