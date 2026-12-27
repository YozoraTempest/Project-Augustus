# SPDX-License-Identifier: GPL-3.0-only
extends Control

const FX := preload("res://ui/runtime/fx_shader.gd")

const TILE := 192.0
const FACE := 100
const INK := preload("res://scenes/map/map_ink.gdshader")
const CAMERA_MOTION := preload("res://scenes/map/camera_motion.gd")
const MAX_FADE_STEP := 0.5
const COUNTRY := 0
const PROVINCE := 1
const TRADE := 2
const LEVEL_COUNT := 3
var view: ProvinceMapView
var shown := 0
var _stands := []
var _levels: Array[Node3D] = []
var _materials: Array[ShaderMaterial] = []
var _active: Array[Dictionary] = []
var _coverage: Array[Rect2] = []
var _tiles: Array[Dictionary] = []
var _bins: Array[Dictionary] = []
var _parked: Array[Dictionary] = []
var _waiting: Array[Dictionary] = []
var _trade_count := 0
var _trade_ready := false
var _opening_country := false
var _known_lookup: ImageTexture
var _player_fog := false
var _source_shader := false
var _province_mix := -1.
var _target_province_mix := 0.


## 原版地图字图已包含深色字心与浅色轮廓。按字图度量把四个角放在共用基线上。
static func _atlas_glyph(font: FontFile, code: int, advance: float) -> ArrayMesh:
	var face := font.fixed_size
	var cache := Vector2i(face, 0)
	var uv := font.get_glyph_uv_rect(0, cache, code)
	var offset := font.get_glyph_offset(0, cache, code)
	var dims := GameSession.map_font_atlas.get_size()
	var unit := float(FACE) / face
	var x := offset.x * unit - advance * 0.5
	var y := -offset.y * unit - FACE * 0.32
	var w := uv.size.x * unit
	var h := uv.size.y * unit
	var corners := PackedVector3Array([Vector3(x,y,0),Vector3(x+w,y,0),Vector3(x+w,y-h,0),Vector3(x,y-h,0)])
	var array := []
	array.resize(Mesh.ARRAY_MAX)
	array[Mesh.ARRAY_VERTEX] = corners
	array[Mesh.ARRAY_TEX_UV] = PackedVector2Array([uv.position / dims, Vector2(uv.end.x,uv.position.y)/dims, uv.end/dims, Vector2(uv.position.x,uv.end.y)/dims])
	# UV2 指向字图的对角；着色器用同一字框把笔画印到真实坡面。
	var tex: PackedVector2Array = array[Mesh.ARRAY_TEX_UV]
	array[Mesh.ARRAY_TEX_UV2] = PackedVector2Array([tex[2],tex[3],tex[0],tex[1]])
	array[Mesh.ARRAY_INDEX] = PackedInt32Array([0,1,2,0,2,3])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, array)
	mesh.set_meta("atlas_ink", true)
	return mesh

