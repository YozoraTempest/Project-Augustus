# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const CANOPY := preload("res://scenes/map/forest.gdshader")
const CHUNK := 128
var batches: Array[MultiMesh] = []
var _models: Array[Array] = []
var _provinces: Array[PackedInt32Array] = []
var _hidden := PackedByteArray()
var _fill_mask := PackedByteArray()
var _stands: Array[Array] = []
var _lod := 4
var _chunks := {}
var _ranges: Array = []
var _political := false
var canopies: Dictionary = {}
var season_strip: Texture2D
var tint: Texture2D
var dimensions: Vector2


## 读取 mapitems.gfx 的树种映射；每个非空 trees.bmp 像素放置一簇原版树。
func build(root: String, trees: Image, size: Vector2, relief: RefCounted) -> void:
	dimensions = size
	var palette := Image.load_from_file(root.path_join("map/terrain/Tree_tint.bmp"))
	if palette != null:
		tint = ImageTexture.create_from_image(palette)
	var season_path := root.path_join("map/terrain/Tree_season.bmp")
	if FileAccess.file_exists(season_path):
		season_strip = ImageTexture.create_from_image(Image.load_from_file(season_path))
	var models := RegEx.new()
	models.compile('name\\s*=\\s*"mapobject_(\\d+)"\\s+file\\s*=\\s*"([^"]+)"')
<<<<<<< Updated upstream
	var definitions := FileAccess.get_file_as_string(root.path_join("interface/assets/mapitems.gfx"))
=======
	var definitions := GameSession.assets.read_content_text(root, "interface/assets/mapitems.gfx")
	var paths := {}
	for hit in models.search_all(definitions):
		paths[hit.get_string(1).to_int()] = hit.get_string(2).replace("\\", "/").simplify_path()
>>>>>>> Stashed changes
	var groups := {}
	var poses: Array[Transform3D] = []
	var roots := PackedVector2Array()
	var rng := RandomNumberGenerator.new()
	rng.seed = 14441111
	var pixels := trees.get_data()
	var w := trees.get_width()
	var h := trees.get_height()
	for i in w * h:
		var id := pixels[i]
		if id == 0:
			continue
		var cell := Vector2i(i % w, i / w)
		var interior := cell.x>0 and cell.x+1<w and i>=w and i+w<pixels.size() and pixels[i-1]!=0 and pixels[i+1]!=0 and pixels[i-w]!=0 and pixels[i+w]!=0
		var count := 2 if interior else 1
		var first := Vector2(rng.randf_range(.12,.88),rng.randf_range(.12,.88))
		for j in count:
			var offset := first if j==0 else Vector2(fposmod(first.x+.5,1.),fposmod(first.y+rng.randf_range(.32,.68),1.))
			var p := (Vector2(cell)+offset)*size/Vector2(w,h)
			if relief.is_water(p):
				continue
			var basis := Basis(Vector3.UP,rng.randf()*TAU).scaled(Vector3.ONE*rng.randf_range(.88,1.12))
<<<<<<< Updated upstream
			groups[id][chunk].append(Transform3D(basis,Vector3(p.x,relief.altitude(p),p.y)))
	for hit in models.search_all(definitions):
		var id := hit.get_string(1).to_int()
		if not groups.has(id):
			continue
		var path := root.path_join(hit.get_string(2))
		var parts := _parts(FileAccess.get_file_as_bytes(path))
=======
			var path: String = paths.get(id, "")
			if path.is_empty():
				continue
			var chunk := Vector2i(p / CHUNK)
			if not groups.has(path):
				groups[path] = {}
			if not groups[path].has(chunk):
				groups[path][chunk] = []
			groups[path][chunk].append(poses.size())
			poses.append(Transform3D(basis,Vector3(p.x,relief.altitude(p),p.y)))
			roots.append(p)
	var provinces := GameSession.session.provinces_at_roots(roots)
	for path: String in groups:
		var parts := _parts(GameSession.assets.read_content_bytes(root, path))
