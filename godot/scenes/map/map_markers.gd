# SPDX-License-Identifier: GPL-3.0-only
extends Control

const PROGRESS := preload("res://ui/runtime/ui_progress.gd")
const CameraMotion := preload("res://scenes/map/camera_motion.gd")
const TradeRoutes := preload("res://scenes/map/trade_route_overlay.gd")
const TradeSites := preload("res://scenes/map/trade_sites.gd")
const BOUNDS_MARGIN := 80.0
const FLAGS_PER_ROW := 5
const TRADE_BUILD_USEC := 4500

var map: ProvinceMapView
var worksites: Array = []
var _ui := UiRuntime.new()
var _icons := {}
var _parked_icons := {}
var _trade_rows := {}
var _pending_trade: Dictionary[String, Vector2] = {}
var _switch_frame := -1
var _trade_active := false
var _trade_refresh := 0
var _normal_positions_queued := false
var _routes: TradeRoutes
var _sites: TradeSites
var _branches: Array = []
var _flags: UiFlagCache
var _flag_limit := -1
var _frame_bottoms := {}
var _steering := false


func setup(view: ProvinceMapView) -> void:
	map = view
	set_process(false)
	_routes = TradeRoutes.new()
	_routes.map = map
	add_child(_routes)
	_routes.set_trade_active(map.surface_trade)
	_sites = TradeSites.new()
	add_child(_sites)
	_flags = UiFlagCache.new(GameSession.assets)
	map.army_markers.visibility_changed.connect(update_positions)
	_trade_active = map.surface_trade
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui.responsive = true
	_ui.repeated_templates = PackedStringArray(["trade_mapicon", "trade_route_branch",
		"trade_modifier", "trade_modifier_item", "trade_onmap_flags_box"])
	_ui.hide()
	add_child(_ui)
	_ui.open(GameSession.game_directory, "interface/mapicons.gui", GameSession.assets,
		GameSession.ui_font_cache, "fort_mapicon")
	# 地图加载时只准备共用的标牌模板。各节点数据和旗帜进入视野后再分批绑定。
	if _ui.view != null:
		_ui.prepare_repeated_template("fort_mapicon")
		_ui.prepare_repeated_template("trade_mapicon")
		_ui.prepare_repeated_template("trade_route_branch")
	_sites.setup(map, _ui)
	_ui.layout_resolution_changed.connect(_reload_layout)
	if map._renderer != null and map.map_sprite.texture != null:
		set_trade_art(map._renderer.get_trade_map(false))
	_trade_refresh = GameSession.ui_refresh.register(self, [self], _matches_trade, _read_trade)
	GameSession.ui_refresh.set_active(_trade_refresh, _trade_active)
	if not _trade_active:
		refresh()


func _reload_layout(_resolution: Vector2) -> void:
	_pending_trade.clear()
	set_process(false)
	var retired: Array[Node] = []
	for icon: Dictionary in _icons.values() + _parked_icons.values():
		retired.append(icon.holder)
	UiListController.retire_rows(retired)
	_icons.clear()
	_parked_icons.clear()
	_trade_rows.clear()
	_sites.clear()
	if map != null:
		refresh()


func set_trade_active(active: bool) -> void:
	if _trade_active != active:
		_pending_trade.clear()
		set_process(false)
		for icon: Dictionary in _icons.values():
			icon.holder.hide()
		var previous := _icons
		_icons = _parked_icons
		_parked_icons = previous
		_trade_active = active
		_switch_frame = Engine.get_process_frames()
		_routes.set_trade_active(active)
		_trade_rows.clear()
		_sites.set_trade_active(false)
		GameSession.ui_refresh.set_active(_trade_refresh, active)
		if not active:
			refresh()


