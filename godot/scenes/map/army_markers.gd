# SPDX-License-Identifier: GPL-3.0-only
class_name ArmyMarkers
extends Control

signal army_selected(army_id: int)
signal province_targeted(province_id: int, append: bool)

const Figures := preload("res://scenes/map/army_figures.gd")
const Counter := preload("res://scenes/map/army_counter.gd")
const Orders := preload("res://scenes/map/army_orders.gd")
const Ribbon := preload("res://scenes/map/march_ribbon.gd")
const ARROW_MOVEMENT_SPEED := 2.
const MARCH_LEAN := 5.
const LAND_UNIT_MOVEMENT_SPEED := 12.
const BATCH := 5
const BUILD_USEC := 1600
const CARD_GAP := 3.

@onready var view: ProvinceMapView = get_parent()
var _armies: Dictionary[int, Dictionary] = {}
var _stacks: Dictionary[int, Array] = {}
var _stack_for: Dictionary[int, int] = {}
var _stack_key: Dictionary[int, Array] = {}
var _battle_sides: Dictionary[int, Array] = {}
var _figure_groups: Array[Dictionary] = []
var _figure_for: Dictionary[int, Dictionary] = {}
var _battle_voice: AudioStreamPlayer
var _battle_in_view := false
var _buttons: Dictionary[int, Counter] = {}
var _leans: Dictionary[int, float] = {}
var _slots: Dictionary[int, float] = {}
var _pending: Dictionary[int, bool] = {}
var _placements: Dictionary[int, Rect2] = {}
var _selected := 0
var _selected_ids := PackedInt64Array()
var _selected_stacks: Dictionary[int, Array] = {}
var _last_clicked_army := 0
var _last_clicked_stack := []
var _counter_release_x := 0.0
var _selected_data: Dictionary
var _art: Dictionary
var _card_resolution := Vector2.ZERO
var _card_margin := Vector2.ZERO
var _figures: Figures
var _orders: Node3D
var _near := false
var _dirty := true
var _needs_refresh := true
var _revision := 0
var _bounds := Rect2()
var _stamp := Vector4.INF
var _extent := Vector2.ZERO
var _last_day := -1.0
var _route_key := []
var _ribbon: Ribbon
var _move_requests := {}
var _reveal_pending := false
var _arrow_movement_speed := ARROW_MOVEMENT_SPEED
var _reveal_rate := 0.
var _front := 0.
var _passed := 0.
var _divider := 0.
var _tail := 0.
var _leg := 0
var _clock_dirty := false
var _ring_art: Texture2D

func _ready() -> void:
	GameSession.clock_changed.connect(_sync_battle_pause)
	AppSettings.gui_scale_changed.connect(_resize_counters)
	# 只有已选路线需要按新日期重读整日进度；兵牌只跟随军队和视野变化。
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		if change.date_changed and _ribbon != null: _clock_dirty = true)
	GameSession.army_move_finished.connect(_on_move_finished)



func show_armies(armies: Array[Dictionary]) -> void:
	var old := _armies
	_armies = {}
	_stacks = {}
	_stack_for = {}
	_stack_key = {}
	_battle_sides = {}
	var groups := {}
	for row in armies:
		if view.province_visibility(int(row.province)) == 2:
			_armies[int(row.id)] = row
	var ids := _armies.keys()
	ids.sort()
	for id: int in ids:
		var row := _armies[id]
		if not row.get("counter_hidden",false):
			var key := [row.province,row.country]
			if row.has("battle_id"): key = [row.province,"battle",row.battle_id]
			elif row.has("siege_chance"): key = [row.province,"siege"]
			if not groups.has(key): groups[key] = []
			groups[key].append(id)
	for id: int in _leans.keys():
		if not _armies.has(id) or not _armies[id].has("destination_position"): _leans.erase(id)
	for id: int in ids:
		if old.has(id) and not old[id].has("destination_position") and _armies[id].has("destination_position"):
			_leans[id] = 0.
	for key: Array in groups:
		var members: Array = groups[key]
		var top: int = members[0]
		if key[1]=="siege": top = _representative(members,_armies[top].siege_lead)
		if key[1]=="battle":
			var sides := [[],[]]
			for member: int in members: sides[_armies[member].counter_battle_side].append(member)
			_battle_sides[top] = sides
		_stacks[top] = members
		_stack_key[top] = key
		for member: int in members: _stack_for[member] = top
	_layout_slots()
	_figure_groups = Figures.groups(_armies)
	_figure_for.clear()
	for group in _figure_groups:
		for member: int in group.members: _figure_for[member] = group
	for id: int in _placements.keys():
		if not _stacks.has(id): _cull(id)
	_mark_selected_stacks()
	_revision += 1
	_dirty = true