>>>>>>> Stashed changes
		for diffuse: String in parts:
			var lods: Array = parts[diffuse]
			var material := _material(path.get_base_dir().path_join(diffuse), path.get_base_dir().path_join(str(lods[0].normal_map)))
			if material == null:
				continue
			var meshes: Array[ArrayMesh] = []
			var model_bounds: AABB
			for record: Dictionary in lods:
				var mesh := _mesh(record, material)
				model_bounds = mesh.get_aabb() if meshes.is_empty() else model_bounds.merge(mesh.get_aabb())
				meshes.append(mesh)
			# 每种树保留原模型的全部细节档；只有最近一档才取完整网格。
			var levels: Array[ArrayMesh] = [meshes[0]]
			for level in range(1, 5):
				var index := clampi(roundi(level * (meshes.size()-1) / 4.0), mini(1, meshes.size()-1), meshes.size()-1)
				levels.append(meshes[index])
			var sway := maxf(absf(model_bounds.position.y),absf(model_bounds.end.y))*.25*1.12 + 4.
			for chunk: Vector2i in groups[path]:
				var indices: Array = groups[path][chunk]
				var members := {}
				var batch := MultiMesh.new()
				batch.transform_format = MultiMesh.TRANSFORM_3D
				batch.mesh = levels[_lod]
				batch.instance_count = indices.size()
				var bounds: AABB = poses[indices[0]] * model_bounds
				for j in indices.size():
					var index: int = indices[j]
					var pose := poses[index]
					members[provinces[index]] = true
					batch.set_instance_transform(j, pose)
					bounds = bounds.merge(pose * model_bounds)
				batch.custom_aabb = AABB(bounds.position-Vector3.UP*sway,bounds.size+Vector3.UP*2.*sway)
				if not _chunks.has(chunk): _chunks[chunk] = []
				_chunks[chunk].append(batches.size())
				batches.append(batch)
				_provinces.append(PackedInt32Array(members.keys()))
				_models.append(levels)
	_hidden.resize(batches.size())


func attach(parent: Node3D) -> void:
	var stands: Array[MultiMeshInstance3D] = []
	for i in batches.size():
		var stand := MultiMeshInstance3D.new()
		stand.multimesh = batches[i]
		stand.visible = _hidden[i] == 0
		stand.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		parent.add_child(stand)
		stands.append(stand)
	_stands.append(stands)
	parent.tree_exiting.connect(_stands.erase.bind(stands), CONNECT_ONE_SHOT)


## ratio 是当前缩放相对最大缩放的比例；平移和同档位内的滚轮动画不改模型。
func set_zoom(ratio: float, bounds := Rect2(), wrap := 0.) -> void:
	var level := 4
	if ratio >= 0.86:
		level = 0
	elif ratio >= 0.55:
		level = 1
	elif ratio >= 0.31:
		level = 2
	elif ratio >= 0.15:
		level = 3
	var ranges := []
	var domain := Rect2(Vector2.ZERO,dimensions)
	for shift: float in [0.,wrap]:
		var area := Rect2(bounds.position-Vector2(shift,0),bounds.size).intersection(domain) if bounds.has_area() else domain
		if not area.has_area(): continue
		var start := Vector2i((area.position/CHUNK).floor())
		var region := Rect2i(start,Vector2i((area.end/CHUNK).ceil())-start)
		if region not in ranges: ranges.append(region)
	if level == _lod and ranges == _ranges:
		return
	var previous := _ranges if level == _lod else []
	_ranges = ranges
	_lod = level
	for region: Rect2i in ranges:
		for y in range(region.position.y,region.end.y):
			for x in range(region.position.x,region.end.x):
				var cell := Vector2i(x,y)
				if (previous.size()>0 and previous[0].has_point(cell)) or (previous.size()>1 and previous[1].has_point(cell)): continue
				for i: int in _chunks.get(cell,[]):
					if _hidden[i] == 0: _apply_lod(i)


func _apply_lod(index: int) -> void:
	var mesh: ArrayMesh = _models[index][_lod]
	if batches[index].mesh != mesh:
		batches[index].mesh = mesh


