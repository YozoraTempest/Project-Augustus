# SPDX-License-Identifier: GPL-3.0-only
extends Window
class_name GameSaveDialog

signal file_selected(path: String)
signal open_changed

const SAVE_BROWSER := preload("res://scenes/save/save_browser.gd")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")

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
var _local_picker: FileDialog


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


func is_open() -> bool:
	return _opened


func _open(mode: FileDialog.FileMode, suggested_name: String) -> String:
	if _opened:
		return ""
	file_mode = mode
	var saving := mode == FileDialog.FILE_MODE_SAVE_FILE
	if _runtime != null:
		_runtime.free()
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	var panel := "save" if saving else "load"
	var path := "interface/ingame%smenu.gui" % panel
	var loaded := GameSession.assets.load_ui_document(GameSession.game_directory, path)
	_confirm.title = GameSession.assets.localise_eu4("CONFIRMSAVETITLE")
	_confirm.ok_button_text = GameSession.assets.localise_eu4("OK")
	_confirm.cancel_button_text = GameSession.assets.localise_eu4("CANCEL")
	_notice.title = GameSession.assets.localise_eu4("SAVEGAME_ERROR_WRITING" if saving else "SAVEGAME_ERROR_LOADING")
	_notice.ok_button_text = _confirm.ok_button_text
	if not loaded.ok:
		return _open_local(saving, suggested_name)
	var definition: Dictionary = loaded.document.templates.get("menu_" + panel, {})
	if definition.is_empty():
		return _open_local(saving, suggested_name)
	GameSession.ui_font_cache.use_directory(GameSession.game_directory)
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window("menu_" + panel)
	if _row_templates == null:
		loaded = GameSession.assets.load_ui_document(GameSession.game_directory, "interface/frontend.gui")
		if not loaded.ok:
			return _open_local(saving, suggested_name)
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
		for child: Dictionary in definition.children:
			if child.name == "game_name":
				_style_filename(child.extensions)
				break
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
	_pause_processing()
	var bounds := art.size
	var screen := get_tree().root.get_visible_rect().size
	var factor := minf(AppSettings.gui_scale, minf(screen.x / bounds.x, screen.y / bounds.y))
	_runtime.fit_window(screen, factor)
	# 窗口宿主裁在背景边缘，弹出位置仍由原版锚点和背景偏移决定。
	var art_origin := (_runtime.focus.position + art.position) * factor
	_runtime.position = -art_origin
	var popup_size := Vector2i((bounds * factor).ceil())
	popup_centered(popup_size)
	size = popup_size
	position += Vector2i((art_origin - (screen - Vector2(popup_size)) * 0.5).round())
	if _filename != null:
		_filename.grab_focus()
		_filename.caret_column = _filename.text.length()
	else:
		(view.get_control("cancel") as BaseButton).grab_focus()
	return ""


func _open_local(saving: bool, suggested_name: String) -> String:
	_runtime.free()
	_runtime = null
	var directory := ProjectSettings.globalize_path(SAVE_BROWSER.SAVE_DIRECTORY)
	var error := DirAccess.make_dir_recursive_absolute(directory)
	if error != OK:
		return tr("AUG_SAVE_FOLDER_ERROR").format({"error": error_string(error)})
	var picker := FileDialog.new()
	_local_picker = picker
	picker.name = "LocalSavePicker"
	picker.access = FileDialog.ACCESS_FILESYSTEM
	picker.file_mode = file_mode
	picker.current_dir = directory
	picker.root_subfolder = directory
	picker.filters = PackedStringArray(["*.augustus"])
	if saving:
		picker.current_file = suggested_name if suggested_name.ends_with(SAVE_BROWSER.EXTENSION) else suggested_name + SAVE_BROWSER.EXTENSION
	picker.process_mode = Node.PROCESS_MODE_ALWAYS
	picker.transient = true
	picker.exclusive = true
	get_parent().add_child(picker)
	_pause_processing()
	picker.visibility_changed.connect(func() -> void:
		if not picker.visible:
			_restore_processing()
			_local_picker = null
			picker.queue_free())
	picker.file_selected.connect(_select_local_file.bind(saving), CONNECT_DEFERRED)
	picker.popup_centered_ratio(0.65)
	return ""


func _select_local_file(path: String, saving: bool) -> void:
	var directory := DirAccess.open(path.get_base_dir())
	if directory == null or directory.is_link(path.get_file()):
		_show_notice(tr("AUG_SAVE_REGULAR_FILE"))
		return
	if not path.to_lower().ends_with(SAVE_BROWSER.EXTENSION):
		_show_notice(tr("AUG_SAVE_EXTENSION").format({"extension": SAVE_BROWSER.EXTENSION}))
		return
	if not saving:
		var info := GameSession.session.inspect_save(path)
		if not str(info.get("error", "")).is_empty():
			_show_notice(GameSession.assets.localise_eu4(info.get("error_key", "SAVEGAME_ERROR_LOADING")))
			return
	file_selected.emit(path)


func _style_filename(extensions: Array) -> void:
	# 金框画在底图上，只替换编辑框的样式。
	var style := StyleBoxEmpty.new()
	for field: Dictionary in extensions:
		if str(field.key).to_lower() != "bordersize" or field.value.type != "object":
			continue
		for axis: Dictionary in field.value.value:
			var width := float(axis.value.value)
			if str(axis.key).to_lower() == "x":
				style.content_margin_left = width
				style.content_margin_right = width
			else:
				style.content_margin_top = width
				style.content_margin_bottom = width
	for state in ["normal", "read_only", "focus"]:
		_filename.add_theme_stylebox_override(state, style)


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
		_show_notice(tr("AUG_SAVE_VALID_NAME"))
		return
	if not filename.to_lower().ends_with(SAVE_BROWSER.EXTENSION):
		filename += SAVE_BROWSER.EXTENSION
	var directory := DirAccess.open(_browser.current_directory())
	if directory == null:
		_show_notice(tr("AUG_SAVE_FOLDER_ERROR").format({"error": error_string(DirAccess.get_open_error())}))
		return
	var path := directory.get_current_dir().path_join(filename)
	match GameSession.session.save_destination_status(path):
		"new":
			_finish(path)
		"existing":
			_candidate_path = path
			var message := GameSession.assets.localise_eu4("CONFIRMSAVETEXT").replace("$NAME$", filename)
			if STOCK_DIALOG.open(self, _confirm.title, message, _finish.bind(path)) == null:
				_confirm.dialog_text = message
				_confirm.popup_centered()
		"link":
			_show_notice(tr("AUG_SAVE_LINK"))
		_:
			_show_notice(tr("AUG_SAVE_REGULAR_FILE"))


func _finish(path: String) -> void:
	hide()
	file_selected.emit(path)


func _show_notice(message: String) -> void:
	if STOCK_DIALOG.open(self if visible else get_parent(), _notice.title, message) == null:
		_notice.dialog_text = message
		_notice.popup_centered()


func _pause_processing() -> void:
	_was_paused = get_tree().paused
	_opened = true
	get_tree().paused = true
	open_changed.emit()


func _restore_processing() -> void:
	if _opened:
		_opened = false
		get_tree().paused = _was_paused
		open_changed.emit()


func _exit_tree() -> void:
	if is_instance_valid(_local_picker):
		_local_picker.queue_free()
	_restore_processing()
