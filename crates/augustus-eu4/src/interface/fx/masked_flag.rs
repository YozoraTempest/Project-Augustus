// SPDX-License-Identifier: GPL-3.0-only

use super::FxSource;

pub struct FlagMaskState {
    pub alpha_scale: f32,
    pub rgb_delta: [f32; 3],
    pub grey_weights: Option<[f32; 3]>,
}

impl FxSource {
    /// 从普通旗帜和灰盾的各入口读取蒙版倍率、颜色偏移或灰度权重。
    /// 返回能用普通国旗与蒙版合成的状态；缺少或不支持的入口不返回。
    pub fn masked_flag_states(&self) -> Vec<(&'static str, FlagMaskState)> {
        let Some(stem) = self.path.file_stem() else {
            return Vec::new();
        };
        let greydown = stem.eq_ignore_ascii_case("maskedflag_greydown");
        if !greydown && !stem.eq_ignore_ascii_case("maskedflag") {
            return Vec::new();
        }
        ["Up", "Over", "Down", "Disable"]
            .into_iter()
            .filter_map(|name| {
                let effect = self.effect(name)?;
                if !effect.defines.is_empty() {
                    return None;
                }
                Some((name, mask_state(effect.pixel?, greydown)?))
            })
            .collect()
    }
}

fn mask_state(pixel: &str, greydown: bool) -> Option<FlagMaskState> {
    let source: String = pixel
        .lines()
        .flat_map(|line| line.split("//").next().unwrap_or("").chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let source = source
        .strip_prefix("float4main(VS_OUTPUTv):PDX_COLOR{")?
        .strip_suffix("returnOutColor;}")?;
    let (flag_uv, mask_uv, colonial) = if greydown {
        (
            "v.vTexCoord0.xy",
            "v.vTexCoord1.xy",
            "if(v.vTexCoord0.x>ColonialCutoff)OutColor=ColonialColor;",
        )
    } else {
        (
            "v.vTexCoord.xy",
            "v.vTexCoord.zw",
            "if(v.vTexCoord.z>ColonialCutoff){OutColor=ColonialColor;}",
        )
    };
    let source = source
        .strip_prefix(format!("float4OutColor=tex2D(BaseTexture,{flag_uv});").as_str())?
        .strip_prefix(format!("float4MaskColor=tex2D(MaskTexture,{mask_uv});").as_str())?;
    // 普通国旗没有殖民地区拼色；只有游戏提供 ColonialColor 和截止位置时才使用该分支。
    let source = source.replace(colonial, "");
    let source = source.trim_end_matches("OutColor*=Color;");
    let mut alpha_scale = None;
    let mut rgb_delta = None;
    let mut mix = None;
    let mut grey = None;
    let mut grey_output = false;
    for statement in source.split_terminator(';') {
        if let Some(expr) = statement.strip_prefix("OutColor.a=") {
            alpha_scale = Some(match expr.split_once('*') {
                None if expr == "MaskColor.a" => 1.0,
                Some(("MaskColor.a", scale) | (scale, "MaskColor.a")) => number(scale)?,
                _ => return None,
            });
        } else if let Some(expr) = statement.strip_prefix("OutColor.rgb+=") {
            rgb_delta = Some(vector("float3", expr)?);
        } else if let Some(expr) = statement.strip_prefix("OutColor.rgb-=") {
            rgb_delta = Some(vector::<3>("float3", expr)?.map(|channel| -channel));
        } else if let Some(expr) = statement.strip_prefix("float4MixColor=") {
            let [r, g, b, a] = vector("float4", expr)?;
            if a != 0.0 {
                return None;
            }
            mix = Some([r, g, b]);
        } else if statement == "OutColor+=MixColor" {
            rgb_delta = Some(mix?);
        } else if let Some(expr) = statement.strip_prefix("floatGrey=dot(OutColor.rgb,") {
            grey = Some(vector("float3", expr.strip_suffix(')')?)?);
        } else if statement == "OutColor.rgb=float3(Grey,Grey,Grey)" {
            grey_output = true;
        } else {
            return None;
        }
    }
    if grey.is_some() != grey_output || (grey_output && rgb_delta.is_some()) {
        return None;
    }
    Some(FlagMaskState {
        alpha_scale: alpha_scale?,
        rgb_delta: rgb_delta.unwrap_or_default(),
        grey_weights: grey,
    })
}

fn number(source: &str) -> Option<f32> {
    let number = source.trim_end_matches(['f', 'F']).parse::<f32>().ok()?;
    number.is_finite().then_some(number)
}

fn vector<const N: usize>(name: &str, source: &str) -> Option<[f32; N]> {
    let mut parts = source
        .strip_prefix(name)?
        .strip_prefix('(')?
        .strip_suffix(')')?
        .split(',');
    let mut values = [0.0; N];
    for value in &mut values {
        *value = number(parts.next()?)?;
    }
    parts.next().is_none().then_some(values)
}