func set_trade_art(data: Dictionary) -> void:
	_branches = data.get("routes", [])
	_flag_limit = int(data.get("flags", -1))
	var arrow_path := str(data.get("arrow", ""))
	var arrow: Texture2D
	if not arrow_path.is_empty():
		arrow = GameSession.assets.load_texture(GameSession.game_directory.path_join(arrow_path))
	var terrain_path := str(data.get("terrain_route", ""))
	var terrain: Texture2D
	if not terrain_path.is_empty():
		terrain = GameSession.assets.load_texture(GameSession.game_directory.path_join(terrain_path))
	var normal_path := str(data.get("route_normal", ""))
	var normal: Texture2D
	if not normal_path.is_empty():
		normal = GameSession.assets.load_texture(GameSession.game_directory.path_join(normal_path))
	_routes.set_routes(_branches, arrow, terrain, normal, data.get("route_effect", {}))


func refresh() -> void:
	if map == null or _ui.view == null or GameSession.backend == null:
		return
	if _trade_active:
		GameSession.ui_refresh.request(_trade_refresh, false)
		return
	var seen := {}
	var data := GameSession.backend.get_map_icons(false)
	_sync_forts(data.get("forts", []), seen)
	_sync_construction(data.get("construction", []), seen)
	_sync_battles(data.get("battles", []), seen)
	_retire_missing(seen)


func _matches_trade(change: Dictionary) -> bool:
	return change.get("month_ticked", false) or (int(change.get("domains", 0)) & (
		AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TRADE)) != 0


func _read_trade(_change: Dictionary) -> void:
	if _trade_active and _ui.view != null and GameSession.backend != null:
		GameSession.ui_refresh.reads.read_source(self, self, GameSession.backend.read_trade_map_icons, _publish_trade)


func _publish_trade(data: Dictionary) -> void:
	_sites.sync(data.get("sites", []))
	_sites.set_trade_active(true)
	_trade_rows.clear()
	_index_trade(data.get("trade", []))
	_retire_missing(_trade_rows)


func _retire_missing(seen: Dictionary) -> void:
	var retired: Array[Node] = []
	for key: String in _icons.keys():
		if not seen.has(key):
			retired.append(_icons[key].holder)
			_icons.erase(key)
	UiListController.retire_rows(retired)
	update_positions()


func _icon(key: String, template: String, item: Dictionary, seen: Dictionary) -> Dictionary:
	seen[key] = true
	var existing: Dictionary = _icons.get(key, {})
	if not existing.is_empty():
		existing.data = item
		return existing
	if _ui.view == null:
		return {}
	var holder := Control.new()
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if not _trade_active:
		holder.hide()
	holder.set_meta("eu4_name", key)
	add_child(holder)
	var base := _ui.instance_template(template, holder)
	if base == null:
		holder.free()
		return {}
	_ignore_mouse(base)
	var icon := {"holder": holder, "base": base, "data": item}
	_icons[key] = icon
	return icon


func _children(base: Control) -> Dictionary:
	var result := {}
	for child: Control in base.get_children():
		result[str(child.get_meta("eu4_name", ""))] = child
	return result


