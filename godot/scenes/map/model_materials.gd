# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const MODEL_FX := preload("res://scenes/map/model_fx.gd")

var root: String
var textures := {}
var materials := {}
var programs: Dictionary


func _init(directory: String) -> void:
	root = directory
	programs = MODEL_FX.programs(root,GameSession.assets)


## 从模型目录、同一 DLC 或原版公共目录取原生 DDS，保留作者提供的 mip 链。
func _texture(folder: String, name: String, pack: ZIPReader) -> Texture2D:
	var path := folder.path_join(name)
	var key := [path,pack]
	if not textures.has(key):
		var bytes := PackedByteArray()
		if pack != null and pack.file_exists(path,false):
			bytes = pack.read_file(path,false)
		else:
			for candidate: String in [path,"gfx/models/Buildings/Western".path_join(name),"gfx/models".path_join(name)]:
				bytes = GameSession.assets.read_content_bytes(root, candidate)
				if not bytes.is_empty():
					break
		var image := Image.new()
		var texture: Texture2D
		if not bytes.is_empty() and image.load_dds_from_buffer(bytes) == OK:
			if not image.has_mipmaps() and maxi(image.get_width(),image.get_height()) > 1:
				if image.is_compressed():
					image.decompress()
				image.generate_mipmaps()
			texture = ImageTexture.create_from_image(image)
		textures[key] = texture
	return textures[key]


func for_surface(folder: String, record: Dictionary, pack: ZIPReader, pdx_building: bool, shader: Shader = preload("res://scenes/map/settlement.gdshader")) -> ShaderMaterial:
	var normal_name := str(record.get("normal_map",""))
	var spec_name := str(record.get("spec",""))
	var snow_surface: bool = pdx_building and record.get("shader","") in ["PdxMeshSnow","PdxMeshSnowSkinned"]
	var effect := MODEL_FX.mesh_effect(programs,record.get("shader",""),record.get("skinned",false))
	var key := [folder,record.diff,normal_name,spec_name,record.has("ta"),pack,shader,pdx_building,record.get("shader","")]
	if not materials.has(key):
		var mat := ShaderMaterial.new()
		mat.shader = MODEL_FX.with_mesh(shader,effect)
		if not effect.is_empty():
			mat.set_shader_parameter("pdx_light_direction",programs.light_direction)
			mat.set_shader_parameter("building_diffuse_map",_texture(folder,record.diff,pack))
		mat.set_meta("pdx_effect",effect)
		mat.set_shader_parameter("pdx_building",pdx_building)
		mat.set_shader_parameter("snow_surface",snow_surface)
		mat.set_shader_parameter("building_diffuse_map" if pdx_building else "diffuse_map",_texture(folder,record.diff,pack))
		if not normal_name.is_empty() and normal_name.to_lower() != "nonormal.dds" and record.has("ta"):
			var n := _texture(folder,normal_name,pack)
			mat.set_shader_parameter("has_detail_normal",n != null)
			mat.set_shader_parameter("surface_normal",n)
		if not spec_name.is_empty() and spec_name.to_lower() != "nospec.dds":
			var spec := _texture(folder,spec_name,pack)
			mat.set_shader_parameter("has_spec",spec != null)
			mat.set_shader_parameter("surface_spec",spec)
		mat.set_shader_parameter("gilt",str(record.diff).to_lower().begins_with("frame_metal"))
		materials[key] = mat
	return materials[key]


func for_selection(folder: String, record: Dictionary) -> ShaderMaterial:
	var effect := MODEL_FX.mesh_effect(programs,record.get("shader",""),record.get("skinned",false))
	if effect.is_empty():
		return null
	var diffuse := _texture(folder,record.get("diff",""),null)
	var normal := _texture(folder,record.get("normal_map",""),null)
	var specular := _texture(folder,record.get("spec",""),null)
	if diffuse == null or normal == null or specular == null:
		return null
	var mat := ShaderMaterial.new()
	mat.shader = MODEL_FX.with_mesh(preload("res://scenes/map/army_ring_source.gdshader"),effect)
	mat.set_shader_parameter("pdx_light_direction",programs.light_direction)
	mat.set_shader_parameter("selection_diffuse",diffuse)
	mat.set_shader_parameter("selection_normal",normal)
	mat.set_shader_parameter("selection_spec",specular)
	mat.render_priority = 6
	return mat
