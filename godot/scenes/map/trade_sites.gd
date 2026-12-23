# SPDX-License-Identifier: GPL-3.0-only
extends Control

const CameraMotion := preload("res://scenes/map/camera_motion.gd")

var _map: ProvinceMapView
var _ui: UiRuntime
var _sites := {}
var _trade_active := false


func setup(view: ProvinceMapView, runtime: UiRuntime) -> void:
	_map = view
	_ui = runtime
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_trade_active(view.surface_trade)


func set_trade_active(active: bool) -> void:
	_trade_active = active
	if not active:
		hide()


func clear() -> void:
	UiListController.retire_rows(get_children())
	_sites.clear()


func sync(rows: Array) -> void:
	if _ui.view == null:
		return
	var seen := {}
	for site: Dictionary in rows:
		var id := int(site.province)
		seen[id] = true
		if _sites.has(id):
			if _sites[id].data == site:
				continue
			_retire(id)
		_sites[id] = {"data": site, "holder": null}
	for id: int in _sites.keys():
		if not seen.has(id):
			_retire(id)


func _retire(id: int) -> void:
	var node: Control = _sites[id].holder
	if node != null:
		node.hide()
		node.queue_free()
	_sites.erase(id)


func _mount(id: int, site: Dictionary) -> Control:
	var holder := Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	holder.set_meta("eu4_name", "trade:site:%d" % id)
	add_child(holder)
	var base := _ui.instance_template("trade_modifier", holder)
	if base == null:
		holder.queue_free()
		return null
	var items := _ui.view.mount_overlapping_templates(
		"trade_modifier_item", "modifiers", site.icons.size(), base)
	for i in items.size():
		var picture := _ui.view.get_control_in(items[i], "icon") as TextureRect
		if picture == null:
			continue
		var item: Dictionary = site.icons[i]
		# Change the artwork, not the declared geometry or its hit region.
		var declaration: Dictionary = picture.get_meta("ui_declared_layout").duplicate(true)
		declaration.style.sprite = item.sprite
		picture.set_meta("ui_declared_layout", declaration)
		_ui._builder.apply_responsive_rules(picture)
		if picture.texture == null and not picture.has_node("_Eu4TileArt"):
			items[i].hide()
			continue
		picture.mouse_filter = Control.MOUSE_FILTER_PASS
		picture.gui_input.connect(_pick_site.bind(picture, site.position))
		GameSession.ui_tooltip_manager.set_text_tooltip(picture, item.tooltip)
	return holder


func _pick_site(event: InputEvent, picture: Control, point: Vector2) -> void:
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
		picture.accept_event()
		_map.select_at(Vector2i(point), true)


func update_positions() -> void:
	if not _trade_active or _map == null or _map.map_sprite.texture == null:
		hide()
		return
	var span := _map.map_viewport.size.y / _map.camera.zoom.y
	var radius_sq := CameraMotion.province_icon_radius_squared(span)
	visible = radius_sq >= 0.
	if not visible:
		return
	var eye := CameraMotion.ground_camera_position(_map.camera.position)
	var width := _map.map_sprite.texture.get_width()
	var bounds := Rect2(Vector2.ZERO, _map.size)
	for site: Dictionary in _sites.values():
		var id := int(site.data.province)
		var holder: Control = site.holder
		var offset: Vector2 = site.data.position - eye
		offset.x -= roundf(offset.x / width) * width
		if offset.length_squared() > radius_sq or _map.province_visibility(id) != 2:
			if holder != null:
				holder.hide()
			continue
		if holder == null:
			holder = _mount(id, site.data)
			if holder == null:
				_sites.erase(id)
				continue
			site.holder = holder
		var point := _map.project_marker(site.data.position)
		var base := holder.get_child(0) as Control
		# 原版以地表投影点为标记窗口的中心（eu4.exe 0x14132e593）。
		var origin := point - base.size * 0.5
		holder.visible = point.is_finite() \
			and bounds.intersects(Rect2(origin + base.position, base.size))
		if holder.visible:
			holder.position = origin