func apply_changes(changed: Array, removed_ids: PackedInt64Array) -> void:
	var rows := _armies.duplicate()
	var selected := _selected_ids.duplicate()
	for id in removed_ids:
		rows.erase(id)
		var index := selected.find(id)
		if index!=-1: selected.remove_at(index)
	for army: Dictionary in changed: rows[int(army.id)]=army
	set_selected_armies(selected)
	show_armies(rows.values())


func _cull(id: int) -> void:
	_placements.erase(id)
	_pending.erase(id)
	if _buttons.has(id): _buttons[id].hide()


func visible_ids() -> PackedInt64Array:
	var ids := PackedInt64Array()
	if not _near or not is_visible_in_tree(): return ids
	for id: int in _placements:
		if _buttons.has(id) and _buttons[id].visible: ids.append_array(PackedInt64Array(_stacks[id]))
	return ids


## 按地图本地坐标框选兵牌或兵模，返回各命中组内可指挥的陆军编号。
func army_ids_in_rect(rect: Rect2) -> PackedInt64Array:
	var ids := PackedInt64Array()
	if not _near or not is_visible_in_tree(): return ids
	for top: int in _placements:
		var bounds := _placements[top]
		if _battle_sides.has(top):
			var split := Counter.battle_divider(_art) * AppSettings.gui_scale
			for side in 2:
				var side_bounds := Rect2(bounds.position + Vector2(split if side else 0., 0.),
					Vector2(bounds.size.x - split if side else split, bounds.size.y))
				if rect.intersects(side_bounds):
					for id: int in _battle_sides[top][side]:
						if _can_command(id): ids.append(id)
		elif rect.intersects(bounds):
			for id: int in _stacks[top]:
				if _can_command(id): ids.append(id)
	if _figures != null:
		for id in _figures.army_ids_in_rect(rect):
			if _armies.has(id) and _can_command(id) and id not in ids: ids.append(id)
	return ids


func select_army(id: int) -> void:
	set_selected_armies(PackedInt64Array([id]) if id!=0 else PackedInt64Array())


func set_selected_armies(ids: PackedInt64Array) -> void:
	if _selected_ids==ids: return
	_selected_ids = ids
	_last_clicked_army = 0
	_mark_selected_stacks()
	var id := 0 if ids.is_empty() else ids[0]
	if _selected == id: return
	_selected = id
	_selected_data = {}
	_move_requests.clear()
	_reveal_pending = false
	_route_key.clear()
	_ribbon = null
	_dirty = true
	if _orders != null: _orders.hide()
	queue_redraw()


func _mark_selected_stacks() -> void:
	var selected: Dictionary[int, Array] = {}
	for id in _selected_ids:
		if not _stack_for.has(id): continue
		var top := _stack_for[id]
		if not selected.has(top): selected[top] = []
		selected[top].append(id)
	for top: int in selected:
		if _buttons.has(top): _buttons[top].set_stack_selection(selected[top])
	for top: int in _selected_stacks:
		if not selected.has(top) and _buttons.has(top): _buttons[top].set_stack_selection([])
	_selected_stacks = selected


func _can_command(id: int) -> bool:
	return _armies[id].get("can_command",_armies[id].get("stance")=="own")


func _representative(ids: Array, preferred: String = "") -> int:
	for id: int in ids:
		if _can_command(id): return id
	for id: int in ids:
		if _armies[id].country==preferred: return id
	return ids[0]


func _press_stack(top: int) -> void:
	var ids: Array = _stacks[top]
	var stack := _stack_key[top]
	var representative := top
	if _battle_sides.has(top):
		var side := int(_counter_release_x >= Counter.battle_divider(_art))
		ids = _battle_sides[top][side]
		if ids.is_empty(): return
		stack = stack + [side]
		representative = _representative(ids)
	var country: String = _armies[representative].country
	ids = ids.filter(func(id: int) -> bool: return _armies[id].country==country)
	var previous := ids.find(_last_clicked_army) if stack==_last_clicked_stack else -1
	var next: int = ids[(previous+1)%ids.size()]
	army_selected.emit(next)
	_last_clicked_army = next
	_last_clicked_stack = stack


func expect_move(destination: int, token: RefCounted) -> void:
	_move_requests[token] = destination


