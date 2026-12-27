# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SUMMARY := "Monthly balance"
const DETAILS := "Income: 18.5"
const RAW := SUMMARY + "\r\n ------ \r\n" + DETAILS
const INLINE := "Balance -12.5 --- unchanged"
const DECLARED := "Previous month: -11"

var failed := false


class LiveText:
	func get_tooltip(_id: String, _args: Dictionary) -> Dictionary:
		return {"text": "Budget", "delayed_text": DETAILS}


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var viewport := SubViewport.new()
	viewport.size = Vector2i(640, 360)
	root.add_child(viewport)
	# Load after autoload registration so the manager can resolve GameSession.
	var manager: CanvasLayer = load("res://ui/runtime/ui_tooltip_manager.gd").new(LiveText.new())
	viewport.add_child(manager)
	var first := _button_at(viewport, Vector2(40, 50))
	var second := _button_at(viewport, Vector2(200, 50))
	manager.set_text_tooltip(first, RAW)
	second.set_meta("ui_declared_tooltip_detail", DECLARED)
	manager.set_text_tooltip(second, INLINE)
	await process_frame

	_move_to(viewport, first)
	await _expect_text_until(manager, SUMMARY, 550)
	var started := _move_to(viewport, second)
	await _expect_reveal(manager, INLINE, DECLARED, started)
	started = _move_to(viewport, first)
	await _expect_reveal(manager, SUMMARY, DETAILS, started)
	manager.set_text_tooltip(first, RAW, DETAILS)
	_check(_visible_text(manager) == SUMMARY + "\n" + DETAILS, "Explicit detail duplicates or hides the visible detail")

	_move_to(viewport, second)
	_check(_visible_text(manager) == INLINE, "Re-entering must start with the summary")
	second.hide()
	await _expect_text_until(manager, "", 1100)

	var view = load("res://ui/runtime/ui_view.gd").new(first, null, null, manager)
	view.set_control_tooltip_ref(first, "budget")
	started = _move_to(viewport, first)
	await _expect_reveal(manager, "Budget", DETAILS, started)
	view.release_templates()
	_check(_visible_text(manager).is_empty() and not manager.is_processing(), "Stale live tooltip")

	viewport.free()
	if not failed:
		print("AUGUSTUS_CI_TOOLTIP_DELAY_CHECK_OK")
	quit(1 if failed else 0)


func _button_at(viewport: SubViewport, point: Vector2) -> Button:
	var button := Button.new()
	button.position = point
	button.size = Vector2(100, 40)
	viewport.add_child(button)
	return button


func _move_to(viewport: SubViewport, button: Button) -> int:
	var motion := InputEventMouseMotion.new()
	motion.position = button.get_global_rect().get_center()
	motion.global_position = motion.position
	var started := Time.get_ticks_msec()
	viewport.push_input(motion, true)
	return started


func _visible_text(manager: CanvasLayer) -> String:
	var text := PackedStringArray()
	for label: RichTextLabel in manager.find_children("*", "RichTextLabel", true, false):
		if label.is_visible_in_tree():
			text.append(label.get_parsed_text())
	return "\n".join(text)


func _expect_text_until(manager: CanvasLayer, expected: String, duration_ms: int) -> void:
	var deadline := Time.get_ticks_msec() + duration_ms
	var actual := _visible_text(manager)
	while actual == expected and Time.get_ticks_msec() < deadline:
		await process_frame
		actual = _visible_text(manager)
	_check(actual == expected, "Expected visible text %s, got %s" % [expected, actual])


func _expect_reveal(manager: CanvasLayer, summary: String, details: String, started: int) -> void:
	var actual := _visible_text(manager)
	_check(actual == summary, "Expected immediate summary %s, got %s" % [summary, actual])
	while actual == summary and Time.get_ticks_msec() - started < 1600:
		await process_frame
		actual = _visible_text(manager)
	var elapsed := Time.get_ticks_msec() - started
	_check(actual == summary + "\n" + details and elapsed >= 900 and elapsed < 1600,
		"Expected %s about one second after hover, got %s at %d ms" % [details, actual, elapsed])


func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr(message)
