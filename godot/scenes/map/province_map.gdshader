// SPDX-License-Identifier: GPL-3.0-only

shader_type canvas_item;
render_mode unshaded;

#include "res://scenes/map/map_colors.gdshaderinc"

uniform bool thematic_active = false;

// Both canvas and relief call this after the normal borders, lighting and fog.
vec3 thematic_color(vec2 uv, vec2 dx, vec2 dy, vec3 view, vec2 screen, out float share) {
    vec3 color = map_color(uv, dx, dy, view, screen, share);
    if (!thematic_active || share <= 0.) return color;
    uint id = province_at(uv);
    ivec2 at = ivec2(int(id & 255u), int(id >> 8u));
    vec4 ink = texelFetch(institution_palette, at, 0);
    // Political terrain leaves uncolonized land unpainted, even when explored.
    int flags = int(round(ink.a * 255.)) - 240;
    if (flags >= 0 && flags != 14 && terrain_ready && owner_at(uv) == 0u)
        color = mix(color, ink.rgb, .55 * share);
    if (flags <= 0 || flags > 9) return color;
    vec2 pos = uv / max(abs(dx) + abs(dy), vec2(.000001));
    if ((flags & 1) != 0 && fract((pos.x + pos.y) / 10.) < .28)
        color = mix(color, vec3(.08), .4 * share);
    if ((flags & 2) != 0 && (province_at(uv + dx*2.) != id || province_at(uv - dx*2.) != id ||
                            province_at(uv + dy*2.) != id || province_at(uv - dy*2.) != id))
        color = mix(color, vec3(1.), .85 * share);
    if ((flags & 12) != 0 && length(fract(pos / 12.) - .5) < .18)
        color = mix(color, (flags & 4) != 0 ? vec3(1.,.78,.12) : vec3(1.), .9 * share);
    return color;
}

void fragment() {
    float terrain_share;
    COLOR = vec4(thematic_color(UV, dFdx(UV), dFdy(UV), vec3(0.0, 0.0, 1.0), SCREEN_UV, terrain_share), 1.0);
}
