# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal entrance_changed(title: String, seats: int)

const WINDOW := "parliament_window"
const DIRTY := AugustusSession.DIRTY_PARLIAMENT | AugustusSession.DIRTY_GOVERNMENT \
	| AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_SCRIPT \
	| AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_MODIFIERS

var _runtime := UiRuntime.new()
var _view: UiView
var _window: Control
var _picker: Control
var _data := {}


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
	# 查询只有最短期限后的月度结束参数，不能据此标注当前胜率或结束率。
	for key in ["chance_to_win_label", "chance_to_win", "chance_to_end_label", "chance_to_end"]:
		_view.set_visible(key, false)
	GameSession.ui_refresh.register(self, [self], _matches, _refresh)
	_refresh({})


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
	if _window.visible:
		close()
	elif not _data.is_empty():
		_window.show()
		_show_picker(false)


func close() -> void:
	if _window != null and _window.visible:
		GameSession.ui_tooltip_manager.end_hover_within(self)
		_window.hide()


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
	var next: Dictionary = GameSession.session.get_parliament_overview() if GameSession.is_started() else {}
	if not next.get("eligible", false):
		next = {}
	if change.get("reset", false) or next.get("country") != _data.get("country") \
			or next.get("read_only") != _data.get("read_only"):
		close()
	if next == _data:
		return
	_data = next
	var seats: Array = next.get("seats", [])
	var issues: Array = next.get("issues", [])
	entrance_changed.emit(str(next.get("title", "")), seats.size())
	_view.bind_keyed_list("seats_listbox", "seat_entry", seats, "id", _bind_seat)
	_view.bind_keyed_list("list", "new_issue_entry", issues, "id", _bind_issue, _picker)
	_view.set_control_text(_view.get_control_in(_picker, "title"), str(next.get("picker_title", "")))
	var title := str(next.get("title", ""))
	if next.get("read_only", false):
		title += " · " + GameText.label("OBSERVER")
	_view.set_text("title", title)
	_view.set_tooltip("num_seats", str(next.get("seat_totals", "")))
	_view.set_text("num_seats", GameText.label("PARL_NUM_SEATS").replace("$NUM$", str(seats.size())))
	_view.set_text("current_issue", _issue_label("PARLIAMENT_CURRENT_ISSUE_TITLE", "debate"))
	_view.set_text("current_issue_effect", tr("AUG_PARLIAMENT_SUPPORT").format({
		"count": next.backing_count, "total": seats.size(), "date": next.started_on
	}) if next.has("debate") else "")
	_view.set_text("enacted_modifiers_label", _issue_label("PARLIAMENT_ENACTED_ISSUE_TITLE", "enacted"))
	_view.set_text("enacted_modifiers_effect", GameText.label("PI_GRANTS_ENACTED") \
		.replace("$DATE|Y$", next.until).replace("$COUNTRY|Y$", next.country_name) \
		.replace("$MOD$", next.modifiers) if next.has("enacted") else "")
	_show_picker(_picker.visible and _window.visible and not issues.is_empty())


func _issue_label(key: String, field: String) -> String:
	return GameText.label(key).replace("$NAME|Y$", _data[field]) if _data.has(field) else ""


func _show_picker(opened: bool) -> void:
	_picker.visible = opened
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


func _bind_seat(row: Control, seat: Dictionary, _fresh: bool) -> void:
	_view.set_control_text(_view.get_control_in(row, "province"), seat.province)
	var button := _view.get_control_in(row, "bribe_button") as Button
	button.disabled = true
	button.visible = seat.has("backing")
	if button.visible:
		_view.set_control_frame(button, 2 if seat.backing else 1)
		button.text = GameText.label("YES" if seat.backing else "NO")
		var tip := GameText.label("SEAT_PRO_ISSUE" if seat.backing else "SEAT_AGAINST_ISSUE")
		if seat.has("concession"):
			tip += "\n" + str(seat.concession)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)


func _bind_issue(row: Control, issue: Dictionary, _fresh: bool) -> void:
	var caption := _view.get_control_in(row, "name")
	_view.set_control_text(caption, issue.name)
	GameSession.ui_tooltip_manager.set_text_tooltip(caption, issue.name)
	_view.set_disabled_in_any(row, ["select_button"], true)
