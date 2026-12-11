// SPDX-License-Identifier: GPL-3.0-only

shader_type canvas_item;
render_mode unshaded;

#include "res://scenes/map/map_colors.gdshaderinc"

void fragment() {
    float terrain_share;
    COLOR = vec4(map_color(UV, dFdx(UV), dFdy(UV), vec3(0.0, 0.0, 1.0), SCREEN_UV, terrain_share), 1.0);
}
