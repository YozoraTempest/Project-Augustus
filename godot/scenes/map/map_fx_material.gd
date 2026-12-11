# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted


## 将共享 FX 后端翻译的源函数放在地图着色器的包含链前。
static func with_war_fog(shader: Shader, graphics: Dictionary) -> Shader:
	var source: String = graphics.get("war_fog_source", "")
	if source.is_empty():
		return shader
	var code := shader.code
	var insertion := code.find("#include ")
	var variant := Shader.new()
	variant.code = code.insert(insertion, "#define SOURCE_WAR_FOG\n" + source)
	return variant


## 海和湖分别使用原版光照入口；这两个函数只绑定到地图本体。
static func with_water(shader: Shader, graphics: Dictionary) -> Shader:
	var sea: String = graphics.get("sea_reflection_source", "")
	var lake: String = graphics.get("lake_reflection_source", "")
	var bottom: String = graphics.get("underwater_color_source", "")
	var sea_surface: String = graphics.get("sea_surface_source", "")
	var lake_surface: String = graphics.get("lake_surface_source", "")
	var foam: String = graphics.get("water_foam_source", "")
	var source := ""
	if not sea.is_empty():
		source += "#define SOURCE_SEA_REFLECTION\n" + sea
	if not lake.is_empty():
		source += "#define SOURCE_LAKE_REFLECTION\n" + lake
	if not bottom.is_empty():
		source += "#define SOURCE_UNDERWATER_COLOR\n" + bottom
	if not sea_surface.is_empty():
		source += "#define SOURCE_SEA_SURFACE\n" + sea_surface
	if not lake_surface.is_empty():
		source += "#define SOURCE_LAKE_SURFACE\n" + lake_surface
	if not foam.is_empty():
		source += "#define SOURCE_WATER_FOAM\n" + foam
	if source.is_empty():
		return shader
	var variant := Shader.new()
	variant.code = shader.code.insert(shader.code.find("#include "), source)
	return variant


## 地表图集与照明继续使用地图已有的季节、雪线和政治调色。
static func with_terrain(shader: Shader, details: Dictionary) -> Shader:
	var source: String = details.get("terrain_lighting_source", "")
	if source.is_empty():
		return shader
	var variant := Shader.new()
	variant.code = shader.code.insert(shader.code.find("#include "), "#define SOURCE_TERRAIN_LIGHTING\n" + source)
	return variant


## 河流颜色使用地图已有的河网坐标和原版河床贴图。
static func with_river(shader: Shader, details: Dictionary) -> Shader:
	var source: String = details.get("river_color_source", "")
	if source.is_empty():
		return shader
	var variant := Shader.new()
	variant.code = shader.code.insert(shader.code.find("#include "), "#define SOURCE_RIVER_COLOR\n" + source)
	return variant


## 2D 和 3D 地图共享同一条选中笔带，不替换外交悬停的材质。
static func with_selection_border(shader: Shader, graphics: Dictionary) -> Shader:
	var source: String = graphics.get("selection_border_source", "")
	if source.is_empty():
		return shader
	var variant := Shader.new()
	variant.code = shader.code.insert(shader.code.find("#include "), "#define SOURCE_SELECTION_BORDER\n" + source)
	return variant
