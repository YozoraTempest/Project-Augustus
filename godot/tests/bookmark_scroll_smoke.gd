# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failed := false


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var session := root.get_node("GameSession")
	if not _expect(not directory.is_empty(), "Set AUGUSTUS_TEST_EU4_DIR to the stock game directory"):
		quit(2)
		return
	var error: String = session.load_game(directory)
	if not _expect(error.is_empty(), "Load the stock opening scenario: " + error):
		quit(1)
		return
	if not _expect(change_scene_to_file("res://scenes/country_select/country_select.tscn") == OK, "Open country selection"):
		quit(1)
		return
	await scene_changed
	root.size = Vector2i(1920, 1080)
	await create_timer(0.36).timeout
	var lobby := current_scene
	var description: RichTextLabel = lobby._view.get_control("scenario_description")
	var full_text := description.get_parsed_text()
	var bar := description.get_v_scroll_bar()
	_expect(full_text.begins_with("Rumors of Ottoman weakness"), "Use the actual Ottoman bookmark description")
	_expect(bar.is_visible_in_tree() and bar.max_value > bar.page, "Show the scrollbar for the long description")
	_expect(bar.get_node_or_null("ListThumb") != null and bar.has_theme_icon_override("increment"), "Use the stock thumb and arrow sprites")
	var point := description.get_global_rect().get_center()
	var bar_point := bar.get_global_rect().get_center()
	var navigation: Object = lobby.map_view._navigation
	var zoom_target: float = navigation.zoom_target
	_wheel(point, MOUSE_BUTTON_WHEEL_DOWN)
	_expect(bar.value > 0.0, "Wheel over the description moves the text")
	_expect(navigation.zoom_target == zoom_target, "Wheel over the description does not zoom the map")
	for tick in 20:
		_wheel(bar_point, MOUSE_BUTTON_WHEEL_DOWN)
	_expect(is_equal_approx(bar.value, bar.max_value - bar.page), "Wheel over the bar reaches the end of the description")
	_expect(navigation.zoom_target == zoom_target, "Wheel at the end of the bar does not zoom the map")
	var end := bar.value
	_wheel(bar_point, MOUSE_BUTTON_WHEEL_UP)
	_expect(bar.value < end, "Wheel up over the bar moves the text back")
	for tick in 20:
		_wheel(point, MOUSE_BUTTON_WHEEL_UP)
	_expect(is_zero_approx(bar.value) and navigation.zoom_target == zoom_target, "Wheel up over the text stops at the first line")
	lobby._view.set_text("scenario_description", "Short description.")
	await process_frame
	_expect(not bar.is_visible_in_tree(), "A short description hides the scrollbar")
	_wheel(point, MOUSE_BUTTON_WHEEL_DOWN)
	_expect(navigation.zoom_target == zoom_target, "Wheel over the description box still does not zoom the map without a scrollbar")
	_wheel(Vector2(root.size) * 0.5, MOUSE_BUTTON_WHEEL_DOWN)
	_expect(navigation.zoom_target != zoom_target, "Wheel still zooms the map outside its panels")
	await _check_template(lobby._ui.font_cache, directory, full_text)
	if not _failed:
		print("[BOOKMARK_SCROLL] PASS")
	quit(int(_failed))


func _check_template(cache: UiFontCache, directory: String, content: String) -> void:
	var builder := UiBuilder.new()
	builder.assets = cache
	builder.baseline_layout = true
	var loaded := cache.backend.load_ui_document(directory, "interface/frontend.gui")
	if not _expect(loaded.ok, "Read the stock description template"):
		return
	var definitions: Array = []
	for node: Dictionary in loaded.document.roots:
		builder._collect_named(node, "scenario_description", definitions)
	if not _expect(definitions.size() == 1, "Find the description template"):
		return
	var host := Control.new()
	root.add_child(host)
	var spec: Dictionary = definitions[0].duplicate(true)
	var original := builder.build_node(spec, host) as RichTextLabel
	var shift := 760.0
	spec.layout.mode.position.x = float(spec.layout.mode.position.x) + shift
	spec.layout.mode.max_size.y = float(spec.layout.mode.max_size.y) - 20.0
	var moved := builder.build_node(spec, host) as RichTextLabel
	for label: RichTextLabel in [original, moved]:
		builder.enable_stock_text_scroll(label)
		UiRichText.set_source(label, content, cache)
	await process_frame
	var original_bar := original.get_v_scroll_bar()
	var moved_bar := moved.get_v_scroll_bar()
	_expect(is_equal_approx(moved_bar.global_position.x - original_bar.global_position.x, shift)
		and is_equal_approx(moved_bar.size.y, original_bar.size.y - 20.0), "The original definition determines the bar position and height")
	_wheel(moved_bar.get_global_rect().get_center(), MOUSE_BUTTON_WHEEL_DOWN)
	_expect(moved_bar.value > 0.0 and is_zero_approx(original_bar.value), "The resized scrollbar's wheel target moves with the template")
	host.free()


func _wheel(point: Vector2, direction: MouseButton) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	root.push_input(motion, true)
	var event := InputEventMouseButton.new()
	event.position = point
	event.button_index = direction
	event.pressed = true
	event.factor = 1.0
	root.push_input(event, true)


func _expect(ok: bool, label: String) -> bool:
	if not ok:
		_failed = true
		push_error(label)
	return ok
