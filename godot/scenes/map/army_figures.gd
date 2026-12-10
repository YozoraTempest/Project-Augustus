# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const Assets := preload("res://scenes/map/soldier_assets.gd")
const BUILD_USEC := 1800
const NEAR_ZOOM := 9.
const IDLE_YAW := .44752

var _view: ProvinceMapView
var _assets: Assets
var _entities := {}
var _wanted := {}
var _tasks := {}
var _specs := {}
var _revision := -1


func bind(view: ProvinceMapView) -> void:
	_view = view
	_assets = Assets.new(Callable(view._backend,"read_soldier_asset"))


func clear() -> void:
	for id in _entities:
		_entities[id].node.queue_free()
		_entities[id].node.hide()
	_entities.clear()
	_wanted.clear()
	_tasks.clear()
	_revision = -1


## 一个驻地同国保留一个兵模；交战的不同阵营均保留，不依赖兵牌如何合堆。
static func groups(rows: Dictionary) -> Array[Dictionary]:
	var by_key := {}
	var ids := rows.keys()
	ids.sort()
	for id: int in ids:
		var row: Dictionary = rows[id]
		var state: String = row.get("model_state","idle")
		var side: String = row.get("battle_side","") if state=="attack" else ""
		var key := [row.province,row.country,side]
		if not by_key.has(key):
			by_key[key] = {"members":[],"side":side}
		by_key[key].members.append(id)
	var result: Array[Dictionary] = []
	var slots := {}
	for group: Dictionary in by_key.values():
		var row: Dictionary = rows[group.members[0]]
		if not row.has("model_key"): continue
		var slot_key := [row.province,group.side]
		var slot: int = slots.get(slot_key,0)
		slots[slot_key] = slot+1
		var sign_x := -1. if group.side=="attacker" else 1.
		group.offset = Vector2(slot*5.,0.) if group.side.is_empty() else Vector2(sign_x*6.4,(slot-0.5)*4.5)
		result.append(group)
	return result


static func _direction(at: Vector2, towards: Vector2, width: float) -> Vector2:
	var delta := towards-at
	delta.x = wrapf(delta.x,-width*.5,width*.5)
	return delta


func sync(rows: Dictionary, groups_: Array[Dictionary], revision: int, camera_moved: bool, anchor_army: Callable, pose_at: Callable, delta: float) -> void:
	var reselect := revision!=_revision
	if reselect:
		_revision = revision
	if reselect or camera_moved:
		var width := float(_view.map_sprite.texture.get_width())
		var rect := Rect2(Vector2.ZERO,_view.size).grow(_view.camera.zoom.x*15.)
		_wanted.clear()
		_tasks.clear()
		for group in groups_:
			var id: int = anchor_army.call(group.members,group.members[0])
			var row: Dictionary = rows[id]
			if not row.has("model_key") or _view.province_visibility(row.province)!=2: continue
			var side: String = group.side
			var pose: Vector3 = pose_at.call(id,row,0)
			var anchor := Vector2(pose.x,pose.y)
			var direction := Vector2.ZERO
			var state: String = row.get("model_state","idle")
			if state=="attack" and not side.is_empty():
				var sign_x := -1. if side=="attacker" else 1.
				direction = Vector2(-sign_x,0.)
			else:
				if row.has("destination_position"):
					direction = _direction(row.position,row.destination_position,width)
			anchor.x = fposmod(anchor.x,width)
			if not rect.has_point(_view.project_marker(anchor)): continue
			var wrapped_x := anchor.x + roundf((_view.camera.position.x-anchor.x)/width)*width
			var height: float = GameSession.relief.altitude(anchor)
			var yaw: Variant = atan2(direction.x,direction.y) if direction.length_squared()>0.00001 else null
			var key: int = group.members[0]
			var entry := {"id":id,"members":group.members,"model":row.model_key,"state":state,"position":Vector3(wrapped_x,height,anchor.y),"yaw":yaw}
			_wanted[key] = entry
			if _entities.has(key) and _entities[key].model == entry.model:
				_place(_entities[key].node,entry)
			else:
				_tasks[key] = entry
	for key in _entities.keys():
		if not _wanted.has(key) or _entities[key].model != _wanted[key].model:
			_entities[key].node.hide()
			_entities[key].node.queue_free()
			_entities.erase(key)
		elif _wanted[key].yaw!=null:
			var node: Node3D = _entities[key].node
			node.rotation.y = lerp_angle(node.rotation.y,_wanted[key].yaw,1.-exp(-18.*delta))
	_build_visible()


func _build_visible() -> void:
	var until := Time.get_ticks_usec()+BUILD_USEC
	for key in _tasks.keys():
		var entry: Dictionary = _tasks[key]
		if not _specs.has(entry.model):
			_specs[entry.model] = _view._backend.call("army_model_spec",entry.id)
		var spec: Dictionary = _specs[entry.model]
		if not _assets.prepare(spec,spec.get("flag",""),until):
			if Time.get_ticks_usec() >= until: break
			continue
		_tasks.erase(key)
		var node := _assets.create(spec)
		if node != null:
			add_child(node)
			_entities[key] = {"node":node,"model":entry.model}
			node.rotation.y = IDLE_YAW if entry.yaw==null else entry.yaw
			_place(node,entry)
		if Time.get_ticks_usec()>=until: break


func _place(node: Node3D, entry: Dictionary) -> void:
	node.position = entry.position
	_assets.play(node,entry.state)


## 将实际显示中的兵模按当前蒙皮姿势投影；返回模型所代表的全部军队编号。
func army_ids_in_rect(rect: Rect2) -> PackedInt64Array:
	var ids := PackedInt64Array()
	if not is_visible_in_tree(): return ids
	var cam := _view.map_viewport.get_camera_3d()
	if cam == null: return ids
	for id: int in _entities:
		var node: Node3D = _entities[id].node
		if node.is_visible_in_tree() and _model_hits(node,cam,rect):
			ids.append_array(PackedInt64Array(_wanted[id].members))
	return ids


func _model_hits(node: Node3D, cam: Camera3D, rect: Rect2) -> bool:
	for piece: Array in node.get_meta("hit_pieces"):
		var mesh: MeshInstance3D = piece[0]
		var rig: Skeleton3D = piece[1]
		var boxes: Dictionary = piece[2]
		var skin: Skin = piece[3]
		for bone: int in boxes:
			var transform := mesh.global_transform
			if bone>=0:
				transform *= rig.get_bone_global_pose(bone)*skin.get_bind_pose(bone)
			var box: AABB = boxes[bone]
			var first := transform*box.position
			var screen := Rect2(cam.unproject_position(first),Vector2.ZERO)
			var height := first.y
			for i in range(1,8):
				var point := transform*box.get_endpoint(i)
				screen = screen.expand(cam.unproject_position(point))
				height = maxf(height,point.y)
			screen = screen.intersection(rect)
			if screen.has_area():
				# 投影交点若在地形背后，不把完全被山坡挡住的部分当作命中。
				var ground := _view._ground_at(screen.get_center())
				if height+.05 >= GameSession.relief.altitude(ground): return true
	return false
