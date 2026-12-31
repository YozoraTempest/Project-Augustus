# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal closed
signal mission_changed

const SOURCE := "interface/navalmissions.gui"
const NODE_SOURCE := "interface/unitpanel_sub.gui"
const ROOT := "navalmissions"
const MISSION_ENTRY := "select_mission_entry"
const NODE_TEMPLATE := "tradenode_entry"
const SORTS := {
	"sort_name": 0,
	"sort_trader": 1,
	"sort_income_indicator": 2,
	"sort_current_power": 3,
}
const SORT_TIPS := {
	"sort_name": ["TRADE_NAME_SORT_TOOLTIP", "Sort by trade node name"],
	"sort_trader": ["TRADE_TRADER_SORT_TOOLTIP", "Sort by merchant presence"],
	"sort_income_indicator": ["TRADE_MISSION_SORT", "Sort by projected income"],
	"sort_current_power": ["TRADE_CURRENT_POWER_SORT", "Sort by current trade power"],
}
const DIRTY := AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_TRADE
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")

var _ui: UiRuntime
var _view: UiView
var _window: Control
var _original := false
var _directory := ""
var _dock: Callable = Callable()
var _fleet_id := 0
var _fleet: Dictionary = {}
var _mission_list: ScrollContainer
var _trade_lists: Control
var _trade_list: ScrollContainer
var _privateer_list: ScrollContainer
var _privateering := false
var _showing_nodes := false
var _quotes: Dictionary = {}
var _sort_key := 0
var _sort_desc := false
var _pending := false
var _subscription := 0
var _fallback_panel: PanelContainer
var _fallback_title: Label
var _fallback_cancel: BaseButton
var _fallback_ui: UiRuntime


func setup(directory: String, dock: Callable = Callable()) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_directory = directory
	_dock = dock
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	if not _mount_original(directory):
		_mount_fallback()
	_subscription = GameSession.ui_refresh.register(self, [_window if _window != null else self], _matches, _refresh)


func _mount_original(directory: String) -> bool:
	if directory.is_empty():
		return false
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has_all([ROOT, MISSION_ENTRY]):
		return false
	var sub := GameSession.assets.load_ui_document(directory, NODE_SOURCE)
	if not sub.ok or not sub.document.templates.has(NODE_TEMPLATE):
		return false
	var window: Dictionary = loaded.document.templates[ROOT].duplicate(true)
	var document: Dictionary = loaded.document.duplicate()
	document.roots = UiBuilder.direct_markers(loaded.document.roots).values() + [window]
	document.templates = loaded.document.templates.duplicate(true)
	document.templates[NODE_TEMPLATE] = sub.document.templates[NODE_TEMPLATE].duplicate(true)
	document.coordinate_space = "baseline_1080"
	_ui = UiRuntime.new()
	_ui.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_ui)
	GameSession.ui_font_cache.use_directory(directory)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_ui.show_window(ROOT)
	_window = _ui.focus
	_view = _ui.view
	_window.mouse_filter = Control.MOUSE_FILTER_STOP
	_mission_list = _view.get_control("mission_listbox") as ScrollContainer
	_trade_lists = _view.get_control("tradenodelists")
	_trade_list = _view.get_control("tradenodelist") as ScrollContainer
	_privateer_list = _view.get_control("privateernodelist") as ScrollContainer
	if _mission_list == null or _trade_list == null or _trade_lists == null:
		_ui.free()
		_ui = null
		_window = null
		return false
	_mission_list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_trade_list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	if _privateer_list != null:
		_privateer_list.visible = false
	_trade_lists.visible = false
	_view.bind_button("close", _on_close)
	_view.set_tooltip("close", _loc("CLOSE"))
	for slot: String in SORTS:
		if _view.has_control(slot):
			_view.bind_button(slot, _on_sort.bind(int(SORTS[slot])))
			var tip: Array = SORT_TIPS[slot]
			_view.set_tooltip(slot, _loc(tip[0]) if not _loc(tip[0]).is_empty() else str(tip[1]))
	_original = true
	UiRuntime.set_window_shown(_window, false)
	return true


