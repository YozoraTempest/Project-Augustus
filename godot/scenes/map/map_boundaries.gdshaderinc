// SPDX-License-Identifier: GPL-3.0-only
uniform sampler2D border_lines : filter_nearest, repeat_disable;
uniform sampler2D border_links : filter_nearest, repeat_disable;
uniform sampler2D border_segments : filter_nearest, repeat_disable;

ivec2 entry_texel(int i) {return ivec2(i % 1024,i / 1024);}

// 在片元处计算投影到线段（含端点）的精确距离；转角和三岔处共用同一端点。
vec4 boundary_distances(vec2 uv, out vec2 pigment_uv, out vec2 band_uv, out vec2 shore_land, out float shore) {
    vec2 p = map_uv(uv)*terrain_map_size;
    ivec2 tile = clamp(ivec2(floor(p*.25)),ivec2(0),textureSize(border_lines,0)-ivec2(1));
    ivec4 header = ivec4(round(texelFetch(border_lines,tile,0)*255.));
    int first = header.r+header.g*256+header.b*65536;
    uint selected = country_mode ? selected_country : selected_province;
    vec4 d = vec4(8.);
    pigment_uv = uv;
    band_uv = uv;
    shore_land = uv;
    shore = 8.;
    bool barren_band = false;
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
        if (wet_a!=wet_b && dist<abs(shore)) {
            shore=(side_a?wet_a:wet_b) ? dist : -dist;
            shore_land=wet_a?sides.zw:sides.xy;
        }
        if (national && dist<d.y) {
            d.y=dist;
            band_uv=side;
            barren_band=side_a ? (waste_a || owner_a==0u) : (waste_b || owner_b==0u);
        }
        else if (area && owner_a!=0u && owner_a==owner_b) d.w=min(d.w,dist);
        if (selected!=0u) {
            uint a=country_mode?owner_a:province_at(sides.xy);
            uint b=country_mode?owner_b:province_at(sides.zw);
            if ((a==selected)!=(b==selected)) d.z=min(d.z,dist);
        }
        if (dist<d.x) {
            d.x=dist;
            pigment_uv = national ? side : uv;
        }
    }
    if (barren_band) d.y=8.;
    return d;
}

vec3 paint_boundaries(vec3 base, vec2 uv, vec2 side_uv, float footprint, float water, vec4 dist) {
    uint selected = country_mode ? selected_country : selected_province;
    float aa = clamp(.55*footprint,.025,.65);
    float near_view = 1.-smoothstep(.35,1.5,footprint);
    float thin = (1.-smoothstep(.115-aa,.115+aa,dist.x))*mix(.33,.64,near_view);
    float area = (1.-smoothstep(.16-aa,.42+aa,dist.w))*.74*near_view;
    base = mix(base,vec3(.064,.060,.052),max(thin*mix(1.,.58,water),area));
    if (use_borders && dist.y < 1.4+aa) {
        float cross_strip = clamp(dist.y/1.34,0.,1.);
        vec2 strip = vec2(dot(uv*terrain_map_size,vec2(.32,.24)),.5+.49*cross_strip);
        vec4 diffuse = textureLod(country_border,strip,0.);
        float tint = border_tint_ready ? textureLod(border_tint,strip,0.).r : .65;
        vec3 pigment = political_at(side_uv).rgb;
        vec3 band = mix(base,pigment,.52)*(.88+.10*tint) + vec3(.048) + diffuse.rgb;
        float edge = 1.-smoothstep(1.18-aa,1.18+aa,dist.y);
        float lip = (1.-smoothstep(.075-aa,.075+aa,abs(dist.y-1.16)));
        float seam = 1.-smoothstep(.125-aa,.125+aa,dist.y);
        base = mix(base,band,mix(.63,.96,diffuse.a)*edge);
        base = mix(base,vec3(.025,.027,.026),max(.96*seam,.90*lip));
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
