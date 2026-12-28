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
var _spec_method: StringName
var _turning := false


func bind(view: ProvinceMapView, method: StringName = &"army_model_spec") -> void:
	_view = view
	_spec_method = method


static func _direction(at: Vector2, towards: Vector2, width: float) -> Vector2:
	var delta := towards - at
	delta.x = wrapf(delta.x, -width * 0.5, width * 0.5)
	return delta


func clear() -> void:
	UiListController.retire_rows(get_children())
	_entities.clear()
	_wanted.clear()
	_tasks.clear()
	_turning = false


func _request(key: int, entry: Dictionary) -> void:
	_wanted[key] = entry
	if _entities.has(key) and _entities[key].model == entry.model:
		var node: Node3D = _entities[key].node
		node.position = entry.position
		if entry.has("scale"):
			node.scale = Vector3.ONE * entry.scale
		if node.get_meta("state", "") == entry.state:
			return
	_tasks[key] = entry


func _update_visible(delta: float, changed: bool) -> void:
	if changed or _turning:
		_turning = false
		var retired: Array[Node] = []
		for key in _entities.keys():
			if not _wanted.has(key) or _entities[key].model != _wanted[key].model:
				retired.append(_entities[key].node)
				_entities.erase(key)
			elif _wanted[key].yaw!=null:
				var node: Node3D = _entities[key].node
				var target: float = _wanted[key].yaw
				if absf(angle_difference(node.rotation.y,target)) < .0001:
					_wanted[key].yaw = null
				else:
					_turning = true
					node.rotation.y = lerp_angle(node.rotation.y,target,1.-exp(-18.*delta))
		UiListController.retire_rows(retired)
	_build_visible()


func _build_visible() -> void:
	if _tasks.is_empty(): return
	if _assets == null:
		_assets = _view.unit_assets()
	var until := Time.get_ticks_usec()+BUILD_USEC
	for key in _tasks.keys():
		if Time.get_ticks_usec() >= until: break
		var entry: Dictionary = _tasks[key]
		if not _specs.has(entry.model):
			_specs[entry.model] = _view._backend.call(_spec_method,entry.id)
		var spec: Dictionary = _specs[entry.model]
		if not _assets.prepare(spec,spec.get("flag",""),until,entry.state):
			if Time.get_ticks_usec() >= until: break
			continue
		if Time.get_ticks_usec() >= until: break
		_tasks.erase(key)
		if _entities.has(key):
			_assets.play(_entities[key].node, entry.state)
			continue
		var node := _assets.create(spec)
		if node != null:
			add_child(node)
			_entities[key] = {"node":node,"model":entry.model}
			node.rotation.y = IDLE_YAW if entry.yaw==null else entry.yaw
			node.position = entry.position
			if entry.has("scale"):
				node.scale = Vector3.ONE * entry.scale
			_assets.play(node,entry.state)


## 将实际显示中的兵模按当前蒙皮姿势投影；返回模型所代表的全部单位编号。
func ids_in_rect(rect: Rect2) -> PackedInt64Array:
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
