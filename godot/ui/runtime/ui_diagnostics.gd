# SPDX-License-Identifier: GPL-3.0-only
class_name UiDiagnostics
extends RefCounted

var _missing_controls: Dictionary = {}
var _skipped_bindings: Dictionary = {}

func missing_control(name: String) -> void:
	if not name.is_empty():
		_missing_controls[name] = true

func skipped_binding(name: String) -> void:
	if not name.is_empty():
		_skipped_bindings[name] = true

func missing_controls() -> PackedStringArray:
	return _sorted_keys(_missing_controls)

func skipped_bindings() -> PackedStringArray:
	return _sorted_keys(_skipped_bindings)

func snapshot() -> Dictionary:
	return {"missing_controls": missing_controls(), "skipped_bindings": skipped_bindings()}

func _sorted_keys(values: Dictionary) -> PackedStringArray:
	var result := PackedStringArray()
	for key in values.keys():
		result.append(str(key))
	result.sort()
	return result
