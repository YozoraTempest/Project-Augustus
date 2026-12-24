// SPDX-License-Identifier: GPL-3.0-only
#define SETTLEMENT_WAR_FOG
#include "res://scenes/map/war_fog.gdshaderinc"
uniform sampler2D height_coast : filter_linear_mipmap, repeat_disable;
uniform bool surface_details_ready;
uniform float frequency;

uniform float fade_in;
uniform float fade_out;
uniform bool lit_route = false;
uniform sampler2D route_normal : repeat_enable, filter_linear_mipmap;

float route_fade(float distance_from_end, float margin) {
	float ramp = distance_from_end - margin;
	if (margin > 0.0) {
		ramp *= clamp(1.0 + ramp / margin, 0.0, 1.0);
	}
	return clamp(ramp, 0.0, 1.0);
}

vec3 route_light(vec3 pigment, vec2 uv, vec3 world) {
#ifdef SOURCE_ROUTE_LIGHT
	if (lit_route) {
		vec3 normal = normalize(texture(route_normal, uv).rbg - 0.5);
		pigment = CalculateLighting(pigment, normal);
	}
	world.x -= round((world.x - vCamPos.x) / terrain_map_size.x) * terrain_map_size.x;
	return ApplyDistanceFog(pigment, world);
#else
	return pigment;
#endif
}

float route_transmission(vec2 ground) {
	if (!player_fog || war_fog_weight <= 0.) return 1.;
	vec2 at = map_uv(ground);
	vec2 dx = dFdx(ground), dy = dFdy(ground);
	float coverage;
	if (surface_details_ready) {
		float footprint = max(length(dx*terrain_map_size), length(dy*terrain_map_size));
		float coast = textureLod(height_coast, at, max(.55, log2(max(1., footprint)))).g;
		coverage = settlement_war_coverage(at, smoothstep(.16, .94, coast));
	} else {
		coverage = war_fallback_coverage(at);
	}
	return war_transmission(at, dx, dy, coverage);
}
