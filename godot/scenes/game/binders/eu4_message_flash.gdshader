// SPDX-License-Identifier: GPL-3.0-only
shader_type canvas_item;

uniform float columns = 1.0;
uniform float cursor = 0.0;
uniform bool looping = false;
varying vec4 tint;

void vertex() {
	tint = COLOR;
}

void fragment() {
	float frame = floor(cursor);
	float next = looping ? mod(frame + 1.0, columns) : min(frame + 1.0, columns - 1.0);
	float edge = TEXTURE_PIXEL_SIZE.x * 0.5;
	float x = clamp(UV.x / columns, edge, 1.0 / columns - edge);
	vec4 current = texture(TEXTURE, vec2(x + frame / columns, UV.y));
	vec4 following = texture(TEXTURE, vec2(x + next / columns, UV.y));
	COLOR = tint * mix(current, following, fract(cursor));
}