func _ignore_mouse(node: Node) -> void:
	if node is Control:
		(node as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE
	for child in node.get_children():
		_ignore_mouse(child)


func _sync_forts(rows: Array, seen: Dictionary) -> void:
	for item: Dictionary in rows:
		var key := "fort:%d" % int(item.province)
		var icon := _icon(key, "fort_mapicon", item, seen)
		if icon.is_empty():
			continue
		# 原版冠冕帧表示仅剩首都内建防御；启用的要塞建筑优先显示。
		var frame := 2 if item.mothballed else 1
		if item.capital_fort_only:
			frame = 3
		if icon.get("fort_frame", 0) == frame:
			continue
		icon.fort = true
		icon.fort_frame = frame
		var children := _children(icon.base)
		var fort := children.get("fort_icon") as TextureRect
		if fort != null:
			fort.visible = true
			_ui.view.set_control_frame(fort, frame)
		var previous := children.get("prev_no_zoc_icon") as TextureRect
		if previous != null:
			previous.visible = false


func _sync_construction(rows: Array, seen: Dictionary) -> void:
	var changed := rows.size() != worksites.size()
	for i in rows.size():
		if changed: break
		var old: Dictionary = worksites[i]
		var current: Dictionary = rows[i]
		changed = old.province != current.province or old.model != current.model or old.position != current.position
	worksites = rows
	if changed and map._models != null:
		map._models.set_worksites(rows)
	# 模型按入队逆序排列；进度窗按正序占位，征兵和造船只显示先入队的一条。
	var province := -1
	var slot := 0
	var military_seen := false
	for index in range(rows.size() - 1, -1, -1):
		var item: Dictionary = rows[index]
		if item.province != province:
			province = item.province
			slot = 0
			military_seen = false
		var model_slot := slot
		slot += 1
		if item.work_kind in ["army", "naval"]:
			if military_seen:
				continue
			military_seen = true
		var key := "construction:%d:%s" % [int(item.province), item.work_kind]
		var icon := _icon(key, "construction_progress_mapicon", item, seen)
		if icon.is_empty():
			continue
		icon.model_slot = model_slot
		if not icon.has("worksite_meter"):
			var children := _children(icon.base)
			var active := "%s_progress_bar" % item.work_kind
			for name in ["construction_progress_bar", "army_progress_bar", "naval_progress_bar"]:
				var meter := children.get(name) as TextureRect
				if meter != null:
					meter.visible = name == active
			var frame := children.get("construction_progress_bar_frame") as TextureRect
			if frame != null:
				frame.visible = true
			icon.worksite_meter = children.get(active) as TextureRect
		_present_progress(icon.worksite_meter, item.progress)


func _present_progress(meter: TextureRect, value: Variant) -> void:
	if meter == null:
		return
	if value == null:
		meter.visible = false
		return
	var bar := _progress_bar(meter)
	meter.visible = bar != null
	if bar == null:
		return
	bar.max_value = 100.0
	bar.value = clampf(floorf(float(value)), 0.0, 100.0)


func _progress_bar(meter: TextureRect) -> TextureProgressBar:
	var bar: TextureProgressBar
	if meter.has_meta("ui_progress_bar"):
		bar = meter.get_meta("ui_progress_bar") as TextureProgressBar
	if not is_instance_valid(bar):
		bar = PROGRESS.attach(meter, _ui.font_cache)
		meter.set_meta("ui_progress_bar", bar)
	return bar


## 先记录节点和支路的地图坐标，进入视口后才挂载模板和旗帜。
func _index_trade(rows: Array) -> void:
	var nodes := {}
	for item: Dictionary in rows:
		nodes[item.id] = item
		_trade_rows["trade:" + str(item.id)] = {"position": item.position, "source": item,
			"detail_only": not item.get("has_power", false)}
	for branch: Dictionary in _branches:
		var source: Dictionary = nodes.get(branch.source, {})
		if source.is_empty():
			continue
		var points: PackedVector2Array = branch.points
		if points.size() < 2:
			continue
		var from := points[0]
		var next := points[1]
		var at := map._path_point(from, next, 0.5)
		if map.province_visibility(map._backend.province_at(Vector2i(at))) == 0:
			continue
		var key := "trade:branch:%s:%s" % [branch.source, branch.target]
		_trade_rows[key] = {"position": at, "source": source, "branch": branch, "detail_only": true}


func _mount_trade(key: String, row: Dictionary) -> void:
	var icon: Dictionary = _icons.get(key, {})
	if not icon.is_empty() and (is_same(icon.data, row) or icon.data == row):
		icon.data = row
		return
	var source: Dictionary = row.source
	icon = _icon(key, "trade_route_branch" if row.has("branch") else "trade_mapicon", row, {})
	if icon.is_empty():
		return
	var children := _children(icon.base)
	if row.has("branch"):
		var branch: Dictionary = row.branch
		icon.detail_only = true
		var outgoing: Dictionary = source.get("outgoing", {})
		_ui.view.set_text_in_any(icon.base, ["branch_income"], str(outgoing.get(branch.target, "0")))
		var button := children.get("steer_button") as BaseButton
		if button != null:
			_bind_trade_button(button, branch.source, str(source.get("name", branch.source)))
			var steer_targets: PackedStringArray = source.get("can_steer", PackedStringArray())
			button.set_meta("steer_target", branch.target if branch.target in steer_targets else "")
			if button.has_meta("eu4_sprite_sheet"):
				_ui.view.set_control_frame(button, 1 if source.get("steer_target", "") == branch.target else 2)
		var branch_flags: Dictionary = source.get("branch_flags", {})
		_fill_flags(children.get("director_flags") as BoxContainer,
			branch_flags.get(branch.target, PackedStringArray()))
	else:
		var small := children.get("trade_small_mapicon") as Control
		var big := children.get("trade_big_mapicon") as Control
		if small != null:
			small.visible = row.detail_only
		if big != null:
			big.visible = not row.detail_only
		var active := small if row.detail_only else big
		if active != null:
			_present_trade(active, str(source.id), source)


func _present_trade(active: Control, node_id: String, item: Dictionary) -> void:
	var view := _ui.view
	var children := _children(active)
	var total := str(item.get("total_value", "0"))
	if children.has("influence"):
		total += "¤"
		var collected := str(item.get("collection", "0"))
		if collected.to_float() > 0.0:
			total += " (%s)" % collected
	view.set_text_in_any(active, ["total_value"], total)
	var inland := bool(item.get("inland", false))
	var inland_icon := children.get("inland_icon") as Control
	if inland_icon != null:
		inland_icon.visible = inland
	var port_icon := children.get("trade_port_icon") as Control
	if port_icon != null:
		port_icon.visible = not inland
	var expand := children.get("expand_interface") as BaseButton
	_present_flags(children.get("flag_list") as ScrollContainer, expand,
		item.get("flags", PackedStringArray()))
	if children.get("influence") != null:
		view.set_text_in_any(active, ["influence"], str(item.get("influence", "0/0")))
	var merchant := children.get("merchant") as Control
	if merchant != null:
		merchant.visible = bool(item.get("merchant", false))
	var ships := int(item.get("ships", 0))
	var ship_icon := children.get("trade_ship") as Control
	if ship_icon != null:
		ship_icon.show()
	var ship_count := children.get("trade_ship_count") as RichTextLabel
	if ship_count != null:
		ship_count.show()
		view.set_text_in_any(active, ["trade_ship_count"], str(ships))
	var potential := children.get("trade_panel_potential_bar") as TextureRect
	if potential != null:
		# EU4 leaves this artwork in its initial state; collected income is a separate value.
		_progress_bar(potential)
	if expand != null:
		_bind_trade_button(expand, node_id, str(item.get("name", node_id)))


func _present_flags(slot: ScrollContainer, frame: BaseButton, tags: PackedStringArray) -> void:
	if slot == null:
		return
	if _flag_limit >= 0 and tags.size() > _flag_limit:
		tags = tags.slice(0, _flag_limit)
	if slot.get_meta("trade_flags", PackedStringArray()) == tags:
		return
	var items := slot.get_node_or_null("Items") as Control
	if items == null:
		return
	var rows: Array[Node] = slot.get_meta("trade_flag_rows", [] as Array[Node])
	UiListController.retire_rows(rows)
	rows.clear()
	slot.set_meta("trade_flags", tags)
	var gap := _flag_row_clearance(slot, frame)
	if gap > 0.0:
		var inset := Control.new()
		inset.custom_minimum_size.y = gap
		inset.mouse_filter = Control.MOUSE_FILTER_IGNORE
		items.add_child(inset)
		rows.append(inset)
	for start in range(0, tags.size(), FLAGS_PER_ROW):
		# The CENTER template is placed at the row's origin, not the center of the list viewport.
		var row := Control.new()
		row.mouse_filter = Control.MOUSE_FILTER_IGNORE
		items.add_child(row)
		var origin := Control.new()
		origin.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.add_child(origin)
		var list := _ui.instance_template("trade_onmap_flags_box", origin)
		if list == null or not _ui.place_template(list, origin):
			UiListController.retire_rows([row])
			break
		_ignore_mouse(list)
		row.custom_minimum_size.y = list.size.y
		rows.append(row)
		_fill_flags(_children(list).get("director_flags") as BoxContainer,
			tags.slice(start, mini(start + FLAGS_PER_ROW, tags.size())))
	slot.set_meta("trade_flag_rows", rows)


func _flag_row_clearance(slot: ScrollContainer, frame: BaseButton) -> float:
	if frame == null or not frame.has_meta("eu4_sprite_sheet"):
		return 0.0
	var texture := frame.get_meta("eu4_sprite_sheet") as Texture2D
	if texture == null:
		return 0.0
	var id := texture.get_instance_id()
	if not _frame_bottoms.has(id):
		var image := texture.get_image()
		if image == null or (image.is_compressed() and image.decompress() != OK):
			return 0.0
		_frame_bottoms[id] = float(image.get_used_rect().end.y) / float(image.get_height())
	return maxf(0.0, frame.position.y + frame.size.y * float(_frame_bottoms[id]) - slot.position.y)


func _fill_flags(box: BoxContainer, tags: PackedStringArray) -> void:
	if box == null or box.get_meta("trade_flags", PackedStringArray()) == tags:
		return
	box.set_meta("trade_flags", tags)
	var flags: Array[Node] = box.get_meta("trade_flag_widgets", [] as Array[Node])
	UiListController.retire_rows(flags)
	flags.clear()
	for tag in tags:
		var art := _flags.get_flag(GameSession.game_directory, tag, "GFX_flag_trade")
		if art == null:
			continue
		var flag := TextureRect.new()
		flag.texture = art
		flag.stretch_mode = TextureRect.STRETCH_KEEP
		flag.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
		flag.mouse_filter = Control.MOUSE_FILTER_IGNORE
		box.add_child(flag)
		flags.append(flag)
	box.set_meta("trade_flag_widgets", flags)
	UiListController.fit_template_overlap(box, null)


func _bind_trade_button(button: BaseButton, node_id: String, label: String) -> void:
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_filter = Control.MOUSE_FILTER_STOP
	if not button.has_meta("trade_node"):
		button.pressed.connect(_open_trade.bind(button))
	button.set_meta("trade_node", node_id)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, label)


