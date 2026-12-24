// SPDX-License-Identifier: GPL-3.0-only
uniform uint diplomacy_hover_country = 0u;
uniform vec4 selection_border_color = vec4(1.,.8,0.,1.);

uniform bool show_selected_area = false;
uniform sampler2D selected_area_mask : filter_nearest, repeat_disable;

bool in_selected_area(uint id) {
    ivec2 t = ivec2(int(id & 255u), int(id >> 8u));
    return t.y < textureSize(selected_area_mask, 0).y && texelFetch(selected_area_mask,t,0).r > .5;
}

// 在片元处计算投影到线段（含端点）的精确距离；转角和三岔处共用同一端点。
vec4 boundary_distances(vec2 uv, bool surface_edges, bool war_active, float sea_blend, out vec2 pigment_uv, out vec3 peace_bank, out vec2 band_uv, out vec2 other_bank, out vec4 band_stroke, out vec2 shore_land, out float shore, out float diplomacy_edge, out float war_ink) {
    vec2 p = map_uv(uv)*terrain_map_size;
    ivec4 header = boundary_tile(p);
    int first = header.r+header.g*256+header.b*65536;
    uint selected = peace_map_active ? 0u : (country_mode ? selected_country : selected_province);
    vec4 d = vec4(8.);
    pigment_uv = uv;
    peace_bank = vec3(uv,8.);
    band_uv = uv;
    other_bank = uv;
    band_stroke = vec4(0.);
    shore_land = uv;
    shore = 8.;
    diplomacy_edge = 8.;
    war_ink = 0.;
    WarCoverage fog = war_start();
    float fog_shore = 2.2;
    bool need_ids = player_fog || (!country_mode && selected!=0u);
    bool hide_band = false;
    bool band_sets_fill = false;
    bool peace_fill = peace_map_active && !use_terrain;
    float fill_distance = 8.;
    float fill_ray = -8.;
    for (int i=0;i<header.a;i++) {
        bool broad_sea;
        int index = boundary_segment_index(first+i,war_active && sea_blend>0.,broad_sea);
        if (index < 0) continue;
        vec2 q, axis;
        float axis2, along;
        float dist = boundary_distance(index,p,q,axis,axis2,along);
        if (dist>2.2 && (!broad_sea || dist>=9.)) continue;
        vec4 sides = texelFetch(border_segments,entry_texel(index+1),0);
        bool area = sides.x < 0.;
        bool wet_a = sides.y<0., wet_b = sides.w<0.;
        bool waste_a = abs(sides.x)>1., waste_b = sides.z>1.;
        sides=abs(sides);
        sides.xz=fract(sides.xz);
        uint pid_a = 0u, pid_b = 0u;
        if (need_ids) {
            pid_a = province_at(sides.xy);
            pid_b = province_at(sides.zw);
        }
        if (war_active) war_add_edge(fog,q,axis,axis2,pid_a,pid_b,broad_sea);
        if (war_active && wet_a!=wet_b) fog_shore = min(fog_shore,dist);
        if (dist>2.2 || !surface_edges || (player_fog && (province_sight(pid_a) == 0u ||
            province_sight(pid_b) == 0u))) continue;
        uint owner_a=owner_at(sides.xy), owner_b=owner_at(sides.zw);
        // 只选中成员与非成员之间的边；三岔处也允许光带跨过第三个省份的端点。
        if (!peace_map_active && diplomacy_hover_country != 0u) {
            bool owned_a = !wet_a && !waste_a && owner_a == diplomacy_hover_country;
            bool owned_b = !wet_b && !waste_b && owner_b == diplomacy_hover_country;
            if (owned_a != owned_b) diplomacy_edge = min(diplomacy_edge,dist);
        }
        if (selected!=0u) {
            uint a=country_mode ? owner_a : pid_a;
            uint b=country_mode ? owner_b : pid_b;
            bool picked = (a==selected)!=(b==selected);
            if (!country_mode && show_selected_area && !picked) picked = in_selected_area(a)!=in_selected_area(b);
            if (picked) d.z=min(d.z,dist);
        }
        vec2 tangent=axis, delta=q-along*axis;
        bool junction=false;
        if (along==0. || along==1.) {
            vec2 angles=texelFetch(border_segments,entry_texel(index+2),0).xy;
            float angle=along==0. ? angles.x : angles.y;
            junction=angle>PI;
            if (!junction) tangent=vec2(cos(angle),sin(angle));
        }
        bool side_a=tangent.x*delta.y-tangent.y*delta.x>=0.;
        if (peace_fill && !(wet_a && wet_b) && dist <= fill_distance+1e-5) {
            // 三岔端点等距时选最贴近片元方向的边，由矢量轮廓决定省份，不回读位图阶梯。
            float ray = junction ? -abs(dot(delta,axis))*inversesqrt(axis2) : 0.;
            if (dist < fill_distance-1e-5 || ray > fill_ray) {
                fill_distance = dist;
                fill_ray = ray;
                if (wet_a != wet_b) {
                    // 岸线只提供陆侧颜料，海陆覆盖由原有的海面混合决定。
                    pigment_uv = wet_a ? sides.zw : sides.xy;
                    peace_bank.z = 8.;
                } else {
                    pigment_uv = side_a ? sides.xy : sides.zw;
                    peace_bank = vec3(side_a ? sides.zw : sides.xy,dist);
                }
            }
        }
        if (junction) {
            uint here=province_at(uv);
            if (here==(need_ids?pid_a:province_at(sides.xy))) side_a=true;
            else if (here==(need_ids?pid_b:province_at(sides.zw))) side_a=false;
            else continue;
        }
        vec2 side=side_a?sides.xy:sides.zw;
        bool national=owner_a!=owner_b && !wet_a && !wet_b;
        if (trade_active && !wet_a && !wet_b) {
            national = any(notEqual(political_at(sides.xy).rgb, political_at(sides.zw).rgb));
        }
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
            float length_on_edge = sqrt(axis2);
            float distance_along = texelFetch(border_segments,entry_texel(index+2),0).z;
            band_stroke=vec4(distance_along+along*length_on_edge,side_a?1.:-1.,axis/length_on_edge);
            hide_band=waste_rim ? (side_a ? waste_a : waste_b) : (side_a ? owner_a : owner_b)==0u;
            band_sets_fill=waste_rim;
        }
        if (province_line && area && owner_a!=0u && owner_a==owner_b) d.w=min(d.w,dist);
        if (province_line && dist<d.x) {
            d.x=dist;
            if (!peace_fill) pigment_uv = national ? side : uv;
        }
    }
    if (!peace_fill && band_sets_fill && d.y<=d.x) pigment_uv=band_uv;
    if (hide_band) d.y=8.;
    if (war_active) war_ink=war_finish(fog,uv,sea_blend*smoothstep(.4,2.2,fog_shore));
    return d;
}

