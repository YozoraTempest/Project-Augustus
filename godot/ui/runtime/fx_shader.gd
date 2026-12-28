# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const SAMPLER_2D := "Texture2D"
const SENTINEL := "augustus_candidate_uniform"
const SENTINEL_DECLARATION := "\nuniform float " + SENTINEL + ";\n"

# 先按模板、注入源码和包含目录查找程序，重返菜单时跳过重复分词。每次仍核对调用方的参数要求。
static var _programs: Dictionary[Array, Shader] = {}


static func clear_programs() -> void:
	_programs.clear()


static func uniforms(shader: Shader) -> Dictionary:
	var types := {}
	for entry: Dictionary in shader.get_shader_uniform_list():
		types[entry.name] = entry.hint_string if entry.type == TYPE_OBJECT else entry.type
	return types


static func candidate(code: String, mode: Shader.Mode, label: String,
		required: Dictionary = {}, fallback: Shader = null, include_source := "") -> Shader:
	if DisplayServer.get_name() == "headless":
		return fallback
	var directory := fallback.resource_path.get_base_dir() if fallback != null else ""
	var inherited := fallback != null and fallback.code.contains(SENTINEL_DECLARATION)
	var key := [code, include_source, directory, inherited]
	var shader: Shader = _programs.get(key)
	if shader == null:
		# 模型函数通常没有独立声明。遇到会影响模板解析的指令，先合成再检查完整源码。
		if "shader_type" in include_source or "include" in include_source or SENTINEL in include_source:
			code = inject_include(code, include_source)
			include_source = ""
		if code.is_empty():
			return rejected(label, "missing or ambiguous source slot", fallback)
		if inherited:
			code = code.replace(SENTINEL_DECLARATION, "\n")
		var declaration := directive(code, "shader_type")
		if declaration.x < 0 or code.contains(SENTINEL):
			return rejected(label, "shader_type or sentinel", fallback)
		if not directory.is_empty():
			code = _relative_includes(code, directory)
		code = code.insert(declaration.y, SENTINEL_DECLARATION)
		if not include_source.is_empty():
			code = inject_include(code, include_source)
			if code.is_empty():
				return rejected(label, "missing include", fallback)
		shader = Shader.new()
		shader.code = code
	if shader.get_mode() != mode:
		return rejected(label, "shader mode", fallback)
	var reflected := uniforms(shader)
	if reflected.get(SENTINEL) != TYPE_FLOAT:
		return rejected(label, "renderer did not reflect candidate", fallback)
	for parameter: String in required:
		if reflected.get(parameter) != required[parameter]:
			return rejected(label, "missing or incompatible uniform " + parameter, fallback)
	_programs[key] = shader
	return shader


# Godot 4.7 cannot set the include origin from GDScript on a new Shader.
static func _relative_includes(code: String, directory: String) -> String:
	var items := tokens(code)
	for i in range(items.size() - 3, -1, -1):
		if not _preprocessor(code, items, i, "include"):
			continue
		var path: Dictionary = items[i + 2]
		var text: String = path.text
		if text.begins_with('"') and text.ends_with('"'):
			var relative := text.substr(1, text.length() - 2)
			if relative.is_relative_path():
				code = code.substr(0, path.start) + '"' + directory.path_join(relative).simplify_path() + '"' + code.substr(path.end)
	return code


static func rejected(label: String, stage: String, fallback: Shader = null) -> Shader:
	push_warning("%s: %s" % [label, stage])
	return fallback


