# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# 与 Rust DirtyDomains 的提交通知位对应。
const TREASURY := 1 << 1
const PROVINCE_ECO := 1 << 4
const CONSTRUCTION := 1 << 5
const MILITARY := 1 << 6
const DIPLOMACY := 1 << 7
const MODIFIERS := 1 << 8
const MAP_CONTROL := 1 << 9
const ARMIES := MILITARY | DIPLOMACY | MODIFIERS | MAP_CONTROL

static func has_domain(change: Dictionary, domains: int) -> bool:
	return (int(change.domains) & domains) != 0


static func affects_province(change: Dictionary, province: Dictionary, player: String) -> bool:
	var id := int(province.get("id", 0))
	if change.get("reset", false) or id in change.provinces:
		return true
	var owner: Variant = province.get("owner")
	return province.get("kind") == "land" and (
		# 邻省换手可能改变宣称资格；被选中的省份本身未必换手。
		(owner != player and has_domain(change, MAP_CONTROL))
		or (has_domain(change, PROVINCE_ECO | MODIFIERS) and owner != null and owner in change.countries)
		or (has_domain(change, DIPLOMACY) and player in change.countries))


static func autonomy_expires(province: Dictionary, date_stamp: int) -> bool:
	var until: Variant = province.get("autonomy_cooldown_until")
	return until != null and date_stamp >= GameSession.date_stamp(str(until))