// 像素横截面与笔画重合的比例。窄于一个像素时，移动视角也不会在纯黑与透明之间跳变。
float stroke_coverage(float dist,float width,float pixel) {
    float h=max(.02,.5*pixel);
    return clamp((min(width,dist+h)-max(-width,dist-h))/(2.*h),0.,1.);
}

const float BORDER_STRIP_WIDTH = 1.5;

// EU4 border.shader + eu4.exe 1412DDFE3：两种高光共用全局 sin 相位与固定宽度。
vec3 paint_border_glow(vec3 base, vec4 material, bool selected, float dist, float across, float footprint, float latitude, float shadow) {
    float amount = .8 + .15*sin(TIME*2.5);
    vec4 glow_color = selected ? selection_border_color : vec4(1.,0.,0.,1.);
    float glow = smoothstep(0.,1.,amount-min(dist/BORDER_STRIP_WIDTH,.5))*glow_color.a;
    vec4 paint = vec4(clamp(material.rgb + glow_color.rgb*clamp(glow-.35*material.a,0.,1.),0.,1.),
                     max(material.a,glow-.2));
#ifdef SOURCE_SELECTION_BORDER
    paint = eu4_selection_border(material,glow_color,amount,across,shadow,glow);
#endif
    vec3 ink = paint.rgb;
    float alpha = paint.a*stroke_coverage(dist,BORDER_STRIP_WIDTH*.5,footprint);
    vec3 composed = mix(base,season_finish(ink,latitude),alpha);
    if (use_scene_restore) return composed;
    // 没有原版后处理资源时，保留备用地图的局部高光。
    vec3 bloom = mix(base,ink,alpha);
    float bloom_weight = max(max(bloom.r,max(bloom.g,bloom.b))-.5,0.)*.8;
    return clamp(composed+bloom*bloom_weight*min(1.,2.*alpha)*glow,0.,1.);
}

