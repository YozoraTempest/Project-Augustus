// SPDX-License-Identifier: GPL-3.0-only

#include "res://scenes/map/map_highlight.gdshaderinc"
#include "res://scenes/map/war_fog.gdshaderinc"

// 编号纹理按原始字节读取；显示颜色使用颜色空间转换。
uniform sampler2D owner_ids : filter_nearest, repeat_disable;
uniform bool institutions_active = false;
uniform bool institution_map_active = false;
uniform sampler2D institution_palette : filter_nearest, repeat_disable;
uniform bool trade_active = false;
uniform sampler2D trade_palette : filter_nearest, repeat_disable;
uniform sampler2D trade_checkers : filter_linear_mipmap, repeat_enable;
uniform bool trade_checkers_ready = false;
uniform bool historical_preview = false;
uniform sampler2D historical_palette : filter_nearest, repeat_disable;
uniform sampler2D political_colors : filter_nearest, repeat_disable;
uniform bool peace_map_active = false;
uniform sampler2D peace_owner_palette : filter_nearest, repeat_disable;
uniform sampler2D peace_term_palette : filter_nearest, repeat_disable;
uniform sampler2D occupation_mask : filter_linear_mipmap, repeat_enable;
uniform bool occupation_mask_ready = false;
#include "res://scenes/map/map_season.gdshaderinc"
#include "res://scenes/map/terrain_lighting.gdshaderinc"
uniform sampler2D terrain_atlas : filter_linear_mipmap, repeat_disable;
uniform sampler2D terrain_ids : filter_nearest, repeat_disable;
uniform sampler2D water_color : filter_linear, repeat_disable;
uniform sampler2D water_detail : filter_linear, repeat_enable;
uniform sampler2D country_border : filter_linear_mipmap, repeat_enable;
uniform sampler2D province_border : filter_linear_mipmap, repeat_enable;
uniform sampler2D height_coast : filter_linear_mipmap, repeat_disable;
uniform sampler2D light_field : filter_linear_mipmap, repeat_disable;
uniform sampler2D world_normal : filter_linear_mipmap, repeat_disable;
uniform sampler2D atlas_normal : filter_linear_mipmap, repeat_disable;
uniform sampler2D water_noise : filter_linear_mipmap, repeat_enable;
uniform sampler2D water_refraction : filter_linear, repeat_disable;
uniform sampler2D ice_diffuse : filter_linear_mipmap, repeat_enable;
uniform sampler2D ice_normal : filter_linear_mipmap, repeat_enable;
uniform bool refraction_ready = false;
uniform bool ice_ready = false;
uniform float refraction_eye_distance = 100.0;
uniform float refraction_near = 2.0;
uniform sampler2D foam : filter_linear_mipmap, repeat_enable;
uniform sampler2D border_tint : filter_linear_mipmap, repeat_enable;
uniform sampler2D river_bed : filter_linear_mipmap, repeat_enable;
uniform sampler2D river_surface : filter_linear_mipmap, repeat_enable;
uniform sampler2D river_normal : filter_linear_mipmap, repeat_enable;
#ifdef SOURCE_RIVER_COLOR
uniform sampler2D river_bed_normal : filter_linear_mipmap, repeat_enable;
uniform vec3 river_light_direction;
#endif
uniform sampler2D fog_paper : filter_linear_mipmap, repeat_enable;
uniform sampler2D exploration_rim : filter_linear, repeat_enable;
uniform bool border_tint_ready = false;
uniform sampler2D rivers : filter_linear_mipmap, repeat_disable;
uniform bool surface_details_ready = false;
uniform samplerCube sea_sky : filter_linear_mipmap;
uniform bool sky_ready = false;
uniform bool waves_ready = false;
uniform bool foam_ready = false;
uniform bool rivers_ready = false;
uniform bool use_terrain = false;
uniform bool use_water = false;
uniform bool terrain_ready = false;
uniform bool water_ready = false;
uniform vec3 water_sun;
#if defined(SOURCE_SEA_REFLECTION) || defined(SOURCE_LAKE_REFLECTION) || defined(SOURCE_SEA_SURFACE) || defined(SOURCE_LAKE_SURFACE)
uniform sampler2D lake_provinces : filter_nearest, repeat_disable;
#endif
uniform bool use_borders = false;
uniform bool show_frontiers = true;
uniform uint selected_province = 0u;
uniform uint selected_country = 0u;
uniform bool country_mode = true;
const vec3 LAND_SUN = normalize(vec3(-0.49, 0.33, 0.81));

float map_layer_shadow(float weight, vec2 screen) {
#ifdef STOCK_SHADOW_RECEIVER
    if (stock_shadows_ready) return GetShadowScaled(weight, vec4(screen, 0., 1.), stock_shadow_mask);
#endif
    return 1.;
}

vec4 province_entry(uint id,uint slot) {
    uint i = id*3u+slot;
    return texelFetch(historical_palette,ivec2(int(i%256u),int(i/256u)),0);
}

uint owner_at(vec2 uv) {
    return unpack_id(historical_preview ? province_entry(province_at(uv),0u) : textureLod(owner_ids,map_uv(uv),0.));
}

uint boundary_owner(vec2 uv, uint id) {
    return unpack_id(historical_preview ? province_entry(id,0u) : textureLod(owner_ids,map_uv(uv),0.));
}

