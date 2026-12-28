# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

static var _field := RegEx.create_from_string(
	r"\[(GetYear|(?:(?i:Root|This|From|Prev)|[A-Z0-9]{3}|[0-9]+|event_target:[A-Za-z0-9_]+)(?:\.[A-Za-z0-9_-]+)*\.(?:Get[A-Za-z0-9_]+|GovernmentName))\]")


static func tokens(sources: Array) -> PackedStringArray:
	var fields := PackedStringArray()
	for source: String in sources:
		if "[" not in source:
			continue
		for hit in _field.search_all(source):
			var token := hit.get_string(1)
			if not fields.has(token):
				fields.append(token)
	return fields


static func dependencies(fields: PackedStringArray) -> int:
	var mask := AugustusSession.DIRTY_DYNAMIC_COUNTRIES | AugustusSession.DIRTY_MAP_CONTROL
	for field in fields:
		match field.get_slice(".", field.get_slice_count(".") - 1):
			"GetYear", "GetAge": mask |= AugustusSession.DIRTY_CLOCK
			"GetTreasury": mask |= AugustusSession.DIRTY_TREASURY
			"GetDevelopment", "GetTradeGoodsName": mask |= AugustusSession.DIRTY_PROVINCE_ECO
			"GetValue": mask |= AugustusSession.DIRTY_SCRIPT
			"GetPrestige", "GetStability":
				mask |= AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_DIPLOMACY
			_:
				mask |= AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_GOVERNMENT | AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_SCRIPT
	return mask


static func render(source: String, fields: PackedStringArray, values: Dictionary) -> String:
	if fields.is_empty() or "[" not in source:
		return source
	var parts := PackedStringArray()
	var written := 0
	for hit in _field.search_all(source):
		var field := hit.get_string(1)
		if fields.has(field):
			parts.append(source.substr(written, hit.get_start() - written))
			parts.append(str(values.get(field, "—")))
			written = hit.get_end()
	parts.append(source.substr(written))
	return "".join(parts)
