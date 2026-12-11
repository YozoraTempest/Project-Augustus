// SPDX-License-Identifier: GPL-3.0-only

#ifdef SOURCE_TERRAIN_LIGHTING
uniform vec3 terrain_light_direction;
#endif

float terrain_tile_frequency(float map_height) {
#ifdef SOURCE_TERRAIN_LIGHTING
    return EU4_TERRAIN_TILE_FREQ / map_height;
#else
    return 1. / 16.;
#endif
}

vec4 terrain_atlas_weights(vec4 opacity, vec2 fraction) {
#ifdef SOURCE_TERRAIN_LIGHTING
    // 原版的 X 权重从右向左。本项目按纹理行从左上角取四个材质。
    return eu4_terrain_weights(opacity, vec2(1.0 - fraction.x, fraction.y));
#else
    vec2 x = vec2(1.0 - fraction.x, fraction.x);
    vec4 weight = vec4(x * (1.0 - fraction.y), x * fraction.y) * (1.0 + 10.0 * opacity);
    return weight / dot(weight, vec4(1.0));
#endif
}

vec3 terrain_tint(vec3 base, vec2 uv, bool painted) {
#ifdef SOURCE_TERRAIN_LIGHTING
    vec3 tint = eu4_terrain_season(terrain_color, terrain_color_next, uv, season_mix);
    return eu4_terrain_overlay(base, tint, painted);
#else
    vec3 tint = season_color(uv);
    vec3 overlay = mix(2.0 * tint * base, 1.0 - 2.0 * (1.0 - tint) * (1.0 - base), step(vec3(0.5), tint));
    return mix(base, overlay, painted ? .50 : .75);
#endif
}

vec3 terrain_ink(vec3 paper, vec3 pigment) {
#ifdef SOURCE_TERRAIN_LIGHTING
    return eu4_terrain_ink(paper, pigment);
#else
    float grey = dot(paper, vec3(0.212671, 0.715160, 0.072169));
    return .40 * grey + .45 * pigment;
#endif
}

// lighting.xyz 是地表法线，lighting.w 是投影的透光率；没有陆地采样时为 0。
vec3 light_terrain(vec3 color, vec4 lighting) {
    if (lighting.w == 0.) return color;
#ifdef SOURCE_TERRAIN_LIGHTING
    // 高度与细节法线保留贴图 RGB 顺序，原版光照使用 .rbg。
    return eu4_terrain_light(color, lighting.xzy, terrain_light_direction) * lighting.w;
#else
    float diffuse = .5 + .5 * dot(lighting.xyz, normalize(vec3(1., -.5, 1.)));
    return color * (1.5 * diffuse * diffuse * lighting.w);
#endif
}
