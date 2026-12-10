// SPDX-License-Identifier: GPL-3.0-only

shader_type spatial;
render_mode ambient_light_disabled, specular_disabled;
stencil_mode write, 0;

#include "res://scenes/map/map_colors.gdshaderinc"

uniform float pitch = 0.0;
uniform float height_scale = 0.30;
uniform bool exploration_height_ready = false;
uniform sampler2D exploration_height : filter_nearest, repeat_disable;
varying vec2 map_position;
varying float paper_pixel;

void vertex() {
    map_position = VERTEX.xz / terrain_map_size + vec2(0.5);
    if (exploration_height_ready) {
        vec2 cells = vec2(textureSize(exploration_height, 0) - ivec2(1));
        VERTEX.y += texelFetch(exploration_height, ivec2(round(map_position * cells)), 0).r;
    } else {
        VERTEX.y += surface_elevation(map_position) * height_scale;
    }
}

void fragment() {
    // 海面保留透视视线；地图网格仍由正交相机保持可读比例。
    vec2 ray = (.5 - SCREEN_UV) * vec2(VIEWPORT_SIZE.x / VIEWPORT_SIZE.y, 1.) * .828;
    vec3 eye = normalize(vec3(ray.x, ray.y*cos(pitch)+sin(pitch), cos(pitch)-ray.y*sin(pitch)));
    float terrain_share;
    ALBEDO = map_linear(map_color(map_position, dFdx(map_position), dFdy(map_position), eye, terrain_share));
    paper_pixel = 1.0 - terrain_share;
}

// 地表已有日照和积雪明暗，仅在建筑挡住太阳时衰减原有颜色。
void light() {
    DIFFUSE_LIGHT += vec3(mix(.16, 1., max(ATTENUATION, paper_pixel)));
}
