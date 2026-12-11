// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, fmt::Write, io::ErrorKind, path::Path};

use crate::{
    content::ContentStack,
    interface::{UiField, UiValue, value},
};

use super::{FxSource, translate_expression};

pub struct MapArrow {
    pub name: String,
    pub diffuse: String,
    pub normal: String,
    pub specular: String,
    pub program: String,
}

/// 从 arrows.gfx 解析箭头的效果与三张贴图，再按效果入口转译。没有声明时返回空表。
pub fn load_map_arrows(content: &ContentStack) -> Result<Vec<MapArrow>, String> {
    let path = Path::new("interface/arrows.gfx");
    let file = match content.read(path) {
        Ok(file) => file,
        Err(crate::Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error.to_string()),
    };
    let tape = jomini::TextTape::from_slice(&file.bytes).map_err(|error| error.to_string())?;
    let fields = value::read_root_fields(&tape, &mut value::Context::new(path))
        .map_err(|error| error.to_string())?;
    let lookup = |fields: Vec<UiField>, key: &str| {
        fields.into_iter().find_map(|field| match field.value {
            UiValue::Object(object) if field.key.eq_ignore_ascii_case(key) => Some(object),
            _ => None,
        })
    };
    let entries = lookup(fields, "objectTypes").ok_or("arrows.gfx 缺少 objectTypes")?;
    let mut effects = BTreeMap::new();
    entries
        .into_iter()
        .filter(|field| field.key.eq_ignore_ascii_case("arrowType"))
        .map(|entry| {
            let UiValue::Object(fields) = entry.value else {
                return Err("arrowType 需要一个对象".into());
            };
            let property = |key: &str| {
                fields
                    .iter()
                    .find(|field| field.key.eq_ignore_ascii_case(key))
                    .and_then(|field| value::scalar_text(&field.value))
                    .ok_or_else(|| format!("arrows.gfx 的 arrowType 缺少 {key}"))
            };
            let name = property("name")?;
            let reference = property("effect")?;
            let program = match effects.entry(reference.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let source =
                        FxSource::load(content, &reference).map_err(|error| error.to_string())?;
                    entry.insert(source.map_arrow_program().ok_or_else(|| {
                        format!("{reference} 的 ArrowEffect 缺少顶点、片元或光照函数")
                    })?)
                }
            };
            Ok(MapArrow {
                name,
                diffuse: property("texture")?,
                normal: property("normal")?,
                specular: property("specular")?,
                program: program.clone(),
            })
        })
        .collect()
}

impl FxSource {
    fn map_arrow_program(&self) -> Option<String> {
        let effect = self.effect("ArrowEffect")?;
        let mut shader = self.map_constants(&[
            ("float", "AMBIENT"),
            ("vec3", "LIGHT_DIFFUSE"),
            ("float", "LIGHT_INTENSITY"),
        ])?;
        let shared = self
            .shared_code()
            .find(|code| code.contains("CalculateLighting("))?;
        let mut lighting = functions(shared, "float3", "CalculateLighting");
        for _ in 0..2 {
            let (args, body) = lighting.next()?;
            writeln!(
                shader,
                "vec3 CalculateLighting({}) {{ {} }}",
                lower(args),
                lower(body)
            )
            .ok()?;
        }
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
    pub fn strait_program(&self) -> Option<String> {
        let effect = self.effect("strait")?;
        let mut code = self.map_constants(&[
            ("float", "FOG_BEGIN"),
            ("float", "FOG_END"),
            ("float", "FOG_MAX"),
            ("vec3", "FOG_COLOR"),
        ])?;
        self.map_fog_helpers(&mut code, "eu4_strait_visibility")?;
        let (args, body) = self
            .shared_code()
            .find_map(|shared| functions(shared, "float", "GetTI").next())?;
        writeln!(code, "float GetTI({}) {{ {} }}", lower(args), lower(body)).ok()?;
        let body = |source| Some(lower(entry(source)?).replace("ArrowVertex", "StraitVertex"));
        let vertex = body(effect.vertex?)?;
        let pixel = body(effect.pixel?)?;
        writeln!(code, "StraitVertex eu4_strait_vertex(StraitInput v, mat4 ViewProjectionMatrix, vec3 vCamLookAtDir) {{ {vertex} }}").ok()?;
        writeln!(code, "vec4 eu4_strait_pixel(StraitVertex v) {{ {pixel} }}").ok()?;
        Some(code)
    }

    fn map_fog_helpers(&self, shader: &mut String, visibility: &str) -> Option<()> {
        let shared = self
            .shared_code()
            .find(|code| code.contains("float GetFoW("))?;
        for (ty, name) in [
            ("float3", "ApplyDistanceFog"),
            ("float4", "GetFoWColor"),
            ("float", "GetFoW"),
            ("float3", "ApplyDistanceFog"),
        ] {
            let overload =
                usize::from(name == "ApplyDistanceFog" && shader.contains("vec3 ApplyDistanceFog"));
            let (args, body) = functions(shared, ty, name).nth(overload)?;
            writeln!(
                shader,
                "{} {name}({}) {{ {} }}",
                lower(ty),
                lower(args)
                    .replace("FoWTexture", "coverage_page")
                    .replace("FoWDiffuse", "cloud_page"),
                lower(body)
                    .replace("texture( FoWTexture,", &format!("{visibility}("))
                    .replace("FoWTexture", "coverage_page")
                    .replace("FoWDiffuse", "cloud_page")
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

fn functions<'a>(code: &'a str, ty: &str, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let signature = format!("{ty} {name}");
    code.match_indices('(').filter_map(move |(index, _)| {
        if !code[..index].trim_end().ends_with(&signature) {
            return None;
        }
        let (args, tail) = code[index + 1..].split_once(')')?;
        Some((args, function_body(tail)?))
    })
}

fn entry(code: &str) -> Option<&str> {
    function_body(code.split_once("main(")?.1)
}

fn function_body(code: &str) -> Option<&str> {
    let body = code.split_once('{')?.1;
    let mut depth = 1;
    for (index, c) in body.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&body[..index]);
                }
            }
            _ => {}
        }
    }
    None
}

fn lower(code: &str) -> String {
    let code = code
        .lines()
        .map(|s| s.split("//").next().unwrap_or(s))
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = String::new();
    for (index, word) in code
        .split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .enumerate()
    {
        let has_separator = word.ends_with(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let (token, separator) = word.split_at(word.len() - usize::from(has_separator));
        let mapped = match token {
            "float2" => "vec2",
            "float3" => "vec3",
            "float4" => "vec4",
            "VS_OUTPUT" => "ArrowVertex",
            "Out" => "result",
            "lerp" => "mix",
            "frac" => "fract",
            "saturate" => "eu4_saturate",
            "clip" => "eu4_clip",
            "tex2D" => "texture",
            _ => token,
        };
        let mapped = if index > 0 && !token.is_empty() && token.as_bytes()[0].is_ascii_digit() {
            mapped.strip_suffix('f').unwrap_or(mapped)
        } else {
            mapped
        };
        output.push_str(mapped);
        output.push_str(separator);
    }
    output
}

fn map_name_lower(code: &str, vertex: &str) -> String {
    lower(code).replace("ArrowVertex", vertex).replace(
        "texture( DiffuseTexture,",
        "eu4_name_glyph(eu4_name_lod_bias,",
    )
}
