# SPDX-License-Identifier: GPL-3.0-only
extends BaseButton

const UNIT_LAYERS := [
	"unit_panel_bg", "unit_panel_relation", "unit_strength", "holder_shield",
	"unit_panel_moral_bar", "unit_panel_moral_bar_yellow",
]
const SIEGE_LAYERS := ["seige_panel_extension", "seige_icon", "siege_progress", "siege_progress_bar"]
const BATTLE_LAYERS := [
	"unit_attacker_panel_relation", "unit_defender_panel_relation", "attackar_panel_moral_bar",
	"defender_panel_moral_bar", "unit_panel_bg", "swords", "attacker_unit_strength",
	"defender_unit_strength", "attackar_shield", "defender_shield",
]
const FALLBACK_UNIT := Rect2(-40, 3, 83, 32)
const FALLBACK_SIEGE := Rect2(-40, 3, 146, 32)
const FALLBACK_BATTLE := Rect2(-72, 3, 144, 45)
const STACK_ICON_PREFIX := "unitgroup_icon_"
const STACK_OVERFLOW_ICON := "unitgroup_icon_6"

var art: Dictionary
var shield: Texture2D
var caption := ""
var relation := 2
var morale := 1.
var morale_yellow := false
var tag := ""
var stack_count := 1
var _stack_frames := PackedByteArray()
var _members: Array[Dictionary] = []
var _selection: Array = []
var _battle: Array[Dictionary] = []
var _siege: Dictionary = {}
var _draw_pieces: Array[Dictionary] = []


## 兵牌与地图命中测试共用同一份原版布局；投影后的世界坐标是根窗口的参考点。
static func load_art(resolution: Vector2) -> Dictionary:
	var assets := GameSession.assets
	var loaded := assets.load_ui_document(GameSession.game_directory, "interface/mapicons.gui")
	return compile_art(loaded.document, resolution) if loaded.ok else {}


static func compile_art(document: Dictionary, resolution: Vector2) -> Dictionary:
	var builder := UiBuilder.new()
	var art := {"flags": UiFlagCache.new(GameSession.assets), "stacks": [], "responsive": false}
	for source: Dictionary in document.roots:
		if source.name not in ["unit_mapicon", "combat_mapicon"]:
			continue
		var node := UiBuilder.resolve_node_for_resolution(source, resolution)
		var mode: Dictionary = node.layout.mode
		var window_size := _axes(mode.size)
		var origin := _position(mode) - builder._baseline_reference(mode.anchor.to_upper(), window_size)
		origin -= builder._baseline_reference(builder._extension_text(node.extensions, "origo").to_upper(), window_size)
		var combat: bool = node.name == "combat_mapicon"
		art.responsive = art.responsive or not source.layout.responsive_rules.is_empty()
		var layers := {}
		for child: Dictionary in node.children:
			var key: String = child.name
			var stack := not combat and key.begins_with(STACK_ICON_PREFIX)
			if not stack and key not in (BATTLE_LAYERS if combat else UNIT_LAYERS + SIEGE_LAYERS):
				continue
			art.responsive = art.responsive or not child.layout.responsive_rules.is_empty()
			var resolved := UiBuilder.resolve_node_for_resolution(child, resolution)
			if resolved.layout.visible:
				var layer := _layer(resolved, builder, origin, window_size)
				layers[key] = layer
				if stack and key != STACK_OVERFLOW_ICON and layer.texture != null:
					art.stacks.append(key)
		if combat:
			art.battle = layers
			art.battle_visible = node.layout.visible
			art.battle_origin = origin.x + window_size.x * 0.5
		else:
			art.unit = layers
			art.unit_visible = node.layout.visible
	art.stacks.sort_custom(func(a: String, b: String) -> bool: return a.get_slice("_", 2).to_int() < b.get_slice("_", 2).to_int())
	art.cards = [[], []]
	for siege in [false, true]:
		for count in range(1, art.stacks.size() + 2):
			var bounds := _layer_bounds(art.get("unit", {}), _active_keys(art, count, siege))
			art.cards[int(siege)].append(bounds if bounds.has_area() else (FALLBACK_SIEGE if siege else FALLBACK_UNIT))
	art.battle_bounds = _layer_bounds(art.get("battle", {}), BATTLE_LAYERS)
	if not art.battle_bounds.has_area():
		art.battle_bounds = FALLBACK_BATTLE
	return art


