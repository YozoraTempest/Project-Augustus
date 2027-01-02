# SPDX-License-Identifier: GPL-3.0-only
extends UiRuntime

const Capture := preload("res://scenes/debug/performance_capture.gd")
const GROUPS := ["regular", "month_start", "new_year"]
const COLUMNS := ["group", "days", "median", "p95", "peak", "date"]
const EMPTY := "—"

var clock: SpeedControlsBinder
var capture := Capture.new()
var _next_read := 0
var _card: Control


func _ready() -> void:
	super()
	mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
	focus_behavior_recursive = Control.FOCUS_BEHAVIOR_DISABLED
	open_spec(_document())
	_card = view.get_control("metrics")
	_card.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	_card.minimum_size_changed.connect(_layout)
	get_viewport().size_changed.connect(_layout)
	AppSettings.gui_scale_changed.connect(_layout)
	GameSession.clock_changed.connect(_receive)
	_receive()
	_layout()


func _document() -> Dictionary:
	var cells := []
	for column: String in COLUMNS:
		cells.append(UiSpec.text("head_" + column, {"theme_token": "text.muted",
			"text": tr("AUG_PERF_" + column.to_upper())}))
	for group: String in GROUPS:
		for column: String in COLUMNS:
			cells.append(UiSpec.text(group + "_" + column, {
				"text": tr("AUG_PERF_" + group.to_upper()) if column == "group" else EMPTY}))
	return UiSpec.document("native://performance", [UiSpec.panel("metrics", {
		"theme_token": "panel.card", "padding": [12, 16, 12, 16], "gap": 5, "pass_through": true}, [
		UiSpec.text("rate", {"theme_token": "text.heading", "text": tr("AUG_PERF_WAIT")}),
		UiSpec.text("window"),
		UiSpec.text("dates", {"theme_token": "text.muted"}),
		UiSpec.grid("groups", {"columns": COLUMNS.size(), "h_gap": 16, "v_gap": 3}, cells),
		UiSpec.text("stages"),
		UiSpec.text("slowest", {"theme_token": "text.muted"}),
		UiSpec.text("frames", {"theme_token": "positive"}),
		UiSpec.text("commands", {"text": tr("AUG_PERF_HINT"), "theme_token": "text.muted"}),
	])])


func _layout() -> void:
	var viewport := get_viewport_rect().size
	var extent := _card.get_combined_minimum_size().max(Vector2(540, 1))
	var top := minf(92.0, viewport.y * 0.15)
	var available := (viewport - Vector2(24, top + 12)).max(Vector2.ONE)
	var factor := minf(AppSettings.gui_scale, minf(available.x / extent.x, available.y / extent.y))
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
		names.append("%s %.1f" % [tr("AUG_PERF_" + key.to_upper()), stages[key]])
	return "  ·  ".join(names)


static func _ms(row: Dictionary, field: String) -> String:
	return "%.1f" % row[field] if row.days else EMPTY


static func _date(value: String) -> String:
	return value if not value.is_empty() else EMPTY
