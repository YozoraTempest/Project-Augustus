# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/map/unit_figures.gd"

var _revision := -1


func clear() -> void:
	super.clear()
	_revision = -1


## 同省共用驻军模型，交战双方各保留一个模型；所有部队仍可通过兵牌选择。
static func groups(rows: Dictionary) -> Array[Dictionary]:
	var by_key := {}
	var ids := rows.keys()
	ids.sort()
	for id: int in ids:
		var row: Dictionary = rows[id]
		if not row.has("model_key") or row.get("counter_hidden", false): continue
		var state: String = row.get("model_state","idle")
		var side: String = row.get("battle_side","") if state=="attack" else ""
		var key := [row.province,side]
		if not by_key.has(key):
			var sign_x := -1. if side=="attacker" else 1.
			var offset := Vector2.ZERO if side.is_empty() else Vector2(sign_x*6.4,-2.25)
			by_key[key] = {"members":[],"side":side,"offset":offset,"representative":id}
		var group: Dictionary = by_key[key]
		group.members.append(id)
		if row.get("can_command", false) and not rows[group.representative].get("can_command", false):
			group.representative = id
	var result: Array[Dictionary] = []
	result.assign(by_key.values())
	return result


func sync(rows: Dictionary, groups_: Array[Dictionary], revision: int, camera_moved: bool, figure_army: Callable, pose_at: Callable, delta: float) -> void:
	var reselect := revision!=_revision
	if reselect:
		_revision = revision
	if reselect or camera_moved:
		var width := float(_view.map_sprite.texture.get_width())
		var rect := Rect2(Vector2.ZERO,_view.size).grow(_view.camera.zoom.x*15.)
		_wanted.clear()
		_tasks.clear()
		for group in groups_:
			var id: int = figure_army.call(group)
			var row: Dictionary = rows[id]
			if _view.province_visibility(row.province)!=2: continue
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
			var yaw: Variant = atan2(direction.x,direction.y) if direction.length_squared()>0.00001 else row.get("idle_yaw")
			var key: int = group.members[0]
			var entry := {"id":id,"members":group.members,"model":row.model_key,"state":state,"position":Vector3(wrapped_x,height,anchor.y),"yaw":yaw}
			_request(key,entry)
	_update_visible(delta,reselect or camera_moved)


func army_ids_in_rect(rect: Rect2) -> PackedInt64Array:
	return ids_in_rect(rect)
