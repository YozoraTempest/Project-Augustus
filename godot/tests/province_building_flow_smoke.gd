# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failures: Array[String] = []
var _commands: Array[Dictionary] = []
var _command_ok := false
var _session: Node


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	_session = root.get_node_or_null("GameSession")
	if _session == null:
		printerr("[PROVINCE_BUILDING_FLOW] GameSession is unavailable")
		quit(1)
		return
	root.gui_embed_subwindows = true
	root.size = Vector2i(1600, 900)
	await process_frame
	await _check(OS.get_environment("AUGUSTUS_TEST_EU4_DIR"), false)
	var modified := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	if not modified.is_empty():
		await _check(modified, true)
	for failure in _failures:
		printerr("[PROVINCE_BUILDING_FLOW] ", failure)
	if _failures.is_empty():
		print("[PROVINCE_BUILDING_FLOW] PASS")
	quit(int(not _failures.is_empty()))


func _check(directory: String, modified: bool) -> void:
	_session.game_directory = directory
	var province: Control = load("res://scenes/game/binders/province_view_binder.gd").new()
	root.add_child(province)
	province.size = Vector2(1600, 900)
	province.setup(directory)
	if not province.uses_eu4_window():
		_failures.append("failed to mount provinceview.gui in " + directory)
		province.free()
		return
	var window: RefCounted = province._original
	var menu: RefCounted = window._buildings
	UiRuntime.WINDOW_MOTION.set_immediate(province.runtime.focus, true)
	menu._dispatch = _dispatch
	menu.refresh_requested.disconnect(window._refresh_construction)
	menu.construction_failed.disconnect(window.construction_failed.emit)
	var failures: Array[String] = []
	menu.construction_failed.connect(func(message: String) -> void: failures.append(message))
	var sample := {"id": 5, "name": "Filibe"}
	var data := {"slot_capacity": 2, "options": [
		{"id": "fort_15th", "name": "Castle", "cost": "200", "months": 29,
		"monthly_maintenance": "1", "effects": PackedStringArray(["Fort Level: +2"]),
		"can_build": true, "status": "available"},
	]}
	menu.show_picker()
	menu.present(sample, data, true)
	window._apply_building_visibility()
	await process_frame
	var back := province.view.get_control_in(menu._picker, "back_button") as Button
	_expect(is_equal_approx(back.position.x, 240.0 if modified else 160.0), "Exit loads its declared x")
	if modified:
		_click_at(root, back.get_global_transform_with_canvas() * (back.size * 0.5 - Vector2(80, 0)))
		_expect(menu.picker_visible(), "the old Exit hitbox no longer closes the picker")
	_click(root, back)
	_expect(not menu.picker_visible() and province.view.get_control("general_buildings_window").visible,
		"clicking Exit restores the building slots despite overlap with list1")
	menu.show_picker()
	menu.present(sample, data, true)
	window._apply_building_visibility()
	await process_frame
	var choice: Button = menu._choices["fort_15th"].button
	_commands.clear()
	_click(root, choice)
	var popup: Window = menu._confirmation
	_expect(popup != null and popup.name == "DefaultConfirm" and _commands.is_empty(),
		"clicking Castle opens the original confirmation without placing an order")
	if popup == null:
		province.free()
		return
	await process_frame
	var runtime := popup.get_child(0) as UiRuntime
	_check_confirm_frame(runtime, directory, "build")
	var description := runtime.view.get_control("Description") as RichTextLabel
	var text := description.get_parsed_text()
	_expect("Castle" in text and "Filibe" in text and "200.00" in text and "29" in text and "1.00" in text and "Fort Level" in text,
		"confirmation describes the building quote")
	var segments: Array = description.get_meta("ui_rich_segments")
	_expect(segments.any(func(segment: Dictionary) -> bool: return segment.kind == "icon") and
		segments.any(func(segment: Dictionary) -> bool: return segment.kind == "push_color"),
		"the confirmation keeps the authored currency icons and emphasis")
	var decline := runtime.view.get_control("DeclineButton") as Button
	_expect(is_equal_approx(decline.position.x, 50.0 if modified else 77.0), "Cancel loads its declared x")
	_click(popup, decline)
	_expect(_commands.is_empty() and menu.picker_visible() and menu._confirmation == null, "Cancel sends no command and leaves the picker open")
	await process_frame
	_click(root, choice)
	popup = menu._confirmation
	await process_frame
	var ok: Button = popup.get_child(0).view.get_control("AgreeButton")
	_expect(is_equal_approx(ok.position.x, 350.0 if modified else 274.0), "OK loads its declared x")
	if modified:
		_click_at(popup, ok.get_global_transform_with_canvas() * (ok.size * 0.5 - Vector2(76, 0)))
		_expect(_commands.is_empty(), "the old confirmation hitbox no longer submits")
	_command_ok = false
	_click(popup, ok)
	await process_frame
	_expect(_commands.size() == 1 and menu.picker_visible() and failures == ["test rejection"],
		"failed command shows feedback and keeps the picker open")
	_click(root, choice)
	popup = menu._confirmation
	_command_ok = true
	await process_frame
	_click(popup, popup.get_child(0).view.get_control("AgreeButton"))
	await process_frame
	var args := {"province_id": 5, "building": "fort_15th"}
	_expect(_commands.size() == 2 and _commands.back() == {"kind": "start_construction", "args": args} and not menu.picker_visible(),
		"successful build returns to the slots")
	data.project = {"id": "fort_15th", "name": "Castle", "completes_on": "1447.4.11",
		"order_id": 1, "refund_permille": 500, "refund": "100", "progress": 27.0}
	menu.present(sample, data, true)
	menu.show_project(true)
	var cancel := province.view.get_control("construction_mutually_cancel") as Button
	var icon := province.view.get_control("construction_mutually_progress_icon") as Button
	var progress: TextureProgressBar = menu._queue_progress
	var meter := progress.get_parent() as Control
	var sprite: Dictionary = _session.assets.resolve_eu4_sprite(str(meter.get_meta("eu4_sprite")))
	var native: Vector2 = sprite.get("size", progress.texture_under.get_size())
	_expect(menu._queue.visible and progress.value == 27.0 and progress.size == native and
		menu._queue.get_parent() == province.view.get_control("province_window"),
		"the horizontal strip uses its authored parent and sprite dimensions")
	_expect(is_equal_approx(meter.position.x, -47.0 if modified else -57.0) and
		is_equal_approx(cancel.position.x, 58.0 if modified else 31.0), "the strip and X follow their template positions")
	_hover(root, progress.get_global_transform_with_canvas() * (progress.size * 0.5))
	var tooltip: Control = window._tooltip
	_expect(tooltip.visible and tooltip._source == progress and "Castle" in tooltip._label.get_parsed_text() and
		"Filibe" in tooltip._label.get_parsed_text() and "1447.4.11" in tooltip._label.get_parsed_text(),
		"hovering the progress strip shows the building, province and completion date")
	var slot: Button = menu._slots[0].button
	_click(root, slot)
	popup = menu._confirmation
	_expect(popup != null, "clicking the construction slot opens cancellation")
	if popup != null:
		await process_frame
		var cancel_runtime := popup.get_child(0) as UiRuntime
		_check_confirm_frame(cancel_runtime, directory, "cancel")
		var body := cancel_runtime.view.get_control("Description") as RichTextLabel
		_expect("50.0%" in body.get_parsed_text(), "cancellation displays the quoted refund")
		_click(popup, popup.get_child(0).view.get_control("DeclineButton"))
	await process_frame
	_click(root, icon)
	popup = menu._confirmation
	_expect(popup != null, "the construction progress icon opens cancellation")
	if popup != null:
		await process_frame
		_click(popup, popup.get_child(0).view.get_control("DeclineButton"))
	await process_frame
	_click(root, cancel)
	popup = menu._confirmation
	_expect(popup != null, "the X in the progress strip opens cancellation")
	if popup != null:
		await process_frame
		_click(popup, popup.get_child(0).view.get_control("AgreeButton"))
		await process_frame
		var cancel_args := args.merged({"order_id": 1, "refund_permille": 500, "refund": "100"})
		_expect(_commands.size() == 3 and _commands.back() == {"kind": "cancel_construction", "args": cancel_args},
			"confirming cancellation dispatches the project command with the quoted refund")
	data.erase("project")
	menu.present(sample, data, true)
	menu.show_project(true)
	_expect(not menu._queue.visible and not menu._slots[0].active.visible, "updated project data clears the strip and slot")
	if not modified:
		_session.game_directory = ProjectSettings.globalize_path("res://tests/fixtures/m15_world")
		menu.show_picker()
		menu.present(sample, data, true)
		window._apply_building_visibility()
		await process_frame
		_click(root, choice)
		var fallback: ConfirmationDialog = menu._confirmation as ConfirmationDialog
		_expect(fallback != null, "missing eu3dialog.gui uses the native confirmation")
		if fallback != null:
			var body := fallback.get_child(0) as RichTextLabel
			_expect(body != null and "Fort Level" in body.get_parsed_text(), "fallback preserves the rich quote")
			fallback.close_requested.emit()
		_expect(_commands.size() == 3 and menu._confirmation == null, "dismissing the fallback sends no command")
		_session.game_directory = directory
	province.free()
	await process_frame


