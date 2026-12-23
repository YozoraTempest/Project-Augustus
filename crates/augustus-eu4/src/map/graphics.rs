// SPDX-License-Identifier: GPL-3.0-only

//! 地图和界面绘制使用的原版图形定义。

use crate::content::ContentStack;
use std::{fs, path::Path};

pub struct MapRenderingOptions {
    pub draw_postfx: bool,
    pub draw_bloom: bool,
    pub draw_shadows: bool,
}

impl Default for MapRenderingOptions {
    fn default() -> Self {
        Self {
            draw_postfx: true,
            draw_bloom: true,
            draw_shadows: true,
        }
    }
}

impl MapRenderingOptions {
    pub fn read(documents: &Path) -> Self {
        let mut options = Self::default();
        let Ok(bytes) =
            fs::read(documents.join("Paradox Interactive/Europa Universalis IV/settings.txt"))
        else {
            return options;
        };
        let source = String::from_utf8_lossy(&bytes);
        let Some(block) = source
            .split_once("mapRenderingOptions")
            .and_then(|(_, tail)| tail.split_once('{'))
            .and_then(|(_, tail)| tail.split_once('}'))
            .map(|(block, _)| block)
        else {
            return options;
        };
        for line in block.split('\n') {
            let entry = line.split_once('#').map_or(line, |(entry, _)| entry);
            if let Some((name, value)) = entry.split_once('=') {
                let enabled = value.trim_matches(|c: char| c <= ' ') == "yes";
                match name.trim_matches(|c: char| c <= ' ') {
                    "draw_postfx" => options.draw_postfx = enabled,
                    "draw_bloom" => options.draw_bloom = enabled,
                    "draw_shadows" => options.draw_shadows = enabled,
                    _ => {}
                }
            }
        }
        options
    }
}

pub struct GraphicsDefines {
    /// 入射光线在项目地图坐标中的方向：X 向东、Y 向上、Z 向南。
    pub shadow_direction: [f32; 3],
    /// 水面着色的入射光，X 向东、Y 向南、Z 向上。
    pub water_light_direction: [f32; 3],
    pub winter: [u8; 3],
    /// 后端色阶 1/2/3 分别代表友军、本军、敌军。
    pub minimap_units: [[u8; 3]; 3],
    pub minimap_unit_blend: f32,
    pub province_name_distance: f32,
    pub detailed_cutoff: f32,
    pub refraction_cutoff: f32,
    pub arrow_speed: f32,
    pub selection_border_color: [f32; 4],
    /// 大国盾牌的透明度变化幅度；0 令光晕保持静止。
    pub shield_glow_range: f32,
    /// 游戏地图镜头允许到达的最低和最高世界高度。
    pub camera_height: [f32; 2],
}

impl Default for GraphicsDefines {
    fn default() -> Self {
        Self {
            shadow_direction: [-5., -8., -5.],
            water_light_direction: [-1., -0.5, -1.],
            winter: [90, 145, 255],
            minimap_units: [[0, 180, 255], [90, 190, 0], [255, 0, 0]],
            minimap_unit_blend: 0.4,
            province_name_distance: 500.,
            detailed_cutoff: 400.,
            refraction_cutoff: 250.,
            arrow_speed: 2.,
            selection_border_color: [1., 0.8, 0., 1.],
            shield_glow_range: 1.,
            camera_height: [50., 3000.],
        }
    }
}

impl GraphicsDefines {
    /// 从内容栈读取 defines.lua 的数值赋值；缺项或非法值使用该项的原版默认值。
    pub fn read(content: &ContentStack) -> Self {
        crate::Defines::load(content)
            .map(|d| Self::from_defines(&d))
            .unwrap_or_default()
    }

    pub fn from_defines(defines: &crate::Defines) -> Self {
        let mut out = Self::default();
        // 原版游戏地图镜头构造器（eu4.exe 0x14109bbba）读取 NFrontend 的这两个边界。
        for (height, key) in out
            .camera_height
            .iter_mut()
            .zip(["CAMERA_MIN_HEIGHT", "CAMERA_MAX_HEIGHT"])
        {
            if let Ok(Some(value)) = defines.f32("NFrontend", key) {
                *height = value.trunc();
            }
        }
        let number = |key: &str, fallback| {
            defines
                .f32("NGraphics", key)
                .ok()
                .flatten()
                .unwrap_or(fallback)
        };
        let byte =
            |key: &str, fallback| number(key, f32::from(fallback)).clamp(0., 255.).round() as u8;
        let direction = [
            number("LIGHT_SHADOW_DIRECTION_X", out.shadow_direction[0]),
            number("LIGHT_SHADOW_DIRECTION_Y", out.shadow_direction[1]),
            -number("LIGHT_SHADOW_DIRECTION_Z", -out.shadow_direction[2]),
        ];
        if direction.iter().any(|&axis| axis != 0.) {
            out.shadow_direction = direction;
        }
        let [x, y, z] = out.water_light_direction;
        let water_light = [
            number("LIGHT_DIRECTION_X", x),
            -number("LIGHT_DIRECTION_Z", -y),
            number("LIGHT_DIRECTION_Y", z),
        ];
        if water_light.iter().any(|&axis| axis != 0.) {
            out.water_light_direction = water_light;
        }
        for (value, key) in out.winter.iter_mut().zip([
            "MILD_WINTER_VALUE",
            "NORMAL_WINTER_VALUE",
            "SEVERE_WINTER_VALUE",
        ]) {
            *value = byte(key, *value);
        }
        for (rgb, side) in out
            .minimap_units
            .iter_mut()
            .zip(["FRIENDLY", "PLAYER", "ENEMY"])
        {
            for (value, channel) in rgb.iter_mut().zip(['R', 'G', 'B']) {
                *value = byte(&format!("MINIMAP_{side}_COLOR_{channel}"), *value);
            }
        }
        out.minimap_unit_blend =
            number("MINIMAP_UNIT_COLOR_BASE_LERP", out.minimap_unit_blend).clamp(0., 1.);
        out.province_name_distance =
            number("PROVINCE_NAME_DRAW_DISTANCE", out.province_name_distance).max(0.);
        out.detailed_cutoff = number("DRAW_DETAILED_CUTOFF", out.detailed_cutoff).max(0.);
        out.refraction_cutoff = number("DRAW_REFRACTIONS_CUTOFF", out.refraction_cutoff).max(0.);
        let speed = number("ARROW_MOVEMENT_SPEED", out.arrow_speed);
        if speed > 0. {
            out.arrow_speed = speed;
        }
        out.shield_glow_range = number("SHIELD_GLOW_RANGE", out.shield_glow_range);
        for (value, channel) in out
            .selection_border_color
            .iter_mut()
            .zip(['R', 'G', 'B', 'A'])
        {
            *value = number(&format!("BORDER_COLOR_SELECTION_{channel}"), *value);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::GraphicsDefines;
    use std::path::Path;

    #[test]
    fn camera_limits_follow_the_frontend_define_overlay() {
        let base =
            b"NDefines = { NFrontend = { CAMERA_MIN_HEIGHT = 50, CAMERA_MAX_HEIGHT = 3000 } }";
        let patch = b"NDefines.NFrontend.CAMERA_MIN_HEIGHT = 75";
        let defines = crate::Defines::parse_base_and_patches(
            (Path::new("common/defines.lua"), base),
            &[(Path::new("common/defines/camera.lua"), patch)],
        )
        .unwrap();

        assert_eq!(
            GraphicsDefines::from_defines(&defines).camera_height,
            [75., 3000.]
        );
    }
}
