# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/map/unit_figures.gd"

const BATTLE_OFFSET := 10.0

var _groups := {}
var _dirty := true
var _camera_transform: Transform2D
var _size: Vector2
var _pitch: float


## 与 2D 兵牌按相同的驻地和下一航段合堆，保留后端的舰队编号顺序。
func refresh(fleets: Dictionary) -> void:
	_groups.clear()
	for row: Dictionary in fleets.values():
		var key := Vector2i(row.province, row.get("next", 0))
		if not _groups.has(key):
			_groups[key] = {"row":row, "members":[]}
		_groups[key].members.append(row.id)
		if row.id == _view.selected_fleet or (row.engaged and not _groups[key].row.engaged):
			_groups[key].row = row
	_dirty = true


func sync(delta: float) -> void:
	var viewport := _view.map_viewport
	if _view.zoom_level < NEAR_ZOOM or viewport.disable_3d or not _view._draw_armies \
			or _view.map_sprite.texture == null or not GameSession.is_started():
		if visible:
			clear()
			hide()
		return
	if not visible or _dirty or _camera_transform != viewport.canvas_transform \
			or _size != _view.size or _pitch != _view._pitch:
		show()
		_dirty = false
		_camera_transform = viewport.canvas_transform
		_size = _view.size
		_pitch = _view._pitch
		_wanted.clear()
		_tasks.clear()
		var width := float(_view.map_sprite.texture.get_width())
		var rect := Rect2(Vector2.ZERO, _size).grow(_view.camera.zoom.x * (BATTLE_OFFSET + 15.0))
		for group: Dictionary in _groups.values():
			_project(group.row, group.members, width, rect)
	_update_visible(delta)


func _project(row: Dictionary, members: Array, width: float, rect: Rect2) -> void:
	if not row.has("model_key") or _view.province_visibility(row.province) != 2:
		return
	var anchor: Vector2 = row.position
	var yaw: Variant = null
	if row.has("destination_position"):
		var target: Vector2 = row.destination_position
		var direction := _direction(anchor, target, width)
		yaw = atan2(direction.x, direction.y)
		anchor = _view._path_point(anchor, target, row.progress / 1000.0)
	if not rect.has_point(_view.project_marker(anchor)):
		return
	var x := anchor.x + roundf((_view.camera.position.x - anchor.x) / width) * width
	var at := Vector3(x, GameSession.relief.altitude(anchor), anchor.y)
	var key: int = members[0]
	if row.engaged:
		yaw = PI * 0.5
		var opponent: Dictionary = row.get("opponent", {})
		if opponent.has("model_key"):
			# 两舷相向，敌舰只作展示，点击仍选中对应的己方海战兵牌。
			_request(-key, {"id":opponent.id, "members":members, "model":opponent.model_key,
				"state":"attack", "position":at + Vector3.RIGHT * BATTLE_OFFSET, "yaw":-yaw})
			at.x -= BATTLE_OFFSET
	_request(key, {"id":row.id, "members":members, "model":row.model_key,
		"state":row.model_state, "position":at, "yaw":yaw})


func select_in_rect(rect: Rect2) -> bool:
	var ids := ids_in_rect(rect)
	if ids.is_empty():
		return false
	for id in ids:
		if id > _view.selected_fleet:
			_view.select_fleet(id)
			return true
	_view.select_fleet(ids[0])
	return true
