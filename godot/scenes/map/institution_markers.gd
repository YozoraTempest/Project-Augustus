# SPDX-License-Identifier: GPL-3.0-only
extends Control

const TEMPLATE := "institution_origin_mapicon"

var _map: ProvinceMapView
var _ui := UiRuntime.new()
var _origins := {}
var _markers := {}


func setup(view: ProvinceMapView) -> void:
	_map = view
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_DISABLED
	_ui.hide()
	add_child(_ui)
	_ui.responsive = true
	_ui.open(GameSession.game_directory, "interface/mapicons.gui", GameSession.assets,
		GameSession.ui_font_cache, TEMPLATE)
	_ui.layout_resolution_changed.connect(func(_resolution: Vector2) -> void:
		_rebuild())


func set_origins(origins: Dictionary) -> void:
	if origins == _origins:
		return
	_origins = origins
	_rebuild()


func _rebuild() -> void:
	var retired: Array[Node] = []
	for row: Dictionary in _markers.values():
		retired.append(row.marker)
	UiListController.retire_rows(retired)
	_markers.clear()
	for id: String in _origins:
		var marker := _ui.instance_template(TEMPLATE, self)
		if marker != null:
			var icon := _ui.find_named("institution_icon", marker) as TextureRect
			if icon != null and str(icon.get_meta("eu4_sprite", "")).begins_with("GFX_icon_institution_"):
				var texture := GameSession.ui_font_cache.inline_icon("GFX_icon_institution_" + id)
				if texture != null:
					icon.texture = texture
		else:
			var fallback := Label.new()
			fallback.text = "✦"
			fallback.modulate = Color(1.0, 0.85, 0.46)
			add_child(fallback)
			marker = fallback
		_markers[id] = {"marker": marker, "offset": marker.position,
			"point": _map._backend.get_province_position(_origins[id])}
	update_positions()


func update_positions() -> void:
	for id: String in _markers:
		var row: Dictionary = _markers[id]
		var marker: Control = row.marker
		var province: int = _origins[id]
		var point: Vector2 = row.point
		var anchor := _map.project_marker(point)
		marker.visible = point.x >= 0.0 and _map.province_visibility(province) > 0 \
			and Rect2(Vector2.ZERO, _map.size).grow(maxf(marker.size.x, marker.size.y)).has_point(anchor)
		if marker.visible:
			marker.position = anchor - marker.size * 0.5 + row.offset
