# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal closed

const UiValue := preload("res://ui/runtime/ui_value.gd")
const WINDOW := "select_rivals_window"
const ENTRY := "possible_rival_entry"
const COLUMNS := {"name": "LEDGER_COUNTRY", "opinion": "OPINION", "army": "CATEGORY_ARMY",
	"navy": "CATEGORY_NAVY", "rivalled_us": "HINT_RIVAL_TITLE"}
const SORT_BUTTONS := {"rival_name_button": "name", "rival_relations_button": "opinion",
	"rival_army_button": "army", "rival_navy_button": "navy", "rival_rivals_button": "rivalled_us"}

var _view: UiView
var _window: Control
var _list: ScrollContainer
var _back: BaseButton
var _remove: Button
var _status: Control
var _original := false
var _flags: UiFlagCache
var _directory := ""
var _data: Dictionary = {}
var _rows: Array = []
var _choose := Callable()
var _sort_column := "name"
var _descending := false


func setup(runtime: UiRuntime, frame: Control = null) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	visibility_changed.connect(_close_when_hidden)
	_flags = UiFlagCache.new(GameSession.assets)
	_view = runtime.view
	_window = _view.get_control_in(frame, WINDOW) if frame != null else _view.get_control(WINDOW)
	_list = _view.get_control_in(_window, "list") as ScrollContainer
	_back = _view.get_control_in(_window, "back") as BaseButton
	var backdrop := _view.get_control_in(_window, "choose_rivals_bg") as TextureRect
	var template := runtime.top_level_template(ENTRY)
	_original = _list != null and _back != null and backdrop != null and backdrop.texture != null and template != null
	if _window != null:
		UiRuntime.set_window_shown(_window, false)
	if not _original:
		return
	backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	_back.pressed.connect(close)
	GameSession.ui_tooltip_manager.set_text_tooltip(_back, _text("CLOSE_RIVALS_SELECTION"))
	for button_name: String in SORT_BUTTONS:
		var button := _view.get_control_in(_window, button_name) as BaseButton
		if button != null:
			var column: String = SORT_BUTTONS[button_name]
			button.pressed.connect(_sort_by.bind(column))
			GameSession.ui_tooltip_manager.set_text_tooltip(button, _text(COLUMNS[column]))
	if _list is UiBuilder.STOCK_LIST:
		_list.clip_above(_back)
	_remove = Button.new()
	_remove.pressed.connect(_commit.bind(""))
	_window.add_child(_remove)
	var status := Label.new()
	status.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	status.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_window.add_child(status)
	_status = status
	_back.item_rect_changed.connect(_layout_footer)
	backdrop.item_rect_changed.connect(_layout_footer)


func open(directory: String, data: Dictionary, choose: Callable) -> void:
	if _remove == null:
		_mount_fallback()
	_directory = directory
	_choose = choose
	_sort_column = "name"
	_descending = false
	UiRuntime.set_window_shown(_window, true)
	_list.scroll_vertical = 0
	refresh(data)


func refresh(data: Dictionary) -> void:
	if not is_open() or _data == data:
		return
	_data = data
	_rows = data.get("rows", []).duplicate()
	var current := str(data.get("current", ""))
	var cost := int(data.get("cost", 0))
	var reason := str(data.get("reason", ""))
	var current_name := str(data.get("current_name", _text(current)))
	var loading := bool(data.get("loading", false))
	if loading:
		_rows.clear()
	_remove.visible = not current.is_empty()
	_remove.disabled = loading or not bool(data.get("can_remove", false))
	_remove.text = "%s · %d" % [_text("REMOVE_RIVAL"), cost]
	var cost_tip := "%s\n%s: %d" % [_text("REMOVE_RIVAL_DESC"), _text("DIP_POWER"), cost]
	GameSession.ui_tooltip_manager.set_text_tooltip(_remove, cost_tip if reason.is_empty() else cost_tip + "\n" + reason)
	var lock_until := str(data.get("lock_until", ""))
	var status := current_name
	if loading:
		status = "…"
	elif not lock_until.is_empty() and not current.is_empty():
		status = "%s · %s" % [current_name, lock_until]
	elif _rows.is_empty():
		status = _text("no_possible_rivals")
	_view.set_control_text(_status, status)
	GameSession.ui_tooltip_manager.set_text_tooltip(_status, reason if not reason.is_empty() else status)
	if _original:
		_layout_footer()
	_present()