func set_political(political: bool) -> void:
	if political == _political:
		return
	_political = political
	for mat: ShaderMaterial in canopies.values():
		mat.set_shader_parameter("political", political)
	if political:
		refresh_ownership()
	else:
		_fill_mask.clear()
		for i in batches.size():
			_set_hidden(i, false)


## 政治图跳过树根全部落在填色省份内的整批；边缘混合批继续用着色器逐树裁切。
func refresh_ownership() -> void:
	if not _political:
		return
	var mask := GameSession.session.forest_fill_mask()
	if mask == _fill_mask:
		return
	_fill_mask = mask
	for i in batches.size():
		var covered := true
		for id in _provinces[i]:
			if id >= mask.size() or mask[id] == 0:
				covered = false
				break
		_set_hidden(i, covered)


func _set_hidden(index: int, hidden: bool) -> void:
	if _hidden[index] == int(hidden):
		return
	_hidden[index] = int(hidden)
	if not hidden:
		_apply_lod(index)
	for copy: Array in _stands:
		copy[index].visible = not hidden


func _material(path: String, normal_path: String) -> ShaderMaterial:
	if canopies.has(path):
		return canopies[path]
	var image := Image.new()
	if image.load_dds_from_buffer(FileAccess.get_file_as_bytes(path)) != OK:
		push_warning("树冠贴图读取失败：" + path)
		return null
	var mat := ShaderMaterial.new()
	mat.shader = CANOPY
	mat.set_shader_parameter("leaves", ImageTexture.create_from_image(image))
	var normal := Image.new()
	if normal.load_dds_from_buffer(FileAccess.get_file_as_bytes(normal_path)) == OK:
		mat.set_shader_parameter("leaf_normal", ImageTexture.create_from_image(normal))
	mat.set_shader_parameter("tree_tint", tint)
	mat.set_shader_parameter("tree_seasons",season_strip)
	mat.set_shader_parameter("tree_seasons_ready",season_strip != null)
	mat.set_shader_parameter("ground", GameSession.renderer.get_surface_details().height_coast)
	mat.set_shader_parameter("terrain_color", GameSession.renderer.get_terrain_color_texture())
	mat.set_shader_parameter("province_ids",GameSession.renderer.get_map_texture())
	mat.set_shader_parameter("ownership", GameSession.renderer.get_owner_texture())
	mat.set_shader_parameter("dimensions", dimensions)
	canopies[path] = mat
	return mat


## 从 PDX 二进制网格的各个 mesh 节读取几何、UV 和 diffuse 材质名，按材质保留 LOD 顺序。
static func _parts(bytes: PackedByteArray, full_detail_only := false) -> Dictionary:
	var parts := {}
	var records: Array[Dictionary] = []
	var current: Dictionary
	var included := true
	for row in preload("res://scenes/map/pdx_sections.gd").read(bytes,["p","n","u0","u1","ta","tri","diff","spec"]):
		if row.level <= 3:
			current = {}
		if row.level == 2:
			var shape := str(row.name).to_lower()
			included = not full_detail_only or not ("lod" in shape and not "lod0" in shape)
		if included and row.level == 3 and row.name == "mesh":
			current = row.fields
			records.append(current)
		elif row.level == 4 and row.name == "material" and not current.is_empty():
			current.merge(row.fields)
	for record in records:
		if record.has("diff") and record.has("tri"):
			var key: String = record.diff
			if not parts.has(key):
				parts[key] = []
			parts[key].append(record)
	return parts


static func _mesh(record: Dictionary, mat: Material, mirror_z := false) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, _mesh_arrays(record,mirror_z))
	mesh.surface_set_material(0, mat)
	return mesh


