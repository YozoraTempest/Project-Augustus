# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted
const PDX := preload("res://scenes/map/pdx_sections.gd")


static func _vec(data: PackedFloat32Array, i: int) -> Vector3:
	return Vector3(data[i],data[i+1],data[i+2])


static func _quat(data: PackedFloat32Array, i: int) -> Quaternion:
	return Quaternion(data[i],data[i+1],data[i+2],data[i+3]).normalized()


## 按原版网格面的顶点顺序烘焙共享位移纹理，每行是一帧。
static func bake(mesh: PackedByteArray, animation: PackedByteArray, source_points: PackedByteArray) -> Dictionary:
	var indices := PackedInt32Array()
	var weights := PackedFloat32Array()
	var points := PackedFloat32Array()
	var skeleton := {}
	var in_skeleton := false
	var matching_shape := false
	for row in PDX.read(mesh,["p","ix","w","pa","tx"]):
		var f: Dictionary = row.fields
		if row.level == 2:
			matching_shape = false
		if row.level <= 3:
			in_skeleton = row.level == 3 and row.name == "skeleton"
		if row.level == 3 and row.name == "mesh" and f.get("p") == source_points:
			matching_shape = true
			points = f.p.to_float32_array()
		elif matching_shape and row.level == 4 and row.name == "skin":
			indices = f.ix.to_int32_array()
			weights = f.w.to_float32_array()
		elif matching_shape and in_skeleton and row.level == 4:
			var tx: PackedFloat32Array = f.tx.to_float32_array()
			skeleton[row.name] = {"id":f.ix.decode_s32(0),"parent":f.pa.decode_s32(0) if f.has("pa") else -1,
				"inverse_bind":Transform3D(Basis(_vec(tx,0),_vec(tx,3),_vec(tx,6)),_vec(tx,9))}
	var joints := []
	var translations := PackedFloat32Array()
	var rotations := PackedFloat32Array()
	var frames := 0
	var fps := 0.0
	for row in PDX.read(animation,["sa","fps","t","q","s"]):
		var f: Dictionary = row.fields
		if row.name == "info":
			frames = f.sa.decode_s32(0)
			fps = f.fps.decode_float(0)
		elif row.name == "samples":
			translations = f.get("t",PackedByteArray()).to_float32_array()
			rotations = f.get("q",PackedByteArray()).to_float32_array()
		elif row.level == 2:
			if not skeleton.has(row.name):
				return {}
			var joint: Dictionary = skeleton[row.name]
			joint.channels = f.sa
			joint.origin = _vec(f.t.to_float32_array(),0)
			joint.rotation = _quat(f.q.to_float32_array(),0)
			joint.scale = f.s.decode_float(0)
			joints.append(joint)
	var count := points.size()/3
	if count==0 or indices.size()!=count*4 or indices.size()!=weights.size() or frames==0 or joints.size()!=skeleton.size():
		return {}
	var image := Image.create_empty(count,frames,false,Image.FORMAT_RGBAH)
	var bounds := AABB()
	var ti := 0
	var qi := 0
	var poses: Array[Transform3D] = []
	var skin: Array[Transform3D] = []
	poses.resize(joints.size())
	skin.resize(joints.size())
	for frame in frames:
		for joint: Dictionary in joints:
			var origin: Vector3 = joint.origin
			var rotation: Quaternion = joint.rotation
			if "t" in joint.channels:
				origin = _vec(translations,ti)
				ti += 3
			if "q" in joint.channels:
				rotation = _quat(rotations,qi)
				qi += 4
			var pose := Transform3D(Basis(rotation).scaled(Vector3.ONE*joint.scale),origin)
			if joint.parent >= 0:
				pose = poses[joint.parent]*pose
			poses[joint.id] = pose
			skin[joint.id] = pose*joint.inverse_bind
		for i in count:
			var p := _vec(points,i*3)
			var delta := Vector3.ZERO
			for j in range(i*4,i*4+4):
				if weights[j] > .00001 and indices[j]>=0:
					delta += ((skin[indices[j]]*p)-p)*weights[j]
			image.set_pixel(i,frame,Color(delta.x,delta.y,-delta.z,1.))
			p += delta
			var at := Vector3(p.x,p.y,-p.z)
			bounds = AABB(at,Vector3.ZERO) if frame == 0 and i == 0 else bounds.expand(at)
	return {"image":image,"fps":fps,"bounds":bounds}

