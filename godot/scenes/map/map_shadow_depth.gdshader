// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, fog_disabled;

uniform sampler2D depth_buffer : hint_depth_texture, filter_nearest, repeat_disable;

void vertex() {
	POSITION = vec4(VERTEX.xy, 1.0, 1.0);
}

void fragment() {
	// 光源相机是正交投影；转换 Godot 的反向深度，令空白像素等于原版的远平面值 1。
	ALBEDO = vec3(1.0 - texture(depth_buffer, SCREEN_UV).r);
}
