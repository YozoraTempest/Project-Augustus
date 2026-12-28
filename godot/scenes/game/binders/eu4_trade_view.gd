# SPDX-License-Identifier: GPL-3.0-only
extends Control

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const IncomePie := preload("res://scenes/game/binders/eu4_estates_view.gd").PieChart
const MISSION_ROW := "trade_mission_action"
const MISSION_ROW_SPRITE := "GFX_button_straight_213_29"
const DIRTY := (AugustusSession.DIRTY_RIVALRY | AugustusSession.DIRTY_TRADE | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_PROVINCE_ECO
	| AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_TREASURY
	| AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_SCRIPT)
const SORTS := {
	"shield": "leader", "name": "name", "trader": "mission", "income_indicator": "direction",
	"income": "income", "total_power": "total_power", "current_power": "current_power",
	"current_value": "value", "send": "mission",
}


signal close_requested

const Commerce := preload("res://scenes/game/binders/commerce_window.gd")
var _policies: Commerce
var _runtime: UiRuntime
var _embargo_summary: UiRuntime
var _fallback_rows: VBoxContainer
var _fallback_list: UiListController
var _refresh_id := 0
var _popup: PopupMenu
var _merchant_window: Control
var _selected_node := ""
var _selected_row: Dictionary = {}
var _merchant_country := ""
var _merchant_names: Dictionary = {}
var _merchant_slots: Array[String] = []
var _travel_slots: Dictionary = {}
var _arrivals: Dictionary = {}
var _chosen_slot: Dictionary = {}
var _directory := ""
var _flags: UiFlagCache
var _pie: IncomePie
var _background: TextureRect
var _base_background: Texture2D
var _list: ScrollContainer
var _base_list_height := 0.0
var _sort_key := "current_power"
var _descending := true
var _rows: Array = []
var _pending := false
var _awaiting_panel := false

func setup(directory: String, shell_origin: Variant = null, document: Dictionary = {}) -> void:
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_popup = PopupMenu.new()
	add_child(_popup)
	if not _open_original(directory, shell_origin, document):
		var panel := PanelContainer.new()
		add_child(panel)
		var content := VBoxContainer.new()
		panel.add_child(content)
		var close := Button.new()
		close.text = GameText.label("CLOSE")
		close.pressed.connect(close_requested.emit)
		content.add_child(close)
		_embargo_summary = UiRuntime.new()
		content.add_child(_embargo_summary)
		_embargo_summary.open_spec(UiSpec.document("embargoes", [UiSpec.text("trade_our_embargoes_list"), UiSpec.text("trade_embargoes_on_us_list")]), GameSession.ui_font_cache)
		var scroll := UiBuilder.stock_scroll(GameSession.ui_font_cache)
		scroll.custom_minimum_size = Vector2(440, 420)
		content.add_child(scroll)
		_fallback_rows = VBoxContainer.new()
		scroll.add_child(_fallback_rows)
		var template := Button.new()
		template.hide()
		add_child(template)
		_fallback_list = UiListController.new(_fallback_rows, UiListController.Mode.POOLED, template)
		size = panel.get_combined_minimum_size()
	_refresh_id = GameSession.ui_refresh.register(self, [self], _matches_commit, _refresh)

func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & DIRTY) != 0

