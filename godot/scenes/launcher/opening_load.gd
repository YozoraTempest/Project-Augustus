# SPDX-License-Identifier: GPL-3.0-only
extends Control

const GUI_FILE := preload("res://ui/runtime/ui_runtime.gd")
const ILLUSTRATIONS := ["load_11.dds", "load_12.dds", "load_13.dds", "load_15.dds"]
const DESIGN_SIZE := Vector2(1390, 1278)

@onready var artwork: TextureRect = $Artwork
@onready var incoming: TextureRect = $Incoming

var _directory := ""
var _art_index := 0
var _tips: Array[String] = []
var _tip_index := 0
var _stage_key := ""
var _art_time := 0
var _tip_time := 0
var _gui: UiRuntime
var _stage: RichTextLabel
var _tip: RichTextLabel
var _tip_width := 0.0
var _tip_height := 0.0


func run(directory: String) -> String:
	_directory = directory.strip_edges()
	if not DirAccess.dir_exists_absolute(_directory):
		return "找不到安装目录"
	var session := GameSession.session
	var cold := not (GameSession.has_game() and not GameSession.is_started()
		and _directory.replace("\\", "/").trim_suffix("/").to_lower() == GameSession.game_directory.replace("\\", "/").trim_suffix("/").to_lower())
	if cold:
		var error := session.begin_opening(_directory)
		if not error.is_empty():
			return "载入失败：" + error
	_art_index = randi_range(0, ILLUSTRATIONS.size() - 1)
	artwork.texture = _painting()
	await _draw_status()
	_build_overlay()
	if cold:
		while not session.opening_is_prepared():
			_set_stage(session.opening_stage_key())
			await get_tree().process_frame
		_set_stage("LOAD_GFX_PDXMAP_TEXTURES")
		await _draw_status()
		var error := GameSession.finish_opening(_directory)
		if not error.is_empty():
			return "载入失败：" + error
	_set_stage("LOADING_GUI_DEF")
	await _draw_status()
	return ""


func _build_overlay() -> void:
	_gui = GUI_FILE.new()
	_gui.responsive = true
	add_child(_gui)
	if not _gui.open(_directory, "interface/load_screen.gui", GameSession.assets):
		push_warning("无法读取 EU4 加载界面：interface/load_screen.gui")
		return
	_gui.show_window("load_screen")
	_gui.set_named_visible("bg_load_screen2", false)
	_stage = _gui.find_named("text", _gui.find_named("status")) as RichTextLabel
	_tip = _gui.find_named("text", _gui.find_named("tip")) as RichTextLabel
	_tips.assign(GameSession.assets.loading_tips(_directory))
	_tips.shuffle()
	for label in [_stage, _tip]:
		if label != null:
			label.add_theme_color_override("default_color", Color.WHITE)
			label.add_theme_color_override("font_shadow_color", Color(0.05, 0.04, 0.02, 0.9))
	if _tip != null:
		var ribbon := _gui.find_named("bg_load_screen") as TextureRect
		_tip_width = _tip.size.x
		# 在原文指定的位置排版；上下留相等的丝带边距。
		_tip_height = ribbon.size.y - 2.0 * (_tip.position.y - ribbon.position.y) if ribbon else _tip.size.y
		_tip.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		_show_tip()
	_tip_time = Time.get_ticks_msec()
	_art_time = _tip_time
	resized.connect(_fit_overlay)
	_fit_overlay()


func _fit_overlay() -> void:
	var factor := minf(size.x / DESIGN_SIZE.x, size.y / DESIGN_SIZE.y)
	if factor > 0.0:
		_gui.fit_window(size, factor)


func _show_tip() -> void:
	if _tip == null or _tips.is_empty():
		return
	_tip.text = _tips[_tip_index]
	_tip_index = (_tip_index + 1) % _tips.size()
	var font := _tip.get_theme_font("normal_font")
	var face := _tip.get_theme_font_size("normal_font_size")
	if font == null or face <= 0:
		return
	var factor := 0.86
	# 保留原文换行，以实际字宽将最长的提示也排进丝带。
	while factor > 0.50 and font.get_multiline_string_size(_tip.text, HORIZONTAL_ALIGNMENT_CENTER, _tip_width / factor, face).y * factor > _tip_height:
		factor -= 0.04
	_tip.scale = Vector2.ONE * factor
	_tip.size = Vector2(_tip_width, _tip_height) / factor


func _set_stage(key: String) -> void:
	if key == _stage_key:
		return
	_stage_key = key
	if _stage != null:
		_stage.text = GameSession.assets.localise_eu4(key)
	var now := Time.get_ticks_msec()
	if now - _tip_time >= 5000:
		_tip_time = now
		_show_tip()
	if now - _art_time >= 8000 and is_instance_valid(_stage):
		_art_time = now
		_art_index = (_art_index + 1) % ILLUSTRATIONS.size()
		var next := _painting()
		if next != null:
			incoming.texture = next
			incoming.modulate.a = 0.0
			var fade := create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			fade.tween_property(incoming, "modulate:a", 1.0, 0.7)
			fade.tween_callback(func() -> void:
				artwork.texture = next
				incoming.texture = null)


func _painting() -> Texture2D:
	return GameSession.assets.load_texture(_directory.path_join("gfx/loadingscreens").path_join(ILLUSTRATIONS[_art_index]))


func _draw_status() -> void:
	await get_tree().process_frame
	await get_tree().process_frame
