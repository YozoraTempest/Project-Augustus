# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# 与 Rust DirtyDomains 的提交通知位对应。
const TREASURY := AugustusSession.DIRTY_TREASURY
const PROVINCE_ECO := AugustusSession.DIRTY_PROVINCE_ECO
const CONSTRUCTION := AugustusSession.DIRTY_CONSTRUCTION
const MILITARY := AugustusSession.DIRTY_MILITARY
const DIPLOMACY := AugustusSession.DIRTY_DIPLOMACY
const MODIFIERS := AugustusSession.DIRTY_MODIFIERS
const MAP_CONTROL := AugustusSession.DIRTY_MAP_CONTROL
const REBELS := AugustusSession.DIRTY_REBELS
const AGES := AugustusSession.DIRTY_AGES
const DISASTERS := AugustusSession.DIRTY_DISASTERS
const ECONOMY := TREASURY | PROVINCE_ECO | CONSTRUCTION | AugustusSession.DIRTY_TRADE
const COUNTRY := AugustusSession.DIRTY_COURT | AugustusSession.DIRTY_SUCCESSION | MODIFIERS | DIPLOMACY | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_MANPOWER
const POLITICS := AugustusSession.DIRTY_INSTITUTIONS | AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_MISSIONS | AGES | DISASTERS
const UNITS := REBELS | MILITARY | DIPLOMACY | MODIFIERS | MAP_CONTROL
const ARMIES := UNITS | preload("res://scenes/game/binders/eu4_army_view.gd").FORCE_DOMAINS
const FLEETS := UNITS | preload("res://scenes/game/binders/eu4_fleet_view.gd").FORCE_DOMAINS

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