func _check_confirm_frame(runtime: UiRuntime, directory: String, action: String) -> void:
	var spec: Dictionary = _session.assets.load_ui_document(directory, "interface/eu3dialog.gui").document.templates.DefaultConfirm
	var declared: Dictionary = spec.layout.mode.size
	var frame := runtime.find_named(UiBuilder._extension_text(spec.extensions, "background")) as Button
	var ok := runtime.view.get_control("AgreeButton") as Button
	var title := runtime.view.get_control("Title") as RichTextLabel
	_expect(runtime.focus.size == Vector2(float(declared.x), float(declared.y)) and
		frame != null and frame.get_rect() == Rect2(Vector2.ZERO, runtime.focus.size) and
		frame.get_rect().encloses(ok.get_rect()) and frame.get_rect().encloses(title.get_rect()),
		"%s: the declared dialog frame reaches past the title and OK button" % action)
	if frame == null:
		return
	var style := frame.get_theme_stylebox("normal") as StyleBoxTexture
	var sprite: Dictionary = _session.assets.resolve_eu4_sprite(str(frame.get_meta("eu4_sprite")))
	var border: Dictionary = sprite.border_size
	_expect(style != null and style.texture != null and
		style.get_texture_margin(SIDE_RIGHT) == float(border.x) and style.get_texture_margin(SIDE_BOTTOM) == float(border.y) and
		style.axis_stretch_horizontal == StyleBoxTexture.AXIS_STRETCH_MODE_TILE and
		style.axis_stretch_vertical == StyleBoxTexture.AXIS_STRETCH_MODE_TILE,
		"%s: the background tiles the original artwork and preserves its declared corners" % action)


func _dispatch(kind: String, args: Dictionary) -> Dictionary:
	_commands.append({"kind": kind, "args": args})
	await process_frame
	return {"ok": _command_ok, "message": "test rejection"}


static func _click(viewport: Viewport, button: Control) -> void:
	_click_at(viewport, button.get_global_transform_with_canvas() * (button.size * 0.5))


static func _click_at(viewport: Viewport, point: Vector2) -> void:
	var popup := viewport as Window
	if popup != null and popup.is_embedded() and popup.get_parent() != null:
		# Headless has no screen work area, so Window.popup() clamps the embedded rectangle to 1×1.
		if DisplayServer.get_name() == "headless":
			var runtime := popup.get_child(0) as UiRuntime
			popup.size = Vector2i((runtime.focus.size * runtime.scale).ceil())
		point += Vector2(popup.position)
		viewport = popup.get_parent().get_viewport()
	_hover(viewport, point)
	for pressed in [true, false]:
		var click := InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = pressed
		click.position = point
		click.global_position = point
		viewport.push_input(click, true)


static func _hover(viewport: Viewport, point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	motion.global_position = point
	viewport.push_input(motion, true)


func _expect(ok: bool, label: String) -> void:
	if not ok: _failures.append(label)
