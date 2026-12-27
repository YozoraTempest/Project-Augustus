# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const PDX := preload("res://scenes/map/pdx_sections.gd")
const Geometry := preload("res://scenes/map/forest.gd")
const MODEL_FX := preload("res://scenes/map/model_fx.gd")
const Surface := preload("res://scenes/map/soldier_surface.gdshader")
const Cutout := preload("res://scenes/map/soldier_cutout.gdshader")
const MIRROR := Basis(Vector3.RIGHT,Vector3.UP,Vector3.FORWARD)
const HAND_NAMES := {"attack_L_hand":"Left_hand_node", "attack_R_hand":"Right_hand_node"}
const MAPS := {"diffuse":"diff", "normal":"normal_map", "specular":"spec"}

var _read: Callable
var _programs: Dictionary
var _models := {}
var _clips := {}
var _textures := {}
var _materials := {}
var _model_jobs := {}
var _texture_jobs := {}
var _clip_jobs := {}


func _init(reader: Callable) -> void:
	_read = reader
	_programs = MODEL_FX.programs(GameSession.game_directory,GameSession.assets)


## 在对局载入时编译舰船、旗帜和兵模的常用材质。滚轮首次拉近时复用同一批 Shader。
func prepare_surfaces(camera: Camera3D) -> void:
	var basic: Array[Shader] = []
	var atlas: Array[Shader] = []
	for tag: String in ["PdxMeshColor", "PdxMeshTextureAtlas", "PdxMeshStandard"]:
		var group := atlas if tag == "PdxMeshTextureAtlas" else basic
		for skinned: bool in [false, true]:
			var effect := MODEL_FX.mesh_effect(_programs, tag, skinned)
			if not effect.is_empty():
				var shader := MODEL_FX.with_mesh(Cutout if effect.blend else Surface, effect)
				if shader not in group:
					group.append(shader)
	MODEL_FX.prepare_pipelines(camera, basic, atlas, false)


static func _vec(data: PackedFloat32Array, i: int) -> Vector3:
	return Vector3(data[i],data[i+1],data[i+2])


static func _rotation(data: PackedFloat32Array, i: int) -> Quaternion:
	return Quaternion(-data[i],-data[i+1],data[i+2],data[i+3]).normalized()