static func _layer(node: Dictionary, builder: UiBuilder, origin: Vector2, window_size: Vector2) -> Dictionary:
	var cache := GameSession.ui_font_cache
	var mode: Dictionary = node.layout.mode
	var style: Dictionary = node.style
	var sprite := str(style.sprite) if style.sprite != null else ""
	var info := GameSession.assets.resolve_eu4_sprite(sprite)
	var is_flag: bool = node.name.ends_with("_shield")
	var is_meter: bool = node.name.ends_with("_bar") or node.name.ends_with("_bar_yellow")
	var is_text: bool = node.kind == "text"
	var texture: Texture2D = null
	var empty: Texture2D = null
	var font: Font = null
	var frames := maxi(1, int(info.frames)) if info.get("frames") != null else 1
	var extent := Vector2.ZERO
	if is_text:
		font = cache.font_for(str(style.font))
		extent = _axes(mode.max_size)
	elif is_flag or is_meter:
		texture = cache.texture_from_path(str(info.get("absolute_path_1", "")))
		empty = cache.texture_from_path(str(info.get("absolute_path_2", ""))) if is_meter else null
		if info.get("size") is Vector2:
			extent = info.size
		elif texture != null:
			extent = texture.get_size()
	else:
		texture = cache.texture_from_path(str(info.get("absolute_path", "")))
		if texture != null:
			extent = texture.get_size() / Vector2(frames, 1)
	if mode.size is Dictionary:
		if mode.size.x != null: extent.x = float(mode.size.x)
		if mode.size.y != null: extent.y = float(mode.size.y)
	if style.scale != null:
		extent *= float(style.scale)
	var point := origin + _position(mode) + builder._baseline_reference(mode.anchor.to_upper(), window_size)
	point -= builder._baseline_reference(builder._extension_text(node.extensions, "origo").to_upper(), extent)
	if is_text:
		var inset := _axes(builder._extension_object(node.extensions, "bordersize"))
		point += inset
		extent = (extent - inset * 2.).max(Vector2.ZERO)
	# UI 声明已转换为角度；绘制变换使用弧度。
	var angle := -deg_to_rad(float(style.rotation_deg)) if style.rotation_deg != null else 0.
	var xf := Transform2D(angle, point)
	if not is_zero_approx(angle):
		if node.name in ["unit_panel_moral_bar", "unit_panel_moral_bar_yellow"]:
			# 原版从精灵左下角旋转士气条，progress.shader 沿纵轴反向采样纹理。
			xf.origin.y += extent.y
			xf.y = -xf.y
		elif is_meter:
			xf.origin += Vector2(-extent.x * 0.5, -extent.y).rotated(angle)
	var align := {"center": HORIZONTAL_ALIGNMENT_CENTER, "right": HORIZONTAL_ALIGNMENT_RIGHT,
		"fill": HORIZONTAL_ALIGNMENT_FILL}
	var progress := preload("res://ui/runtime/ui_progress.gd").resolve(cache, sprite, texture, empty) if is_meter else {}
	return {"xf": xf, "size": extent, "texture": texture, "empty": empty, "progress": progress,
		"sprite": sprite, "font": font, "align": align.get(style.text_align, HORIZONTAL_ALIGNMENT_LEFT),
		"frames": frames, "frame": maxi(0, int(style.frame) - 1) if style.frame != null else 0}


static func _position(mode: Dictionary) -> Vector2:
	return _axes(mode.show_position if mode.show_position is Dictionary else mode.position)


static func _axes(value: Variant) -> Vector2:
	return Vector2(UiBuilder._axis(value, "x"), UiBuilder._axis(value, "y"))


static func _active_keys(art_: Dictionary, count: int, siege: bool) -> Array:
	var keys := UNIT_LAYERS + SIEGE_LAYERS if siege else UNIT_LAYERS.duplicate()
	if count > 1:
		keys.append_array(art_.stacks.slice(0, count))
		if count > art_.stacks.size():
			keys.append(STACK_OVERFLOW_ICON)
	return keys


## 普通槽位显示各自的选中状态，超过普通容量时再显示原版加号帧。
static func stack_icon_frames(members: Array, selected_ids: Variant, shield_slots: int) -> PackedByteArray:
	var frames := PackedByteArray()
	if members.size() <= 1: return frames
	for slot in mini(members.size(), shield_slots):
		frames.append(5 if int(members[slot].id) in selected_ids else 1)
	if members.size() > shield_slots:
		frames.append(6)
	return frames


