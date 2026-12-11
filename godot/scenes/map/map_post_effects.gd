# SPDX-License-Identifier: GPL-3.0-only
extends TextureRect

const POST_OPTIONS := "Paradox Interactive/Europa Universalis IV/settings.txt"
const PALETTE := {
	"SeasonHSVNorth": "hsv_north", "SeasonHSVCenter": "hsv_center", "SeasonHSVSouth": "hsv_south",
	"SeasonColorBalanceNorth": "balance_north", "SeasonColorBalanceCenter": "balance_center",
	"SeasonColorBalanceSouth": "balance_south",
}

var _scene: SubViewport
var _restore: SubViewport
var _downsample: SubViewport
var _bloom: SubViewport
var _passes := {}
var _scene_source: ViewportTexture
var _extension_programs: Array[Dictionary]
var _extensions: Array[Dictionary] = []
var source_available := false


## 显示用的画布只承接地图视口输出；兵牌和 HUD 留在宿主画布。
func bind(scene: SubViewport, programs: Dictionary, enabled: bool, bloom_enabled: bool,
		extensions: Array[Dictionary] = []) -> void:
	_scene = scene
	_scene_source = _scene.get_texture()
	_extension_programs = extensions
	source_available = programs.has("Restore")
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR
	use_parent_material = true
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	for stage: String in programs:
		if stage in ["downsample", "bloom", "Restore", "RestoreBloom"]:
			_passes[stage] = material_for(programs[stage])
	set_effects(enabled, bloom_enabled)
	_scene.size_changed.connect(_resize)


static func material_for(code: String) -> ShaderMaterial:
	var shader := Shader.new()
	shader.code = code
	var effect := ShaderMaterial.new()
	effect.shader = shader
	return effect


static func target_for(parent: Node, stage: String, effect: ShaderMaterial) -> SubViewport:
	var target := SubViewport.new()
	target.name = stage
	target.disable_3d = true
	target.size = Vector2i(2, 2)
	target.render_target_update_mode = SubViewport.UPDATE_DISABLED
	parent.add_child(target)
	var pass_rect := ColorRect.new()
	pass_rect.material = effect
	pass_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	target.add_child(pass_rect)
	pass_rect.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	return target


## Bloom 关闭时扩展仍可接收 Restore；后处理关闭时直接展示原地图。
func set_effects(enabled: bool, bloom_enabled: bool) -> void:
	var restore_enabled := source_available and enabled
	var run_bloom := restore_enabled and bloom_enabled and _passes.has_all(["downsample", "bloom", "RestoreBloom"])
	if restore_enabled and _restore == null:
		_restore = target_for(self, "RestoreScene", _passes.Restore)
		for stage in ["Restore", "RestoreBloom"]:
			if _passes.has(stage):
				_passes[stage].set_shader_parameter("MainScene", _scene_source)
	if run_bloom and _bloom == null:
		_bloom = target_for(_restore, "Bloom", _passes.bloom)
		_downsample = target_for(_bloom, "Downsample", _passes.downsample)
		_passes.downsample.set_shader_parameter("MainScene", _scene_source)
		_passes.bloom.set_shader_parameter("Specular", _downsample.get_texture())
		_passes.RestoreBloom.set_shader_parameter("RestoreBloom", _bloom.get_texture())
	if restore_enabled:
		_restore.get_child(0).material = _passes.RestoreBloom if run_bloom else _passes.Restore
	_update_target(_downsample, run_bloom)
	_update_target(_bloom, run_bloom)
	_update_target(_restore, restore_enabled)
	if enabled:
		_create_extensions()
	var consumer := get_viewport()
	for i in range(_extensions.size() - 1, -1, -1):
		var target: SubViewport = _extensions[i].target
		_update_target(target, enabled)
		if enabled:
			RenderingServer.viewport_set_parent_viewport(target.get_viewport_rid(), consumer.get_viewport_rid())
			consumer = target
	var output := _scene_source
	if restore_enabled:
		RenderingServer.viewport_set_parent_viewport(_restore.get_viewport_rid(), consumer.get_viewport_rid())
		consumer = _downsample if run_bloom else _restore
		output = _restore.get_texture()
	RenderingServer.viewport_set_parent_viewport(_scene.get_viewport_rid(), consumer.get_viewport_rid())
	if enabled:
		for extension: Dictionary in _extensions:
			var effect: ShaderMaterial = extension.material
			effect.set_shader_parameter(extension.sampler, _scene_source if extension.input == "scene" else output)
			output = extension.target.get_texture()
	visible = output != _scene_source
	texture = output if visible else null
	_resize()


