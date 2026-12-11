// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, world_vertex_coords, shadows_disabled;
stencil_mode read, compare_equal, 0;

#include "res://scenes/map/war_fog.gdshaderinc"
#include "res://scenes/map/map_highlight.gdshaderinc"

uniform sampler2D DiffuseTexture : filter_linear_mipmap, repeat_enable;
uniform vec2 fog_texture_fraction;
uniform vec3 strait_camera;
varying vec3 strait_world_position;

#define vCamPos strait_camera
#define vFoWOpacity_Time vec3(war_fog_weight, TIME, 0.)
#define MAP_SIZE_X terrain_map_size.x
#define MAP_SIZE_Y terrain_map_size.y
#define FOW_POW2_X fog_texture_fraction.x
#define FOW_POW2_Y fog_texture_fraction.y
#define FoWTexture province_ids
#define FoWDiffuse clouds

struct StraitInput { vec4 vPosition; vec4 vColor; vec2 vUV; };
struct StraitVertex { vec4 vPosition; vec4 vColor; vec2 vUV; vec3 vPos; };

float eu4_saturate(float value) { return clamp(value, 0., 1.); }
void eu4_clip(float value) { if (value < 0.) discard; }
vec4 mul(mat4 matrix, vec4 value) { return matrix * value; }
float GetMatrixData(mat4 matrix, int row, int column) { return matrix[column][row]; }

vec4 eu4_strait_visibility(vec2 at) {
	vec2 uv = at / fog_texture_fraction;
	float ti = float(player_fog && province_sight(province_at(uv)) == 0u);
	return vec4(ti, 0., 0., player_fog ? 1. - war_fallback_coverage(uv) : 1.);
}

// EU4_STRAIT_PROGRAM
#ifndef SOURCE_STRAIT
StraitVertex eu4_strait_vertex(StraitInput v, mat4 view_projection, vec3 _forward) {
	return StraitVertex(view_projection * v.vPosition, v.vColor, v.vUV, v.vPosition.xyz);
}
vec4 eu4_strait_pixel(StraitVertex v) {
	vec2 uv = vec2(fract(v.vPos.x / terrain_map_size.x), v.vPos.z / terrain_map_size.y);
	vec4 visibility = eu4_strait_visibility(uv * fog_texture_fraction);
	vec4 ink = texture(DiffuseTexture, v.vUV) * v.vColor;
	ink.a *= (1. - visibility.x) * visibility.w;
	return ink;
}
#endif

void vertex() {
	strait_world_position = VERTEX;
	StraitVertex mark = eu4_strait_vertex(StraitInput(vec4(VERTEX, 1.), COLOR, UV),
		PROJECTION_MATRIX * VIEW_MATRIX, -INV_VIEW_MATRIX[2].xyz);
	POSITION = mark.vPosition;
	COLOR = mark.vColor;
	UV = mark.vUV;
}

void fragment() {
	vec4 ink = eu4_strait_pixel(StraitVertex(vec4(0.), COLOR, UV, strait_world_position));
	ALBEDO = srgb_to_map_light(ink.rgb);
	ALPHA = ink.a;
}
