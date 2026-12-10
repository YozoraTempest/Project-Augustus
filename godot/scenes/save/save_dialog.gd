# SPDX-License-Identifier: GPL-3.0-only
extends Window
class_name GameSaveDialog

signal file_selected(path: String)

const SAVE_BROWSER := preload("res://scenes/save/save_browser.gd")

var file_mode := FileDialog.FILE_MODE_OPEN_FILE
var compressed := true
var _was_paused := false
var _opened := false
var _runtime: UiRuntime
var _row_templates: UiRuntime
var _browser: Node
var _filename: LineEdit
var _action: BaseButton
var _selected_path := ""
var _candidate_path := ""
var _confirm: ConfirmationDialog
var _notice: AcceptDialog


func _ready() -> void:
	close_requested.connect(hide)
	visibility_changed.connect(func() -> void:
		if not visible:
			_restore_processing())
	window_input.connect(_on_window_input)
	_confirm = ConfirmationDialog.new()
	_confirm.confirmed.connect(func() -> void: _finish(_candidate_path))
	add_child(_confirm)
	_notice = AcceptDialog.new()
	add_child(_notice)


func open_for_saving(suggested_name: String) -> String:
	return _open(FileDialog.FILE_MODE_SAVE_FILE, suggested_name)


func open_for_loading() -> String:
	return _open(FileDialog.FILE_MODE_OPEN_FILE, "")


func _open(mode: FileDialog.FileMode, suggested_name: String) -> String:
	if _opened:
		return ""
	file_mode = mode
	var saving := mode == FileDialog.FILE_MODE_SAVE_FILE
	if _runtime != null:
		_runtime.free()
	_runtime = UiRuntime.new()
	add_child(_runtime)
	var panel := "save" if saving else "load"
	var path := "interface/ingame%smenu.gui" % panel
	var loaded := GameSession.assets.load_ui_document(GameSession.game_directory, path)
	if not loaded.ok:
		return "无法读取存档菜单布局"
	_confirm.title = GameSession.assets.localise_eu4("CONFIRMSAVETITLE")
	_confirm.ok_button_text = GameSession.assets.localise_eu4("OK")
	_confirm.cancel_button_text = GameSession.assets.localise_eu4("CANCEL")
	_notice.title = GameSession.assets.localise_eu4("SAVEGAME_ERROR_WRITING" if saving else "SAVEGAME_ERROR_LOADING")
	_notice.ok_button_text = _confirm.ok_button_text
	GameSession.ui_font_cache.use_directory(GameSession.game_directory)
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window("menu_" + panel)
	if _row_templates == null:
		loaded = GameSession.assets.load_ui_document(GameSession.game_directory, "interface/frontend.gui")
		if not loaded.ok:
			return "无法读取存档列表布局"
		document = loaded.document.duplicate()
		document.roots = []
		_row_templates = UiRuntime.new()
		add_child(_row_templates)
		_row_templates.open_spec(document, GameSession.ui_font_cache)
		_row_templates.hide()
	var view := _runtime.view
	view.set_visible("disk_quota", false)
	view.set_disabled("cloudgames_tab", true)
	view.set_sprite_frame("localgames_tab", 2)
	view.get_control("cloudgames_tab").modulate = Color(0.62, 0.62, 0.62)
	view.set_tooltip("cloudgames_tab", GameSession.assets.localise_eu4("SOCIAL_STATUS_UNAVAILABLE"))
	view.get_control("cloudgames_label").modulate = Color(0.62, 0.62, 0.62)
	view.bind_button("cancel", hide)
	view.bind_button(panel, _submit)
	_action = view.get_control(panel) as BaseButton
	var art := view.get_control("save_load_game_bg")
	_filename = view.get_control("game_name") as LineEdit if saving else null
	if saving:
		_style_filename(art)
		_filename.text = suggested_name.get_basename() if suggested_name.ends_with(SAVE_BROWSER.EXTENSION) else suggested_name
		_filename.text_changed.connect(func(_value: String) -> void: _update_action())
		_filename.text_submitted.connect(func(_value: String) -> void: _submit())
		var checkbox := view.get_control("checkbox_compressed") as BaseButton
		SAVE_BROWSER.setup_checkbox(view, "checkbox_compressed", checkbox, compressed)
		checkbox.toggled.connect(func(on: bool) -> void: compressed = on)
	_browser = SAVE_BROWSER.new()
	_runtime.add_child(_browser)
	_browser.attach(view, _row_templates, "games", true)
	_browser.selected.connect(_select)
	_browser.failed.connect(_show_notice)
	var error: String = _browser.open(not saving)
	if not error.is_empty():
		return error
	_was_paused = get_tree().paused
	_opened = true
	get_tree().paused = true
	var bounds := art.size
	var available := get_tree().root.get_visible_rect().size - Vector2(20, 20)
	var factor := minf(AppSettings.gui_scale, minf(available.x / bounds.x, available.y / bounds.y))
	_runtime.focus.set_anchors_preset(Control.PRESET_TOP_LEFT)
	_runtime.focus.position = -art.position
	_runtime.scale = Vector2.ONE * factor
	var popup_size := Vector2i((bounds * factor).ceil())
	popup_centered(popup_size)
	size = popup_size
	if _filename != null:
		_filename.grab_focus()
		_filename.caret_column = _filename.text.length()
	else:
		(view.get_control("cancel") as BaseButton).grab_focus()
	return ""


