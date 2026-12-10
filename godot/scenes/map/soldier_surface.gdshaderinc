// SPDX-License-Identifier: GPL-3.0-only
#include "res://scenes/map/army_surface_light.gdshaderinc"
uniform sampler2D diffuse_map : hint_default_white, filter_linear_mipmap_anisotropic;
uniform sampler2D normal_map : filter_linear_mipmap_anisotropic;
uniform sampler2D spec_map : hint_default_black, filter_linear_mipmap_anisotropic;
uniform sampler2D flag_map : source_color, hint_default_white, filter_linear_mipmap_anisotropic, repeat_disable;
uniform bool has_normal = false;
uniform bool has_spec = false;
uniform bool uniform_colors = false;
uniform bool flag_atlas = false;
instance uniform vec4 primary_color : source_color = vec4(1.);
instance uniform vec4 secondary_color : source_color = vec4(1.);
instance uniform vec4 tertiary_color : source_color = vec4(1.);
varying vec3 direct_light;

void fragment() {
	vec4 diffuse = texture(diffuse_map, UV);
#ifdef SOLDIER_CUTOUT
	// 旗槽的 alpha 仍然混合旗面颜色；只有原版裁边材质才把 alpha 当覆盖率。
	ALPHA = diffuse.a;
	ALPHA_SCISSOR_THRESHOLD = .28;
	ALPHA_ANTIALIASING_EDGE = .17;
	ALPHA_TEXTURE_COORDINATE = UV * vec2(textureSize(diffuse_map, 0));
#endif
	vec4 spec = has_spec ? texture(spec_map, UV) : vec4(0.);
	// 原版直接过滤 DDS 的显示色值，合成反光后才转成 Godot 的线性光。
	vec3 color = diffuse.rgb;
	if (uniform_colors) {
		// 原版 spec 的 RGB 记录三层制服染色，A 才记录光泽。
		color *= mix(vec3(1.), spec.r*map_light_to_srgb(primary_color.rgb), spec.r)
			  * mix(vec3(1.), spec.g*map_light_to_srgb(secondary_color.rgb), spec.g)
			  * mix(vec3(1.), spec.b*map_light_to_srgb(tertiary_color.rgb), spec.b);
	}
	if (flag_atlas) {
		color *= mix(vec3(1.), map_light_to_srgb(texture(flag_map, UV2).rgb), diffuse.a);
	}
	if (has_normal) {
		vec3 n = texture(normal_map, UV).xyz * 2. - 1.;
		NORMAL = normalize(normalize(TANGENT)*n.x - normalize(BINORMAL)*n.y + normalize(NORMAL)*n.z);
	}
	vec3 normal = normalize(NORMAL);
	vec3 key = mat3(VIEW_MATRIX)*ARMY_SURFACE_KEY;
	float facing = clamp(.5 + .5*dot(normal,key),0.,1.);
	// 地图虽用正交投影，原版仍逐像素取指向相机位置的向量。
	float nh = clamp(dot(normal,normalize(key+normalize(-VERTEX))),0.,1.);
	vec3 ambient = srgb_to_map_light(.24*color);
	float glint = 2.*spec.a*min(1.,2.*pow(nh,10.));
	vec3 diffuse_light = min(vec3(1.),color*(.24+.96*facing*facing));
	direct_light = srgb_to_map_light(min(vec3(1.),diffuse_light+glint))-ambient;
	ALBEDO = vec3(1.);
	EMISSION = ambient;
}

void light() {
	// 投影方向保留地图太阳的配置，材质高光使用原版独立的光照方向。
	DIFFUSE_LIGHT += direct_light * ATTENUATION * LIGHT_COLOR / PI;
}
