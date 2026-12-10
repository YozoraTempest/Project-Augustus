# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const DURATION := 0.7
var texture: ImageTexture
var phase := 1.0
var _pairs := PackedByteArray()


## 将逻辑视野转成纯显示用的起止浓度。中途反向时从画面上的浓度接续。
func retarget(states: PackedByteArray, reset: bool) -> bool:
	if states.is_empty():
		texture = null
		_pairs.clear()
		phase = 1.0
		return false
	var rows := ceili(states.size() / 256.0)
	reset = reset or texture == null or _pairs.size() != rows * 512
	if reset:
		_pairs.resize(rows * 512)
	elif not _targets_changed(states):
		return false
	var moving := false
	for i in states.size():
		var goal := 255 if states[i] == 1 else 0
		var j := 2*i
		var start := goal if reset else roundi(lerpf(_pairs[j], _pairs[j+1], phase))
		_pairs[j] = start
		_pairs[j+1] = goal
		moving = moving or start != goal
	var image := Image.create_from_data(256, rows, false, Image.FORMAT_RG8, _pairs)
	if texture != null and texture.get_height() == rows:
		texture.update(image)
	else:
		texture = ImageTexture.create_from_image(image)
	phase = 0.0 if moving else 1.0
	return true


func _targets_changed(states: PackedByteArray) -> bool:
	for i in states.size():
		if (_pairs[2*i+1] == 255) != (states[i] == 1):
			return true
	return false
