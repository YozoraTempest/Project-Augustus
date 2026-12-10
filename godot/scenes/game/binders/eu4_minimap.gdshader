// SPDX-License-Identifier: GPL-3.0-only

shader_type canvas_item;
render_mode unshaded;

#include "res://scenes/map/map_visibility.gdshaderinc"

uniform sampler2D province_ids : filter_nearest, repeat_disable;
uniform sampler2D fog_paper : filter_linear_mipmap, repeat_disable;

void fragment() {
    if (player_fog && province_sight(unpack_id(textureLod(province_ids, UV, 0.0))) == 0u) {
        // 取没有罗盘和印边的羊皮纹理，覆盖底图已烘焙的海岸形状。
        float grain = textureLod(fog_paper, vec2(.43, .36) + UV * vec2(.44, .25), 2.0).r;
        vec2 rim = smoothstep(vec2(0.0), vec2(.025, .07), min(UV, 1.0 - UV));
        COLOR.rgb = (vec3(.73, .65, .48) + (grain - .5) * .55) * (.72 + .28 * rim.x * rim.y);
    }
}