## 同一字形只建一个网格；实例变换是地图单位，与当前相机无关。
static func typeset(rows: Array, font: Font, glyphs: Dictionary, countries: bool, letters: Dictionary, trade_renderer: AugustusMapRenderer = null) -> void:
	for row: Dictionary in rows:
		var value := str(row.text).strip_edges()
		if value.is_empty():
			continue
		var points: PackedVector2Array = row.spine
		var curve := Curve2D.new()
		for i in points.size():
			var prev := points[maxi(0,i-1)]
			var next := points[mini(i+1,points.size()-1)]
			var p := points[i] if i == 0 or i == points.size()-1 else (prev+points[i]*2.+next)*.25
			var t := (next-prev)/6.
			curve.add_point(p,-t,t)
		curve.bake_interval = maxf(.07,points[0].distance_to(points[-1])/96.)
		var length := curve.get_baked_length()
		var advances := PackedFloat32Array()
		var total := 0.
		for c in value:
			var code := c.unicode_at(0)
			var advance: float
			if font.has_char(code):
				advance = font.get_char_size(code, FACE).x
			else:
				# get_char_size 不查找系统替代字体，缺字时按 TextMesh 的文本排版测量。
				advance = GameSession._map_fallback.get_string_size(c, HORIZONTAL_ALIGNMENT_LEFT, -1, FACE).x
			advances.append(advance)
			total += advance
		if total <= 0. or length < .05:
			continue
		var glyph_scale := minf(length*.95/total, float(row.height)/(FACE * 0.68))
		var gap := minf((length-total*glyph_scale)/maxi(1,value.length()-1),glyph_scale*FACE*(.22 if countries else .12))
		var dist := (length-(total*glyph_scale+gap*(value.length()-1)))*.5
		var footprint := PackedVector2Array()
		var poses: Array[Transform3D] = []
		var chars := PackedStringArray()
		for i in value.length():
			var c := value[i]
			var advance := advances[i]*glyph_scale
			var mid := dist+advance*.5
			dist += advance+gap
			if c == " ":
				continue
			var pose := curve.sample_baked_with_rotation(mid)
			var pos := pose.origin
			var a := pose.x.normalized()
			var basis := Basis(Vector3(a.x,0,a.y),Vector3(a.y,0,-a.x),Vector3.UP).scaled(Vector3.ONE*glyph_scale)
			var transform := Transform3D(basis,Vector3(pos.x,0,pos.y))
			if not glyphs.has(c) and font is FontFile and font.has_char(c.unicode_at(0)):
				glyphs[c] = _atlas_glyph(font,c.unicode_at(0),advances[i])
			if not glyphs.has(c):
				var mesh := TextMesh.new()
				mesh.font = GameSession._map_fallback
				mesh.font_size = FACE
				mesh.pixel_size = 1.
				mesh.depth = 0.
				mesh.text = c
				glyphs[c] = mesh
			var bounds: AABB = glyphs[c].get_aabb()
			if glyphs[c].has_meta("atlas_ink"):
				# 框住可见笔画，不把图集中每边 8 像素的透明留白当成领土占用。
				var inset := Vector3(minf(7,bounds.size.x*.2), minf(7,bounds.size.y*.2),0)
				bounds = AABB(bounds.position+inset, bounds.size-2*inset)
			footprint.append(pos)
			for corner: Vector3 in [bounds.position,bounds.position+Vector3.RIGHT*bounds.size.x,bounds.position+Vector3.UP*bounds.size.y]:
				var v := transform*corner
				footprint.append(Vector2(v.x,v.z))
			poses.append(transform)
			chars.append(c)
		var middle := curve.sample_baked_with_rotation(length*.5)
		var normal := middle.y * float(row.height)
		var fit := trade_renderer.fit_trade_label(footprint, middle.origin, normal, row.group) if trade_renderer != null \
			else GameSession.session.fit_ink(footprint, middle.origin, normal, row.id, countries, row.group)
		for i in poses.size():
			var transform := poses[i]
			var pos := middle.origin+(Vector2(transform.origin.x,transform.origin.z)-middle.origin)*fit.z+Vector2(fit.x,fit.y)
			var altitude: float = GameSession.relief.altitude(Vector2(fposmod(pos.x,GameSession.relief.dimensions.x),pos.y))
			transform.basis = transform.basis.scaled(Vector3.ONE*fit.z)
			transform.origin = Vector3(pos.x,altitude+.04,pos.y)
			var c := chars[i]
			if not letters.has(c):
				letters[c] = []
			letters[c].append([transform,row.id])


static func batches_for(letters: Dictionary, glyphs: Dictionary) -> Array[MultiMesh]:
	var batches: Array[MultiMesh] = []
	for c: String in letters:
		var batch := MultiMesh.new()
		batch.transform_format = MultiMesh.TRANSFORM_3D
		batch.use_custom_data = true
		batch.mesh = glyphs[c]
		batch.instance_count = letters[c].size()
		var i := 0
		for item: Array in letters[c]:
			batch.set_instance_transform(i,item[0])
			batch.set_instance_custom_data(i,Color(float(item[1]),float(batch.mesh.has_meta("atlas_ink")),0,1))
			i += 1
		batches.append(batch)
	return batches