## 从原版形状读取几何、反向绑定矩阵和挂点。网格与蒙皮由同型号的军队共享。
static func _decode_model(bytes: PackedByteArray, output: Array) -> void:
	var result := {"surfaces":[],"bones":{},"sockets":{},"hit_boxes":{}}
	var current := {}
	var section := ""
	var include_shape := true
	var shape_surface_begin := 0
	for row in PDX.read(bytes,["p","n","u0","u1","ta","tri","shader","diff","spec","tx","ix","pa","w","q"]):
		var f: Dictionary = row.fields
		if row.level == 1 or (row.level == 3 and section != "locator"):
			section = row.name
		if row.level == 2 and section != "locator":
			var shape := str(row.name).to_lower()
			include_shape = not ("lod" in shape and not "lod0" in shape)
			shape_surface_begin = result.surfaces.size()
		if section == "locator" and row.level == 2 and f.has("p") and f.has("q"):
			var p := MIRROR * _vec(f.p.to_float32_array(),0)
			var q := _rotation(f.q.to_float32_array(),0)
			result.sockets[row.name] = [f.get("pa",""),Transform3D(Basis(q),p)]
		elif section == "skeleton" and include_shape and result.surfaces.size() > shape_surface_begin and row.level == 4 and f.has("ix") and f.has("tx"):
			var data: PackedFloat32Array = f.tx.to_float32_array()
			var inverse := Transform3D(MIRROR*Basis(_vec(data,0),_vec(data,3),_vec(data,6))*MIRROR,MIRROR*_vec(data,9))
			if is_zero_approx(inverse.basis.determinant()): inverse = Transform3D.IDENTITY
			var id: int = f.ix.decode_s32(0)
			result.bones[id] = {"name":row.name,"parent":f.pa.decode_s32(0) if f.has("pa") else -1,"inverse":inverse}
		elif section == "mesh" and include_shape:
			if row.level == 3:
				current = f.duplicate()
				result.surfaces.append(current)
			elif row.level == 4:
				if f.get("shader", "") == "Collision":
					# 原版按材质识别碰撞几何；它的骨架复用编号，不参与可见网格蒙皮。
					result.surfaces.pop_back()
					current = {}
				else:
					current.merge(f)
	var bones: Dictionary = result.bones
	var ids := bones.keys()
	ids.sort()
	result.bone_ids = ids
	result.bone_names = ids.map(func(id): return bones[id].name)
	result.bone_bindings = _bone_bindings(result.bone_names)
	for id: int in ids:
		var bone: Dictionary = bones[id]
		var inverse: Transform3D = bone.inverse
		var rest := inverse.affine_inverse()
		bone.rest = bones[bone.parent].inverse * rest if bone.parent >= 0 else rest
	var geometry := []
	# 材质索引对应原版网格表面，空表面不进入 Godot 网格。
	result.surfaces = result.surfaces.filter(func(s): return s.has("p") and s.has("n") and s.has("u0") and s.has("tri"))
	for record: Dictionary in result.surfaces:
		var arrays := Geometry._mesh_arrays(record,true)
		record.skinned = record.has("w")
		if record.has("w") and not bones.is_empty():
			var weights: PackedFloat32Array = record.w.to_float32_array()
			var indices: PackedInt32Array = record.ix.to_int32_array()
			for i in indices.size():
				if indices[i]<0: indices[i]=0
			arrays[Mesh.ARRAY_BONES] = indices
			arrays[Mesh.ARRAY_WEIGHTS] = weights
		_hit_boxes(result.hit_boxes,arrays)
		geometry.append(arrays)
		for field in record.keys():
			if field not in ["diff","normal_map","spec","shader","ta","u1","skinned"]: record.erase(field)
		if record.has("ta"): record.ta = true
		if record.has("u1"): record.u1 = true
	output.append(result)
	output.append(geometry)


func _prepare_model(path: String, deadline: int) -> bool:
	if _models.has(path): return true
	if Time.get_ticks_usec() >= deadline: return false
	if not _model_jobs.has(path):
		var output := []
		var bytes: PackedByteArray = _read.call(path)
		var task := WorkerThreadPool.add_task(_decode_model.bind(bytes,output),false,"Soldier model")
		_model_jobs[path] = [task,output]
		return false
	var job: Array = _model_jobs[path]
	if not WorkerThreadPool.is_task_completed(job[0]): return false
	WorkerThreadPool.wait_for_task_completion(job[0])
	_store_model(path,job[1])
	_model_jobs.erase(path)
	return true


func _store_model(path: String, decoded: Array) -> void:
	var result: Dictionary = decoded[0]
	var mesh := ArrayMesh.new()
	for arrays: Array in decoded[1]:
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,arrays)
	var skin := Skin.new()
	var bones: Dictionary = result.bones
	for id: int in result.bone_ids:
		skin.add_bind(id,bones[id].inverse)
	result.mesh = mesh
	result.skin = skin
	_models[path] = result


## 从参与蒙皮的真实顶点统计各骨骼包围盒，框选时只需投影骨骼包围盒。
static func _hit_boxes(boxes: Dictionary, arrays: Array) -> void:
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	if arrays[Mesh.ARRAY_BONES]==null:
		for point in vertices:
			boxes[-1] = boxes[-1].expand(point) if boxes.has(-1) else AABB(point,Vector3.ZERO)
		return
	var indices: PackedInt32Array = arrays[Mesh.ARRAY_BONES]
	var weights: PackedFloat32Array = arrays[Mesh.ARRAY_WEIGHTS]
	for i in vertices.size():
		var point := vertices[i]
		for j in range(i*4,i*4+4):
			if weights[j]<=.0001: continue
			var bone := indices[j]
			boxes[bone] = boxes[bone].expand(point) if boxes.has(bone) else AABB(point,Vector3.ZERO)


