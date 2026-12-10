# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const Tooltip := preload("res://scenes/country_select/lobby_tooltip.gd")
const SOURCE := "interface/provinceview.gui"
const UNITS := ["infantry", "cavalry", "artillery"]

var native_rect := Rect2()
var _ui: UiRuntime
var _tooltip: Tooltip
var _province_id := 0
var _offers: Dictionary[String, Control] = {}
var _orders: Dictionary[int, Control] = {}
var _queue: VBoxContainer
var _failure: Label
var _cancel_mark: Texture2D
var _refresh_queued := false


func setup(directory: String) -> bool:
	if _ui != null:
		return true
	hide()
	if directory.is_empty():
		return false
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has_all(["provinceview", "unit", "queue_entry"]):
		return false
	var document: Dictionary = loaded.document.duplicate()
	var province := _child(document.templates.provinceview, "province_window")
	var army := _child(province, "build_army_view").duplicate(true)
	if army.is_empty():
		return false
	var art := _point(_child(army, "background").layout.mode.position)
	GameSession.ui_font_cache.use_directory(directory)
	var background := GameSession.ui_font_cache.texture_for(_child(army, "background").style.sprite)
	if background == null:
		return false
	native_rect = Rect2(_point(province.layout.mode.position) + _point(army.layout.mode.position) + art, background.get_size())
	army.layout.mode.position = {"x": -art.x, "y": -art.y}
	army.layout.mode.size = {"x": native_rect.size.x, "y": native_rect.size.y}
	var unit: Dictionary = document.templates.unit.duplicate(true)
	# 模拟没有向募兵报价提供兵种点数；不把原版模板的示例点数当成实值。
	unit.children = unit.children.filter(func(item: Dictionary) -> bool:
		return item.name in ["build_unit_banner", "icon_type", "unit_name", "unit_cost", "unit_buildtime"])
	for spec: Dictionary in [army, unit]:
		for item: Dictionary in spec.children:
			_apply_text_inset(item)
	var queue_entry: Dictionary = document.templates.queue_entry
	var roots: Array = [army]
	for spec: Dictionary in document.roots:
		if spec.name in ["build_unit", "build_unit_offset"]:
			roots.append(spec)
	document.roots = roots
	document.templates = {"unit": unit, "queue_entry": queue_entry}
	document.coordinate_space = "baseline_1080"
	_ui = UiRuntime.new()
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_tooltip = Tooltip.new()
	add_child(_tooltip)
	_tooltip.setup(_ui, directory)
	_ui.show_window("build_army_view")
	size = native_rect.size
	mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.view.bind_button("back_button", _close)
	_cancel_mark = _ui.font_cache.texture_for("GFX_alerticon_dismiss_always")
	for type: String in ["fire", "shock", "morale"]:
		var icon := _ui.find_named("icon_" + type)
		icon.mouse_filter = Control.MOUSE_FILTER_STOP
		icon.tooltip_text = _loc("PW_" + type.to_upper())
	_queue = _ui.find_named("buildqueue").get_node("Items")
	var origin: Vector2 = _ui.positions.build_unit
	var step: Vector2 = _ui.positions.build_unit_offset
	for index in UNITS.size():
		var kind: String = UNITS[index]
		var row := _ui.instance_template("unit", _ui.focus)
		var button := _ui.find_named("build_unit_banner", row) as Button
		row.position = origin + step * index
		row.size.x = button.size.x
		_set_unit(row, kind)
		button.pressed.connect(_recruit.bind(kind))
		_offers[kind] = row
	var queue_label := _ui.find_named("label_buildq")
	_failure = Label.new()
	_failure.position = queue_label.position - Vector2(0, 31)
	_failure.size.x = size.x - (queue_label.position.x - art.x) * 2.0
	_failure.add_theme_color_override("font_color", Color(1.0, 0.69, 0.56))
	_failure.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_failure.mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.focus.add_child(_failure)
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		if change.reset or change.date_changed or _province_id in change.provinces or GameSession.get_player_country() in change.countries:
			_schedule_refresh())
	return true


func present(province_id: int) -> void:
	if _ui == null:
		return
	if province_id != _province_id:
		_show_failure("")
		_ui.find_named("buildqueue").scroll_vertical = 0
	_province_id = province_id
	visible = province_id > 0
	if visible:
		_refresh()


func _schedule_refresh() -> void:
	if not is_visible_in_tree() or _refresh_queued:
		return
	_refresh_queued = true
	_refresh.call_deferred()


