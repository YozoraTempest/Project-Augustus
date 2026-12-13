# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/map/unit_figures.gd"

var _revision := -1


func clear() -> void:
	super.clear()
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
			_request(key,entry)
	_update_visible(delta)


func army_ids_in_rect(rect: Rect2) -> PackedInt64Array:
	return ids_in_rect(rect)
