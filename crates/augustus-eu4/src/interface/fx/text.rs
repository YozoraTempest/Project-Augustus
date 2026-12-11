// SPDX-License-Identifier: GPL-3.0-only

use super::{FxSource, Token, block, lex, sections, top};

impl FxSource {
    /// 为 Godot 的已有 BMFont 绘制生成普通 Text 入口及字体贴图采样函数。
    pub fn ui_text_program(&self) -> Option<String> {
        let effect = self.effect("Text")?;
        effect.vertex?;
        if !effect.defines.is_empty() {
            return None;
        }
        let source = effect
            .pixel?
            .lines()
            .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
            .collect::<Vec<_>>()
            .join("\n");
        let (signature, body) = source.split_once('{')?;
        let (body, tail) = body.rsplit_once('}')?;
        let (_, args) = signature.split_once('(')?;
        let args = args.split_once(')')?.0;
        let mut fields = args.split_whitespace();
        if fields.next()? != "VS_OUTPUT" || !tail.trim().is_empty() {
            return None;
        }
        let input = fields.next()?;
        let mag = self.text_sampler("MagFilter", "Linear")?;
        let min = self.text_sampler("MinFilter", "Point")?;
        let mip = self.text_sampler("MipFilter", "Linear")?;
        let wrap_u = self.text_sampler("AddressU", "Wrap")?;
        let wrap_v = self.text_sampler("AddressV", "Wrap")?;
        let (before, sample) = body.split_once("tex2D")?;
        let (sample, after) = sample.trim_start().strip_prefix('(')?.split_once(')')?;
        if sample.split_whitespace().collect::<String>()
            != format!("SimpleTexture,{input}.vTexCoord")
        {
            return None;
        }
        let body = format!("{before}eu4_atlas_color{after}");
        let mut pixel = String::new();
        for part in
            body.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
        {
            let token =
                part.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.');
            pixel.push_str(match token {
                "float2" => "vec2",
                "float3" => "vec3",
                "float4" => "vec4",
                "lerp" => "mix",
                _ => token
                    .strip_suffix('f')
                    .filter(|prefix| prefix.parse::<f32>().is_ok())
                    .unwrap_or(token),
            });
            pixel.push_str(&part[token.len()..]);
        }
        Some(format!(
            r#"
struct Eu4TextInput {{ vec2 vTexCoord; vec4 vFillColor; vec4 vBorderColor; }};
struct Eu4TextSample {{ ivec2 p; ivec2 size; vec2 weight; int level; }};

// FontFile has no per-draw sampler override. Sample only the original half of its
// private atlas, with each mip level addressed as the original bitmap was.
ivec2 eu4_text_address(ivec2 p, ivec2 size) {{
    p.x = {wrap_u} ? (p.x % size.x + size.x) % size.x : clamp(p.x, 0, size.x - 1);
    p.y = {wrap_v} ? (p.y % size.y + size.y) % size.y : clamp(p.y, 0, size.y - 1);
    return p;
}}
Eu4TextSample eu4_text_level(vec2 uv, ivec2 extent, int level, bool linear) {{
    ivec2 size = max(extent >> level, ivec2(1));
    vec2 pos = uv * vec2(size);
    if (linear) {{
        pos -= vec2(0.5);
    }}
    return Eu4TextSample(ivec2(floor(pos)), size, fract(pos), level);
}}
vec4 eu4_text_pixel(Eu4TextInput {input}, vec4 eu4_atlas_color) {{
{pixel}
}}

// Use the canvas built-in sampler only at the fragment call site. Godot's
// headless shader compiler cannot bind it as a user-function argument.
#define EU4_TEXT_TEXEL(s, offset) texelFetch(TEXTURE, eu4_text_address((s).p + (offset), (s).size), (s).level)
#define EU4_TEXT_LEVEL(s, linear) ((linear) ? mix( \
    mix(EU4_TEXT_TEXEL(s, ivec2(0)), EU4_TEXT_TEXEL(s, ivec2(1, 0)), (s).weight.x), \
    mix(EU4_TEXT_TEXEL(s, ivec2(0, 1)), EU4_TEXT_TEXEL(s, ivec2(1)), (s).weight.x), \
    (s).weight.y) : EU4_TEXT_TEXEL(s, ivec2(0)))
#define EU4_PAINT_GLYPH(page, glyph_uv, fill, border) \
    ivec2 eu4_extent = (page) / ivec2(1, 2); \
    vec2 eu4_uv = (glyph_uv) * vec2(1.0, 2.0); \
    vec2 eu4_texel = eu4_uv * vec2(eu4_extent); \
    float eu4_footprint = max(length(dFdx(eu4_texel)), length(dFdy(eu4_texel))); \
    float eu4_last = floor(log2(float(min(eu4_extent.x, eu4_extent.y)))); \
    float eu4_lod = min(log2(max(eu4_footprint, 1.0)), eu4_last); \
    bool eu4_linear = eu4_footprint <= 1.0 ? {mag} : {min}; \
    int eu4_lo = int({mip} ? floor(eu4_lod) : round(eu4_lod)); \
    Eu4TextSample eu4_a = eu4_text_level(eu4_uv, eu4_extent, eu4_lo, eu4_linear); \
    vec4 eu4_atlas_color = EU4_TEXT_LEVEL(eu4_a, eu4_linear); \
    if ({mip} && eu4_lod > float(eu4_lo)) {{ \
        Eu4TextSample eu4_b = eu4_text_level(eu4_uv, eu4_extent, eu4_lo + 1, eu4_linear); \
        eu4_atlas_color = mix(eu4_atlas_color, EU4_TEXT_LEVEL(eu4_b, eu4_linear), fract(eu4_lod)); \
    }} \
    COLOR = eu4_text_pixel(Eu4TextInput(glyph_uv, fill, border), eu4_atlas_color)
"#
        ))
    }

    // All active glyph sampler fields are declared in text.shader. Point/Clamp
    // are the false alternatives to Linear/Wrap in the generated sampler.
    fn text_sampler(&self, key: &str, enabled: &str) -> Option<bool> {
        let tokens = lex(&self.units.last()?.text);
        for stage in sections(&tokens, "PixelShader") {
            for samplers in sections(stage, "Samplers") {
                for entry in top(samplers) {
                    let [Token::Atom("SimpleTexture"), Token::Atom("="), tail @ ..] = entry else {
                        continue;
                    };
                    for field in top(block(tail)?.1) {
                        if let [
                            Token::Atom(name),
                            Token::Atom("="),
                            Token::Quoted(value),
                            ..,
                        ] = field
                            && *name == key
                        {
                            return match *value {
                                "Linear" | "Point" | "Wrap" | "Clamp" => Some(*value == enabled),
                                _ => None,
                            };
                        }
                    }
                }
            }
        }
        None
    }
}