uint peace_index(sampler2D palette, uint id) {
    ivec2 at = ivec2(int(id & 255u), int(id >> 8u));
    return at.y < textureSize(palette, 0).y ? uint(round(255. * texelFetch(palette, at, 0).r)) : 0u;
}

vec4 country_pigment_at(vec2 uv) {
    return historical_preview ? province_entry(province_at(uv),1u) : textureLod(political_colors,map_uv(uv),0.);
}

vec4 institution_ink(vec2 uv, bool secondary) {
    uint id = province_at(uv);
    int height = textureSize(institution_palette, 0).y;
    int rows = institution_map_active ? height / 2 : height;
    ivec2 at = ivec2(int(id & 255u), int(id >> 8u));
    if (at.y >= rows) return secondary ? vec4(0.) : country_pigment_at(uv);
    at.y += secondary ? rows : 0;
    return texelFetch(institution_palette, at, 0);
}

vec4 political_at(vec2 uv) {
    if (institutions_active) return institution_ink(uv, false);
    vec4 ink = country_pigment_at(uv);
    if (trade_active && ink.a >= .82) {
        uint id = province_at(uv);
        ivec2 at = ivec2(int(id & 255u), int(id >> 8u));
        if (at.y < textureSize(trade_palette, 0).y) {
            vec4 trade = texelFetch(trade_palette, at, 0);
            // 253 为无节点的荒地遮罩；254 和 255 带有实际节点颜色。
            if (trade.a > 253.5 / 255.) return trade;
        }
    }
    if (!peace_map_active || ink.a < .82) return ink;
    uint term = peace_index(peace_term_palette, province_at(uv));
    if (term == 1u) return vec4(.78, .22, .20, ink.a);
    if (term == 2u) return vec4(.33, .08, .08, ink.a);
    if (term == 3u) return vec4(.23, .68, .22, ink.a);
    uint side = peace_index(peace_owner_palette, owner_at(uv));
    // 原版和谈为谈判同侧的省份写入深绿，再与地表明度混合。
    if (side == 1u) return vec4(0., .5, 0., ink.a);
    if (side == 2u) return vec4(.56, .25, .21, ink.a);
    return vec4(.45, .45, .45, ink.a);
}

uint region_id(vec2 uv) {
    return country_mode ? owner_at(uv) : province_at(uv);
}

float overlay_channel(float base, float over) {
    if (over < 0.5) {
        return 2.0 * over * base;
    }
    return 1.0 - 2.0 * (1.0 - over) * (1.0 - base);
}

float surface_elevation(vec2 uv) {
    return max(textureLod(height_coast,map_uv(uv),0.).a*255.-93.7,0.);
}

float atlas_page(vec2 uv) {
    float id = round(texture(terrain_ids, map_uv(uv)).r * 255.0);
    if (id == 16.0) { return 6.0; }
    if (id == 19.0) { return 3.0; }
    if (id == 35.0) { return 4.0; }
    return min(id, 15.0);
}

// 每个图集块按当前 mip 向内留半个纹素，倾斜近看也不会取到邻块。
vec2 terrain_atlas_uv(float id, vec2 repeat_uv, float lod) {
    vec2 cell = vec2(mod(id, 4.0), floor(id * 0.25));
    float inset = .5 * exp2(lod) / 512.;
    return (cell + mix(vec2(inset), vec2(1.-inset), repeat_uv)) * .25;
}

