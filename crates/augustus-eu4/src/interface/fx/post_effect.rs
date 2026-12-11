// SPDX-License-Identifier: GPL-3.0-only

use std::fmt::Write as _;

use super::{FxSource, Token, block, lex, named_entry, sections, top};

type PostMembers = Vec<(&'static str, String)>;

impl FxSource {
    /// 将指定 Effect 转为全屏地图 pass，返回 Godot 代码与场景颜色采样器名。
    /// 顶点输入支持 POSITION、TEXCOORD0；无法绑定的声明返回具体原因。
    pub fn custom_map_post_shader(
        &self,
        effect_name: &str,
    ) -> Result<(String, &str), &'static str> {
        let effect = self.effect(effect_name).ok_or("找不到声明的 Effect")?;
        let (vertex, output, input) = post_entry(effect.vertex.ok_or("缺少 VertexShader 入口")?)
            .ok_or("无法读取 VertexShader 签名")?;
        let (pixel, color, pixel_input) = post_entry(effect.pixel.ok_or("缺少 PixelShader 入口")?)
            .ok_or("无法读取 PixelShader 签名")?;
        if color != "float4" || pixel_input != output {
            return Err("PixelShader 必须接收 VertexShader 的输出结构并返回 float4");
        }
        let (sampler, filter, repeat) = self.post_scene_sampler()?;
        let mut shader = format!(
            "shader_type canvas_item;\nrender_mode unshaded, blend_disabled;\n\
            #define saturate(x) clamp(x, 0.0, 1.0)\n#define FLIP_SCREEN_POS(y) (y)\n\
            uniform sampler2D {sampler} : {filter}, {repeat};\n"
        );
        for define in effect.defines {
            if !post_identifier(define) {
                return Err("Defines 只支持标识符");
            }
            writeln!(shader, "#define {define}").unwrap();
        }
        let (input_struct, initializers) = self.post_struct(input, true)?;
        let (output_struct, fields) = self.post_struct(output, false)?;
        shader.push_str(&input_struct);
        if input != output {
            shader.push_str(&output_struct);
        }
        for (index, (ty, _)) in fields.iter().enumerate() {
            writeln!(shader, "varying {ty} post_varying_{index};").unwrap();
        }
        for code in self.shared_code() {
            shader.push_str(&lower(code));
        }
        shader.push_str(&vertex.replace("pdx_main", "pdx_vertex"));
        shader.push_str(&pixel);
        writeln!(
            shader,
            "void vertex() {{\n{output} post_values = pdx_vertex({input}({}));",
            initializers
                .iter()
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
        for (index, (_, name)) in fields.iter().enumerate() {
            writeln!(shader, "post_varying_{index} = post_values.{name};").unwrap();
        }
        shader.push_str("}\nvoid fragment() {\n");
        let args = (0..fields.len())
            .map(|index| format!("post_varying_{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(shader, "COLOR = pdx_main({output}({args}));\n}}").unwrap();
        Ok((shader, sampler))
    }

    fn post_struct(
        &self,
        name: &str,
        vertex_input: bool,
    ) -> Result<(String, PostMembers), &'static str> {
        let members = self
            .units
            .iter()
            .rev()
            .find_map(|unit| {
                let tokens = lex(&unit.text);
                let (_, body) = block(named_entry(&tokens, "VertexStruct", name)?)?;
                body.iter()
                    .map(|part| match part {
                        Token::Atom(member) => Some(*member),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
                    .map(|parts| parts.join(" "))
            })
            .ok_or("缺少 VertexStruct 声明")?;
        let mut declaration = format!("struct {name} {{\n");
        let mut values = Vec::new();
        for member in members
            .split(';')
            .map(str::trim)
            .filter(|member| !member.is_empty())
        {
            let (field, semantic) = member.split_once(':').ok_or("VertexStruct 成员缺少语义")?;
            let mut field = field.split_whitespace();
            let (Some(ty), Some(field_name), None) = (field.next(), field.next(), field.next())
            else {
                return Err("无法读取 VertexStruct 成员");
            };
            let godot_type = match ty {
                "float" => "float",
                "float2" => "vec2",
                "float3" => "vec3",
                "float4" => "vec4",
                _ => return Err("VertexStruct 成员需要 float 或 float 向量"),
            };
            if !post_identifier(field_name) {
                return Err("VertexStruct 成员名无效");
            }
            writeln!(declaration, "{godot_type} {field_name};").unwrap();
            let value = if vertex_input {
                match (semantic.trim(), ty) {
                    ("POSITION" | "PDX_POSITION", "float2") => {
                        "vec2(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0)"
                    }
                    ("POSITION" | "PDX_POSITION", "float3") => {
                        "vec3(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0, 0.0)"
                    }
                    ("POSITION" | "PDX_POSITION", "float4") => {
                        "vec4(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0, 0.0, 1.0)"
                    }
                    ("TEXCOORD" | "TEXCOORD0", "float2") => "UV",
                    _ => return Err("全屏顶点输入只支持 POSITION 和 TEXCOORD0"),
                }
            } else {
                field_name
            };
            values.push((godot_type, value.to_owned()));
        }
        if values.is_empty() {
            return Err("VertexStruct 至少需要一个成员");
        }
        declaration.push_str("};\n");
        Ok((declaration, values))
    }

    fn post_scene_sampler(&self) -> Result<(&str, &'static str, &'static str), &'static str> {
        let mut declaration = None;
        for unit in &self.units {
            let tokens = lex(&unit.text);
            for stage in sections(&tokens, "PixelShader") {
                for samplers in sections(stage, "Samplers") {
                    for entry in top(samplers) {
                        let [Token::Atom(name), Token::Atom("="), tail @ ..] = entry else {
                            continue;
                        };
                        if declaration.is_some() || !post_identifier(name) {
                            return Err("地图 pass 需要一个有效的场景颜色采样器");
                        }
                        let (_, body) = block(tail).ok_or("场景颜色采样器需要声明块")?;
                        let setting = |key| {
                            top(body).find_map(|part| match part {
                                [
                                    Token::Atom(member),
                                    Token::Atom("="),
                                    Token::Quoted(value),
                                    ..,
                                ] if *member == key => Some(*value),
                                _ => None,
                            })
                        };
                        let filter = match setting("MagFilter") {
                            Some("Point") => "filter_nearest",
                            Some("Linear") | None => "filter_linear",
                            _ => return Err("场景颜色采样器只支持 Point 或 Linear"),
                        };
                        let repeat = match (setting("AddressU"), setting("AddressV")) {
                            (Some("Wrap"), Some("Wrap")) => "repeat_enable",
                            (None | Some("Clamp"), None | Some("Clamp")) => "repeat_disable",
                            _ => return Err("场景颜色采样器的两轴需同为 Clamp 或 Wrap"),
                        };
                        declaration = Some((*name, filter, repeat));
                    }
                }
            }
        }
        declaration.ok_or("缺少场景颜色采样器")
    }

    /// Lower the selected full-screen vertex and pixel bodies to a Godot canvas shader.
    /// Texture names bind the caller's render targets; sampler filtering comes from the FX.
    pub fn map_post_shader(&self, effect_name: &str, samplers: &[&str]) -> Option<String> {
        let effect = self.effect(effect_name)?;
        let vertex = effect.vertex?;
        let pixel = effect.pixel?;
        let mut shader = String::from(
            "shader_type canvas_item;\nrender_mode unshaded, blend_disabled;\n#define saturate(x) clamp(x, 0.0, 1.0)\n#define FLIP_SCREEN_POS(y) (y)\n",
        );
        for name in samplers {
            let filter = self.post_sampler_filter(name)?;
            shader.push_str(&format!(
                "uniform sampler2D {name} : {filter}, repeat_disable;\n"
            ));
        }
        let fields = vertex.split_whitespace().next()?;
        let vertex_uv = match fields {
            "VS_OUTPUT_DOWNSAMPLE" => {
                shader.push_str("struct VS_INPUT { vec2 position; };\nstruct VS_OUTPUT_DOWNSAMPLE { vec4 position; vec2 uv; };\n");
                "VS_INPUT(vec2(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0))"
            }
            "VS_OUTPUT_BLOOM" => {
                let restore = samplers.contains(&"MainScene");
                shader.push_str(if restore {
                    "struct VS_INPUT { vec4 position; };\n"
                } else {
                    "struct VS_INPUT { vec2 position; };\n"
                });
                shader.push_str("struct VS_OUTPUT_BLOOM { vec4 position; vec2 uv; vec2 uvBloom; vec4 uvBloom2_0; vec4 uvBloom2_1; vec4 uvBloom2_2; float vSeasonValue; };\n");
                if restore {
                    shader.push_str("uniform vec4 Season;\n");
                    for name in [
                        "SeasonHSVNorth",
                        "SeasonHSVCenter",
                        "SeasonHSVSouth",
                        "SeasonColorBalanceNorth",
                        "SeasonColorBalanceCenter",
                        "SeasonColorBalanceSouth",
                    ] {
                        shader.push_str(&format!("uniform vec3 {name};\n"));
                    }
                    for name in ["Hue", "HSVtoRGB", "RGBtoHSV", "Levels"] {
                        shader.push_str(&lower(self.post_shared_function("float3", name)?));
                    }
                    shader.push_str(&lower(self.post_constant("float2", "LevelValue")?));
                    shader.push_str(&lower(self.post_shared_function("float4", "RestoreScene")?));
                }
                shader.push_str(&lower(self.post_constant("float4", "vWeights")?));
                shader.push_str(&lower(self.post_shared_function("float3", "SampleBloom")?));
                if restore {
                    "VS_INPUT(vec4(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0, 0.0, 1.0))"
                } else {
                    "VS_INPUT(vec2(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0))"
                }
            }
            "VS_OUTPUT" => {
                shader.push_str("struct VS_INPUT { vec4 vPosition; vec2 vTexCoord; };\nstruct VS_OUTPUT { vec4 vPosition; vec2 vTexCoord; };\nuniform vec4 vGaussianOffsetsWeights[2];\n");
                "VS_INPUT(vec4(0.0), UV)"
            }
            _ => return None,
        };
        if fields != "VS_OUTPUT" {
            shader.insert_str(
                shader.find("struct")?,
                "uniform vec4 vWindowSize_Axis;\nuniform vec2 vBloomSize;\n",
            );
        }
        // Screen-space canvas drawing supplies native texel centres; the FX vertex body
        // supplies the UV offsets. Season's four corner values interpolate across the quad.
        shader.push_str(&lower(vertex).replace("pdx_main", "pdx_vertex"));
        shader.push_str(&lower(pixel));
        let corner_season = if vertex.contains("Season[int(") {
            "inputs.vSeasonValue = mix(mix(Season.x, Season.y, UV.x), mix(Season.z, Season.w, UV.x), UV.y);"
        } else {
            ""
        };
        shader.push_str(&format!(
            "\nvoid fragment() {{\n{fields} inputs = pdx_vertex({vertex_uv});\n{corner_season}\nCOLOR = pdx_main(inputs);\n}}\n"
        ));
        Some(shader)
    }

    /// Compile the light-space depth comparison and the terrain's blurred mask sampler.
    pub fn map_shadow_receiver(&self) -> Option<String> {
        let compare = self.post_shared_function("float", "CalculateShadow")?;
        let depth_filter = self.post_sampler_filter("ShadowMap")?;
        let sampler = self.post_shared_function("float", "GetShadowScaled")?;
        let weight = self.post_constant("float", "SHADOW_WEIGHT_MAP")?;
        Some(format!(
            "#ifdef STOCK_SHADOW_CAPTURE\nuniform sampler2D stock_shadow_depth : {depth_filter}, repeat_enable;\nuniform sampler2D stock_shadow_coarse_depth : {depth_filter}, repeat_enable;\n{}#else\n{}{}#endif\n",
            lower(compare),
            lower(sampler).replace("vFoWOpacity_Time.x", "stock_shadow_opacity"),
            lower(weight),
        ))
    }

    fn post_shared_function(&self, ty: &str, name: &str) -> Option<&str> {
        self.shared_code().find_map(|code| {
            let start = code.find(&format!("{ty} {name}("))?;
            let function = &code[start..];
            let mut depth = 0;
            for (i, ch) in function.char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(&function[..=i]);
                        }
                    }
                    _ => (),
                }
            }
            None
        })
    }

    fn post_constant(&self, ty: &str, name: &str) -> Option<&str> {
        self.shared_code().find_map(|code| {
            code.lines().find_map(|line| {
                let (left, _) = line.split_once('=')?;
                left.split_whitespace()
                    .eq(["static", "const", ty, name])
                    .then(|| &line[..=line.find(';').unwrap_or(line.len() - 1)])
            })
        })
    }

    fn post_sampler_filter(&self, name: &str) -> Option<&'static str> {
        self.units.iter().rev().find_map(|unit| {
            let tokens = lex(&unit.text);
            for stage in sections(&tokens, "PixelShader") {
                for declarations in sections(stage, "Samplers") {
                    for entry in top(declarations) {
                        let [Token::Atom(key), Token::Atom("="), tail @ ..] = entry else {
                            continue;
                        };
                        if *key != name {
                            continue;
                        }
                        for member in top(block(tail)?.1) {
                            match member {
                                [
                                    Token::Atom("MagFilter"),
                                    Token::Atom("="),
                                    Token::Quoted("Point"),
                                    ..,
                                ] => return Some("filter_nearest"),
                                [
                                    Token::Atom("MagFilter"),
                                    Token::Atom("="),
                                    Token::Quoted("Linear"),
                                    ..,
                                ] => return Some("filter_linear"),
                                _ => (),
                            }
                        }
                    }
                }
            }
            None
        })
    }
}