func bind_surface() -> void:
	var stands: Array[Node] = []
	stands.assign(_stands.filter(is_instance_valid))
	UiListController.retire_rows(stands)
	_stands.clear()
	_active = [{}, {}, {}, {}, {}, {}]
	_coverage = [Rect2(), Rect2(), Rect2(), Rect2(), Rect2(), Rect2()]
	_tiles = [{}, {}, {}]
	_bins = [{}, {}, {}]
	_waiting = [{}, {}, {}, {}, {}, {}]
	_parked = [{}, {}, {}, {}, {}, {}]
	_trade_count = 0
	_trade_ready = false
	_province_mix = -1.
	_levels.clear()
	_materials.clear()
	if view._relief == null or view._frontend_framed:
		return
	if not GameSession.territory_changed.is_connected(_refresh_country_knowledge):
		GameSession.territory_changed.connect(_refresh_country_knowledge)
	var ink_shader := INK
	var source: String = GameSession.assets.load_eu4_map_ink_effect(GameSession.game_directory).get("map_name", "")
	if not source.is_empty():
		var code := FX.inject_slot(INK.code, "SOURCE_MAP_NAME", "// EU4_MAP_NAME_PROGRAM", source)
		ink_shader = FX.candidate(code, Shader.MODE_SPATIAL, "map glyph",
			{"font_page": FX.SAMPLER_2D, "province_ids": FX.SAMPLER_2D, "clouds": FX.SAMPLER_2D,
			"label_camera": TYPE_VECTOR3, "fog_texture_fraction": TYPE_VECTOR2}, INK)
	_source_shader = ink_shader != INK
	var map_size := view.map_sprite.texture.get_size()
	var clouds: Texture2D = GameSession.renderer.get_surface_details().get("clouds")
	for parent: Node in [view.map_viewport,view._neighbor]:
		var stand := Node3D.new()
		parent.add_child(stand)
		_stands.append(stand)
		for level in LEVEL_COUNT:
			var group := Node3D.new()
			stand.add_child(group)
			_levels.append(group)
	for level in LEVEL_COUNT:
		var mat := ShaderMaterial.new()
		mat.shader = ink_shader
		mat.render_priority = 3
		mat.set_shader_parameter("countries", level != PROVINCE)
		mat.set_shader_parameter("font_page",GameSession.map_font_atlas)
		if GameSession.cartographic_font is FontFile:
			mat.set_shader_parameter("units_per_texel",float(FACE)/GameSession.cartographic_font.fixed_size)
		mat.set_shader_parameter("dimensions",map_size)
		if _source_shader:
			mat.set_shader_parameter("province_ids", GameSession.renderer.get_map_texture())
			mat.set_shader_parameter("terrain_map_size", map_size)
			mat.set_shader_parameter("wrap_horizontal", true)
			mat.set_shader_parameter("clouds", clouds)
			mat.set_shader_parameter("fog_texture_fraction", map_size / Vector2(nearest_po2(int(map_size.x)), nearest_po2(int(map_size.y))))
		if level == PROVINCE:
			mat.set_shader_parameter("province_name_distance", view.graphics_defines.get("province_name_distance", 500.0))
		_materials.append(mat)
	rebuild(0)


func set_player_view(lookup: Texture2D, exploration_changed: bool) -> void:
	_player_fog = lookup != null
	# 贸易分区是固定地理，和原版一样在未探索的羊皮纸上也标出名称。
	if not _materials.is_empty():
		for level in [COUNTRY, PROVINCE]:
			var mat := _materials[level]
			mat.set_shader_parameter("player_fog", _player_fog)
			mat.set_shader_parameter("player_visibility", lookup)
			if _source_shader:
				mat.set_shader_parameter("war_fog_levels", view._war_fade.texture)
				mat.set_shader_parameter("war_fog_phase", view._war_fade.phase)
	if _source_shader and _player_fog and view._war_fade.phase < 1.:
		set_process(true)
	if exploration_changed:
		_refresh_country_knowledge()
	_coverage.fill(Rect2())
	camera_changed()