vec3 detailed_land(vec2 uv, vec2 map_dx, vec2 map_dy, bool painted, out vec4 lighting) {
    vec2 texel = 1.0 / terrain_map_size;
    vec2 pixel = uv * terrain_map_size;
    vec2 cell = pixel - 0.5;
    vec2 at = (floor(cell) + 0.5) * texel;
    vec2 f = fract(cell);
    vec4 ids = vec4(atlas_page(at), atlas_page(at + vec2(texel.x, 0.0)),
        atlas_page(at + vec2(0.0, texel.y)), atlas_page(at + texel));
    float tile_frequency = terrain_tile_frequency(terrain_map_size.y);
    vec2 repeat_uv = fract(pixel * tile_frequency);
    float footprint = max(length(map_dx * terrain_map_size), length(map_dy * terrain_map_size));
    float lod = clamp(floor(log2(max(footprint * tile_frequency * 512., .001)) - .5), 0., 6.);
    vec2 a = terrain_atlas_uv(ids.x, repeat_uv, lod);
    vec4 first = textureLod(terrain_atlas, a, lod);
    vec3 base = first.rgb;
    vec3 detail = vec3(0.0);
    if (!painted) detail = textureLod(atlas_normal, a, lod).rgb;
    if (!all(equal(ids, ids.xxxx))) {
        vec2 b = terrain_atlas_uv(ids.y, repeat_uv, lod);
        vec2 c = terrain_atlas_uv(ids.z, repeat_uv, lod);
        vec2 d = terrain_atlas_uv(ids.w, repeat_uv, lod);
        vec4 second = textureLod(terrain_atlas, b, lod);
        vec4 third = textureLod(terrain_atlas, c, lod);
        vec4 fourth = textureLod(terrain_atlas, d, lod);
        vec4 w = terrain_atlas_weights(vec4(first.a, second.a, third.a, fourth.a), f);
        base = first.rgb*w.x + second.rgb*w.y + third.rgb*w.z + fourth.rgb*w.w;
        if (!painted) {
            detail = detail*w.x + textureLod(atlas_normal, b, lod).rgb*w.y
                + textureLod(atlas_normal, c, lod).rgb*w.z + textureLod(atlas_normal, d, lod).rgb*w.w;
        }
    }
    detail -= 0.5;
    vec3 land = terrain_tint(base, uv, painted);
    vec4 relief = texture(world_normal,uv);
    vec3 broad_normal = normalize(relief.rgb - .5);
    vec3 normal = broad_normal;
    vec4 relief_light = texture(light_field,uv);
    if (!painted) {
        vec3 east = normalize(vec3(broad_normal.z,0.,-broad_normal.x));
        normal = normalize(east*detail.x + cross(broad_normal,east)*detail.y + broad_normal*detail.z);
        float winter = local_winter(relief_light,uv.y);
        float local_frost = winter;
#ifdef SOURCE_TERRAIN_LIGHTING
        // 常年雪脊来自地形图；随季节变化的雪层使用原版 ApplySnow。
        if (clouds_ready) local_frost = 0.0;
#endif
        if (relief_light.r+local_frost > .002) {
            float grain = clouds_ready ? texture(clouds,(pixel+.5)/100.).r : .5;
            float crystal = clouds_ready ? texture(clouds,(pixel+.5)/10.).r : .5;
            // 雪区只决定潜在积雪量。薄处仍是岩石的颜色和法线，厚处才逐渐转为雪冠。
            float shelf = smoothstep(.53,.96,normal.z);
            float spine = textureLod(height_coast,uv,1.35).b;
            float crown;
            float cover = snow_cover(relief_light,local_frost,spine,shelf,grain,crown);
            float rock = dot(base,vec3(.2126,.7152,.0722));
            vec3 ice = mix(vec3(.76,.75,.74),vec3(.87,.87,.86),crown)*(.85+.10*crystal+.12*rock);
            land = mix(land,ice,cover*.97);
            normal = normalize(normal+vec3(0.,0.,cover*.20));
        }
#ifdef SOURCE_TERRAIN_LIGHTING
        if (clouds_ready && relief_light.g > 0.0) {
            float phase = local_winter(vec4(0., 1., 0., 0.), uv.y);
            vec3 position = vec3(pixel.x, texture(height_coast, uv).r * 51.0, terrain_map_size.y - pixel.y);
            vec3 stock_normal = normal.xzy;
            land = eu4_terrain_snow(land, position, stock_normal, vec4(0., relief_light.g, 0., 0.), phase, clouds);
            normal = stock_normal.xzy;
        }
#endif
    }
    #ifdef SOURCE_TERRAIN_LIGHTING
    // 原版地形先按法线照明，再统一接收屏幕投影；不重复压暗背光坡。
    lighting = vec4(normal, 1.);
    #else
    lighting = vec4(normal, 1. - .48 * relief_light.b);
    #endif
    return land;
}

bool map_lake_at(vec2 uv) {
    #if defined(SOURCE_SEA_REFLECTION) || defined(SOURCE_LAKE_REFLECTION) || defined(SOURCE_SEA_SURFACE) || defined(SOURCE_LAKE_SURFACE)
    uint id = province_at(uv);
    return texelFetch(lake_provinces, ivec2(int(id%256u), int(id/256u)), 0).r > 0.5;
    #else
    return false;
    #endif
}

