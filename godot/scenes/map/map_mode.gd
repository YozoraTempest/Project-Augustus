# SPDX-License-Identifier: GPL-3.0-only
class_name MapMode
extends RefCounted

# 模式决定地图的选择单位；国家标签和省份编号仍使用世界中的原始标识。
enum Type {
	COUNTRY,
	PROVINCE,
}

enum Surface {
	TERRAIN,
	POLITICAL,
	INSTITUTIONS,
	TRADE,
	INSTITUTION_DETAIL,
	THEMATIC,
}

var institution_detail := ""

var active_key: String = "political":
	get: return "institutions" if not institution_detail.is_empty() else active_key
var surface: Surface = Surface.POLITICAL:
	get: return Surface.INSTITUTION_DETAIL if not institution_detail.is_empty() else surface
var return_key: String = "political"


func enter(key: String, next: Surface) -> void:
	institution_detail = ""
	if next != Surface.TRADE and next != Surface.INSTITUTIONS:
		return_key = key
	active_key = key
	surface = next


func visible_key(macro: bool, peace: bool) -> String:
	if peace:
		return "peace"
	return "macrobuilder" if macro else active_key