func _refresh_country_knowledge() -> void:
	if _materials.is_empty():
		return
	var known_lookup: ImageTexture
	if _player_fog:
		var known: PackedByteArray = GameSession.session.get_known_country_labels()
		var height := ceili(known.size()/256.0)
		if height > 0:
			known.resize(256*height)
			var image := Image.create_from_data(256,height,false,Image.FORMAT_R8,known)
			if _known_lookup == null or _known_lookup.get_height() != height:
				_known_lookup = ImageTexture.create_from_image(image)
			else:
				_known_lookup.update(image)
			known_lookup = _known_lookup
	_materials[COUNTRY].set_shader_parameter("known_country_labels", known_lookup)


## 每行只属于一个分块。剔除范围取自整条曲线，跨块长国名不会在块边突然消失。
static func index_tiles(rows: Array) -> Dictionary:
	var tiles := {}
	for row: Dictionary in rows:
		var points: PackedVector2Array = row.spine
		var bounds := Rect2(points[0],Vector2.ZERO)
		for p in points:
			bounds = bounds.expand(p)
		var key := Vector2i((bounds.get_center()/TILE).floor())
		bounds = bounds.grow(float(row.height)*2.25 + bounds.size.length()*.19 + 2.)
		if not tiles.has(key):
			tiles[key] = {"bounds":bounds,"rows":[]}
		else:
			tiles[key].bounds = tiles[key].bounds.merge(bounds)
		tiles[key].rows.append(row)
	return tiles


func rebuild(level: int) -> void:
	if _levels.is_empty():
		return
	_rebuild_level(level, GameSession.ink_tiles[level])
	var other := 1 - level
	# 换地图时两层瓦片一起替换，省名要等后台排版完成后才会单独发布。
	if not is_same(_tiles[other], GameSession.ink_tiles[other]):
		_rebuild_level(other, GameSession.ink_tiles[other])
	_opening_country = level == COUNTRY
	camera_changed()
	_opening_country = false


func _rebuild_level(level: int, tiles: Dictionary) -> void:
	var bins := {}
	if level == PROVINCE:
		_materials[PROVINCE].set_shader_parameter("province_label_bounds", province_label_bounds(tiles))
	for owner in tiles:
		var bounds: Rect2 = tiles[owner].bounds
		for y in range(floori(bounds.position.y/TILE),floori(bounds.end.y/TILE)+1):
			for x in range(floori(bounds.position.x/TILE),floori(bounds.end.x/TILE)+1):
				var cell := Vector2i(x,y)
				if not bins.has(cell): bins[cell] = []
				bins[cell].append(owner)
	var previous := _tiles[level]
	_tiles[level] = tiles
	_bins[level] = bins
	for index in [level, level+LEVEL_COUNT]:
		var retired: Array[Node] = []
		retired.assign(_parked[index].values())
		for key: Vector2i in _active[index].keys():
			var stand: Node3D = _active[index][key]
			# 领土变化后仍要重新贴地。文字和路径未变的块沿用至新批次就绪，避免整屏闪空。
			if level == COUNTRY and view._draw_armies and tiles.has(key) and previous[key].rows == tiles[key].rows:
				stand.set_meta("pending_refit", true)
			else:
				_active[index].erase(key)
				retired.append(stand)
		UiListController.retire_rows(retired)
		_parked[index] = {}
		_waiting[index] = {}
		_coverage[index] = Rect2()


## 按省编号上传每行所属的地块范围；同一瓦片里的不同名称各自判定距离。
static func province_label_bounds(tiles: Dictionary) -> ImageTexture:
	var data := PackedFloat32Array()
	for tile: Dictionary in tiles.values():
		for row: Dictionary in tile.rows:
			var at := int(row.id)*4
			if at+4 > data.size():
				data.resize((at/1024+1)*1024)
			var bounds: Vector4 = row.bounds
			data[at] = bounds.x
			data[at+1] = bounds.y
			data[at+2] = bounds.z
			data[at+3] = bounds.w
	if data.is_empty():
		return null
	var image := Image.create_from_data(256,data.size()/1024,false,Image.FORMAT_RGBAF,data.to_byte_array())
	return ImageTexture.create_from_image(image)