vec3 detailed_water(vec2 uv, vec3 view, vec2 dx, vec2 dy, vec2 screen, float shore, vec2 floor_level, bool lake, float shadow) {
    vec2 pixel = uv * terrain_map_size;
    float tick = TIME*.02;
    vec3 n = vec3(0.,0.,1.);
    #if !defined(SOURCE_SEA_SURFACE) || !defined(SOURCE_LAKE_SURFACE)
    bool fallback_waves = waves_ready;
    #ifdef SOURCE_SEA_SURFACE
    fallback_waves = fallback_waves && lake;
    #endif
    #ifdef SOURCE_LAKE_SURFACE
    fallback_waves = fallback_waves && !lake;
    #endif
    if (fallback_waves) {
        vec3 a = textureGrad(water_noise, uv*300.+tick*vec2(.9,2.1), dx*300., dy*300.).rgb;
        vec3 b = textureGrad(water_noise, uv*390.-tick*vec2(1.8,.45), dx*390., dy*390.).rgb;
        n = normalize(a+b-vec3(1.,1.,-.5));
    }
    #endif
    float h = 18.74-max(0.,floor_level.y-floor_level.x)*51.;
    float shelf = smoothstep(17.0, 18.5, h);
    float depth = clamp(h / 18.74, 0.0, 1.0);
    vec3 tint = texture(water_color, uv).rgb;
    float ice = 0.0;
    #if defined(SOURCE_SEA_SURFACE) || defined(SOURCE_LAKE_SURFACE)
    vec3 original_n = vec3(n.x, n.z, -n.y);
    vec2 north_pixel = vec2(pixel.x, terrain_map_size.y - pixel.y);
    vec2 ice_uv = (pixel + .5) * .10;
    float winter = ice_ready ? local_winter(texture(light_field, uv), uv.y) : 0.0;
    vec2 offset = vec2(0.0);
    // 原版纹理使用透视投影的 z/w；正交主相机用等视角的距离换算到同一深度语义。
    float projected_depth = 1.0 - refraction_near / max(refraction_eye_distance * view.z, refraction_near);
    #ifdef SOURCE_SEA_SURFACE
    if (!lake) {
        if (waves_ready) original_n = eu4_sea_waves(water_noise, uv, TIME);
        if (ice_ready && winter > 0.2) tint = eu4_sea_ice(clouds, ice_normal, ice_diffuse, north_pixel, ice_uv,
            terrain_map_size.y, winter, original_n, tint, ice);
        offset = eu4_sea_refraction(original_n, projected_depth);
    }
    #endif
    #ifdef SOURCE_LAKE_SURFACE
    if (lake) {
        if (waves_ready) original_n = eu4_lake_waves(water_noise, uv, TIME);
        if (ice_ready && winter > 0.2) tint = eu4_lake_ice(clouds, ice_normal, ice_diffuse, north_pixel, ice_uv,
            terrain_map_size.y, winter, original_n, tint, ice);
        offset = eu4_lake_refraction(original_n, projected_depth);
    }
    #endif
    n = vec3(original_n.x, -original_n.z, original_n.y);
    #else
    vec2 offset = vec2(0.0);
    #endif
    vec3 sun = LAND_SUN;
    vec3 below;
    if (refraction_ready) {
        // 屏幕折射加上波纹偏移后，仍在岸线的水侧取样。
        if (shore < 2.2) {
            vec2 pixels = offset * vec2(textureSize(water_refraction, 0));
            float travel = length((dx * pixels.x + dy * pixels.y) * terrain_map_size);
            offset *= min(1.0, max(shore, 0.0) / max(travel, .001));
        }
        vec4 refracted = texture(water_refraction, screen - offset);
        if (refracted.a < 1.0) {
            vec4 straight = texture(water_refraction, screen);
            refracted.rgb += mix(tint, straight.rgb, straight.a) * (1.0 - refracted.a);
        }
        below = refracted.rgb;
    } else {
        vec3 bed = texture(water_detail, pixel / 32.0 - n.xy * .13).rgb;
        float light = 0.5 + 0.5 * sun.z * depth * depth * depth;
        below = mix(tint, bed, shelf) * (1.5 * light * light);
        #ifdef SOURCE_UNDERWATER_COLOR
        vec3 bed_normal = normalize(texture(world_normal, uv).rbg - .5);
        vec3 light_ray = -vec3(water_sun.x, water_sun.z, -water_sun.y);
        below = eu4_underwater_color(bed, tint, bed_normal, light_ray, floor_level.x * 51.);
        #endif
    }
    vec3 sea = mix(below, tint, 0.30);
    sea = mix(sea, vec3(dot(sea,vec3(0.30,0.58,0.12))), 0.25 * smoothstep(0.44,0.94,depth));
    // 与原版 vEyeDir 一样，入射视线从相机指向水面，供反射与菲涅耳共同使用。
    vec3 eye_ray = -view;
    vec3 ray = reflect(eye_ray,n);
    // 反射立方图按原版的东、上、北排列，地图视线的第二轴朝南。
    vec3 sky = sky_ready ? texture(sea_sky,vec3(ray.x,ray.z,-ray.y)).rgb : vec3(.48,.57,.66);
    float fresnel = (.25+.75*pow(1.-.5*max(dot(view,n),0.),10.))*(1.-ice);
    float nh = max(dot(n,normalize(sun+view)),0.);
    float sparkle = min(1.,3.*pow(nh,terrain_map_size.x*.9));
    vec3 color = clamp(mix(sea,sky,fresnel) + sparkle, 0., 1.) * shadow;
    #if defined(SOURCE_SEA_REFLECTION) || defined(SOURCE_LAKE_REFLECTION)
    vec3 halfway = normalize(water_sun + view);
    #ifdef SOURCE_SEA_REFLECTION
    if (!lake) {
        #ifdef EU4_SEA_REFLECTION_SHADOW
        shadow = map_layer_shadow(EU4_SEA_REFLECTION_WEIGHT, screen);
        #endif
        color = eu4_sea_reflection(below,tint,sky,eye_ray,n,halfway,terrain_map_size.x,ice,shadow);
    }
    #endif
    #ifdef SOURCE_LAKE_REFLECTION
    if (lake) {
        #ifdef EU4_LAKE_REFLECTION_SHADOW
        shadow = map_layer_shadow(EU4_LAKE_REFLECTION_WEIGHT, screen);
        #endif
        color = eu4_lake_reflection(below,tint,sky,eye_ray,n,halfway,terrain_map_size.x,ice,shadow);
    }
    #endif
    #endif
    float open_water = smoothstep(0.0, 1.0, shore);
    bool show_bank = open_water < 1.0;
    #ifdef SOURCE_SEA_OPACITY
    // 原版海水以高度图控制整层透明度，岸边仍能看见波纹和高光。
    show_bank = show_bank && lake;
    #endif
    if (show_bank) {
        // 岸脚先露出水底，再过渡到有倒影的完整水面。
        vec3 bank = texture(water_detail, pixel / 32.0).rgb;
        #ifdef SOURCE_UNDERWATER_COLOR
        vec3 bed_normal = normalize(texture(world_normal, uv).rbg - .5);
        vec3 light_ray = -vec3(water_sun.x, water_sun.z, -water_sun.y);
        bank = eu4_underwater_color(bank, tint, bed_normal, light_ray, floor_level.x * 51.);
        #else
        bank = mix(tint, bank, shelf);
        #endif
        color = mix(bank * shadow, color, open_water);
    }
    if (foam_ready && shore > 0.0 && shore < 1.0) {
        vec2 at = pixel / 64. + tick * vec2(.03, -.017);
        vec4 crest = texture(foam, at);
        float coverage = crest.a * smoothstep(18.12, 18.74, h) * open_water * (1.0 - open_water) * .10 * (1.0 - ice);
        #ifdef SOURCE_WATER_FOAM
        vec4 foam_effect = eu4_water_foam(foam, at);
        color = mix(color, foam_effect.rgb, foam_effect.a * coverage);
        #else
        color = mix(color, crest.rgb, coverage);
        #endif
    }
    return clamp(color, 0., 1.);
}

