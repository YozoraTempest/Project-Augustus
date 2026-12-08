shader_type canvas_item;
render_mode unshaded;

uniform float lift = 0.0;
uniform bool disabled = false;

void fragment() {
	if (disabled) {
		COLOR.rgb = vec3(dot(COLOR.rgb, vec3(0.212671, 0.715160, 0.072169)));
	} else {
		COLOR.rgb = clamp(COLOR.rgb + vec3(lift), vec3(0.0), vec3(1.0));
	}
}