func _open_original(directory: String, shell_origin: Variant, declared: Dictionary) -> bool:
	if directory.is_empty() or GameSession.assets == null:
		return false
	var document := declared.duplicate()
	if document.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, "interface/countrytradeview.gui")
		if not loaded.ok:
			return false
		document = loaded.document.duplicate()
	var templates: Dictionary = document.templates
	for name in ["countrytradeview", "trade_node_item"]:
		if not templates.has(name):
			return false
	document.coordinate_space = "baseline_1080"
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_runtime.repeated_templates = PackedStringArray(["trade_node_item"])
	GameSession.ui_font_cache.use_directory(directory)
	if not _runtime.open_spec(document, GameSession.ui_font_cache, "countrytradeview"):
		_runtime.queue_free()
		_runtime = null
		return false
	_runtime.show_window("countrytradeview")
	var view := _runtime.view
	var row_template := _runtime.top_level_template("trade_node_item")
	if row_template != null:
		row_template.custom_minimum_size.y = row_template.size.y
		view.alias_template("trade_row", row_template)
	_background = view.get_control("domesticpanel_bg") as TextureRect
	_list = view.get_control("tradenode_list") as ScrollContainer
	if _background == null or _list == null:
		_runtime.queue_free()
		_runtime = null
		return false
	_base_background = _background.texture
	_base_list_height = _list.size.y
	_runtime.focus.position -= shell_origin if shell_origin is Vector2 else _runtime.focus.position + _background.position
	_background.mouse_filter = Control.MOUSE_FILTER_STOP
	for slot: String in SORTS:
		view.bind_button("sort_" + slot, _sort_by.bind(str(SORTS[slot])))
	view.bind_button("close_button", close_requested.emit)
	_merchant_window = view.get_control("send_merchant_window")
	if _merchant_window != null:
		_merchant_window.hide()
		var reference := view.get_control_in(row_template, "send_merchant") as Button if row_template != null else null
		_install_mission_row(reference)
	var mercantilism := view.get_control("promote_mercantilism") as BaseButton
	if mercantilism != null:
		mercantilism.disabled = true
	var trade_income := view.get_control("trade_income_from_trade_value")
	if trade_income != null:
		trade_income.set_meta("ui_inline_icons_native_top", true)
	var pie_slot := view.get_control("trade_income_from_trade_pie")
	if pie_slot != null:
		var sprite: Dictionary = GameSession.assets.resolve_eu4_sprite(str(pie_slot.get_meta("eu4_sprite", "")))
		var diameter := 2.0 * float(sprite.get("size", 0.0))
		if diameter > 0.0:
			_pie = IncomePie.new()
			_pie.name = "TradeIncomeSlices"
			_pie.mouse_filter = Control.MOUSE_FILTER_IGNORE
			pie_slot.add_child(_pie)
			var align_pie := func() -> void:
				_pie.size = Vector2(pie_slot.size.x if pie_slot.size.x > 0.0 else diameter,
					pie_slot.size.y if pie_slot.size.y > 0.0 else diameter)
				# PieChartType uses the top midpoint; the later overlay supplies the bezel.
				_pie.position.x = -_pie.size.x * 0.5
				_pie.queue_redraw()
			pie_slot.resized.connect(align_pie)
			align_pie.call()
	_runtime.layout_resolution_changed.connect(_update_resolution)
	_update_resolution(_runtime.layout_resolution)
	return true

func motion_definition() -> Control:
	return _runtime.focus if _runtime != null else null

func _embargo_list(key: String, countries: Array, arrow: String) -> void:
	var text: String = ", ".join(countries)
	if _runtime == null:
		_embargo_summary.view.set_text(key, arrow + " " + text)
		return
	var host: Control = _runtime.view.get_control(key)
	if host == null:
		return
	var row: Label = host.get_node_or_null("Embargoes") as Label
	if row == null:
		row = Label.new()
		row.name = "Embargoes"
		host.add_child(row)
		row.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		row.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	row.text = text
	row.tooltip_text = text


func _refresh(change: Dictionary) -> void:
	if not is_visible_in_tree() or not GameSession.is_started():
		return
	GameSession.ui_refresh.reads.read_source(self, self, GameSession.session.read_trade_panel,
		_present.bind(change.get("reset", false)))

