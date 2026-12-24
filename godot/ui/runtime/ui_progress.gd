# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted


static func attach(meter: TextureRect, cache: UiFontCache) -> TextureProgressBar:
	if meter == null:
		return null
	var sprite := str(meter.get_meta("eu4_sprite"))
	var strip := cache.sprite_info(sprite)
	var bar := TextureProgressBar.new()
	bar.texture_under = cache.texture_from_path(str(strip.get("absolute_path_2", "")))
	bar.texture_progress = cache.texture_from_path(str(strip.get("absolute_path_1", "")))
	var texture := bar.texture_under if bar.texture_under != null else bar.texture_progress
	var native: Vector2 = strip.get("size", texture.get_size() if texture != null else meter.size)
	var rotated := not is_zero_approx(meter.rotation)
	var declared: Vector2 = meter.size if rotated else meter.get_meta("eu4_box", Vector2.ZERO)
	meter.texture = null
	meter.size = Vector2(declared.x if declared.x > 0.0 else native.x,
		declared.y if declared.y > 0.0 else native.y)
	if rotated:
		# Clausewitz rotates the laid-out progress quad around its lower-left corner.
		meter.pivot_offset = Vector2(0.0, meter.size.y)
		meter.rotation = -meter.rotation
	bar.nine_patch_stretch = true
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	meter.add_child(bar)
	bar.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	bind(bar, cache, sprite)
	return bar


static func resolve(cache: UiFontCache, sprite: String, fill: Texture2D, empty: Texture2D) -> Dictionary:
	var effect := cache.backend.load_eu4_progress_effect(sprite)
	if effect.status != "supported":
		return {"status": effect.status}
	if effect.textured and (fill == null or empty == null):
		return {"status": "missing_texture"}
	var shader := cache.progress_shader(effect.shader, sprite)
	if shader == null:
		return {"status": "invalid", "vertical": effect.vertical}
	var material := ShaderMaterial.new()
	material.shader = shader
	material.set_shader_parameter("eu4_fill", fill)
	material.set_shader_parameter("eu4_empty", empty)
	material.set_shader_parameter("eu4_first_color", effect.first_color)
	material.set_shader_parameter("eu4_second_color", effect.second_color)
	return {"status": effect.status, "material": material}


static func bind(bar: TextureProgressBar, cache: UiFontCache, sprite: String) -> void:
	var effect := resolve(cache, sprite, bar.texture_progress, bar.texture_under)
	bar.set_meta("eu4_fx_status", effect.status)
	if effect.get("vertical", false):
		bar.fill_mode = TextureProgressBar.FILL_BOTTOM_TO_TOP
	if effect.status != "supported":
		return
	var material: ShaderMaterial = effect.material
	var paint := ColorRect.new()
	paint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	paint.material = material
	bar.self_modulate.a = 0.0
	bar.add_child(paint)
	paint.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var sync := func() -> void: material.set_shader_parameter("eu4_progress", bar.ratio)
	bar.value_changed.connect(func(_value: float) -> void: sync.call())
	bar.changed.connect(sync)
	sync.call()
