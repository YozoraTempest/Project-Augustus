# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal selected(path: String)
signal failed(message: String)

const SAVE_DIRECTORY := "user://saves"
const EXTENSION := ".augustus"
const MONTHS := ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]

var _root := ""
var _relative := ""
var _list: ScrollContainer
var _templates: UiRuntime
var _wide := ""
var _flags: UiFlagCache
var _visibility_filter := true
var _rows := ButtonGroup.new()
var _show_unsafe := false


func attach(view: UiView, templates: UiRuntime, list_name: String, wide: bool) -> void:
	_list = view.get_control(list_name) as ScrollContainer
	_templates = templates
	_wide = "_wide" if wide else ""
	_flags = UiFlagCache.new(GameSession.assets)
	_list.mouse_filter = Control.MOUSE_FILTER_STOP
	var checkbox := view.get_control("show_unsafe_checkbox") as BaseButton
	if checkbox != null:
		setup_checkbox(view, "show_unsafe_checkbox", checkbox, false)
		checkbox.toggled.connect(_filter_incompatible)


static func setup_checkbox(view: UiView, key: String, checkbox: BaseButton, checked: bool) -> void:
	checkbox.toggle_mode = true
	checkbox.set_pressed_no_signal(checked)
	view.set_sprite_frame(key, 2 if checked else 1)
	checkbox.toggled.connect(func(on: bool) -> void: view.set_sprite_frame(key, 2 if on else 1))


func open(hide_incompatible: bool, root: String = SAVE_DIRECTORY) -> String:
	_root = ProjectSettings.globalize_path(root)
	_relative = ""
	_visibility_filter = hide_incompatible
	var error := DirAccess.make_dir_recursive_absolute(_root)
	if error != OK:
		return tr("AUG_SAVE_FOLDER_ERROR").format({"error": error_string(error)})
	_refresh()
	return ""


func current_directory() -> String:
	return _root if _relative.is_empty() else _root.path_join(_relative)


func _filter_incompatible(show_unsafe: bool) -> void:
	_show_unsafe = show_unsafe
	_refresh()


func _refresh() -> void:
	var host := _list.get_node("Items")
	for child in host.get_children():
		host.remove_child(child)
		child.queue_free()
	_rows = ButtonGroup.new()
	_list.scroll_vertical = 0
	selected.emit("")
	var directory := DirAccess.open(current_directory())
	if directory == null:
		failed.emit(tr("AUG_SAVE_FOLDER_ERROR").format({"error": error_string(DirAccess.get_open_error())}))
		return
	if not _relative.is_empty():
		_add_directory(host, "..", _relative.get_base_dir())
	for name in directory.get_directories():
		if not directory.is_link(name):
			_add_directory(host, name, _relative.path_join(name) if not _relative.is_empty() else name)
	var files: Array[Dictionary] = []
	for name in directory.get_files():
		if name.get_extension().to_lower() != EXTENSION.trim_prefix(".") or directory.is_link(name):
			continue
		var path := current_directory().path_join(name)
		files.append({"name": name, "path": path, "mtime": FileAccess.get_modified_time(path)})
	files.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return a.mtime > b.mtime if a.mtime != b.mtime else a.name.naturalnocasecmp_to(b.name) < 0)
	for file in files:
		var info: Dictionary = GameSession.session.inspect_save(file.path)
		var compatible := str(info.get("error", "")).is_empty()
		if _visibility_filter and not _show_unsafe and not compatible:
			continue
		_add_save(host, file, info, compatible)


func _add_directory(host: Node, name: String, relative: String) -> void:
	var row := _make_row(host, "savedirectoryentry")
	var view := UiView.new(row, null, _templates)
	view.set_text("title", name)
	var button := view.get_control("save_game") as BaseButton
	button.tooltip_text = name
	button.pressed.connect(func() -> void:
		_relative = relative
		_refresh())


func _add_save(host: Node, file: Dictionary, info: Dictionary, compatible: bool) -> void:
	var row := _make_row(host, "savegameentry")
	var view := UiView.new(row, null, _templates)
	var filename: String = file.name.get_basename()
	view.set_text("save_game_title", filename)
	view.set_text("save_game_date", _display_date(str(info.get("date", ""))))
	for key in ["cloud_file", "ironman_icon", "delete_save_file_button"]:
		if view.has_control(key):
			view.set_visible(key, false)
	view.set_visible("unsafe_savegame_icon", not compatible)
	var shield := view.get_control("save_game_shield") as Button
	shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
	shield.focus_mode = Control.FOCUS_NONE
	var tag := str(info.get("country", ""))
	if not tag.is_empty():
		shield.icon = _flags.get_flag(str(info.get("directory", GameSession.game_directory)), tag, shield.get_meta("eu4_sprite", "GFX_shield_small"))
		shield.expand_icon = true
	shield.visible = shield.icon != null
	var button := view.get_control("save_game") as BaseButton
	button.tooltip_text = filename if compatible else "%s\n%s" % [filename, GameSession.assets.localise_eu4(info.get("error_key", "SAVEGAME_ERROR_LOADING"))]
	button.toggle_mode = true
	button.button_group = _rows
	button.pressed.connect(func() -> void: selected.emit(file.path if compatible or not _visibility_filter else ""))
	if button is Button:
		var base := button.get_theme_stylebox("normal")
		if base is StyleBoxTexture:
			var active := base.duplicate() as StyleBoxTexture
			active.modulate_color = Color(1.26, 1.22, 1.07)
			button.add_theme_stylebox_override("pressed", active)
			button.add_theme_stylebox_override("hover_pressed", active)


func _make_row(host: Node, kind: String) -> Control:
	var row := _templates.instance_template(kind + _wide, host)
	row.custom_minimum_size.y = row.size.y
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return row


func _display_date(date: String) -> String:
	var parts := date.split(".")
	if parts.size() != 3 or not int(parts[1]) in range(1, 13):
		return date
	var month := GameSession.assets.localise_eu4(MONTHS[int(parts[1]) - 1])
	return "%02d %s %s" % [int(parts[2]), month, parts[0]]