func _present(budget: Dictionary, reset: bool) -> void:
	_awaiting_panel = false
	_sync_merchant_slots(budget, reset)
	# 虚拟列表按行数据判断是否重绘，每日剩余天数也属于行版本。
	var returns := {}
	for journey: Dictionary in _travel_slots.values():
		if journey.node == "":
			returns[journey.from] = str(returns.get(journey.from, "")) + "\n" + _journey_label(journey)
	_rows = budget.rows
	for row: Dictionary in _rows:
		if _arrivals.has(row.id):
			row.journey = _arrivals[row.id]
		if returns.has(row.id):
			row.returning = returns[row.id]
		row.name = _name(row.id)
		for field in ["value", "current_power", "total_power"]:
			row[field] = _number(row[field])
		row.direction = null
		row.income = null
		if row.home or row.mission == "collect":
			row.direction = 1
			row.income = _number(row.collection)
		elif row.mission == "steer" or (row.current_power != null and row.current_power > 0.0):
			row.direction = 2 if row.toward_collection else 3
			row.income = _number(row.transferred if row.toward_collection else row.propagating)
	var rivalry: Dictionary = GameSession.session.get_rivalry("")
	var own: Dictionary = rivalry.get("own", {})
	var outgoing: Array = own.get("embargoes", [])
	var incoming: Array = rivalry.get("incoming", [])
	_embargo_list("trade_our_embargoes_list", outgoing, "→")
	_embargo_list("trade_embargoes_on_us_list", incoming, "←")
	if _runtime != null:
		var view := _runtime.view
		for field in ["trade_efficiency", "trade_steering", "global_trade_power", "privateer", "global_tradegoods"]:
			view.set_text(field + "_value", _colored_amount(budget.get(field), "%+.1f%%"))
		view.set_text("trade_range_value", str(budget.get("trade_range", "")))
		view.set_text("mercantilism_value", _colored_amount(budget.get("mercantilism"), "%.1f%%"))
		view.set_text("inland_merchant_value", _colored_amount(budget.get("inland_merchant"), "%+.0f"))
		view.set_text("trade_our_embargoes_efficiency_value", _colored_amount(budget.get("embargo_efficiency"), "%+.1f%%"))
		var trade := float(budget.get("monthly_trade", 0.0))
		view.set_text("trade_income_from_trade_value", _ducats(trade) if budget.has("monthly_trade") else "")
		if _pie != null:
			var total := float(budget.get("income", 0.0))
			_pie.set_slices([
				{"share": maxf(total - trade, 0.0), "color": Color(0.16, 0.16, 0.16)},
				{"share": trade, "color": Color(0.08, 0.8, 0.05)},
			])
	_render_rows()
	if _merchant_window != null and _merchant_window.visible:
		for row: Dictionary in _rows:
			if row.id == _selected_node:
				_show_stock_actions(row)
				return
		_merchant_window.hide()


func _sync_merchant_slots(budget: Dictionary, reset: bool) -> void:
	var country := GameSession.get_player_country()
	if reset or country != _merchant_country:
		_merchant_country = country
		_merchant_names = GameSession.session.get_player_outliner_names()
		_merchant_slots.clear()
		_chosen_slot.clear()
		_travel_slots.clear()
	var nodes: Array = budget.get("merchant_nodes", [])
	var journeys: Array = budget.get("merchant_journeys", [])
	var count := nodes.size() + journeys.size() + int(budget.get("free_merchants", 0))
	var previous := _merchant_slots
	var previous_travel := _travel_slots
	_merchant_slots = []
	_merchant_slots.resize(count)
	_travel_slots = {}
	_arrivals.clear()
	# 保留原节点对应的姓名；只有权威快照里的在任商人能作为改派来源。
	for node: String in nodes:
		var slot := int(_chosen_slot.get(node, previous.find(node)))
		if slot >= 0 and slot < count:
			_merchant_slots[slot] = node
	for node: String in nodes:
		if not _merchant_slots.has(node):
			_merchant_slots[_merchant_slots.find("")] = node
	for journey: Dictionary in journeys:
		var slot := int(_chosen_slot.get(journey.node, previous.find(journey.node))) if journey.node != "" else -1
		if journey.node == "":
			for id: int in previous_travel:
				var old: Dictionary = previous_travel[id]
				if old.node == "" and old.from == journey.from and old.arrives_on == journey.arrives_on:
					slot = id
					break
		if slot < 0 and journey.from != "":
			slot = previous.find(journey.from)
		if slot < 0 or slot >= count or _merchant_slots[slot] != "" or _travel_slots.has(slot):
			slot = 0
			while _merchant_slots[slot] != "" or _travel_slots.has(slot):
				slot += 1
		_travel_slots[slot] = journey
		if journey.node != "":
			_merchant_slots[slot] = journey.node
			_arrivals[journey.node] = journey
	_chosen_slot.clear()


func _merchant_name(slot: int) -> String:
	var first: PackedStringArray = _merchant_names.get("first_names", PackedStringArray())
	var last: PackedStringArray = _merchant_names.get("leader_names", PackedStringArray())
	var parts := PackedStringArray()
	if not first.is_empty():
		parts.append(first[slot % first.size()])
	if not last.is_empty():
		parts.append(last[slot % last.size()])
	return " ".join(parts) if not parts.is_empty() else GameText.label("ENVOY_MERCHANT")


