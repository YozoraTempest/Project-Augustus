# SPDX-License-Identifier: GPL-3.0-only
extends BaseButton

var art: Dictionary
var shield: Texture2D
var caption := ""
var relation := 2
var morale := 1.
var tag := ""
const ORIGIN := Vector2(0,21)


## 从原版 unit_mapicon 取图层位置、图集与字体；所有兵牌共用同一份资源。
static func load_art() -> Dictionary:
	var assets := GameSession.assets
	var result := assets.load_eu4_ui_document(GameSession.game_directory,"interface/mapicons.gui")
	if not result.get("ok",false): return {}
	var win: Dictionary = JSON.parse_string(assets.get_eu4_ui_window(result.index,"unit_mapicon"))
	var art := {"flags":UiFlagCache.new(assets),"positions":{}}
	for layer: Dictionary in win.get("children",[]):
		var key: String = layer.name
		if key not in ["unit_panel_bg","unit_panel_relation","unit_strength","holder_shield","unit_panel_moral_bar","unit_panel_moral_bar_yellow"]: continue
		var p: Dictionary = layer.position
		art.positions[key] = Vector2(float(p.x),float(p.y))-ORIGIN
		var sprite := str(layer.get("sprite") if layer.get("sprite") else layer.get("quad_texture_sprite",""))
		if key=="unit_strength":
			art.font = GameSession.ui_font_cache.font_for(str(layer.font))
			art.text_width = float(layer.get("max_width",50))
		elif key=="holder_shield": art.shield = sprite
		elif key.begins_with("unit_panel_moral_bar"):
			var info := assets.resolve_eu4_sprite(sprite)
			art[key] = assets.load_texture(info.absolute_path_1)
			art.empty_bar = assets.load_texture(info.absolute_path_2)
		else: art[key] = GameSession.ui_font_cache.texture_for(sprite)
	return art


static func short_strength(value: int) -> String:
	for rank in [[1000000000,"b"],[1000000,"m"],[1000,"k"]]:
		if value >= rank[0]:
			var tenths := floori(10.*value/rank[0])
			return ("%d" % (tenths/10) if tenths%10==0 else "%.1f" % (tenths*.1)) + rank[1]
	return str(value)


func setup(shared: Dictionary) -> void:
	art = shared
	size = Vector2(80,32)
	focus_mode = Control.FOCUS_NONE
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND


func sync(army: Dictionary) -> void:
	var number := short_strength(army.strength)
	var tint: int = {"own":0,"ally":1,"neutral":2,"enemy":3}.get(army.stance,2)
	var ratio := clampf(army.morale_ratio,0.,1.)
	if tag != army.country or caption != number or relation != tint or morale != ratio:
		if tag != army.country:
			tag = army.country
			if art.has("shield"): shield = art.flags.get_flag(GameSession.game_directory,tag,art.shield)
		caption = number
		relation = tint
		morale = ratio
		queue_redraw()
	set_meta("province",army.province)
	var units := PackedStringArray()
	for unit: Dictionary in army.composition: units.append("%s %d 团" % [unit.kind,unit.regiment_count])
	tooltip_text = "%s · %s\n%s · %s\n%s · %d 人\n士气 %s" % [army.country_name,army.name,army.province_name,army.combat_status,"、".join(units),army.strength,army.morale]


func _draw() -> void:
	if art.get("unit_panel_bg") == null or art.get("unit_panel_relation") == null:
		draw_rect(Rect2(0, 0, 80, 24), [Color.DARK_GREEN, Color.MIDNIGHT_BLUE, Color.DIM_GRAY, Color.DARK_RED][relation])
		draw_string(get_theme_default_font(), Vector2(0,17), caption, HORIZONTAL_ALIGNMENT_CENTER, 80, 14)
		return
	var pos: Dictionary = art.positions
	draw_texture(art.unit_panel_bg,pos.unit_panel_bg)
	var sheet: Texture2D = art.unit_panel_relation
	var dim := sheet.get_size()*Vector2(.2,1.)
	draw_texture_rect_region(sheet,Rect2(pos.unit_panel_relation,dim),Rect2(Vector2(dim.x*relation,0),dim))
	var font: Font = art.font if art.font != null else get_theme_default_font()
	var pt := int(font.get_meta("eu4_face",12))
	draw_string(font,pos.unit_strength+Vector2(0,font.get_ascent(pt)),caption,HORIZONTAL_ALIGNMENT_CENTER,art.text_width,pt,Color.WHITE)
	# 槽贴图沿原图长轴采样，顺时针转成右侧竖条；量由下往上，低士气用红色。
	var full: Texture2D = art.unit_panel_moral_bar if morale>=.5 else (art.unit_panel_moral_bar_yellow if morale>=.25 else art.empty_bar)
	if shield!=null: draw_texture(shield,pos.holder_shield)
	if full == null or art.empty_bar == null: return
	var bar: Vector2 = full.get_size()
	var center: Vector2 = pos.unit_panel_bg + Vector2(48,14)
	draw_set_transform(center,PI*.5,Vector2.ONE)
	var backdrop := Color(.4,.4,.4) if morale<.25 else Color.WHITE
	draw_texture_rect(art.empty_bar,Rect2(-bar*.5,bar),false,backdrop)
	var cut := bar.x*(1.-morale)
	if morale>0:
		draw_texture_rect_region(full,Rect2(Vector2(cut,0)-bar*.5,Vector2(bar.x-cut,bar.y)),Rect2(cut,0,bar.x-cut,bar.y))
	draw_set_transform(Vector2.ZERO,0.,Vector2.ONE)