func _style_filename(art: Control) -> void:
	# 金框已经画在存档底图上；透明编辑区贴合金框。
	var style := StyleBoxEmpty.new()
	style.content_margin_left = 5
	style.content_margin_right = 5
	for state in ["normal", "read_only", "focus"]:
		_filename.add_theme_stylebox_override(state, style)
	_filename.position = art.position + Vector2(108, 378)
	_filename.size = Vector2(282, 27)


func _on_window_input(event: InputEvent) -> void:
	if event.is_action_pressed("ui_cancel") and not event.is_echo():
		set_input_as_handled()
		hide()


func _select(path: String) -> void:
	_selected_path = path
	if _filename != null and not path.is_empty():
		_filename.text = path.get_file().get_basename()
	_update_action()


func _update_action() -> void:
	if _filename == null:
		_action.disabled = _selected_path.is_empty()
	else:
		_action.disabled = _filename.text.strip_edges().is_empty()


func _submit() -> void:
	if _filename == null:
		if not _selected_path.is_empty():
			_finish(_selected_path)
		return
	var filename := _filename.text.strip_edges()
	if not filename.is_valid_filename() or filename in [".", ".."] or filename.ends_with("."):
		_show_notice("请输入有效的存档名，不能包含路径或以点结尾。")
		return
	if not filename.to_lower().ends_with(SAVE_BROWSER.EXTENSION):
		filename += SAVE_BROWSER.EXTENSION
	var directory := DirAccess.open(_browser.current_directory())
	if directory == null:
		_show_notice("无法打开存档目录：" + error_string(DirAccess.get_open_error()))
		return
	var path := directory.get_current_dir().path_join(filename)
	if directory.is_link(filename):
		_show_notice("请选择普通文件名，不能覆盖链接。")
		return
	if FileAccess.file_exists(path):
		_candidate_path = path
		_confirm.dialog_text = GameSession.assets.localise_eu4("CONFIRMSAVETEXT").replace("$NAME$", filename)
		_confirm.popup_centered()
		return
	_finish(path)


func _finish(path: String) -> void:
	hide()
	file_selected.emit(path)


func _show_notice(message: String) -> void:
	_notice.dialog_text = message
	_notice.popup_centered()


func _restore_processing() -> void:
	if _opened:
		get_tree().paused = _was_paused
		_opened = false


func _exit_tree() -> void:
	_restore_processing()