func _mount_fallback() -> void:
	_original = false
	_fallback_ui = UiRuntime.new()
	_fallback_ui.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_fallback_ui)
	var row_template := UiSpec.button("naval_trade_fallback_row", {"text": ""})
	_fallback_ui.open_spec(UiSpec.document("naval_mission_fallback", [
		UiSpec.panel("naval_mission_fallback", {"gap": 6, "padding": [14, 14, 14, 14], "theme_token": "panel.card"}, [
			UiSpec.text("fallback_title", {"theme_token": "text.heading"}),
			UiSpec.list("fallback_nodes", {"min_size": Vector2(440, 240), "item_template": row_template}),
			UiSpec.button("fallback_cancel", {"text": tr("AUG_NAVAL_MISSION_CANCEL")}),
			UiSpec.button("fallback_close", {"text": _loc("CLOSE")}),
		]),
	], {"naval_trade_fallback_row": row_template}))
	_view = _fallback_ui.view
	_window = _view.get_control("naval_mission_fallback")
	_fallback_panel = _window as PanelContainer
	_fallback_title = _view.get_control("fallback_title") as Label
	_fallback_cancel = _view.get_control("fallback_cancel") as BaseButton
	if _window != null:
		_window.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		_window.grow_horizontal = Control.GROW_DIRECTION_BOTH
		_window.grow_vertical = Control.GROW_DIRECTION_BOTH
		_window.mouse_filter = Control.MOUSE_FILTER_STOP
		_window.hide()
	_view.bind_button("fallback_close", _on_close)
	_view.bind_button("fallback_cancel", _on_cancel_mission)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(_change: Dictionary) -> void:
	if not is_open() or not _window.is_visible_in_tree():
		return
	_refresh_fleet()
	if _fleet.is_empty():
		close(true)
	elif not _original:
		var mission: Variant = _fleet.get("mission")
		var active := mission is Dictionary and not (mission as Dictionary).is_empty()
		if _fallback_title != null:
			_fallback_title.text = str(mission.get("desc", "")) if active else _loc("SELECT_TRADENODE_PATROL")
		if _fallback_cancel != null:
			_fallback_cancel.visible = active
			_fallback_cancel.disabled = not active or not fleet_can_order(_fleet)
		_load_quotes()
	elif _showing_nodes:
		_load_quotes()
	else:
		_refresh_mission_entries()


func _refresh_fleet() -> void:
	_fleet = {}
	if _fleet_id <= 0:
		return
	for fleet: Dictionary in GameSession.backend.get_fleets():
		if int(fleet.get("id", 0)) == _fleet_id:
			_fleet = fleet
			return


func open(fleet: Dictionary) -> void:
	_privateering = false
	_fleet_id = int(fleet.get("id", 0))
	_quotes = {}
	_present_nodes()
	if _original:
		_showing_nodes = false
		if _trade_lists != null:
			_trade_lists.visible = false
		if _mission_list != null:
			_mission_list.visible = true
		UiRuntime.set_window_shown(_window, true)
		_reposition()
	else:
		_window.show()
	GameSession.ui_refresh.request(_subscription)


func close(force := false) -> void:
	if _pending and not force:
		return
	if _original and _window != null:
		_hide_bars()
		UiRuntime.set_window_shown(_window, false)
	elif _window != null:
		_window.hide()
	_showing_nodes = false
	_fleet_id = 0
	_fleet = {}
	_quotes = {}
	closed.emit()


func is_open() -> bool:
	if _window == null:
		return false
	if _original:
		return UiRuntime.is_window_shown(_window)
	return _window.visible


func reposition() -> void:
	_reposition()


func _reposition() -> void:
	if not _original or _window == null or not _dock.is_valid():
		return
	var point: Variant = _dock.call()
	if point is Vector2:
		_window.position = point


func _on_close() -> void:
	if _pending:
		return
	if _original and _showing_nodes:
		_showing_nodes = false
		_trade_lists.visible = false
		_mission_list.visible = true
		_refresh_mission_entries()
		return
	close()


func _hide_bars() -> void:
	for list: ScrollContainer in [_mission_list, _trade_list, _privateer_list]:
		if list != null:
			list.get_v_scroll_bar().hide()


func _mission_entries() -> Array:
	var has_light := fleet_has_light(_fleet)
	var embarked := fleet_embarked(_fleet)
	var protect_tip := _loc("SELECT_TRADENODE_PATROL_DESC")
	if not has_light:
		protect_tip = tr("AUG_FLEET_HAS_NO_LIGHT_SHIPS")
	elif embarked:
		protect_tip = tr("AUG_NAVAL_MISSION_EMBARKED")
	var entries: Array = [{
		"id": "protect_trade",
		"name": _loc("SELECT_TRADENODE_PATROL"),
		"tooltip": protect_tip,
		"frame": 1,
		"action": "protect",
		"enabled": fleet_can_start(_fleet),
	}]
	if _privateer_list != null and bool(_fleet.get("privateering_enabled", false)):
		entries.append({
			"id": "privateer",
			"name": _loc("START_PRIVATEER_MISSION"),
			"tooltip": _loc("START_PRIVATEER_MISSION_DESC") if has_light and not embarked else protect_tip,
			"frame": 2,
			"action": "privateer",
			"enabled": fleet_can_start(_fleet),
		})
	var mission: Variant = _fleet.get("mission")
	if mission is Dictionary and not mission.is_empty():
		entries.append({
			"id": "cancel_mission",
			"name": _loc("CANCEL_TRADENODE_PATROL"),
			"tooltip": str(mission.get("desc", "")),
			"frame": 1,
			"action": "cancel",
			"enabled": fleet_can_order(_fleet),
		})
	return entries


