# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const IncomePie := preload("res://scenes/game/binders/eu4_estates_view.gd").PieChart
const MISSION_ROW := "trade_mission_action"
const MISSION_ROW_SPRITE := "GFX_button_straight_213_29"
const DIRTY := (AugustusSession.DIRTY_RIVALRY | AugustusSession.DIRTY_TRADE | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_PROVINCE_ECO
	| AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_TREASURY
	| AugustusSession.DIRTY_MILITARY)
const SORTS := {
	"shield": "leader", "name": "name", "trader": "mission", "income_indicator": "direction",
	"income": "income", "total_power": "total_power", "current_power": "current_power",
	"current_value": "value", "send": "mission",
}

const StockDialog := preload("res://scenes/save/stock_dialog.gd")

signal close_requested

const Commerce := preload("res://scenes/game/binders/commerce_window.gd")
var _policies: Commerce
var _runtime: UiRuntime
var _embargo_summary: UiRuntime
var _fallback_rows: VBoxContainer
var _fallback_list: UiListController
var _refresh_id := 0
var _feedback: AcceptDialog
var _popup: PopupMenu
var _merchant_window: Control
var _selected_node := ""
var _selected_row: Dictionary = {}
var _merchant_country := ""
var _merchant_names: Dictionary = {}
var _merchant_slots: Array[String] = []
var _free_merchants := 0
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
		var scroll := ScrollContainer.new()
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
	return (int(change.get("domains", 0)) & DIRTY) != 0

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
	_list.set_meta("ui_mount_budget_usec", 6000)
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
	var budget: Dictionary = GameSession.session.get_trade_panel()
	_sync_merchant_slots(budget, change.get("reset", false))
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
		_rows = budget.rows
		for row: Dictionary in _rows:
			row.name = _name(row.id)
			row.income = float(row.collection) + float(row.transferred)
			row.direction = 3 if row.home or row.mission == "collect" else (2 if row.toward_collection else 1)
		_render_rows()
		if _merchant_window != null and _merchant_window.visible:
			for row: Dictionary in _rows:
				if row.id == _selected_node:
					_show_stock_actions(row)
					return
			_merchant_window.hide()
	elif _fallback_rows != null:
		_fallback_list.bind_items(budget.rows, "id", _bind_fallback_row)


func _sync_merchant_slots(budget: Dictionary, reset: bool) -> void:
	var country := GameSession.get_player_country()
	if reset or country != _merchant_country:
		_merchant_country = country
		_merchant_names = GameSession.session.get_player_outliner_names()
		_merchant_slots.clear()
	if _pending:
		return
	var nodes: Array = budget.get("merchant_nodes", [])
	var capacity := int(budget.get("merchant_capacity", 0))
	_free_merchants = maxi(0, capacity - nodes.size())
	# A slot follows the merchant, not the sort order of the node list.
	for slot in _merchant_slots.size():
		if not nodes.has(_merchant_slots[slot]):
			_merchant_slots[slot] = ""
	for node: String in nodes:
		if not _merchant_slots.has(node):
			var slot := _merchant_slots.find("")
			if slot == -1:
				_merchant_slots.append(node)
			else:
				_merchant_slots[slot] = node
	while _merchant_slots.size() < capacity:
		_merchant_slots.append("")


func _merchant_title(slot: int, source: String) -> String:
	var first: PackedStringArray = _merchant_names.get("first_names", PackedStringArray())
	var last: PackedStringArray = _merchant_names.get("leader_names", PackedStringArray())
	var parts := PackedStringArray()
	if not first.is_empty():
		parts.append(first[slot % first.size()])
	if not last.is_empty():
		parts.append(last[slot % last.size()])
	var title := " ".join(parts) if not parts.is_empty() else GameText.label("ENVOY_MERCHANT")
	var location := _name(source) if not source.is_empty() else GameText.label("ENVOY_FREE")
	return GameText.label("TN_MERCHANT_PRESENT").replace("$NAME$", title).replace("$TYPE$", location)

func _colored_amount(value: Variant, format: String) -> String:
	if value == null:
		return ""
	var amount := float(value)
	var role := "positive" if amount > 0 else ("negative" if amount < 0 else "highlight")
	return GameSession.assets.colorize_text(format % amount, role)


func _ducats(value: float) -> String:
	return "%.2f¤" % value


func _sort_by(key: String) -> void:
	_descending = not _descending if key == _sort_key else key not in ["name", "leader"]
	_sort_key = key
	_render_rows()


func _render_rows() -> void:
	_rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var lhs: Variant = a[_sort_key]
		var rhs: Variant = b[_sort_key]
		if _sort_key in ["total_power", "current_power", "value"]:
			lhs = float(lhs)
			rhs = float(rhs)
		if lhs == rhs:
			return a.name.naturalnocasecmp_to(b.name) < 0
		return lhs > rhs if _descending else lhs < rhs)
	var row_height := _runtime.top_level_template("trade_node_item").size.y
	_runtime.view.bind_virtual_list("tradenode_list", "trade_row", _rows.size(), row_height,
		func(start: int, count: int) -> Array: return _rows.slice(start, start + count),
		_bind_row, 1, null, true)