static func _decode_texture(path: String, bytes: PackedByteArray, output: Array) -> void:
	var image := Image.new()
	if not bytes.is_empty():
		var tga := path.get_extension().to_lower()=="tga"
		if not tga and bytes.size() >= 128:
			var levels := bytes.decode_u32(28)
			var extent := maxi(bytes.decode_u32(12),bytes.decode_u32(16))
			# 部分原版 DDS 的缩略层只做到 64×64。Godot 要求整链，改从完整首层生成。
			if levels > 1 and (extent >> (levels-1)) > 1:
				bytes.encode_u32(28,1)
				bytes.encode_u32(8,bytes.decode_u32(8) & ~0x20000)
				bytes.encode_u32(108,bytes.decode_u32(108) & ~0x400008)
		var error := image.load_tga_from_buffer(bytes) if tga else image.load_dds_from_buffer(bytes)
		if error == OK and not image.is_empty():
			if not image.has_mipmaps() and maxi(image.get_width(),image.get_height())>1:
				if image.is_compressed(): image.decompress()
				image.generate_mipmaps()
			output.append(image)


func _prepare_texture(path: String, deadline: int) -> bool:
	if _textures.has(path): return true
	if Time.get_ticks_usec() >= deadline: return false
	if not _texture_jobs.has(path):
		var bytes: PackedByteArray = _read.call(path)
		if bytes.is_empty():
			_textures[path] = null
			return true
		var output := []
		var task := WorkerThreadPool.add_task(_decode_texture.bind(path,bytes,output),false,"Soldier texture")
		_texture_jobs[path] = [task,output]
		return false
	var job: Array = _texture_jobs[path]
	if not WorkerThreadPool.is_task_completed(job[0]): return false
	WorkerThreadPool.wait_for_task_completion(job[0])
	_textures[path] = null if job[1].is_empty() else ImageTexture.create_from_image(job[1][0])
	_texture_jobs.erase(path)
	return true


func _surface_paths(folder: String, name: String) -> PackedStringArray:
	if name.is_empty() or name.to_lower() in ["nonormal.dds","nospec.dds"]: return []
	if name.contains("/"): return [name]
	var primary := folder.path_join(name)
	if folder == "gfx/models/Units": return [primary]
	return [primary,"gfx/models/Units".path_join(name)]


func _surface_texture(folder: String, name: String) -> Texture2D:
	for path: String in _surface_paths(folder,name):
		var texture: Texture2D = _textures.get(path)
		if texture != null: return texture
	return null


func _surface_names(record: Dictionary, overrides: Dictionary) -> Dictionary:
	var names := {}
	for field: String in MAPS:
		names[field] = str(overrides.get(field,record.get(MAPS[field],""))).replace(String.chr(92),"/")
	return names


func _surface_overrides(spec: Dictionary) -> Dictionary:
	var overrides := {}
	for surface: Dictionary in spec.get("materials",[]): overrides[int(surface.index)] = surface
	return overrides


## 只为当前可见的兵模准备资源；后台解码，主线程按帧预算读取和上传。
func prepare(spec: Dictionary, flag: String, deadline: int, state := "") -> bool:
	var path: String = spec.get("mesh","")
	if path.is_empty(): return true
	if not _prepare_model(path,deadline): return false
	var data: Dictionary = _models[path]
	if data.surfaces.is_empty(): return true
	var ready := true
	if not state.is_empty() and not data.bone_names.is_empty():
		var animations: Dictionary = spec.get("animations", {})
		var clip: String = animations.get(_state_name(animations, state), "")
		if not clip.is_empty() and not _prepare_clip(clip, data.bone_names, data.bone_bindings, deadline):
			ready = false
	for child: Dictionary in spec.get("attachments",[]):
		if not prepare(child,flag,deadline,state): ready = false
	var folder := path.get_base_dir()
	var overrides := _surface_overrides(spec)
	for i in data.surfaces.size():
		var record: Dictionary = data.surfaces[i]
		var names := _surface_names(record,overrides.get(i,{}))
		for field: String in MAPS:
			if field == "normal" and not record.has("ta"): continue
			for texture: String in _surface_paths(folder,names[field]):
				if not _prepare_texture(texture,deadline):
					ready = false
					break
				if _textures[texture] != null: break
		if "TextureAtlas" in record.get("shader","") and not flag.is_empty() and record.has("u1"):
			if not _prepare_texture(flag,deadline): ready = false
	return ready


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for jobs: Dictionary in [_model_jobs,_texture_jobs,_clip_jobs]:
			for job: Array in jobs.values():
				WorkerThreadPool.wait_for_task_completion(job[0])


