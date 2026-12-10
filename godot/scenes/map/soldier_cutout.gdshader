// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode cull_disabled, ambient_light_disabled, alpha_to_coverage_and_one, depth_prepass_alpha, depth_draw_always;
// 裁边材质在地图文字和选兵环之前落色；深度和前景轮廓只写入被覆盖的采样点。
stencil_mode write, 2;
#define SOLDIER_CUTOUT
#include "res://scenes/map/soldier_surface.gdshaderinc"
