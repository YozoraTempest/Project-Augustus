# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var counter = load("res://scenes/map/army_counter.gd")
	var group: Array[Dictionary] = []
	for id in range(1, 21):
		group.append({"id": id})
	var selected := PackedInt64Array([1, 3, 20])
	var overflow := PackedByteArray([5, 1, 5, 1, 6])
	if counter.stack_icon_frames(group, selected, 4) != overflow \
			or counter.stack_icon_frames(group.slice(0, 5), selected, 4) != overflow \
			or counter.stack_icon_frames(group.slice(0, 4), selected, 4) != PackedByteArray([5, 1, 5, 1]) \
			or counter.stack_icon_frames(group.slice(0, 1), selected, 4) != PackedByteArray() \
			or counter.stack_icon_frames(group, [1, 3, 20], 5) != PackedByteArray([5, 1, 5, 1, 1, 6]):
		printerr("Stack icons must keep their selected frames and clear overflow when the group fits.")
		quit(1)
		return
	print("AUGUSTUS_CI_FLEET_SHIELDS_CHECK_OK")
	quit(0)