func _duration(days: int) -> String:
	return GameText.label("DURATION_DAYS").replace("$NUM$", str(days))


func _journey_label(journey: Dictionary) -> String:
	var returning: bool = journey.node == ""
	var status := GameText.label("RETURNING" if returning else "ENVOY_TRAVELING")
	var location := _name(journey.from if returning else journey.node)
	var text := "%s: %s · %s (%s)" % [status, location, _duration(journey.days), journey.arrives_on]
	if not returning:
		text += "\n" + (GameText.label("TRADE_MISSION_OFFICE") if journey.mission == "collect" else
			GameText.label("TRADE_MISSION_TRANSIT") + " → " + _name(journey.target))
	return text

func _colored_amount(value: Variant, format: String) -> String:
	if value == null:
		return ""
	var amount := float(value)
	return UiValue.compare(format % amount, amount)


static func _ducats(value: float) -> String:
	return "%.2f¤" % value


static func _number(value: String) -> Variant:
	return float(value) if value.is_valid_float() else null


static func _amount(value: Variant, coins := false) -> String:
	if value == null:
		return "—"
	var digits := 0 if absf(value) >= 100.0 else (1 if absf(value) >= 10.0 else 2)
	return "%.*f" % [digits, value] + ("¤" if coins else "")


func _sort_by(key: String) -> void:
	_descending = not _descending if key == _sort_key else key not in ["name", "leader", "direction"]
	_sort_key = key
	_render_rows()


func _render_rows() -> void:
	_rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var lhs: Variant = a[_sort_key]
		var rhs: Variant = b[_sort_key]
		if lhs == rhs:
			return a.declaration_order < b.declaration_order
		if lhs == null or rhs == null:
			return rhs == null
		return lhs > rhs if _descending else lhs < rhs)
	if _fallback_list != null:
		_fallback_list.bind_items(_rows, "id", _bind_fallback_row)
		return
	var row_height := _runtime.top_level_template("trade_node_item").size.y
	_runtime.view.bind_virtual_list("tradenode_list", "trade_row", _rows.size(), row_height,
		func(start: int, count: int) -> Array: return _rows.slice(start, start + count),
		_bind_row, 1, null, true, _read_row)


func _bind_fallback_row(button: Button, row: Dictionary, _new: bool) -> void:
	button.text = "%s  %s  %s  %s" % [row.name, _amount(row.value), _mission_label(row).get_slice("\n", 0), _action_label(row)]
	_bind_action(button, row)


func _name(id: String) -> String:
	return GameSession.assets.localise_eu4(id)


func _mission_label(row: Dictionary) -> String:
	if row.has("journey"):
		return _journey_label(row.journey)
	match str(row.mission):
		"collect":
			return GameText.label("TRADE_MISSION_OFFICE")
		"steer":
			return GameText.label("TRADE_STEER").replace("$NAME$", _name(row.target))
	return GameText.label("TRADEMAP_MAINPORT_TITLE") if row.home else ""


func _action_label(row: Dictionary) -> String:
	if row.has("journey"):
		return _duration(row.journey.days)
	return GameText.label("SEND" if row.mission == "" else "CHANGE")


func _is_current_order(row: Dictionary, action: String) -> bool:
	return not action.is_empty() and action == (
		"steer:" + str(row.target) if row.mission == "steer" else row.mission)


static func _read_row(source: Dictionary) -> Dictionary:
	var row := source.duplicate()
	var income := "" if row.direction == null else _amount(row.income, row.direction == 1)
	row.fields = [["location", row.name], ["income", income],
			["current_value", _amount(row.value, true)], ["total_power", _amount(row.total_power)],
			["current_power", _amount(row.current_power)]]
	row.mission_frame = 1 if row.mission == "" else (2 if row.mission == "collect" else 3)
	return row


