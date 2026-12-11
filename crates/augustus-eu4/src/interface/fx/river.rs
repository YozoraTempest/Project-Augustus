// SPDX-License-Identifier: GPL-3.0-only

use super::{FxSource, translate_expression};

impl FxSource {
    /// 将 river 入口的河床叠色、水面混色、漫反射和高光转换为地图着色函数。
    /// 调用方传入贴图采样、法线、光线和岸距；源文件缺少支持的运算时返回空。
    pub fn river_color(&self) -> Option<String> {
        let pixel = self.effect("river")?.pixel?;
        let pixel = without_comments(pixel)?;
        let (_, body) = pixel.split_once('{')?;
        let overlay = assigned(body, "vBottom")?
            .trim()
            .strip_prefix("GetOverlay")?
            .trim()
            .strip_prefix('(')?
            .trim()
            .strip_suffix(')')?;
        let overlay = translate_expression(
            &format!("lerp({overlay})"),
            &[("vBottom", "bed"), ("ColorMap", "overlay")],
        )?;
        let color = expression(
            body,
            "float3 vColor",
            &[("vBottom", "bed"), ("vWaterSurface", "skin")],
        )?;
        let across = assigned(body, "float vSpecRemove")?.replace("In.vUV.w", "across");
        let remove = translate_expression(&across, &[("across", "across")])?;
        let width = expression(body, "float vSpecWidth", &[])?;
        let gain = expression(body, "float vSpecMultiplier", &[])?;
        let spec = expression(
            body,
            "float specular",
            &[
                ("H", "halfway"),
                ("vSurfaceNormal", "surface_normal"),
                ("vSpecWidth", "width"),
                ("vSpecMultiplier", "gain"),
                ("vSpecRemove", "center"),
                ("vWaterSurface", "skin"),
            ],
        )?;

        let lighting = self.shared_code().find_map(|code| {
            let (_, signature) = code.split_once("float3 CalculateLighting(")?;
            let (signature, body) = signature.split_once('{')?;
            signature
                .contains("vLightIntensity")
                .then_some(body.split_once('}')?.0)
        })?;
        let ambient = self.layer_constant("AMBIENT")?;
        let diffuse = self.layer_constant("LIGHT_DIFFUSE")?;
        let intensity = self.layer_constant("LIGHT_INTENSITY")?;
        let normal = expression(
            lighting,
            "float NdotL",
            &[("vNormal", "bed_normal"), ("vLightDirection", "incoming")],
        )?;
        let lambert = expression(lighting, "float vHalfLambert", &[("NdotL", "facing")])?;
        let squared = translate_expression(
            assigned(lighting, "vHalfLambert *")?,
            &[("vHalfLambert", "light")],
        )?;
        let lit = expression(
            lighting,
            "vHalfLambert",
            &[("vAmbient", "ambient"), ("vHalfLambert", "light")],
        )?;
        let lit_color = translate_expression(
            returned(lighting)?,
            &[
                ("vHalfLambert", "light"),
                ("vColor", "color"),
                ("vLightDiffuse", "diffuse"),
                ("vLightIntensity", "intensity"),
            ],
        )?;
        let compose = self.shared_code().find_map(|code| {
            let (_, signature) = code.split_once("float3 ComposeSpecular(")?;
            let (signature, body) = signature.split_once('{')?;
            signature
                .split_whitespace()
                .any(|word| word == "float")
                .then_some(returned(body.split_once('}')?.0)?)
        })?;
        let output = translate_expression(compose, &[("vColor", "color"), ("vSpecular", "glint")])?;
        let snow = self.river_snow(body)?;
        let shadow = self.layer_shadow_weight(body)?;
        let shade = expression(body, "vColor *", &[("fShadowTerm", "shadow")])?;
        let output_scale = translate_expression(
            returned(body)?
                .rsplit_once(')')?
                .1
                .trim()
                .strip_prefix('*')?,
            &[("fShadowTerm", "shadow")],
        )?;
        Some(format!(
            "{snow}const float EU4_RIVER_SHADOW_WEIGHT = {shadow};\n\
             vec4 eu4_river_color(vec3 bed, vec4 skin, vec3 overlay, vec3 bed_normal, vec3 surface_normal, vec3 incoming, vec3 halfway, float across, float bank, vec3 position, float seasonal_snow, sampler2D fow_diffuse, float shadow) {{\n\
             bed = {overlay};\n\
             vec3 color = {color};\n\
             color = eu4_river_snow(color, position, surface_normal.z, seasonal_snow, fow_diffuse);\n\
             float ambient = {ambient};\n\
             vec3 diffuse = {diffuse};\n\
             float intensity = {intensity};\n\
             float facing = {normal};\n\
             float light = {lambert};\n\
             light *= {squared};\n\
             light = {lit};\n\
             color = {lit_color};\n\
             color *= {shade};\n\
             float center = {remove};\n\
             float width = {width};\n\
             float gain = {gain};\n\
             float glint = ({spec}) * bank * skin.a;\n\
             return vec4({output}, 1.0) * ({output_scale});\n}}\n"
        ))
    }

