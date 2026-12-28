# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal entrance_changed(title: String, seats: int)

const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const WINDOW := "parliament_window"
const DIRTY := AugustusSession.DIRTY_PARLIAMENT | AugustusSession.DIRTY_GOVERNMENT \
	| AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_SCRIPT \
	| AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_MODIFIERS \
	| AugustusSession.DIRTY_ESTATES | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MONARCH_PWR \
	| AugustusSession.DIRTY_AGES | AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MILITARY \
	| AugustusSession.DIRTY_DYNAMIC_COUNTRIES

var _runtime := UiRuntime.new()
var _view: UiView
var _window: Control
var _picker: Control
var _data := {}
var _refresh_id: int
var _entrance_title := ""
var _entrance_seats := 0
var _pending := false
var _dialog: Window


func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_runtime.responsive = true
	add_child(_runtime)
	var loaded := GameSession.assets.load_ui_document(directory, "interface/parliament.gui")
	if not loaded.get("ok", false):
		return
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	if not _runtime.open_spec(document, GameSession.ui_font_cache, WINDOW):
		return
	_runtime.show_window(WINDOW)
	_view = _runtime.view
	_window = _view.get_control(WINDOW)
	if _window == null:
		return
	_window.mouse_filter = Control.MOUSE_FILTER_STOP
	_window.hide()
	_picker = _view.get_control("select_new_issue_window")
	if _picker == null or not _prepare_list("seats_listbox", "seat_entry", _window) \
			or not _prepare_list("list", "new_issue_entry", _picker):
		return
	_view.bind_button("close_button", close)
	_view.bind_button("start_issue", _show_picker.bind(true))
	_view.bind_button("back", _show_picker.bind(false))
	_view.set_disabled("reset_button", true)
	_refresh_id = GameSession.ui_refresh.register(self, [self], _matches, _refresh)


# 独立模板只声明窗口尺寸。纵向容器需要最小高度和首行上方的横幅余量。
func _prepare_list(slot: String, key: String, parent: Control) -> bool:
	var list := _view.get_control_in(parent, slot) as ScrollContainer
	var template := _runtime.top_level_template(key)
	if list == null or template == null:
		return false
	template.custom_minimum_size.y = template.size.y
	var top := 0.0
	for child in template.get_children():
		if child is Control:
			top = minf(top, child.position.y)
	var panel := list.get_theme_stylebox("panel")
	if panel != null and panel.get_margin(SIDE_TOP) < -top:
		var padded := panel.duplicate() as StyleBox
		padded.set_content_margin(SIDE_TOP, -top)
		list.add_theme_stylebox_override("panel", padded)
	return true


func layout(extent: Vector2, factor: float) -> void:
	if _window != null:
		_runtime.fit_window(extent, factor)


func toggle() -> void:
	if _window == null:
		return
	if _window.visible:
		close()
	elif not _entrance_title.is_empty():
		_picker.hide()
		_window.show()
		GameSession.ui_refresh.request(_refresh_id)


func close() -> void:
	_dismiss()
	if _window != null and _window.visible:
		GameSession.ui_tooltip_manager.end_hover_within(self)
		_window.hide()
	_data = {}


func handle_key(event: InputEvent) -> bool:
	if _window == null or not _window.visible or not event.is_action_pressed("ui_cancel"):
		return false
	if _picker.visible:
		_show_picker(false)
	else:
		close()
	return true


func _matches(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	var started := GameSession.is_started()
	if not _window.is_visible_in_tree():
		var entry: Dictionary = GameSession.session.get_parliament_entrance() if started else {}
		_update_entrance(str(entry.get("title", "")), int(entry.get("seat_count", 0)))
		return
	var next: Dictionary = GameSession.session.get_parliament_overview() if started else {}
	if not next.get("eligible", false):
		next = {}
	var seats: Array = next.get("seats", [])
	_update_entrance(str(next.get("title", "")), seats.size())
	if next.is_empty() or (not _data.is_empty() and (change.get("reset", false) \
			or next.get("country") != _data.get("country") \
			or next.get("read_only") != _data.get("read_only"))):
		close()
		return
	if next == _data and not change.is_empty():
		return
	if next != _data:
		_dismiss()
	_data = next
	var issues: Array = next.get("issues", [])
	_view.bind_keyed_list("seats_listbox", "seat_entry", seats, "id", _bind_seat)
	_view.bind_keyed_list("list", "new_issue_entry", issues, "id", _bind_issue, _picker)
	_view.set_control_text(_view.get_control_in(_picker, "title"), str(next.get("picker_title", "")))
	var title := str(next.get("title", ""))
	if next.get("read_only", false):
		title += " · " + GameText.label("OBSERVER")
	_view.set_text("title", title)
	var totals := str(next.get("seat_totals", ""))
	if next.has("balances"):
		totals += "\n" + str(next.balances)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("num_seats"), totals)
	_view.set_text("num_seats", GameText.label("PARL_NUM_SEATS").replace("$NUM$", str(seats.size())))
	_view.set_text("current_issue", _issue_label("PARLIAMENT_CURRENT_ISSUE_TITLE", "debate"))
	var support := tr("AUG_PARLIAMENT_SUPPORT").format({
		"count": next.backing_count, "total": seats.size(), "date": next.started_on
	}) if next.has("debate") else ""
	var detail := (support + "\n" + str(next.get("preview", ""))).strip_edges()
	_view.set_text("current_issue_effect", detail)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control("current_issue_effect"), detail)
	_chance("chance_to_win", "pass_pct", "pass_tip")
	_chance("chance_to_end", "decision_pct", "decision_tip")
	_view.set_text("enacted_modifiers_label", _issue_label("PARLIAMENT_ENACTED_ISSUE_TITLE", "enacted"))
	_view.set_text("enacted_modifiers_effect", GameText.label("PI_GRANTS_ENACTED") \
		.replace("$DATE|Y$", next.until).replace("$COUNTRY|Y$", next.country_name) \
		.replace("$MOD$", next.modifiers) if next.has("enacted") else "")
	_show_picker(_picker.visible and _window.visible and not issues.is_empty())


