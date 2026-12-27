# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const WINDOW := "SubjectInteractionDialog"
const ENTRY := "subject_interaction_entry2"
const TITLE := "UPGRADE_SUBJECT_TYPE"
const ICON := "GFX_upgrade_subject_type_button_icon"

var subject := ""
var _view: UiView
var _window: Control
var _agree: BaseButton
var _decline: BaseButton
var _list: ScrollContainer
var _flags: UiFlagCache
var _directory := ""
var _original := false
var _rows: Array = []
var _selected := ""
var _revoke := false
var _pending := false
var _error := ""
var _submit := Callable()


static func has_native_dialog(source: Dictionary) -> bool:
	var templates: Dictionary = source.get("templates", {})
	if not templates.has_all([WINDOW, ENTRY]):
		return false
	for name: String in ["Title", "Description", "list", "AgreeButton", "DeclineButton"]:
		if Layout.child(templates[WINDOW], name).is_empty():
			return false
	return not Layout.child(templates[ENTRY], "interact_button").is_empty()


func setup(source: Dictionary, origin: Vector2, flags: UiFlagCache, directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_flags = flags
	_directory = directory
	var runtime := UiRuntime.new()
	add_child(runtime)
	var templates: Dictionary = source.get("templates", {})
	if has_native_dialog(source):
		var dialog: Dictionary = templates[WINDOW].duplicate(true)
		Layout.shift(dialog, -origin)
		var mounted := source.duplicate()
		mounted.roots = [dialog]
		mounted.templates = {ENTRY: templates[ENTRY]}
		mounted.coordinate_space = "baseline_1080"
		runtime.open_spec(mounted, GameSession.ui_font_cache)
		_original = true
	else:
		var row := UiSpec.checkbox("interact_button")
		runtime.open_spec(UiSpec.document("subject_upgrade_fallback", [UiSpec.panel(WINDOW,
			{"gap": 8, "padding": [12, 12, 12, 12], "theme_token": "panel.card"}, [
				UiSpec.text("Title"),
				UiSpec.list("list", {"min_size": Vector2(340, 160), "item_template": row}),
				UiSpec.text("Description", {"min_size": Vector2(340, 64)}),
				UiSpec.row("actions", {"gap": 8}, [
					UiSpec.button("AgreeButton", {"text": GameText.label("OK")}),
					UiSpec.button("DeclineButton", {"text": GameText.label("CANCEL")}),
				]),
			])], {ENTRY: row}))
	_view = runtime.view
	_window = _view.get_control(WINDOW)
	_window.mouse_filter = Control.MOUSE_FILTER_STOP
	var art := _view.get_control_in(_window, "Background")
	if art != null:
		art.mouse_filter = Control.MOUSE_FILTER_STOP
	_list = _view.get_control_in(_window, "list") as ScrollContainer
	_agree = _view.get_control_in(_window, "AgreeButton") as BaseButton
	_decline = _view.get_control_in(_window, "DeclineButton") as BaseButton
	_agree.pressed.connect(_confirm)
	_decline.pressed.connect(close)
	_view.set_text_in_any(_window, ["Title"], GameText.label(TITLE))
	UiRuntime.set_window_shown(_window, false)


func open(tag: String, player: String, rows: Array, submit: Callable) -> void:
	subject = tag
	_submit = submit
	_selected = ""
	_error = ""
	if _original:
		_set_shield("LeftShield", player)
		_set_shield("RightShield", tag)
	_list.scroll_vertical = 0
	update_rows(rows)
	UiRuntime.set_window_shown(_window, true)


func close() -> void:
	if subject.is_empty():
		return
	subject = ""
	_selected = ""
	_submit = Callable()
	GameSession.ui_tooltip_manager.end_hover_within(_window)
	UiRuntime.set_window_shown(_window, false)


func handle_key(event: InputEventKey) -> bool:
	if subject.is_empty():
		return false
	var key := event.get_keycode_with_modifiers()
	if key == KEY_NONE:
		return false
	if key == KEY_ESCAPE or key == _button_shortcut(_decline):
		close()
		return true
	if key == KEY_ENTER or key == _button_shortcut(_agree):
		_confirm()
		return true
	return false


func update_rows(rows: Array) -> void:
	_rows = rows
	var selected := _selected_row()
	if selected.is_empty() or bool(selected.active) != _revoke:
		_selected = ""
	_view.bind_keyed_list("list", ENTRY, _rows, "id", _bind_row, _window)
	_update_description()


func _bind_row(row: Control, item: Dictionary, _is_new: bool) -> void:
	var button := (row if not _original else _view.get_control_in(row, "interact_button")) as BaseButton
	var id := str(item.id)
	var label := _choice_title(item)
	var checked := id == _selected
	button.disabled = _pending or not bool(item.allowed)
	button.set_pressed_no_signal(checked)
	if _original:
		row.modulate = Color(0.65, 0.65, 0.65) if button.disabled else Color.WHITE
		if button.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(button, 2 if checked else 1)
		_view.set_text_in_any(row, ["info_text"], label)
		var flag := _view.get_control_in(row, "country_flag") as BaseButton
		if flag != null and flag.get_meta("upgrade_subject_flag", "") != subject:
			flag.mouse_filter = Control.MOUSE_FILTER_IGNORE
			flag.focus_mode = Control.FOCUS_NONE
			var art := _flags.bind_button(flag, _directory, subject, str(flag.get_meta("eu4_sprite", "")))
			UiFlagCache.fit_host(flag, art)
			flag.visible = art != null
			flag.set_meta("upgrade_subject_flag", subject)
	else:
		(button as Button).text = label
	GameSession.ui_tooltip_manager.set_text_tooltip(button, _choice_details(item))
	if not button.has_meta("upgrade_bound"):
		button.pressed.connect(func() -> void: _choose(str(button.get_meta("upgrade_id"))))
		button.set_meta("upgrade_bound", true)
	button.set_meta("upgrade_id", id)


func _choose(id: String) -> void:
	if _pending:
		return
	for item: Dictionary in _rows:
		if item.id == id and bool(item.allowed):
			_selected = id
			_revoke = bool(item.active)
			_error = ""
			update_rows(_rows)
			return


func _selected_row() -> Dictionary:
	for item: Dictionary in _rows:
		if item.id == _selected:
			return item
	return {}


func _update_description() -> void:
	var item := _selected_row()
	_agree.disabled = _pending or item.is_empty() or not bool(item.allowed)
	var text := "" if item.is_empty() else _choice_details(item)
	if not _error.is_empty():
		text = _error + "\n" + text
	_view.set_text_in_any(_window, ["Description"], text)


func _confirm() -> void:
	if not _submit.is_valid() or _agree.disabled:
		return
	var tag := subject
	var id := _selected
	var revoke := _revoke
	_pending = true
	update_rows(_rows)
	var result: Dictionary = await _submit.call(tag, id, revoke)
	_pending = false
	if subject == tag:
		if result.get("ok", false):
			close()
			return
		_error = str(result.get("message", ""))
	if not subject.is_empty():
		update_rows(_rows)


func _set_shield(name: String, tag: String) -> void:
	var shield := _view.get_control_in(_window, name) as TextureRect
	if shield != null:
		shield.texture = _flags.get_flag(_directory, tag, str(shield.get_meta("eu4_sprite", "")))
		Layout.fit_intrinsic_art(shield, shield.texture)


static func _button_shortcut(button: BaseButton) -> Key:
	return OS.find_keycode_from_string(str(button.get_meta("eu4_shortcut", "")))


static func _choice_title(item: Dictionary) -> String:
	var name := str(item.name)
	if bool(item.active):
		var label := GameText.label("RESCIND_UPGRADE_SUBJECT_TYPE_NAME")
		if "$SUBJECTTYPEUPGRADE$" in label:
			return label.replace("$SUBJECTTYPEUPGRADE$", name)
	return name


static func _choice_details(item: Dictionary) -> String:
	var lines := PackedStringArray([_choice_title(item)])
	for key: String in ["cost", "description", "reason"]:
		var line := str(item.get(key, ""))
		if not line.is_empty():
			lines.append(line)
	return "\n".join(lines)
