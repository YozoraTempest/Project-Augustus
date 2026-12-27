// SPDX-License-Identifier: GPL-3.0-only
#include "res://scenes/map/map_highlight.gdshaderinc"
#include "res://scenes/map/map_season.gdshaderinc"
#ifndef MAP_RIM
#define SETTLEMENT_WAR_FOG
#include "res://scenes/map/war_fog.gdshaderinc"
varying vec2 war_position;
#endif
uniform sampler2D diffuse_map : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D building_diffuse_map : filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D surface_normal : filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D surface_spec : filter_linear_mipmap_anisotropic, repeat_enable;
uniform bool pdx_building = false;
uniform bool has_detail_normal = false;
uniform bool has_spec = false;
uniform bool gilt = false;
#ifdef SOURCE_PDX_MESH
uniform sampler2D banner : hint_default_white, filter_linear, repeat_disable;
#else
uniform sampler2D banner : source_color, hint_default_white, filter_linear, repeat_disable;
#endif
uniform bool national_flag = false;
uniform vec2 trade_banner_grid = vec2(0.0);
uniform sampler2D cloth_frames : filter_nearest, repeat_disable;
uniform float clip_fps = 0.;
uniform bool use_exploration = false;
uniform sampler2D exploration : filter_nearest, repeat_disable;
uniform bool model_snow = false;
uniform bool snow_surface = false;
uniform sampler2D height_coast : filter_linear_mipmap, repeat_disable;
uniform sampler2D light_field : filter_linear_mipmap, repeat_disable;
uniform sampler2D footing_field : filter_nearest, repeat_disable;
uniform vec2 dimensions;
varying flat float ground_snow;
varying flat float trade_banner_slot;
#ifdef PDX_ALPHA_SHADOW
varying flat float pdx_shadow_pass;
#endif

float footing_height(vec2 uv) {
	ivec2 cells = textureSize(footing_field,0)-ivec2(1);
	vec2 at = clamp(uv,vec2(0.),vec2(1.))*vec2(cells);
	ivec2 a = min(ivec2(at),cells-ivec2(1));
	vec2 f = at-vec2(a);
	float east = texelFetch(footing_field,a+ivec2(1,0),0).r;
	float south = texelFetch(footing_field,a+ivec2(0,1),0).r;
	if (f.x+f.y <= 1.) {
		float north_west = texelFetch(footing_field,a,0).r;
		return north_west+(east-north_west)*f.x+(south-north_west)*f.y;
	}
	float south_east = texelFetch(footing_field,a+ivec2(1),0).r;
	return south_east+(south-south_east)*(1.-f.x)+(east-south_east)*(1.-f.y);
}

vec3 footing_rotate(vec3 value, vec3 up) {
	vec3 axis = vec3(up.z,0.,-up.x);
	vec3 turn = cross(axis,value);
	return value+turn+cross(axis,turn)/(1.+up.y);
}

void vertex() {
	trade_banner_slot = INSTANCE_CUSTOM.z;
#ifdef PDX_ALPHA_SHADOW
	pdx_shadow_pass = IN_SHADOW_PASS ? 1.0 : 0.0;
#endif
	if (clip_fps > 0.) {
		int count = textureSize(cloth_frames,0).y;
		float f = mod(TIME * clip_fps + fract(MODEL_MATRIX[3].z * .117) * float(count), float(count));
		vec3 a = texelFetch(cloth_frames, ivec2(VERTEX_ID,int(f)),0).xyz;
		vec3 b = texelFetch(cloth_frames, ivec2(VERTEX_ID,(int(f)+1)%count),0).xyz;
		VERTEX += mix(a,b,fract(f));
	}
	ground_snow = 0.;
	float model_scale = length(MODEL_MATRIX[1].xyz);
	if (INSTANCE_CUSTOM.w > .5) {
		// 跨经线副本复用同一块地基，地基形变也用于地图投影 pass。
		vec2 origin = MODEL_MATRIX[3].xz/dimensions;
		origin.x = fract(origin.x);
		mat3 basis = mat3(MODEL_MATRIX)/model_scale;
		float reference = footing_height(origin);
		if (CUSTOM1.y < max(CUSTOM0.z,CUSTOM0.w)*.36) {
			// 低矮路面跟随地表，不使用建筑的刚性底座。
			VERTEX.y += (footing_height(origin+(basis*VERTEX).xz*model_scale/dimensions)-reference)/model_scale;
		} else {
			float base_y = max(CUSTOM1.x,0.);
			vec3 pivot = vec3(CUSTOM0.x,base_y,CUSTOM0.y);
			vec2 center = origin+(basis*pivot).xz*model_scale/dimensions;
			vec2 x = basis[0].xz*(CUSTOM0.z*model_scale)/dimensions;
			vec2 z = basis[2].xz*(CUSTOM0.w*model_scale)/dimensions;
			float a = footing_height(center+x+z);
			float b = footing_height(center+x-z);
			float c = footing_height(center-x+z);
			float d = footing_height(center-x-z);
			float level = (a+b+c+d)*.25;
			vec2 slope = vec2((a+b-c-d)/max(4.*CUSTOM0.z*model_scale,.001),
				(a-b+c-d)/max(4.*CUSTOM0.w*model_scale,.001));
			vec3 up = normalize(vec3(-slope.x,1.,-slope.y));
			vec3 turned = footing_rotate(VERTEX-pivot,up);
			// 房屋整体随底座转动；只有与地面接缝的基脚补偿三角地表余差。
			float seam = 1.-smoothstep(0.,min(.07,CUSTOM1.y*.16),VERTEX.y-base_y);
			vec2 at = center+(basis*turned).xz*model_scale/dimensions;
			float plane = level+dot(slope,turned.xz*model_scale);
			float rise = max(max(footing_height(center)-level,0.),abs(a-b-c+d)*.25);
			float trim = footing_height(at)-plane;
			VERTEX = pivot+turned;
			VERTEX.y += (level-reference+mix(rise,trim,seam))/model_scale;
			NORMAL = footing_rotate(NORMAL,up);
			TANGENT = footing_rotate(TANGENT,up);
			BINORMAL = footing_rotate(BINORMAL,up);
		}
	}
	if (model_snow && snow_surface && !national_flag && INSTANCE_CUSTOM.z > .5) {
		vec2 at = MODEL_MATRIX[3].xz/dimensions;
		at.x = fract(at.x);
		vec4 field = textureLod(light_field,at,0.);
		float crown;
		ground_snow = snow_cover(field,local_winter(field,at.y),textureLod(height_coast,at,1.35).b,1.,.5,crown);
	}
	if (use_exploration) {
		ivec2 id = ivec2(INSTANCE_CUSTOM.xy);
		// 收拢未知地块的顶点，同一网格在主视图、模板与投影里都不会留下轮廓。
		if (id.y >= textureSize(exploration,0).y || texelFetch(exploration,id,0).r == 0.) VERTEX = vec3(0.);
	}
#ifndef MAP_RIM
	war_position = (MODEL_MATRIX*vec4(VERTEX,1.)).xz/terrain_map_size;
#endif
}

