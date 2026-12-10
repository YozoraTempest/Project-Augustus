# SPDX-License-Identifier: GPL-3.0-only
extends BaseButton

var art: Dictionary
var shield: Texture2D
var caption := ""
var relation := 2
var morale := 1.
var tag := ""
var stack_count := 1
var stack_selected := false
var _members: Array[Dictionary] = []
var _selection: Array = []
var _battle: Array[Dictionary] = []
var _siege: Dictionary = {}
const ORIGIN := Vector2(0,21)
const BODY_SIZE := Vector2(83,32)
const STACK_HEIGHT := 35.
const STACK_ICONS := 5
const BATTLE_SIZE := Vector2(144,45)
const BATTLE_HALF := BATTLE_SIZE.x*.5
const BATTLE_METER := Rect2(1,1,30,8)
const SIEGE_METER := Rect2(-8,-6,7,14)
const SIEGE_LAYERS := ["seige_panel_extension","seige_icon","siege_progress","siege_progress_bar"]
const BATTLE_LAYERS := [
	"unit_attacker_panel_relation","unit_defender_panel_relation","attackar_panel_moral_bar",
	"defender_panel_moral_bar","unit_panel_bg","swords","attacker_unit_strength",
	"defender_unit_strength","attackar_shield","defender_shield",
]


## 从原版 unit_mapicon 取图层位置、图集与字体；所有兵牌共用同一份资源。
static func load_art() -> Dictionary:
	var assets := GameSession.assets
	var result := assets.load_ui_document(GameSession.game_directory, "interface/mapicons.gui")
	if not result.ok:
		return {}
	var win: Dictionary = {}
	var combat: Dictionary = {}
	for node: Dictionary in result.document.roots:
		if node.name == "unit_mapicon":
			win = node
		elif node.name == "combat_mapicon":
			combat = node
	var art := {"flags": UiFlagCache.new(assets), "positions": {}}
	var cache := GameSession.ui_font_cache
	for layer: Dictionary in win.get("children", []):
		var key: String = layer.name
		if not key.begins_with("unitgroup_icon_") and key not in ["unit_panel_bg", "unit_panel_relation", "unit_strength", "holder_shield", "unit_panel_moral_bar", "unit_panel_moral_bar_yellow"]:
			continue
		var layout: Dictionary = layer.layout.mode
		var position: Dictionary = layout.position
		art.positions[key] = Vector2(float(position.x), float(position.y)) - ORIGIN
		var sprite := str(layer.style.sprite) if layer.style.sprite != null else ""
		if key == "unit_strength":
			art.font = cache.font_for(str(layer.style.font))
			art.text_width = float(layout.max_size.x) if layout.max_size.x != null else 50.0
		elif key == "holder_shield":
			art.shield = sprite
		elif key.begins_with("unit_panel_moral_bar"):
			var info := assets.resolve_eu4_sprite(sprite)
			art[key] = cache.texture_from_path(str(info.get("absolute_path_1", "")))
			art.empty_bar = cache.texture_from_path(str(info.get("absolute_path_2", "")))
		elif key.begins_with("unitgroup_icon_"):
			if not art.has("stack_shields"): art.stack_shields = cache.texture_for(sprite)
		else:
			art[key] = cache.texture_for(sprite)
	art.siege = _load_layers(win,SIEGE_LAYERS,ORIGIN)
	art.battle = _load_layers(combat,BATTLE_LAYERS,Vector2(-3,0))
	return art


static func _load_layers(window: Dictionary, keys: Array, origin: Vector2) -> Dictionary:
	var cache := GameSession.ui_font_cache
	var result := {}
	for node: Dictionary in window.get("children",[]):
		var key: String = node.name
		if key not in keys: continue
		var layout: Dictionary = node.layout.mode
		var point: Dictionary = layout.position
		var layer := {"position":Vector2(float(point.x),float(point.y))-origin}
		var sprite := str(node.style.sprite) if node.style.sprite!=null else ""
		if key.ends_with("_shield"):
			layer.sprite = sprite
		elif key.ends_with("_bar"):
			var info := GameSession.assets.resolve_eu4_sprite(sprite)
			layer.texture = cache.texture_from_path(str(info.get("absolute_path_1","")))
			layer.empty = cache.texture_from_path(str(info.get("absolute_path_2","")))
			if node.style.rotation_deg!=null: layer.rotation = float(node.style.rotation_deg)
		elif sprite.is_empty():
			layer.font = cache.font_for(str(node.style.font))
			layer.width = float(layout.max_size.x)
		else:
			layer.texture = cache.texture_for(sprite)
		result[key] = layer
	return result