func _refresh_mission_entries() -> void:
	if _mission_list == null:
		return
	_view.bind_keyed_list("mission_listbox", MISSION_ENTRY, _mission_entries(), "id", _bind_mission_entry)


func _bind_mission_entry(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	_view.set_text_in_any(row, ["name"], str(item.get("name", "")))
	var icon := _view.get_control_in(row, "icon") as TextureRect
	if icon != null:
		var frame := int(item.get("frame", 1))
		if frame > 0:
			_view.set_control_frame(icon, frame)
	var button := _view.get_control_in(row, "select_button") as BaseButton
	if button != null:
		var enabled := bool(item.get("enabled", true))
		button.disabled = not enabled
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
		var action := str(item.get("action", "protect"))
		_bind_press(button, _on_mission_action.bind(action))
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, icon, button, _view.get_control_in(row, "name")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _on_mission_action(action: String) -> void:
	if _pending:
		return
	_refresh_fleet()
	if _fleet.is_empty():
		close()
		return
	if action == "cancel":
		await _on_cancel_mission()
		return
	if not fleet_can_start(_fleet):
		_refresh_mission_entries()
		return
	_privateering = action == "privateer"
	_trade_list.visible = not _privateering
	if _privateer_list != null:
		_privateer_list.visible = _privateering
	_showing_nodes = true
	if _mission_list != null:
		_mission_list.visible = false
	if _trade_lists != null:
		_trade_lists.visible = true
	_load_quotes()


func _load_quotes() -> void:
	if not is_open() or not _window.is_visible_in_tree() or not fleet_can_start(_fleet):
		if not _quotes.is_empty():
			_quotes = {}
			_present_nodes()
		return
	var data: Variant = GameSession.session.get_fleet_trade_mission_quote(_fleet_id)
	if not data is Dictionary or data.is_empty():
		return
	if bool(data.get("loading", false)):
		return
	_quotes = data
	_present_nodes()


func _sorted_nodes() -> Array:
	var field := "privateers" if _privateering else "nodes"
	var nodes: Array = _quotes.get(field, []) if _quotes.get(field) is Array else []
	var result: Array = nodes.duplicate()
	var key := _sort_key
	var descending := _sort_desc
	result.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var left: Variant
		var right: Variant
		match key:
			1:
				left = 1 if bool(a.get("has_merchant", false)) else 0
				right = 1 if bool(b.get("has_merchant", false)) else 0
			2:
				left = int(a.get("projected_monthly_income_delta_milli", 0))
				right = int(b.get("projected_monthly_income_delta_milli", 0))
			3:
				left = int(a.get("current_node_power_milli", 0))
				right = int(b.get("current_node_power_milli", 0))
			_:
				left = str(a.get("name", a.get("node_id", ""))).to_lower()
				right = str(b.get("name", b.get("node_id", ""))).to_lower()
		if left == right:
			return str(a.get("node_id", "")) < str(b.get("node_id", ""))
		return left > right if descending else left < right)
	return result


func _present_nodes() -> void:
	if not _original:
		_present_fallback_nodes()
		return
	if _trade_list == null:
		return
	_view.bind_keyed_list("privateernodelist" if _privateering else "tradenodelist", NODE_TEMPLATE, _sorted_nodes(), "node_id", _bind_node)


