// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
#ifdef SOURCE_MAP_NAME
render_mode unshaded, cull_disabled, depth_draw_never, world_vertex_coords, shadows_disabled;
#else
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, world_vertex_coords, shadows_disabled;
#endif
stencil_mode read, compare_equal, 0;
#ifdef SOURCE_MAP_NAME
#include "res://scenes/map/war_fog.gdshaderinc"
#include "res://scenes/map/map_highlight.gdshaderinc"
#else
#include "res://scenes/map/map_visibility.gdshaderinc"
#endif

uniform sampler2D terrain_depth : hint_depth_texture, filter_nearest, repeat_disable;
uniform sampler2D known_country_labels : filter_nearest, repeat_disable;
uniform sampler2D province_label_bounds : filter_nearest, repeat_disable;
uniform bool countries = false;
uniform vec2 dimensions;
uniform sampler2D font_page : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform float opacity = 1.;
uniform float units_per_texel = 1.;
uniform float incline = 0.;
uniform bool limit_province_distance = false;
uniform float province_name_distance = 500.0;
uniform vec2 label_eye;
varying flat vec4 glyph_rect;
varying flat vec2 map_center;
varying flat vec4 map_to_uv;
varying flat float ink_opacity;
varying flat float atlas_ink;

#ifdef SOURCE_MAP_NAME
uniform vec3 label_camera;
uniform vec2 fog_texture_fraction;

#define vCamPos label_camera
#define vTargetOpacity_Fade vec2(opacity, ink_opacity)
#define vFoWOpacity_Time vec3(war_fog_weight, TIME, 0.)
#define MAP_SIZE_X dimensions.x
#define MAP_SIZE_Y dimensions.y
#define FOW_POW2_X fog_texture_fraction.x
#define FOW_POW2_Y fog_texture_fraction.y
#define FoWTexture province_ids
#define FoWDiffuse clouds

struct MapNameInput { vec3 vPosition; vec2 vTexCoord; };
struct MapNameVertex { vec4 vPosition; vec3 vPrepos; vec2 vTexCoord; };

float eu4_saturate(float value) { return clamp(value, 0., 1.); }
vec4 mul(mat4 matrix, vec4 value) { return matrix * value; }
float GetMatrixData(mat4 matrix, int row, int column) { return matrix[column][row]; }

vec4 eu4_name_visibility(vec2 at) {
	if (!player_fog) return vec4(1.);
	return vec4(0., 0., 0., 1. - war_fallback_coverage(at / fog_texture_fraction));
}

vec4 eu4_name_glyph(float lod_bias, vec2 at) {
	if (atlas_ink < .5) return vec4(0., 0., 0., 1.);
	vec4 glyph = texture(font_page, at, lod_bias);
	return vec4(map_light_to_srgb(glyph.rgb), glyph.a);
}

// EU4_MAP_NAME_PROGRAM
#endif

