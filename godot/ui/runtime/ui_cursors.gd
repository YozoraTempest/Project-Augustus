# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# 同名 CUR 和 ANI 可能是两套图案；按原版注册的文件名选择。
const _SHAPES := {
	Input.CURSOR_ARROW: "normal.cur",
	Input.CURSOR_POINTING_HAND: "normal.cur",
	Input.CURSOR_MOVE: "normal.cur",
	Input.CURSOR_HELP: "select_hint.ani",
	Input.CURSOR_WAIT: "busy.ani",
	Input.CURSOR_BUSY: "busy.ani",
	Input.CURSOR_CROSS: "dragselect.ani",
	Input.CURSOR_DRAG: "friendly_move.ani",
	Input.CURSOR_CAN_DROP: "attack_move.ani",
	Input.CURSOR_FORBIDDEN: "no_move.ani",
}
var _directory := ""
var _view_id := 0
var _clips := {}
var _installed := {}
var _active := -1
var _step := 0
var _time := 0.0


func use_directory(directory: String, assets: AugustusAssetBridge) -> void:
	if DisplayServer.get_name() == "headless":
		return
	if directory.is_empty() or assets == null:
		clear()
		return
	var view_id: int = assets.content_identity(directory)
	if directory == _directory and view_id == _view_id:
		return
	clear()
	_directory = directory
	_view_id = view_id
	for file: String in _SHAPES.values():
		if not _clips.has(file):
			var bytes := assets.read_content_bytes(directory, "gfx/cursors/" + file)
			_clips[file] = _decode_ani(bytes) if file.ends_with(".ani") else _decode_cur(bytes)
	rescale()


func clear() -> void:
	for shape: Input.CursorShape in _installed:
		Input.set_custom_mouse_cursor(null, shape)
	_installed.clear()
	_clips.clear()
	_directory = ""
	_view_id = 0
	_active = -1


func rescale() -> void:
	if _clips.is_empty():
		return
	# CUR 和 ANI 已经以像素为单位，和界面一致只应用一次游戏缩放。
	var factor := AppSettings.gui_scale
	for clip: Array in _clips.values():
		for frame: Dictionary in clip:
			var source: Image = frame.source
			var size := Vector2(source.get_size())
			var target := (size * factor).round().clampf(1.0, 256.0)
			frame.image = source
			if target != size:
				frame.image = source.duplicate()
				frame.image.resize(int(target.x), int(target.y), Image.INTERPOLATE_LANCZOS)
			frame.hotspot = (frame.origin * target / size).round().min(target - Vector2.ONE)
	_installed.clear()
	_active = -1
	for shape: Input.CursorShape in _SHAPES:
		var clip: Array = _clips[_SHAPES[shape]]
		if not clip.is_empty():
			_install(shape, clip[0])


func _install(shape: Input.CursorShape, frame: Dictionary) -> void:
	if _installed.get(shape) != frame.image:
		Input.set_custom_mouse_cursor(frame.image, shape, frame.hotspot)
		_installed[shape] = frame.image


func advance(delta: float) -> void:
	if _installed.is_empty():
		return
	var shape := Input.get_current_cursor_shape()
	if not _installed.has(shape):
		_active = -1
		return
	var clip: Array = _clips[_SHAPES[shape]]
	if shape != _active:
		_active = shape
		_step = 0
		_time = 0.0
		_install(shape, clip[0])
		return
	if clip.size() == 1:
		return
	_time += delta * 60.0
	while _time >= clip[_step].ticks:
		_time -= clip[_step].ticks
		_step = (_step + 1) % clip.size()
	_install(shape, clip[_step])


static func _decode_cur(bytes: PackedByteArray) -> Array:
	if bytes.size() < 22 or bytes.decode_u16(0) != 0 or bytes.decode_u16(2) != 2:
		return []
	var count := bytes.decode_u16(4)
	if 6 + 16 * count > bytes.size():
		return []
	for index in count:
		var entry := 6 + 16 * index
		var size := Vector2i(256 if bytes[entry] == 0 else bytes[entry],
				256 if bytes[entry + 1] == 0 else bytes[entry + 1])
		var hotspot := Vector2(bytes.decode_u16(entry + 4), bytes.decode_u16(entry + 6))
		var offset := bytes.decode_u32(entry + 12)
		var length := bytes.decode_u32(entry + 8)
		if offset < 6 + 16 * count or length < 40 or offset + length > bytes.size():
			continue
		if hotspot.x >= size.x or hotspot.y >= size.y:
			continue
		var image := _dib(bytes.slice(offset, offset + length), size)
		if image != null:
			return [{"source": image, "origin": hotspot}]
	return []