static func _layer_bounds(layers: Dictionary, keys: Array) -> Rect2:
	var bounds := Rect2()
	for key: String in keys:
		if not layers.has(key): continue
		var layer: Dictionary = layers[key]
		var source := Rect2(Vector2.ZERO, layer.size)
		if not source.has_area(): continue
		var box: Rect2 = layer.xf * source
		bounds = bounds.merge(box) if bounds.has_area() else box
	return bounds


static func card_bounds(shared: Dictionary, count: int, siege: bool, combat: bool) -> Rect2:
	if combat: return shared.get("battle_bounds", FALLBACK_BATTLE)
	if shared.is_empty(): return FALLBACK_SIEGE if siege else FALLBACK_UNIT
	var forms: Array = shared.cards[int(siege)]
	return forms[clampi(count - 1, 0, forms.size() - 1)]


static func battle_divider(shared: Dictionary) -> float:
	var box := card_bounds(shared, 0, false, true)
	var sword: Dictionary = shared.get("battle", {}).get("swords", {})
	var x: float = shared.get("battle_origin", 0.)
	if not sword.is_empty(): x = (sword.xf * (sword.size * 0.5)).x
	return clampf(x - box.position.x, 0., box.size.x)


static func short_strength(value: int) -> String:
	for rank in [[1000000000,"b"],[1000000,"m"],[1000,"k"]]:
		if value >= rank[0]:
			var tenths := floori(10.*value/rank[0])
			return ("%d" % (tenths/10) if tenths%10==0 else "%.1f" % (tenths*.1)) + rank[1]
	return str(value)


func setup(shared: Dictionary) -> void:
	art = shared
	size = card_bounds(art, 1, false, false).size
	focus_mode = Control.FOCUS_NONE
	# 左键由地图统一区分点选与框选，拖过原兵牌时不另外触发按钮。
	button_mask = 0
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND


func set_stack_selection(ids: Array) -> void:
	if _selection==ids: return
	_selection = ids
	_update_display()


func sync(armies: Array[Dictionary], selected_ids: Array, sides: Array = [], marker: Dictionary = {}) -> void:
	_members = armies
	_selection = selected_ids
	_siege = marker if marker.has("siege_chance") else {}
	_battle.clear()
	for side: Array in sides:
		_battle.append(_battle_face(side))
	_update_display()


func _update_display() -> void:
	if not _battle.is_empty():
		size = card_bounds(art, 0, false, true).size
		set_meta("province",_members[0].province)
		tooltip_text = "  ⚔  ".join(PackedStringArray([_battle[0].get("tip",""),_battle[1].get("tip","")]))
		queue_redraw()
		return
	var armies := _members
	var selected := false
	if not _selection.is_empty():
		var matches := _members.filter(func(member: Dictionary) -> bool: return int(member.id) in _selection)
		if not matches.is_empty():
			if _siege.is_empty(): armies = matches
			selected = true
	var army := armies[0]
	var strength := 0
	var weighted_morale := 0.
	var composition := {}
	for member in armies:
		strength += int(member.strength)
		weighted_morale += float(member.strength)*float(member.morale_ratio)
		for unit: Dictionary in member.composition:
			composition[unit.kind_id] = int(composition.get(unit.kind_id,0))+int(unit.regiment_count)
	var number := short_strength(strength)
	var tint := _relation(army)
	var ratio := clampf(weighted_morale/float(maxi(strength,1)),0.,1.)
	var yellow: bool = army.get("morale_reduced_maintenance", false)
	var stack_members := _members if _siege.is_empty() else _members.filter(func(member: Dictionary) -> bool: return member.country==army.country)
	var count := stack_members.size()
	var frames := stack_icon_frames(stack_members, _selection, art.get("stacks", []).size())
	var fitting := card_bounds(art, count, not _siege.is_empty(), false).size
	if tag != army.country or caption != number or relation != tint or morale != ratio or morale_yellow != yellow or stack_count!=count or _stack_frames!=frames or size!=fitting:
		if tag != army.country:
			tag = army.country
			shield = _flag(art.get("unit", {}).get("holder_shield", {}), tag)
		caption = number
		relation = tint
		morale = ratio
		morale_yellow = yellow
		stack_count = count
		_stack_frames = frames
		size = fitting
		queue_redraw()
	set_meta("province",army.province)
	var assets := GameSession.assets
	var units := PackedStringArray()
	for kind: String in composition:
		units.append("%s: %d" % [assets.localisation_source(kind.to_upper()), composition[kind]])
	var tip := PackedStringArray([army.country_name, army.province_name])
	if not _siege.is_empty():
		tip.append("%s: %d%%" % [assets.localisation_source("SIEGE"),int(_siege.siege_chance)])
		queue_redraw()
	elif armies.size()==1:
		if army.name != army.country_name:
			tip.insert(1, army.name)
	else:
		var count_text := "%d/%d" % [armies.size(), stack_count] if selected else str(armies.size())
		tip.insert(1, "%s: %s" % [assets.localisation_source("ARMIES"), count_text])
	tip.append(", ".join(units))
	tip.append(assets.localisation_source("MIL_SCORE_MEN").replace("$VAL$", str(strength)).strip_edges())
	if armies.size() == 1:
		tip.append(army.combat_status)
	else:
		tip.append("%s: %d%%" % [assets.localisation_source("MORALE"), roundi(100.0 * morale)])
	tooltip_text = "\n".join(tip)