void vertex() {
    uint region=uint(round(INSTANCE_CUSTOM.r));
    ivec2 at=ivec2(int(region%256u),int(region/256u));
    atlas_ink=INSTANCE_CUSTOM.g;
    vec2 x_axis=MODEL_MATRIX[0].xz, y_axis=MODEL_MATRIX[1].xz;
    ink_opacity=1.;
    if (limit_province_distance) {
        // 原版用候选块最近边缘的距离；同一块内的各字共用透明度。
        vec4 bounds=texelFetch(province_label_bounds,at,0);
        vec2 delta=label_eye-(bounds.xy+bounds.zw)*.5;
        delta.x=mod(delta.x+dimensions.x*.5,dimensions.x)-dimensions.x*.5;
        delta=max(abs(delta)-(bounds.zw-bounds.xy)*.5,vec2(0.));
        float range2=province_name_distance*province_name_distance;
        ink_opacity*=clamp((range2-dot(delta,delta))/max(.51*range2,.001),0.,1.);
    }
    if (player_fog) {
        if (countries) {
            if (at.y>=textureSize(known_country_labels,0).y || texelFetch(known_country_labels,at,0).r<.5) ink_opacity=0.;
        } else if (province_sight(region)==0u) {
            ink_opacity=0.;
        }
    }
    if (atlas_ink>.5) {
        vec2 page=vec2(textureSize(font_page,0))*units_per_texel;
        glyph_rect=vec4(min(UV,UV2),max(UV,UV2));
        vec2 across=(UV2.x-UV.x)*page.x*x_axis;
        vec2 down=(UV.y-UV2.y)*page.y*y_axis;
        map_center=VERTEX.xz+(across+down)*.5;
        map_to_uv=vec4(x_axis/(max(dot(x_axis,x_axis),1e-10)*page.x),
                       -y_axis/(max(dot(y_axis,y_axis),1e-10)*page.y));
        // 包住地表从海平面至最高山脊的投影；片元只在最前面的坡面落墨一次。
        vec2 lo=VERTEX.xz+min(across,vec2(0.))+min(down,vec2(0.))-vec2(0.,49.*incline);
        vec2 hi=VERTEX.xz+max(across,vec2(0.))+max(down,vec2(0.));
        vec2 corner=mix(lo,hi,step(UV2,UV));
        VERTEX=vec3(corner.x,0.,corner.y);
    }
    if (ink_opacity<.001) VERTEX=vec3(0.);
#ifdef SOURCE_MAP_NAME
    MapNameVertex projected = eu4_map_name_vertex(MapNameInput(VERTEX, UV), PROJECTION_MATRIX * VIEW_MATRIX, -INV_VIEW_MATRIX[2].xyz);
    POSITION = projected.vPosition;
#endif
}

vec3 terrain_position(vec2 uv, mat4 inv_projection, mat4 inv_view) {
    float z = textureLod(terrain_depth, uv, 0.).r;
    vec4 eye = inv_projection * vec4(uv * 2. - 1., z, 1.);
    return (inv_view * vec4(eye.xyz / eye.w, 1.)).xyz;
}

void fragment() {
    vec4 glyph = vec4(0.,0.,0.,1.);
#ifdef SOURCE_MAP_NAME
    // TextMesh 只定义笔画轮廓，深度和雾效与图集字形共用可见坡面。
    vec3 ground = terrain_position(SCREEN_UV, INV_PROJECTION_MATRIX, INV_VIEW_MATRIX);
    vec2 at = UV;
#endif
    if (atlas_ink > .5) {
#ifndef SOURCE_MAP_NAME
        vec3 ground = terrain_position(SCREEN_UV, INV_PROJECTION_MATRIX, INV_VIEW_MATRIX);
#endif
        vec2 delta=ground.xz-map_center;
#ifdef SOURCE_MAP_NAME
        at=.5*(glyph_rect.xy+glyph_rect.zw)+vec2(dot(delta,map_to_uv.xy),dot(delta,map_to_uv.zw));
        if (any(lessThan(at,glyph_rect.xy)) || any(greaterThan(at,glyph_rect.zw))) discard;
#else
        vec2 at=.5*(glyph_rect.xy+glyph_rect.zw)+vec2(dot(delta,map_to_uv.xy),dot(delta,map_to_uv.zw));
        vec4 sample_ink=texture(font_page,at,-.75);
        if (any(lessThan(at,glyph_rect.xy)) || any(greaterThan(at,glyph_rect.zw)) || sample_ink.a<.025) discard;
        glyph=sample_ink;
#endif
    }
#ifdef SOURCE_MAP_NAME
	MapNameVertex projected = eu4_map_name_vertex(MapNameInput(ground, at), PROJECTION_MATRIX * VIEW_MATRIX, -INV_VIEW_MATRIX[2].xyz);
	DEPTH = projected.vPosition.z / projected.vPosition.w;
	glyph = eu4_map_name_pixel(projected);
	ALBEDO = srgb_to_map_light(glyph.rgb);
	ALPHA = glyph.a;
#else
    // Mapfont 的黑色实心与灰色描边共用同一图集，边缘随字形和地形一起投影。
    ALBEDO = glyph.rgb;
    float core = 1. - smoothstep(.003,.085,glyph.r);
    ALPHA = mix(glyph.a * .64, min(1., glyph.a * 1.44), core) * opacity * ink_opacity;
#endif
}
