# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SOURCE := "interface/matchmaking.gui"
const SCALE := 0.75
const SCREEN := Vector2i(1440, 810)
const DEFAULT_INK := Color("123456")

var clicks := 0
var failed := false


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	var paths := OS.get_cmdline_user_args()
	var viewport := SubViewport.new()
	viewport.size = SCREEN
	root.add_child(viewport)
	# Load after autoload registration so UiRuntime can resolve GameSession.
	var ui: Control = load("res://ui/runtime/ui_runtime.gd").new()
	ui.responsive = true
	viewport.add_child(ui)
	var assets := AugustusAssetBridge.new()
	var loaded := assets.load_ui_document(paths[0], SOURCE)
	_check(loaded.ok and loaded.document.coordinate_space == "baseline_1080", "Wrong coordinate space")
	var original := _expected(40, 32)
	var moved := _expected(240, 32)
	var wider := _expected(240, 64)
	var extension := moved.end + Vector2(12, -6)
	for i in paths.size():
		var expected: Rect2 = [original, moved, wider][i]
		if not ui.open(paths[i], SOURCE, assets):
			_check(false, "Cannot open " + SOURCE)
			break
		ui.fit_window(SCREEN, SCALE)
		await process_frame
		var button := ui.find_named("action") as Button
		if button == null:
			_check(false, "Missing action button")
			break
		_check(button.get_global_rect().is_equal_approx(expected),
				"Expected %s, got %s" % [expected, button.get_global_rect()])
		var normal := button.get_theme_stylebox("normal") as StyleBoxTexture
		_check(not button.flat, "Flat button")
		_check(normal != null and normal.texture != null and normal.texture.get_size() == expected.size / SCALE,
				"Missing or wrong normal texture")
		button.pressed.connect(func(): clicks += 1)
		if i == 0:
			_check_fonts(assets, ui.view)
			_click(viewport, original.get_center(), 1)
		elif i == 1:
			_click(viewport, original.get_center(), 0)
			_click(viewport, moved.get_center(), 1)
			_click(viewport, extension, 0)
		else:
			_click(viewport, extension, 1)
			_click(viewport, wider.end + Vector2(3, -6), 0)
	viewport.free()
	await process_frame
	if not failed:
		print("AUGUSTUS_CI_UI_MECHANICS_CHECK_OK")
	quit(1 if failed else 0)


func _expected(x: int, width: int) -> Rect2:
	# CENTER anchors the dialog's CENTER origo. The child uses its top left.
	var corner := Vector2(SCREEN) / 2 - Vector2(400, 200) * SCALE / 2
	return Rect2(corner + Vector2(x, 64) * SCALE, Vector2(width, 16) * SCALE)


func _click(viewport: SubViewport, point: Vector2, count: int) -> void:
	clicks = 0
	for down in [true, false]:
		var event := InputEventMouseButton.new()
		event.position = point
		event.global_position = point
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = down
		viewport.push_input(event, true)
	_check(clicks == count, "At %s expected %d clicks, got %d" % [point, count, clicks])


func _check_fonts(assets: AugustusAssetBridge, view: RefCounted) -> void:
	var info := assets.resolve_eu4_sprite("ci_font")
	_check(info.get("font_color") == DEFAULT_INK, "Unexpected bridge font color: " + str(info))
	# Exercise the metadata consumed by UiType without requiring a glyph atlas.
	var face := FontFile.new()
	face.set_meta("eu4_font_color", info.get("font_color", Color.WHITE))
	for label: Control in [Label.new(), RichTextLabel.new()]:
		var key := "default_color" if label is RichTextLabel else "font_color"
		label.set_meta("eu4_bitmap_font", face)
		view.set_control_text(label, "default")
		_check(label.get_theme_color(key) == DEFAULT_INK, key + " default")
		view.set_control_text(label, "override", Color.RED)
		_check(label.get_theme_color(key) == Color.RED, key + " override")
		view.set_control_text(label, "restore")
		_check(label.get_theme_color(key) == DEFAULT_INK, key + " restore")
		label.set_meta("ui_theme_token", "text.heading")
		view.set_control_text(label, "styled")
		_check(label.get_theme_color(key) == UiSpec.THEME_TOKENS["text.heading"].color, key + " style")
		label.free()


func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr(message)
