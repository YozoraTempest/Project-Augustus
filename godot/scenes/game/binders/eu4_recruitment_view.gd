# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Guard := preload("res://scenes/game/binders/eu4_guard_rows.gd")
var _fallback: VBoxContainer
var _quotes := {}

const SOURCE := "interface/provinceview.gui"
const UNITS := ["infantry", "cavalry", "artillery"]
const OFFER_MARKERS := ["build_unit", "build_unit_offset"]

var _ui: UiRuntime
var _province_id := 0
var _offers: Dictionary[String, Control] = {}
var _orders: Dictionary[int, Control] = {}
var _companies: MenuButton
var _company_rows: Array = []
var _queue: VBoxContainer
var _failure: Label
var _cancel_mark: Texture2D
var _refresh_queued := false
var _province_host: Control


func setup(directory: String, province_host: Control = null) -> bool:
	if _ui != null or _fallback != null:
		return true
	hide()
	GameSession.ui_refresh.register(self, [self], _matches, func(_change: Dictionary) -> void: _schedule_refresh())
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE) if not directory.is_empty() else {}
	if loaded.get("ok", false) and loaded.document.templates.has_all(["provinceview", "unit", "queue_entry"]) and _mount(directory, loaded.document, province_host):
		return true
	_fallback = Guard.fallback(self, "ARMY_RECRUITMENTS", _close)
	return true


func _mount(directory: String, source: Dictionary, province_host: Control = null) -> bool:
	var document := source.duplicate()
	var province_root: Dictionary = document.templates.provinceview.duplicate()
	var province := _child(province_root, "province_window").duplicate()
	var army := _child(province, "build_army_view")
	if army.is_empty() or not UiBuilder.direct_markers(document.roots).has_all(OFFER_MARKERS):
		return false
	province.children = [army]
	GameSession.ui_font_cache.use_directory(directory)
	if GameSession.ui_font_cache.texture_for(_child(army, "background").style.sprite) == null:
		return false
	var unit: Dictionary = document.templates.unit.duplicate(true)
	# 模拟没有向募兵报价提供兵种点数；不把原版模板的示例点数当成实值。
	unit.children = unit.children.filter(func(item: Dictionary) -> bool:
		return item.name in ["build_unit_banner", "icon_type", "unit_name", "unit_cost", "unit_buildtime"])
	var roots: Array
	if province_host != null:
		# 对局中直接沿用省份页的坐标、缩放和显隐动画。
		reparent(province_host, false)
		set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_province_host = province_host
		roots = [army]
	else:
		province_root.children = [province]
		roots = [province_root]
	for spec: Dictionary in document.roots:
		if spec.name in OFFER_MARKERS:
			roots.append(spec)
	document.roots = roots
	document.templates = {"unit": unit, "queue_entry": document.templates.queue_entry}
	document.coordinate_space = "baseline_1080"
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_fit_window()
	resized.connect(_fit_window)
	get_viewport().size_changed.connect(_fit_window)
	_ui.show_window("build_army_view")
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	var background := _ui.find_named("background")
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	var back := _ui.view.get_control("back_button") as Button
	back.pressed.connect(_close)
	_companies = MenuButton.new()
	_companies.text = _loc("MACRO_HIRE_MERCENARY_COMPANY")
	_companies.position = Vector2(8, 4)
	_companies.get_popup().id_pressed.connect(_hire_company)
	_ui.focus.add_child(_companies)
	# 原版按钮和队列末端相交，返回按钮的可见面积也必须能点击。
	back.get_parent().move_child(back, -1)
	_cancel_mark = _ui.font_cache.texture_for("GFX_alerticon_dismiss_always")
	for type: String in ["fire", "shock", "morale"]:
		var icon := _ui.find_named("icon_" + type)
		icon.mouse_filter = Control.MOUSE_FILTER_STOP
		icon.tooltip_text = _loc("PW_" + type.to_upper())
	_queue = _ui.find_named("buildqueue").get_node("Items")
	var queue_label := _ui.find_named("label_buildq")
	_failure = Label.new()
	_failure.position = queue_label.position - Vector2(0, 31)
	_failure.size.x = background.size.x - (queue_label.position.x - background.position.x) * 2.0
	var error_color := UiValue.palette(queue_label, "negative")
	if error_color != Color.TRANSPARENT:
		_failure.add_theme_color_override("font_color", error_color)
	_failure.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_failure.mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.focus.add_child(_failure)
	return true


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or change.get("date_changed", false) or _province_id in change.get("provinces", []) or GameSession.get_player_country() in change.get("countries", []) or (int(change.get("domains", 0)) & (AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_MERCENARIES | AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_BLOCKADES)) != 0