func _on_move_finished(token: RefCounted, moved_armies: PackedInt64Array) -> void:
	if token==null or not _move_requests.erase(token): return
	if _selected in moved_armies: _reveal_pending = true
	refresh()


func new_map() -> void:
	if is_instance_valid(_figures): _figures.queue_free()
	_figures = null
	_leans.clear()
	show_armies([])
	_last_clicked_army = 0
	_arrow_movement_speed = view.graphics_defines.get("arrow_speed", ARROW_MOVEMENT_SPEED)
	if view._draw_armies:
		_load_counter_art(get_viewport_rect().size)
		_prepare_battle_voice()
		if not view.map_viewport.disable_3d: _prepare_orders()
		else: _ring_art = GameSession.assets.load_texture(GameSession.game_directory.path_join("gfx/models/Mapitems/Selection_diffuse.dds"))
	refresh()


func refresh() -> void:
	_needs_refresh = true
	_dirty = true


func _resize_counters() -> void:
	_dirty = true
	if not _near: return
	# 设置菜单暂停地图处理；当前可见兵牌仍要在应用设置时立刻重排。
	for top: int in _stacks: _place(top)
	if not _pending.is_empty(): _build_visible()


func _load_counter_art(resolution: Vector2) -> void:
	_card_resolution = resolution
	_art = Counter.load_art(resolution)
	for button: Counter in _buttons.values():
		button.art = _art
		button.tag = ""
	_revision += 1
	_layout_slots()
	_dirty = true


static func leg_fraction(movement: Dictionary, day: float) -> float:
	return clampf(float(movement.leg_progress)*.01 + day/maxf(1.,movement.leg_days),0.,1.)


func _process(delta: float) -> void:
	if view._backend == null:
		_hide_figures()
		return
	var zoom := view.zoom_level
	var limit := 3.2 if _near else 3.8
	if not view._draw_armies or not view.is_visible_in_tree() or zoom < limit:
		_set_battle_in_view(false)
		if _near:
			_leans.clear()
			show_armies([])
			_needs_refresh = true
		_near = false
		hide()
		if _orders != null: _orders.hide()
		_hide_figures()
		return
	if not _near:
		_near = true
		show()
		_dirty = true
	if _art.get("responsive", false) and get_viewport_rect().size != _card_resolution:
		_load_counter_art(get_viewport_rect().size)
	# 按帧推进已有路线；本帧才收到的新路线从零开始显示。
	var animated := _ribbon!=null and _front<_ribbon.distances[-1]
	if animated: _front = minf(_ribbon.distances[-1],_front+delta*_reveal_rate)
	var stamp := Vector4(view.camera.position.x, view.camera.position.y, zoom, view._pitch)
	var full := _dirty or _clock_dirty or stamp != _stamp or size != _extent
	if full:
		var half := (Vector2(view.map_viewport.size)*.5 + _card_margin*AppSettings.gui_scale)/view.camera.zoom
		half.y = half.y / cos(view._pitch) + 55.*tan(view._pitch)
		var wanted := Rect2(view.camera.position-half,half*2.)
		if _needs_refresh or not _bounds.encloses(wanted):
			_bounds = wanted.grow(96.)
			show_armies(view._backend.army_counter_locations(_bounds))
		if _clock_dirty or _needs_refresh or (_selected != 0 and _selected_data.is_empty()):
			_sync_route(view._backend.get_army_order(_selected) if _selected != 0 else {})
		_clock_dirty = false
		_needs_refresh = false
	var day := view._backend.movement_day_fraction() if _ribbon!=null else 0.
	var moved := {}
	var leaning := not _leans.is_empty()
	for id: int in _leans.keys():
		_leans[id] += LAND_UNIT_MOVEMENT_SPEED*delta
		if _leans[id]>=MARCH_LEAN: _leans.erase(id)
		if not full and _stack_for.has(id): moved[_stack_for[id]] = true
	if full:
		_stamp = stamp
		_extent = size
		_dirty = false
		for top: int in _stacks: _place(top)
		_set_battle_in_view(_battle_sides.keys().any(func(id: int) -> bool: return _placements.has(id)))
	else:
		for top: int in moved: _place(top)
	if full or day!=_last_day or animated or leaning:
		_last_day = day
		_update_orders(day)
	if not _pending.is_empty(): _build_visible()
	_update_figures(full or leaning,delta)


func _hide_figures() -> void:
	if _figures != null and _figures.visible:
		_figures.clear()
		_figures.hide()