func _bind_row(control: Control, row: Dictionary) -> void:
	var view := _runtime.view
	for entry: Array in row.fields:
		view.set_text_in_any(control, [entry[0]], entry[1])
	var shield := view.get_control_in(control, "shield") as BaseButton
	var goto_node := view.get_control_in(control, "goto_tradenode_button") as BaseButton
	if shield != null:
		var tag := str(row.leader)
		var texture: Texture2D
		if not tag.is_empty():
			texture = _flags.bind_button(shield, _directory, tag, str(shield.get_meta("eu4_sprite", "")))
			UiFlagCache.fit_host(shield, texture)
		shield.visible = texture != null
		_set_press(shield, "trade_goto", _focus_node.bind(int(row.province)))
	if goto_node != null:
		_set_press(goto_node, "trade_goto", _show_node.bind(int(row.province), str(row.id)))
	_set_frame(view.get_control_in(control, "trader_mission"), row.mission_frame)
	var target := view.get_control_in(control, "income_indicator")
	if target != null:
		target.visible = row.direction != null
		if target.visible:
			_set_frame(target, row.direction)
	var send := view.get_control_in(control, "send_merchant") as BaseButton
	if send != null:
		if send is Button:
			send.text = _action_label(row)
		_bind_action(send, row)


func _show_node(province: int, node: String) -> void:
	_focus_node(province)
	_open_policies(node)


func _open_policies(node: String) -> void:
	if is_instance_valid(_policies):
		_policies.dismiss()
	_policies = Commerce.new()
	_policies.open_for(self, _directory, {"kind": "trading_policies", "node": node})

func _focus_node(province: int) -> void:
	var scene := get_tree().current_scene
	var map := scene.get_node_or_null("%MapView") as ProvinceMapView if scene != null else null
	if map != null and province > 0:
		map.pan_to_province(province)


func _set_frame(control: Control, frame: int) -> void:
	if control != null and control.has_meta("eu4_sprite_sheet"):
		_runtime.view.set_control_frame(control, frame)


func _set_press(button: BaseButton, key: String, callback: Callable) -> void:
	var previous: Callable = button.get_meta(key, Callable())
	if previous.is_valid() and button.pressed.is_connected(previous):
		button.pressed.disconnect(previous)
	button.set_meta(key, callback)
	button.pressed.connect(callback)


func _bind_action(button: BaseButton, row: Dictionary) -> void:
	_set_press(button, "trade_action", _show_actions.bind(button, row))
	button.tooltip_text = (_mission_label(row) + str(row.get("returning", ""))).strip_edges()
	button.disabled = row.has("journey") and _merchant_window != null

func _show_actions(button: BaseButton, row: Dictionary) -> void:
	if _pending or _awaiting_panel:
		return
	if _merchant_window != null and _show_stock_actions(row):
		return
	var options: Array[Dictionary] = []
	if _fallback_list != null or _merchant_window == null:
		options.append({"title": tr("AUG_NODE_POLICIES"), "action": "policies"})
	for merchant: Dictionary in _merchant_choices(row, _mission_actions(row, ["collect", "steer"])):
		if _travel_slots.has(merchant.id):
			options.append({"title": merchant.title, "tip": merchant.tip, "action": "", "disabled": true})
		for action: String in merchant.actions:
			var title := GameText.label("TRADE_MISSION_OFFICE") if action == "collect" else (
				"%s → %s" % [GameText.label("TRADE_MISSION_TRANSIT"), _name(action.get_slice(":", 1))])
			if merchant.duration != "":
				title += " · " + merchant.duration
			options.append({"title": "%s: %s" % [merchant.title, title], "action": action,
				"slot": merchant.id, "source": merchant.source})
	if "recall" in row.actions:
		options.append({"title": _recall_label(row), "action": "recall",
			"slot": _merchant_slots.find(row.id), "source": row.id})
	_choose_action(button, row.id, options)


func _choose_action(button: BaseButton, node: String, options: Array[Dictionary]) -> void:
	if _pending or options.is_empty():
		return
	_popup.clear()
	for callback: Dictionary in _popup.id_pressed.get_connections():
		_popup.id_pressed.disconnect(callback.callable)
	for option in options:
		_popup.add_item(option.title)
		_popup.set_item_disabled(_popup.item_count - 1, option.get("disabled", false))
		_popup.set_item_tooltip(_popup.item_count - 1, option.get("tip", ""))
	_popup.id_pressed.connect(func(index: int) -> void:
		var option := options[index]
		if option.action == "policies":
			_open_policies(node)
		else:
			_dispatch(node, option.action, option.slot, option.source))
	_popup.position = Vector2i(button.get_screen_position() + Vector2(0, button.size.y))
	_popup.popup()