func _mount(index: int, key: Vector2i, tile: Dictionary) -> void:
	if _active[index].has(key):
		_active[index][key].free()
	var stand: Node3D = _parked[index].get(key)
	if stand != null:
		_parked[index].erase(key)
		stand.show()
	else:
		stand = Node3D.new()
		_levels[index].add_child(stand)
		for batch: MultiMesh in tile.batches:
			var mesh := MultiMeshInstance3D.new()
			mesh.multimesh = batch
			mesh.material_override = _materials[index%LEVEL_COUNT]
			mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			mesh.extra_cull_margin = 50.
			stand.add_child(mesh)
	_active[index][key] = stand


func _show_tiles(index: int, level: int, rect: Rect2) -> void:
	var tiles: Dictionary = _tiles[level]
	var wanted := {}
	var bins: Dictionary = _bins[level]
	for y in range(floori(rect.position.y/TILE),floori(rect.end.y/TILE)+1):
		for x in range(floori(rect.position.x/TILE),floori(rect.end.x/TILE)+1):
			for key: Vector2i in bins.get(Vector2i(x,y),[]):
				if rect.intersects(tiles[key].bounds): wanted[key] = true
	var retired: Array[Node] = []
	for key in _active[index].keys():
		if wanted.has(key): continue
		var node: Node3D = _active[index][key]
		node.hide()
		_active[index].erase(key)
		if node.has_meta("pending_refit"):
			retired.append(node)
		else:
			_parked[index][key] = node
	UiListController.retire_rows(retired)
	if _parked[index].size() > 8:
		set_process(true)
	_waiting[index].clear()
	for key in wanted:
		if _active[index].has(key):
			if _active[index][key].has_meta("pending_refit"):
				_waiting[index][key] = true
				set_process(true)
			continue
		var tile: Dictionary = tiles[key]
		if level == PROVINCE and not view.visibility_states.is_empty() and not tile.rows.any(func(row: Dictionary): return view.province_visibility(int(row.id)) != 0):
			continue
		# 字形已缓存时，首次创建整块的绘制节点仍需走分帧队列。
		if not _parked[index].has(key) and not (level == COUNTRY and _opening_country):
			_waiting[index][key] = true
			set_process(true)
			continue
		if not tile.has("batches"):
			var letters: Dictionary = tile.get("letters",{})
			var remaining: Array = tile.rows.slice(tile.cursor) if tile.has("cursor") else tile.rows
			typeset(remaining,GameSession.cartographic_font,GameSession._glyphs,true,letters)
			tile.batches = batches_for(letters,GameSession._glyphs)
			tile.erase("letters")
			tile.erase("cursor")
		_mount(index,key,tile)


func show_opening_countries() -> void:
	_opening_country = true
	if not _levels.is_empty():
		_coverage[COUNTRY] = Rect2()
		_coverage[COUNTRY+LEVEL_COUNT] = Rect2()
	camera_changed()
	_opening_country = false


## 移图时地名和国名均逐行排版；跨经线副本共享进度，开局与换剧本的当屏国名即时显示。
func _process(delta: float) -> void:
	if _levels.is_empty():
		set_process(false)
		return
	if _source_shader and _player_fog:
		for level in [COUNTRY, PROVINCE]:
			_materials[level].set_shader_parameter("war_fog_phase", view._war_fade.phase)
	if view.surface_trade and not _trade_ready:
		var rows: Variant = view._renderer.poll_trade_labels()
		if rows != null:
			_trade_ready = true
			_trade_count = rows.size()
			_rebuild_level(TRADE, index_tiles(rows))
			camera_changed()
	if view._draw_armies and _province_mix != _target_province_mix:
		_province_mix = step_detail_fade(_province_mix,_target_province_mix,delta)
		camera_changed()
	var deadline := Time.get_ticks_usec()+1500
	for index in [COUNTRY, COUNTRY+LEVEL_COUNT, TRADE, TRADE+LEVEL_COUNT, PROVINCE, PROVINCE+LEVEL_COUNT]:
		var level: int = index%LEVEL_COUNT
		for key in _waiting[index].keys():
			var tile: Dictionary = _tiles[level][key]
			if not tile.has("batches"):
				if not tile.has("letters"):
					tile.letters = {}
					tile.cursor = 0
				while tile.cursor < tile.rows.size():
					typeset([tile.rows[tile.cursor]], GameSession.cartographic_font, GameSession._glyphs,
						level != PROVINCE, tile.letters, view._renderer if level == TRADE else null)
					tile.cursor += 1
					if Time.get_ticks_usec() >= deadline: return
				tile.batches = batches_for(tile.letters,GameSession._glyphs)
				tile.erase("letters")
				tile.erase("cursor")
			_mount(index,key,tile)
			_waiting[index].erase(key)
			if Time.get_ticks_usec() >= deadline: return
	# 镜头跳转会同时移出多块文字。先补可见块，再用剩余时间回收旧节点。
	for parked: Dictionary in _parked:
		if parked.size() <= 8: continue
		var retired: Array[Node] = []
		for key: Vector2i in parked.keys():
			retired.append(parked[key])
			parked.erase(key)
			if retired.size() < 4 and parked.size() > 8: continue
			UiListController.retire_rows(retired)
			retired.clear()
			if Time.get_ticks_usec() >= deadline: return
			if parked.size() <= 8: break
	set_process((view._draw_armies and _province_mix != _target_province_mix) \
		or (_source_shader and _player_fog and view._war_fade.phase < 1.) \
		or (view.surface_trade and not _trade_ready))


