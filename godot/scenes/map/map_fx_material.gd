# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const FX := preload("res://ui/runtime/fx_shader.gd")


## 贸易线路共用地图的光照函数和距离雾；未声明效果时保留原贴图。
static func with_route_light(shader: Shader, effect: Dictionary) -> Shader:
	var source: String = effect.get("lighting_source", "")
	if source.is_empty():
		return shader
	var bindings := """#define SOURCE_ROUTE_LIGHT
uniform vec3 vLightDir;
uniform vec3 vCamPos;
float eu4_saturate(float value) { return clamp(value, 0., 1.); }
vec3 eu4_saturate(vec3 value) { return clamp(value, vec3(0.), vec3(1.)); }
"""
	return _with_source(shader, bindings + source, "trade route lighting")


## 将共享 FX 后端翻译的源函数放在地图着色器的包含链前。
static func with_war_fog(shader: Shader, graphics: Dictionary) -> Shader:
	var source: String = graphics.get("war_fog_source", "")
	if source.is_empty():
		return shader
	return _with_source(shader, "#define SOURCE_WAR_FOG\n" + source, "war fog")


## 按包含链顺序一次编译地表，遇到不兼容的模组片段时再逐个验证。
static func surface(shader: Shader, details: Dictionary) -> Shader:
	var graphics: Dictionary = details.get("graphics", {})
	var parts := PackedStringArray()
	for key: String in ["war_fog", "sea_reflection", "lake_reflection", "underwater_color",
			"sea_surface", "lake_surface", "water_foam", "terrain_lighting", "river_color", "selection_border"]:
		var section := details if key in ["terrain_lighting", "river_color"] else graphics
		var source: String = section.get(key + "_source", "")
		if not source.is_empty():
			parts.append("#define SOURCE_" + key.to_upper() + "\n" + source)
	if parts.is_empty() or DisplayServer.get_name() == "headless":
		return shader
	var combined := _with_source(shader, "\n".join(parts), "map surface")
	if combined != shader or parts.size() == 1:
		return combined
	for part in parts:
		shader = _with_source(shader, part, part.get_slice("\n", 0))
	return shader


static func _with_source(shader: Shader, source: String, label: String) -> Shader:
	var required := FX.uniforms(shader) if DisplayServer.get_name() != "headless" else {}
	return FX.candidate(shader.code, shader.get_mode(), label, required, shader, source)
