// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled;
// 地图表面之上仍由已写入模板的前景模型遮挡。
stencil_mode read, compare_not_equal, 2;
#include "res://scenes/map/map_highlight.gdshaderinc"
uniform sampler2D selection_diffuse : filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D selection_normal : filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D selection_spec : filter_linear_mipmap_anisotropic, repeat_disable;

#ifdef SOURCE_PDX_MESH
void fragment() {
	vec4 paint = texture(selection_diffuse, UV);
	vec4 spec = texture(selection_spec, UV);
	vec3 raw = texture(selection_normal, UV).rgb;
	mat3 frame = mat3(INV_VIEW_MATRIX) * mat3(normalize(TANGENT), normalize(BINORMAL), normalize(NORMAL));
	vec4 pixel = pdx_mesh_pixel(paint, spec, raw, frame, mat3(INV_VIEW_MATRIX) * VERTEX,
		vec4(0., 0., 0., 1.), 1., 0., pdx_light_direction,
		vec4(1.), vec4(1.), vec4(1.), selection_diffuse, vec2(0.));
	ALBEDO = srgb_to_map_light(pixel.rgb);
#ifdef PDX_ALPHA_BLEND
	ALPHA = pixel.a;
#endif
}
#else
void fragment() {
	vec4 paint = texture(selection_diffuse, UV);
	ALBEDO = srgb_to_map_light(paint.rgb);
	ALPHA = paint.a;
}
#endif