func close() -> void:
	if not is_open():
		return
	GameSession.ui_tooltip_manager.end_hover_within(_window)
	_rows = []
	_choose = Callable()
	_data = {}
	_present()
	UiRuntime.set_window_shown(_window, false)
	closed.emit()


func panel_end() -> Vector2:
	if not _original:
		return _window.get_rect().end
	var backdrop := _view.get_control_in(_window, "choose_rivals_bg")
	return _window.position + backdrop.get_rect().end.max(_back.get_rect().end)


func is_open() -> bool:
	return is_instance_valid(_window) and UiRuntime.is_window_shown(_window)


func handle_key(event: InputEvent) -> bool:
	if is_open() and not event.is_echo() and (event.is_action_pressed("ui_cancel") or
			(event is InputEventKey and event.pressed and event.keycode == KEY_ESCAPE)):
		close()
		return true
	return false


func _close_when_hidden() -> void:
	if not is_visible_in_tree():
		close()


func _layout_footer() -> void:
	# 原版未声明移除按钮；保留 Back 热区，动态操作在它两侧排列。
	var back := _back.get_rect()
	var backdrop := _view.get_control_in(_window, "choose_rivals_bg").get_rect()
	var gap := back.size.y / 4.0
	_remove.size = _remove.get_combined_minimum_size().max(Vector2(0.0, back.size.y))
	_remove.position = Vector2(back.position.x - gap - _remove.size.x, back.position.y)
	_status.position = Vector2(back.end.x + gap, back.position.y)
	_status.size = Vector2(maxf(0.0, backdrop.end.x - _status.position.x - gap), back.size.y)


func _mount_fallback() -> void:
	var runtime := UiRuntime.new()
	add_child(runtime)
	var row := UiSpec.button(ENTRY)
	runtime.open_spec(UiSpec.document("rival_picker_fallback", [
		UiSpec.panel("rival_picker_fallback", {"gap": 8, "padding": [14, 14, 14, 14], "theme_token": "panel.card"}, [
			UiSpec.text("title", {"text": _text("SELECT_RIVAL_TITLE"), "theme_token": "text.heading"}),
			UiSpec.text("status"),
			UiSpec.list("list", {"min_size": Vector2(440, 260), "item_template": row}),
			UiSpec.row("actions", {"gap": 8}, [UiSpec.button("remove"), UiSpec.button("back", {"text": _text("BACK")})]),
		]),
	], {ENTRY: row}), GameSession.ui_font_cache)
	_view = runtime.view
	_window = _view.get_control("rival_picker_fallback")
	_window.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
	_window.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_window.grow_vertical = Control.GROW_DIRECTION_BOTH
	_window.mouse_filter = Control.MOUSE_FILTER_STOP
	_list = _view.get_control_in(_window, "list") as ScrollContainer
	_status = _view.get_control_in(_window, "status")
	_remove = _view.get_control_in(_window, "remove") as Button
	_remove.pressed.connect(_commit.bind(""))
	_view.bind_button_in_any(_window, ["back"], close)


func _sort_by(column: String) -> void:
	_descending = not _descending if _sort_column == column else column != "name"
	_sort_column = column
	_list.scroll_vertical = 0
	_present()


func _present() -> void:
	_rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var order := 0
		if _sort_column == "name":
			order = str(a.get("name", "")).naturalnocasecmp_to(str(b.get("name", "")))
		else:
			var left := _sort_value(a)
			var right := _sort_value(b)
			order = -1 if left < right else (1 if left > right else 0)
		if order == 0:
			return str(a.tag) < str(b.tag)
		return order > 0 if _descending else order < 0)
	_view.bind_keyed_list("list", ENTRY, _rows, "tag", _bind_row, _window)