func _refresh() -> void:
	_refresh_queued = false
	if _province_id == 0 or not is_visible_in_tree():
		return
	var info := GameSession.backend.get_recruitment_info(_province_id)
	for kind: String in UNITS:
		var row := _offers[kind]
		var offer := {}
		for entry: Dictionary in info.get("offers", []):
			if entry.kind_id == kind:
				offer = entry
				break
		var button := _ui.find_named("build_unit_banner", row) as Button
		button.disabled = not offer.get("can_recruit", false)
		if offer.is_empty():
			_tooltip.bind_tip(button, "炮兵尚未开放招募" if kind == "artillery" else _loc("MACRO_NOT_CONTROLLED").replace("$PROV$", str(info.get("province_name", ""))))
			_set_row_text(row, "unit_cost", "—")
			_set_row_text(row, "unit_buildtime", "")
			continue
		var price := str(offer.cost)
		if "." in price: price = price.rstrip("0").trim_suffix(".")
		_set_row_text(row, "unit_cost", price + "¤")
		_set_row_text(row, "unit_buildtime", _loc("DURATION_DAYS").replace("$NUM$", str(offer.days)))
		var tip := _loc("CONFORM_TO_TEMPLATE_MANPOWER_COST").strip_edges().replace("$VAL|Y$", "§Y%s§!" % offer.manpower_cost)
		if button.disabled:
			tip += "\n" + str(offer.reason)
		elif offer.completes_on != null:
			tip += "\n" + _loc("DIP_FABRICATE_COMPLETION_DATE").replace("$DATE$", str(offer.completes_on))
		_tooltip.bind_tip(button, tip)
	var manpower: Variant = info.get("manpower")
	_ui.view.set_text("force_limit", "%s: %d" % [_loc("PW_MANPOWER"), manpower.available] if manpower != null else "")
	_fill_queue(info.get("orders", []))


func _fill_queue(items: Array) -> void:
	_ui.view.set_text("label_buildq", "%s (%d)" % [_loc("ARMY_RECRUITMENTS"), items.size()])
	var stale := _orders.keys()
	for order: Dictionary in items:
		var id: int = order.id
		var row := _orders.get(id) as Control
		if row == null:
			row = _ui.instance_template("queue_entry", _queue)
			row.custom_minimum_size.y = row.size.y
			_set_unit(row, order.kind_id)
			_ui.find_named("qband_regiment", row).pressed.connect(_cancel.bind(id))
			var date := _ui.find_named("subunit_date", row)
			var mark := TextureRect.new()
			mark.name = "CancelMark"
			mark.texture = _cancel_mark
			mark.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			mark.mouse_filter = Control.MOUSE_FILTER_IGNORE
			mark.size = Vector2(16, 16)
			date.size.x -= mark.size.x + 6
			mark.position = Vector2(date.position.x + date.size.x + 4, (row.size.y - mark.size.y) / 2.0)
			row.add_child(mark)
			_orders[id] = row
		stale.erase(id)
		var button := _ui.find_named("qband_regiment", row) as Button
		button.disabled = not order.can_cancel
		row.get_node("CancelMark").visible = order.can_cancel
		_set_row_text(row, "subunit_date", str(order.completes_on))
		var status := _loc("UNIT_QUEUED") if order.queued else "%d%%" % order.progress
		var days := _loc("DURATION_DAYS").replace("$NUM$", str(order.days_remaining))
		var tip := "%s · %s\n%s → %s" % [status, days, order.started_on, order.completes_on]
		if order.can_cancel:
			tip += "\n%s\n%s %s %s" % [_loc("CANCEL_UNIT_PRODUCTION"), _loc("CANCEL_MIL_CON_REFUND"),
				_loc("CANCEL_MIL_CON_REFUND_CASH").replace("$CASH|+1$", "§G%s§!" % order.refund_cost),
				_loc("CANCEL_MIL_CON_REFUND_MAN").replace("$MAN|+0$", "§G%d§!" % order.refund_manpower)]
		else:
			tip += "\n" + _loc("MACRO_CANT_CANCEL_BECAUSE_OTHERS")
		_tooltip.bind_tip(button, tip)
	for id: int in stale:
		var row := _orders[id]
		_queue.remove_child(row)
		row.queue_free()
		_orders.erase(id)


func _recruit(kind: String) -> void:
	_show_failure(await GameSession.start_recruitment(_province_id, kind))


func _cancel(id: int) -> void:
	_show_failure(await GameSession.cancel_recruitment(_province_id, id))


func _show_failure(message: String) -> void:
	_failure.text = message
	_failure.tooltip_text = message
	_failure.visible = not message.is_empty()


func _close() -> void:
	present(0)
	close_requested.emit()


func _unhandled_key_input(event: InputEvent) -> void:
	if is_visible_in_tree() and event.is_action_pressed("ui_cancel") and not event.is_echo():
		get_viewport().set_input_as_handled()
		_close()


func _set_unit(row: Control, kind: String) -> void:
	var icon := _ui.find_named("icon_type", row) as TextureRect
	icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite")), UNITS.find(kind) + 1)
	_set_row_text(row, "unit_name", _loc("LEDGER_" + kind.to_upper()))


func _set_row_text(row: Control, name: String, value: String) -> void:
	var label := _ui.find_named(name, row) as RichTextLabel
	if label.get_meta("recruitment_text", "") != value:
		UiRichText.set_source(label, value, _ui.font_cache)
		label.set_meta("recruitment_text", value)


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


static func _child(parent: Dictionary, wanted: String) -> Dictionary:
	for item: Dictionary in parent.get("children", []):
		if item.name == wanted:
			return item
	return {}


static func _point(value: Dictionary) -> Vector2:
	return Vector2(float(value.x), float(value.y))


static func _apply_text_inset(spec: Dictionary) -> void:
	if spec.kind != "text":
		return
	var mode: Dictionary = spec.layout.mode
	for field: Dictionary in spec.extensions:
		if str(field.key).to_lower() != "bordersize":
			continue
		for axis: Dictionary in field.value.value:
			var inset := int(axis.value.value)
			mode.position[axis.key] += inset
			if axis.key == "x":
				mode.max_size.x -= 2 * inset
		break
