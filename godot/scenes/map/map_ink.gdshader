// SPDX-License-Identifier: GPL-3.0-only
shader_type spatial;
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, world_vertex_coords, shadows_disabled;

uniform sampler2D terrain_depth : hint_depth_texture, filter_nearest, repeat_disable;
uniform sampler2D province_ids : filter_nearest, repeat_disable;
uniform sampler2D owners : filter_nearest, repeat_disable;
uniform sampler2D historical_palette : filter_nearest, repeat_disable;
uniform bool historical_preview = false;
uniform bool countries = false;
uniform vec2 dimensions;
varying flat uint region;

uint number(vec4 pixel) {
    uvec4 b=uvec4(round(pixel*255.));
    return b.r | (b.g<<8u) | (b.b<<16u) | (b.a<<24u);
}
void vertex() {
    region=uint(round(INSTANCE_CUSTOM.r));
}
void fragment() {
    // 屏幕上真正可见的坡面决定归属；倾斜相机下不能拿浮在坡面上方的字顶点判海陆。
    float z=textureLod(terrain_depth,SCREEN_UV,0.).r;
    vec4 eye=INV_PROJECTION_MATRIX*vec4(SCREEN_UV*2.-1.,z,1.);
    vec3 ground=(INV_VIEW_MATRIX*vec4(eye.xyz/eye.w,1.)).xyz;
    vec2 uv=vec2(fract(ground.x/dimensions.x),ground.z/dimensions.y);
    uint id=number(textureLod(province_ids,uv,0.));
    if (countries) {
        uint i=id*2u;
        id=number(historical_preview?texelFetch(historical_palette,ivec2(int(i%256u),int(i/256u)),0):textureLod(owners,uv,0.));
    }
    if (id!=region) discard;
    ALBEDO=vec3(.013,.008,.009);
    ALPHA=.94;
}