#ifdef SOURCE_RIVER_COLOR
vec3 river_world_normal(vec3 local_normal, vec3 height_normal, vec2 tangent) {
    // 原版切线基使用 X 向东、Y 向上、Z 向北；返回值与地图光线同轴。
    vec2 lateral = local_normal.x * tangent + local_normal.y * vec2(tangent.y, -tangent.x);
    vec3 z_axis = vec3(lateral.x, local_normal.z, -lateral.y);
    vec3 x_axis = normalize(cross(z_axis, vec3(0., 0., 1.)));
    vec3 y_axis = normalize(cross(x_axis, z_axis));
    vec3 normal = x_axis * height_normal.x + z_axis * height_normal.y + y_axis * height_normal.z;
    return vec3(normal.x, -normal.z, normal.y);
}

vec2 river_tangent(vec2 uv, vec2 phase) {
    // 用周期的正弦和余弦求方向，绕过 atan 的接缝。
    vec2 texel = 1.0 / terrain_map_size;
    vec2 dx = vec2(texel.x, 0.), dy = vec2(0., texel.y);
    vec2 px = textureLod(rivers, uv + dx, 0.).rg - textureLod(rivers, uv - dx, 0.).rg;
    vec2 py = textureLod(rivers, uv + dy, 0.).rg - textureLod(rivers, uv - dy, 0.).rg;
    vec2 slope = vec2(dot(px, vec2(-phase.y, phase.x)), dot(py, vec2(-phase.y, phase.x)));
    return dot(slope, slope) > 0.00001 ? normalize(slope) : vec2(1., 0.);
}
#endif

float river_wet_texel(ivec2 at, ivec2 last) {
    vec2 phase = texelFetch(rivers, clamp(at, ivec2(0), last), 0).rg * 2. - 1.;
    return step(.48 * .48, dot(phase, phase));
}

float river_bank_limit(vec2 uv) {
    ivec2 size = textureSize(rivers, 0);
    vec2 sample_at = uv * vec2(size) - .5;
    ivec2 base = ivec2(floor(sample_at));
    ivec2 last = size - ivec2(1);
    vec2 weight = fract(sample_at);
    float north = mix(river_wet_texel(base, last), river_wet_texel(base + ivec2(1, 0), last), weight.x);
    float south = mix(river_wet_texel(base + ivec2(0, 1), last), river_wet_texel(base + ivec2(1), last), weight.x);
    return 2. * mix(north, south, weight.y);
}

