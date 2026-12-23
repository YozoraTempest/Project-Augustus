# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const FX := preload("res://ui/runtime/fx_shader.gd")
const FOOTING_FORMAT := (Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT) \
	| (Mesh.ARRAY_CUSTOM_RG_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM1_SHIFT)

static var _view_id := 0
static var _programs := {}
static var _variants := {}


## 地图对象共用已翻译的效果；切换原版目录时重新载入。
static func programs(root: String, assets: AugustusAssetBridge, reload := false) -> Dictionary:
	var view_id := assets.content_identity(root)
	if reload or _view_id != view_id:
		_view_id = view_id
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


## 在地图相机下提交一帧零面积三角形。顶点布局与实例类型参与管线选择，着色器源码相同也要分开预热。
static func prepare_pipelines(camera: Camera3D, basic: Array[Shader], atlas: Array[Shader], batched: bool) -> void:
	if basic.is_empty() and atlas.is_empty():
		return
	var arrays := QuadMesh.new().get_mesh_arrays()
	arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 0, 0])
	var mesh := ArrayMesh.new()
	var node: GeometryInstance3D
	if batched:
		var footing := PackedFloat32Array()
		footing.resize(arrays[Mesh.ARRAY_VERTEX].size() * 4)
		arrays[Mesh.ARRAY_CUSTOM0] = footing
		arrays[Mesh.ARRAY_CUSTOM1] = footing.slice(0, arrays[Mesh.ARRAY_VERTEX].size() * 2)
	for use_atlas in [false, true]:
		arrays[Mesh.ARRAY_TEX_UV2] = arrays[Mesh.ARRAY_TEX_UV] if use_atlas else null
		for shader: Shader in (atlas if use_atlas else basic):
			var material := ShaderMaterial.new()
			material.shader = shader
			mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {}, FOOTING_FORMAT if batched else 0)
			mesh.surface_set_material(mesh.get_surface_count() - 1, material)
	if batched:
		var batch := MultiMesh.new()
		batch.transform_format = MultiMesh.TRANSFORM_3D
		batch.use_custom_data = true
		batch.mesh = mesh
		batch.instance_count = 1
		batch.set_instance_transform(0, Transform3D.IDENTITY)
		var tiles := MultiMeshInstance3D.new()
		tiles.multimesh = batch
		node = tiles
	else:
		var single := MeshInstance3D.new()
		single.mesh = mesh
		node = single
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_DOUBLE_SIDED
	node.position.z = -(camera.near + camera.far) * 0.5
	camera.add_child(node)
	RenderingServer.frame_post_draw.connect(node.queue_free, CONNECT_ONE_SHOT)


static func _variant(shader: Shader, prefix: String, code: String, no_depth_write := false) -> Shader:
	var key := [shader, prefix, code, no_depth_write]
	if not _variants.has(key):
		var source := shader.code
		var mode := FX.directive(source, "render_mode")
		if mode.x < 0:
			_variants[key] = FX.rejected(prefix.strip_edges(), "render_mode slot", shader)
			return _variants[key]
		var modes := PackedStringArray()
		for entry in source.substr(mode.x + "render_mode".length(), mode.y - mode.x - "render_mode".length() - 1).split(","):
			modes.append(entry.strip_edges())
		if "#define SOURCE_PDX_TREE" in prefix and modes.has("unshaded"):
			modes[modes.find("unshaded")] = "ambient_light_disabled"
		var soldier := FX.tokens(source).any(func(token: Dictionary) -> bool: return token.text == "SOLDIER_CUTOUT")
		if "#define PDX_ALPHA_BLEND" in prefix and not soldier and modes == PackedStringArray(["unshaded", "cull_disabled"]):
			modes.append_array(["depth_prepass_alpha", "depth_draw_always"])
		if no_depth_write and modes.has("depth_prepass_alpha") and modes.has("depth_draw_always"):
			modes.remove_at(modes.find("depth_prepass_alpha"))
			modes[modes.find("depth_draw_always")] = "depth_draw_never"
		source = source.substr(0, mode.x) + "render_mode " + ", ".join(modes) + ";" + source.substr(mode.y)
		var uniforms := "uniform vec3 pdx_light_direction;\n"
		if "#define SOURCE_PDX_MESH" in prefix:
			uniforms += "uniform vec4 pdx_atlas_half = vec4(0.0);\nuniform float pdx_atlas_cutoff = 0.0;\nuniform vec4 pdx_atlas_coords = vec4(1.0, 1.0, 0.0, 0.0);\n"
		var prelude := "#define saturate(x) clamp(x, 0.0, 1.0)\n"
		var functions := prefix + uniforms + prelude + code + "\n#undef saturate\n"
		_variants[key] = FX.candidate(source, Shader.MODE_SPATIAL, prefix.strip_edges(),
			{"pdx_light_direction": TYPE_VECTOR3}, shader, functions)
	return _variants[key]