# CUR 位图自下向上排列，24 位沙漏的透明度来自后半段的单色掩码。
static func _dib(data: PackedByteArray, size: Vector2i) -> Image:
	var bits := data.decode_u16(14)
	if data.decode_u32(0) != 40 or data.decode_u32(4) != size.x or data.decode_u32(8) != 2 * size.y \
			or data.decode_u16(12) != 1 or bits not in [24, 32] or data.decode_u32(16) != 0:
		return null
	var stride := ((size.x * bits + 31) >> 5) * 4
	var mask_stride := ((size.x + 31) >> 5) * 4
	var mask := 40 + stride * size.y
	if mask + mask_stride * size.y > data.size():
		return null
	var rgba := PackedByteArray()
	rgba.resize(size.x * size.y * 4)
	for y in size.y:
		for x in size.x:
			var src := 40 + y * stride + x * (bits >> 3)
			var dst := ((size.y - 1 - y) * size.x + x) * 4
			rgba[dst] = data[src + 2]
			rgba[dst + 1] = data[src + 1]
			rgba[dst + 2] = data[src]
			if bits == 32:
				rgba[dst + 3] = data[src + 3]
			elif not (data[mask + y * mask_stride + (x >> 3)] & (128 >> (x & 7))):
				rgba[dst + 3] = 255
	return Image.create_from_data(size.x, size.y, false, Image.FORMAT_RGBA8, rgba)


static func _decode_ani(bytes: PackedByteArray) -> Array:
	if bytes.size() < 12 or bytes.slice(0, 4).get_string_from_ascii() != "RIFF" \
			or bytes.slice(8, 12).get_string_from_ascii() != "ACON":
		return []
	var end := bytes.decode_u32(4) + 8
	if end > bytes.size():
		return []
	var frames := []
	var rates := PackedByteArray()
	var order := PackedByteArray()
	var steps := 0
	var count := 0
	var ticks := 0
	var cursor := 12
	while cursor + 8 <= end:
		var size := bytes.decode_u32(cursor + 4)
		var next := cursor + 8 + size
		if next > end:
			return []
		var tag := bytes.slice(cursor, cursor + 4).get_string_from_ascii()
		var start := cursor + 8
		if tag == "anih" and size >= 36:
			count = bytes.decode_u32(start + 4)
			steps = bytes.decode_u32(start + 8)
			ticks = bytes.decode_u32(start + 28)
		elif tag == "rate":
			rates = bytes.slice(start, next)
		elif tag == "seq ":
			order = bytes.slice(start, next)
		elif tag == "LIST" and size >= 4 and bytes.slice(start, start + 4).get_string_from_ascii() == "fram":
			var frame := start + 4
			while frame + 8 <= next:
				var length := bytes.decode_u32(frame + 4)
				var stop := frame + 8 + length
				if stop > next:
					return []
				if bytes.slice(frame, frame + 4).get_string_from_ascii() == "icon":
					var icon := _decode_cur(bytes.slice(frame + 8, stop))
					if icon.is_empty() or frames.size() >= 256:
						return []
					frames.append(icon[0])
				frame = stop + (length & 1)
		cursor = next + (size & 1)
	if count != frames.size() or steps > 4096 or (not order.is_empty() and order.size() != steps * 4) \
			or (not rates.is_empty() and rates.size() != steps * 4):
		return []
	var clip := []
	for i in steps:
		var index := i if order.is_empty() else order.decode_u32(i * 4)
		var duration := ticks if rates.is_empty() else rates.decode_u32(i * 4)
		if index >= frames.size() or duration == 0:
			return []
		var frame: Dictionary = frames[index].duplicate()
		frame.ticks = duration
		clip.append(frame)
	return clip
