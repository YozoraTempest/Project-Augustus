# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const MARK_A := Color8(37, 161, 223, 109)
const MARK_B := Color8(211, 83, 17, 197)
const EMPTY := "shader_type canvas_item;\nvoid fragment() {}"

var source := ""
var _materials := {}

func _init(backend: AugustusAssetBridge, directory: String) -> void:
	if backend != null and not directory.is_empty():
		source = backend.load_eu4_text_effect(directory)


static func mark_atlas(image: Image, border: Color) -> Image:
	var extent := image.get_size()
	var marked := Image.create_empty(extent.x, extent.y * 2, false, Image.FORMAT_RGBA8)
	image.convert(Image.FORMAT_RGBA8)
	marked.blit_rect(image, Rect2i(Vector2i.ZERO, extent), Vector2i.ZERO)
	marked.set_pixel(0, extent.y, MARK_A)
	marked.set_pixel(1, extent.y, MARK_B)
	marked.set_pixel(2, extent.y, border)
	marked.generate_mipmaps()
	return marked


func material_for(base: ShaderMaterial = null) -> ShaderMaterial:
	if source.is_empty():
		return base
	if _materials.has(base):
		return _materials[base]
	var code := base.shader.code if base != null else EMPTY
	var start := code.find("void fragment()")
	var vertex := code.find("void vertex()")
	var declarations := "varying vec4 eu4_text_fill;\n" + source
	if vertex < 0:
		code = code.insert(start, declarations + "void vertex() { eu4_text_fill = COLOR; }\n")
	else:
		code = code.insert(code.find("{", vertex) + 1, " eu4_text_fill = COLOR; ")
		code = code.insert(vertex, declarations)
	start = code.find("{", code.find("void fragment()")) + 1
	code = code.insert(code.rfind("}"), "}\n")
	# Godot paints text, inline icons and nine-slice art on the same canvas item.
	# Only the private FontFile copy carries these markers outside every glyph.
	code = code.insert(start, """
	ivec2 eu4_page = textureSize(TEXTURE, 0);
	if (eu4_page.x >= 3 && eu4_page.y >= 2
			&& all(lessThan(abs(texelFetch(TEXTURE, ivec2(0, eu4_page.y / 2), 0) - vec4(37, 161, 223, 109) / 255.0), vec4(0.001)))
			&& all(lessThan(abs(texelFetch(TEXTURE, ivec2(1, eu4_page.y / 2), 0) - vec4(211, 83, 17, 197) / 255.0), vec4(0.001)))) {
		vec4 eu4_border = texelFetch(TEXTURE, ivec2(2, eu4_page.y / 2), 0);
		EU4_PAINT_GLYPH(eu4_page, UV, eu4_text_fill, eu4_border);
	} else {
""")
	var shader := Shader.new()
	shader.code = code
	var material := ShaderMaterial.new()
	material.shader = shader
	if base != null:
		for parameter: Dictionary in base.shader.get_shader_uniform_list():
			var key: StringName = parameter.name
			material.set_shader_parameter(key, base.get_shader_parameter(key))
	_materials[base] = material
	return material
