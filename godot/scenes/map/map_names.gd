# SPDX-License-Identifier: GPL-3.0-only
extends Control

const TILE := 192.0
const FACE := 100
const INK := preload("res://scenes/map/map_ink.gdshader")
var view: ProvinceMapView
var shown := 0
var _stands := []
var _levels: Array[Node3D] = []
var _materials: Array[ShaderMaterial] = []
var _active := [{}, {}, {}, {}]
var _coverage := [Rect2(),Rect2(),Rect2(),Rect2()]
var _bins := [{},{}]
var _parked := [{},{},{},{}]
var _waiting := [{},{},{},{}]
var _opening_country := false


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
static func typeset(rows: Array, font: Font, glyphs: Dictionary, countries: bool, letters: Dictionary) -> void:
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
			var face := font if font.has_char(code) else GameSession._map_fallback
			var advance := face.get_char_size(code,FACE).x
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
		var fit := GameSession.session.fit_ink(footprint,middle.origin,middle.y*float(row.height),row.id,countries,row.group)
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
	for stand: Node3D in _stands:
		if is_instance_valid(stand):
			stand.free()
	_stands.clear()
	_active = [{}, {}, {}, {}]
	_coverage = [Rect2(),Rect2(),Rect2(),Rect2()]
	_bins = [{},{}]
	_waiting = [{},{},{},{}]
	_parked = [{},{},{},{}]
	_levels.clear()
	_materials.clear()
	if view._relief == null or view._frontend_framed:
		return
	for parent: Node in [view.map_viewport,view._neighbor]:
		var stand := Node3D.new()
		parent.add_child(stand)
		_stands.append(stand)
		for level in 2:
			var group := Node3D.new()
			stand.add_child(group)
			_levels.append(group)
	for level in 2:
		var mat := ShaderMaterial.new()
		mat.shader = INK
		mat.render_priority = 3
		mat.set_shader_parameter("countries",level == 0)
		mat.set_shader_parameter("font_page",GameSession.map_font_atlas)
		if GameSession.cartographic_font is FontFile:
			mat.set_shader_parameter("units_per_texel",float(FACE)/GameSession.cartographic_font.fixed_size)
		mat.set_shader_parameter("dimensions",view.map_sprite.texture.get_size())
		mat.set_shader_parameter("province_ids",GameSession.renderer.get_map_texture())
		mat.set_shader_parameter("surface_kind",GameSession.renderer.get_political_texture())
		mat.set_shader_parameter("owners",GameSession.renderer.get_owner_texture())
		_materials.append(mat)
	set_preview()
	rebuild(0)
	rebuild(1)


func set_preview() -> void:
	for mat in _materials:
		GameSession.apply_preview(mat)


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
	var bins := {}
	var tiles: Dictionary = GameSession.ink_tiles[level]
	for owner in tiles:
		var bounds: Rect2 = tiles[owner].bounds
		for y in range(floori(bounds.position.y/TILE),floori(bounds.end.y/TILE)+1):
			for x in range(floori(bounds.position.x/TILE),floori(bounds.end.x/TILE)+1):
				var cell := Vector2i(x,y)
				if not bins.has(cell): bins[cell] = []
				bins[cell].append(owner)
	_bins[level] = bins
	for index in [level,level+2]:
		for node in _active[index].values(): node.free()
		for node in _parked[index].values(): node.free()
		_active[index] = {}
		_parked[index] = {}
		_waiting[index] = {}
		_coverage[index] = Rect2()
	_opening_country = level == 0
	camera_changed()
	_opening_country = false


func _mount(index: int, key: Vector2i, tile: Dictionary) -> void:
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
			mesh.material_override = _materials[index%2]
			mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			mesh.extra_cull_margin = 50.
			stand.add_child(mesh)
	_active[index][key] = stand


