// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled;
uniform sampler2D metal_color : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D metal_normal : filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D metal_spec : filter_linear_mipmap_anisotropic, repeat_disable;
uniform bool is_ring = false;
uniform float tail;
uniform float front;
uniform float passed;
uniform float divider;
uniform float head_length = 6.25;
uniform bool drape = false;
uniform sampler2D height_coast : filter_linear, repeat_disable;
uniform vec2 cells;
uniform vec2 map_size;
uniform float height_scale;
varying vec3 surface_to_eye;
uniform bool on_globe = false;
varying vec3 world_position;
float height_at(vec2 grid){
	return max(textureLod(height_coast,grid/cells,0.).a*255.-93.7,0.)*height_scale;
}
void vertex(){
	if (drape){
		vec2 grid=(MODEL_MATRIX*vec4(VERTEX,1.)).xz/map_size;
		grid=vec2(fract(grid.x),clamp(grid.y,0.,1.))*cells;
		vec2 i=min(floor(grid),cells-1.), f=grid-i;
		float x=height_at(i+vec2(1.,0.)), y=height_at(i+vec2(0.,1.));
		float base=f.x+f.y<=1.?height_at(i):height_at(i+1.);
		float h=f.x+f.y<=1.? base+(x-base)*f.x+(y-base)*f.y : base+(y-base)*(1.-f.x)+(x-base)*(1.-f.y);
		VERTEX.y=h-MODEL_MATRIX[3].y+.26;
	}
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
		float head = min(head_length,max(.001,front-tail));
		float t = (UV.x-front+head)/head;
		at.x = t < 0. ? .035 : mix(.66,1.,clamp(t,0.,1.));
		float px = clamp(.5*fwidth(UV.x),.015,.18);
		stripe = 1.-smoothstep(.20-px,.20+px,abs(UV.x-divider));
		float feather = max(.001,.5*fwidth(UV.x));
		fill = max(stripe,1.-smoothstep(passed-feather,passed+feather,UV.x));
		coverage = smoothstep(tail-feather,tail+feather,UV.x)*(1.-smoothstep(front-feather,front+feather,UV.x));
		if (front<=tail) coverage=0.;
		at.y = .5*UV.y;
	}
	// 从实际地图曲面求贴图的两个方向：弯道、旋转的环和球面使用同一束光。
	vec3 dx = dFdx(world_position), dy = dFdy(world_position);
	vec2 ux = dFdx(basis_uv), uy = dFdy(basis_uv);
	float orient = sign(ux.x*uy.y-ux.y*uy.x);
	vec3 tx = normalize((dx*uy.y-dy*ux.y)*orient);
	vec3 tz = (dy*ux.x-dx*uy.x)*orient;
	tz = normalize(tz-tx*dot(tz,tx));
	vec3 up = normalize(cross(tx,tz));
	if (dot(up,on_globe ? world_position : vec3(0.,1.,0.))<0.) up=-up;
	vec4 ink = texture(metal_color,at);
	vec3 raw_normal = texture(metal_normal,at).rgb;
	vec4 spec = texture(metal_spec,at);
	if (!is_ring) {
		vec2 filled = at+vec2(0.,.5);
		ink = mix(ink,texture(metal_color,filled),fill);
		raw_normal = mix(raw_normal,texture(metal_normal,filled).rgb,fill);
		spec = mix(spec,texture(metal_spec,filled),fill);
	}
	if (coverage<=0. || (on_globe && dot(world_position,surface_to_eye)<0.) ||
		any(lessThan(at,vec2(0.))) || any(greaterThan(at,vec2(1.))) || ink.a<.012) discard;
	vec3 nm = raw_normal*2.-1.;
	vec3 n = normalize(tx*nm.x-tz*nm.y+up*nm.z);
	vec3 sun = normalize(vec3(-.72,1.,-.62));
	vec3 half_dir = normalize(sun+normalize(surface_to_eye));
	float nh = max(0.,dot(n,half_dir));
	float mask = is_ring ? spec.a : spec.r;
	vec3 color = ink.rgb*(.64+.46*max(0.,dot(n,sun)));
	// 用一个像素覆盖的法线差异压低亚像素尖峰，旋转与缩放时保留连续的亮边。
	float variance = clamp(dot(dFdx(n),dFdx(n))+dot(dFdy(n),dFdy(n)),0.,1.);
	float exponent = 48./(1.+24.*variance);
	float sheen = mask*(2.*pow(nh,10.)+2.8*(exponent/48.)*pow(nh,exponent));
	color += vec3(1.,.86,.65)*sheen;
	if (!is_ring) {
		float gray = max(stripe,step(divider,passed));
		color = mix(color,vec3(dot(color,vec3(.2126,.7152,.0722))),gray);
	}
	ALBEDO = color;
	ALPHA = ink.a*coverage;
}