vec3 map_land_details(vec3 color, vec2 uv, vec2 step_uv, float land, vec3 view, vec2 screen) {
    float zoom = 1.8 / max(length(step_uv * terrain_map_size), 0.001);
    if (rivers_ready && land > .05) {
        vec4 field = textureLod(rivers, uv, 0.);
        float radius = field.a * (255./80.);
        if (radius > .18) {
            float across = .5 + (field.b*255.-127.5)/(50.*radius);
            float bank = smoothstep(-.11,.08,across)*(1.-smoothstep(.92,1.11,across));
            vec2 phase = field.rg * 2. - 1.;
            // 无法从相位长度确认水面时，先取各纹素的覆盖再插值，保留汇流处。
            if (bank > max(0., (length(phase) - .48) * 3.8)) bank = min(bank, river_bank_limit(uv));
            if (bank <= 0.) return color;
            float v = clamp(across,.007,.993);
            float along = atan(phase.y, phase.x) / TAU;
            vec2 at = vec2(along,v);
            float time = TIME*.025;
            #ifdef SOURCE_RIVER_COLOR
            vec2 tangent = river_tangent(uv, phase);
            // 里程相位每 20 个地图像素一圈；跨河纹理占整个河宽。
            vec2 texels = vec2(textureSize(river_bed, 0)) * vec2(.05, .5 / radius);
            float lod = max(log2(max(texels.x, texels.y) * .9 / zoom), 0.);
            vec4 skin = textureLod(river_surface, vec2(along-time,v), lod);
            vec3 height_normal = normalize(texture(world_normal, uv).rbg - .5);
            vec3 wave1 = normalize(textureLod(river_normal, at - vec2(time, time*.2), lod).rgb - .5);
            vec3 wave2 = normalize(textureLod(river_normal, at - vec2(time*.9, -time*.1), lod).rgb - .5);
            vec3 surface_normal = river_world_normal(normalize(wave1 + wave2), height_normal, tangent);
            vec3 bed_vector = normalize(textureLod(river_bed_normal, at, lod).rgb - .5);
            vec3 bed_normal = river_world_normal(bed_vector, height_normal, tangent);
            vec2 ray = refract(-view, surface_normal, .66).xy;
            vec2 shift = vec2(ray.x * tangent.x - ray.y * tangent.y, -ray.x * tangent.y - ray.y * tangent.x) * .05;
            vec3 bed = textureLod(river_bed, vec2(along + shift.x, clamp(v + shift.y, .007, .993)), lod).rgb;
            vec3 tint = season_color(uv);
            vec3 overlay = vec3(overlay_channel(bed.r, tint.r), overlay_channel(bed.g, tint.g), overlay_channel(bed.b, tint.b));
            vec3 halfway = normalize(view - river_light_direction);
            vec4 snow_field = texture(light_field, uv);
            vec3 position = vec3(uv.x * terrain_map_size.x - .5, snow_field.a * 51., (1. - uv.y) * terrain_map_size.y - .5);
            float snow = max(snow_field.r, local_winter(snow_field, uv.y));
            float shadow = map_layer_shadow(EU4_RIVER_SHADOW_WEIGHT, screen);
            vec4 river = eu4_river_color(bed, skin, overlay, bed_normal, surface_normal, river_light_direction, halfway, v, bank, position, snow, clouds, shadow);
            vec3 water = season_finish(river.rgb, uv.y);
            float opacity = river.a;
            #else
            vec4 skin = textureLod(river_surface,vec2(along-time,v),0.);
            vec3 wave = textureLod(river_normal,at-vec2(time,time*.2),0.).rgb +
                        textureLod(river_normal,at-vec2(time*.9,-time*.1),0.).rgb - 1.;
            vec4 bed = textureLod(river_bed,vec2(along-wave.x*.04,clamp(v-wave.y*.05,.007,.993)),0.);
            float glint = pow(max(dot(normalize(vec3(wave.xy,1.)),normalize(LAND_SUN+vec3(0.,0.,1.))),0.),70.);
            vec3 water = mix(bed.rgb,skin.rgb,skin.a*.8) + vec3(.20,.21,.21)*glint;
            float opacity = 1.;
            #endif
            float coverage = textureLod(river_bed,at,0.).a * bank * land * smoothstep(.45,1.5,zoom) * opacity;
            color = mix(color,water,coverage);
        }
    }
    return color;
}

// gfx/FX/pdxmap.shader：图集 4×4，序号来自 terrain.bmp，颜色来自季节色图。
vec3 terrain_surface(vec2 uv, float overlay_amount, bool water) {
    uv = map_uv(uv);
    float id = texture(terrain_ids, uv).r * 255.0;
    float index_v = floor((id + 0.5) / 4.0);
    float index_u = floor(id - index_v * 4.0 + 0.5);
    index_u = clamp(index_u, 0.0, 3.0);
    index_v = clamp(index_v, 0.0, 3.0);
    vec2 repeated = uv * 128.0;
    repeated.x *= terrain_map_size.x / max(terrain_map_size.y, 1.0);
    repeated = fract(repeated);
    repeated *= 511.0 / 512.0;
    vec2 atlas_uv = (vec2(index_u, index_v) + repeated) / 4.0 + vec2(0.5 / 2048.0);
    vec3 detail = texture(terrain_atlas, atlas_uv).rgb;
    vec3 tint = season_color(uv);
    vec3 land = mix(detail, vec3(overlay_channel(detail.r, tint.r), overlay_channel(detail.g, tint.g), overlay_channel(detail.b, tint.b)), overlay_amount);
    // terrain.txt：ocean 是 15，inland_ocean 是 17。水下着色把贴图按地图尺寸 / 32 重复。
    if (water && (abs(id - 15.0) < 0.5 || abs(id - 17.0) < 0.5)) {
        vec3 bed = texture(water_detail, uv * terrain_map_size / 32.0).rgb;
        vec3 sea = texture(water_color, uv).rgb;
        return mix(bed, sea, 0.65);
    }
    return land;
}

vec3 terrain_rgb(vec2 uv) {
    return terrain_surface(uv, 0.75, use_water);
}

// pdxmap.shader applies the secondary pigment through the occupation texture after lighting.
vec3 secondary_pigment(vec3 base, vec4 ink, vec2 uv, vec2 dx, vec2 dy) {
    vec2 orientation = terrain_map_size * vec2(1.,-1.);
    vec2 position = (uv - vec2(0.,1.)) * orientation - .5;
#ifdef SOURCE_OCCUPATION
    vec2 at = eu4_occupation_uv(position);
    vec4 mask = textureGrad(occupation_mask, at,
        eu4_occupation_uv(position + dx * orientation) - at,
        eu4_occupation_uv(position + dy * orientation) - at);
    return eu4_occupation_color(base, ink, mask);
#else
    float stripe = textureGrad(occupation_mask, position / 8., dx * orientation / 8., dy * orientation / 8.).a;
    return mix(base, ink.rgb, ink.a * stripe);
#endif
}

