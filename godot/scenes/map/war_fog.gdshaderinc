// SPDX-License-Identifier: GPL-3.0-only
#include "res://scenes/map/map_visibility.gdshaderinc"

uniform sampler2D province_ids : filter_nearest, repeat_disable;
uniform sampler2D border_lines : filter_nearest, repeat_disable;
uniform sampler2D border_links : filter_nearest, repeat_disable;
uniform sampler2D border_segments : filter_nearest, repeat_disable;
uniform sampler2D clouds : filter_linear_mipmap, repeat_enable;
uniform bool clouds_ready = false;
uniform vec2 terrain_map_size = vec2(5632.0, 2048.0);
uniform bool wrap_horizontal = false;
uniform sampler2D war_fog_levels : filter_nearest, repeat_disable;
uniform float war_fog_phase = 1.0;
uniform float war_fog_weight = 0.0;

vec2 map_uv(vec2 uv) {
    return vec2(wrap_horizontal ? fract(uv.x) : clamp(uv.x, 0.0, 1.0), clamp(uv.y, 0.0, 1.0));
}

uint province_at(vec2 uv) {
    return unpack_id(textureLod(province_ids, map_uv(uv),0.));
}

ivec2 entry_texel(int i) {return ivec2(i % 1024,i / 1024);}

uvec2 boundary_provinces(float encoded, vec4 sides) {
    uint bits = floatBitsToUint(encoded);
    if (bits == 0u) return uvec2(province_at(sides.xy),province_at(sides.zw));
    // 第三纹素的 W 按 border_field.rs 的位布局保存两侧编号。
    uint ids = bits - 0x00800000u;
    return uvec2(ids & 0x7fffu,ids >> 15u);
}

ivec4 boundary_tile(vec2 p) {
    ivec2 tile = clamp(ivec2(floor(p*.5)),ivec2(0),textureSize(border_lines,0)-ivec2(1));
    return ivec4(round(texelFetch(border_lines,tile,0)*255.));
}

// 相邻线段共用两岸省份，起点和结尾均为纹素索引。外圈只参与海雾。
ivec2 boundary_run(int slot, bool wide_war, out bool broad_sea) {
    uint link = unpack_id(texelFetch(border_links,entry_texel(slot),0));
    broad_sea = wide_war && (link & 0x80000000u)!=0u;
    if (!broad_sea && (link & 0x40000000u)!=0u) return ivec2(-1);
    int start = int(link & 0x007fffffu)*3;
    return ivec2(start, start + (1 + int((link >> 23u) & 127u))*3);
}

float boundary_distance(int index, vec2 p, out vec2 q, out vec2 axis, out float axis2, out float along) {
    vec4 segment = texelFetch(border_segments,entry_texel(index),0);
    q = p-segment.xy;
    q.x -= round(q.x/terrain_map_size.x)*terrain_map_size.x;
    axis = segment.zw-segment.xy;
    axis2 = dot(axis,axis);
    along = clamp(dot(q,axis)/max(axis2,1e-8),0.,1.);
    return length(q-along*axis);
}

float war_fog_level(uint id) {
    vec2 levels = texelFetch(war_fog_levels, ivec2(int(id % 256u), int(id / 256u)), 0).rg;
    return mix(levels.x, levels.y, war_fog_phase);
}

float war_fallback_coverage(vec2 uv) {
    vec2 size = vec2(textureSize(province_ids, 0));
    vec2 cell = uv * size - .5;
    vec2 step_uv = 1. / size;
    vec2 at = (floor(cell) + .5) * step_uv;
    vec2 f = fract(cell);
    float a = war_fog_level(province_at(at));
    float b = war_fog_level(province_at(at+vec2(step_uv.x,0.)));
    float c = war_fog_level(province_at(at+vec2(0.,step_uv.y)));
    float d = war_fog_level(province_at(at+step_uv));
    return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
}

// 岸线仍用 2.2 单位羽化；海区外圈仅由新版静态索引的海—海线段贡献。
const float WAR_RADIUS2 = 2.2 * 2.2;
const float WAR_SEA_RADIUS2 = 8.8 * 8.8;
struct WarCoverage {
    float base;
    float correction;
    float nearest;
    float best_ray;
    float sea_change;
};

WarCoverage war_start() {
    return WarCoverage(0.,0.,WAR_RADIUS2,-3.,0.);
}

