// SPDX-License-Identifier: GPL-3.0-only

shader_type spatial;
render_mode ambient_light_disabled, specular_disabled;
stencil_mode write, 0;

#include "res://scenes/map/map_colors.gdshaderinc"

uniform float pitch = 0.0;
uniform float height_scale = 0.30;
varying vec2 map_position;

void vertex() {
    map_position = VERTEX.xz / terrain_map_size + vec2(0.5);
    VERTEX.y += surface_elevation(map_position) * height_scale;
}

void fragment() {
    vec2 ray = (.5 - SCREEN_UV) * vec2(VIEWPORT_SIZE.x / VIEWPORT_SIZE.y, -1.) * .72;
    vec3 eye = normalize(vec3(ray.x, ray.y*cos(pitch)-sin(pitch), ray.y*sin(pitch)+cos(pitch)));
    ALBEDO = map_linear(map_color(map_position, dFdx(map_position), dFdy(map_position), eye));
}

// 地表已有日照和积雪明暗，仅在建筑挡住太阳时衰减原有颜色。
void light() {
    DIFFUSE_LIGHT += vec3(mix(.14, 1., smoothstep(.16,.85,ATTENUATION)));
}