float mesh_specular_integral(float alignment) {
	const float plateau = .933033; // 2^(-1/10)，原版高光在此达到上限。
	return (2./11.)*pow(clamp(alignment,0.,plateau),11.)+max(alignment-plateau,0.);
}

float mesh_specular(float alignment) {
	// 在一个像素内平均原版曲线；放大时保留原亮度和高光宽度。
	float width = fwidth(alignment);
	if (width < .002) return clamp(2.*pow(clamp(alignment,0.,1.),10.),0.,1.);
	return (mesh_specular_integral(alignment+.5*width)-mesh_specular_integral(alignment-.5*width))/width;
}

#ifdef MAP_RIM
vec3 grade_rim(vec3 lit) {
	if (!rim_scene_restore) lit = srgb_to_map_light(season_grade(map_light_to_srgb(lit),rim_hsv,rim_balance));
	return lit;
}
#endif

void fragment() {
#ifndef PDX_ALPHA_BLEND
	// 地图投影相机只复制深度；不透明模型无需再次计算颜色和战争迷雾。
	if (CAMERA_VISIBLE_LAYERS == (1u << 17u)) {
		ALBEDO = vec3(0.);
	} else
#endif
	{
	vec2 flag_uv = UV2;
	if (trade_banner_grid.x > 0.0) {
		vec2 tile = vec2(mod(trade_banner_slot, trade_banner_grid.x), floor(trade_banner_slot / trade_banner_grid.x));
		vec2 inset = 0.5 * trade_banner_grid / vec2(textureSize(banner, 0));
		flag_uv = (tile + clamp(UV2, inset, 1.0 - inset)) / trade_banner_grid;
	}
#ifdef SOURCE_PDX_MESH
	vec4 paint = texture(building_diffuse_map, UV);
	vec4 spec = has_spec ? texture(surface_spec, UV) : vec4(0.0);
	vec3 raw = has_detail_normal ? texture(surface_normal, UV).rgb : vec3(0.5, 0.5, 1.0);
	mat3 model_frame = mat3(INV_VIEW_MATRIX) * mat3(normalize(TANGENT), normalize(BINORMAL), normalize(NORMAL));
	float transmission = 1.0;
#ifdef MAP_RIM
	float fog_weight = 0.0;
	// 正交画面的每个像素共用视线方向。高光继续指向相机位置。
	vec3 fog_position = mat3(INV_VIEW_MATRIX) * (PROJECTION_MATRIX[3].w != 0.0 ? vec3(0.,0.,VERTEX.z) : VERTEX);
#else
	float fog_weight = war_fog_weight;
	if (use_exploration && war_fog_weight > 0.0) {
		vec2 at = map_uv(war_position);
		vec2 dx = dFdx(war_position), dy = dFdy(war_position);
		float footprint = max(length(dx*terrain_map_size),length(dy*terrain_map_size));
		float coast = textureLod(height_coast,at,max(.55,log2(max(1.,footprint)))).g;
		float coverage = settlement_war_coverage(at,smoothstep(.16,.94,coast));
		transmission = war_transmission(at,dx,dy,coverage);
	}
#endif
	vec4 pixel = pdx_mesh_pixel(paint, spec, raw, model_frame, mat3(INV_VIEW_MATRIX) * VERTEX,
#ifdef MAP_RIM
		fog_position,
#endif
		vec4(0.0, ground_snow, ground_snow, 1.0), transmission, fog_weight, pdx_light_direction,
		vec4(1.0), vec4(1.0), vec4(1.0), banner, flag_uv);
#ifdef PDX_ALPHA_BLEND
	ALPHA = pixel.a;
#ifdef PDX_ALPHA_SHADOW
	if (pdx_shadow_pass > 0.5) {
		if (!pdx_model_shadow(paint.a)) discard;
		ALPHA = 1.0;
	}
#endif
#endif
#ifdef MAP_RIM
	ALBEDO = grade_rim(srgb_to_map_light(pixel.rgb));
#else
	ALBEDO = srgb_to_map_light(pixel.rgb);
#endif
#else
	if (has_detail_normal) {
		vec3 n = texture(surface_normal,UV).xyz*2.-1.;
		NORMAL = normalize(normalize(TANGENT)*n.x - normalize(BINORMAL)*n.y + normalize(NORMAL)*n.z);
	}
	float gloss = has_spec ? texture(surface_spec,UV).a : 0.;
	// 原版材质光和地面投影各用一个方向。投影由地图的 DirectionalLight3D 保留。
	vec3 key = normalize(mat3(VIEW_MATRIX)*vec3(1.,1.,.5));
	vec3 n = normalize(NORMAL);
	float facing = 0.;
	vec3 lit;
	if (pdx_building) {
		// 原版在 DDS 的显示色值上采样和合成，最后转为 Godot 的线性光。
		vec3 paint = texture(building_diffuse_map,UV).rgb;
		if (ground_snow > 0.) {
			vec3 up = mat3(VIEW_MATRIX)*vec3(0.,1.,0.);
			float ledge = dot(n,up);
			float snow = ground_snow*clamp((ledge-.105)/max(.01,fwidth(ledge))+.5,0.,1.);
			paint = mix(paint,vec3(.7),clamp((snow-.1)*3.5,0.,1.));
			n = normalize(n+snow*up);
		}
		facing = clamp(dot(n,key)*.5+.5,0.,1.);
		vec3 diffuse = clamp(paint*(.24+.96*facing*facing),vec3(0.),vec3(1.));
		// 即使地图用正交相机，原版高光也用表面指向相机位置的方向。
		float alignment = dot(n,normalize(normalize(-VERTEX)+key));
		float highlight = has_spec ? 2.*gloss*mesh_specular(alignment) : 0.;
		lit = srgb_to_map_light(clamp(diffuse+vec3(highlight),vec3(0.),vec3(1.)));
	} else {
		vec4 texel = texture(diffuse_map, UV);
		vec3 color = texel.rgb;
		if (national_flag) {
			color *= mix(vec3(1.), texture(banner, flag_uv).rgb, texel.a);
		}
		facing = clamp(dot(n,key)*.5+.5,0.,1.);
		float nh = max(dot(n,normalize(VIEW+key)),0.);
		vec3 paint = map_light_to_srgb(color);
		vec3 diffuse = paint*(.24+.96*facing*facing);
		vec3 reflectance = gilt ? vec3(1.,.71,.33) : vec3(1.);
#ifndef MAP_RIM
		// 国旗的染色区只留下布料微光。
		reflectance = mix(reflectance,mix(paint,vec3(1.),.64),smoothstep(.06,.35,gloss));
		if (national_flag) gloss *= mix(1.,.12,texel.a);
		vec3 change_x = dFdx(n), change_y = dFdy(n);
		float spread = 1. + 5. * (dot(change_x,change_x)+dot(change_y,change_y));
		float gleam = pow(nh,max(2.,10./spread))/spread;
#else
		float gleam = pow(nh,gilt ? 24. : 10.);
#endif
		vec3 highlight = (2.*gloss*min(1.,2.*gleam))*reflectance;
		lit = map_highlight(srgb_to_map_light(diffuse+highlight));
	}
#ifdef MAP_RIM
	lit = grade_rim(lit);
#else
	if (use_exploration && war_fog_weight > 0.) {
		vec2 at = map_uv(war_position);
		vec2 dx = dFdx(war_position), dy = dFdy(war_position);
		float footprint = max(length(dx*terrain_map_size),length(dy*terrain_map_size));
		float coast = textureLod(height_coast,at,max(.55,log2(max(1.,footprint)))).g;
		float coverage = settlement_war_coverage(at,smoothstep(.16,.94,coast));
		float transmission = war_transmission(at,dx,dy,coverage);
		if (transmission < 1.) lit = srgb_to_map_light(map_light_to_srgb(lit)*transmission);
	}
#endif
	ALBEDO = lit;
#endif
	}
}