func _create_extensions() -> void:
	for program: Dictionary in _extension_programs:
		var effect := material_for(program.code)
		var uniform_list := effect.shader.get_shader_uniform_list()
		if not uniform_list.any(func(uniform: Dictionary) -> bool: return uniform.name == program.sampler):
			push_warning("地图后处理扩展 %s：无法绑定场景颜色采样器 %s" % [program.source, program.sampler])
			continue
		var target := target_for(self, "MapPostPass%d" % _extensions.size(), effect)
		_extensions.append({"source": program.source, "target": target, "material": effect,
			"sampler": program.sampler, "input": program.input})
	_extension_programs = []


func _resize() -> void:
	var extent := _scene.size
	# EU4 1.37.5.0 的 0x10A697A、0x10A69B2 将两个方向各除以二。
	var half := (extent / 2).max(Vector2i(2, 2))
	if _restore != null:
		_restore.size = extent.max(Vector2i(2, 2))
	for extension: Dictionary in _extensions:
		extension.target.size = extent.max(Vector2i(2, 2))
	if _bloom != null:
		_bloom.size = half
		_downsample.size = half
	for effect: ShaderMaterial in _passes.values():
		effect.set_shader_parameter("vBloomSize", Vector2(half))
		# 0x10A642B → 0x10A64B3 将 Axis 设为 1；Restore 再用同一常量缓冲。
		effect.set_shader_parameter("vWindowSize_Axis", Vector4(extent.x, extent.y, 1.0, 0.0))


func set_palette(values: Dictionary) -> void:
	for stage in ["Restore", "RestoreBloom"]:
		if not _passes.has(stage):
			continue
		for name: String in PALETTE:
			var neutral := Vector3(0.0, 1.0, 1.0) if name.begins_with("SeasonHSV") else Vector3.ONE
			_passes[stage].set_shader_parameter(name, values.get(PALETTE[name], neutral))


func set_latitude(north_edge: float, south_edge: float) -> void:
	var corners := Vector4(north_edge, north_edge, south_edge, south_edge)
	for stage in ["Restore", "RestoreBloom"]:
		if _passes.has(stage):
			_passes[stage].set_shader_parameter("Season", corners)


static func stock_options() -> Dictionary:
	var location := OS.get_system_dir(OS.SYSTEM_DIR_DOCUMENTS).path_join(POST_OPTIONS)
	var source := FileAccess.get_file_as_string(location)
	var result := {"draw_postfx": true, "draw_bloom": true, "draw_shadows": true}
	var settings := source.find("mapRenderingOptions")
	if settings < 0:
		return result
	var start := source.find("{", settings)
	var finish := source.find("}", start + 1)
	if start < 0 or finish < 0:
		return result
	for line in source.substr(start + 1, finish - start - 1).split("\n"):
		var pair := line.get_slice("#", 0).split("=", true, 1)
		if pair.size() == 2 and result.has(pair[0].strip_edges()):
			result[pair[0].strip_edges()] = pair[1].strip_edges() == "yes"
	return result


static func _update_target(target: SubViewport, enabled: bool) -> void:
	if target != null:
		target.render_target_update_mode = SubViewport.UPDATE_WHEN_PARENT_VISIBLE if enabled else SubViewport.UPDATE_DISABLED
