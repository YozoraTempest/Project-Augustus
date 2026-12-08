// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode ambient_light_disabled, cull_disabled;
stencil_mode write, 1;
#include "res://scenes/map/map_highlight.gdshaderinc"
uniform sampler2D diffuse_map : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D surface_normal : filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D surface_spec : filter_linear_mipmap_anisotropic, repeat_enable;
uniform bool has_detail_normal = false;
uniform bool has_spec = false;
uniform bool gilt = false;
uniform sampler2D banner : source_color, hint_default_white, filter_linear, repeat_disable;
uniform bool national_flag = false;
uniform sampler2D cloth_frames : filter_nearest, repeat_disable;
uniform float clip_fps = 0.;
varying vec3 base;
varying float gloss;

void vertex() {
	if (national_flag && clip_fps > 0.) {
		int count = textureSize(cloth_frames,0).y;
		float f = mod(TIME * clip_fps + fract(MODEL_MATRIX[3].z * .117) * float(count), float(count));
		vec3 a = texelFetch(cloth_frames, ivec2(VERTEX_ID,int(f)),0).xyz;
		vec3 b = texelFetch(cloth_frames, ivec2(VERTEX_ID,(int(f)+1)%count),0).xyz;
		VERTEX += mix(a,b,fract(f));
	}
}

void fragment() {
	vec4 texel = texture(diffuse_map, UV);
	vec3 color = texel.rgb;
	if (national_flag) {
		color *= mix(vec3(1.), texture(banner, UV2).rgb, texel.a);
	}
	if (has_detail_normal) {
		vec3 n = texture(surface_normal,UV).xyz*2.-1.;
		NORMAL = normalize(TANGENT*n.x - BINORMAL*n.y + NORMAL*n.z);
	}
	gloss = has_spec ? texture(surface_spec,UV).a : 0.;
	base = color;
	ALBEDO = vec3(1.);
}

void light() {
	float facing = clamp(dot(NORMAL,LIGHT)*.5+.5,0.,1.);
	float gleam = pow(max(dot(NORMAL,normalize(VIEW+LIGHT)),0.),gilt ? 24. : 10.);
	vec3 radiance = base*(.22+1.23*facing*facing*ATTENUATION);
	radiance += (gilt ? vec3(1.,.71,.33) : vec3(1.,.97,.91))*2.*gloss*gleam*ATTENUATION;
	DIFFUSE_LIGHT += map_highlight(radiance);
}