static func tokens(code: String, keep_slots := false) -> Array[Dictionary]:
	var items: Array[Dictionary] = []
	var i := 0
	while i < code.length():
		var start := i
		var c := code[i]
		i += 1
		if c in [" ", "\t", "\r", "\n"]:
			continue
		if code.substr(start, 2) == "//":
			var end := code.find("\n", i)
			i = code.length() if end < 0 else end
			if keep_slots and _at_line_start(code, start):
				items.append({"text": code.substr(start, i - start).strip_edges(), "start": start, "end": i})
			continue
		if code.substr(start, 2) == "/*":
			var end := code.find("*/", i + 1)
			i = code.length() if end < 0 else end + 2
			continue
		if c == '"' or c == "'":
			while i < code.length():
				var next := code[i]
				i += 1
				if next == "\\":
					i += 1
				elif next == c:
					break
		elif c.is_valid_identifier() or c.is_valid_int():
			while i < code.length() and (code[i].is_valid_identifier() or code[i].is_valid_int()):
				i += 1
		items.append({"text": code.substr(start, i - start), "start": start, "end": i})
	return items


static func directive(code: String, name: String) -> Vector2i:
	var items := tokens(code)
	var depth := 0
	var result := Vector2i(-1, -1)
	for i in items.size():
		match items[i].text:
			"{": depth += 1
			"}": depth -= 1
		if depth != 0 or items[i].text != name:
			continue
		if result.x >= 0:
			return Vector2i(-1, -1)
		for j in range(i + 1, items.size()):
			if items[j].text in ["{", "}"]:
				break
			if items[j].text == ";":
				result = Vector2i(items[i].start, items[j].end)
				break
	return result


static func inject_include(code: String, source: String) -> String:
	var items := tokens(code)
	var depth := 0
	for i in range(items.size() - 2):
		match items[i].text:
			"{": depth += 1
			"}": depth -= 1
		if depth == 0 and _preprocessor(code, items, i, "include") \
				and str(items[i + 2].text).begins_with('"'):
			return code.insert(items[i].start, source + "\n")
	return ""


static func _at_line_start(code: String, offset: int) -> bool:
	var line := 0 if offset == 0 else code.rfind("\n", offset - 1) + 1
	return code.substr(line, offset - line).strip_edges().is_empty()


static func _preprocessor(code: String, items: Array[Dictionary], index: int, instruction: String) -> bool:
	var token: Dictionary = items[index]
	return token.text == "#" and items[index + 1].text == instruction \
		and _at_line_start(code, token.start) \
		and not code.substr(token.end, items[index + 1].start - token.end).contains("\n")


static func inject_slot(code: String, guard: String, marker: String, source: String) -> String:
	var items := tokens(code, true)
	var guard_at := -1
	var slot := Vector2i(-1, -1)
	var depth := 0
	for i in items.size():
		match items[i].text:
			"{": depth += 1
			"}": depth -= 1
		if depth != 0:
			continue
		if guard_at < 0 and i + 2 < items.size() and _preprocessor(code, items, i, "ifdef") \
				and items[i + 2].text == guard:
			guard_at = items[i].start
		if items[i].text == marker:
			if slot.x >= 0:
				return ""
			slot = Vector2i(items[i].start, items[i].end)
	if guard_at < 0 or guard_at >= slot.x:
		return ""
	var replaced := code.substr(0, slot.x) + source + code.substr(slot.y)
	return replaced.insert(guard_at, "#define " + guard + "\n")


static func entry(code: String, name: String) -> Vector3i:
	var items := tokens(code)
	var depth := 0
	var conditional := 0
	var result := Vector3i(-1, -1, -1)
	for i in items.size():
		var token: String = items[i].text
		if token == "#" and i + 1 < items.size():
			match items[i + 1].text:
				"if", "ifdef", "ifndef": conditional += 1
				"endif": conditional -= 1
		if depth == 0 and token == "void" and i + 4 < items.size() and items[i + 1].text == name:
			if result.x >= 0 or conditional != 0 or items[i + 2].text != "(" \
					or items[i + 3].text != ")" or items[i + 4].text != "{":
				return Vector3i(-2, -1, -1)
			var braces := 1
			for j in range(i + 5, items.size()):
				match items[j].text:
					"{": braces += 1
					"}": braces -= 1
				if braces == 0:
					result = Vector3i(items[i].start, items[i + 4].end, items[j].start)
					break
			if braces != 0:
				return Vector3i(-2, -1, -1)
		match token:
			"{": depth += 1
			"}": depth -= 1
	return result
