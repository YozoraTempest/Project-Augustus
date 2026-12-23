// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Programs,
    hlsl_lower::{arity, functions, lower_tokens, replace_tokens, without_comments},
    translate_expression,
};
use augustus_eu4::{
    content::ContentStack,
    interface::fx::{FxSource, load_map_arrows},
};
use std::{collections::BTreeMap, fmt::Write};

pub(crate) struct MapArrow {
    pub name: String,
    pub diffuse: String,
    pub normal: String,
    pub specular: String,
    pub program: String,
}

pub(crate) fn map_arrows(content: &ContentStack) -> Result<Vec<MapArrow>, String> {
    let mut effects = BTreeMap::new();
    load_map_arrows(content)?
        .into_iter()
        .map(|arrow| {
            let reference = arrow.effect_reference;
            let program = match effects.entry(reference.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let source = FxSource::load(content, &reference).map_err(|e| e.to_string())?;
                    entry.insert(Programs(&source).map_arrow_program().ok_or_else(|| {
                        format!("{reference} 的 ArrowEffect 缺少顶点、片元或光照函数")
                    })?)
                }
            };
            Ok(MapArrow {
                name: arrow.name,
                diffuse: arrow.diffuse,
                normal: arrow.normal,
                specular: arrow.specular,
                program: program.clone(),
            })
        })
        .collect()
}