func _fit_window() -> void:
	var resolution := get_viewport_rect().size
	_ui.fit_window(size if _province_host != null else resolution, 1.0, resolution)


func present(province_id: int) -> void:
	if _fallback != null:
		_province_id = province_id
		visible = province_id > 0
		if visible: _refresh()
		return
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
	var info := Guard.recruitment(_province_id)
	_quotes.clear()
	_company_rows = AugustusGuardView.companies(GameSession.session, _province_id, Guard.day()) if Guard.controlled_seat() else []
	if _companies != null:
		var menu: PopupMenu = _companies.get_popup()
		menu.clear()
		_companies.visible = not _company_rows.is_empty()
		for index: int in _company_rows.size():
			var company: Dictionary = _company_rows[index]
			menu.add_item(_company_title(company), index)
			menu.set_item_disabled(index, not company.enabled)
	if _fallback != null:
		UiListController.replace_contents(_fallback)
		for index: int in _company_rows.size():
			var company: Dictionary = _company_rows[index]
			Guard.action(_fallback, _company_title(company), company.enabled, _hire_company.bind(index))
		for entry: Dictionary in info.get("offers", []):
			var key := Guard.key(entry)
			_quotes[key] = entry
			var title: String = Guard.caption(entry) if entry.get("class") == Guard.CLASS else entry.kind
			Guard.action(_fallback, "%s · %s¤ · %s · %s" % [title, entry.cost, entry.manpower_cost, entry.reason], entry.can_recruit, _recruit.bind(key))
		for order: Dictionary in info.get("orders", []):
			Guard.action(_fallback, "%s · %s · %s" % [GameText.label("CANCEL"), Guard.describe(order), order.completes_on], order.can_cancel, _cancel.bind(order.id, order.get("class", "regular")))
		return
	for old: Control in _offers.values():
		old.hide()
	for offer: Dictionary in info.get("offers", []):
		var key := Guard.key(offer)
		var kind: String = offer.kind_id
		var row: Control = _offers.get(key)
		if row == null:
			row = _ui.view.mount_template("unit", "build_army_view", _ui.focus, null, null, PackedStringArray(OFFER_MARKERS), _quotes.size())
			_set_unit(row, kind)
			_ui.find_named("build_unit_banner", row).pressed.connect(_recruit.bind(key))
			_offers[key] = row
		row.show()
		_quotes[key] = offer
		if offer.get("class") == Guard.CLASS:
			_set_row_text(row, "unit_name", Guard.caption(offer))
		var button := _ui.find_named("build_unit_banner", row) as Button
		button.disabled = not offer.get("can_recruit", false)
		var price := str(offer.cost)
		if "." in price: price = price.rstrip("0").trim_suffix(".")
		_set_row_text(row, "unit_cost", price + "¤")
		_set_row_text(row, "unit_buildtime", _loc("DURATION_DAYS").replace("$NUM$", str(offer.days)))
		var tip := _loc("CONFORM_TO_TEMPLATE_MANPOWER_COST").strip_edges().replace("$VAL|Y$", UiValue.highlight(str(offer.manpower_cost)))
		if not str(offer.get("unit", "")).is_empty():
			tip = _loc(offer.unit) + "\n" + tip
		if button.disabled:
			tip += "\n" + str(offer.reason)
		elif offer.get("completes_on") != null:
			tip += "\n" + _loc("DIP_FABRICATE_COMPLETION_DATE").replace("$DATE$", str(offer.completes_on))
		if offer.has("monthly"):
			tip += "\n%s %s" % [GameText.label("MONTHLY_COST"), offer.monthly]
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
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
			row = _ui.view.mount_clipped_list_template("queue_entry", "buildqueue", _ui.focus)
			if row == null:
				continue
			_set_unit(row, order.kind_id)
			_ui.find_named("qband_regiment", row).pressed.connect(_cancel.bind(id, order.get("class", "regular")))
			var date := _ui.find_named("subunit_date", row)
			var band := _ui.find_named("qband_regiment", row)
			# 原版整行按钮负责点击；角标仅提示这条队列可以取消。
			var mark := TextureRect.new()
			mark.name = "CancelMark"
			mark.texture = _cancel_mark
			mark.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			mark.mouse_filter = Control.MOUSE_FILTER_IGNORE
			mark.size = Vector2.ONE * date.size.y
			mark.position = Vector2(maxf(date.position.x + date.size.x, band.position.x + band.size.x - mark.size.x),
				date.position.y)
			row.add_child(mark)
			_orders[id] = row
		_set_row_text(row, "unit_name", Guard.label() if order.get("class") == Guard.CLASS else _loc("LEDGER_" + str(order.kind_id).to_upper()))
		stale.erase(id)
		var button := _ui.find_named("qband_regiment", row) as Button
		button.disabled = not order.can_cancel
		row.get_node("CancelMark").visible = order.can_cancel
		_set_row_text(row, "subunit_date", str(order.completes_on))
		var status := _loc("UNIT_QUEUED") if order.queued else "%d%%" % order.progress
		var days := _loc("DURATION_DAYS").replace("$NUM$", str(order.days_remaining))
		var tip := "%s · %s\n%s → %s" % [status, days, order.started_on, order.completes_on]
		if not str(order.get("unit", "")).is_empty():
			tip = _loc(order.unit) + "\n" + tip
		if order.can_cancel:
			tip += "\n%s\n%s %s %s" % [_loc("CANCEL_UNIT_PRODUCTION"), _loc("CANCEL_MIL_CON_REFUND"),
				_loc("CANCEL_MIL_CON_REFUND_CASH").replace("$CASH|+1$", UiValue.positive(str(order.refund_cost))),
				_loc("CANCEL_MIL_CON_REFUND_MAN").replace("$MAN|+0$", UiValue.positive(str(order.refund_manpower)))]
		else:
			tip += "\n" + _loc("MACRO_CANT_CANCEL_BECAUSE_OTHERS")
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	var retired: Array[Node] = []
	for id: int in stale:
		retired.append(_orders[id].get_parent())
		_orders.erase(id)
	UiListController.retire_rows(retired)


