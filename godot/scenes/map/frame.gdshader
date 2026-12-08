// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled;
uniform sampler2D wood_or_gold : source_color, filter_linear, repeat_enable;
uniform sampler2D surface_spec : hint_default_black, filter_linear, repeat_enable;
uniform bool metal = false;
varying vec3 frame_normal;
varying vec3 frame_tangent;
varying vec3 frame_bitangent;
void vertex() {
	frame_normal = NORMAL;
	frame_tangent = TANGENT;
	frame_bitangent = BINORMAL;
}
void fragment() {
	vec4 detail = texture(surface_spec,UV);
	vec3 n = normalize(frame_normal + (detail.x*2.-1.)*frame_tangent + (detail.y*2.-1.)*frame_bitangent);
	vec3 light = normalize(vec3(-.42,.77,-.48));
	float diffuse = max(dot(n, light), 0.);
	float glint = pow(max(dot(n, normalize(light + vec3(0.,1.,.16))),0.), 22.);
	vec3 color = texture(wood_or_gold,UV).rgb;
	ALBEDO = color * (.70 + 1.50*diffuse) + (metal ? vec3(.78,.54,.24) : vec3(.15,.10,.05)) * glint * detail.a;
}