fn post_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn post_entry(source: &str) -> Option<(String, &str, &str)> {
    let (signature, body) = source.split_once('{')?;
    let (header, args) = signature.split_once('(')?;
    let (args, _) = args.split_once(')')?;
    let mut header = header.split_whitespace();
    let result = header.next()?;
    if header.next() != Some("main") || header.next().is_some() || !post_identifier(result) {
        return None;
    }
    let mut args = args
        .split_whitespace()
        .filter(|word| !matches!(*word, "const" | "in"));
    let input = args.next()?;
    let parameter = args.next()?;
    if args.next().is_some() || !post_identifier(input) || !post_identifier(parameter) {
        return None;
    }
    Some((
        lower(&format!("{result} main({input} {parameter}) {{{body}")),
        result,
        input,
    ))
}

fn lower(src: &str) -> String {
    let src = src.replace(": PDX_COLOR", "");
    let mut out = String::new();
    for part in
        src.split_inclusive(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'))
    {
        let count = part
            .trim_end_matches(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'))
            .len();
        let (token, suffix) = part.split_at(count);
        let replacement = match token {
            "float2" => "vec2",
            "float3" => "vec3",
            "float4" => "vec4",
            "main" => "pdx_main",
            "static" => "",
            "tex2D" => "texture",
            "tex2Dproj" => "textureProj",
            "lerp" => "mix",
            _ => {
                if let Some(number) = token.strip_suffix('f').filter(|n| n.parse::<f32>().is_ok()) {
                    out.push_str(number);
                    if !number.contains('.') && !number.contains(['e', 'E']) {
                        out.push_str(".0");
                    }
                    out.push_str(suffix);
                    continue;
                }
                token
            }
        };
        out.push_str(replacement);
        out.push_str(suffix);
    }
    format!("\n{out}\n")
}