func _open_trade(button: BaseButton) -> void:
	if map == null:
		return
	var node := str(button.get_meta("trade_node", ""))
	var target := str(button.get_meta("steer_target", ""))
	if target.is_empty():
		map.trade_requested.emit(node)
	elif not _steering:
		_steering = true
		var reply := await GameSession.dispatch_command("set_merchant",
			{"node": node, "mode": "steer", "target": target})
		_steering = false
		if reply.ok:
			refresh()
		else:
			map.trade_requested.emit(node)


func _sync_battles(rows: Array, seen: Dictionary) -> void:
	for item: Dictionary in rows:
		var kind := str(item.get("kind", "land"))
		var key := "battle:%s:%d" % [kind, int(item.province)]
		var icon := _icon(key, "battle_mapicon", item, seen)
		if icon.is_empty():
			continue
		var children := _children(icon.base)
		var picture := children.get("icon") as TextureRect
		if picture != null:
			_ui.view.set_control_frame(picture, 2 if kind == "naval" else 1)
		var modifier := children.get("attacker_combat_mod") as TextureRect
		if modifier != null:
			modifier.visible = false


func set_fog_phase(phase: float) -> void:
	_routes.set_fog_phase(phase)


## 只创建当前镜头缺少的节点。切换图层、移图或刷新时直接用最新的投影替换队列。
func _process(_delta: float) -> void:
	# 切换当帧先绘制底图，避免把首个新标牌的纹理上传叠到调色板更新上。
	if Engine.get_process_frames() == _switch_frame:
		return
	var deadline := Time.get_ticks_usec() + TRADE_BUILD_USEC
	for key: String in _pending_trade.keys():
		var point := _pending_trade[key]
		_pending_trade.erase(key)
		_mount_trade(key, _trade_rows[key])
		if _icons.has(key):
			_icons[key].holder.position = point
			_icons[key].holder.show()
		if Time.get_ticks_usec() >= deadline:
			break
	set_process(not _pending_trade.is_empty())


