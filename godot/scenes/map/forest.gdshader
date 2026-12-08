// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, world_vertex_coords, alpha_to_coverage;
stencil_mode write, 1;
uniform sampler2D leaves : filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D leaf_normal : filter_linear_mipmap, repeat_disable;
uniform sampler2D tree_tint : filter_linear, repeat_enable;
#include "res://scenes/map/map_season.gdshaderinc"
uniform sampler2D tree_seasons : filter_linear, repeat_disable;
uniform bool tree_seasons_ready = false;
uniform vec3 tree_phase;
uniform sampler2D ground : filter_linear, repeat_disable;
uniform bool historical_preview = false;
uniform sampler2D historical_palette : filter_nearest, repeat_disable;
uniform sampler2D province_ids : filter_nearest, repeat_disable;
uniform sampler2D ownership : filter_nearest, repeat_disable;
uniform vec2 dimensions;
uniform bool political = false;
varying vec2 palette_uv;
varying vec2 map_uv;
varying mat3 frame;
varying flat float hidden_root;
vec3 overlay(vec3 base, vec3 dye, float amount) {
    vec3 dyed = mix(2.*dye*base, 1.-2.*(1.-dye)*(1.-base), step(vec3(.5),dye));
    return mix(base,dyed,amount);
}
float ground_height(vec2 uv) {
    return max(0.,textureLod(ground,uv,0.).a*255.-93.7)*.30;
}
bool owned(vec2 uv) {
    if (!historical_preview) return any(greaterThan(textureLod(ownership,uv,0.),vec4(0.)));
    uvec4 bytes=uvec4(round(textureLod(province_ids,uv,0.)*255.));
    uint i=(bytes.r | (bytes.g<<8u) | (bytes.b<<16u) | (bytes.a<<24u))*2u;
    return any(greaterThan(texelFetch(historical_palette,ivec2(int(i%256u),int(i/256u)),0),vec4(0.)));
}
void vertex() {
    frame = mat3(normalize(TANGENT), normalize(BINORMAL), normalize(NORMAL));
    vec2 seed = vec2(mod(MODEL_MATRIX[3].x, dimensions.x), MODEL_MATRIX[3].z);
    float phase = atan(MODEL_MATRIX[2].x,MODEL_MATRIX[2].z)/TAU;
    palette_uv = UV2 + vec2(phase,0.);
    hidden_root = political && owned(seed/dimensions) ? 1. : 0.;
    VERTEX.y = MODEL_MATRIX[3].y + (VERTEX.y-MODEL_MATRIX[3].y)*(.75+.5*fract(palette_uv.x));
    map_uv = vec2(mod(VERTEX.x, dimensions.x), VERTEX.z) / dimensions;
    VERTEX.y += clamp(ground_height(map_uv)-ground_height(seed/dimensions),-4.,4.);
}
void fragment() {
    if (hidden_root > .5 || (political && owned(map_uv))) { discard; }
    vec4 leaf = texture(leaves, UV);
    vec3 dye = texture(tree_tint, palette_uv).rgb;
    vec3 climate = season_color(map_uv);
    vec3 green = overlay(overlay(leaf.rgb,dye,.5),climate,.25);
    if (tree_seasons_ready) {
        vec2 columns = (tree_phase.xy+.5)/8.;
        vec3 a = texture(tree_seasons,vec2(columns.x,palette_uv.y)).rgb;
        vec3 b = texture(tree_seasons,vec2(columns.y,palette_uv.y)).rgb;
        green += (mix(a,b,tree_phase.z)-.5)*clamp((.5-map_uv.y)*2.5,0.,1.);
    }
    vec3 n = normalize(frame * (texture(leaf_normal, UV).rgb * 2.0 - 1.0));
    float sun = 0.5 + 0.5 * dot(n, normalize(vec3(1.,1.,.5)));
    vec3 color = season_finish(max(green,vec3(0.))*(.24+.96*sun*sun),map_uv.y);
    ALBEDO = pow((color + 0.055) / 1.055, vec3(2.4));
    ALPHA = leaf.a;
    ALPHA_SCISSOR_THRESHOLD = 0.5;
    ALPHA_ANTIALIASING_EDGE = 0.32;
    ALPHA_TEXTURE_COORDINATE = UV * vec2(textureSize(leaves, 0));
}
