# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/countrytechnologyview.gui"
const ROOT := "countrytechnologyview"
const BRANCHES := ["adm", "dip", "mil"]
const ROW_SLOTS := ["tech", "current_techlevel_bg", "current_tech_level", "tech_research",
	"tech_icon", "diplo_tech_icon", "tech_research_name", "time_icon", "time_value",
	"tech_allowed_idea_groups", "tech_allowed_idea_groups_value"]

var view: UiView
var _runtime: UiRuntime
var _original := false
var _context: UiDataContext
var _quotes: Dictionary = {}
var _pending: Dictionary = {}
var _receipts: Dictionary = {}


func setup(directory: String, shell_origin: Vector2, source: Dictionary = {}) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_runtime = UiRuntime.new()
	add_child(_runtime)
	if source.is_empty() and not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
		if loaded.ok:
			source = loaded.document
	_original = _open_original(source, shell_origin)
	if not _original:
		_open_fallback()
	view = _runtime.view
	view.bind_button("close_button", close_requested.emit)
	for branch: String in BRANCHES:
		var row := view.get_control(branch)
		if _original:
			row.custom_minimum_size.y = row.size.y
		var research := view.get_control_in(row, "tech_research") as BaseButton
		if research != null:
			research.pressed.connect(_purchase.bind(branch))
		view.set_text_in_any(row, ["tech"], GameSession.assets.localise_eu4(branch + "_tech"))
	_context = GameSession.ui_root_context.create_child("technology")
	_runtime.attach_context(_context)
	_context.watch("technology.rows", _present)
	_context.subscribe("technology", "player")
	_present([])


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _open_original(document: Dictionary, shell_origin: Vector2) -> bool:
	if document.is_empty():
		return false
	var window: Dictionary = document.templates.get(ROOT, {}).duplicate(true)
	if window.is_empty():
		return false
	window.children = window.children.filter(func(spec: Dictionary) -> bool:
		return spec.name in ["countrytechnologyview_bg", "window_title", "close_button", "tables"])
	var tables: Dictionary = {}
	for item: Dictionary in window.children:
		if item.name == "tables":
			tables = item
			break
	if tables.is_empty():
		return false
	for branch: String in BRANCHES:
		var row: Dictionary = document.templates.get(ROOT + "_table_" + branch + "_tech", {}).duplicate(true)
		if row.is_empty():
			return false
		row.name = branch
		row.children = row.children.filter(func(spec: Dictionary) -> bool: return spec.name in ROW_SLOTS)
		tables.children.append(row)
	var mounted := document.duplicate()
	mounted.roots = [window]
	mounted.templates = {}
	mounted.coordinate_space = "baseline_1080"
	_runtime.open_spec(mounted, GameSession.ui_font_cache)
	_runtime.source_file = SOURCE
	_runtime.show_window(ROOT)
	var background := _runtime.view.get_control("countrytechnologyview_bg") as TextureRect
	if background == null or background.texture == null:
		return false
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	_runtime.focus.position -= shell_origin
	size = (_runtime.focus.position + background.position + background.size).max(background.size)
	return true


func _open_fallback() -> void:
	var rows: Array = [UiSpec.text("window_title", {"text": "Technology"})]
	for branch: String in BRANCHES:
		rows.append(UiSpec.row(branch, {"gap": 8}, [
			UiSpec.text("tech"), UiSpec.text("current_tech_level"),
			UiSpec.button("tech_research", {"text": "Research"}), UiSpec.text("tech_research_name"),
			UiSpec.text("time_value"), UiSpec.text("tech_allowed_idea_groups_value")]))
	rows.append(UiSpec.button("close_button", {"text": "Close"}))
	_runtime.open_spec(UiSpec.document("technology", [UiSpec.column("technology_fallback", {"gap": 6}, rows)]))
	size = _runtime.view.root.get_combined_minimum_size()


func _present(data: Variant) -> void:
	_quotes.clear()
	if data is Array:
		for quote: Dictionary in data:
			_quotes[quote.branch] = quote
	for branch: String in BRANCHES:
		var row := view.get_control(branch)
		var quote: Dictionary = _quotes.get(branch, {})
		var current: Variant = quote.get("current_level")
		view.set_text_in_any(row, ["current_tech_level"], "-" if current == null else str(current))
		var slots: Variant = quote.get("idea_slots")
		view.set_text_in_any(row, ["tech_allowed_idea_groups_value"], "" if slots == null else str(slots))
		var next_text := "Maximum level" if quote.get("error") == "maximum_technology_level" else "Unavailable"
		var tooltip := next_text
		var time_text := ""
		var research := view.get_control_in(row, "tech_research") as BaseButton
		if quote.has("next_level"):
			next_text = "Level %d  (%d)" % [quote.next_level, quote.cost]
			tooltip = "Level %d (%d)\n%d points = %d base + %d time scaling + %d ahead of time (%d years)\nAvailable: %d" % [
				quote.next_level, quote.historical_year, quote.cost, quote.base_cost, quote.time_cost,
				quote.ahead_cost, quote.ahead_years, quote.available]
			if quote.shortfall > 0:
				tooltip += "\nNeed %d more points" % quote.shortfall
			if quote.ahead_years > 0:
				time_text = "+%.0f%%" % (100.0 * quote.ahead_cost / quote.base_cost)
		if _receipts.has(branch):
			tooltip += "\n" + str(_receipts[branch])
		view.set_text_in_any(row, ["tech_research_name"], next_text)
		view.set_text_in_any(row, ["time_value"], time_text)
		if research != null:
			research.disabled = not quote.has("next_level") or quote.get("shortfall", 0) > 0 or _pending.has(branch)
			research.tooltip_text = tooltip


func _purchase(branch: String) -> void:
	var quote: Dictionary = _quotes.get(branch, {})
	if not quote.has("next_level") or quote.shortfall > 0 or _pending.has(branch):
		return
	_pending[branch] = true
	view.set_disabled_in_any(view.get_control(branch), ["tech_research"], true)
	var result := await GameSession.dispatch_command("advance_technology", {
		"branch": branch, "level": quote.next_level, "quoted_cost": quote.cost})
	_pending.erase(branch)
	if result.ok:
		_receipts[branch] = "Researched level %d for %d points" % [result.outcome.level, result.outcome.paid]
	else:
		_receipts[branch] = result.message
		var dialog := AcceptDialog.new()
		dialog.dialog_text = result.message
		add_child(dialog)
		dialog.confirmed.connect(dialog.queue_free)
		dialog.canceled.connect(dialog.queue_free)
		dialog.popup_centered()
	_present(_quotes.values())