func _material(path: String, record: Dictionary, overrides: Dictionary, flag: String) -> Material:
	var names := _surface_names(record,overrides)
	var shader := str(record.get("shader",""))
	var atlas := "TextureAtlas" in shader and not flag.is_empty() and record.has("u1")
	var folder := path.get_base_dir()
	var key := [folder,names.diffuse,names.normal,names.specular,shader,record.has("ta"),flag if atlas else ""]
	if not _materials.has(key):
		var mat := ShaderMaterial.new()
		var effect := MODEL_FX.mesh_effect(_programs,shader,record.skinned)
		var alpha: bool = effect.get("blend","AlphaBlend" in shader)
		mat.shader = MODEL_FX.with_mesh(Cutout if alpha else Surface,effect)
		if not effect.is_empty():
			mat.set_shader_parameter("pdx_light_direction",_programs.light_direction)
		mat.set_shader_parameter("diffuse_map",_surface_texture(folder,names.diffuse))
		var normal := _surface_texture(folder,names.normal) if record.has("ta") else null
		var spec := _surface_texture(folder,names.specular)
		if normal != null: mat.set_shader_parameter("normal_map",normal)
		if spec != null: mat.set_shader_parameter("spec_map",spec)
		mat.set_shader_parameter("has_normal",normal!=null)
		mat.set_shader_parameter("has_spec",spec!=null)
		mat.set_shader_parameter("uniform_colors","Color" in shader)
		if atlas:
			var banner: Texture2D = _textures[flag]
			if banner != null:
				mat.set_shader_parameter("flag_map",banner)
				mat.set_shader_parameter("flag_atlas",true)
		_materials[key] = mat
	return _materials[key]


## 原版船帆常带 Maya 命名空间。保留完整层级，但转义 Godot 骨骼路径分隔符。
static func _bone_name(source: String) -> String:
	return source.replace(":", "_").replace("/", "_")


static func _local_bone_name(source: String) -> String:
	return source.get_slice(":", source.get_slice_count(":") - 1)


## 动作、模型与挂点可以来自不同的 Maya 场景；完整名称优先，同名短骨骼不猜。
static func _bone_bindings(names: Array) -> Dictionary:
	var bindings := {}
	for name: String in names:
		var local := _local_bone_name(name)
		bindings[local] = "" if bindings.has(local) else name
	for name: String in names:
		bindings[name] = name
	return bindings


static func _resolve_bone(source: String, bindings: Dictionary) -> String:
	if bindings.has(source): return bindings[source]
	var local := _local_bone_name(source)
	return bindings.get(local, bindings.get(HAND_NAMES.get(local, ""), ""))


static func _track(clip: Animation, bone: String, kind: Animation.TrackType) -> int:
	var index := clip.add_track(kind)
	clip.track_set_path(index,NodePath("Rig:"+_bone_name(bone)))
	return index


func _prepare_clip(path: String, names: Array, bindings: Dictionary, deadline: int) -> bool:
	var key := [path, names]
	if _clips.has(key): return true
	if Time.get_ticks_usec() >= deadline: return false
	if not _clip_jobs.has(key):
		var output := []
		var bytes: PackedByteArray = _read.call(path)
		var task := WorkerThreadPool.add_task(func(): output.append(_decode_clip(bytes, bindings)), false, "Unit animation")
		_clip_jobs[key] = [task, output]
		return false
	var job: Array = _clip_jobs[key]
	if not WorkerThreadPool.is_task_completed(job[0]): return false
	WorkerThreadPool.wait_for_task_completion(job[0])
	_clips[key] = job[1][0]
	_clip_jobs.erase(key)
	return true


