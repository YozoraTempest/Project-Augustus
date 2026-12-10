# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const DEFINITION := &"ui_window_motion"
const ACTIVE := &"_ui_active_window_motion"
const EASING := {
	"linear": [Tween.TRANS_LINEAR, Tween.EASE_IN],
	"accelerated": [Tween.TRANS_QUAD, Tween.EASE_IN],
	"decelerated": [Tween.TRANS_QUAD, Tween.EASE_OUT],
}

static func read_definition(target: Control, mode: Dictionary, extensions: Array) -> void:
	target.remove_meta(DEFINITION)
	var shown: Variant = _point(mode.get("show_position"))
	if shown == null:
		shown = _point(mode.get("position"))
	var hidden: Variant = _point(mode.get("hide_position"))
	if shown == null or hidden == null:
		return
	var offset: Vector2 = hidden - shown
	if not offset.is_finite() or offset.is_zero_approx():
		return
	var values := {}
	for field: Dictionary in extensions:
		var key := str(field.key).to_lower()
		if key in ["animation_time", "animation_type", "show_animation_type", "hide_animation_type"]:
			values[key] = str(field.value.get("value", "")).to_lower()
	var milliseconds := str(values.get("animation_time", ""))
	if not milliseconds.is_valid_float() or not is_finite(float(milliseconds)) or float(milliseconds) <= 0.0:
		return
	var common: String = values.get("animation_type", "")
	var enter: Array = EASING.get(values.get("show_animation_type", common), [])
	var leave: Array = EASING.get(values.get("hide_animation_type", common), [])
	if not enter.is_empty() or not leave.is_empty():
		target.set_meta(DEFINITION, {"offset": offset, "seconds": float(milliseconds) / 1000.0,
			"enter": enter, "leave": leave})

static func is_shown(target: Control) -> bool:
	if not is_instance_valid(target):
		return false
	var active: Dictionary = target.get_meta(ACTIVE, {})
	return active.get("shown", target.visible)

static func current_offset(target: Control) -> Vector2:
	var active: Dictionary = target.get_meta(ACTIVE, {})
	return active.get("offset", Vector2.ZERO)

static func set_shown(target: Control, shown: bool, definition: Control, on_done: Callable) -> void:
	if not is_instance_valid(target):
		return
	var active: Dictionary = target.get_meta(ACTIVE, {})
	if not active.is_empty() and active.shown == shown:
		if on_done.is_valid():
			active.done = on_done
		return
	if active.is_empty() and target.visible == shown:
		_call_done(on_done)
		return
	var source := definition if definition != null else target
	var spec: Dictionary = source.get_meta(DEFINITION, {})
	var easing: Array = spec.get("enter" if shown else "leave", [])
	var parent := target.get_parent() as CanvasItem
	if easing.is_empty() or not target.is_inside_tree() or (parent != null and not parent.is_visible_in_tree()):
		set_immediate(target, shown)
		_call_done(on_done)
		return

	if active.is_empty():
		active = {"offset": Vector2.ZERO, "origin": target.position, "placed": target.position,
			"mouse": target.mouse_behavior_recursive}
	else:
		(active.tween as Tween).kill()
	var hidden: Vector2 = spec.offset
	var destination := Vector2.ZERO if shown else hidden
	var tween := target.create_tween()
	active.merge({"shown": shown, "done": on_done, "tween": tween}, true)
	target.set_meta(ACTIVE, active)
	if shown and not target.visible:
		_apply_offset(hidden, target)
	target.mouse_behavior_recursive = active.mouse if shown else Control.MOUSE_BEHAVIOR_DISABLED
	var start: Vector2 = active.offset
	var duration: float = spec.seconds * start.distance_to(destination) / hidden.length()
	tween.tween_method(_apply_offset.bind(target), start, destination, duration).set_trans(easing[0]).set_ease(easing[1])
	tween.finished.connect(_finish.bind(target), CONNECT_ONE_SHOT)
	if shown:
		target.show()

static func set_immediate(target: Control, shown: bool) -> void:
	var active: Dictionary = target.get_meta(ACTIVE, {})
	if not active.is_empty():
		(active.tween as Tween).kill()
		_clear_motion(target, active)
	target.visible = shown

static func _point(value: Variant) -> Variant:
	if not value is Dictionary:
		return null
	var x := str(value.get("x", ""))
	var y := str(value.get("y", ""))
	return Vector2(float(x), float(y)) if x.is_valid_float() and y.is_valid_float() else null

static func _apply_offset(offset: Vector2, target: Control) -> void:
	var active: Dictionary = target.get_meta(ACTIVE)
	_place(target, active, offset)

static func _place(target: Control, active: Dictionary, offset: Vector2) -> void:
	# 吸收锚点调整，把每帧位移叠加到原点，避免累积坐标舍入误差。
	active.origin += target.position - active.placed
	active.offset = offset
	target.position = active.origin + offset
	active.placed = target.position

static func _clear_motion(target: Control, active: Dictionary) -> void:
	target.remove_meta(ACTIVE)
	target.mouse_behavior_recursive = active.mouse
	# 隐藏时也保留布局给出的基准位置，下次展开重新叠加原版位移。
	_place(target, active, Vector2.ZERO)

static func _finish(target: Control) -> void:
	var active: Dictionary = target.get_meta(ACTIVE)
	_clear_motion(target, active)
	target.visible = active.shown
	_call_done(active.done)

static func _call_done(on_done: Callable) -> void:
	if on_done.is_valid():
		on_done.call()
