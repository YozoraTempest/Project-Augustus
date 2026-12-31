# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const KINDS := ["light", "heavy", "galley", "transport"]
const FRAMES := [5, 4, 6, 7]
const TYPE_KEYS := ["LIGHT_SHIP", "HEAVY_SHIP", "GALLEY", "TRANSPORT"]
const OFFER_MARKERS := ["build_unit", "build_unit_offset"]
const DIRTY := AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_TREASURY \
	| AugustusSession.DIRTY_MANPOWER | AugustusSession.DIRTY_MONARCH_PWR \
	| AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_PROVINCE_ECO \
	| AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_CONSTRUCTION

var _ui: UiRuntime
var _rows: Array[Control] = []
var _queue: VBoxContainer
var _queue_labels: Array[Label] = []
var _fallback: VBoxContainer
var _status: Label
var _port := 0
var _failure := ""
var _refresh_id := 0
var _presentation := 0

func setup(directory: String, host: Control) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()
	var window: Control
	if host == null or not _mount_original(directory, host):
		_fallback = VBoxContainer.new()
		var panel := PanelContainer.new()
		window = panel
		add_child(panel)
		panel.add_child(_fallback)
		var back := Button.new()
		back.text = GameText.label("PW_BACK")
		back.pressed.connect(close_requested.emit)
		_fallback.add_child(back)
		for kind: String in KINDS:
			var button := Button.new()
			button.pressed.connect(_build.bind(kind))
			_fallback.add_child(button)
			_rows.append(button)
		_status = Label.new()
		_fallback.add_child(_status)
		_queue = VBoxContainer.new()
		_fallback.add_child(_queue)
	else:
		window = _ui.focus
	_refresh_id = GameSession.ui_refresh.register(self, [window], _matches_commit, _refresh)

func _mount_original(directory: String, host: Control) -> bool:
	if directory.is_empty():
		return false
	var loaded := GameSession.assets.load_ui_document(directory, "interface/provinceview.gui")
	if not loaded.ok or not loaded.document.templates.has_all(["provinceview", "naval_unit", "queue_entry"]):
		return false
	return _mount_document(directory, loaded.document, host)

func _mount_document(directory: String, source: Dictionary, host: Control) -> bool:
	var document: Dictionary = source.duplicate(true)
	var shipyard := _child(_child(document.templates.provinceview, "province_window"), "build_navy_view")
	if shipyard.is_empty() or not UiBuilder.direct_markers(document.roots).has_all(OFFER_MARKERS):
		return false
	var row: Dictionary = document.templates.naval_unit
	row.children = row.children.filter(func(item: Dictionary) -> bool:
		return item.name in ["build_unit_banner", "icon_type", "unit_name", "unit_buildtime", "unit_cost", "unit_men", "speed_value"])
	document.roots = [shipyard] + document.roots.filter(func(spec: Dictionary) -> bool:
		return spec.name in OFFER_MARKERS)
	document.templates = {"naval_unit": row, "queue_entry": document.templates.queue_entry}
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	reparent(host, false)
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_ui = UiRuntime.new()
	_ui.responsive = true
	_ui.repeated_templates = PackedStringArray(["naval_unit", "queue_entry"])
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_ui.show_window("build_navy_view")
	_fit()
	resized.connect(_fit)
	get_viewport().size_changed.connect(_fit)
	var background := _ui.find_named("background")
	if background != null: background.mouse_filter = Control.MOUSE_FILTER_STOP
	_ui.view.bind_button("back_button", close_requested.emit)
	var markers := PackedStringArray(OFFER_MARKERS)
	for index in KINDS.size():
		var entry := _ui.view.mount_template("naval_unit", "build_navy_view", _ui.focus, null, null, markers, index)
		var button := _ui.find_named("build_unit_banner", entry) as BaseButton
		if button != null: button.pressed.connect(_build.bind(KINDS[index]))
		_icon(entry, index)
		_rows.append(entry)
	return true

func _fit() -> void:
	_ui.fit_window(size, 1.0, get_viewport_rect().size)

func present(port: int) -> void:
	_presentation += 1
	_port = port
	_failure = ""
	visible = port > 0
	if visible:
		GameSession.ui_refresh.request(_refresh_id)

func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & DIRTY) != 0

