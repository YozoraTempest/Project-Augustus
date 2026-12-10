# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

var root: String
var textures := {}
var materials := {}


func _init(directory: String) -> void:
	root = directory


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
	var key := [folder,record.diff,normal_name,spec_name,record.has("ta"),pack,shader,pdx_building,snow_surface]
	if not materials.has(key):
		var mat := ShaderMaterial.new()
		mat.shader = shader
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