impl Programs<'_> {
    fn map_lighting(&self) -> Option<String> {
        let mut shader = self.map_constants(&[
            ("float", "AMBIENT"),
            ("vec3", "LIGHT_DIFFUSE"),
            ("float", "LIGHT_INTENSITY"),
        ])?;
        for parameters in [6, 2] {
            let (args, body) = self.shared_code().find_map(|shared| {
                functions(shared, "float3", "CalculateLighting")
                    .into_iter()
                    .find(|entry| arity(entry.args) == parameters)
                    .map(|entry| (entry.args, entry.body))
            })?;
            writeln!(
                shader,
                "vec3 CalculateLighting({}) {{ {} }}",
                lower(args),
                lower(body)
            )
            .ok()?;
        }
        Some(shader)
    }

    /// 从当前贸易路线效果读出光照与距离雾。缺少所需函数时返回空，使用贴图本色。
    pub(crate) fn trade_route_lighting(&self) -> Option<String> {
        let mut shader = self.map_lighting()?;
        shader.push_str(&self.map_constants(&[
            ("float", "FOG_BEGIN"),
            ("float", "FOG_END"),
            ("float", "FOG_MAX"),
            ("vec3", "FOG_COLOR"),
        ])?);
        let (args, body) = self.shared_code().find_map(|shared| {
            functions(shared, "float3", "ApplyDistanceFog")
                .into_iter()
                .find(|entry| arity(entry.args) == 2)
                .map(|entry| (entry.args, entry.body))
        })?;
        writeln!(
            shader,
            "vec3 ApplyDistanceFog({}) {{ {} }}",
            lower(args),
            lower(body)
        )
        .ok()?;
        Some(shader)
    }

    fn map_arrow_program(&self) -> Option<String> {
        let effect = self.effect("ArrowEffect")?;
        let mut shader = self.map_lighting()?;
        writeln!(
            shader,
            "ArrowVertex eu4_arrow_vertex(ArrowInput v, mat4 ViewProj) {{ {} }}",
            lower(entry(effect.vertex?)?)
        )
        .ok()?;
        writeln!(
            shader,
            "vec4 eu4_arrow_pixel(ArrowVertex v) {{ {} }}",
            lower(entry(effect.pixel?)?)
        )
        .ok()?;
        Some(shader)
    }

    /// 翻译 mapname 的顶点深度、字形采样及迷雾调用链；使用调用方的相机与视野纹理。
    pub fn map_name_program(&self) -> Option<String> {
        let effect = self.effect("mapname")?;
        let mut shader = self.map_constants(&[
            ("float", "FOG_BEGIN"),
            ("float", "FOG_END"),
            ("float", "FOG_MAX"),
            ("vec3", "FOG_COLOR"),
        ])?;
        let file = &self.units.last()?.text;
        let sampler = file
            .split_once("DiffuseTexture")?
            .1
            .split_once('{')?
            .1
            .split_once('}')?
            .0;
        let bias = sampler
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "MipMapLodBias").then(|| translate_expression(value, &[]))?
            })
            .unwrap_or_else(|| "0.0".into());
        writeln!(shader, "const float eu4_name_lod_bias = float({bias});").ok()?;
        self.map_fog_helpers(&mut shader, "eu4_name_visibility")?;
        writeln!(shader, "MapNameVertex eu4_map_name_vertex(MapNameInput v, mat4 ViewProjectionMatrix, vec3 vCamLookAtDir) {{ {} }}", map_name_lower(entry(effect.vertex?)?, "MapNameVertex")).ok()?;
        writeln!(
            shader,
            "vec4 eu4_map_name_pixel(MapNameVertex v) {{ {} }}",
            map_name_lower(entry(effect.pixel?)?, "MapNameVertex")
        )
        .ok()?;
        Some(shader)
    }

    /// 转译原版海峡标记的投影、纹理采样和迷雾入口，供地图地表渲染使用。
    pub fn strait_shader(&self) -> Option<String> {
        const TEMPLATE: &str = include_str!("../../../../godot/scenes/map/strait_marks.gdshader");
        const SLOT: &str = "// EU4_STRAIT_PROGRAM";
        let (before, after) = TEMPLATE.split_once(SLOT)?;
        if after.contains(SLOT) {
            return None;
        }
        Some(format!(
            "{before}#define SOURCE_STRAIT\n{}{after}",
            self.strait_program()?
        ))
    }

    fn strait_program(&self) -> Option<String> {
        let effect = self.effect("strait")?;
        let mut code = self.map_constants(&[
            ("float", "FOG_BEGIN"),
            ("float", "FOG_END"),
            ("float", "FOG_MAX"),
            ("vec3", "FOG_COLOR"),
        ])?;
        self.map_fog_helpers(&mut code, "eu4_strait_visibility")?;
        let (args, body) = self.shared_code().find_map(|shared| {
            functions(shared, "float", "GetTI")
                .into_iter()
                .map(|entry| (entry.args, entry.body))
                .next()
        })?;
        writeln!(code, "float GetTI({}) {{ {} }}", lower(args), lower(body)).ok()?;
        let body = |source| {
            Some(replace_tokens(
                &lower(entry(source)?),
                "ArrowVertex",
                "StraitVertex",
            ))
        };
        let vertex = body(effect.vertex?)?;
        let pixel = body(effect.pixel?)?;
        writeln!(code, "StraitVertex eu4_strait_vertex(StraitInput v, mat4 ViewProjectionMatrix, vec3 vCamLookAtDir) {{ {vertex} }}").ok()?;
        writeln!(code, "vec4 eu4_strait_pixel(StraitVertex v) {{ {pixel} }}").ok()?;
        Some(code)
    }

    fn map_fog_helpers(&self, shader: &mut String, visibility: &str) -> Option<()> {
        let bind_samplers = |code: &str| {
            replace_tokens(
                &replace_tokens(code, "FoWTexture", "coverage_page"),
                "FoWDiffuse",
                "cloud_page",
            )
        };
        for (ty, name, parameters) in [
            ("float3", "ApplyDistanceFog", 2),
            ("float4", "GetFoWColor", 2),
            ("float", "GetFoW", 3),
            ("float3", "ApplyDistanceFog", 4),
        ] {
            let (args, body) = self.shared_code().find_map(|shared| {
                functions(shared, ty, name)
                    .into_iter()
                    .find(|entry| arity(entry.args) == parameters)
                    .map(|entry| (entry.args, entry.body))
            })?;
            let body = replace_tokens(
                &lower(body),
                "texture(FoWTexture,",
                &format!("{visibility}("),
            );
            writeln!(
                shader,
                "{} {name}({}) {{ {} }}",
                lower(ty),
                bind_samplers(&lower(args)),
                bind_samplers(&body)
            )
            .ok()?;
        }
        Some(())
    }

    fn map_constants(&self, constants: &[(&str, &str)]) -> Option<String> {
        let mut output = String::new();
        for &(ty, name) in constants {
            let expression = self.shared_code().find_map(|code| {
                code.lines()
                    .filter_map(|line| line.split_once('='))
                    .find_map(|(left, expr)| {
                        (left.split_whitespace().last()? == name)
                            .then(|| translate_expression(expr.split_once(';')?.0, &[]))?
                    })
            })?;
            writeln!(output, "const {ty} {name} = {expression};").ok()?;
        }
        Some(output)
    }
}

fn entry(code: &str) -> Option<&str> {
    functions(code, "", "main").first().map(|entry| entry.body)
}

fn lower(code: &str) -> String {
    let code = without_comments(code).unwrap_or_default();
    lower_tokens(&code, false, |token| {
        Some(match token {
            "VS_OUTPUT" => "ArrowVertex",
            "Out" => "result",
            "frac" => "fract",
            "saturate" => "eu4_saturate",
            "clip" => "eu4_clip",
            _ => return None,
        })
    })
}

fn map_name_lower(code: &str, vertex: &str) -> String {
    let code = replace_tokens(&lower(code), "ArrowVertex", vertex);
    replace_tokens(
        &code,
        "texture(DiffuseTexture,",
        "eu4_name_glyph(eu4_name_lod_bias,",
    )
}