## 建立兵牌层时解码环境音，播放仍由战斗进入视野和时钟状态控制。
func _prepare_battle_voice() -> void:
	if _battle_voice == null:
		_battle_voice = GameSession.ui_feedback.create_battle_ambience()
		if _battle_voice != null: add_child(_battle_voice)


func _set_battle_in_view(audible: bool) -> void:
	if audible == _battle_in_view:
		return
	_battle_in_view = audible
	if not audible:
		if _battle_voice != null: _battle_voice.stop()
		return
	if _battle_voice == null:
		_prepare_battle_voice()
		if _battle_voice == null: return
	_battle_voice.play()
	_sync_battle_pause()


func _sync_battle_pause() -> void:
	if _battle_in_view and _battle_voice != null:
		_battle_voice.stream_paused = GameSession.get_clock_state().get("paused", true)


func _update_figures(full: bool, delta: float) -> void:
	if view.zoom_level < Figures.NEAR_ZOOM or view.map_viewport.disable_3d or not GameSession.is_started():
		_hide_figures()
		return
	if _figures == null:
		if not view._backend.has_method("army_model_spec") or not view._backend.has_method("read_soldier_asset"): return
		_figures = Figures.new()
		# 模型与山坡、城镇和旗帜共用深度；本控件的兵牌仍在子视口上方。
		view.map_viewport.add_child(_figures)
		_figures.bind(view)
	_figures.show()
	_figures.sync(_armies,_figure_groups,_revision,full,_anchor_army,_figure_pose,delta)


func _sync_route(order: Dictionary) -> void:
	var m: Variant = order.get("movement")
	var key := [] if m==null else [_selected,m.get("started_on",""),m.route]
	var previous_movement: Variant = _selected_data.get("movement")
	var reveal: bool = _reveal_pending and m!=null and (previous_movement==null or previous_movement.destination!=m.destination)
	_reveal_pending = false
	_selected_data = order
	if m==null:
		_route_key.clear()
		_ribbon = null
		return
	if key==_route_key and m.leg_index==_leg: return
	_leg = m.leg_index
	var width := float(view.map_sprite.texture.get_width())
	if key!=_route_key:
		var old_path := _ribbon
		var old_front := _front
		var old_route: Array = _route_key[2] if old_path!=null else []
		var old_passed := _passed
		var shared := 0
		while shared<mini(old_route.size(),m.route.size()) and old_route[shared]==m.route[shared]: shared+=1
		_route_key = key
		_ribbon = Ribbon.new()
		_ribbon.build(m.route,width)
		var start := _ribbon.distances[_ribbon.ends[_leg]]
		_front = _ribbon.distances[-1]
		_passed = start
		if old_path!=null and shared>_leg:
			_passed = maxf(start,_ribbon.distance_from(old_path,old_passed,shared))
		if reveal:
			_front = start
			_reveal_rate = (_ribbon.distances[-1]-start)*_arrow_movement_speed
		elif old_path!=null and old_front<old_path.distances[-1] and shared>0:
			_front = maxf(start,_ribbon.distance_from(old_path,old_front,shared))
			_reveal_rate = (_ribbon.distances[-1]-start)*_arrow_movement_speed
	_divider = _ribbon.next_province_mark(view._backend,m.to,width,_leg)


func _build_visible() -> void:
	var until := Time.get_ticks_usec()+BUILD_USEC
	var batch := _pending.keys()
	var top_selected: int = _stack_for.get(_selected,0)
	if _pending.has(top_selected):
		batch.erase(top_selected)
		batch.push_front(top_selected)
	var count := 0
	for id: int in batch:
		_pending.erase(id)
		var details: Array[Dictionary] = []
		var sides := [[],[]]
		for member: int in _stacks[id]:
			var row := _armies[member] if _armies[member].has("strength") else view._backend.get_army_counter(member)
			if row.is_empty(): continue
			if _battle_sides.has(id): sides[_armies[member].counter_battle_side].append(row)
			elif member==id: details.push_front(row)
			else: details.append(row)
		if _battle_sides.has(id):
			for side in 2:
				var members: Array = _battle_sides[id][side]
				if sides[side].is_empty(): continue
				var lead := _representative(members)
				for index in sides[side].size():
					if sides[side][index].id!=lead: continue
					var first: Dictionary = sides[side].pop_at(index)
					sides[side].push_front(first)
					break
			details.assign(sides[0]+sides[1])
		if details.is_empty():
			_cull(id)
			continue
		var b: Counter = _buttons.get(id)
		if b == null:
			b = Counter.new()
			b.setup(_art)
			b.pressed.connect(func(): _press_stack(id))
			b.gui_input.connect(_counter_input.bind(b, id))
			add_child(b)
			_buttons[id] = b
		b.sync(details,_selected_stacks.get(id,[]),sides if _battle_sides.has(id) else [],_armies[id])
		b.set_meta("revision",_revision)
		_position_button(b,_placements[id].position)
		count += 1
		if count >= BATCH or Time.get_ticks_usec() >= until: break