func _show_tiles(index: int, level: int, rect: Rect2) -> void:
	var tiles: Dictionary = GameSession.ink_tiles[level]
	var wanted := {}
	var bins: Dictionary = _bins[level]
	for y in range(floori(rect.position.y/TILE),floori(rect.end.y/TILE)+1):
		for x in range(floori(rect.position.x/TILE),floori(rect.end.x/TILE)+1):
			for key: Vector2i in bins.get(Vector2i(x,y),[]):
				if rect.intersects(tiles[key].bounds): wanted[key] = true
	for key in _active[index].keys():
		if wanted.has(key): continue
		var node: Node3D = _active[index][key]
		node.hide()
		_active[index].erase(key)
		_parked[index][key] = node
	while _parked[index].size()>8:
		var oldest: Vector2i = _parked[index].keys()[0]
		_parked[index][oldest].free()
		_parked[index].erase(oldest)
	_waiting[index].clear()
	for key in wanted:
		if _active[index].has(key): continue
		var tile: Dictionary = tiles[key]
		if not tile.has("batches"):
			if level == 1 or not _opening_country:
				_waiting[index][key] = true
				set_process(true)
				continue
			var letters: Dictionary = tile.get("letters",{})
			var remaining: Array = tile.rows.slice(tile.cursor) if tile.has("cursor") else tile.rows
			typeset(remaining,GameSession.cartographic_font,GameSession._glyphs,true,letters)
			tile.batches = batches_for(letters,GameSession._glyphs)
			tile.erase("letters")
			tile.erase("cursor")
		_mount(index,key,tile)


func show_opening_countries() -> void:
	_opening_country = true
	_coverage[0] = Rect2()
	_coverage[2] = Rect2()
	camera_changed()
	_opening_country = false


## 移图时地名和国名均逐行排版；跨经线副本共享进度，开局与换剧本的当屏国名即时显示。
func _process(_delta: float) -> void:
	var deadline := Time.get_ticks_usec()+1500
	for index in [0,2,1,3]:
		var level: int = index%2
		for key in _waiting[index].keys():
			var tile: Dictionary = GameSession.ink_tiles[level][key]
			if not tile.has("batches"):
				if not tile.has("letters"):
					tile.letters = {}
					tile.cursor = 0
				while tile.cursor < tile.rows.size():
					typeset([tile.rows[tile.cursor]],GameSession.cartographic_font,GameSession._glyphs,level==0,tile.letters)
					tile.cursor += 1
					if Time.get_ticks_usec() >= deadline: return
				tile.batches = batches_for(tile.letters,GameSession._glyphs)
				tile.erase("letters")
				tile.erase("cursor")
			_mount(index,key,tile)
			_waiting[index].erase(key)
			if Time.get_ticks_usec() >= deadline: return
	set_process(false)


func camera_changed() -> void:
	if _levels.is_empty():
		return
	var extent := Vector2(view.map_viewport.size) / view.camera.zoom
	var span := extent.y
	# 选国时书签默认聚焦到省份；保留国名，继续推近才过渡到省名。
	var lod_span := span * (1.65 if not view._draw_armies else 1.0)
	var near := 1. - smoothstep(255., 310., lod_span)
	var flat := view.projection == MapMode.ViewType.FLAT and not view._frontend_framed
	extent.y /= cos(view._pitch)
	var rect := Rect2(view.camera.position - extent*.5, extent)
	rect.size.y += 49.*tan(view._pitch)
	for level in 2:
		var opacity := near if level == 1 else smoothstep(285., 365., lod_span)
		_materials[level].set_shader_parameter("visible_span",span)
		_materials[level].set_shader_parameter("incline",tan(view._pitch))
		_materials[level].set_shader_parameter("opacity", opacity)
		for i in [level,level+2]:
			var visible_now: bool = flat and opacity > .001 and (i<2 or view._neighbor.visible)
			if visible_now:
				var local_rect := rect
				if i>=2: local_rect.position.x -= view._neighbor.position.x
				if not _levels[i].visible or not _coverage[i].encloses(local_rect):
					_coverage[i] = local_rect.grow(clampf(extent.x*.08,6.,48.))
					_show_tiles(i,level,_coverage[i])
			else:
				_waiting[i].clear()
			_levels[i].visible = visible_now
	shown = GameSession.ink_counts[int(near >= 0.5)] if flat else 0
