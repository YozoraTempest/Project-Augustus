// SPDX-License-Identifier: GPL-3.0-only

shader_type spatial;
// 原版光照和投影已经写入地表颜色，只有备用路径需要 Godot 的逐灯计算。
#if defined(STOCK_SHADOW_CAPTURE) || defined(STOCK_SHADOW_RECEIVER)
render_mode unshaded;
#else
render_mode ambient_light_disabled, specular_disabled;
#endif
#ifndef STOCK_SHADOW_CAPTURE
stencil_mode write, 0;
#endif

#include "res://scenes/map/map_colors.gdshaderinc"

uniform float pitch = 0.0;
uniform float height_scale = 0.30;
uniform bool exploration_height_ready = false;
uniform sampler2D exploration_height : filter_nearest, repeat_disable;
varying vec2 map_position;
varying float paper_pixel;

#ifdef STOCK_SHADOW_CAPTURE
uniform mat4 stock_world_to_shadow;
uniform mat4 stock_world_to_coarse_shadow;
uniform float stock_shadow_coarse_weight;
varying vec4 stock_shadow_position;
varying vec4 stock_coarse_shadow_position;
#endif

void vertex() {
    map_position = VERTEX.xz / terrain_map_size + vec2(0.5);
    if (exploration_height_ready) {
        vec2 cells = vec2(textureSize(exploration_height, 0) - ivec2(1));
        VERTEX.y += texelFetch(exploration_height, ivec2(round(map_position * cells)), 0).r;
    } else {
        VERTEX.y += surface_elevation(map_position) * height_scale;
    }
#ifdef STOCK_SHADOW_CAPTURE
    vec4 world_position = MODEL_MATRIX * vec4(VERTEX, 1.0);
    stock_shadow_position = stock_world_to_shadow * world_position;
    stock_coarse_shadow_position = stock_world_to_coarse_shadow * world_position;
#endif
}

#ifdef STOCK_SHADOW_CAPTURE
void fragment() {
    float shadow = CalculateShadow(stock_shadow_position, stock_shadow_depth);
    if (stock_shadow_coarse_weight > 0.0) {
        shadow = mix(shadow, CalculateShadow(stock_coarse_shadow_position, stock_shadow_coarse_depth),
            stock_shadow_coarse_weight);
    }
    ALBEDO = map_linear(vec3(shadow));
}
#else
void fragment() {
    // 海面保留透视视线；地图网格仍由正交相机保持可读比例。
    vec2 ray = (.5 - SCREEN_UV) * vec2(VIEWPORT_SIZE.x / VIEWPORT_SIZE.y, 1.) * .828;
    vec3 eye = normalize(vec3(ray.x, ray.y*cos(pitch)+sin(pitch), cos(pitch)-ray.y*sin(pitch)));
    float terrain_share;
    vec3 color = map_color(map_position, dFdx(map_position), dFdy(map_position), eye, SCREEN_UV, terrain_share);
    ALBEDO = map_linear(color);
    paper_pixel = 1.0 - terrain_share;
}

#ifndef STOCK_SHADOW_RECEIVER
void light() {
    DIFFUSE_LIGHT += vec3(mix(.16, 1., max(ATTENUATION, paper_pixel)));
}
#endif
#endif