func update_positions() -> void:
	if map == null or map.map_sprite.texture == null:
		return
	_routes.update_paths()
	if _trade_active:
		_update_trade_positions()
	elif not _normal_positions_queued and not _icons.is_empty():
		# 只合并不参与鼠标交互的标记；贸易控件的命中位置随镜头同步更新。
		_normal_positions_queued = true
		_update_normal_positions.call_deferred()


func _update_trade_positions() -> void:
	_sites.update_positions()
	var bound := Rect2(Vector2.ZERO, map.size).grow(BOUNDS_MARGIN)
	var eye := CameraMotion.ground_camera_position(map.camera.position)
	var span := map.map_viewport.size.y / map.camera.zoom.y
	var radius_sq := CameraMotion.province_icon_radius_squared(span)
	var width := map.map_sprite.texture.get_width()
	# 按远景参考图校准：有本国贸易力量的大框比支路和小框多保留一档。
	var power_radius_sq := CameraMotion.province_icon_radius_squared(span, 1.5)
	_pending_trade.clear()
	for key: String in _trade_rows:
		var row: Dictionary = _trade_rows[key]
		var offset: Vector2 = row.position - eye
		offset.x -= roundf(offset.x / width) * width
		var limit := radius_sq if row.detail_only else power_radius_sq
		var local := map.project_marker(row.position) if offset.length_squared() <= limit else Vector2.INF
		var icon: Dictionary = _icons.get(key, {})
		if not bound.has_point(local):
			if not icon.is_empty():
				icon.holder.hide()
			continue
		if icon.is_empty():
			_pending_trade[key] = local
			continue
		if not is_same(icon.data, row):
			_mount_trade(key, row)
		icon.holder.position = local
		icon.holder.show()
	set_process(not _pending_trade.is_empty())


