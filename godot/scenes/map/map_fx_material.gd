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


## 海和湖分别使用原版光照入口；这两个函数只绑定到地图本体。
static func with_water(shader: Shader, graphics: Dictionary) -> Shader:
	var sea: String = graphics.get("sea_reflection_source", "")
	var lake: String = graphics.get("lake_reflection_source", "")
	var bottom: String = graphics.get("underwater_color_source", "")
	var sea_surface: String = graphics.get("sea_surface_source", "")
	var lake_surface: String = graphics.get("lake_surface_source", "")
	var foam: String = graphics.get("water_foam_source", "")
	for fragment: Array in [
		["SOURCE_SEA_REFLECTION", sea], ["SOURCE_LAKE_REFLECTION", lake],
		["SOURCE_UNDERWATER_COLOR", bottom], ["SOURCE_SEA_SURFACE", sea_surface],
		["SOURCE_LAKE_SURFACE", lake_surface], ["SOURCE_WATER_FOAM", foam],
	]:
		if not fragment[1].is_empty():
			shader = _with_source(shader, "#define %s\n%s" % fragment, fragment[0])
	return shader


## 地表图集与照明继续使用地图已有的季节、雪线和政治调色。
static func with_terrain(shader: Shader, details: Dictionary) -> Shader:
	var source: String = details.get("terrain_lighting_source", "")
	if source.is_empty():
		return shader
	return _with_source(shader, "#define SOURCE_TERRAIN_LIGHTING\n" + source, "terrain lighting")


## 河流颜色使用地图已有的河网坐标和原版河床贴图。
static func with_river(shader: Shader, details: Dictionary) -> Shader:
	var source: String = details.get("river_color_source", "")
	if source.is_empty():
		return shader
	return _with_source(shader, "#define SOURCE_RIVER_COLOR\n" + source, "river")


## 2D 和 3D 地图共享同一条选中笔带，不替换外交悬停的材质。
static func with_selection_border(shader: Shader, graphics: Dictionary) -> Shader:
	var source: String = graphics.get("selection_border_source", "")
	if source.is_empty():
		return shader
	return _with_source(shader, "#define SOURCE_SELECTION_BORDER\n" + source, "selection border")


static func _with_source(shader: Shader, source: String, label: String) -> Shader:
	var required := FX.uniforms(shader) if DisplayServer.get_name() != "headless" else {}
	return FX.candidate(FX.inject_include(shader.code, source), shader.get_mode(), label, required, shader)