func _mission_actions(row: Dictionary, modes: Array[String]) -> Array[String]:
	var actions: Array[String] = []
	for action: String in row.actions:
		if action.get_slice(":", 0) in modes and not _is_current_order(row, action):
			actions.append(action)
	return actions


func _merchant_choices(row: Dictionary, actions: Array[String]) -> Array[Dictionary]:
	var merchants: Array[Dictionary] = []
	var occupied := _merchant_slots.has(row.id)
	for slot in _merchant_slots.size():
		var source := _merchant_slots[slot]
		var title := _merchant_name(slot)
		if _travel_slots.has(slot):
			var journey: Dictionary = _travel_slots[slot]
			var status := GameText.label("RETURNING" if journey.node == "" else "ENVOY_TRAVELING")
			merchants.append({"id": slot, "title": "%s · %s" % [status, _duration(journey.days)],
				"tip": title + "\n" + _journey_label(journey), "actions": []})
			continue
		var location := _name(source) if not source.is_empty() else GameText.label("ENVOY_FREE")
		var label := GameText.label("TN_MERCHANT_PRESENT").replace("$NAME$", title).replace("$TYPE$", location)
		var eligible: bool = not occupied or source == row.id
		var duration := ""
		var tip := label
		if not eligible or actions.is_empty():
			tip += "\n" + GameText.label("TRADE_MERCHANT_UNABLE" if eligible else "TRADER_ALLREADY_THERE")
		else:
			var days := int(row.get("travel_days", {}).get(source, 0))
			if days > 0:
				duration = _duration(days)
				tip += "\n" + GameText.label("TRADE_MERCHANT_ARRIVAL_TIME").replace("$NAME$", title).replace("$VAL$", str(days))
		merchants.append({"id": slot, "title": label, "source": source, "duration": duration,
			"actions": actions if eligible else [], "tip": tip})
	return merchants


func _recall_label(row: Dictionary) -> String:
	var days := int(row.get("travel_days", {}).get("", 0))
	return GameText.label("RECALL") + (" · " + _duration(days) if days > 0 else "")


func _show_stock_actions(row: Dictionary) -> bool:
	var view := _runtime.view
	var band := _resolution_band()
	var panel := view.get_control_in(_merchant_window, band)
	if panel == null:
		return false
	var office := view.get_control_in(panel, "office_list") as ScrollContainer
	var transit := view.get_control_in(panel, "transit_list") as ScrollContainer
	var cancel := view.get_control_in(panel, "cancel_button") as BaseButton
	var recall := view.get_control_in(panel, "recall_button") as BaseButton
	if office == null or transit == null or cancel == null or (recall == null and "recall" in row.actions):
		return false
	_selected_node = row.id
	_selected_row = row
	for variant in ["normal", "large", "huge"]:
		var control := view.get_control_in(_merchant_window, variant)
		if control != null:
			control.visible = control == panel
	var backdrop := view.get_control_in(panel, "send_merchant_bg")
	if backdrop != null:
		backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	view.set_text_in_any(_merchant_window, ["trade_node"], _name(row.id))
	if not cancel.pressed.is_connected(_merchant_window.hide):
		cancel.pressed.connect(_merchant_window.hide)
	if recall != null:
		recall.disabled = _pending or not ("recall" in row.actions)
		recall.tooltip_text = "" if recall.disabled else _recall_label(row)
		if not recall.pressed.is_connected(_recall_selected):
			recall.pressed.connect(_recall_selected)
	view.bind_keyed_list("office_list", MISSION_ROW,
		_merchant_choices(row, _mission_actions(row, ["collect"])), "id", _bind_mission, panel)
	view.bind_keyed_list("transit_list", MISSION_ROW,
		_merchant_choices(row, _mission_actions(row, ["steer"])), "id", _bind_mission, panel)
	_merchant_window.show()
	return true


func _resolution_band() -> String:
	for band in ["huge", "large"]:
		var rule := _runtime.position_marker("countrytradeview_scaling_" + band + "_min_inc", _runtime.focus, Vector2.ZERO)
		if rule.x > 0.0 and _runtime.layout_resolution.y >= rule.x:
			return band
	return "normal"


