// SPDX-License-Identifier: GPL-3.0-only
uniform sampler2D border_lines : filter_nearest, repeat_disable;
uniform sampler2D border_links : filter_nearest, repeat_disable;
uniform sampler2D border_segments : filter_nearest, repeat_disable;

ivec2 entry_texel(int i) {return ivec2(i % 1024,i / 1024);}

// 在片元处计算投影到线段（含端点）的精确距离；转角和三岔处共用同一端点。
vec4 boundary_distances(vec2 uv, out vec2 pigment_uv, out vec2 band_uv, out vec2 other_bank, out vec2 shore_land, out float shore) {
    vec2 p = map_uv(uv)*terrain_map_size;
    ivec2 tile = clamp(ivec2(floor(p*.25)),ivec2(0),textureSize(border_lines,0)-ivec2(1));
    ivec4 header = ivec4(round(texelFetch(border_lines,tile,0)*255.));
    int first = header.r+header.g*256+header.b*65536;
    uint selected = country_mode ? selected_country : selected_province;
    vec4 d = vec4(8.);
    pigment_uv = uv;
    band_uv = uv;
    other_bank = uv;
    shore_land = uv;
    shore = 8.;
    bool hide_band = false;
    bool band_sets_fill = false;
    for (int i=0;i<header.a;i++) {
        int index = int(unpack_id(texelFetch(border_links,entry_texel(first+i),0)))*3;
        vec4 segment = texelFetch(border_segments,entry_texel(index),0);
        vec2 q = p-segment.xy;
        q.x -= round(q.x/terrain_map_size.x)*terrain_map_size.x;
        vec2 axis = segment.zw-segment.xy;
        float along = clamp(dot(q,axis)/max(dot(axis,axis),1e-8),0.,1.);
        float dist = length(q-along*axis);
        if (dist>2.2) continue;
        vec4 sides = texelFetch(border_segments,entry_texel(index+1),0);
        bool area = sides.x < 0.;
        bool wet_a = sides.y<0., wet_b = sides.w<0.;
        bool waste_a = abs(sides.x)>1., waste_b = sides.z>1.;
        sides=abs(sides);
        sides.xz=fract(sides.xz);
        vec2 tangent=axis, delta=q-along*axis;
        bool junction=false;
        if (along==0. || along==1.) {
            vec4 joins=texelFetch(border_segments,entry_texel(index+2),0);
            vec2 joined=along==0. ? joins.xy : joins.zw;
            junction=dot(joined,joined)<1e-8;
            if (!junction) tangent=joined;
        }
        bool side_a=tangent.x*delta.y-tangent.y*delta.x>=0.;
        if (junction) {
            uint here=province_at(uv);
            if (here==province_at(sides.xy)) side_a=true;
            else if (here==province_at(sides.zw)) side_a=false;
            else continue;
        }
        vec2 side=side_a?sides.xy:sides.zw;
        uint owner_a=owner_at(sides.xy), owner_b=owner_at(sides.zw);
        bool national=owner_a!=owner_b && !wet_a && !wet_b;
        // 荒地即使投票填成邻国颜色也仍是不可通行地块。笔带只占可通行一侧。
        bool waste_rim=(waste_a!=waste_b) && !wet_a && !wet_b;
        bool province_line=!waste_rim && !(waste_a && waste_b && !national);
        if (wet_a!=wet_b && dist<abs(shore)) {
            shore=(side_a?wet_a:wet_b) ? dist : -dist;
            shore_land=wet_a?sides.zw:sides.xy;
        }
        if ((waste_rim || national) && dist<d.y) {
            d.y=dist;
            band_uv=side;
            other_bank=side_a?sides.zw:sides.xy;
            hide_band=waste_rim ? (side_a ? waste_a : waste_b) : (side_a ? owner_a : owner_b)==0u;
            band_sets_fill=waste_rim;
        }
        if (province_line && area && owner_a!=0u && owner_a==owner_b) d.w=min(d.w,dist);
        if (selected!=0u) {
            uint a=country_mode?owner_a:province_at(sides.xy);
            uint b=country_mode?owner_b:province_at(sides.zw);
            if ((a==selected)!=(b==selected)) d.z=min(d.z,dist);
        }
        if (province_line && dist<d.x) {
            d.x=dist;
            pigment_uv = national ? side : uv;
        }
    }
    if (band_sets_fill && d.y<=d.x) pigment_uv=band_uv;
    if (hide_band) d.y=8.;
    return d;
}

// 像素横截面与笔画重合的比例。窄于一个像素时，移动视角也不会在纯黑与透明之间跳变。
float stroke_coverage(float dist,float width,float pixel) {
    float h=max(.02,.5*pixel);
    return clamp((min(width,dist+h)-max(-width,dist-h))/(2.*h),0.,1.);
}

vec3 paint_boundaries(vec3 base, vec2 uv, vec2 side_uv, float footprint, float water, vec4 dist) {
    uint selected = country_mode ? selected_country : selected_province;
    float aa = clamp(.55*footprint,.025,.65);
    float near_view = 1.-smoothstep(.35,1.5,footprint);
    float thin = (1.-smoothstep(.115-aa,.115+aa,dist.x))*mix(.33,.64,near_view);
    float far_view = smoothstep(.58,1.65,footprint);
    thin = mix(thin,.45*stroke_coverage(dist.x,.115,footprint),far_view);
    float area = (1.-smoothstep(.16-aa,.42+aa,dist.w))*.74*near_view;
    base = mix(base,vec3(.064,.060,.052),max(thin*mix(1.,.58,water),area));
    if (use_borders && dist.y < 2.2) {
        vec3 under = base;
        float cross_strip = clamp(dist.y/1.34,0.,1.);
        vec2 strip = vec2(dot(uv*terrain_map_size,vec2(.32,.24)),.5+.49*cross_strip);
        vec4 diffuse = textureLod(country_border,strip,0.);
        float tint = border_tint_ready ? textureLod(border_tint,strip,0.).r : .65;
        vec3 pigment = owner_at(side_uv)==0u ? base : political_at(side_uv).rgb;
        vec3 band = mix(base,pigment,.52)*(.88+.10*tint) + vec3(.048) + diffuse.rgb;
        float edge = 1.-smoothstep(1.18-aa,1.18+aa,dist.y);
        float lip = stroke_coverage(abs(dist.y-1.16),.075,footprint);
        float seam = stroke_coverage(dist.y,.125,footprint);
        base = mix(base,band,mix(.63,.96,diffuse.a)*edge);
        base = mix(base,vec3(.025,.027,.026),max(.96*seam,.90*lip));
        float hairline = stroke_coverage(dist.y,min(.82,.34*footprint),footprint);
        base = mix(base,mix(under,vec3(.045,.04,.035),.78*hairline),far_view);
    }
    if (selected!=0u && dist.z < 1.65+aa) {
        float pulse = .5+.5*cos(TIME*2.25);
        float halo = 1.-smoothstep(.12, mix(.55,1.5,pulse)+aa, dist.z);
        float core = 1.-smoothstep(.14-aa, mix(.22,.37,pulse)+aa, dist.z);
        base = mix(base, mix(vec3(.48,.32,.07),vec3(1.,.70,.10),pulse),halo*mix(.23,.87,pulse));
        base = mix(base, mix(vec3(.55,.39,.09),vec3(1.,.85,.25),pulse),core*mix(.47,1.,pulse));
    }
    return base;
}
