# SPDX-License-Identifier: GPL-3.0-only
extends Window

signal mods_changed

@onready var rows: VBoxContainer = %Rows
@onready var status: Label = %Status
@onready var warnings: RichTextLabel = %Warnings

var _directory := ""
var _enabled := PackedStringArray()
var _catalog := {}
var _rows := {}


func _ready() -> void:
	_directory = AppSettings.eu4_directory.strip_edges()
	_enabled = AppSettings.enabled_mods.duplicate()
	%Hint.text = tr("AUG_MODS_ORDER_HINT")
	%Import.disabled = _directory.is_empty()
	%Import.pressed.connect(_import_playset)
	%Refresh.pressed.connect(_refresh)
	%Cancel.pressed.connect(queue_free)
	%Save.pressed.connect(_save)
	close_requested.connect(queue_free)
	_refresh()


func _unhandled_key_input(event: InputEvent) -> void:
	if event.is_action_pressed("ui_cancel"):
		set_input_as_handled()
		queue_free()


func _refresh() -> void:
	_catalog.clear()
	if not _directory.is_empty():
		var result := GameSession.assets.discover_mods(_directory)
		for item: Dictionary in result.mods:
			_catalog[item.id] = item
	_build_rows()


func _build_rows() -> void:
	_rows.clear()
	for child in rows.get_children():
		rows.remove_child(child)
		child.queue_free()
	for id in _enabled:
		if not _catalog.has(id):
			_add_row(id, {})
	for id: String in _catalog:
		_add_row(id, _catalog[id])
	if _catalog.is_empty():
		var empty := Label.new()
		empty.text = tr("AUG_MODS_DIRECTORY") if _directory.is_empty() else tr("AUG_MODS_EMPTY")
		rows.add_child(empty)
	_update_order()


func _add_row(id: String, item: Dictionary) -> void:
	var row := HBoxContainer.new()
	rows.add_child(row)
	var check := CheckBox.new()
	check.text = item.get("name", id)
	check.clip_text = true
	check.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	check.button_pressed = _enabled.has(id)
	check.tooltip_text = _tooltip(id, item)
	check.toggled.connect(_toggle.bind(id))
	row.add_child(check)
	var version := Label.new()
	version.custom_minimum_size.x = 120
	version.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	version.text = item.get("supported_version", "")
	row.add_child(version)
	var source := Label.new()
	source.custom_minimum_size.x = 90
	match item.get("source_kind", "missing"):
		"directory": source.text = tr("AUG_MODS_DIR")
		"zip": source.text = tr("AUG_MODS_ZIP")
		_:
			source.text = tr("AUG_MODS_MISSING")
			source.modulate = Color(1.0, 0.65, 0.5)
	row.add_child(source)
	var up := _move_button(row, id, -1)
	var down := _move_button(row, id, 1)
	_rows[id] = {"row": row, "up": up, "down": down}


func _tooltip(id: String, item: Dictionary) -> String:
	var lines := PackedStringArray([id])
	if not item.is_empty():
		lines.append(item.source_path)
		if not item.dependencies.is_empty():
			lines.append(tr("AUG_MODS_DEPENDENCIES").format({"names": ", ".join(item.dependencies)}))
		lines.append_array(item.warnings)
	return "\n".join(lines)


func _move_button(row: HBoxContainer, id: String, delta: int) -> Button:
	var button := Button.new()
	button.text = tr("AUG_MODS_UP") if delta < 0 else tr("AUG_MODS_DOWN")
	button.tooltip_text = tr("AUG_MODS_MOVE_UP") if delta < 0 else tr("AUG_MODS_MOVE_DOWN")
	button.custom_minimum_size.x = 40
	button.pressed.connect(_move.bind(id, delta))
	row.add_child(button)
	return button


func _toggle(checked: bool, id: String) -> void:
	if checked:
		_enabled.append(id)
	else:
		_enabled.remove_at(_enabled.find(id))
	_update_order()


func _move(id: String, delta: int) -> void:
	var index := _enabled.find(id)
	_enabled[index] = _enabled[index + delta]
	_enabled[index + delta] = id
	_update_order()


func _update_order() -> void:
	status.text = ""
	status.tooltip_text = ""
	var order := _enabled.duplicate()
	for id: String in _rows:
		if not _enabled.has(id):
			order.append(id)
	for index in order.size():
		var entry: Dictionary = _rows[order[index]]
		rows.move_child(entry.row, index)
		entry.up.disabled = index == 0 or index >= _enabled.size()
		entry.down.disabled = index >= _enabled.size() - 1
	%Count.text = tr("AUG_MODS_COUNT").format({"count": _enabled.size(), "total": order.size()})
	if not _directory.is_empty():
		var result := GameSession.assets.resolve_mod_order(_directory, _enabled)
		warnings.text = "\n".join(result.warnings)
		warnings.visible = not warnings.text.is_empty()


func _import_playset() -> void:
	var result := GameSession.assets.import_paradox_playset(_directory)
	if result.source not in ["sqlite", "dlc_load"]:
		_update_order()
		status.text = tr("AUG_MODS_IMPORT_FAILED")
		status.tooltip_text = result.error
		return
	_enabled = AppSettings.normalize_mods(result.enabled_mods)
	_refresh()
	status.text = tr("AUG_MODS_IMPORTED").format({
		"source": tr("AUG_MODS_SQLITE") if result.source == "sqlite" else tr("AUG_MODS_DLC_LOAD"),
		"count": _enabled.size(), "missing": result.missing_ids.size(),
	})
	status.tooltip_text = "\n".join(result.missing_ids)
	%List.scroll_vertical = 0


func _save() -> void:
	var error := AppSettings.set_enabled_mods(_enabled)
	if error != OK:
		status.text = tr("AUG_SETTINGS_WRITE_ERROR").format({"error": error_string(error)})
		status.tooltip_text = ""
		return
	mods_changed.emit()
	queue_free()
