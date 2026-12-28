// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled;
// 行军线能跨过起伏地形，但不覆盖士兵、武器和旗杆已写入的前景轮廓。
stencil_mode read, compare_not_equal, 2;
#ifdef SOURCE_ARROW
#include "res://scenes/map/map_highlight.gdshaderinc"

// 原版的 CalculateLighting 直接使用 DDS 的颜色通道；入 Godot 视口时才转为线性值。
uniform sampler2D DiffuseTexture : filter_linear_mipmap, repeat_disable;
uniform sampler2D NormalMap : filter_linear_mipmap, repeat_disable;
uniform sampler2D SpecularMap : filter_linear_mipmap, repeat_disable;
uniform vec4 vProgress_MoveArmy;
uniform vec4 vDesaturationLengths;
uniform float fOffsetX;
uniform vec3 vLightDir;
uniform bool anchor_to_ground = false;

struct ArrowInput { vec3 vPosition; vec2 vTexCoord; };
struct ArrowVertex { vec4 vPosition; vec2 vTexCoord; vec3 vPos; };
varying vec3 arrow_position;

float eu4_saturate(float value) { return clamp(value, 0., 1.); }
vec3 eu4_saturate(vec3 value) { return clamp(value, vec3(0.), vec3(1.)); }
#define eu4_clip(value) if ((value) < 0.) return vec4(0.);
vec4 mul(mat4 matrix, vec4 value) { return matrix * value; }

// EU4_ARROW_PROGRAM
#undef eu4_clip

void vertex() {
	ArrowInput input = ArrowInput((MODEL_MATRIX * vec4(VERTEX, 1.)).xyz, UV.yx);
	ArrowVertex projected = eu4_arrow_vertex(input, PROJECTION_MATRIX * VIEW_MATRIX);
	// 舰队的箭尾和选中环使用同一水面高度，保留原版的经线偏移。
	if (anchor_to_ground) {
		projected.vPos.y = input.vPosition.y;
		projected.vPosition = PROJECTION_MATRIX * VIEW_MATRIX * vec4(projected.vPos, 1.);
	}
	POSITION = projected.vPosition;
	UV = projected.vTexCoord.yx;
	arrow_position = projected.vPos;
}

vec4 arrow_sample(vec2 at, vec3 world) {
	vec4 paint = eu4_arrow_pixel(ArrowVertex(vec4(0.), at, world));
	return vec4(srgb_to_map_light(paint.rgb) * paint.a, paint.a);
}

void fragment() {
	// 视口 MSAA 采样三角形边缘；贴图透明轮廓与进度裁切需要在片元内按子像素采样。
	vec2 at = UV.yx;
	vec2 du = dFdx(at) * .125;
	vec2 dv = dFdy(at) * .125;
	vec3 dx = dFdx(arrow_position) * .125;
	vec3 dy = dFdy(arrow_position) * .125;
	vec2 a = 3. * du + dv, b = 3. * dv - du;
	vec3 p = 3. * dx + dy, q = 3. * dy - dx;
	vec4 paint = .25 * (arrow_sample(at + a, arrow_position + p) +
		arrow_sample(at - a, arrow_position - p) +
		arrow_sample(at + b, arrow_position + q) +
		arrow_sample(at - b, arrow_position - q));
	ALBEDO = paint.a > 0. ? paint.rgb / paint.a : vec3(0.);
	ALPHA = paint.a;
}
#else
#include "res://scenes/map/army_metal.gdshaderinc"
#endif