func _sort_value(row: Dictionary) -> float:
	if _sort_column == "rivalled_us":
		return 1.0 if row.get("rivalled_us", false) else 0.0
	if row.get(_sort_column + "_none", false):
		return -INF
	return float(row.get("opinion" if _sort_column == "opinion" else _sort_column + "_pct", 0))


func _bind_row(row: Control, item: Dictionary) -> void:
	var tag := str(item.tag)
	var current := str(_data.get("current", ""))
	var selectable := bool(item.get("can_select", false)) and (current.is_empty() or bool(_data.get("can_remove", false)))
	var reason := str(item.get("reason", ""))
	var tip := _text("CLICK_RIVAL_SELECTION") if selectable else (reason if not reason.is_empty() else str(_data.get("reason", "")))
	if selectable and not current.is_empty():
		tip = GameSession.assets.localisation_source("CLICK_RIVAL_SELECTION_REPLACE")
		if tip.is_empty():
			tip = _text("CLICK_RIVAL_SELECTION")
		tip = tip.replace("$COUNTRY$", str(_data.get("current_name", _text(current)))).replace("$VAL$", str(_data.get("cost", 0)))
	for field: String in ["army_tip", "navy_tip"]:
		if item.has(field):
			tip += ("\n" if not tip.is_empty() else "") + str(item[field])
	row.set_meta("rival_tag", tag)
	row.set_meta("rival_selectable", selectable)
	if not _original:
		var button := row as Button
		button.text = "%s  ·  %s %s  ·  %s %s  ·  %s %s%s" % [item.name,
			_text("OPINION"), item.opinion, _text("CATEGORY_ARMY"), item.army, _text("CATEGORY_NAVY"), item.navy,
			"  ·  " + _text("HINT_RIVAL_TITLE") if item.get("rivalled_us", false) else ""]
		button.icon = _flags.get_flag(_directory, tag, "GFX_flag_small") if not _directory.is_empty() else null
		_bind_candidate_button(button, row, selectable, tip)
		return
	for column: String in ["name", "opinion", "army", "navy"]:
		var cell := _view.get_control_in(row, column)
		if cell != null:
			cell.mouse_filter = Control.MOUSE_FILTER_IGNORE
			var value := str(item.get(column, ""))
			if column == "opinion":
				var opinion := int(item.opinion)
				value = UiValue.styled("%+d" % opinion, "threshold", opinion)
			elif item.has(column + "_pct"):
				value = UiValue.compare(value, float(item[column + "_pct"]), 0.0, true, true)
			elif item.get(column + "_none", false):
				value = UiValue.positive(value)
			_view.set_control_text(cell, value)
	var rival := _view.get_control_in(row, "is_our_rival")
	if rival != null:
		rival.visible = bool(item.get("rivalled_us", false))
		rival.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var flag := _view.get_control_in(row, "flag") as BaseButton
	if flag != null:
		var art := _flags.bind_button(flag, _directory, tag, str(flag.get_meta("eu4_sprite", "GFX_flag_small")))
		UiFlagCache.fit_host(flag, art)
		flag.visible = art != null
		_bind_candidate_button(flag, row, selectable, tip)
	var action := _view.get_control_in(row, "button_action") as BaseButton
	if action != null:
		_bind_candidate_button(action, row, selectable, tip)
	row.modulate = Color.WHITE if selectable else Color(0.62, 0.62, 0.62)


func _bind_candidate_button(button: BaseButton, row: Control, selectable: bool, tip: String) -> void:
	var pressed := _commit_row.bind(row)
	if not button.pressed.is_connected(pressed):
		button.pressed.connect(pressed)
	button.disabled = not selectable
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)


func _commit_row(row: Control) -> void:
	if bool(row.get_meta("rival_selectable", false)):
		_commit(str(row.get_meta("rival_tag")))


func _commit(tag: String) -> void:
	if not _choose.is_valid() or (tag.is_empty() and (_remove.disabled or not _remove.visible)):
		return
	var choose := _choose
	close()
	choose.call(tag)


func _text(key: String) -> String:
	return GameText.label(key) if not key.is_empty() else ""
