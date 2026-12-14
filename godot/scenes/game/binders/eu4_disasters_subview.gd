# SPDX-License-Identifier: GPL-3.0-only
extends Node

const BOX := "disasters_box"
const TEMPLATE := "disaster_item"
const ICON_FALLBACK := "GFX_idea_unknown"
const DIRTY := AugustusSession.DIRTY_DISASTERS | AugustusSession.DIRTY_MODIFIERS
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")

var _view: UiView
var _box: Control
var _rows: Dictionary = {}
var _models: Dictionary = {}
var _subscription := 0


func setup(view: UiView, _directory: String) -> void:
	_view = view
	_box = view.get_control(BOX)
	if _box == null or view.runtime.top_level_template(TEMPLATE) == null:
		return
	_subscription = GameSession.ui_refresh.register(self, [view.root], _matches, _refresh)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	var data: Variant = GameSession.session.get_disasters_overview() if GameSession.is_started() else {}
	var model: Dictionary = data if data is Dictionary else {}
	var next: Dictionary = {}
	var active: Variant = model.get("active")
	if active is Dictionary:
		var id := str(active.get("id", ""))
		if not id.is_empty():
			next[id] = {"id": id, "active": true,
				"progress_milli": int(active.get("progress_milli", 100000)),
				"tooltip": str(active.get("tooltip", "")), "name": str(active.get("name", id))}
	for candidate: Variant in model.get("candidates", []):
		if not candidate is Dictionary:
			continue
		var id := str(candidate.get("id", ""))
		if id.is_empty() or next.has(id) or int(candidate.get("progress_milli", 0)) <= 0:
			continue
		next[id] = {"id": id, "active": false,
			"progress_milli": int(candidate.get("progress_milli", 0)),
			"tooltip": str(candidate.get("tooltip", "")), "name": str(candidate.get("name", id))}
	if next.keys() != _models.keys():
		var retired: Array[Node] = []
		for id: Variant in _rows:
			if not next.has(id):
				retired.append(_rows[id])
		UiListController.retire_rows(retired)
		for id: Variant in _rows.keys():
			if not next.has(id):
				_rows.erase(id)
		for id: Variant in next:
			if _rows.has(id):
				continue
			var row := _view.instance_template(TEMPLATE, _box)
			if row != null:
				_rows[id] = row
	_models = next
	for id: Variant in _rows:
		_bind_row(_rows[id], next.get(id, {}))

func _bind_row(row: Control, item: Dictionary) -> void:
	if row == null or item.is_empty():
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
		box.y if box.y > 0.0 else row.size.y)
	var id := str(item.get("id", ""))
	var active := bool(item.get("active", false))
	var icon := _view.get_control_in(row, "icon") as TextureRect
	if icon != null:
		var texture := _view.runtime.font_cache.inline_icon("GFX_disaster_" + id, 2 if active else 1)
		if texture == null:
			texture = _view.runtime.font_cache.texture_for(ICON_FALLBACK)
		if texture != null:
			icon.texture = texture
			Layout.fit_intrinsic_art(icon, texture)
	var progress := _view.get_control_in(row, "progress") as TextureRect
	if progress != null:
		var bar: TextureProgressBar = row.get_meta("disaster_meter") if row.has_meta("disaster_meter") else null
		if bar == null or not is_instance_valid(bar):
			bar = Progress.attach(progress, _view.runtime.font_cache)
			if bar != null:
				row.set_meta("disaster_meter", bar)
		if bar != null:
			bar.max_value = 100000
			bar.value = float(item.get("progress_milli", 0))
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, icon, progress, _view.get_control_in(row, "progress_frame")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)