func _clip(path: String, names: Array, bindings: Dictionary) -> Animation:
	var key := [path,names]
	if not _clips.has(key):
		_clips[key] = _decode_clip(_read.call(path), bindings)
	return _clips[key]


## 将原版逐帧位置、旋转、缩放转为 Godot 骨骼轨道。等长旋转插值交给 AnimationPlayer。
static func _decode_clip(bytes: PackedByteArray, bindings: Dictionary) -> Animation:
	var frames := 0
	var fps := 0.
	var channels := []
	var samples := {}
	for row in PDX.read(bytes,["sa","fps","t","q","s"]):
		var f: Dictionary = row.fields
		if row.name == "info":
			frames = f.sa.decode_s32(0)
			fps = f.fps.decode_float(0)
		elif row.name == "samples":
			for field in f: samples[field] = f[field].to_float32_array()
		elif row.level == 2:
			channels.append([_resolve_bone(row.name, bindings), f])
	if frames <= 0 or fps <= 0.:
		return null
	var clip := Animation.new()
	clip.length = frames/fps
	clip.loop_mode = Animation.LOOP_LINEAR
	var offsets := {"t":0,"q":0,"s":0}
	for entry: Array in channels:
		var bone: String = entry[0]
		var f: Dictionary = entry[1]
		var channel: String = f.get("sa","")
		for field: String in ["t","q","s"]:
			var stride := 3 if field=="t" else (4 if field=="q" else 1)
			var animated := field in channel
			var offset: int = offsets[field]
			if animated: offsets[field] += stride
			if bone.is_empty() or not f.has(field): continue
			var kind := Animation.TYPE_POSITION_3D if field=="t" else (Animation.TYPE_ROTATION_3D if field=="q" else Animation.TYPE_SCALE_3D)
			var index := _track(clip,bone,kind)
			var data: PackedFloat32Array = samples.get(field,PackedFloat32Array()) if animated else f[field].to_float32_array()
			var step := 0
			if animated:
				step = data.size()/frames
			for frame in (frames if animated else 1):
				var i := offset+frame*step if animated else 0
				if i+stride>data.size(): break
				if field=="t": clip.position_track_insert_key(index,frame/fps,MIRROR*_vec(data,i))
				elif field=="q": clip.rotation_track_insert_key(index,frame/fps,_rotation(data,i))
				else: clip.scale_track_insert_key(index,frame/fps,Vector3.ONE*data[i])
	return clip if clip.get_track_count() > 0 else null


func create(spec: Dictionary, selection_surfaces: Array[ShaderMaterial] = []) -> Node3D:
	var root := Node3D.new()
	var pieces: Array[Dictionary] = []
	var hit_pieces: Array[Array] = []
	if not _piece(root,spec,1.,spec.get("colors",[]),spec.get("flag",""),pieces,hit_pieces,selection_surfaces):
		root.free()
		return null
	root.set_meta("pieces",pieces)
	root.set_meta("hit_pieces",hit_pieces)
	return root


