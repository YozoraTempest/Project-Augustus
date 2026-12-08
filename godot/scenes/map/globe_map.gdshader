// SPDX-License-Identifier: GPL-3.0-only

shader_type spatial;
render_mode specular_disabled;

#include "res://scenes/map/map_colors.gdshaderinc"

varying vec3 sphere_position;

vec2 globe_uv(vec3 direction) {
    return vec2(atan(direction.x, direction.z) / TAU + 0.5,
        acos(clamp(direction.y, -1.0, 1.0)) / PI);
}

void vertex() {
    sphere_position = VERTEX;

}

void fragment() {
    // 与鼠标拾取共用同一球面坐标约定，不依赖网格自身的 UV 排列。
    vec3 direction = normalize(sphere_position);
    vec2 uv = globe_uv(direction);
    vec2 dx = dFdx(uv);
    vec2 dy = dFdy(uv);
    // 跨经线接缝时，导数取相邻的经度差，避免出现整片选中轮廓。
    dx.x -= round(dx.x);
    dy.x -= round(dy.x);
    vec3 east = vec3(cos((uv.x - 0.5) * TAU), 0.0, -sin((uv.x - 0.5) * TAU));
    vec3 observer = normalize((INV_VIEW_MATRIX * vec4(VIEW, 0.0)).xyz);
    vec3 tangent_view = vec3(dot(observer, east), dot(observer, cross(direction, east)), dot(observer, direction));
    ALBEDO = map_linear(map_color(uv, dx, dy, tangent_view));
    ROUGHNESS = 1.0;
    SPECULAR = 0.0;
}