func _refresh(change: Dictionary) -> void:
	if _port <= 0:
		return
	if change.get("reset", false):
		_failure = ""
	var info: Dictionary = GameSession.backend.get_shipyard(_port)
	if info.is_empty():
		close_requested.emit()
		return
	var offers: Array = info.get("offers", [])
	for index in mini(offers.size(), _rows.size()):
		var offer: Dictionary = offers[index]
		var row := _rows[index]
		var category := GameText.label(TYPE_KEYS[index])
		var name: String = offer.get("name", category)
		var price: String = str(offer.get("cost", "—")) + "¤"
		var crew: String = str(offer.get("sailors", "—"))
		var time := GameText.label("DURATION_DAYS").replace("$NUM$", str(offer.get("days", "—")))
		var text := tr("AUG_SHIPYARD_OFFER").format({"type": category, "cost": price, "crew": crew, "sailors": GameText.label("sailors")})
		var reason: String = offer.get("reason", "")
		var tip := text + "\n" + (reason if not reason.is_empty() else GameText.label("FINISHED_ON").replace("$DATE$", str(offer.get("ready", ""))))
		var button: BaseButton = row if _ui == null else _ui.find_named("build_unit_banner", row)
		if button != null:
			if offer.has("flagship_cost"):
				tip += "\n" + tr("AUG_FLAGSHIP_ORDER").format({"cost": offer.flagship_cost, "crew": offer.flagship_sailors, "date": offer.flagship_ready})
			button.disabled = not reason.is_empty() and not offer.has("flagship_cost")
			GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
			button.mouse_filter = Control.MOUSE_FILTER_STOP
		if _ui != null:
			_ui.view.set_text_in_any(row, ["unit_name"], name)
			_ui.view.set_text_in_any(row, ["unit_cost"], price)
			_ui.view.set_text_in_any(row, ["unit_buildtime"], time)
			_ui.view.set_text_in_any(row, ["unit_men"], crew)
			_ui.view.set_text_in_any(row, ["speed_value"], str(offer.get("speed", "")))
		else:
			button.text = text
	var summary := "%s %d / %d" % [GameText.label("sailors"), info.get("available", 0), info.get("capacity", 0)]
	if not _failure.is_empty(): summary = _failure
	var orders: Array = info.get("queue", [])
	if _ui != null:
		_ui.view.set_text("force_limit", summary)
		_ui.view.set_text("label_buildq", GameText.label("QUEUE_SIZE").replace("$SIZE$", str(orders.size())))
	else:
		_status.text = summary
	if _ui != null:
		if _ui.view.has_control("buildqueue"):
			_ui.view.bind_keyed_list("buildqueue", "queue_entry", orders, "id", _bind_order)
	else:
		while _queue_labels.size() < orders.size():
			var label := Label.new()
			_queue.add_child(label)
			_queue_labels.append(label)
		for index in _queue_labels.size():
			var label := _queue_labels[index]
			label.visible = index < orders.size()
			if label.visible:
				label.text = "%s · %s" % [_order_name(orders[index]), orders[index].ready]
				_order_hint(label, orders[index])

func _bind_order(row: Control, order: Dictionary, is_new: bool) -> void:
	if is_new: row.custom_minimum_size.y = row.size.y
	_ui.view.set_text_in_any(row, ["unit_name"], _order_name(order))
	_ui.view.set_text_in_any(row, ["subunit_date"], str(order.ready))
	_icon(row, KINDS.find(order.kind))
	var band := _ui.view.get_control_in(row, "qband_regiment")
	if band != null:
		_order_hint(band, order)

func _order_name(order: Dictionary) -> String:
	return tr("AUG_FLAGSHIP_NAME").format({"name": order.name}) if order.get("flagship", false) else str(order.name)

func _order_hint(control: Control, order: Dictionary) -> void:
	# 原版模板和后备列表都会复用订单控件，只接一次信号，每次更新订单号。
	var handler := _order_input.bind(control)
	if not control.gui_input.is_connected(handler):
		control.gui_input.connect(handler)
	var tip := "%d%%" % (float(order.progress) / 10.0)
	var flagship: bool = order.get("flagship", false)
	control.set_meta("flagship_order", order.id if flagship else 0)
	if flagship:
		control.mouse_filter = Control.MOUSE_FILTER_STOP
		tip += "\n" + tr("AUG_FLAGSHIP_CANCEL")
	GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)

func _order_input(event: InputEvent, control: Control) -> void:
	if not (event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT):
		return
	var order := int(control.get_meta("flagship_order", 0))
	if order == 0: return
	control.accept_event()
	var presentation := _presentation
	var result := await GameSession.dispatch_command("cancel_special_ship", {"province_id": _port, "order_id": order})
	if presentation == _presentation:
		_failure = result.message
		GameSession.ui_refresh.request(_refresh_id, false)

static func _has_flagship_quote(info: Dictionary, kind: String) -> bool:
	return info.get("offers", []).any(func(offer: Dictionary) -> bool:
		return offer.get("kind") == kind and offer.has("flagship_cost"))

func _build(kind: String) -> void:
	if _port <= 0 or not GameSession.ui_refresh.describe(_refresh_id).get("active", false):
		return
	var epoch: int = GameSession.backend.get_ui_read_version().epoch
	var port := _port
	var presentation := _presentation
	var command := "build_ship"
	if Input.is_key_pressed(KEY_SHIFT):
		var info: Dictionary = GameSession.backend.get_shipyard(port)
		if not _has_flagship_quote(info, kind):
			_failure = tr("AUG_FLAGSHIP_UNAVAILABLE")
			GameSession.ui_feedback.play_cue("illegal_moveorder")
			GameSession.ui_refresh.request(_refresh_id, false)
			return
		command = "build_flagship"
	var result := await GameSession.dispatch_command(command, {"province_id": port, "kind": kind})
	if epoch != int(GameSession.backend.get_ui_read_version().epoch):
		return
	if result.ok: GameSession.ui_feedback.play_cue("build_navy")
	if presentation != _presentation:
		return
	_failure = result.message
	GameSession.ui_refresh.request(_refresh_id, false)

func _icon(entry: Control, index: int) -> void:
	var icon := _ui.find_named("icon_type", entry) as TextureRect
	if icon != null and index >= 0:
		icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite", "")), FRAMES[index])

static func _child(parent: Dictionary, name: String) -> Dictionary:
	for item: Dictionary in parent.get("children", []):
		if item.name == name: return item
	return {}