// 国家色随地表亮度变化，边缘与矢量边界共用同一侧的国家颜料。
// 颜色 alpha 低于 0.82 时不进这道混合，改用海面的水色图和海底贴图。
vec3 political_rgb(vec2 uv, vec2 pigment_uv, vec3 detailed, vec4 lighting, vec2 dx, vec2 dy) {
    uv = map_uv(uv);
    vec4 country_sample = political_at(pigment_uv);
    vec3 color = country_sample.rgb;
    if (country_sample.a < 0.82) {
        if (water_ready) {
            vec3 bed = texture(water_detail, uv * terrain_map_size / 32.0).rgb;
            vec3 sea = texture(water_color, uv).rgb;
            color = mix(bed, sea, 0.65);
        }
    } else if (terrain_ready) {
        bool painted = peace_map_active || trade_active || owner_at(pigment_uv) != 0u;
        vec3 paper = surface_details_ready ? detailed : terrain_surface(uv, painted ? .50 : .75, false);
        vec3 ink = country_sample.rgb;
        if (!painted) {
            color = paper;
        } else {
            // EU4 的政治着色先混合地表明度与国色，再照亮地形；亮面不会二次放大国色。
            color = terrain_ink(paper, ink);
        }
    }
    color = light_terrain(color, lighting);
    if (institution_map_active) {
        vec4 stripe = institution_ink(pigment_uv, true);
        if (stripe.a > 0.) {
            if (occupation_mask_ready) {
                color = secondary_pigment(color, stripe, uv, dx, dy);
            } else {
                // The asset-free map still distinguishes spreading provinces.
                float phase = dot(uv * terrain_map_size, vec2(.125));
                float edge = clamp(fwidth(phase), .01, .25);
                float band = 1. - smoothstep(.24-edge, .24+edge, abs(fract(phase)-.5));
                color = mix(color, stripe.rgb, band);
            }
        }
    } else if (!institutions_active && !trade_active && occupation_mask_ready && historical_preview && country_sample.a == 1.0) {
        vec4 occupation = province_entry(province_at(pigment_uv),2u);
        if (occupation.a > 0.0) color = secondary_pigment(color, occupation, uv, dx, dy);
    }
    return color;
}

#include "res://scenes/map/map_boundaries.gdshaderinc"

vec3 paper_color(vec2 uv, vec2 dx, vec2 dy) {
    vec2 paper_size = vec2(textureSize(fog_paper, 0));
    vec2 tiles = terrain_map_size / paper_size;
    if (wrap_horizontal) tiles.x = max(1.0,round(tiles.x));
    // 原版羊皮绕过地形光照和距离雾，仍进入 RestoreScene 的季节调色和色阶。
    vec3 paper = textureGrad(fog_paper, uv*tiles + .5/paper_size, dx*tiles, dy*tiles).rgb;
    return season_finish(paper, uv.y);
}

