# SPDX-License-Identifier: GPL-3.0-only
extends Control

const FACE := 48
const INK := preload("res://scenes/map/map_ink.gdshader")
var view: ProvinceMapView
var shown := 0
var _stands := []
var _levels: Array[Node3D] = []
var _materials: Array[ShaderMaterial] = []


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
			var advance := font.get_char_size(c.unicode_at(0),FACE).x
			advances.append(advance)
			total += advance
		if total <= 0. or length < .05:
			continue
		var glyph_scale := minf(length*.92/total, float(row.height)/font.get_height(FACE))
		var gap := minf((length-total*glyph_scale)/maxi(1,value.length()-1),glyph_scale*FACE*.14)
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
			if not glyphs.has(c):
				var mesh := TextMesh.new()
				mesh.font = font
				mesh.font_size = FACE
				mesh.pixel_size = 1.
				mesh.depth = 0.
				mesh.text = c
				glyphs[c] = mesh
			var bounds: AABB = glyphs[c].get_aabb()
			footprint.append(pos)
			for corner: Vector3 in [bounds.position,bounds.position+Vector3.RIGHT*bounds.size.x,bounds.position+Vector3.UP*bounds.size.y]:
				var v := transform*corner
				footprint.append(Vector2(v.x,v.z))
			poses.append(transform)
			chars.append(c)
		var middle := curve.sample_baked_with_rotation(length*.5)
		var fit := GameSession.session.fit_ink(footprint,middle.origin,middle.y*float(row.height),row.id,countries)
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
			batch.set_instance_custom_data(i,Color(float(item[1]),0,0,1))
			i += 1
		batches.append(batch)
	return batches


func bind_surface() -> void:
	for stand: Node3D in _stands:
		if is_instance_valid(stand):
			stand.free()
	_stands.clear()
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
		mat.set_shader_parameter("dimensions",view.map_sprite.texture.get_size())
		mat.set_shader_parameter("province_ids",GameSession.renderer.get_map_texture())
		mat.set_shader_parameter("owners",GameSession.renderer.get_owner_texture())
		_materials.append(mat)
	set_preview()
	rebuild(0)
	rebuild(1)


func set_preview() -> void:
	for mat in _materials:
		GameSession.apply_preview(mat)


func rebuild(level: int) -> void:
	if _levels.is_empty():
		return
	var batches: Array = GameSession.country_ink if level == 0 else GameSession.province_ink
	for index in [level,level+2]:
		var group := _levels[int(index)]
		for old in group.get_children():
			old.free()
		for batch: MultiMesh in batches:
			var mesh := MultiMeshInstance3D.new()
			mesh.multimesh = batch
			mesh.material_override = _materials[level]
			mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			mesh.extra_cull_margin = 60.
			group.add_child(mesh)
	camera_changed()


func camera_changed() -> void:
	if _levels.is_empty():
		return
	var near := view.camera.zoom.x >= 3.8
	var flat := view.projection == MapMode.ViewType.FLAT and not view._frontend_framed
	for i in _levels.size():
		var active := (near if i%2 == 1 else not near) and flat
		if _levels[i].visible != active:
			_levels[i].visible = active
	shown = GameSession.ink_counts[int(near)] if flat else 0
