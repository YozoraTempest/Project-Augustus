// SPDX-License-Identifier: GPL-3.0-only

uniform bool player_fog = false;
uniform sampler2D player_visibility : filter_nearest, repeat_disable;

uint unpack_id(vec4 encoded) {
    uvec4 bytes = uvec4(round(encoded * 255.0));
    return bytes.r | (bytes.g << 8u) | (bytes.b << 16u) | (bytes.a << 24u);
}

// R8 字节按省份编号排列：0 未知，1 已探索，2 当前可见。
uint province_sight(uint id) {
    if (!player_fog) return 2u;
    ivec2 at = ivec2(int(id % 256u), int(id / 256u));
    if (at.y >= textureSize(player_visibility, 0).y) return 0u;
    return uint(round(texelFetch(player_visibility, at, 0).r * 255.0));
}
