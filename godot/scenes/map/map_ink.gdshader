// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, world_vertex_coords, shadows_disabled;
stencil_mode read, compare_equal, 0;
#include "res://scenes/map/map_visibility.gdshaderinc"

uniform sampler2D terrain_depth : hint_depth_texture, filter_nearest, repeat_disable;
uniform sampler2D known_country_labels : filter_nearest, repeat_disable;
uniform sampler2D province_label_bounds : filter_nearest, repeat_disable;
uniform bool countries = false;
uniform vec2 dimensions;
uniform sampler2D font_page : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform float opacity = 1.;
uniform float units_per_texel = 1.;
uniform float incline = 0.;
uniform bool limit_province_distance = false;
uniform vec2 label_eye;
varying flat vec4 glyph_rect;
varying flat vec2 map_center;
varying flat vec4 map_to_uv;
varying flat float ink_opacity;
varying flat float atlas_ink;

void vertex() {
    uint region=uint(round(INSTANCE_CUSTOM.r));
    ivec2 at=ivec2(int(region%256u),int(region/256u));
    atlas_ink=INSTANCE_CUSTOM.g;
    vec2 x_axis=MODEL_MATRIX[0].xz, y_axis=MODEL_MATRIX[1].xz;
    ink_opacity=opacity;
    if (limit_province_distance) {
        // 原版用候选块最近边缘的距离；同一块内的各字共用透明度。
        vec4 bounds=texelFetch(province_label_bounds,at,0);
        vec2 delta=label_eye-(bounds.xy+bounds.zw)*.5;
        delta.x=mod(delta.x+dimensions.x*.5,dimensions.x)-dimensions.x*.5;
        delta=max(abs(delta)-(bounds.zw-bounds.xy)*.5,vec2(0.));
        ink_opacity*=clamp((250000.-dot(delta,delta))/127500.,0.,1.);
    }
    if (player_fog) {
        if (countries) {
            if (at.y>=textureSize(known_country_labels,0).y || texelFetch(known_country_labels,at,0).r<.5) ink_opacity=0.;
        } else if (province_sight(region)==0u) {
            ink_opacity=0.;
        }
    }
    if (atlas_ink>.5) {
        vec2 page=vec2(textureSize(font_page,0))*units_per_texel;
        glyph_rect=vec4(min(UV,UV2),max(UV,UV2));
        vec2 across=(UV2.x-UV.x)*page.x*x_axis;
        vec2 down=(UV.y-UV2.y)*page.y*y_axis;
        map_center=VERTEX.xz+(across+down)*.5;
        map_to_uv=vec4(x_axis/(max(dot(x_axis,x_axis),1e-10)*page.x),
                       -y_axis/(max(dot(y_axis,y_axis),1e-10)*page.y));
        // 包住地表从海平面至最高山脊的投影；片元只在最前面的坡面落墨一次。
        vec2 lo=VERTEX.xz+min(across,vec2(0.))+min(down,vec2(0.))-vec2(0.,49.*incline);
        vec2 hi=VERTEX.xz+max(across,vec2(0.))+max(down,vec2(0.));
        vec2 corner=mix(lo,hi,step(UV2,UV));
        VERTEX=vec3(corner.x,0.,corner.y);
    }
    if (ink_opacity<.001) VERTEX=vec3(0.);
}
void fragment() {
    vec4 glyph = vec4(0.,0.,0.,1.);
    if (atlas_ink > .5) {
        // 字形依地形深度贴合坡面；整行的所有权与视野在排版和顶点阶段检查。
        float z=textureLod(terrain_depth,SCREEN_UV,0.).r;
        vec4 eye=INV_PROJECTION_MATRIX*vec4(SCREEN_UV*2.-1.,z,1.);
        vec3 ground=(INV_VIEW_MATRIX*vec4(eye.xyz/eye.w,1.)).xyz;
        vec2 delta=ground.xz-map_center;
        vec2 at=.5*(glyph_rect.xy+glyph_rect.zw)+vec2(dot(delta,map_to_uv.xy),dot(delta,map_to_uv.zw));
        vec4 sample_ink=texture(font_page,at,-.75);
        if (any(lessThan(at,glyph_rect.xy)) || any(greaterThan(at,glyph_rect.zw)) || sample_ink.a<.025) discard;
        glyph=sample_ink;
    }
    // Mapfont 的黑色实心与灰色描边共用同一图集，边缘随字形和地形一起投影。
    ALBEDO = glyph.rgb;
    float core = 1. - smoothstep(.003,.085,glyph.r);
    ALPHA = mix(glyph.a * .64, min(1., glyph.a * 1.44), core) * ink_opacity;
}
