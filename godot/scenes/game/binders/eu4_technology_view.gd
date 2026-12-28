# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal origin_requested(id: int)
signal institution_map_requested(id: String)

const Institutions := preload("res://scenes/game/binders/eu4_country_institutions.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const DOMAINS := AugustusSession.DIRTY_INSTITUTIONS | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MAP_CONTROL

const SOURCE := "interface/countrytechnologyview.gui"
const ROOT := "countrytechnologyview"
const BRANCHES := ["adm", "dip", "mil"]
const ROW_SLOTS := ["required_institutions_box", "tech", "current_techlevel_bg", "current_tech_level", "tech_research",
	"tech_icon", "diplo_tech_icon", "tech_research_name", "time_icon", "time_value",
	"tech_allowed_idea_groups", "tech_allowed_idea_groups_value"]

var view: UiView
var _runtime: UiRuntime
var _original := false
var _epoch := -1
var _institutions: Institutions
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
	if _original and view.has_control("institutions_window"):
		_institutions = Institutions.new(view, origin_requested.emit, institution_map_requested.emit)
		close_requested.connect(close_institutions)
		visibility_changed.connect(_institutions_visibility_changed)
	for branch: String in BRANCHES:
		var row := view.get_control(branch)
		if _original:
			row = view.instance_template(ROOT + "_table_" + branch + "_tech", view.get_control("tables"))
			view.alias_control(branch, [ROOT + "_table_" + branch + "_tech"])
			for child: Control in row.get_children():
				if child.get_meta("eu4_name", "") not in ROW_SLOTS:
					child.hide()
		var research := view.get_control_in(row, "tech_research") as BaseButton
		if research != null:
			research.pressed.connect(_purchase.bind(branch))
		view.set_text_in_any(row, ["tech"], GameSession.assets.localise_eu4(branch + "_tech"))
	GameSession.ui_refresh.register(self, [self, view.root], _matches_commit, _refresh)


func close_institutions() -> void:
	if _institutions != null:
		_institutions.close()


func _institutions_visibility_changed() -> void:
	if not is_visible_in_tree():
		close_institutions()


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & DOMAINS) != 0


