// SPDX-License-Identifier: GPL-3.0-only
vec3 srgb_to_map_light(vec3 c) {
    c = max(c,vec3(0.));
    return mix(c/12.92,pow((c+.055)/1.055,vec3(2.4)),step(vec3(.04045),c));
}

vec3 map_light_to_srgb(vec3 c) {
    return mix(c*12.92,1.055*pow(c,vec3(1./2.4))-.055,step(vec3(.0031308),c));
}

// 只压缩超过拐点的亮部；按同一比例缩放 RGB，金属和水面的亮斑保留色相。
vec3 map_highlight(vec3 radiance) {
    float peak = max(radiance.r,max(radiance.g,radiance.b));
    float excess = max(peak-.70,0.);
    return peak <= .70 ? radiance : radiance*((.70+.30*excess/(.30+excess))/peak);
}
