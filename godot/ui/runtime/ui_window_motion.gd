# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const DEFINITION := &"ui_window_motion"
const ACTIVE := &"_ui_active_window_motion"
const REST := &"_ui_closed_window_motion"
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
	return active.get("shown", target.visible and not target.has_meta(REST))

static func current_offset(target: Control) -> Vector2:
	var active: Dictionary = target.get_meta(ACTIVE, target.get_meta(REST, {}))
	return active.get("offset", Vector2.ZERO)

static func set_shown(target: Control, shown: bool, definition: Control, on_done: Callable,
		keep_visible := false) -> void:
	if not is_instance_valid(target):
		return
	var active: Dictionary = target.get_meta(ACTIVE, {})
	if not active.is_empty() and active.shown == shown:
		if on_done.is_valid():
			active.done = on_done
		return
	if active.is_empty() and is_shown(target) == shown:
		_call_done(on_done)
		return
	var source := definition if definition != null else target
	var spec: Dictionary = source.get_meta(DEFINITION, {})
	var easing: Array = spec.get("enter" if shown else "leave", [])
	var parent := target.get_parent() as CanvasItem
	if easing.is_empty() or not target.is_inside_tree() or (parent != null and not parent.is_visible_in_tree()):
		set_immediate(target, shown, source, keep_visible)
		_call_done(on_done)
		return

	if active.is_empty():
		active = target.get_meta(REST, {})
		target.remove_meta(REST)
		if active.is_empty():
			active = {"fraction": 0.0 if target.visible else 1.0, "offset": Vector2.ZERO,
				"origin": target.position, "placed": target.position, "mouse": target.mouse_behavior_recursive}
	else:
		(active.tween as Tween).kill()
	var destination := 0.0 if shown else 1.0
	var tween := target.create_tween()
	active.merge({"shown": shown, "done": on_done, "tween": tween, "source": source,
		"keep_visible": keep_visible}, true)
	target.set_meta(ACTIVE, active)
	if shown and not target.visible:
		_apply_fraction(1.0, target)
	target.mouse_behavior_recursive = active.mouse if shown or keep_visible else Control.MOUSE_BEHAVIOR_DISABLED
	var start: float = active.fraction
	var duration: float = spec.seconds * absf(start - destination)
	tween.tween_method(_apply_fraction.bind(target), start, destination, duration).set_trans(easing[0]).set_ease(easing[1])
	tween.finished.connect(_finish.bind(target), CONNECT_ONE_SHOT)
	if shown and not target.visible:
		target.show()
	else:
		_notify_logical_visibility(target)

static func set_immediate(target: Control, shown: bool, definition: Control = null, keep_visible := false) -> void:
	var was_shown := is_shown(target)
	var was_visible := target.visible
	var active: Dictionary = target.get_meta(ACTIVE, {})
	if not active.is_empty():
		(active.tween as Tween).kill()
		_clear_motion(target, active)
	var rest: Dictionary = target.get_meta(REST, {})
	if not rest.is_empty():
		target.remove_meta(REST)
		_place(target, rest, Vector2.ZERO)
	if not shown and keep_visible:
		var source := definition if definition != null else target
		_set_rest(target, source)
	target.visible = shown or keep_visible
	if was_visible == target.visible and was_shown != shown:
		_notify_logical_visibility(target)

static func _notify_logical_visibility(target: Control) -> void:
	if target.is_inside_tree():
		# 动画收起与反向展开不一定触发 Godot 的 visibility_changed。
		target.get_tree().call_group(&"ui_refresh_controllers", &"_window_visibility_changed", target)

static func _set_rest(target: Control, source: Control) -> void:
	var rest := {"fraction": 1.0, "source": source,
		"origin": target.position, "placed": target.position, "mouse": target.mouse_behavior_recursive}
	_place(target, rest, _endpoint(source))
	target.set_meta(REST, rest)

## 更新静态布局基准；仍在播放的动画保持当前进度。
static func rebase(target: Control) -> void:
	var motion: Dictionary = target.get_meta(ACTIVE, target.get_meta(REST, {}))
	if motion.is_empty():
		return
	motion.origin = target.position
	motion.placed = target.position
	_place(target, motion, _endpoint(motion.source) * motion.fraction)

static func _endpoint(source: Control) -> Vector2:
	if not is_instance_valid(source):
		return Vector2.ZERO
	var definition: Dictionary = source.get_meta(DEFINITION, {})
	return definition.get("offset", Vector2.ZERO)

static func _point(value: Variant) -> Variant:
	if not value is Dictionary:
		return null
	var x := str(value.get("x", ""))
	var y := str(value.get("y", ""))
	return Vector2(float(x), float(y)) if x.is_valid_float() and y.is_valid_float() else null

static func _apply_fraction(fraction: float, target: Control) -> void:
	var active: Dictionary = target.get_meta(ACTIVE)
	active.fraction = fraction
	_place(target, active, _endpoint(active.source) * fraction)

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
	if active.keep_visible and not active.shown:
		_set_rest(target, active.source)
	target.visible = active.shown or active.keep_visible
	_call_done(active.done)

static func _call_done(on_done: Callable) -> void:
	if on_done.is_valid():
		on_done.call()
