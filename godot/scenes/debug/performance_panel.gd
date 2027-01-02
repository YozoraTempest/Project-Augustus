# SPDX-License-Identifier: GPL-3.0-only
extends UiRuntime

signal debug_ended

const Capture := preload("res://scenes/debug/performance_capture.gd")
const GROUPS := ["regular", "month_start", "new_year"]
const COLUMNS := ["group", "days", "median", "p95", "peak", "date"]
const EMPTY := "—"

var clock: SpeedControlsBinder
var capture := Capture.new()
var _next_read := 0
var _card: Control
var _font_sizes: Dictionary[String, int] = {}


func _ready() -> void:
	super()
	mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
	focus_behavior_recursive = Control.FOCUS_BEHAVIOR_DISABLED
	open_spec(_document())
	_card = view.get_control("metrics")
	_card.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	_card.minimum_size_changed.connect(_layout)
	get_viewport().size_changed.connect(_layout)
	AppSettings.gui_scale_changed.connect(_scale_text)
	GameSession.clock_changed.connect(_receive)
	_receive()
	_scale_text()


func _text(slot: String, props: Dictionary = {}) -> Dictionary:
	_font_sizes[slot] = 0
	return UiSpec.text(slot, props)


func _document() -> Dictionary:
	var cells := []
	for column: String in COLUMNS:
		cells.append(_text("head_" + column, {"theme_token": "text.muted",
			"text": tr("AUG_PERF_" + column.to_upper())}))
	for group: String in GROUPS:
		for column: String in COLUMNS:
			cells.append(_text(group + "_" + column, {
				"text": tr("AUG_PERF_" + group.to_upper()) if column == "group" else EMPTY}))
	return UiSpec.document("native://performance", [UiSpec.panel("metrics", {
		"theme_token": "panel.card", "padding": [12, 16, 12, 16], "gap": 5, "pass_through": true}, [
		_text("rate", {"theme_token": "text.heading", "text": tr("AUG_PERF_WAIT")}),
		_text("window"),
		_text("dates", {"theme_token": "text.muted"}),
		UiSpec.grid("groups", {"columns": COLUMNS.size(), "h_gap": 16, "v_gap": 3}, cells),
		_text("stages"),
		_text("slowest", {"theme_token": "text.muted"}),
		_text("frames", {"theme_token": "positive"}),
		_text("commands", {"text": tr("AUG_PERF_HINT"), "theme_token": "text.muted"}),
	])])


# Render glyphs at the target size. Only shrink the card if it cannot fit.
func _scale_text() -> void:
	for slot: String in _font_sizes:
		var label := view.get_control(slot) as RichTextLabel
		if _font_sizes[slot] == 0:
			_font_sizes[slot] = label.get_theme_font_size("normal_font_size")
		label.add_theme_font_size_override("normal_font_size", roundi(_font_sizes[slot] * AppSettings.gui_scale))
	_layout()


func _layout() -> void:
	var viewport := get_viewport_rect().size
	var extent := _card.get_combined_minimum_size().max(Vector2(540 * AppSettings.gui_scale, 1))
	var top := minf(92.0, viewport.y * 0.15)
	var available := (viewport - Vector2(24, top + 12)).max(Vector2.ONE)
	var factor := minf(1.0, minf(available.x / extent.x, available.y / extent.y))
	_card.size = extent
	_card.scale = Vector2.ONE * factor
	_card.position = Vector2(viewport.x - extent.x * factor - 12, top)


func _receive() -> void:
	capture.received = GameSession.get_clock_state().get("date", "")


func _process(_delta: float) -> void:
	var now := Time.get_ticks_usec()
	capture.frame(now)
	if capture.received != capture.refreshed and clock.shows_date(capture.received):
		capture.refreshed = capture.received
	if now >= _next_read:
		_next_read = now + 500000
		var data := GameSession.performance_metrics(false)
		if data.enabled:
			_display(data)
		elif not GameSession.session.is_debug_enabled():
			debug_ended.emit()


func _display(data: Dictionary) -> void:
	var rate := EMPTY
	if data.elapsed_ms > 0:
		rate = "%.2f" % (data.days * 1000.0 / data.elapsed_ms)
	var state := tr("AUG_PERF_PAUSED") if data.paused else tr("AUG_PERF_RUNNING")
	view.set_text("rate", tr("AUG_PERF_RATE") % [rate, data.days, state])
	var period := tr("AUG_PERF_YEAR") if data.full_year else tr("AUG_PERF_PARTIAL")
	view.set_text("window", tr("AUG_PERF_WINDOW") % [period, data.elapsed_ms / 1000.0, data.paused_ms / 1000.0])
	view.set_text("dates", tr("AUG_PERF_DATES") % [_date(data.end_date), _date(capture.received), _date(capture.refreshed)])
	for group: String in GROUPS:
		var row: Dictionary = data[group]
		view.set_text(group + "_days", str(row.days))
		view.set_text(group + "_median", _ms(row, "median_ms"))
		view.set_text(group + "_p95", _ms(row, "p95_ms"))
		view.set_text(group + "_peak", _ms(row, "max_ms"))
		view.set_text(group + "_date", _date(row.slowest_date))
	view.set_text("stages", tr("AUG_PERF_TOTAL") % _largest(data.all.stages_ms, data.days))
	view.set_text("slowest", tr("AUG_PERF_SLOW") % [_date(data.slowest_date), _largest(data.slowest_stages_ms, data.days)])
	var frames := capture.frame_stats()
	view.set_text("frames", tr("AUG_PERF_FRAMES") % [frames.count, frames.p95_ms, frames.p99_ms]
		if frames.count else tr("AUG_PERF_WAIT_FRAMES"))


func _largest(stages: Dictionary, days: int) -> String:
	if days == 0:
		return EMPTY
	var keys := Capture.STAGES.duplicate()
	keys.sort_custom(func(a: String, b: String) -> bool: return stages[a] > stages[b])
	var names := PackedStringArray()
	for key: String in keys.slice(0, 2):
		names.append("%s %s" % [tr("AUG_PERF_" + key.to_upper()), _duration(stages[key])])
	return "  ·  ".join(names)


static func _ms(row: Dictionary, field: String) -> String:
	return _duration(row[field]) if row.days else EMPTY


static func _duration(ms: float) -> String:
	if ms > 0.0 and ms < 0.001:
		return "<0.001"
	return "%.3f" % ms if ms < 1.0 else "%.1f" % ms


static func _date(value: String) -> String:
	return value if not value.is_empty() else EMPTY
