// SPDX-License-Identifier: GPL-3.0-only
uniform sampler2D height_coast : filter_linear, repeat_disable;
uniform sampler2D world_normal : filter_linear_mipmap, repeat_disable;
uniform sampler2D water_color : filter_linear, repeat_disable;
uniform sampler2D water_detail : filter_linear_mipmap, repeat_enable;
uniform vec2 terrain_map_size;
uniform float height_scale;
uniform vec3 water_sun;
varying vec2 map_position;
varying float bed_height;

void vertex() {
    map_position = VERTEX.xz / terrain_map_size + vec2(0.5);
    bed_height = textureLod(height_coast, map_position, 0.0).r * 51.0;
    VERTEX.y = (bed_height * 5.0 - 93.7) * height_scale;
}

void fragment() {
    vec4 field = texture(height_coast, map_position);
    if (bed_height > max(EU4_WATER_HEIGHT, field.a * 51.0 * step(0.5, field.g)) + EU4_TERRAIN_WATER_CLIP) {
        discard;
    }
    vec3 bed = texture(water_detail, map_position * terrain_map_size / 32.0).rgb;
    vec3 tint = texture(water_color, map_position).rgb;
    vec3 normal = normalize(texture(world_normal, map_position).rbg - 0.5);
    vec3 light_ray = -vec3(water_sun.x, water_sun.z, -water_sun.y);
    vec3 color = clamp(eu4_underwater_color(bed, tint, normal, light_ray, bed_height), 0.0, 1.0);
    ALBEDO = mix(color / 12.92, pow((color + .055) / 1.055, vec3(2.4)), step(vec3(.04045), color));
}
