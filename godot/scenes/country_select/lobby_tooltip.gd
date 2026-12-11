# SPDX-License-Identifier: GPL-3.0-only
extends Panel

var _label := RichTextLabel.new()
var _cache: UiFontCache
var _banner := TextureRect.new()
var _flags: UiFlagCache
var _directory := ""
var _source: Control
var _positions: Dictionary
var _border := Vector2(18, 18)
var _max_width := 400.0

func setup(ui: UiRuntime, directory: String, flags: UiFlagCache = null) -> void:
	_flags = flags
	_directory = directory
	_cache = ui.font_cache
	name = "LobbyTooltip"
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	z_index = 100
	var style := StyleBoxTexture.new()
	var layout := _cache.tooltip_layout(directory)
	_positions = layout.get("positions", ui.positions)
	_border = layout.get("border", _border)
	_max_width = layout.get("width", _max_width)
	style.texture = layout.get("texture")
	for side in [SIDE_LEFT, SIDE_TOP, SIDE_RIGHT, SIDE_BOTTOM]:
		style.set_texture_margin(side, _border.x if side in [SIDE_LEFT, SIDE_RIGHT] else _border.y)
	add_theme_stylebox_override("panel", style)
	var face: Font = layout.get("font")
	if face != null:
		UiType.paint_stock_effect(_label, face)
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
	_banner.position = _border
	_banner.size = Vector2(64, 64)
	UiRichText.set_source(_label, message, _cache)
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_label.autowrap_mode = TextServer.AUTOWRAP_OFF
	var width := minf(maxf(ceilf(_label.get_content_width()), _banner.size.x if _banner.visible else 0.0),
		maxf(_max_width - _border.x * 2.0, 1.0))
	_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_label.position = _border + Vector2(0, _banner.size.y + _border.y * 0.25 if _banner.visible else 0.0)
	_label.size = Vector2(width, 0)
	_label.size.y = _label.get_content_height()
	size = Vector2(width + _border.x * 2.0, _label.position.y + _label.size.y + _border.y)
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
	var rect := UiTooltipManager.placement_rect(get_viewport_rect(), mouse, size, _positions, true)
	scale = Vector2.ONE * (rect.size.x / size.x)
	position = rect.position