func _bind_fallback_row(button: Button, row: Dictionary, _new: bool) -> void:
	button.text = "%s  %.2f  %s  %s" % [_name(row.id), float(row.value), _mission_label(row), _action_label(row)]
	_bind_action(button, row)


func _name(id: String) -> String:
	return GameSession.assets.localise_eu4(id)


func _mission_label(row: Dictionary) -> String:
	match str(row.mission):
		"collect":
			return GameText.label("TRADE_MISSION_OFFICE")
		"steer":
			return GameText.label("TRADE_STEER").replace("$NAME$", _name(row.target))
	return GameText.label("TRADEMAP_MAINPORT_TITLE") if row.home else ""


func _action_label(row: Dictionary) -> String:
	return GameText.label("SEND" if row.mission == "" else "CHANGE")


func _is_current_order(row: Dictionary, action: String) -> bool:
	return not action.is_empty() and action == (
		"steer:" + str(row.target) if row.mission == "steer" else row.mission)


func _bind_row(control: Control, row: Dictionary) -> void:
	var view := _runtime.view
	for entry in [["location", row.name], ["income", _ducats(row.income) if row.income > 0.0 else ""],
			["current_value", _ducats(float(row.value))], ["total_power", "%.0f" % float(row.total_power)],
			["current_power", "%.2f" % float(row.current_power)]]:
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
		_set_press(goto_node, "trade_goto", _open_policies.bind(row.id))
	_set_frame(view.get_control_in(control, "trader_mission"), 1 if row.mission == "" else (2 if row.mission == "collect" else 3))
	var target := view.get_control_in(control, "income_indicator")
	if target != null:
		target.visible = row.income > 0.0 or row.home
		_set_frame(target, 1 if row.direction == 3 else (2 if row.direction == 2 else 3))
	var send := view.get_control_in(control, "send_merchant") as BaseButton
	if send != null:
		if send is Button:
			send.text = _action_label(row)
		send.tooltip_text = _mission_label(row)
		_bind_action(send, row)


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
	button.disabled = _fallback_list == null and _merchant_window == null and row.actions.is_empty()

func _show_actions(button: BaseButton, row: Dictionary) -> void:
	if _pending:
		return
	if _merchant_window != null and _show_stock_actions(row):
		return
	var options: Array[Dictionary] = []
	if _fallback_list != null:
		options.append({"title": tr("AUG_NODE_POLICIES"), "action": "policies"})
	for merchant: Dictionary in _merchant_choices(row, _mission_actions(row, ["collect", "steer"])):
		for action: String in merchant.actions:
			var title := GameText.label("TRADE_MISSION_OFFICE") if action == "collect" else (
				"%s → %s" % [GameText.label("TRADE_MISSION_TRANSIT"), _name(action.get_slice(":", 1))])
			options.append({"title": "%s: %s" % [merchant.title, title], "action": action,
				"slot": merchant.id, "source": merchant.source})
	if "recall" in row.actions:
		options.append({"title": GameText.label("RECALL"), "action": "recall",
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
	var free_remaining := _free_merchants
	var occupied := _merchant_slots.has(row.id)
	for slot in _merchant_slots.size():
		var source := _merchant_slots[slot]
		if source.is_empty():
			if free_remaining == 0:
				continue
			free_remaining -= 1
		var eligible: bool = not occupied or source == row.id
		merchants.append({"id": slot, "title": _merchant_title(slot, source), "source": source,
			"actions": actions if eligible else [],
			"reason": "TRADE_MERCHANT_UNABLE" if eligible else "TRADER_ALLREADY_THERE"})
	return merchants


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
	item.text = merchant.title
	item.disabled = _pending or merchant.actions.is_empty()
	item.tooltip_text = merchant.title
	if merchant.actions.is_empty():
		item.tooltip_text += "\n" + GameText.label(merchant.reason)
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
	if _pending or action.is_empty():
		return
	if action != "recall" and (slot < 0 or slot >= _merchant_slots.size() or _merchant_slots[slot] != source):
		return
	_pending = true
	var args := {"node": node, "mode": action.get_slice(":", 0)}
	if action != "recall" and not source.is_empty() and source != node:
		args.source = source
	if action.begins_with("steer:"):
		args.target = action.get_slice(":", 1)
	var result := await GameSession.dispatch_command("recall_merchant" if action == "recall" else "set_merchant", args)
	_pending = false
	if not result.ok:
		if StockDialog.open(self, "", result.message) == null:
			if _feedback == null:
				_feedback = AcceptDialog.new()
				add_child(_feedback)
			_feedback.dialog_text = result.message
			_feedback.popup_centered()
	else:
		if slot >= 0 and slot < _merchant_slots.size() and _merchant_slots[slot] == source:
			_merchant_slots[slot] = "" if action == "recall" else node
		if _merchant_window != null:
			_merchant_window.hide()
	GameSession.ui_refresh.request(_refresh_id, false)