func _piece(parent: Node3D, spec: Dictionary, parent_scale: float, colors: Array, flag: String, pieces: Array[Dictionary], hit_pieces: Array[Array], selection_surfaces: Array[ShaderMaterial] = []) -> bool:
	var path: String = spec.get("mesh","")
	if path.is_empty(): return false
	var data: Dictionary = _models[path]
	if data.surfaces.is_empty(): return false
	var root := Node3D.new()
	var scale_factor := float(spec.get("scale",parent_scale))
	root.scale = Vector3.ONE*scale_factor/parent_scale
	parent.add_child(root)
	var mesh := MeshInstance3D.new()
	mesh.mesh = data.mesh
	mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_DOUBLE_SIDED
	# 动作会把武器和手脚带出静止姿势的 AABB。
	mesh.extra_cull_margin = 3.
	var overrides := _surface_overrides(spec)
	for i in data.surfaces.size():
		var material := _material(path,data.surfaces[i],overrides.get(i,{}),flag) if selection_surfaces.is_empty() else selection_surfaces[i]
		mesh.set_surface_override_material(i,material)
	for i in mini(colors.size(),3):
		mesh.set_instance_shader_parameter(["primary_color","secondary_color","tertiary_color"][i],colors[i])
	root.add_child(mesh)
	var rig := Skeleton3D.new()
	rig.name = "Rig"
	root.add_child(rig)
	var bone_ids: Array = data.bone_ids
	var names: Array = data.bone_names
	var bindings: Dictionary = data.bone_bindings
	for id: int in bone_ids:
		var bone: Dictionary = data.bones[id]
		rig.add_bone(_bone_name(bone.name))
	for id: int in bone_ids:
		var bone: Dictionary = data.bones[id]
		if bone.parent>=0:
			rig.set_bone_parent(id,bone.parent)
		rig.set_bone_rest(id,bone.rest)
	rig.reset_bone_poses()
	hit_pieces.append([mesh,rig,data.hit_boxes,data.skin])
	if not bone_ids.is_empty():
		mesh.skin = data.skin
		mesh.skeleton = NodePath("../Rig")
	var animations: Dictionary = spec.get("animations",{})
	if not animations.is_empty() and not names.is_empty():
		var player := AnimationPlayer.new()
		root.add_child(player)
		player.add_animation_library("",AnimationLibrary.new())
		pieces.append({"player":player,"animations":animations,"bones":names,"bindings":bindings})
	for child: Dictionary in spec.get("attachments",[]):
		var node: String = child.get("node","")
		var socket: Array = data.sockets.get(node,[node,Transform3D.IDENTITY])
		var bone := _resolve_bone(socket[0], bindings)
		var mount: Node3D
		if not bone.is_empty():
			var joint := BoneAttachment3D.new()
			joint.bone_name = _bone_name(bone)
			rig.add_child(joint)
			mount = Node3D.new()
			joint.add_child(mount)
		elif node.is_empty() or data.sockets.has(node):
			mount = Node3D.new()
			root.add_child(mount)
		else:
			continue
		mount.transform = socket[1]
		_piece(mount,child,scale_factor,colors,flag,pieces,hit_pieces)
	return true


## 选中环与兵模共用骨骼和动画解码，使用自己的材质与遮挡规则。
func create_selection(model: Dictionary, material_for: Callable) -> Node3D:
	var path: String = model.get("mesh","")
	var idle: String = model.get("idle","")
	if path.is_empty() or idle.is_empty():
		return null
	var output := []
	_decode_model(_read.call(path),output)
	var data: Dictionary = output[0]
	if data.surfaces.is_empty() or data.bones.is_empty():
		return null
	var materials: Array[ShaderMaterial] = []
	for record: Dictionary in data.surfaces:
		var material: ShaderMaterial = material_for.call(path.get_base_dir(),record)
		if material == null:
			return null
		materials.append(material)
	_store_model(path,output)
	var ring := create({"mesh":path,"scale":model.scale,"animations":{"idle":idle}},materials)
	var pieces: Array[Dictionary] = ring.get_meta("pieces")
	var piece: Dictionary = pieces[0]
	if _clip(idle,piece.bones,piece.bindings) == null:
		ring.free()
		return null
	var mesh: MeshInstance3D = ring.get_meta("hit_pieces")[0][0]
	mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	play(ring,"idle")
	return ring


static func _state_name(animations: Dictionary, state: String) -> String:
	if animations.has(state): return state
	return "walk" if state == "retreat" and animations.has("walk") else "idle"


## 切换姿势或步态时只解码首次遇到的动作；相同模型的动画资源跨实例共享。
func play(model_root: Node3D, state: String) -> void:
	if state == model_root.get_meta("state",""): return
	model_root.set_meta("state",state)
	for piece: Dictionary in model_root.get_meta("pieces"):
		var player: AnimationPlayer = piece.player
		var animations: Dictionary = piece.animations
		var name := _state_name(animations, state)
		if player.current_animation == name or not animations.has(name): continue
		if not player.has_animation(name):
			var clip := _clip(animations[name],piece.bones,piece.bindings)
			if clip == null: continue
			player.get_animation_library("").add_animation(name,clip)
		var blend := .08 if player.is_playing() else 0.
		player.play(name,blend)
		player.advance(0.)