func _counter_input(event: InputEvent, counter: Counter, id: int) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
		province_targeted.emit(int(_armies[id].province), event.shift_pressed)
		counter.accept_event()
	elif event is InputEventMouseMotion or (event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT):
		if event is InputEventMouseButton and not event.pressed:
			# 地图确认点选时同步发出 pressed；战斗左右侧采用同一次释放事件。
			_counter_release_x = event.position.x
		var in_map := view.get_global_transform_with_canvas().affine_inverse()*counter.get_global_transform_with_canvas()
		if view.handle_selection_input(event.xformed_by(in_map),null if view._diplomacy_map_active else counter):
			counter.accept_event()


func _position_button(b: BaseButton, point: Vector2) -> void:
	b.position = point
	b.scale = Vector2.ONE*AppSettings.gui_scale
	b.show()


func _march_lean(id: int, leg_length: float) -> float:
	return minf(_leans.get(id,MARCH_LEAN),leg_length*.5)


func _display_pose(id: int, army: Dictionary, slot: float) -> Vector3:
	var width := float(view.map_sprite.texture.get_width())
	var anchor: Vector2 = army.position
	if army.has("destination_position"):
		var heading: Vector2 = army.destination_position-anchor
		heading.x = wrapf(heading.x,-width*.5,width*.5)
		if id==_selected and _ribbon!=null and _selected_data.get("position")==army.position:
			var start := _ribbon.distances[_ribbon.ends[_leg]]
			var leg_length := _ribbon.distances[_ribbon.ends[_leg+1]]-start
			anchor = _ribbon.point_at(start+_march_lean(id,leg_length))
		else:
			anchor += heading.normalized()*_march_lean(id,heading.length())
		anchor.x = fposmod(anchor.x,width)
	return Vector3(anchor.x,anchor.y,slot)


func _card_bounds(id: int) -> Rect2:
	if _battle_sides.has(id): return Counter.card_bounds(_art, 0, false, true)
	if _armies[id].has("siege_chance"):
		var lead: String = _armies[id].country
		var count := _stacks[id].filter(func(member: int) -> bool: return _armies[member].country==lead).size()
		return Counter.card_bounds(_art, count, true, false)
	return Counter.card_bounds(_art, _stacks[id].size(), false, false)


func _layout_slots() -> void:
	# 同省不同牌的错位由地图安排，以实际牌高保留间距。
	_slots.clear()
	_card_margin = Vector2.ZERO
	for shape: Rect2 in [Counter.card_bounds(_art, 99, false, false), Counter.card_bounds(_art, 99, true, false),
			Counter.card_bounds(_art, 0, false, true)]:
		_card_margin = _card_margin.max(shape.position.abs()).max(shape.end.abs())
	var province_bottom := {}
	for id: int in _stacks:
		var province: int = _armies[id].province
		var bounds := _card_bounds(id)
		var slot: float = province_bottom[province] - bounds.position.y if province_bottom.has(province) else 0.
		_slots[id] = slot
		province_bottom[province] = bounds.end.y + slot + CARD_GAP
		_card_margin.y = maxf(_card_margin.y, bounds.end.y + slot)


func _anchor_army(members: Array, fallback: int) -> int:
	# 选中的行军部队优先，兵牌、兵模与选中环共用驻省位置。
	if _selected in members and _armies[_selected].has("destination_position"):
		return _selected
	return fallback


## 兵模、普通兵牌和选中环共用一个驻地编队位置；屏幕上的兵牌错位仍由 slot 控制。
func _figure_pose(id: int, army: Dictionary, slot: float) -> Vector3:
	var pose := _display_pose(id,army,slot)
	if _figure_for.has(id):
		var offset: Vector2 = _figure_for[id].offset
		pose.x = fposmod(pose.x+offset.x,float(view.map_sprite.texture.get_width()))
		pose.y += offset.y
	return pose


