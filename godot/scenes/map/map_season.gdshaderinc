// SPDX-License-Identifier: GPL-3.0-only
uniform sampler2D terrain_color : filter_linear_mipmap, repeat_disable;
uniform sampler2D terrain_color_next : filter_linear_mipmap, repeat_disable;
uniform float season_mix = 0.;
uniform float winter_strength = 0.;
uniform float austral_winter_strength = 0.;
uniform vec3 hsv_south = vec3(0.,1.,1.);
uniform vec3 hsv_center = vec3(0.,1.,1.);
uniform vec3 hsv_north = vec3(0.,1.,1.);
uniform vec3 balance_south = vec3(1.);
uniform vec3 balance_center = vec3(1.);
uniform vec3 balance_north = vec3(1.);
uniform bool use_scene_restore = false;

float local_winter(vec4 field, float y) {
    return field.g*smoothstep(.33,1.,y < 1.-656./2048. ? winter_strength : austral_winter_strength);
}

// 地表和树根共用雪线、永久雪脊和季节霜冻；各自表面的朝向决定积雪落在哪里。
float snow_cover(vec4 field, float winter, float spine, float shelf, float grain, out float crown) {
    float cover = field.r*(.42+.53*shelf)*(.84+.16*grain);
    crown = spine*smoothstep(.12,.67,field.r)*(.48+.52*shelf);
    cover += (1.-cover)*crown*(.66+.20*grain);
    float frost = winter*smoothstep(.18,1.,winter*.65+grain*.55)*shelf*smoothstep(17.8,20.1,field.a*51.);
    return cover+(1.-cover)*frost;
}

vec3 season_color(vec2 uv) {
    vec3 a = texture(terrain_color,uv).rgb;
    return season_mix > 0. ? mix(a,texture(terrain_color_next,uv).rgb,season_mix) : a;
}

// 原版恢复场景的顺序：按纬度调 HSV，乘色彩平衡，然后展开黑白场。仅用于地图表面。
vec3 season_grade(vec3 rgb, vec3 hsv, vec3 balance) {
    if (hsv.x != 0.) {
        float hi = max(rgb.r,max(rgb.g,rgb.b)), lo = min(rgb.r,min(rgb.g,rgb.b));
        float d = max(hi-lo,1e-6);
        float h = rgb.r==hi ? (rgb.g-rgb.b)/d : (rgb.g==hi ? 2.+(rgb.b-rgb.r)/d : 4.+(rgb.r-rgb.g)/d);
        rgb = lo + (hi-lo)*clamp(abs(mod(h+hsv.x+vec3(0.,4.,2.),6.)-3.)-1.,0.,1.);
    }
    vec3 adjusted = mix(vec3(max(rgb.r,max(rgb.g,rgb.b))),rgb,hsv.y)*hsv.z*balance;
    return clamp((adjusted-0.04)/0.76,0.,1.);
}

vec3 season_finish(vec3 rgb, float y) {
    if (use_scene_restore) return rgb;
    float equator = 1.-671./2048.;
    float lat = clamp((equator-y)/(y<equator ? equator : 1.-equator),-1.,1.);
    return season_grade(rgb, mix(hsv_center,lat>0. ? hsv_north : hsv_south,abs(lat)),
        mix(balance_center,lat>0. ? balance_north : balance_south,abs(lat)));
}
