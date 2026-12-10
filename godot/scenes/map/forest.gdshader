// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, world_vertex_coords, alpha_to_coverage, depth_draw_always;
uniform sampler2D leaves : filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D leaf_normal : hint_normal, filter_linear_mipmap, repeat_disable;
uniform sampler2D tree_tint : filter_linear, repeat_enable;
#include "res://scenes/map/map_season.gdshaderinc"
uniform sampler2D tree_seasons : filter_linear, repeat_disable;
uniform bool tree_seasons_ready = false;
uniform vec3 tree_phase;
uniform sampler2D ground : filter_linear_mipmap, repeat_disable;
uniform sampler2D light_field : filter_linear_mipmap, repeat_disable;
uniform float snow_detail = 0.;
uniform bool model_snow = false;
uniform bool use_exploration = false;
uniform sampler2D exploration : filter_nearest, repeat_disable;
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
varying flat float root_snow;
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
    uint i=(bytes.r | (bytes.g<<8u) | (bytes.b<<16u) | (bytes.a<<24u))*3u;
    return any(greaterThan(texelFetch(historical_palette,ivec2(int(i%256u),int(i/256u)),0),vec4(0.)));
}
void vertex() {
    frame = mat3(normalize(TANGENT), normalize(BINORMAL), normalize(NORMAL));
    vec2 seed = vec2(mod(MODEL_MATRIX[3].x, dimensions.x), MODEL_MATRIX[3].z);
    float phase = atan(MODEL_MATRIX[2].x,MODEL_MATRIX[2].z)/TAU;
    palette_uv = UV2 + vec2(phase,0.);
    vec2 root_uv = seed/dimensions;
    bool unknown = false;
    if (use_exploration) {
        ivec2 id = ivec2(INSTANCE_CUSTOM.xy);
        unknown = id.y >= textureSize(exploration,0).y || texelFetch(exploration,id,0).r == 0.;
    }
    hidden_root = unknown || (political && owned(root_uv)) ? 1. : 0.;
    root_snow = 0.;
    if (model_snow) {
        vec4 field = textureLod(light_field,root_uv,0.);
        float crown;
        root_snow = snow_cover(field,local_winter(field,root_uv.y),textureLod(ground,root_uv,1.35).b,1.,.5,crown);
    }
    VERTEX.y = MODEL_MATRIX[3].y + (VERTEX.y-MODEL_MATRIX[3].y)*(.75+.5*fract(palette_uv.x));
    map_uv = vec2(mod(VERTEX.x, dimensions.x), VERTEX.z) / dimensions;
    VERTEX.y += clamp(ground_height(map_uv)-ground_height(seed/dimensions),-4.,4.);
}
void fragment() {
    if (hidden_root > .5 || (political && owned(map_uv))) { discard; }
    vec4 leaf = texture(leaves, UV);
    // 保留 MSAA 叶缘和树林自身的深度；在地表深度复制后绘制，不把树冠写进地名的投影底图。
    float coverage = clamp((leaf.a-.5)/max(fwidth(leaf.a),.001)+.5,0.,1.);
    if (coverage <= 0.) discard;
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
    float up = mix(.77,n.y,snow_detail);
    float snow = clamp((up + root_snow - 1.)*root_snow*5.,0.,1.) * smoothstep(.55,.65,up);
    green = mix(green,vec3(.71,.73,.74),snow);
    n = normalize(n+vec3(0.,snow*.65,0.));
    float sun = 0.5 + 0.5 * dot(n, normalize(vec3(1.,1.,.5)));
    vec3 color = season_finish(max(green,vec3(0.))*(.24+.96*sun*sun),map_uv.y);
    ALBEDO = pow((color + 0.055) / 1.055, vec3(2.4));
    ALPHA = coverage;
}