static func _relation(army: Dictionary) -> int:
	return {"own":0,"ally":1,"neutral":2,"enemy":3}.get(army.stance,2)


func _battle_face(side: Array) -> Dictionary:
	if side.is_empty(): return {}
	var strength := 0
	var weighted_morale := 0.
	for member: Dictionary in side:
		strength += int(member.strength)
		weighted_morale += float(member.strength)*float(member.morale_ratio)
	var leader: Dictionary = side[0]
	var ratio := clampf(weighted_morale/float(maxi(strength,1)),0.,1.)
	return {"leader":leader.country,"relation":_relation(leader),"number":short_strength(strength),"ratio":ratio,
		"tip":"%s: %d · %d%%" % [leader.country_name,strength,roundi(ratio*100.)]}


func _draw() -> void:
	for piece in _draw_pieces:
		RenderingServer.canvas_item_clear(piece.item)
	var combat := not _battle.is_empty()
	var siege := not _siege.is_empty()
	var bounds := card_bounds(art, stack_count, siege, combat)
	var layers: Dictionary = art.get("battle" if combat else "unit", {})
	if not art.has("battle" if combat else "unit") or (layers.has("unit_panel_bg") and layers.unit_panel_bg.texture == null):
		_draw_fallback(combat, siege)
		return
	var active := BATTLE_LAYERS if combat else _active_keys(art, stack_count, siege)
	var item := get_canvas_item()
	var next_piece := 0
	var using_meter := false
	for key: String in layers:
		if key not in active: continue
		var layer: Dictionary = layers[key]
		var xf: Transform2D = layer.xf
		xf.origin -= bounds.position
		var progress: Dictionary = layer.progress
		var ratio := 0.0
		if not progress.is_empty():
			ratio = _meter_ratio(key, combat)
			if ratio < 0.0: continue
			var template: ShaderMaterial = progress.get("material")
			if template != null:
				var piece := _draw_piece(next_piece, template)
				next_piece += 1
				piece.material.set_shader_parameter("eu4_progress", clampf(ratio, 0.0, 1.0))
				RenderingServer.canvas_item_add_set_transform(piece.item, xf)
				RenderingServer.canvas_item_add_rect(piece.item, Rect2(Vector2.ZERO, layer.size), Color.WHITE)
				using_meter = true
				continue
		if using_meter:
			item = _draw_piece(next_piece, null).item
			next_piece += 1
			using_meter = false
		RenderingServer.canvas_item_add_set_transform(item, xf)
		if not progress.is_empty():
			_draw_meter(item, layer, ratio)
		elif combat:
			_draw_combat_layer(item, key, layer)
		else:
			_draw_unit_layer(item, key, layer)


# 独立画布片段保留 .gui 图层顺序，同时让每条进度拥有自己的比例。
func _draw_piece(index: int, template: ShaderMaterial) -> Dictionary:
	if index == _draw_pieces.size():
		var item := RenderingServer.canvas_item_create()
		RenderingServer.canvas_item_set_parent(item, get_canvas_item())
		RenderingServer.canvas_item_set_draw_index(item, index)
		_draw_pieces.append({"item": item, "template": null, "material": null})
	var piece := _draw_pieces[index]
	if piece.template != template:
		piece.template = template
		piece.material = template.duplicate() if template != null else null
		RenderingServer.canvas_item_set_material(piece.item, piece.material.get_rid() if piece.material != null else RID())
	return piece


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for piece in _draw_pieces:
			RenderingServer.free_rid(piece.item)