    fn river_snow(&self, pixel: &str) -> Option<String> {
        pixel.split(';').map(str::trim).find_map(|statement| {
            let (name, value) = statement.split_once('=')?;
            (name.trim() == "vColor" && value.trim().starts_with("ApplyWaterSnow")).then_some(())
        })?;
        let water = self
            .shared_code()
            .find_map(|code| function_body(code, "float3 ApplyWaterSnow("))?;
        let snow_color = returned(water)?
            .rsplit_once(',')?
            .1
            .trim()
            .strip_suffix(')')?
            .trim();
        let snow_color = self
            .layer_constant(snow_color)
            .or_else(|| translate_expression(snow_color, &[]))?;
        let body = self.shared_code().find_map(|code| {
            let (_, after) = code.split_once("float3 ApplySnow(")?;
            let (parameters, _) = after.split_once('{')?;
            parameters
                .contains("vSnowColor")
                .then_some(function_body(code, "float3 ApplySnow(")?)
        })?;
        let body = without_comments(body)?;
        let start = self.layer_constant("SNOW_START_HEIGHT")?;
        let ridge = self.layer_constant("SNOW_RIDGE_START_HEIGHT")?;
        let normal = self.layer_constant("SNOW_NORMAL_START")?;
        let bindings = [
            ("SNOW_START_HEIGHT", start.as_str()),
            ("SNOW_RIDGE_START_HEIGHT", ridge.as_str()),
            ("SNOW_NORMAL_START", normal.as_str()),
            ("vPos", "position"),
            ("vNormal.y", "up"),
            ("FoWDiffuse", "fow_diffuse"),
            ("vNoise", "noise"),
            ("vIsSnow", "seasonal_snow"),
            ("vSnow", "snow"),
            ("vFrost", "frost"),
            ("vSnowFade", "height_fade"),
            ("vNormalFade", "slope_fade"),
            ("vSnowTexture", "crystal"),
            ("vSnowColor", snow_color.as_str()),
            ("vColor", "color"),
        ];
        let part = |target| expression(&body, target, &bindings);
        Some(format!(
            "vec3 eu4_river_snow(vec3 color, vec3 position, float up, float seasonal_snow, sampler2D fow_diffuse) {{\n\
             float height_fade = {};\n\
             float slope_fade = {};\n\
             if (height_fade <= 0.0 || slope_fade <= 0.0 || seasonal_snow <= 0.0) return color;\n\
             float noise = {};\n\
             float crystal = {};\n\
             noise += {};\n\
             noise = {};\n\
             float snow = {};\n\
             float frost = {};\n\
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
        ))
    }

    pub(super) fn layer_constant(&self, name: &str) -> Option<String> {
        self.shared_code().flat_map(str::lines).find_map(|line| {
            let (key, value) = line.split_once('=')?;
            let mut key: Vec<_> = key.split_whitespace().collect();
            if key.starts_with(&["const", "static"]) {
                key.swap(0, 1);
            }
            matches!(key.as_slice(), ["static", "const", "float" | "float3", key] if *key == name)
                .then(|| translate_expression(value.split_once(';')?.0, &[]))?
        })
    }

    pub(super) fn layer_shadow_weight(&self, body: &str) -> Option<String> {
        let weight = assigned(body, "float fShadowTerm")?
            .trim()
            .strip_prefix("GetShadowScaled")?
            .split_once('(')?
            .1
            .split_once(',')?
            .0
            .trim();
        self.layer_constant(weight)
            .or_else(|| translate_expression(weight, &[]))
    }
}

pub(super) fn without_comments(source: &str) -> Option<String> {
    let mut code = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    while let Some(start) = code.find("/*") {
        let end = start + code[start..].find("*/")? + 2;
        code.replace_range(start..end, " ");
    }
    Some(code)
}

pub(super) fn function_body<'a>(code: &'a str, signature: &str) -> Option<&'a str> {
    Some(
        code.split_once(signature)?
            .1
            .split_once('{')?
            .1
            .split_once('}')?
            .0,
    )
}

pub(super) fn assigned<'a>(body: &'a str, target: &str) -> Option<&'a str> {
    body.split(';').find_map(|statement| {
        let (left, right) = statement.split_once('=')?;
        left.split_whitespace()
            .eq(target.split_whitespace())
            .then_some(right)
    })
}

fn expression(body: &str, target: &str, bindings: &[(&str, &str)]) -> Option<String> {
    translate_expression(assigned(body, target)?, bindings)
}

pub(super) fn returned(body: &str) -> Option<&str> {
    body.split(';')
        .find_map(|statement| statement.trim().strip_prefix("return "))
}