static func short_strength(value: int) -> String:
	for rank in [[1000000000,"b"],[1000000,"m"],[1000,"k"]]:
		if value >= rank[0]:
			var tenths := floori(10.*value/rank[0])
			return ("%d" % (tenths/10) if tenths%10==0 else "%.1f" % (tenths*.1)) + rank[1]
	return str(value)


func setup(shared: Dictionary) -> void:
	art = shared
	size = BODY_SIZE
	focus_mode = Control.FOCUS_NONE
	# 左键由地图统一区分点选与框选，拖过原兵牌时不另外触发按钮。
	button_mask = 0
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND


static func counter_size(count: int) -> Vector2:
	return Vector2(BODY_SIZE.x,STACK_HEIGHT) if count>1 else BODY_SIZE


static func siege_size(count: int) -> Vector2:
	return Vector2(146.,counter_size(count).y)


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
		size = BATTLE_SIZE
		pivot_offset = size*.5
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
	var count := _members.size() if _siege.is_empty() else _members.filter(func(member: Dictionary) -> bool: return member.country==army.country).size()
	var fitting := counter_size(count) if _siege.is_empty() else siege_size(count)
	if tag != army.country or caption != number or relation != tint or morale != ratio or stack_count!=count or stack_selected!=selected or size!=fitting:
		if tag != army.country:
			tag = army.country
			if art.has("shield"): shield = art.flags.get_flag(GameSession.game_directory,tag,art.shield)
		caption = number
		relation = tint
		morale = ratio
		stack_count = count
		stack_selected = selected
		size = fitting
		pivot_offset = size*.5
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
	if not _battle.is_empty():
		_draw_battle()
		return
	if not _siege.is_empty(): _draw_siege()
	_draw_counter()
	if stack_count<2: return
	var sheet: Texture2D = art.get("stack_shields")
	if sheet==null: return
	var dim := sheet.get_size()*Vector2(1./6.,1.)
	var frames := _stack_frames()
	for i in frames.size():
		var pos: Vector2 = art.positions["unitgroup_icon_%d" % (i+1)]
		draw_texture_rect_region(sheet,Rect2(pos,dim),Rect2(Vector2(dim.x*frames[i],0),dim))


func _draw_battle() -> void:
	var layers: Dictionary = art.get("battle",{})
	if layers.is_empty(): return
	for side in 2:
		var face := _battle[side]
		if face.is_empty(): continue
		var relation_layer: Dictionary = layers.unit_attacker_panel_relation if side==0 else layers.unit_defender_panel_relation
		_draw_frame(relation_layer,5,face.relation)
	var bg: Dictionary = layers.unit_panel_bg
	if bg.texture!=null: draw_texture(bg.texture,bg.position)
	_draw_frame(layers.swords,2,0)
	for side in 2:
		var face := _battle[side]
		if face.is_empty(): continue
		_draw_label(layers.attacker_unit_strength if side==0 else layers.defender_unit_strength,face.number)
		var bar: Dictionary = layers.attackar_panel_moral_bar if side==0 else layers.defender_panel_moral_bar
		# GUI 的 32×8 槽定位在金边上，实际填色只占两侧金边之间的 30 像素。
		_draw_meter(bar,face.ratio,Rect2(bar.position+BATTLE_METER.position,BATTLE_METER.size))
		var flag: Dictionary = layers.attackar_shield if side==0 else layers.defender_shield
		var texture: Texture2D = art.flags.get_flag(GameSession.game_directory,face.leader,flag.sprite)
		if texture!=null: draw_texture(texture,flag.position)


func _draw_siege() -> void:
	var layers: Dictionary = art.get("siege",{})
	if layers.is_empty(): return
	for key: String in ["seige_panel_extension","seige_icon"]:
		var layer: Dictionary = layers[key]
		if layer.texture!=null: draw_texture(layer.texture,layer.position)
	var bar: Dictionary = layers.siege_progress_bar
	var track := Rect2(bar.position+SIEGE_METER.position,SIEGE_METER.size)
	# 城堡右侧 7×14 的槽从底部填充；DDS 的末行透明，不占槽宽。
	draw_set_transform(track.position+Vector2(0,track.size.y),-float(bar.rotation),Vector2.ONE)
	_draw_meter(bar,float(_siege.siege_phase),Rect2(0,0,track.size.y,track.size.x),1)
	draw_set_transform(Vector2.ZERO,0.,Vector2.ONE)
	_draw_label(layers.siege_progress,"%d%%" % int(_siege.siege_chance))


