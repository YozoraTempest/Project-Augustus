// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode cull_disabled, ambient_light_disabled;
// 与旗布共用前景轮廓：地名和选兵环只在实际通过深度测试的兵模像素上避让。
stencil_mode write, 2;

#include "res://scenes/map/soldier_surface.gdshaderinc"
