# SPDX-License-Identifier: GPL-3.0-only
## 需用 Forward+ 和真实绘图设备运行。对比两档阴影，第二档刻意保留一个不满的工作组。
extends SceneTree

const DepthPass := preload("res://scenes/map/map_shadow_depth.gd")
const SIZES := [64, 36]


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	if RenderingServer.get_rendering_device() == null:
		printerr("Run the shadow check with a rendering device")
		quit(1)
		return
	create_timer(10.0).timeout.connect(func(): quit(1))
	var job := DepthPass.new()
	job.prepare(SIZES[0], SIZES[1])
	await job.prepared
	var compositor := Compositor.new()
	compositor.compositor_effects = [job] as Array[CompositorEffect]
	var targets: Array[SubViewport] = []
	for extent: int in SIZES:
		var view := SubViewport.new()
		view.size = Vector2i.ONE * extent
		view.own_world_3d = true
		view.use_hdr_2d = true
		view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
		root.add_child(view)
		targets.append(view)
		var camera := Camera3D.new()
		camera.set_orthogonal(4.0, 0.1, 10.0)
		camera.compositor = compositor
		view.add_child(camera)
		var box := MeshInstance3D.new()
		box.mesh = BoxMesh.new()
		box.position.z = -extent / 16.0
		view.add_child(box)
		var shadows: Node = load("res://scenes/map/map_shadow_effects.gd").new()
		view.add_child(shadows)
		shadows._light_camera = camera
		shadows._attach_depth_copy()
	for frame in 3:
		await RenderingServer.frame_post_draw
	for view in targets:
		var reference := view.get_texture().get_image()
		var output := job.texture(view.size.x).get_image()
		reference.convert(Image.FORMAT_RF)
		output.convert(Image.FORMAT_RF)
		if reference.get_pixel(0, 0).r != 1.0 or reference.get_pixelv(view.size / 2).r >= 1.0 \
				or reference.get_data() != output.get_data():
			printerr("Depth mismatch at ", view.size)
			quit(1)
			return
		view.queue_free()
	print("AUGUSTUS_SHADOW_DEPTH_OK")
	quit(0)
