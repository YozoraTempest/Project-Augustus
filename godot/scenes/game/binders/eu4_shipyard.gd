# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const KINDS := ["light", "heavy", "galley", "transport"]
const FRAMES := [5, 4, 6, 7]
const TYPE_KEYS := ["LIGHT_SHIP", "HEAVY_SHIP", "GALLEY", "TRANSPORT"]
const OFFER_MARKERS := ["build_unit", "build_unit_offset"]

var _ui: UiRuntime
var _rows: Array[Control] = []
var _queue: VBoxContainer
var _queue_labels: Array[Label] = []
var _fallback: VBoxContainer
var _status: Label
var _port := 0
var _failure := ""

func setup(directory: String, host: Control) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	hide()
	if host == null or not _mount_original(directory, host):
		_fallback = VBoxContainer.new()
		var panel := PanelContainer.new()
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
	GameSession.world_committed.connect(func(_change: Dictionary) -> void:
		if visible: _refresh())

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
	_port = port
	_failure = ""
	visible = port > 0
	if visible: _refresh()

func _refresh() -> void:
	var info := GameSession.backend.get_shipyard(_port)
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
			button.disabled = not reason.is_empty()
			button.tooltip_text = tip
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
			if label.visible: label.text = "%s · %s" % [orders[index].name, orders[index].ready]

func _bind_order(row: Control, order: Dictionary, is_new: bool) -> void:
	if is_new: row.custom_minimum_size.y = row.size.y
	_ui.view.set_text_in_any(row, ["unit_name"], str(order.name))
	_ui.view.set_text_in_any(row, ["subunit_date"], str(order.ready))
	_icon(row, KINDS.find(order.kind))
	var band := _ui.view.get_control_in(row, "qband_regiment")
	if band != null: band.tooltip_text = "%d%%" % (float(order.progress) / 10.0)

func _build(kind: String) -> void:
	var result := await GameSession.dispatch_command("build_ship", {"province_id": _port, "kind": kind})
	if result.ok: GameSession.ui_feedback.play_cue("build_navy")
	_failure = result.message
	if visible: _refresh()

func _icon(entry: Control, index: int) -> void:
	var icon := _ui.find_named("icon_type", entry) as TextureRect
	if icon != null and index >= 0:
		icon.texture = _ui.font_cache.inline_icon(str(icon.get_meta("eu4_sprite", "")), FRAMES[index])

static func _child(parent: Dictionary, name: String) -> Dictionary:
	for item: Dictionary in parent.get("children", []):
		if item.name == name: return item
	return {}