func _group_pose(id: int, army: Dictionary, slot: float) -> Vector3:
	if _figure_for.has(id):
		var members: Array = _figure_for[id].members
		id = _anchor_army(members,members[0])
		army = _armies[id]
	return _figure_pose(id,army,slot)


func _place(id: int) -> void:
	if not _art.get("battle_visible" if _battle_sides.has(id) else "unit_visible", true):
		_cull(id)
		return
	var anchor_id := _anchor_army(_stacks[id],id)
	var pose := _display_pose(anchor_id,_armies[anchor_id],_slots[id]) if _battle_sides.has(id) else _group_pose(anchor_id,_armies[anchor_id],_slots[id])
	var point := view.project_marker(Vector2(pose.x,pose.y))
	# 先投影世界挂点，再缩放兵牌和同省错位的屏幕尺寸。
	var factor := AppSettings.gui_scale
	var card := _card_bounds(id)
	var bounds := Rect2(point + (card.position + Vector2(0., pose.z)) * factor, card.size * factor)
	if not point.is_finite() or not Rect2(Vector2.ZERO,size).intersects(bounds):
		_cull(id)
		return
	_placements[id] = bounds
	var b: Counter = _buttons.get(id)
	if b != null: _position_button(b,bounds.position)
	if b == null or b.get_meta("revision",-1)!=_revision: _pending[id] = true


func _update_orders(day: float) -> void:
	if _ribbon!=null:
		var start := _ribbon.distances[_ribbon.ends[_leg]]
		var end := _ribbon.distances[_ribbon.ends[_leg+1]]
		_tail = start+_march_lean(_selected,end-start)
		_passed = maxf(_passed,lerpf(start,end,leg_fraction(_selected_data.movement,day)))
	if _selected_data.is_empty() or view.map_viewport.disable_3d:
		if _orders != null: _orders.hide()
		queue_redraw()
		return
	_prepare_orders()
	var pose := _group_pose(_selected,_selected_data,0)
	_orders.show_order(Vector2(pose.x,pose.y),_ribbon,_selected_data.retreating,
		_selected_data.get("shattered_retreat",false),_selected_data.get("attack_legs",PackedByteArray()),_tail,_front,_passed,_divider)
	_orders.show()


func _prepare_orders() -> void:
	if _orders != null: return
	_orders = Orders.new()
	_orders.hide()
	view.map_viewport.add_child(_orders)
	_orders.bind(view)


func _draw() -> void:
	if not _near or _selected_data.is_empty() or not view.map_viewport.disable_3d: return
	# 仅带二维底图的场景也沿同一折返路线展开。
	var pose := _group_pose(_selected,_selected_data,0)
	var center := view.project_marker(Vector2(pose.x,pose.y))
	if _ring_art!=null and center.is_finite():
		var ring_size := view.camera.zoom*8.8985
		draw_set_transform(center,0.,Vector2.ONE)
		draw_texture_rect(_ring_art,Rect2(-ring_size*.5,ring_size),false)
		draw_set_transform(Vector2.ZERO,0.,Vector2.ONE)
	if _ribbon==null or _front<=_tail: return
	var gray := _passed>=_divider
	var attack_legs: PackedByteArray = _selected_data.get("attack_legs",PackedByteArray())
	var attack := not attack_legs.is_empty() and attack_legs[-1]!=0
	var prev := view.project_marker(_ribbon.point_at(_tail))
	for i in range(1,_ribbon.points.size()):
		var begin := _ribbon.distances[i-1]
		if begin>=_front: break
		var end := _ribbon.distances[i]
		if end<=_tail: continue
		var color := Color("#888888") if (end<=_passed if attack else gray) else Color("#a47a38")
		if _selected_data.retreating: color = Color("#3d7daa")
		elif attack and end>_passed: color = Color("#be3c2d")
		var p := view.project_marker(_ribbon.point_at(minf(end,_front)))
		if prev.distance_to(p)<size.x*.5:
			var fade := smoothstep(_tail,_tail+minf(2.,(_front-_tail)*.3),maxf(begin,_tail)+(minf(end,_front)-maxf(begin,_tail))*.5)
			draw_line(prev,p,Color(color,fade),3.,true)
			if _front<=end:
				var head := minf(_front-_tail,2.5)
				var base := view.project_marker(_ribbon.point_at(_front-head))
				var side := base.direction_to(p).orthogonal()*minf(base.distance_to(p)*.5,4.)
				if side.length_squared()>.01:
					draw_colored_polygon(PackedVector2Array([p,base+side,base-side]),color)
		prev=p
