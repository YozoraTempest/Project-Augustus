# SPDX-License-Identifier: GPL-3.0-only
extends ColorRect

const GUI_FILE := preload("res://ui/runtime/ui_runtime.gd")
const ILLUSTRATIONS := ["load_11.dds", "load_12.dds", "load_13.dds", "load_15.dds"]

@onready var artwork: TextureRect = $Artwork
@onready var incoming: TextureRect = $Incoming

var _directory := ""
var _art_index := 0
var _tips: Array[String] = []
var _tip_index := 0
var _stage_key := ""
var _art_time := 0
var _tip_time := 0
var _assets: AugustusAssetBridge
var _gui: UiRuntime
var _stage: RichTextLabel
var _tip: RichTextLabel


func run(directory: String, mods: PackedStringArray = PackedStringArray()) -> String:
	_directory = directory.strip_edges()
	if not DirAccess.dir_exists_absolute(_directory):
		return tr("AUG_DIRECTORY_MISSING")
	var session := GameSession.session
	mods = AppSettings.normalize_mods(mods)
	var cold := not (GameSession.has_game() and not GameSession.is_started()
		and mods == GameSession.requested_mods
		and _directory.replace("\\", "/").trim_suffix("/").to_lower() == GameSession.game_directory.replace("\\", "/").trim_suffix("/").to_lower())
	if cold:
		var error := session.begin_opening_with_mods(_directory, mods)
		if not error.is_empty():
			return tr("AUG_LOAD_ERROR").format({"error": error})
		_assets = GameSession.assets.for_content(_directory)
	else:
		_directory = GameSession.game_directory
		_assets = GameSession.assets
	_art_index = randi_range(0, ILLUSTRATIONS.size() - 1)
	artwork.texture = _painting()
	await _draw_status()
	# 标题曲在加载期间开始；同目录换模组时，旧的内容视图继续服务直到提交。
	var opening_audio := cold and _assets.content_identity(_directory) == GameSession.assets.content_identity(_directory)
	if opening_audio:
		GameSession.ui_feedback.use_directory(_directory, GameSession.assets)
	_build_overlay()
	if cold:
		while not session.opening_is_prepared():
			_set_stage(session.opening_stage_key())
			await get_tree().process_frame
		_set_stage("LOAD_GFX_PDXMAP_TEXTURES")
		await _draw_status()
		var error := GameSession.finish_opening(_directory)
		if not error.is_empty():
			if opening_audio:
				if GameSession.has_game():
					GameSession.ui_feedback.use_directory(GameSession.game_directory, GameSession.assets)
				else:
					GameSession.ui_feedback.use_directory("", null)
			return tr("AUG_LOAD_ERROR").format({"error": error})
		GameSession.requested_mods = mods
	_set_stage("LOADING_GUI_DEF")
	await _draw_status()
	return ""


## 将原版提示窗口留在菜单地图上；提示淡出时再显示同区域的底部按钮。
func keep_tip(menu: Control, finished: Callable) -> bool:
	if _tip == null or _tips.is_empty():
		queue_free()
		return false
	var tip_window := _gui.find_named("tip")
	for child: Control in _gui.focus.get_children():
		if child != tip_window:
			child.hide()
	artwork.hide()
	incoming.hide()
	color.a = 0.0
	mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
	menu.tree_exiting.connect(queue_free, CONNECT_ONE_SHOT)
	menu.ready.connect(func() -> void:
		move_to_front.call_deferred()
		var fade := create_tween()
		fade.tween_interval(1.0)
		fade.tween_property(tip_window, "modulate:a", 0.0, 0.55)
		fade.tween_callback(finished)
		fade.tween_callback(queue_free), CONNECT_ONE_SHOT)
	return true


func _build_overlay() -> void:
	_gui = GUI_FILE.new()
	_gui.responsive = true
	add_child(_gui)
	if not _gui.open(_directory, "interface/load_screen.gui", _assets):
		push_warning("无法读取 EU4 加载界面：interface/load_screen.gui")
		return
	_gui.show_window("load_screen")
	_stage = _gui.find_named("text", _gui.find_named("status")) as RichTextLabel
	_tip = _gui.find_named("text", _gui.find_named("tip")) as RichTextLabel
	_tips.assign(_assets.loading_tips(_directory))
	_tips.shuffle()
	for label in [_stage, _tip]:
		if label != null:
			label.add_theme_color_override("default_color", Color.WHITE)
			label.add_theme_color_override("font_shadow_color", Color(0.05, 0.04, 0.02, 0.9))
	if _tip != null:
		_show_tip()
	_tip_time = Time.get_ticks_msec()
	_art_time = _tip_time
	resized.connect(_fit_overlay)
	AppSettings.gui_scale_changed.connect(_fit_overlay)
	_fit_overlay()


func _fit_overlay() -> void:
	var factor := AppSettings.gui_scale
	for name in ["bg_load_screen2", "bg_load_screen"]:
		var art := _gui.find_named(name)
		if art != null and art.size.x > 0.0:
			factor = minf(factor, size.x / art.size.x)
	_gui.fit_window(size, factor)


func _show_tip() -> void:
	if _tip == null or _tips.is_empty():
		return
	UiRichText.set_source(_tip, _tips[_tip_index], _gui.font_cache)
	_tip_index = (_tip_index + 1) % _tips.size()


func _set_stage(key: String) -> void:
	if key != _stage_key:
		_stage_key = key
		if _stage != null:
			_stage.text = _assets.localise_eu4(key)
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
	return _assets.load_texture("gfx/loadingscreens".path_join(ILLUSTRATIONS[_art_index]))


func _draw_status() -> void:
	await get_tree().process_frame
	await get_tree().process_frame