func _update_resolution(_resolution: Vector2) -> void:
	var band := _resolution_band()
	var rule := _runtime.position_marker("countrytradeview_scaling_" + band + "_min_inc", _runtime.focus, Vector2.ZERO)
	var suffix := "" if band == "normal" else "_" + band
	var sprite := str(_background.get_meta("eu4_sprite", ""))
	_background.texture = _base_background if suffix.is_empty() else _runtime.font_cache.texture_for(sprite + suffix)
	if _background.texture == null:
		_background.texture = _base_background
	Layout.fit_intrinsic_art(_background, _background.texture)
	_list.size.y = _base_list_height + rule.y
	size = (_runtime.focus.position + _background.position + _background.size).max(_background.size)
	if _merchant_window != null and _merchant_window.visible and not _show_stock_actions(_selected_row):
		_merchant_window.hide()


func _install_mission_row(reference: Button) -> void:
	# The original list slots have no row template. Use stock button art at its intrinsic size.
	var row := Button.new()
	row.hide()
	row.clip_text = true
	row.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	var texture := _runtime.font_cache.inline_icon(MISSION_ROW_SPRITE)
	if texture != null:
		var style := StyleBoxTexture.new()
		style.texture = texture
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			row.add_theme_stylebox_override(state, style)
		row.custom_minimum_size = texture.get_size()
		row.set_meta("eu4_sprite", MISSION_ROW_SPRITE)
		row.set_meta("eu4_sprite_sheet", texture.atlas)
		var effect := str(_runtime.font_cache.sprite_info(MISSION_ROW_SPRITE).get("effect_file", ""))
		row.set_meta("eu4_effect", effect.get_file().get_basename().to_lower())
		row.set_meta("eu4_effect_file", effect)
	if reference != null:
		var face := UiType.face_of(reference)
		if face != null:
			row.add_theme_font_override("font", face)
			row.set_meta("eu4_bitmap_font", face)
			UiType.paint_stock_effect(row, face)
		row.add_theme_font_size_override("font_size", reference.get_theme_font_size("font_size"))
		UiType.apply_font_color(row, face)
	add_child(row, false, Node.INTERNAL_MODE_BACK)
	_runtime.view.alias_template(MISSION_ROW, row)


func _bind_mission(item: Button, merchant: Dictionary) -> void:
	var duration: String = merchant.get("duration", "")
	item.text = merchant.title if duration.is_empty() else "%s · %s" % [duration, merchant.title]
	item.disabled = _pending or merchant.actions.is_empty()
	item.tooltip_text = merchant.tip
	_set_press(item, "trade_mission_action", _select_mission.bind(item, _selected_node, merchant))


func _select_mission(item: Button, node: String, merchant: Dictionary) -> void:
	var actions: Array = merchant.actions
	var slot: int = merchant.id
	var source: String = merchant.source
	if actions.size() == 1:
		_dispatch(node, actions[0], slot, source)
	elif actions.size() > 1:
		var options: Array[Dictionary] = []
		for action: String in actions:
			options.append({"title": _name(action.get_slice(":", 1)), "action": action,
				"slot": slot, "source": source})
		_choose_action(item, node, options)


func _recall_selected() -> void:
	_dispatch(_selected_node, "recall", _merchant_slots.find(_selected_node), _selected_node)


func _dispatch(node: String, action: String, slot: int, source: String) -> void:
	if _pending or _awaiting_panel or action.is_empty() or _travel_slots.has(slot) or _arrivals.has(node):
		return
	if slot < 0 or slot >= _merchant_slots.size() or _merchant_slots[slot] != source:
		return
	if source != node and _merchant_slots.has(node):
		return
	_pending = true
	var args := {"node": node, "mode": action.get_slice(":", 0)}
	if action != "recall" and not source.is_empty() and source != node:
		args.source = source
	if action.begins_with("steer:"):
		args.target = action.get_slice(":", 1)
	var result := await GameSession.dispatch_command("recall_merchant" if action == "recall" else "set_merchant", args)
	_pending = false
	if result.ok:
		_awaiting_panel = true
		if source.is_empty():
			_chosen_slot[node] = slot
		if _merchant_window != null:
			_merchant_window.hide()
	GameSession.ui_refresh.request(_refresh_id)
