// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled;
// 保持平面的轮廓，只让最前方的旗布和旗杆遮住选兵环。
stencil_mode read, compare_not_equal, 2;
#include "res://scenes/map/army_metal.gdshaderinc"
