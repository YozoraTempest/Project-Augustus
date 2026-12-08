// SPDX-License-Identifier: GPL-3.0-only

#include "res://scenes/map/map_highlight.gdshaderinc"

// 编号纹理按原始字节读取；显示颜色使用颜色空间转换。
uniform sampler2D province_ids : filter_nearest, repeat_disable;
uniform sampler2D owner_ids : filter_nearest, repeat_disable;
uniform bool historical_preview = false;
uniform sampler2D historical_palette : filter_nearest, repeat_disable;
uniform sampler2D political_colors : filter_nearest, repeat_disable;
#include "res://scenes/map/map_season.gdshaderinc"
uniform sampler2D terrain_atlas : filter_linear_mipmap, repeat_disable;
uniform sampler2D terrain_ids : filter_nearest, repeat_disable;
uniform sampler2D water_color : filter_linear, repeat_disable;
uniform sampler2D water_detail : filter_linear, repeat_enable;
uniform sampler2D country_border : filter_linear, repeat_enable;
uniform sampler2D province_border : filter_linear, repeat_enable;
uniform sampler2D height_coast : filter_linear_mipmap, repeat_disable;
uniform sampler2D light_field : filter_linear_mipmap, repeat_disable;
uniform sampler2D world_normal : filter_linear_mipmap, repeat_disable;
uniform sampler2D atlas_normal : filter_linear_mipmap, repeat_disable;
uniform sampler2D water_noise : filter_linear_mipmap, repeat_enable;
uniform sampler2D foam : filter_linear_mipmap, repeat_enable;
uniform sampler2D border_tint : filter_linear_mipmap, repeat_enable;
uniform sampler2D river_bed : filter_linear_mipmap, repeat_enable;
uniform sampler2D river_surface : filter_linear_mipmap, repeat_enable;
uniform sampler2D river_normal : filter_linear_mipmap, repeat_enable;
uniform sampler2D clouds : filter_linear_mipmap, repeat_enable;
uniform bool clouds_ready = false;
uniform bool border_tint_ready = false;
uniform sampler2D rivers : filter_linear_mipmap, repeat_disable;
uniform float winter_strength = 0.;
uniform float austral_winter_strength = 0.;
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
uniform bool use_borders = false;
uniform bool show_frontiers = true;
uniform vec2 terrain_map_size = vec2(5632.0, 2048.0);
uniform uint selected_province = 0u;
uniform uint selected_country = 0u;
uniform bool country_mode = true;
uniform bool wrap_horizontal = false;
const vec3 LAND_SUN = normalize(vec3(-0.49, 0.33, 0.81));

vec2 map_uv(vec2 uv) {
    return vec2(wrap_horizontal ? fract(uv.x) : clamp(uv.x, 0.0, 1.0), clamp(uv.y, 0.0, 1.0));
}

uint unpack_id(vec4 encoded) {
    uvec4 bytes = uvec4(round(encoded * 255.0));
    return bytes.r | (bytes.g << 8u) | (bytes.b << 16u) | (bytes.a << 24u);
}

uint province_at(vec2 uv) {
    return unpack_id(textureLod(province_ids, map_uv(uv),0.));
}

vec4 province_entry(vec2 uv,uint slot) {
    uint i = province_at(uv)*2u+slot;
    return texelFetch(historical_palette,ivec2(int(i%256u),int(i/256u)),0);
}

uint owner_at(vec2 uv) {
    return unpack_id(historical_preview ? province_entry(uv,0u) : textureLod(owner_ids,map_uv(uv),0.));
}

