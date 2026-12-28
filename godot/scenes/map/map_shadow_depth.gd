# SPDX-License-Identifier: GPL-3.0-only
## 两台正交光源相机共用一条计算管线。直接读深度，保留原先 HDR 颜色图红通道的精度。
extends CompositorEffect

signal prepared

const USAGE := RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT | RenderingDevice.TEXTURE_USAGE_STORAGE_BIT | RenderingDevice.TEXTURE_USAGE_CAN_COPY_FROM_BIT
const COPY := """#version 450
layout(local_size_x = 16, local_size_y = 16) in;
layout(set = 0, binding = 0) uniform sampler2D view_depth;
layout(r16f, set = 0, binding = 1) uniform restrict writeonly image2D shadow;
void main() {
	ivec2 xy = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(xy, imageSize(shadow)))) return;
	imageStore(shadow, xy, vec4(1.0 - texelFetch(view_depth, xy, 0).r));
}"""

class Layer:
	var texture := Texture2DRD.new()
	var source := RID()
	var bindings := RID()

var _layers: Dictionary[int, Layer] = {}
var _shader := RID()
var _pipeline := RID()
var _sampler := RID()


func prepare(fine: int, coarse: int) -> void:
	effect_callback_type = EFFECT_CALLBACK_TYPE_PRE_TRANSPARENT
	access_resolved_depth = true
	RenderingServer.call_on_render_thread(_prepare.bind([fine, coarse]))


func texture(extent: int) -> Texture2DRD:
	return _layers[extent].texture


func _prepare(extents: Array) -> void:
	var rd := RenderingServer.get_rendering_device()
	if rd == null or not rd.texture_is_format_supported_for_usage(RenderingDevice.DATA_FORMAT_R16_SFLOAT, USAGE):
		return
	var source := RDShaderSource.new()
	source.source_compute = COPY
	var code := rd.shader_compile_spirv_from_source(source)
	if not code.compile_error_compute.is_empty():
		push_warning(code.compile_error_compute)
		return
	_shader = rd.shader_create_from_spirv(code)
	if not _shader.is_valid():
		return
	_pipeline = rd.compute_pipeline_create(_shader)
	_sampler = rd.sampler_create(RDSamplerState.new())
	if not _pipeline.is_valid() or not _sampler.is_valid():
		return
	var format := RDTextureFormat.new()
	format.format = RenderingDevice.DATA_FORMAT_R16_SFLOAT
	format.usage_bits = USAGE
	for extent: int in extents:
		format.width = extent
		format.height = extent
		var storage := rd.texture_create(format, RDTextureView.new())
		if not storage.is_valid():
			return
		var layer := Layer.new()
		layer.texture.texture_rd_rid = storage
		_layers[extent] = layer
	# 两张图都就绪后，主线程才能一次性切换相机和接收材质。
	emit_signal.call_deferred(&"prepared")


func _render_callback(_step: int, data: RenderData) -> void:
	var buffers := data.get_render_scene_buffers() as RenderSceneBuffersRD
	var size := buffers.get_internal_size()
	var layer := _layers[size.x]
	var source := buffers.get_depth_layer(0)
	if layer.source != source:
		var input := RDUniform.new()
		input.uniform_type = RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE
		input.add_id(_sampler)
		input.add_id(source)
		var output := RDUniform.new()
		output.uniform_type = RenderingDevice.UNIFORM_TYPE_IMAGE
		output.binding = 1
		output.add_id(layer.texture.texture_rd_rid)
		layer.bindings = UniformSetCacheRD.get_cache(_shader, 0, [input, output])
		layer.source = source
	var rd := RenderingServer.get_rendering_device()
	var list := rd.compute_list_begin()
	rd.compute_list_bind_compute_pipeline(list, _pipeline)
	rd.compute_list_bind_uniform_set(list, layer.bindings, 0)
	rd.compute_list_dispatch(list, ceili(size.x / 16.0), ceili(size.y / 16.0), 1)
	rd.compute_list_end()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _shader.is_valid():
		RenderingServer.call_on_render_thread(_release.bind(_layers, _shader, _sampler))


static func _release(layers: Dictionary, shader: RID, sampler: RID) -> void:
	var rd := RenderingServer.get_rendering_device()
	rd.free_rid(shader)
	if sampler.is_valid():
		rd.free_rid(sampler)
	for layer: Layer in layers.values():
		var storage := layer.texture.texture_rd_rid
		layer.texture.texture_rd_rid = RID()
		rd.free_rid(storage)