func _refresh(change: Dictionary) -> void:
	var epoch := int(change.epoch) if change.has("epoch") else int(GameSession.session.get_ui_read_version().epoch)
	if _epoch != epoch:
		_pending.clear()
		_receipts.clear()
		_epoch = epoch
	_present(GameSession.session.get_technology_panel())
	if _institutions != null:
		_institutions.present(GameSession.session.get_country_institutions())


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _open_original(document: Dictionary, shell_origin: Vector2) -> bool:
	if document.is_empty():
		return false
	var window: Dictionary = document.templates.get(ROOT, {})
	if window.is_empty():
		return false
	for branch: String in BRANCHES:
		if not document.templates.has(ROOT + "_table_" + branch + "_tech"):
			return false
	window = window.duplicate(true)
	var drawer := Layout.child(window, "institutions_window")
	if not drawer.is_empty():
		# 抽屉在科技窗口内绘制，但声明位置使用国家窗口的屏幕原点。
		Layout.shift(drawer, -Layout.shown(window))
	var mounted := document.duplicate()
	mounted.roots = [window]
	mounted.coordinate_space = "baseline_1080"
	_runtime.responsive = true
	_runtime.open_spec(mounted, GameSession.ui_font_cache)
	for slot in ["innovativeness_icon", "innovativeness_text"]:
		if _runtime.view.has_control(slot):
			_runtime.view.set_visible(slot, false)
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
	var rows: Array = [UiSpec.text("window_title", {"text": GameText.label("HEADER_TECHNOLOGY")})]
	for branch: String in BRANCHES:
		rows.append(UiSpec.row(branch, {"gap": 8}, [
			UiSpec.text("tech"), UiSpec.text("current_tech_level"),
			UiSpec.button("tech_research", {"text": "Research"}), UiSpec.text("tech_research_name"),
			UiSpec.text("time_value"), UiSpec.text("tech_allowed_idea_groups_value")]))
	rows.append(UiSpec.button("close_button", {"text": GameText.label("CLOSE")}))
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
		if _institutions != null:
			_institutions.required(row, quote.get("required_institutions", []))
		var current: Variant = quote.get("current_level")
		view.set_text_in_any(row, ["current_tech_level"], "-" if current == null else str(current))
		var slots: Variant = quote.get("idea_slots")
		view.set_text_in_any(row, ["tech_allowed_idea_groups_value"], "" if slots == null else str(slots))
		var next_text := tr("AUG_TECH_UNAVAILABLE")
		var tooltip := next_text
		if quote.get("error") == "maximum_technology_level":
			next_text = tr("AUG_TECH_MAXIMUM_LEVEL")
			tooltip = GameSession.assets.localisation_source("CV_TECH_RESEARCH_MAXED")
		var time_text := ""
		var research := view.get_control_in(row, "tech_research") as BaseButton
		if quote.has("next_level"):
			var level := "%s %d" % [GameText.label("TECH_NEXT_LEVEL").strip_edges(), quote.next_level]
			next_text = _format("TECH_LEVEL_NEEDED", {"TECH": level, "VAL": quote.cost})
			var name: String = GameSession.assets.localisation_source("%s_tech_cs_%d_name" % [branch, quote.next_level])
			var technology := _format("TECH_LEVEL_NEEDED", {"TECH": name if not name.is_empty() else level, "VAL": quote.historical_year})
			var power := GameText.label(branch.to_upper())
			tooltip = _format("CV_RESEARCH_TECH", {"NAME": technology}) + "\n"
			tooltip += _format("TECH_EXPL_BASE_COST", {"VAL": quote.base_cost})
			tooltip += tr("AUG_TECH_COST_DETAIL").format({"time": quote.time_cost,
				"ahead": quote.ahead_cost, "years": quote.ahead_years}) + "\n"
			if not str(quote.get("modifiers", "")).is_empty():
				tooltip += str(quote.modifiers) + "\n"
			if quote.shortfall > 0:
				tooltip += _format("CV_RESEARCH_TECH_NOPOWER", {"TYPE": power,
					"POWER_COST": quote.cost, "POWER_AVAILABLE": quote.available})
			else:
				tooltip += _format("CV_RESEARCH_TECH_DESC", {"NAME": name if not name.is_empty() else level,
					"POWER_COST": quote.cost, "TYPE": power})
				tooltip += "\n" + tr("AUG_POWER_POINTS_AVAILABLE").format({"points": quote.available})
			if quote.ahead_years > 0:
				time_text = "+%.0f%%" % (100.0 * quote.ahead_cost / quote.base_cost)
		if _receipts.has(branch):
			tooltip += "\n" + str(_receipts[branch])
		view.set_text_in_any(row, ["tech_research_name"], next_text)
		view.set_text_in_any(row, ["time_value"], time_text)
		if research != null:
			research.disabled = not quote.has("next_level") or quote.get("shortfall", 0) > 0 or _pending.has(branch)
			GameSession.ui_tooltip_manager.set_text_tooltip(research, tooltip, "")


func _format(key: String, values: Dictionary) -> String:
	var text: String = GameSession.assets.localisation_source(key)
	for parameter: String in values:
		text = text.replace("$" + parameter + "$", str(values[parameter]))
	return text


func _purchase(branch: String) -> void:
	var quote: Dictionary = _quotes.get(branch, {})
	if not quote.has("next_level") or quote.shortfall > 0 or _pending.has(branch):
		return
	_pending[branch] = true
	var epoch := _epoch
	view.set_disabled_in_any(view.get_control(branch), ["tech_research"], true)
	var result := await GameSession.dispatch_command("advance_technology", {
		"branch": branch, "level": quote.next_level, "quoted_cost": quote.cost})
	if epoch != int(GameSession.session.get_ui_read_version().epoch):
		return
	_pending.erase(branch)
	if result.ok:
		_receipts[branch] = tr("AUG_TECH_RESEARCHED").format({"level": result.outcome.level, "points": result.outcome.paid})
	else:
		_receipts[branch] = result.message
	_refresh({})
