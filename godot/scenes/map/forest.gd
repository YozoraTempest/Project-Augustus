# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const CANOPY := preload("res://scenes/map/forest.gdshader")
const CHUNK := 256
var batches: Array[MultiMesh] = []
var variants: Dictionary = {}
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
	var definitions := FileAccess.get_file_as_string(root.path_join("interface/assets/mapitems.gfx"))
	var groups := {}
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
			var chunk := Vector2i(p / CHUNK)
			if not groups.has(id):
				groups[id] = {}
			if not groups[id].has(chunk):
				groups[id][chunk] = []
			var basis := Basis(Vector3.UP,rng.randf()*TAU).scaled(Vector3.ONE*rng.randf_range(.88,1.12))
			groups[id][chunk].append(Transform3D(basis,Vector3(p.x,relief.altitude(p),p.y)))
	for hit in models.search_all(definitions):
		var id := hit.get_string(1).to_int()
		if not groups.has(id):
			continue
		var path := root.path_join(hit.get_string(2))
		var parts := _parts(FileAccess.get_file_as_bytes(path))
		for diffuse: String in parts:
			var lods: Array = parts[diffuse]
			var material := _material(path.get_base_dir().path_join(diffuse), path.get_base_dir().path_join(str(lods[0].normal_map)))
			if material == null:
				continue
			var near_mesh := _mesh(lods[0], material)
			var far_mesh := _mesh(lods[clampi(lods.size() - 2, 0, 2)], material)
			for chunk: Vector2i in groups[id]:
				var transforms: Array = groups[id][chunk]
				var batch := MultiMesh.new()
				batch.transform_format = MultiMesh.TRANSFORM_3D
				batch.mesh = far_mesh
				batch.instance_count = transforms.size()
				for j in transforms.size():
					batch.set_instance_transform(j, transforms[j])
				batch.custom_aabb = AABB(Vector3(chunk.x * CHUNK - 8, -2, chunk.y * CHUNK - 8), Vector3(CHUNK + 16, 104, CHUNK + 16))
				batches.append(batch)
				variants[batch] = [far_mesh, near_mesh]


func attach(parent: Node3D) -> void:
	for batch in batches:
		var stand := MultiMeshInstance3D.new()
		stand.multimesh = batch
		stand.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		parent.add_child(stand)


func set_close(close: bool) -> void:
	for batch in batches:
		batch.mesh = variants[batch][int(close)]


func set_political(political: bool) -> void:
	for mat: ShaderMaterial in canopies.values():
		mat.set_shader_parameter("political", political)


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
static func _parts(bytes: PackedByteArray) -> Dictionary:
	var parts := {}
	var records: Array[Dictionary] = []
	if bytes.slice(0, 4).get_string_from_ascii() != "@@b@":
		return parts
	var at := 4
	while at < bytes.size():
		if bytes[at] == 91:
			var end := bytes.find(0, at)
			if end < 0:
				break
			if bytes.slice(at, end).get_string_from_ascii() == "[[[mesh":
				records.append({})
			at = end + 1
		elif bytes[at] == 33:
			var n := int(bytes[at + 1])
			var key := bytes.slice(at + 2, at + n + 2).get_string_from_ascii()
			var kind := int(bytes[at + 2 + n])
			var count := int(bytes.decode_u32(at + 3 + n))
			at += 7 + n
			if kind == 115:
				for k in count:
					var length := int(bytes.decode_u32(at))
					at += 4
					if key in ["diff", "n"] and not records.is_empty():
						records.back()["normal_map" if key == "n" else key] = bytes.slice(at, at + length - int(length > 0 and bytes[at + length - 1] == 0)).get_string_from_ascii()
					at += length
			else:
				var end := at + 4 * count
				if not records.is_empty() and key in ["p", "n", "u0", "u1", "ta", "tri"]:
					records.back()[key] = bytes.slice(at, end)
				at = end
		else:
			break
	for record in records:
		if record.has("diff") and record.has("tri"):
			var key: String = record.diff
			if not parts.has(key):
				parts[key] = []
			parts[key].append(record)
	return parts


static func _mesh(record: Dictionary, mat: Material, mirror_z := false) -> ArrayMesh:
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
	if mirror_z:
		for i in range(0,indices.size(),3):
			var swap := indices[i]
			indices[i] = indices[i+1]
			indices[i+1] = swap
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	mesh.surface_set_material(0, mat)
	return mesh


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
	var folder := root.path_join("gfx/models/Mapitems")
	var surfaces := {}
	for model: String in groups:
		var parts := _parts(FileAccess.get_file_as_bytes(folder.path_join(model+".mesh")))
		for diffuse: String in parts:
			if not surfaces.has(diffuse):
				var material := ShaderMaterial.new()
				material.shader = preload("res://scenes/map/frame.gdshader")
				material.set_shader_parameter("wood_or_gold", GameSession.assets.load_texture(folder.path_join(diffuse)))
				var spec := diffuse.to_lower().replace("_diffuse","_spec")
				if FileAccess.file_exists(folder.path_join(spec)):
					material.set_shader_parameter("surface_spec", GameSession.assets.load_texture(folder.path_join(spec)))
				material.set_shader_parameter("metal",diffuse.contains("metal"))
				surfaces[diffuse] = material
			for record: Dictionary in parts[diffuse]:
				var batch := MultiMesh.new()
				batch.transform_format = MultiMesh.TRANSFORM_3D
				batch.mesh = _mesh(record,surfaces[diffuse],true)
				batch.instance_count = groups[model].size()
				for i in batch.instance_count:
					batch.set_instance_transform(i,Transform3D(Basis.IDENTITY,groups[model][i]))
				frames.append(batch)
	return frames