vec3 paint_boundaries(vec3 base, vec2 side_uv, vec2 other_uv, vec4 stroke, vec2 dx, vec2 dy, float footprint, float water, vec4 dist, float diplomacy_edge, float latitude, vec2 screen) {
    float glow_reach = BORDER_STRIP_WIDTH*.5+max(.02,.5*footprint);
    bool red = diplomacy_edge < glow_reach;
    bool yellow = dist.z < glow_reach && !(red && dist.z==diplomacy_edge);
    float aa = clamp(.55*footprint,.025,.65);
    float near_view = 1.-smoothstep(.35,1.5,footprint);
    float thin = (1.-smoothstep(.115-aa,.115+aa,dist.x))*mix(.33,.64,near_view);
    float far_view = smoothstep(.58,1.65,footprint);
    thin = mix(thin,.45*stroke_coverage(dist.x,.115,footprint),far_view);
    float area = (1.-smoothstep(.16-aa,.42+aa,dist.w))*.74*near_view;
    bool country_strip = use_borders && border_tint_ready && dist.y < 2.2;
    // 双岸纹理的中缝透出地表；同一条边不再叠加省界暗线。
    if ((country_strip && dist.y == dist.x) || (yellow && dist.z == dist.x) ||
        (red && diplomacy_edge == dist.x)) thin = 0.;
    if (yellow && dist.z == dist.w) area = 0.;
    float shadow = 1.;
    float shade = 1.;
#ifdef SOURCE_SELECTION_BORDER
    shadow = map_layer_shadow(EU4_BORDER_SHADOW_WEIGHT, screen);
    shade = eu4_border_shade(shadow);
#endif
    base = mix(base,vec3(.064,.060,.052)*shade,max(thin*mix(1.,.58,water),area));
    if (country_strip) {
        // 横跨两岸共 1.5 地图单位，沿边按 border.shader 的坐标采样。
        const float border_width = BORDER_STRIP_WIDTH;
        vec2 tangent = stroke.zw;
        vec2 normal = vec2(-tangent.y,tangent.x);
        vec2 along_across = vec2(stroke.x, .5+stroke.y*dist.y/border_width);
        vec2 strip_dx = vec2(dot(dx*terrain_map_size,tangent),dot(dx*terrain_map_size,normal)/border_width);
        vec2 strip_dy = vec2(dot(dy*terrain_map_size,tangent),dot(dy*terrain_map_size,normal)/border_width);
#ifdef SOURCE_SELECTION_BORDER
        vec2 strip = eu4_border_uv(along_across.x, along_across.y);
        strip_dx = eu4_border_uv(along_across.x+strip_dx.x, along_across.y+strip_dx.y)-strip;
        strip_dy = eu4_border_uv(along_across.x+strip_dy.x, along_across.y+strip_dy.y)-strip;
#else
        vec2 strip = along_across*vec2(.4,1.);
        strip_dx.x *= .4;
        strip_dy.x *= .4;
#endif
        float half_texel = .5/float(textureSize(country_border,0).y);
        strip.y = clamp(strip.y,half_texel,1.-half_texel);
        vec4 diffuse = textureGrad(country_border,strip,strip_dx,strip_dy);
        vec4 data = textureGrad(border_tint,strip,strip_dx,strip_dy);
        vec3 bank = political_at(side_uv).rgb;
        vec3 other = owner_at(other_uv)==0u ? bank : political_at(other_uv).rgb;
        vec3 tint0 = stroke.y > 0. ? bank : other;
        vec3 tint1 = stroke.y > 0. ? other : bank;
        // 普通国界每岸的三路遮罩使用同一国色，data.a 在线带两岸之间取色。
#ifdef SOURCE_SELECTION_BORDER
        vec4 paint = eu4_border_tint(diffuse, data, vec4(tint0,1.), vec4(tint1,1.));
        vec3 band = clamp(paint.rgb,0.,1.);
        float opacity = paint.a;
#else
        vec3 band = clamp(diffuse.rgb + dot(data.rgb,vec3(1.))*mix(tint0,tint1,data.a),0.,1.);
        float opacity = diffuse.a;
#endif
        float coverage = stroke_coverage(dist.y,border_width*.5,footprint);
        bool yellow_bank = yellow && dist.z == dist.y;
        bool red_bank = red && diplomacy_edge == dist.y;
        // 同一段国界在普通笔带本身增加发光，不重复叠一条新线。
        if (yellow_bank || red_bank) {
            base = paint_border_glow(base,vec4(band,opacity),!red_bank,dist.y,along_across.y,footprint,latitude,shadow);
            yellow = yellow && !yellow_bank;
            red = red && !red_bank;
        } else {
            base = mix(base,band*shade,opacity*coverage);
        }
    }
    // border1.dds 是普通省界的黑色窄芯；国盾悬停在岸线也使用同宽笔带。
    if (yellow) {
        float v=clamp(.5+dist.z/BORDER_STRIP_WIDTH,.5,1.);
        float alpha=use_borders?textureLod(province_border,vec2(.5,v),0.).a:.5*stroke_coverage(dist.z,.115,footprint);
        base = paint_border_glow(base,vec4(0.,0.,0.,alpha),true,dist.z,v,footprint,latitude,shadow);
    }
    if (red) {
        float v=clamp(.5+diplomacy_edge/BORDER_STRIP_WIDTH,.5,1.);
        float alpha=use_borders?textureLod(province_border,vec2(.5,v),0.).a:.5*stroke_coverage(diplomacy_edge,.115,footprint);
        base = paint_border_glow(base,vec4(0.,0.,0.,alpha),false,diplomacy_edge,v,footprint,latitude,shadow);
    }
    return base;
}
