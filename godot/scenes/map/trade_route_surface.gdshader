// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, shadows_disabled;
stencil_mode read, compare_equal, 0;

#include "res://scenes/map/map_highlight.gdshaderinc"
#include "res://scenes/map/trade_route_light.gdshaderinc"

uniform sampler2D route_texture : repeat_enable, filter_linear_mipmap;
uniform float half_width;
uniform float scroll;
varying vec3 route_world;

void vertex() {
	VERTEX.xz += NORMAL.xz * (2.0 * UV.y - 1.0) * half_width;
	route_world = VERTEX;
}

void fragment() {
	vec2 ground = route_world.xz / terrain_map_size;
	vec2 at = vec2(UV.x * frequency - TIME * scroll, UV.y);
	vec4 ink = texture(route_texture, at);
	if (ink.a == 0. || (player_fog && province_sight(province_at(ground)) == 0u)) discard;
	vec3 pigment = route_light(ink.rgb, at, route_world);
	ALBEDO = srgb_to_map_light(pigment * route_transmission(ground));
	ALPHA = ink.a * route_fade(UV.x, fade_in) * route_fade(UV2.x, fade_out);
}
