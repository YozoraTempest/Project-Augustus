// SPDX-License-Identifier: GPL-3.0-only
#include "res://scenes/map/map_highlight.gdshaderinc"

// LIGHT_DIRECTION 来自 EU4 的 defines.lua；导入地图后 Z 轴反向。
const vec3 ARMY_SURFACE_KEY = vec3(2., 2., 1.) / 3.;

// spec 的 alpha 是高光强度，不是粗糙度。原版对所有材质使用同一宽度的高光瓣。
vec3 army_surface_light(vec3 paint_srgb, float mask, vec3 normal, vec3 key, vec3 eye) {
	float facing = clamp(.5 + .5 * dot(normal,key), 0., 1.);
	float nh = max(dot(normal,normalize(key+eye)), 0.);
	vec3 dx = dFdx(normal), dy = dFdy(normal);
	float power = 10. / (1. + 5. * min(1.,dot(dx,dx)+dot(dy,dy)));
	float glint = 2. * mask * min(1.,2. * (power/10.) * pow(nh,power));
	return srgb_to_map_light(min(vec3(1.),paint_srgb*(.24+.96*facing*facing)+glint));
}
