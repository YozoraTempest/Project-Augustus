// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled;
// 行军线能跨过起伏地形，但不覆盖士兵、武器和旗杆已写入的前景轮廓。
stencil_mode read, compare_not_equal, 2;
#include "res://scenes/map/army_metal.gdshaderinc"