static func _mesh_arrays(record: Dictionary, mirror_z: bool) -> Array:
	var p: PackedFloat32Array = record.p.to_float32_array()
	var n: PackedFloat32Array = record.n.to_float32_array()
	var t: PackedFloat32Array = record.u0.to_float32_array()
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var shades := PackedVector2Array()
	var shade: PackedFloat32Array = record.get("u1",PackedByteArray()).to_float32_array()
	for i in range(0, p.size(), 3):
		vertices.append(Vector3(p[i], p[i+1], p[i+2] * (-1.0 if mirror_z else 1.0)))
		normals.append(Vector3(n[i], n[i+1], n[i+2] * (-1.0 if mirror_z else 1.0)))
	for i in range(0, t.size(), 2):
		uvs.append(Vector2(t[i], t[i+1]))
		if not shade.is_empty():
			shades.append(Vector2(shade[i], shade[i+1]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	if not shades.is_empty():
		arrays[Mesh.ARRAY_TEX_UV2] = shades
	if record.has("ta"):
		var tangents: PackedFloat32Array = record.ta.to_float32_array()
		if mirror_z:
			for i in range(0,tangents.size(),4):
				tangents[i+2] *= -1.
				tangents[i+3] *= -1.
		arrays[Mesh.ARRAY_TANGENT] = tangents
	var indices: PackedInt32Array = record.tri.to_int32_array()
	# PDX 正面为逆时针；镜像 Z 后已是 Godot 的顺时针，再交换顶点会把受光的屋顶当成背面。
	arrays[Mesh.ARRAY_INDEX] = indices
	return arrays


## 使用 ambient_object.txt 的摆位批量绘制南北框架，跨经线副本共享网格。
static func build_frames(root: String, dimensions: Vector2) -> Array[MultiMesh]:
	var frames: Array[MultiMesh] = []
	var pattern := RegEx.new()
	var type_pattern := RegEx.new()
	type_pattern.compile(r'(?m)^\s*type\s*=\s*"([^"]+)"')
	pattern.compile(r'hidden_on_start\s*=\s*no\s*position\s*=\s*\{\s*([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)')
	var objects := FileAccess.get_file_as_string(root.path_join("map/ambient_object.txt"))
	var types := type_pattern.search_all(objects)
	var groups := {}
	for i in types.size():
		var model := types[i].get_string(1).trim_suffix("_entity")
		if not (model.begins_with("frame_top_") or model.begins_with("frame_bottom_")):
			continue
		var end := types[i+1].get_start() if i+1 < types.size() else objects.length()
		groups[model] = []
		for hit in pattern.search_all(objects, types[i].get_end(),end):
			var x := fposmod(hit.get_string(1).to_float(),dimensions.x)
			var point := Vector3(x,hit.get_string(2).to_float()-18.74,dimensions.y-hit.get_string(3).to_float())
			if point not in groups[model]:
				groups[model].append(point)
<<<<<<< Updated upstream
	var folder := root.path_join("gfx/models/Mapitems")
	var surfaces := {}
=======
	var relative_folder := "gfx/models/Mapitems"
	var surfaces := preload("res://scenes/map/model_materials.gd").new(root)
>>>>>>> Stashed changes
	for model: String in groups:
		var parts := _parts(FileAccess.get_file_as_bytes(folder.path_join(model+".mesh")))
		for diffuse: String in parts:
<<<<<<< Updated upstream
			if not surfaces.has(diffuse):
				var material := ShaderMaterial.new()
				material.shader = preload("res://scenes/map/frame.gdshader")
				material.set_shader_parameter("wood_or_gold", GameSession.assets.load_texture(folder.path_join(diffuse)))
				var spec := diffuse.to_lower().replace("_diffuse","_spec")
				if FileAccess.file_exists(folder.path_join(spec)):
					material.set_shader_parameter("surface_spec", GameSession.assets.load_texture(folder.path_join(spec)))
				material.set_shader_parameter("metal",diffuse.contains("metal"))
				surfaces[diffuse] = material
=======
>>>>>>> Stashed changes
			for record: Dictionary in parts[diffuse]:
				var material: ShaderMaterial = surfaces.for_surface(relative_folder,record,null)
				var batch := MultiMesh.new()
				batch.transform_format = MultiMesh.TRANSFORM_3D
				batch.mesh = _mesh(record,material,true)
				batch.instance_count = groups[model].size()
				for i in batch.instance_count:
					batch.set_instance_transform(i,Transform3D(Basis.IDENTITY,groups[model][i]))
				frames.append(batch)
	return frames
