# SPDX-License-Identifier: GPL-3.0-only
extends Panel

var _label := RichTextLabel.new()
var _palette := {"W": "#ffffff", "Y": "#dbcb47", "G": "#2cab32", "R": "#b53d3d"}
var _banner := TextureRect.new()
var _flags: UiFlagCache
var _directory := ""
var _source: Control
var _positions: Dictionary

func setup(ui: UiRuntime, directory: String, flags: UiFlagCache = null) -> void:
	_flags = flags
	_directory = directory
	_positions = ui.positions
	var cache := ui.font_cache
	name = "LobbyTooltip"
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	z_index = 100
	var style := StyleBoxTexture.new()
	style.texture = cache.texture_from_path(directory.path_join("gfx/interface/tiles_dialog.dds"))
	for side in [SIDE_LEFT, SIDE_TOP, SIDE_RIGHT, SIDE_BOTTOM]:
		style.set_texture_margin(side, 18)
	add_theme_stylebox_override("panel", style)
	var face := cache.font_for("vic_18")
	if face != null:
		_palette.merge(face.get_meta("eu4_text_colors", {}), true)
		_label.add_theme_font_override("normal_font", face)
		_label.add_theme_font_size_override("normal_font_size", int(face.get_meta("eu4_face")))
	_label.add_theme_color_override("default_color", Color.WHITE)
	_label.bbcode_enabled = true
	_label.scroll_active = false
	_label.fit_content = true
	_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_banner.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_banner.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_banner.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	add_child(_banner)
	add_child(_label)
	hide()
	get_viewport().size_changed.connect(func() -> void:
		if visible:
			_place(get_global_mouse_position()))

func bind_tip(control: Control, message: String, tag: String = "") -> void:
	control.tooltip_text = ""
	control.set_meta("lobby_tip_text", message)
	control.set_meta("lobby_tip_flag", tag)
	var enter := _enter.bind(control)
	if not control.mouse_entered.is_connected(enter):
		control.mouse_entered.connect(enter)
		control.mouse_exited.connect(_leave.bind(control))
		control.tree_exiting.connect(_leave.bind(control))
	if _source == control:
		_enter(control)

func _enter(control: Control) -> void:
	var message := str(control.get_meta("lobby_tip_text"))
	if message.is_empty():
		_leave(control)
		return
	_source = control
	var tag := str(control.get_meta("lobby_tip_flag"))
	_banner.texture = null if tag.is_empty() else _flags.get_banner(_directory, tag)
	_banner.visible = _banner.texture != null
	_banner.position = Vector2(18, 16)
	_banner.size = Vector2(64, 64)
	var rich := message
	for code: String in _palette:
		rich = rich.replace("§" + code, "[color=%s]" % _palette[code])
	_label.text = rich.replace("§!", "[/color]")
	var font := _label.get_theme_font("normal_font")
	var font_size := _label.get_theme_font_size("normal_font_size")
	var width := 64.0 if _banner.visible else 32.0
	for line in _label.get_parsed_text().split("\n"):
		width = maxf(width, font.get_string_size(line, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x)
	width = minf(ceilf(width), 364.0)
	_label.position = Vector2(18, 84 if _banner.visible else 16)
	_label.size = Vector2(width, 0)
	_label.size.y = _label.get_content_height()
	size = Vector2(width + 36, _label.position.y + _label.size.y + 16)
	_place(get_global_mouse_position())
	show()

func _leave(control: Control) -> void:
	if _source == control:
		_source = null
		hide()

func _input(event: InputEvent) -> void:
	if visible and event is InputEventMouseMotion:
		_place(event.position)

func _place(mouse: Vector2) -> void:
	var bounds := get_viewport_rect().size
	var threshold: Vector2 = _positions.get("tooltip_offset_change_above_res", Vector2(1960, 1440))
	var offset: Vector2 = _positions.get("tooltip_offset_small", Vector2(21, 24))
	if bounds.x >= threshold.x and bounds.y >= threshold.y:
		offset = _positions.get("tooltip_offset_big", Vector2(42, 48))
	var preferred := mouse + offset
	var before := mouse - offset
	# 边缘可以挡住一个方向：贴底时仍可放在指针右侧，贴右时仍可放在指针下方。
	var spaces := [
		Rect2(0, preferred.y, bounds.x, bounds.y - preferred.y),
		Rect2(preferred.x, 0, bounds.x - preferred.x, bounds.y),
		Rect2(0, 0, bounds.x, before.y),
		Rect2(0, 0, before.x, bounds.y),
	]
	var best_fit := 0.0
	var best_distance := INF
	var best_position := Vector2.ZERO
	for space: Rect2 in spaces:
		if not space.has_area():
			continue
		var fit := minf(1.0, minf(space.size.x / size.x, space.size.y / size.y))
		var pos := preferred.clamp(space.position, (space.end - size * fit).max(space.position))
		var distance := pos.distance_squared_to(preferred)
		if fit > best_fit or (fit == best_fit and distance < best_distance):
			best_fit = fit
			best_distance = distance
			best_position = pos
	if best_fit > 0.0:
		scale = Vector2.ONE * best_fit
		position = best_position
