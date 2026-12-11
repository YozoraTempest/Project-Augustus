// SPDX-License-Identifier: GPL-3.0-only

use super::{FxSource, Token, block, lex, named_entry, top};

pub struct ModelEffect {
    pub code: String,
    pub skinned: bool,
    pub blend: bool,
    pub no_depth_write: bool,
    pub shadow_alpha: bool,
}

impl FxSource {
    /// 按网格的效果名翻译原版片元程序，并返回它需要的蒙皮和渲染状态。
    /// Godot 提供采样结果和地图环境；原版决定这些输入怎样合成。
    pub fn model_effect(&self, name: &str) -> Option<ModelEffect> {
        let effect = self.effect(name)?;
        let source = clean(effect.pixel?);
        let tokens = lex(&self.units.last()?.text);
        let (_, declarations) = block(named_entry(&tokens, "Effect", name)?)?;
        let field = |section, key| {
            let (_, state) = block(named_entry(
                &tokens,
                section,
                value(declarations, section)?,
            )?)?;
            value(state, key)
        };
        let blend = field("BlendState", "BlendEnable") == Some("yes");
        let no_depth_write =
            field("DepthStencilState", "DepthWriteMask") == Some("DEPTH_WRITE_ZERO");
        let shadow = self
            .effect(&format!("{name}Shadow"))
            .and_then(|effect| effect.pixel);
        let vertex = effect.vertex?;
        let mut code = self.model_helpers(false)?;
        if let Some(function) = function(&source, "ApplySnowMesh", "float3") {
            code.push_str(&lower(&function.replace(", in sampler2D FoWDiffuse", "")));
        }
        if let Some(function) = function(&source, "GetAtlasColor", "float4") {
            code.push_str(&lower(&function
                .replace("float2 TexCoord )", "float2 TexCoord, sampler2D FlagMap, float4 PrimaryColor, float4 SecondaryColor, float4 TertiaryColor )")
                .replace("TextureAtlasCoords", "pdx_atlas_coords")
                .replace("AtlasHalfColor.a > 0.0f", "pdx_atlas_half.a > 0.0f")
                .replace("AtlasHalfColor", "pdx_atlas_half")
                .replace("AtlasCutoff.x", "pdx_atlas_cutoff")));
        }
        let body = function(&source, "main", "float4")?;
        let mut body = body[body.find('{')?..].to_owned();
        for (from, to) in [
            ("In.vPos.xyz / In.vPos.w", "position"),
            (
                "ApplyDistanceFog( vColor.rgb, vPos )",
                "ApplyDistanceFog( vColor.rgb, PDX_MESH_FOG_POSITION )",
            ),
            ("GetFoWColor( vPos, FoWTexture)", "fog_color"),
            ("tex2D( DiffuseMap, In.vUV0 )", "paint"),
            ("tex2D( SpecularMap, In.vUV0 )", "spec"),
            (
                "UnpackNormal( NormalMap, In.vUV0 )",
                "UnpackNormal( normal_sample )",
            ),
            ("normalize( In.vTangent )", "frame[0]"),
            ("normalize( In.vBitangent )", "frame[1]"),
            ("normalize( In.vNormal )", "frame[2]"),
            ("mul( vNormalSample, TBN )", "(TBN * vNormalSample)"),
            (
                "GetAtlasColor( In.vUV1 )",
                "GetAtlasColor( atlas_uv, flag_map, PrimaryColor, SecondaryColor, TertiaryColor )",
            ),
            ("AtlasHalfColor", "pdx_atlas_half"),
            (
                "ApplySnowMesh( vColor.rgb, vPos, vNormal, vFoWColor, FoWDiffuse )",
                "ApplySnowMesh( vColor.rgb, vPos, vNormal, vFoWColor )",
            ),
            // Both map-space fog layers are composed by the existing map visibility pass.
            ("GetFoW( vPos, vFoWColor, FoWDiffuse )", "transmission"),
            ("vFoWOpacity_Time.x", "fog_weight"),
            ("clip( 0.99f - TI );", "if (0.99f - TI < 0.0f) { discard; }"),
        ] {
            body = body.replace(from, to);
        }
        code.push_str("#ifdef MAP_RIM
#define PDX_MESH_FOG_POSITION fog_position
#else
#define PDX_MESH_FOG_POSITION vPos
#endif
vec4 pdx_mesh_pixel(vec4 paint, vec4 spec, vec3 normal_sample, mat3 frame, vec3 position,
#ifdef MAP_RIM
            vec3 fog_position,
#endif
            vec4 fog_color, float transmission, float fog_weight, vec3 pdx_incoming,
            vec4 PrimaryColor, vec4 SecondaryColor, vec4 TertiaryColor, sampler2D flag_map, vec2 atlas_uv) ");
        code.push_str(&lower(&body));
        code.push_str("\n#undef PDX_MESH_FOG_POSITION\n");
        if let Some(test) = shadow.and_then(clip_expression) {
            code.push_str(&format!(
                "
bool pdx_model_shadow(float alpha) {{ return ({}) >= 0.0; }}
",
                lower(&test)
            ));
        }
        Some(ModelEffect {
            code,
            skinned: vertex.contains("matBones["),
            blend,
            no_depth_write,
            shadow_alpha: shadow.and_then(clip_expression).is_some(),
        })
    }

    /// 把树冠主效果的叠色、季节、法线、积雪和遮阴表达式翻译成 Godot 函数。
    pub fn tree_effect(&self) -> Option<String> {
        let effect = self.effect("tree")?;
        let pixel = clean(effect.pixel?);
        let vertex = clean(effect.vertex?);
        let mut code = self.model_helpers(true)?;
        let source = function(&pixel, "ApplySnowTree", "float3")?;
        code.push_str(&lower(&source.replace(", in sampler2D FoWDiffuse", "")));
        let source = function(&pixel, "main", "float4")?;
        let source = &source[source.find('{')?..];
        let mut body = source.to_owned();
        for (from, to) in [
            ("tex2D( DiffuseMap, In.vTexCoord0_TintUV.xy )", "diffuse"),
            ("clip( vDiffuseColor.a - 0.5f );", ""),
            ("GetFoWColor( In.vPos, FoWTexture)", "fog_color"),
            ("GetTIColor( In.vPos, TITexture )", "vec4(0.0)"),
            ("In.vPos", "position"),
            ("tex2D( TintMap, In.vTexCoord0_TintUV.zw ).rgb", "tint"),
            (
                "lerp( tex2D( ColorMap, uv), tex2D( ColorMapSecond, uv), vSeasonLerp.x ).rgb",
                "climate",
            ),
            (
                "tex2D( SeasonMap, float2( In.vSeasonColumn, In.vTexCoord0_TintUV.w ) ).rgb",
                "season",
            ),
            (
                "tex2D( NormalMap, In.vTexCoord0_TintUV.xy  ).rgb",
                "normal_sample",
            ),
            ("normalize( In.vTangent )", "frame[0]"),
            ("normalize( In.vBitangent )", "frame[1]"),
            ("normalize( In.vNormal )", "frame[2]"),
            ("mul( vNormalSample, TBN )", "(TBN * vNormalSample)"),
            (
                "ApplySnowTree( vColor, position, vNormal, vFoWColor, FoWDiffuse )",
                "ApplySnowTree( vColor, position, vNormal, vFoWColor )",
            ),
            (
                "GetShadowScaled( SHADOW_WEIGHT_TREE, In.vScreenCoord, ShadowMap )",
                "GetShadowScaled( SHADOW_WEIGHT_TREE, shadow, fog_weight )",
            ),
            (
                "ApplyDistanceFog( vColor, position, fog_color, FoWDiffuse )",
                "(ApplyDistanceFog( vColor, eye_position ) * transmission)",
            ),
            ("position.z/MAP_SIZE_Y", "(1.0 - latitude)"),
        ] {
            body = body.replace(from, to);
        }
        // The terrain backend already samples and interpolates the two seasonal colormaps.
        let start = body.find("float2 uv =")?;
        let end = start + body[start..].find(';')? + 1;
        body.replace_range(start..end, "");
        code.push_str("vec4 pdx_tree_pixel(vec4 diffuse, vec3 tint, vec3 climate, vec3 season, vec3 normal_sample,
            mat3 frame, vec3 position, vec3 eye_position, float latitude, vec4 fog_color,
            float transmission, float fog_weight, float shadow, vec3 pdx_incoming) ");
        code.push_str(&lower(&body));
        let test = clip_expression(effect.pixel?)?;
        let shadow = clip_expression(self.effect("treeshadow")?.pixel?)?;
        code.push_str(&format!(
            "
float pdx_tree_coverage(float alpha, float width) {{ return clamp(({}) / width + 0.5, 0.0, 1.0); }}
             bool pdx_tree_shadow(float alpha) {{ return ({}) >= 0.0; }}
",
            lower(&test),
            lower(&shadow)
        ));
        let begin = vertex.find("float vRandom =")?;
        let end = begin + vertex[begin..].find("Out.vPosition =")?;
        let variation = vertex[begin..end]
            .replace("v.vPos_YRot.w", "yaw")
            .replace("v.vUV1.x", "tint_x");
        code.push_str(&format!(
            "vec2 pdx_tree_variation(float yaw, float tint_x) {{ {} return vec2(vRandom, vHeightScaleFactor); }}
",
            lower(&variation)
        ));
        let begin = vertex.find("Out.vSeasonColumn =")?;
        let end = begin + vertex[begin..].find("return Out;")?;
        let column = vertex[begin..end].replace("Out.vSeasonColumn", "column");
        code.push_str(&format!(
            "float pdx_tree_season_column(float phase) {{ vec2 vSeasonLerp = vec2(0.0, phase); float column; {} return column; }}\n",
            lower(&column)
        ));
        Some(code)
    }

    fn model_helpers(&self, tree: bool) -> Option<String> {
        let source = clean(&self.shared_code().collect::<Vec<_>>().join(
            "
",
        ));
        let mut output = String::new();
        for name in [
            "LIGHT_DIFFUSE",
            "LIGHT_INTENSITY",
            "AMBIENT",
            "SNOW_COLOR",
            "FOG_BEGIN",
            "FOG_END",
            "FOG_MAX",
            "FOG_COLOR",
            "TREE_SEASON_MIN",
            "TREE_SEASON_FADE_TWEAK",
            "SHADOW_WEIGHT_TREE",
        ] {
            if !tree && (name.starts_with("TREE_") || name == "SHADOW_WEIGHT_TREE") {
                continue;
            }
            let line = source.lines().find(|line| {
                line.split_once('=')
                    .is_some_and(|(left, _)| left.split_whitespace().last() == Some(name))
            })?;
            output.push_str(&lower(line.trim().replace("static ", "").as_str()));
            output.push('\n');
        }
        for (name, ty) in [
            ("GetOverlay", "float3"),
            ("UnpackNormal", "float3"),
            ("GetTI", "float"),
            ("GetSnow", "float"),
            ("CalculateLighting", "float3"),
            ("CalculateSpecular", "float"),
            ("ComposeSpecular", "float3"),
            ("ApplyDistanceFog", "float3"),
        ] {
            let helper = function(&source, name, ty)?
                .replace("in sampler2D NormalTex, float2 uv", "float3 normal_sample")
                .replace("tex2D( NormalTex, uv ).rgb", "normal_sample")
                .replace("vFoWOpacity_Time.z", "0.0")
                .replace(
                    "float vInIntensity )",
                    "float vInIntensity, float3 pdx_incoming )",
                )
                .replace("vPos - vCamPos", "vPos")
                .replace("vCamPos - vPos", "-vPos")
                .replace("-vLightDir ", "-pdx_incoming ");
            output.push_str(&lower(&helper));
        }
        if tree {
            let helper = function(&source, "GetShadowScaled", "float")?
                .replace(
                    "in float4 vBlurTexCoord, in sampler2D ShadowSample",
                    "float shadow, float fog_weight",
                )
                .replace("tex2Dproj( ShadowSample, vBlurTexCoord ).r", "shadow")
                .replace("vFoWOpacity_Time.x", "fog_weight");
            output.push_str(&lower(&helper));
        }
        output.push_str("
vec3 CalculateLighting(vec3 color, vec3 normal, vec3 incoming) {
            return CalculateLighting(color, normal, incoming, AMBIENT, LIGHT_DIFFUSE, LIGHT_INTENSITY);
}
");
        Some(output)
    }
}

fn value<'a>(body: &[Token<'a>], field: &str) -> Option<&'a str> {
    top(body).find_map(|part| match part {
        [
            Token::Atom(key),
            Token::Atom("="),
            Token::Atom(value) | Token::Quoted(value),
            ..,
        ] if *key == field => Some(*value),
        _ => None,
    })
}

