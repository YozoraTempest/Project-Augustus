// SPDX-License-Identifier: GPL-3.0-only
shader_type canvas_item;
render_mode unshaded;

uniform vec3 route_range;
uniform mat3 screen_to_map;
uniform float speed;
#include "res://scenes/map/trade_route_light.gdshaderinc"
void fragment() {
	vec2 ground = (screen_to_map * vec3(FRAGCOORD.xy, 1.)).xy / terrain_map_size;
	if (player_fog && province_sight(province_at(ground)) == 0u) discard;
	float position = mix(route_range.x, route_range.y, UV.x);
	float alpha = route_fade(position, fade_in) * route_fade(route_range.z - position, fade_out);
	vec2 route_uv = vec2((position - TIME * speed) * frequency, UV.y);
	COLOR = texture(TEXTURE, route_uv);
	vec2 at = ground * terrain_map_size;
	COLOR.rgb = route_light(COLOR.rgb, route_uv, vec3(at.x, 0., at.y));
	COLOR.rgb *= route_transmission(ground);
	COLOR.a *= alpha;
}
