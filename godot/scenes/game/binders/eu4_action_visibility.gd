# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# common/technologies/dip.txt: the technology granting each separate covert action.
const COVERT_TECH := {
	"STEALMAPTITLE": 6,
	"SLANDERMERCHANTSTITLE": 12,
	"SABOTAGERECRUITMENTTITLE": 15,
	"SOWDISCONTENTTITLE": 18,
	"SABOTAGETITLE": 21,
	"CORRUPTOFFICIALSTITLE": 24,
	"AGITATEFORLIBERTYTITLE": 27,
	"INFILTRATETITLE": 30,
}
const CHRISTIAN := ["catholic", "anglican", "hussite", "protestant", "reformed", "orthodox", "coptic"]
const EASTERN := ["buddhism", "vajrayana", "mahayana", "confucianism", "shinto"]
const ROYAL_MARRIAGE_REFORMS := ["signoria", "signoria_reform", "noble_republic", "dutch_republic_legacy", "dutch_republic",
	"dynastic_rulership_reform", "dutch_theocracy_reform", "ajuuraan_theocracy_reform",
	"commander_king_reform", "admiral_king_reform", "livonian_mercenary_monarchy", "livonian_admiral_monarchy"]


## 提取双方身份、外交关系和目标战争；与 action quote 的可执行性分开。
static func context(target: String, country: Dictionary, diplomacy: Dictionary, relation: Dictionary) -> Dictionary:
	var player := GameSession.get_player_country()
	var actor: Dictionary = GameSession.backend.get_country_preview(player)
	return snapshot(player, target, actor, country, diplomacy, relation)


static func snapshot(player: String, target: String, actor: Dictionary, country: Dictionary, diplomacy: Dictionary, relation: Dictionary) -> Dictionary:
	var tributary := false
	var own_tributary := false
	# 目前朝贡关系由开局历史展示层持有，不属于核心实时附庸关系。
	for tie: Dictionary in country.get("diplomacy", []):
		if tie.get("icon") == "GFX_diplomacy_amtributary":
			tributary = true
			own_tributary = tie.get("tag") == player
	var attacker := false
	var war_leader := false
	for war: Dictionary in country.get("wars", []):
		if war.get("status") == "ongoing":
			attacker = attacker or war.get("attacker") == target
			war_leader = war_leader or war.get("attacker") == target or war.get("defender") == target
	var overlords: Array = Array(diplomacy.get("overlords", []))
	var foreign_subject := not overlords.is_empty() and player not in overlords and not tributary
	var actor_monarchy: bool = actor.get("government_key") == "monarchy"
	var target_monarchy: bool = country.get("government_key") == "monarchy"
	return {
		"foreign_subject": foreign_subject,
		"own_tributary": own_tributary,
		"celestial_emperor": "celestial_empire" in actor.get("government_reforms", []),
		"tributary_overlord": not tributary and _potential_tributary_overlord(country),
		"target_attacker": attacker,
		"target_war_leader": war_leader,
		"allied": diplomacy.get("is_allied", false) or relation.get("allied", false),
		"royal_marriage": _allows_royal_marriage(actor) and _allows_royal_marriage(country),
		"personal_union": actor_monarchy and target_monarchy and actor.get("religion_key") in CHRISTIAN and country.get("religion_key") in CHRISTIAN,
		"target_monarchy": target_monarchy,
		"dip_tech": int(actor.get("dip_tech", 0)) if actor.get("dip_tech") != null else 0,
		# 列强身份须来自真实状态；当前模拟尚未提供此字段。
		"actor_great_power": actor.get("is_great_power", false),
		"target_great_power": country.get("is_great_power", false),
	}


## 按动作本身适用于哪些国家筛选；意见、资源、外交官和接受度不决定是否显示。
static func is_shown(key: String, state: Dictionary) -> bool:
	if COVERT_TECH.has(key) and state.dip_tech < COVERT_TECH[key]:
		return false
	match key:
		"OFFERSUPPORTINDEPENDENCETITLE", "AGITATEFORLIBERTYTITLE":
			return state.foreign_subject
		"CONVERT_TRIBUTARY_TO_VASSAL_DIPLO_ACTION":
			return state.own_tributary and state.celestial_emperor
		"ASKFORTRIBUTARYTITLE":
			return state.tributary_overlord
		"ENFORCEPEACETITLE":
			return state.target_attacker
		"RMTITLE":
			return state.royal_marriage
		"CLAIMTITLE":
			return state.personal_union
		"TRADE_FAVORS_FOR_HEIR_DIPLO_ACTION":
			return state.target_monarchy
		"PREPARE_FOR_WAR":
			return state.allied
		"TAKEONDEBTTITLE", "INFLUENCENATIONTITLE", "BREAKALLIANCETITLE":
			return state.actor_great_power and not state.target_great_power
		"INTERVENEINWARTITLE":
			return state.actor_great_power and state.target_war_leader
		_:
			return true


static func _allows_royal_marriage(country: Dictionary) -> bool:
	if country.get("government_key") in [null, "monarchy", "tribal"]:
		return true
	for reform: String in country.get("government_reforms", []):
		if reform in ROYAL_MARRIAGE_REFORMS:
			return true
	return false


# common/subject_types/00_subject_types.txt: tributary_state.is_potential_overlord.
static func _potential_tributary_overlord(country: Dictionary) -> bool:
	if country.get("technology_group") in ["nomad_group", "chinese", "polynesian_tech"] or country.get("religion_key") in EASTERN:
		return true
	for reform: String in country.get("government_reforms", []):
		if reform in ["celestial_empire", "feudal_tribe", "feudal_tribe_legacy"]:
			return true
	return false
