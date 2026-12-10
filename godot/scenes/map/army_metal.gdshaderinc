// SPDX-License-Identifier: GPL-3.0-only
#include "res://scenes/map/army_surface_light.gdshaderinc"
uniform sampler2D metal_color : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D attack_color : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D metal_normal : filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D metal_spec : filter_linear_mipmap_anisotropic, repeat_disable;
uniform bool is_ring = false;
uniform bool retreat = false;
uniform float tail;
uniform float front;
uniform float passed;
uniform float divider;
uniform float head_length = 6.25;
varying vec3 surface_to_eye;
varying vec3 world_position;

void vertex(){
	world_position = (MODEL_MATRIX*vec4(VERTEX,1.)).xyz;
	surface_to_eye = normalize(CAMERA_POSITION_WORLD - world_position);
}
void fragment(){
	vec2 basis_uv = UV;
	vec2 at = UV;
	float stripe = 0.;
	float fill = 0.;
	float coverage = 1.;
	if (is_ring){
		float a = -TIME*6.2831853*15./124.;
		basis_uv = mat2(vec2(cos(a),sin(a)),vec2(-sin(a),cos(a)))*(UV-.5)+.5;
		at = basis_uv;
	} else {
		float span = front-tail;
		float head = min(head_length,max(.001,span));
		float t = (UV.x-front+head)/head;
		at.x = t < 0. ? .035 : mix(.66,1.,clamp(t,0.,1.));
		float px = clamp(.5*fwidth(UV.x),.015,.18);
		stripe = 1.-smoothstep(.20-px,.20+px,abs(UV.x-divider));
		float feather = max(.001,.5*fwidth(UV.x));
		fill = max(stripe,1.-smoothstep(passed-feather,passed+feather,UV.x));
		float fade = max(feather,min(2.,span*.30));
		coverage = smoothstep(tail,tail+fade,UV.x)*step(UV.x,front);
		if (span<=0.) coverage=0.;
		float width_scale = mix(.44,1.,smoothstep(0.,head_length,span));
		float across = (UV.y-.5)/width_scale+.5;
		if (across<0. || across>1.) coverage=0.;
		at.y = .5*clamp(across,0.,1.);
	}
	// 从渲染几何求贴图的方向，让弯道和旋转的环共用金属光照。
	vec3 dx = dFdx(world_position), dy = dFdy(world_position);
	vec2 ux = dFdx(basis_uv), uy = dFdy(basis_uv);
	float orient = sign(ux.x*uy.y-ux.y*uy.x);
	vec3 tx = normalize((dx*uy.y-dy*ux.y)*orient);
	vec3 tz = (dy*ux.x-dx*uy.x)*orient;
	tz = normalize(tz-tx*dot(tz,tx));
	vec3 up = normalize(cross(tx,tz));
	if (dot(up,vec3(0.,1.,0.))<0.) up=-up;
	bool attack = !is_ring && !retreat && UV2.x>.5;
	vec4 ink = attack ? texture(attack_color,at) : texture(metal_color,at);
	vec3 raw_normal = texture(metal_normal,at).rgb;
	vec4 spec = texture(metal_spec,at);
	if (!is_ring) {
		vec2 filled = at+vec2(0.,.5);
		ink = mix(ink,attack ? texture(attack_color,filled) : texture(metal_color,filled),fill);
		raw_normal = mix(raw_normal,texture(metal_normal,filled).rgb,fill);
		spec = mix(spec,texture(metal_spec,filled),fill);
	}
	if (coverage<=0. ||
		any(lessThan(at,vec2(0.))) || any(greaterThan(at,vec2(1.))) || ink.a<.012) discard;
	vec3 nm = raw_normal*2.-1.;
	vec3 n = normalize(tx*nm.x-tz*nm.y+up*nm.z);
	vec3 sun = normalize(vec3(-.72,1.,-.62));
	vec3 half_dir = normalize(sun+normalize(surface_to_eye));
	float nh = max(0.,dot(n,half_dir));
	vec3 color;
	if (is_ring) {
		color = army_surface_light(map_light_to_srgb(ink.rgb),spec.a,n,ARMY_SURFACE_KEY,INV_VIEW_MATRIX[2].xyz);
	} else {
		color = ink.rgb*(.64+.46*max(0.,dot(n,sun)));
		float variance = clamp(dot(dFdx(n),dFdx(n))+dot(dFdy(n),dFdy(n)),0.,1.);
		float exponent = 48./(1.+24.*variance);
		float sheen = spec.r*(2.*pow(nh,10.)+2.8*(exponent/48.)*pow(nh,exponent));
		color += vec3(1.,.86,.65)*sheen;
		float gray = max(stripe,attack ? step(UV.x,passed) : step(divider,passed));
		color = mix(color,vec3(dot(color,vec3(.2126,.7152,.0722))),gray);
	}
	ALBEDO = color;
	ALPHA = ink.a*coverage;
}