func _bind_node(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(0.0, box.y if box.y > 0.0 else row.size.y)
	_view.set_text_in_any(row, ["location"], str(item.get("name", item.get("node_id", ""))))
	_view.set_text_in_any(row, ["current_power"], str(item.get("current_node_power_text", "")))
	var trader := _view.get_control_in(row, "trader_mission") as TextureRect
	if trader != null:
		_view.set_control_frame(trader, 2 if bool(item.get("has_merchant", false)) else 1)
	var indicator := _view.get_control_in(row, "income_indicator") as TextureRect
	if indicator != null:
		var sign_text := str(item.get("projected_monthly_income_delta_sign", "neutral"))
		var frame := 1
		if sign_text == "positive":
			frame = 2
		elif sign_text == "negative":
			frame = 3
		_view.set_control_frame(indicator, frame)
	var tip := str(item.get("tooltip", ""))
	var node_id := str(item.get("node_id", ""))
	var goto := _view.get_control_in(row, "goto_tradenode_button") as BaseButton
	if goto != null:
		# 原版该按钮覆盖整行仅作行背景/地图导航；当前没有低风险的地图定位入口，保留外观但禁用点击。
		goto.mouse_filter = Control.MOUSE_FILTER_IGNORE
		goto.mouse_default_cursor_shape = Control.CURSOR_ARROW
		goto.focus_mode = Control.FOCUS_NONE
	var send := _view.get_control_in(row, "send_merchant") as BaseButton
	if send != null:
		send.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		_bind_press(send, _assign_node.bind(node_id))
	# 不把 goto 交给提示管理器：其注册悬停会把 MOUSE_FILTER_IGNORE 改为 PASS，行与其余列仍共享同一条提示。
	for control: Variant in [row, send, trader, indicator, _view.get_control_in(row, "location"), _view.get_control_in(row, "current_power")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _present_fallback_nodes() -> void:
	if _view == null:
		return
	_view.bind_keyed_list("fallback_nodes", "naval_trade_fallback_row", _sorted_nodes(), "node_id", _bind_fallback_node)


func _bind_fallback_node(row: Control, item: Dictionary) -> void:
	if row == null or not row is BaseButton:
		return
	var button := row as Button
	var name := str(item.get("name", item.get("node_id", "")))
	var merchant := str(item.get("merchant_text", ""))
	if not merchant.is_empty():
		name = "%s · %s" % [name, merchant]
	button.text = "%s\n%s · %s\n%s" % [name, str(item.get("power_text", "")), str(item.get("share_text", "")), str(item.get("income_text", ""))]
	button.tooltip_text = str(item.get("tooltip", ""))
	button.custom_minimum_size = Vector2(440, 54)
	_bind_press(button, _assign_node.bind(str(item.get("node_id", ""))))


func _on_sort(key: int) -> void:
	if _sort_key == key:
		_sort_desc = not _sort_desc
	else:
		_sort_key = key
		_sort_desc = key != 0
	_present_nodes()


func _assign_node(node_id: String) -> void:
	if _pending or node_id.is_empty() or not fleet_can_start(_fleet):
		return
	await _dispatch("assign_fleet_privateer" if _privateering else "assign_fleet_protect_trade", {"fleet_id": _fleet_id, "node_id": node_id}, true)


func _dispatch(kind: String, args: Dictionary, close_on_success: bool) -> void:
	if _pending:
		return
	_pending = true
	var result: Dictionary = await GameSession.dispatch_command(kind, args)
	_pending = false
	if _fleet_id != int(args.fleet_id) or not bool(result.get("ok", false)):
		return
	if close_on_success:
		mission_changed.emit()
		close()
	elif is_open():
		_refresh({})


func _on_cancel_mission() -> void:
	if _pending or not fleet_can_order(_fleet) or not _fleet.get("mission") is Dictionary:
		return
	await _dispatch("cancel_fleet_mission", {"fleet_id": _fleet_id}, true)


static func fleet_has_light(fleet: Dictionary) -> bool:
	var has := bool(fleet.get("has_light_ships", false))
	if not fleet.has("has_light_ships") and fleet.get("counts") is Array:
		var counts: Array = fleet.get("counts")
		has = not counts.is_empty() and int(counts[0]) > 0
	return has


static func fleet_embarked(fleet: Dictionary) -> bool:
	var cargo: Variant = fleet.get("cargo", [])
	return cargo is Array and not (cargo as Array).is_empty()


static func fleet_can_order(fleet: Dictionary) -> bool:
	return int(fleet.get("id", 0)) > 0 and fleet.get("stance", "own") == "own" \
		and not bool(fleet.get("engaged", false)) and not bool(fleet.get("retreating", false))


static func fleet_can_start(fleet: Dictionary) -> bool:
	return fleet_can_order(fleet) and fleet_has_light(fleet) and not fleet_embarked(fleet)


func _bind_press(button: BaseButton, handler: Callable) -> void:
	if button == null:
		return
	var key := "naval_mission_press_handler"
	if button.has_meta(key):
		var previous: Callable = button.get_meta(key)
		if previous.is_valid() and button.pressed.is_connected(previous):
			button.pressed.disconnect(previous)
	if not button.pressed.is_connected(handler):
		button.pressed.connect(handler)
	button.set_meta(key, handler)


func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)