float war_disk_edge(float d, float along, float len, float radius2) {
    // 带符号的圆盘面积修正，按线段两端积分。
    float reach = sqrt(radius2-d*d);
    float x0 = max(-along,-reach);
    float x1 = min(len-along,reach);
    float span = x1-x0;
    float angle_y = abs(d)*span;
    float angle_x = d*d+x0*x1;
    float angle = angle_x != 0. ? atan(angle_y,angle_x) : (angle_y > 0. ? PI*.5 : 0.);
    return (d*span/radius2-(d >= 0. ? angle : -angle))/TAU;
}

void war_add_edge(inout WarCoverage fog, vec2 q, vec2 axis, float axis2, float a, float b, bool broad_sea) {
    // 不足 0.002 个地图单位的偏移，避开三岔顶点的张角奇点。
    q += vec2(.00049,.00129);
    float len = sqrt(axis2);
    vec2 tangent = axis/len;
    float along = dot(q,tangent);
    float d = tangent.x*q.y-tangent.y*q.x;
    float end = along-clamp(along,0.,len);
    float dist2 = d*d + end*end;
    bool close = dist2 < WAR_RADIUS2;
    if (!close && !broad_sea) return;
    // 端点等距时选最贴近查询方向的边，找出三岔处实际所在的扇区。
    float ray = -abs(end);
    if (close && (dist2 < fog.nearest-1e-5 || (abs(dist2-fog.nearest) <= 1e-5 && ray > fog.best_ray))) {
        fog.nearest = dist2;
        fog.best_ray = ray;
        fog.base = d >= 0. ? a : b;
    }
    if (a == b) return;
    float narrow = close ? (a-b)*war_disk_edge(d,along,len,WAR_RADIUS2) : 0.;
    fog.correction += narrow;
    if (broad_sea && dist2 < WAR_SEA_RADIUS2) {
        fog.sea_change += (a-b)*war_disk_edge(d,along,len,WAR_SEA_RADIUS2)-narrow;
    }
}

float war_finish(WarCoverage fog, vec2 uv, float sea_blend) {
    float base = fog.nearest == WAR_RADIUS2 ? war_fog_level(province_at(uv)) : fog.base;
    return clamp(base+fog.correction+fog.sea_change*sea_blend,0.,1.);
}

#ifdef SETTLEMENT_WAR_FOG
// 以模型片元在地图上的落点读地表雾；跨岸的码头和越过边界的旗布也用同一片羽化。
float settlement_war_coverage(vec2 uv, float sea_blend) {
    vec2 p = map_uv(uv)*terrain_map_size;
    ivec4 header = boundary_tile(p);
    int first = header.r+header.g*256+header.b*65536;
    WarCoverage fog = war_start();
    float fog_shore = 2.2;
    for (int i=0;i<header.a;i++) {
        bool broad_sea;
        ivec2 run = boundary_run(first+i,sea_blend>0.,broad_sea);
        if (run.x < 0) continue;
        vec4 sides = texelFetch(border_segments,entry_texel(run.x+1),0);
        bool shore = (sides.y<0.)!=(sides.w<0.);
        sides = abs(sides);
        sides.xz = fract(sides.xz);
        float encoded = texelFetch(border_segments,entry_texel(run.x+2),0).w;
        uvec2 provinces = boundary_provinces(encoded,sides);
        float a = war_fog_level(provinces.x);
        float b = war_fog_level(provinces.y);
        for (int index=run.x; index<run.y; index+=3) {
            vec2 q, axis;
            float axis2, along;
            float dist = boundary_distance(index,p,q,axis,axis2,along);
            if (dist>2.2 && (!broad_sea || dist>=9.)) continue;
            if (shore) fog_shore = min(fog_shore,dist);
            war_add_edge(fog,q,axis,axis2,a,b,broad_sea);
        }
    }
    return war_finish(fog,uv,sea_blend*smoothstep(.4,2.2,fog_shore));
}
#endif

#ifndef SOURCE_WAR_FOG
float eu4_fog_transmission(float cloud, float clock, float visible_amount, float opacity) {
    float shade = .5 + .1*sin(TAU*(cloud + fract(clock*.1)));
    return mix(1.,min(1.,visible_amount+shade),opacity);
}
#endif

float war_transmission(vec2 uv, vec2 dx, vec2 dy, float war_ink) {
    if (war_ink <= 0. || war_fog_weight <= 0.) return 1.;
    vec2 repeats = terrain_map_size / 256.;
    if (wrap_horizontal) repeats.x = max(1.,round(repeats.x));
    vec2 at = uv*repeats + vec2(.5/256. + TIME*.02);
    float cloud = clouds_ready ? textureGrad(clouds,at,dx*repeats,dy*repeats).r : .5;
    return eu4_fog_transmission(cloud,TIME,1.-war_ink,war_fog_weight);
}