func _draw_frame(layer: Dictionary, total: int, frame: int) -> void:
	var sheet: Texture2D = layer.texture
	if sheet==null: return
	var dim := sheet.get_size()/Vector2(total,1)
	draw_texture_rect_region(sheet,Rect2(layer.position,dim),Rect2(Vector2(dim.x*frame,0),dim))


func _draw_meter(layer: Dictionary, ratio: float, track: Rect2, transparent_rows := 0) -> void:
	var split := clampf(ratio,0.,1.)
	for range_ in [[layer.texture,0.,split],[layer.empty,split,1.]]:
		var texture: Texture2D = range_[0]
		var begin: float = range_[1]
		var length: float = range_[2]-begin
		if texture==null or length<=0.: continue
		var source := texture.get_size()-Vector2(0,transparent_rows)
		draw_texture_rect_region(texture,
			Rect2(track.position+Vector2(track.size.x*begin,0),track.size*Vector2(length,1)),
			Rect2(Vector2(source.x*begin,0),source*Vector2(length,1)))


func _draw_label(layer: Dictionary, value: String) -> void:
	var font: Font = layer.font if layer.font!=null else get_theme_default_font()
	var pt := int(font.get_meta("eu4_face",12))
	draw_string(font,layer.position+Vector2(0,font.get_ascent(pt)),value,HORIZONTAL_ALIGNMENT_CENTER,layer.width,pt,Color.WHITE)


func _stack_frames() -> PackedInt32Array:
	var frames := PackedInt32Array()
	if stack_count<2: return frames
	frames.resize(mini(stack_count,STACK_ICONS))
	if stack_selected: frames[0] = 4
	if stack_count>STACK_ICONS: frames.append(5)
	return frames


func _draw_counter() -> void:
	if art.get("unit_panel_bg") == null or art.get("unit_panel_relation") == null:
		draw_rect(Rect2(0, 0, 80, 24), [Color.DARK_GREEN, Color.MIDNIGHT_BLUE, Color.DIM_GRAY, Color.DARK_RED][relation])
		draw_string(get_theme_default_font(), Vector2(0,17), caption, HORIZONTAL_ALIGNMENT_CENTER, 80, 14)
		return
	var pos: Dictionary = art.positions
	draw_texture(art.unit_panel_bg,pos.unit_panel_bg)
	var sheet: Texture2D = art.unit_panel_relation
	var dim := sheet.get_size()*Vector2(.2,1.)
	draw_texture_rect_region(sheet,Rect2(pos.unit_panel_relation,dim),Rect2(Vector2(dim.x*relation,0),dim))
	var font: Font = art.font if art.get("font") != null else get_theme_default_font()
	var pt := int(font.get_meta("eu4_face",12))
	draw_string(font,pos.unit_strength+Vector2(0,font.get_ascent(pt)),caption,HORIZONTAL_ALIGNMENT_CENTER,art.text_width,pt,Color.WHITE)
	# 槽贴图沿原图长轴采样，顺时针转成右侧竖条；量由下往上，低士气用红色。
	var full: Texture2D = art.get("unit_panel_moral_bar") if morale >= 0.5 else (art.get("unit_panel_moral_bar_yellow") if morale >= 0.25 else art.get("empty_bar"))
	if shield!=null: draw_texture(shield,pos.holder_shield)
	if full == null or art.get("empty_bar") == null:
		return
	var bar: Vector2 = full.get_size()
	var center: Vector2 = pos.unit_panel_bg + Vector2(48,14)
	draw_set_transform(center,PI*.5,Vector2.ONE)
	var backdrop := Color(.4,.4,.4) if morale<.25 else Color.WHITE
	draw_texture_rect(art.empty_bar,Rect2(-bar*.5,bar),false,backdrop)
	var cut := bar.x*(1.-morale)
	if morale>0:
		draw_texture_rect_region(full,Rect2(Vector2(cut,0)-bar*.5,Vector2(bar.x-cut,bar.y)),Rect2(cut,0,bar.x-cut,bar.y))
	draw_set_transform(Vector2.ZERO,0.,Vector2.ONE)