## 按帧时间推进两层的共同过渡；镜头反向经过阈值时从当前透明度折返。
static func step_detail_fade(current: float, target: float, delta: float) -> float:
	return move_toward(current,target,minf(delta,MAX_FADE_STEP))


func camera_changed() -> void:
	if _levels.is_empty():
		return
	var extent := Vector2(view.map_viewport.size) / view.camera.zoom
	var span := extent.y
	var near: float
	var far: float
	if view._draw_armies:
		var cutoff: float = view.graphics_defines.get("detailed_cutoff", 400.0)
		_target_province_mix = float(CAMERA_MOTION.height_for_span(span) <= cutoff)
		if _province_mix < 0.:
			_province_mix = _target_province_mix
		elif _province_mix != _target_province_mix:
			set_process(true)
		near = _province_mix
		far = 1. - _province_mix
		_materials[PROVINCE].set_shader_parameter("label_eye", view.camera.position + Vector2(0.,30.))
	else:
		# 选国书签仍显示国名；继续推进才过渡到省名。
		near = 1. - smoothstep(255., 310., span * 1.65)
		far = smoothstep(285., 365., span * 1.65)
	_materials[PROVINCE].set_shader_parameter("limit_province_distance", view._draw_armies)
	var map_ink_visible := not view._frontend_framed
	var far_level := TRADE if view.surface_trade else COUNTRY
	if map_ink_visible and far_level == TRADE and not _trade_ready:
		set_process(true)
	extent.y /= cos(view._pitch)
	var rect := Rect2(view.camera.position - extent*.5, extent)
	rect.size.y += 49.*tan(view._pitch)
	for level in LEVEL_COUNT:
		var opacity := near if level == PROVINCE else (far if level == far_level else 0.)
		if _source_shader:
			_materials[level].set_shader_parameter("label_camera", Vector3(view.camera.position.x, CAMERA_MOTION.height_for_span(span), view.camera.position.y + 30.))
			_materials[level].set_shader_parameter("war_fog_weight", smoothstep(4., 8.5, view.zoom_level) if _player_fog and level != TRADE else 0.)
		_materials[level].set_shader_parameter("incline",tan(view._pitch))
		_materials[level].set_shader_parameter("opacity", opacity)
		for i in [level, level+LEVEL_COUNT]:
			var visible_now: bool = map_ink_visible and opacity > .001 and (i < LEVEL_COUNT or view._neighbor.visible)
			if visible_now:
				var local_rect := rect
				if i >= LEVEL_COUNT: local_rect.position.x -= view._neighbor.position.x
				if not _levels[i].visible or not _coverage[i].encloses(local_rect):
					_coverage[i] = local_rect.grow(clampf(extent.x*.08,6.,48.))
					_show_tiles(i,level,_coverage[i])
			else:
				_waiting[i].clear()
			_levels[i].visible = visible_now
	shown = 0
	if map_ink_visible:
		if near >= .5:
			shown = GameSession.ink_counts[PROVINCE]
		else:
			shown = _trade_count if far_level == TRADE else GameSession.ink_counts[COUNTRY]
