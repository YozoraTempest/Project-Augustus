# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const MODEL_FX := preload("res://scenes/map/model_fx.gd")

var root: String
var materials := {}
var programs: Dictionary


func _init(directory: String) -> void:
	root = directory
	programs = MODEL_FX.programs(root,GameSession.assets)


## 从模型目录、同一 DLC 或原版公共目录取原生 DDS，保留作者提供的 mip 链。
func _texture(folder: String, name: String, layer_id: String) -> Texture2D:
	if name.is_empty():
		return null
	return GameSession.assets.load_relative_dds_texture(root, layer_id, folder, name,
		PackedStringArray(["gfx/models/Buildings/Western/" + name, "gfx/models/" + name]))


func for_surface(folder: String, record: Dictionary, layer_id: String, pdx_building: bool, shader: Shader = preload("res://scenes/map/settlement.gdshader")) -> ShaderMaterial:
	var normal_name := str(record.get("normal_map",""))
	var spec_name := str(record.get("spec",""))
	var snow_surface: bool = pdx_building and record.get("shader","") in ["PdxMeshSnow","PdxMeshSnowSkinned"]
	var effect := MODEL_FX.mesh_effect(programs,record.get("shader",""),record.get("skinned",false))
	var key := [GameSession.assets.content_view_id(root),folder,record.diff,normal_name,spec_name,record.has("ta"),layer_id,shader,pdx_building,record.get("shader","")]
	if not materials.has(key):
		var mat := ShaderMaterial.new()
		mat.shader = MODEL_FX.with_mesh(shader,effect)
		if not effect.is_empty():
			mat.set_shader_parameter("pdx_light_direction",programs.light_direction)
			mat.set_shader_parameter("building_diffuse_map",_texture(folder,record.diff,layer_id))
		mat.set_meta("pdx_effect",effect)
		mat.set_shader_parameter("pdx_building",pdx_building)
		mat.set_shader_parameter("snow_surface",snow_surface)
		mat.set_shader_parameter("building_diffuse_map" if pdx_building else "diffuse_map",_texture(folder,record.diff,layer_id))
		if not normal_name.is_empty() and normal_name.to_lower() != "nonormal.dds" and record.has("ta"):
			var n := _texture(folder,normal_name,layer_id)
			mat.set_shader_parameter("has_detail_normal",n != null)
			mat.set_shader_parameter("surface_normal",n)
		if not spec_name.is_empty() and spec_name.to_lower() != "nospec.dds":
			var spec := _texture(folder,spec_name,layer_id)
			mat.set_shader_parameter("has_spec",spec != null)
			mat.set_shader_parameter("surface_spec",spec)
		mat.set_shader_parameter("gilt",str(record.diff).to_lower().begins_with("frame_metal"))
		materials[key] = mat
	return materials[key]


func for_selection(folder: String, record: Dictionary) -> ShaderMaterial:
	var effect := MODEL_FX.mesh_effect(programs,record.get("shader",""),record.get("skinned",false))
	if effect.is_empty():
		return null
	var diffuse := _texture(folder,record.get("diff",""),"")
	var normal := _texture(folder,record.get("normal_map",""),"")
	var specular := _texture(folder,record.get("spec",""),"")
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