fn clean(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(
            "
",
        )
}

fn function(source: &str, name: &str, ty: &str) -> Option<String> {
    let start = source.find(&format!("{ty} {name}("))?;
    let tail = &source[start..];
    let start_body = tail.find('{')?;
    let mut depth = 1;
    for (i, ch) in tail[start_body + 1..].char_indices() {
        if ch == '{' {
            depth += 1;
        }
        if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(format!(
                    "{}
{}
",
                    tail[..start_body].trim(),
                    &tail[start_body..start_body + i + 2]
                ));
            }
        }
    }
    None
}

fn clip_expression(source: &str) -> Option<String> {
    let (_, expression) = source.split_once("clip(")?;
    Some(
        expression
            .split_once(')')?
            .0
            .replace("vDiffuseColor.a", "alpha")
            .replace("vColor.a", "alpha"),
    )
}

fn lower(source: &str) -> String {
    let mut out = String::new();
    let mut rest = source;
    while !rest.is_empty() {
        let ch = rest.as_bytes()[0];
        if ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'.' {
            let end = rest
                .bytes()
                .position(|c| !(c.is_ascii_alphanumeric() || c == b'_' || c == b'.'))
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let value = match word {
                "float2" => "vec2",
                "float3" => "vec3",
                "float4" => "vec4",
                "float3x3" | "Create3x3" => "mat3",
                "lerp" => "mix",
                "tex2D" => "texture",
                _ => word
                    .strip_suffix('f')
                    .filter(|bare| bare.parse::<f32>().is_ok())
                    .unwrap_or(word),
            };
            out.push_str(value);
            rest = &rest[end..];
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out.replace(
        "CalculateLighting( vColor.rgb, vNormal )",
        "CalculateLighting( vColor.rgb, vNormal, pdx_incoming )",
    )
    .replace(
        "CalculateLighting( vColor, normalize( vNormal ) )",
        "CalculateLighting( vColor, normalize( vNormal ), pdx_incoming )",
    )
    .replace(
        "CalculateSpecular( vPos, vNormal, (vSpecColor.a * 2.0 ) )",
        "CalculateSpecular( vPos, vNormal, (vSpecColor.a * 2.0 ), pdx_incoming )",
    )
    .replace(
        "CalculateSpecular( vPos, vNormal, ( vSpecColor.a * 2.0 ) )",
        "CalculateSpecular( vPos, vNormal, ( vSpecColor.a * 2.0 ), pdx_incoming )",
    )
}
