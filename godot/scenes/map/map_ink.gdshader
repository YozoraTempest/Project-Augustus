// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, world_vertex_coords, shadows_disabled;
stencil_mode read, compare_not_equal, 1;

uniform sampler2D terrain_depth : hint_depth_texture, filter_nearest, repeat_disable;
uniform sampler2D province_ids : filter_nearest, repeat_disable;
uniform sampler2D surface_kind : filter_nearest, repeat_disable;
uniform sampler2D owners : filter_nearest, repeat_disable;
uniform sampler2D historical_palette : filter_nearest, repeat_disable;
uniform bool historical_preview = false;
uniform bool countries = false;
uniform vec2 dimensions;
uniform sampler2D font_page : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform float opacity = 1.;
uniform float units_per_texel = 1.;
uniform float visible_span = 2048.;
uniform float incline = 0.;
varying flat vec4 glyph_rect;
varying flat vec2 map_center;
varying flat vec4 map_to_uv;
varying flat float ink_opacity;
varying flat uint region;
varying flat float atlas_ink;

uint number(vec4 pixel) {
    uvec4 b=uvec4(round(pixel*255.));
    return b.r | (b.g<<8u) | (b.b<<16u) | (b.a<<24u);
}
void vertex() {
    region=uint(round(INSTANCE_CUSTOM.r));
    atlas_ink=INSTANCE_CUSTOM.g;
    vec2 x_axis=MODEL_MATRIX[0].xz, y_axis=MODEL_MATRIX[1].xz;
    float fraction=64.*length(x_axis)/max(visible_span,1.);
    ink_opacity=opacity*(1.-smoothstep(countries ? .15 : .18, countries ? .26 : .32,fraction));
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
    // 屏幕上真正可见的坡面决定归属；倾斜相机下不能拿浮在坡面上方的字顶点判海陆。
    float z=textureLod(terrain_depth,SCREEN_UV,0.).r;
    vec4 eye=INV_PROJECTION_MATRIX*vec4(SCREEN_UV*2.-1.,z,1.);
    vec3 ground=(INV_VIEW_MATRIX*vec4(eye.xyz/eye.w,1.)).xyz;
    if (atlas_ink > .5) {
        vec2 delta=ground.xz-map_center;
        vec2 at=.5*(glyph_rect.xy+glyph_rect.zw)+vec2(dot(delta,map_to_uv.xy),dot(delta,map_to_uv.zw));
        vec4 sample_ink=texture(font_page,at);
        if (any(lessThan(at,glyph_rect.xy)) || any(greaterThan(at,glyph_rect.zw)) || sample_ink.a<.025) discard;
        glyph=sample_ink;
    }
    vec2 uv=vec2(fract(ground.x/dimensions.x),ground.z/dimensions.y);
    uint id=number(textureLod(province_ids,uv,0.));
    if (countries) {
        uint i=id*2u;
        bool strait=(historical_preview?texelFetch(historical_palette,ivec2(int((i+1u)%256u),int((i+1u)/256u)),0):textureLod(surface_kind,uv,0.)).a<.5;
        id=number(historical_preview?texelFetch(historical_palette,ivec2(int(i%256u),int(i/256u)),0):textureLod(owners,uv,0.));
        // 国名布局已逐字检查水道两岸；不在狭窄海峡中间切断笔画。
        if (!strait && id!=region) discard;
    } else if (id!=region) discard;
    // Mapfont 的黑色实心与灰色描边共用同一图集，边缘随字形和地形一起投影。
    ALBEDO = glyph.rgb;
    float core = 1. - smoothstep(.003,.085,glyph.r);
    ALPHA = mix(glyph.a * .64, min(1., glyph.a * 1.44), core) * ink_opacity;
}