func _update_entrance(title: String, seats: int) -> void:
	if title != _entrance_title or seats != _entrance_seats:
		_entrance_title = title
		_entrance_seats = seats
		entrance_changed.emit(title, seats)


func _chance(key: String, value: String, tip: String) -> void:
	_view.set_text(key, str(_data.get(value, "")))
	for slot in [key, key + "_label"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), str(_data.get(tip, "")))


func _issue_label(key: String, field: String) -> String:
	return GameText.label(key).replace("$NAME|Y$", _data[field]) if _data.has(field) else ""


func _show_picker(opened: bool) -> void:
	_picker.visible = opened
	for key in ["chance_to_win", "chance_to_win_label"]:
		_view.set_visible(key, not opened and _data.has("pass_pct"))
	for key in ["chance_to_end", "chance_to_end_label"]:
		_view.set_visible(key, not opened and _data.has("decision_pct"))
	for key in ["present_debate_slot", "current_issue", "current_issue_effect"]:
		_view.set_visible(key, not opened and _data.has("debate"))
	for key in ["previous_debate_slot", "enacted_modifiers_label", "enacted_modifiers_effect"]:
		_view.set_visible(key, not opened and _data.has("enacted"))
	for key in ["title", "num_seats", "seats_listbox", "reset_button", "close_button"]:
		_view.set_visible(key, not opened)
	_view.set_visible("start_issue", not opened and not _data.has("debate"))
	var browse: bool = not _data.get("issues", []).is_empty()
	_view.set_button_text("start_issue", tr("AUG_PARLIAMENT_BROWSE") if browse else GameText.label("START_DEBATE"))
	_view.set_disabled("start_issue", not browse)


func _bind_seat(row: Control, seat: Dictionary, fresh: bool) -> void:
	_view.set_control_text(_view.get_control_in(row, "province"), seat.province)
	var button := _view.get_control_in(row, "bribe_button") as Button
	if button == null:
		return
	if fresh:
		_view.bind_button_in_any(row, ["bribe_button"], _choose.bind("seats", seat.id))
	button.visible = seat.has("backing")
	button.disabled = _pending or not seat.has("order")
	if not button.visible:
		return
	_view.set_control_frame(button, 2 if seat.backing else 1)
	button.text = str(seat.get("bribe", GameText.label("YES" if seat.backing else "NO")))
	var tip := GameText.label("SEAT_PRO_ISSUE" if seat.backing else "SEAT_AGAINST_ISSUE")
	if seat.has("concession"):
		tip += "\n" + str(seat.concession)
	elif _data.has("balances"):
		tip += "\n" + str(_data.balances)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)


func _bind_issue(row: Control, issue: Dictionary, fresh: bool) -> void:
	_view.set_control_text(_view.get_control_in(row, "name"), issue.name)
	_view.set_control_text(_view.get_control_in(row, "effect"), issue.effect)
	for slot in ["name", "effect", "select_button"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, slot), issue.name + "\n" + issue.effect)
	_view.set_disabled_in_any(row, ["select_button"], _pending or not issue.has("order"))
	if fresh:
		_view.bind_button_in_any(row, ["select_button"], _choose.bind("issues", issue.id))


# 池化行只绑定稳定键。报价可能在同一行上随帧、余额和票型一起刷新。
func _choose(rows: String, id: Variant) -> void:
	if _pending or not _window.visible or _data.get("read_only", true) or is_instance_valid(_dialog):
		return
	for item: Dictionary in _data.get(rows, []):
		if item.id != id or not item.has("order"):
			continue
		GameSession.ui_tooltip_manager.end_hover_within(self)
		if rows == "issues" and _picker.visible:
			_submit("start_parliament_debate", item.order)
		elif rows == "seats" and not _picker.visible:
			var apply := _submit.bind("concede_parliament_seat", item.order)
			_dialog = StockDialog.open(self, item.province, item.concession, apply)
			if _dialog == null:
				var fallback := ConfirmationDialog.new()
				fallback.title = item.province
				fallback.dialog_text = item.concession
				fallback.confirmed.connect(apply)
				fallback.visibility_changed.connect(func() -> void:
					if not fallback.visible:
						fallback.queue_free())
				add_child(fallback)
				_dialog = fallback
				fallback.popup_centered()
		return


func _dismiss() -> void:
	if is_instance_valid(_dialog):
		_dialog.hide()
	_dialog = null


func _submit(kind: String, order: Dictionary) -> void:
	if _pending or not _window.visible or _data.get("read_only", true):
		return
	_pending = true
	await GameSession.dispatch_command(kind, order)
	_pending = false
	if is_inside_tree() and _window.is_visible_in_tree():
		GameSession.ui_refresh.request(_refresh_id)