vec4 political_at(vec2 uv) {
    return historical_preview ? province_entry(uv,1u) : textureLod(political_colors,map_uv(uv),0.);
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
void add_land_material(float id, float weight, vec2 repeat_uv, float lod, inout vec4 sum, inout vec3 normal) {
    vec2 cell = vec2(mod(id, 4.0), floor(id * 0.25));
    float inset = .5 * exp2(lod) / 512.;
    vec2 at = (cell + mix(vec2(inset), vec2(1.-inset), repeat_uv)) * .25;
    vec4 texel = textureLod(terrain_atlas, at, lod);
    float w = weight * (1.0 + 10.0 * texel.a);
    sum += vec4(texel.rgb, 1.0) * w;
    normal += (textureLod(atlas_normal, at, lod).rgb - 0.5) * w;
}

vec3 detailed_land(vec2 uv, vec2 map_dx, vec2 map_dy, float contrast, bool painted, out float lighting) {
    vec2 texel = 1.0 / terrain_map_size;
    vec2 pixel = uv * terrain_map_size;
    vec2 cell = pixel - 0.5;
    vec2 at = (floor(cell) + 0.5) * texel;
    vec2 f = fract(cell);
    vec4 ids = vec4(atlas_page(at), atlas_page(at + vec2(texel.x, 0.0)),
        atlas_page(at + vec2(0.0, texel.y)), atlas_page(at + texel));
    vec2 repeat_uv = fract(pixel / 16.0);
    float footprint = max(length(map_dx * terrain_map_size), length(map_dy * terrain_map_size));
    float lod = clamp(floor(log2(max(footprint * 32., .001)) - .5), 0., 6.);
    vec4 material = vec4(0.0);
    vec3 detail = vec3(0.0);
    if (all(equal(ids, ids.xxxx))) {
        add_land_material(ids.x, 1.0, repeat_uv, lod, material, detail);
    } else {
        add_land_material(ids.x, (1.0 - f.x) * (1.0 - f.y), repeat_uv, lod, material, detail);
        add_land_material(ids.y, f.x * (1.0 - f.y), repeat_uv, lod, material, detail);
        add_land_material(ids.z, (1.0 - f.x) * f.y, repeat_uv, lod, material, detail);
        add_land_material(ids.w, f.x * f.y, repeat_uv, lod, material, detail);
    }
    vec3 base = material.rgb / material.a;
    vec3 tint = season_color(uv);
    vec3 overlay = mix(2.0 * tint * base, 1.0 - 2.0 * (1.0 - tint) * (1.0 - base), step(vec3(0.5), tint));
    vec3 land = mix(base, overlay, contrast);
    vec4 relief = texture(world_normal,uv);
    vec3 broad_normal = normalize(relief.rgb - .5);
    vec3 normal = broad_normal;
    // 与渲染网格同源的高度场给迎光坡后的谷地投下短阴影，平地保留原国色。
    vec4 relief_light = texture(light_field,uv);
    float shadow = relief_light.b;
    vec3 east = normalize(vec3(broad_normal.z,0.,-broad_normal.x));
    normal = normalize(east*detail.x + cross(broad_normal,east)*detail.y + broad_normal*detail.z);
    if (painted) normal = normalize(mix(broad_normal,normal,.32*(1.-smoothstep(.15,.65,footprint))));
    if (!painted) {
        float winter = relief_light.g*smoothstep(.33,1.,uv.y < 1.-656./2048. ? winter_strength : austral_winter_strength);
        if (relief_light.r+winter > .002) {
            float grain = clouds_ready ? texture(clouds,(pixel+.5)/100.).r : .5;
            float crystal = clouds_ready ? texture(clouds,(pixel+.5)/10.).r : .5;
            // 雪区只决定潜在积雪量。薄处仍是岩石的颜色和法线，厚处才逐渐转为雪冠。
            float shelf = smoothstep(.53,.96,normal.z);
            float potential = relief_light.r;
            float cover = potential*(.42+.53*shelf)*(.84+.16*grain);
            // 宽雪线决定坡脚；原图中的窄脊核决定峰顶，两者不能一起模糊。
            float spine = textureLod(height_coast,uv,1.35).b;
            float crown = spine*smoothstep(.12,.67,potential)*(.48+.52*shelf);
            cover += (1.-cover)*crown*(.66+.20*grain);
            float frost = winter*smoothstep(.18,1.,winter*.65+grain*.55)*shelf
                        * smoothstep(17.8,20.1,relief_light.a*51.);
            cover = cover+(1.-cover)*frost;
            float rock = dot(base,vec3(.2126,.7152,.0722));
            vec3 ice = mix(vec3(.76,.75,.74),vec3(.87,.87,.86),crown)*(.85+.10*crystal+.12*rock);
            land = mix(land,ice,cover*.97);
            normal = normalize(normal+vec3(0.,0.,cover*.20));
        }
    }
    float diffuse = .5+.5*dot(normal,normalize(vec3(1.,-.5,1.)));
    lighting = 1.5*diffuse*diffuse*(1.-.48*shadow);
    return land;
}

vec3 detailed_water(vec2 uv, vec3 view, vec2 dx, vec2 dy) {
    vec2 pixel = uv * terrain_map_size;
    float tick = TIME*.02;
    vec3 n = vec3(0.,0.,1.);
    if (waves_ready) {
        vec3 a = textureGrad(water_noise,uv*300.+tick*vec2(.9,2.1),dx*300.,dy*300.).rgb;
        vec3 b = textureGrad(water_noise,uv*390.-tick*vec2(1.8,.45),dx*390.,dy*390.).rgb;
        n = normalize(a+b-vec3(1.,1.,-.5));
    }
    vec2 floor_level = texture(height_coast,uv).ra;
    float h = 18.74-max(0.,floor_level.y-floor_level.x)*51.;
    float shelf = smoothstep(17.0, 18.5, h);
    float depth = clamp(h / 18.74, 0.0, 1.0);
    vec3 tint = texture(water_color, uv).rgb;
    vec3 bed = texture(water_detail, pixel / 32.0 - n.xy * 0.13).rgb;
    vec3 sun = LAND_SUN;
    float light = 0.5 + 0.5 * sun.z * depth * depth * depth;
    vec3 sea = mix(mix(tint, bed, shelf) * (1.5 * light * light), tint, 0.30);
    sea = mix(sea, vec3(dot(sea,vec3(0.30,0.58,0.12))), 0.25 * smoothstep(0.44,0.94,depth));
    vec3 ray = reflect(-view,n);
    vec3 sky = sky_ready ? texture(sea_sky,ray.xzy).rgb : vec3(.48,.57,.66);
    if (clouds_ready) {
        // 将反射线投至地图上方的云层。相机平移时，同一片水映到另一处云。
        vec2 drift = TIME*vec2(.0005,.00013);
        vec2 hit = uv*vec2(6.,2.) + ray.xy/max(ray.z,.22)*.42 + drift;
        float cloud = smoothstep(.28,.68,textureLod(clouds,hit,3.2).r);
        sky = mix(sky,vec3(.85,.88,.91),cloud*.42);
    }
    float fresnel = .25+.75*pow(1.-.5*max(dot(view,n),0.),10.);
    vec3 color = mix(sea,sky,fresnel);
    if (foam_ready) {
        float foam_sample = texture(foam,pixel/64.+tick*vec2(.03,-.017)).r;
        color += vec3(.52,.62,.60)*foam_sample*smoothstep(18.12,18.74,h)*.10;
    }
    float nh = max(dot(n,normalize(sun+view)),0.);
    float sparkle = 3.*pow(nh,terrain_map_size.x*.9) + .13*pow(nh,96.);
    vec3 linear = srgb_to_map_light(color) + vec3(1.,.95,.85)*sparkle;
    return map_light_to_srgb(map_highlight(linear));
}

vec3 map_land_details(vec3 color, vec2 uv, vec2 step_uv, float land) {
    float zoom = 1.8 / max(length(step_uv * terrain_map_size), 0.001);
    if (rivers_ready && land > .05) {
        vec4 field = textureLod(rivers, uv, 0.);
        float radius = field.a * (255./80.);
        if (radius > .18) {
            float across = .5 + (field.b*255.-127.5)/(50.*radius);
            float v = clamp(across,.007,.993);
            float along = atan(field.g*2.-1.,field.r*2.-1.) / TAU;
            vec2 at = vec2(along,v);
            float time = TIME*.025;
            vec3 wave = textureLod(river_normal,at-vec2(time,time*.2),0.).rgb +
                        textureLod(river_normal,at-vec2(time*.9,-time*.1),0.).rgb - 1.;
            vec4 bed = textureLod(river_bed,vec2(along-wave.x*.04,clamp(v-wave.y*.05,.007,.993)),0.);
            vec4 skin = textureLod(river_surface,vec2(along-time,v),0.);
            float bank = smoothstep(-.11,.08,across)*(1.-smoothstep(.92,1.11,across));
            float glint = pow(max(dot(normalize(vec3(wave.xy,1.)),normalize(LAND_SUN+vec3(0.,0.,1.))),0.),70.);
            vec3 water = mix(bed.rgb,skin.rgb,skin.a*.8) + vec3(.20,.21,.21)*glint;
            float coverage = textureLod(river_bed,at,0.).a * bank * land * smoothstep(.45,1.5,zoom);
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

// 国家色随地表亮度变化，边缘与矢量边界共用同一侧的国家颜料。
// 颜色 alpha 低于 0.82 时不进这道混合，改用海面的水色图和海底贴图。
vec3 political_rgb(vec2 uv, vec2 pigment_uv, vec3 detailed) {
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
        vec3 paper = surface_details_ready ? detailed : terrain_surface(uv, 0.5, false);
        float grey = dot(paper, vec3(0.212671, 0.715160, 0.072169));
        vec3 ink = country_sample.rgb;
        if (owner_at(pigment_uv) == 0u) {
            color = paper;
        } else {
            // EU4 的政治着色先混合地表明度与国色，再照亮地形；亮面不会二次放大国色。
            color = .40 * grey + .45 * ink;
        }
    }
    return color;
}

#include "res://scenes/map/map_boundaries.gdshaderinc"

vec3 map_color(vec2 uv, vec2 dx, vec2 dy, vec3 view) {
    vec2 step_uv = (abs(dx) + abs(dy)) * 2.0;
    vec2 pigment_uv = uv;
    vec4 borders = vec4(8.);
    vec2 band_uv = uv, other_bank = uv, shore_land = uv;
    float shore = 8.;
    float footprint = max(length(dx*terrain_map_size),length(dy*terrain_map_size));
    float coast = 0.;
    vec3 color;
    if (surface_details_ready) {
        vec2 at = map_uv(uv);
        coast = textureLod(height_coast,at,max(.55,log2(max(1.,footprint)))).g;
        if (show_frontiers || (coast>.001 && coast<.999)) {
            borders=boundary_distances(uv,pigment_uv,band_uv,other_bank,shore_land,shore);
        }
        if (abs(shore)<2.2) {
            float beach = smoothstep(-1.45,.35,shore);
            float weight = (1.-smoothstep(1.55,2.2,abs(shore))) * (1.-smoothstep(.8,2.,footprint));
            coast = mix(coast,beach,weight);
            if (political_at(pigment_uv).a<.5) pigment_uv=shore_land;
        }
        bool painted = !use_terrain && owner_at(pigment_uv)!=0u;
        vec3 land = vec3(0.0);
        float lighting = 1.;
        if (coast < 0.995) {
            land = detailed_land(at, dx, dy, painted ? .50 : .75, painted, lighting);
        }
        color = use_terrain ? land : political_rgb(uv, pigment_uv, land);
        if (!use_terrain && footprint>.58 && borders.y<min(2.2,footprint*.7)) {
            float blend = (1.-smoothstep(0.,footprint*.7,borders.y))*.5*smoothstep(.58,1.65,footprint);
            color = mix(political_rgb(uv,band_uv,land),political_rgb(uv,other_bank,land),blend);
        }
        color = season_finish(clamp(color*lighting,0.,1.),at.y);
        color = map_land_details(color, at, step_uv, 1.0 - coast);
        if (coast > 0.005 && water_ready) {
            color = mix(color, detailed_water(at, view, dx, dy), coast);
        }
    } else {
        color = use_terrain ? terrain_rgb(uv) : political_rgb(uv, pigment_uv, vec3(0.0));
    }
    vec2 p = map_uv(uv);
    if (clouds_ready) {
        // 云随世界坐标飘移，远景看见云幕和投影，近景自然透出地表。
        vec2 q = p * vec2(3.,1.) + TIME * vec2(.0005,.00013);
        // 远景只留下大尺度云影；过滤雾图中的高频黑白颗粒，避免盖住国色和海浪。
        float haze = textureLod(clouds, q, 4.7).r;
        float shade = textureLod(clouds, q+vec2(.035,.026), 4.7).r;
        float distant = smoothstep(.58,2.,footprint);
        color *= 1. - .10 * distant * smoothstep(.35,.68,shade);
        color = mix(color,vec3(.51,.53,.58), .17*distant*smoothstep(.39,.69,haze));
    }
    if (show_frontiers && surface_details_ready && min(borders.x,min(borders.y,borders.z)) < 2.2) {
        color = paint_boundaries(color, p, band_uv, footprint, coast, borders);
    }
    return color;
}


// 空间材质输出线性光；原版图集的叠色、雪色和海水常量使用 sRGB。
vec3 map_linear(vec3 c) {
    return srgb_to_map_light(c);
}