func _recruit(key: String) -> void:
	var offer: Dictionary = _quotes.get(key, {})
	if not offer.get("can_recruit", false): return
	var result := await Guard.submit(offer, _province_id)
	_schedule_refresh()
	if result.ok: GameSession.ui_feedback.play_cue("build_army")
	_show_failure(result.message)


func _cancel(id: int, regiment_class: String) -> void:
	if regiment_class == Guard.CLASS:
		var result: Dictionary = await GameSession.dispatch_command("cancel_recruitment", {"province_id": _province_id, "order_id": id, "class": regiment_class})
		_show_failure(result.message)
		_schedule_refresh()
		return
	_show_failure(await GameSession.cancel_recruitment(_province_id, id))


func _show_failure(message: String) -> void:
	if _fallback != null:
		_fallback.tooltip_text = message
		return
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


func _company_title(item: Dictionary) -> String:
	return "%s · %s → %s · %s · %s/%s/%s · %s · %s¤ · %s %s¤ · %s" % [item.name, item.home, item.location, item.ready, item.infantry, item.cavalry, item.artillery, item.leader, item.cost, GameText.label("MONTHLY_COST"), item.monthly, item.reason]


func _hire_company(index: int) -> void:
	var offer: Dictionary = _company_rows[index]
	var result: Dictionary = await GameSession.dispatch_command("hire_mercenary", {"expected": offer.expected})
	_schedule_refresh()
	_show_failure(result.message)