func _meter_ratio(key: String, combat: bool) -> float:
	if combat:
		return _battle[int(key.begins_with("defender"))].get("ratio", -1.0)
	if key == "siege_progress_bar":
		return float(_siege.siege_phase)
	return morale if key.ends_with("_yellow") == morale_yellow else -1.0


func _draw_unit_layer(item: RID, key: String, layer: Dictionary) -> void:
	match key:
		"unit_panel_relation":
			_draw_frame(item, layer, relation)
		"unit_strength":
			_draw_label(item, layer, caption)
		"holder_shield":
			_draw_picture(item, shield, layer.size)
		"siege_progress":
			_draw_label(item, layer, "%d%%" % int(_siege.siege_chance))
		_:
			var frame: int = layer.frame
			if key.begins_with(STACK_ICON_PREFIX):
				var slot: int = art.stacks.size() if key == STACK_OVERFLOW_ICON else art.stacks.find(key)
				frame = _stack_frames[slot] - 1
			_draw_frame(item, layer, frame)


func _draw_combat_layer(item: RID, key: String, layer: Dictionary) -> void:
	if key in ["unit_panel_bg", "swords"]:
		_draw_frame(item, layer, layer.frame)
		return
	var face := _battle[int(key.begins_with("defender") or key.begins_with("unit_defender"))]
	if face.is_empty(): return
	if key.ends_with("_shield"):
		_draw_picture(item, _flag(layer, face.leader), layer.size)
	elif key.ends_with("_strength"):
		_draw_label(item, layer, face.number)
	else:
		_draw_frame(item, layer, face.relation)


func _flag(layer: Dictionary, country: String) -> Texture2D:
	if layer.is_empty() or layer.texture == null: return null
	return art.flags.get_flag(GameSession.game_directory, country, layer.sprite)


func _draw_picture(item: RID, texture: Texture2D, extent: Vector2) -> void:
	if texture != null:
		RenderingServer.canvas_item_add_texture_rect(item, Rect2(Vector2.ZERO, extent), texture.get_rid())


func _draw_frame(item: RID, layer: Dictionary, index: int) -> void:
	var sheet: Texture2D = layer.texture
	if sheet == null: return
	var dim := sheet.get_size() / Vector2(layer.frames, 1)
	var frame := clampi(index, 0, layer.frames - 1)
	RenderingServer.canvas_item_add_texture_rect_region(item, Rect2(Vector2.ZERO, layer.size),
		sheet.get_rid(), Rect2(Vector2(dim.x * frame, 0), dim))


func _draw_meter(item: RID, layer: Dictionary, ratio: float) -> void:
	var split := clampf(ratio, 0., 1.)
	for range_ in [[layer.texture, 0., split], [layer.empty, split, 1.]]:
		var texture: Texture2D = range_[0]
		var start: float = range_[1]
		var length: float = range_[2] - start
		if texture == null or length <= 0.: continue
		var source := texture.get_size()
		RenderingServer.canvas_item_add_texture_rect_region(item,
			Rect2(Vector2(layer.size.x * start, 0), layer.size * Vector2(length, 1)),
			texture.get_rid(), Rect2(Vector2(source.x * start, 0), source * Vector2(length, 1)))


func _draw_label(item: RID, layer: Dictionary, value: String) -> void:
	var font: Font = layer.font if layer.font != null else get_theme_default_font()
	var pt := int(font.get_meta("eu4_face", 12))
	if font.get_height(pt) <= layer.size.y:
		font.draw_string(item, Vector2(0, font.get_ascent(pt)), value, layer.align, layer.size.x, pt)


func _draw_fallback(combat: bool, siege: bool) -> void:
	var colors := [Color.DARK_GREEN, Color.MIDNIGHT_BLUE, Color.DIM_GRAY, Color.DARK_RED]
	if combat:
		var half := size * Vector2(0.5, 1)
		for i in 2:
			if _battle[i].is_empty(): continue
			var point := Vector2(half.x * i, 0)
			draw_rect(Rect2(point, half), colors[_battle[i].relation])
			draw_string(get_theme_default_font(), point + Vector2(0, 24), _battle[i].number, HORIZONTAL_ALIGNMENT_CENTER, half.x, 14)
		return
	draw_rect(Rect2(Vector2.ZERO, size), colors[relation])
	var text := caption + (" · %d%%" % int(_siege.siege_chance) if siege else "")
	draw_string(get_theme_default_font(), Vector2(0, 21), text, HORIZONTAL_ALIGNMENT_CENTER, size.x, 14)