vec3 known_map_color(vec2 uv, vec2 dx, vec2 dy, vec3 view, vec2 screen) {
    vec2 p = map_uv(uv);
    vec2 step_uv = (abs(dx) + abs(dy)) * 2.0;
    vec2 pigment_uv = uv;
    vec3 peace_bank = vec3(uv,8.);
    vec4 borders = vec4(8.);
    vec2 band_uv = uv, other_bank = uv;
    vec4 shore_banks = uv.xyxy;
    vec4 band_stroke = vec4(0.);
    float shore = 8.;
    float diplomacy_edge = 8.;
    bool war_active = player_fog && war_fog_weight > 0.;
    float war_ink = 0.;
    float footprint = max(length(dx*terrain_map_size),length(dy*terrain_map_size));
    float coast = 0.;
    float terrain_shadow = 1.;
#ifdef STOCK_SHADOW_RECEIVER
    terrain_shadow = map_layer_shadow(SHADOW_WEIGHT_MAP, screen);
#endif
    vec3 color;
    if (surface_details_ready) {
        vec2 at = map_uv(uv);
        vec4 field = textureLod(height_coast,at,log2(max(1.,footprint)));
        coast = field.g;
        bool surface_edges = show_frontiers || (coast>.001 && coast<.999);
        if (surface_edges || war_active) {
            float sea_blend = war_active ? smoothstep(.16,.94,coast) : 0.;
            borders=boundary_distances(uv,surface_edges,war_active,sea_blend,pigment_uv,peace_bank,band_uv,other_bank,band_stroke,shore_banks,shore,diplomacy_edge,war_ink);
        }
        bool lake = (coast > .005 || abs(shore) < 2.2) && map_lake_at(shore_banks.zw);
        if (abs(shore)<2.2) {
            float half_pixel = max(.025,.5*footprint);
            float coverage = smoothstep(-max(.42,half_pixel),half_pixel,shore);
            #ifdef SOURCE_SEA_OPACITY
            // 近岸取原始海床高度；远景及索引边缘平滑交回带 mip 的海陆覆盖。
            if (!lake) coverage = mix(eu4_sea_opacity(field.r),coverage,smoothstep(1.,2.2,abs(shore)));
            #endif
            coast = mix(coast,coverage,1.-smoothstep(.8,2.,footprint));
            if (political_at(pigment_uv).a<.5) pigment_uv=shore_banks.xy;
        }
        // 水面完全覆盖时，跳过随后会被覆盖的陆地光照、国色和河流。
        color = vec3(0.);
        if (coast < 1. || !water_ready) {
            bool painted = !use_terrain && (trade_active || owner_at(pigment_uv)!=0u);
            vec3 land = vec3(0.0);
            vec4 lighting = vec4(0.);
            if (coast < 0.995) {
                land = detailed_land(at, dx, dy, painted, lighting);
            }
            color = use_terrain ? light_terrain(land, lighting) : political_rgb(uv, pigment_uv, land, lighting, dx, dy);
            if (peace_map_active) {
                // 仅在矢量陆界穿过当前屏幕像素时读取另一岸，不滤波省份编号。
                float half_pixel = clamp(.5*footprint,.001,2.2);
                if (!use_terrain && peace_bank.z < half_pixel) {
                    float coverage = .5*(1.-peace_bank.z/half_pixel);
                    color = mix(color,political_rgb(uv,peace_bank.xy,land,lighting,dx,dy),coverage);
                }
            } else if (!use_terrain && footprint>.58 && borders.y<min(2.2,footprint*.7)) {
                float blend = (1.-smoothstep(0.,footprint*.7,borders.y))*.5*smoothstep(.58,1.65,footprint);
                color = mix(political_rgb(uv,band_uv,land,lighting,dx,dy),
                    political_rgb(uv,other_bank,land,lighting,dx,dy),blend);
            }
            color = season_finish(clamp(color,0.,1.),at.y);
            color = map_land_details(color * terrain_shadow, at, step_uv, 1.0 - coast, view, screen);
        }
        if (coast > 0.005 && water_ready) {
            color = mix(color, detailed_water(at, view, dx, dy, screen, shore, field.ra, lake, terrain_shadow), coast);
        }
    } else {
        color = use_terrain ? terrain_rgb(uv) : political_rgb(uv, pigment_uv, vec3(0.0), vec4(0.0), dx, dy);
        color *= terrain_shadow;
        if (war_active) war_ink=war_fallback_coverage(p);
    }
    if (trade_active && trade_checkers_ready) {
        uint id = province_at(uv);
        ivec2 at = ivec2(int(id & 255u), int(id >> 8u));
        float flag = at.y < textureSize(trade_palette, 0).y ? texelFetch(trade_palette, at, 0).a : 0.;
        if (flag > .99 && flag < .999) {
            // EU4 binds checkers.dds to OccupationMask in trade mode (eu4.exe 0x12E6AF2).
            vec2 orientation = terrain_map_size * vec2(1.,-1.);
            vec2 position = (p - vec2(0.,1.)) * orientation - .5;
#ifdef SOURCE_OCCUPATION
            vec2 mask_uv = eu4_occupation_uv(position);
            float shade = textureGrad(trade_checkers, mask_uv,
                eu4_occupation_uv(position + dx * orientation) - mask_uv,
                eu4_occupation_uv(position + dy * orientation) - mask_uv).a;
#else
            float shade = textureGrad(trade_checkers, position / 8., dx * orientation / 8., dy * orientation / 8.).a;
#endif
            color = mix(color, vec3(dot(color,vec3(.299,.587,.114))), .55);
            color *= 1. - shade;
        }
    }
    if (clouds_ready && footprint > .58) {
        // 云随世界坐标飘移，远景看见云幕和投影，近景自然透出地表。
        vec2 q = p * vec2(3.,1.) + TIME * vec2(.0005,.00013);
        // 远景只留下大尺度云影；过滤雾图中的高频黑白颗粒，避免盖住国色和海浪。
        float haze = textureLod(clouds, q, 4.7).r;
        float shade = textureLod(clouds, q+vec2(.035,.026), 4.7).r;
        float distant = smoothstep(.58,2.,footprint);
        color *= 1. - .10 * distant * smoothstep(.35,.68,shade);
        color = mix(color,vec3(.51,.53,.58) * terrain_shadow, .17*distant*smoothstep(.39,.69,haze));
    }
    if (show_frontiers && surface_details_ready && min(diplomacy_edge,min(borders.x,min(borders.y,borders.z))) < 2.2) {
        color = paint_boundaries(color, band_uv, other_bank, band_stroke, dx, dy, footprint, coast, shore, borders,diplomacy_edge,p.y,screen);
    }
    if (war_active) color *= war_transmission(p, dx, dy, war_ink);
    return color;
}

vec3 map_color(vec2 uv, vec2 dx, vec2 dy, vec3 view, vec2 screen, out float terrain_share) {
    terrain_share = 1.0;
    vec2 p = map_uv(uv);
    if (player_fog) {
        vec2 half_texel = .5 / vec2(textureSize(exploration_rim, 0));
        vec2 at = vec2(wrap_horizontal ? p.x : clamp(p.x, half_texel.x, 1.0 - half_texel.x),
            clamp(p.y, half_texel.y, 1.0 - half_texel.y));
        float distance = (textureLod(exploration_rim, at, 0.).r * 255.0 - 128.0) / 12.0;
        // 原版按遮罩直混；距离图在已探索一侧提供固定的羽化，不读取未知地表。
        float reveal = clamp((distance - .64) / (8.0 - .64), 0.0, 1.0);
        terrain_share = reveal > 0.0 && province_sight(province_at(uv)) != 0u ? reveal : 0.0;
        if (terrain_share <= 0.) return paper_color(p, dx, dy);
    }
    vec3 color = known_map_color(uv, dx, dy, view, screen);
    if (terrain_share >= 1.) return color;
    return mix(paper_color(p, dx, dy), color, terrain_share);
}


// 空间材质输出线性光；原版图集的叠色、雪色和海水常量使用 sRGB。
vec3 map_linear(vec3 c) {
    return srgb_to_map_light(c);
}
