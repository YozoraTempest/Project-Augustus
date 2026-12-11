# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

static var _root := ""
static var _programs := {}
static var _variants := {}


## 地图对象共用已翻译的效果；切换原版目录时重新载入。
static func programs(root: String, assets: AugustusAssetBridge, reload := false) -> Dictionary:
	if reload or _root != root:
		_root = root
		_variants.clear()
		_programs = assets.load_eu4_model_effects(root)
	return _programs


## 原版实例按是否含蒙皮输入选静态或 Skinned 入口，网格标签通常不含该后缀。
static func mesh_effect(table: Dictionary, tag: String, skinned: bool) -> Dictionary:
	if skinned and not tag.ends_with("Skinned"):
		var entry: Dictionary = table.get(tag + "Skinned", {})
		if not entry.is_empty():
			return entry
	return table.get(tag, {})


static func with_mesh(shader: Shader, effect: Dictionary) -> Shader:
	if effect.is_empty():
		return shader
	var prefix := "#define SOURCE_PDX_MESH\n"
	if effect.blend:
		prefix += "#define PDX_ALPHA_BLEND\n"
	if effect.shadow_alpha:
		prefix += "#define PDX_ALPHA_SHADOW\n"
	return _variant(shader, prefix, effect.code, effect.no_depth_write)


static func with_tree(shader: Shader, code: String) -> Shader:
	if code.is_empty():
		return shader
	return _variant(shader, "#define SOURCE_PDX_TREE\n", code)


static func _variant(shader: Shader, prefix: String, code: String, no_depth_write := false) -> Shader:
	var key := [shader, prefix, code, no_depth_write]
	if not _variants.has(key):
		var source := shader.code
		if "#define SOURCE_PDX_TREE" in prefix:
			source = source.replace("unshaded, ", "ambient_light_disabled, ")
		if "#define PDX_ALPHA_BLEND" in prefix and not "#define SOLDIER_CUTOUT" in source:
			source = source.replace("unshaded, cull_disabled;", "unshaded, cull_disabled, depth_prepass_alpha, depth_draw_always;")
		if no_depth_write:
			source = source.replace("depth_prepass_alpha, depth_draw_always", "depth_draw_never")
		var at := source.find("#include ")
		var uniforms := "uniform vec3 pdx_light_direction;\n"
		if "#define SOURCE_PDX_MESH" in prefix:
			uniforms += "uniform vec4 pdx_atlas_half = vec4(0.0);\nuniform float pdx_atlas_cutoff = 0.0;\nuniform vec4 pdx_atlas_coords = vec4(1.0, 1.0, 0.0, 0.0);\n"
		var prelude := "#define saturate(x) clamp(x, 0.0, 1.0)\n"
		var variant := Shader.new()
		variant.code = source.insert(at, prefix + uniforms + prelude + code + "\n#undef saturate\n")
		_variants[key] = variant
	return _variants[key]
