# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	var variant := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	root.size = Vector2i(1280, 720)
	await _check(directory, 0)
	# In the optional fixture, move the banner and icon seven pixels right in alerts.gui.
	if not variant.is_empty():
		await _check(variant, 7)
	for failure in _failures:
		printerr("[TOPBAR_ALERT_LAYOUT] ", failure)
	if _failures.is_empty():
		print("[TOPBAR_ALERT_LAYOUT] PASS")
	quit(int(not _failures.is_empty()))


func _check(directory: String, shift: float) -> void:
	var opened := [0]
	var topbar: Control = load("res://scenes/game/binders/topbar_binder.gd").new()
	root.add_child(topbar)
	topbar.setup(directory, func() -> void: opened[0] += 1)
	topbar.layout_hud(Vector2(root.size), 0.75)
	var session := root.get_node("GameSession")
	session.ui_root_context.apply_patch("politics", {"stability": -1})
	session.ui_root_context.apply_patch("finances", {"loans_count": 1})
	await process_frame
	var ui: UiRuntime = topbar.runtime
	var host := ui.find_named("alerts_parent", ui)
	var flag := host.get_node_or_null("low_stability") as Control if host != null else null
	_expect(flag != null and flag.is_visible_in_tree(), "negative stability shows its warning flag")
	if flag != null:
		var icon := ui.find_named("alerticon", flag) as TextureRect
		var banner := ui.find_named("alerticon_banner", flag) as Button
		var atlas := icon.texture as AtlasTexture
		_expect(flag.position == Vector2(147, 78), "the first warning follows the declared start position")
		_expect(banner.position == Vector2(10 + shift, 1) and banner.size == Vector2(50, 65),
			"the banner follows its declared position and art size: %s" % banner.get_rect())
		_expect(icon.position == Vector2(19 + shift, 11) and icon.size == Vector2(32, 32),
			"the stability symbol keeps the alert sprite's native box: %s" % icon.get_rect())
		_expect(atlas != null and atlas.region == Rect2(58 * 32, 0, 32, 32),
			"the stability symbol uses frame 59 of the alert sprite sheet")
		var loan := ui.find_named("alerticon_banner", host.get_node("loans")) as Button
		var transform := loan.get_global_transform_with_canvas()
		_click(transform * Vector2(loan.size.x + 2, loan.size.y * 0.5))
		_click(transform * Vector2(loan.size.x - 2, loan.size.y * 0.5))
		_expect(opened[0] == 1, "the loan warning accepts input within the mounted banner only")
	topbar.free()


func _click(point: Vector2) -> void:
	for pressed in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = point
		event.global_position = point
		root.push_input(event, true)


func _expect(ok: bool, label: String) -> void:
	if not ok:
		_failures.append(label)