func _update_normal_positions() -> void:
	_normal_positions_queued = false
	if _trade_active or _icons.is_empty() or map.map_sprite.texture == null:
		return
	var bound := Rect2(Vector2.ZERO, map.size).grow(BOUNDS_MARGIN)
	var eye := CameraMotion.ground_camera_position(map.camera.position)
	var span := map.map_viewport.size.y / map.camera.zoom.y
	var radius_sq := CameraMotion.province_icon_radius_squared(span)
	var width := map.map_sprite.texture.get_width()
	var player_battles := {}
	var check_fleets := map.fleet_markers != null
	var counters_shown := map.army_markers != null and map.army_markers.visible
	var height := CameraMotion.height_for_span(span)
	var hide_forts := radius_sq < 0.0 or height <= 1.5 * map._camera_height_limits(map._unzoomed_span()).x
	var near_worksites := height <= float(map.graphics_defines.get("detailed_cutoff", 0.0))
	for icon: Dictionary in _icons.values():
		var holder: Control = icon.holder
		var fort := icon.has("fort")
		if fort and hide_forts:
			holder.hide()
			continue
		var item: Dictionary = icon.data
		var point: Vector2 = item.position
		if icon.has("worksite_meter"):
			if not near_worksites or map._models == null:
				holder.hide()
				continue
			point = map._models.worksite_position(item.province, icon.model_slot)
			if not point.is_finite():
				holder.hide()
				continue
		if fort or bool(icon.get("detail_only", false)):
			var offset := point - eye
			offset.x -= roundf(offset.x / width) * width
			if offset.length_squared() > radius_sq:
				holder.hide()
				continue
		var battle_kind := str(item.get("kind", ""))
		if battle_kind == "land" and counters_shown:
			holder.hide()
			continue
		var local := map.project_marker(point)
		var show := local.is_finite() and bound.has_point(local)
		if show and battle_kind == "naval":
			if check_fleets:
				check_fleets = false
				for fleet: Dictionary in map.fleet_markers.fleets.values():
					if fleet.get("engaged", false):
						player_battles[int(fleet.province)] = true
			show = not player_battles.has(int(item.province))
		holder.visible = show
		if show:
			holder.position = local
