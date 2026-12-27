# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# EU4 1.37.5 的四张分类表只在程序中声明；行、卷轴和按钮位置在 minimappanel.gui 中。
const MODES := {
	"political": [
		"political", "empire", "religious_leagues", "culture", "acceptedculture", "religion",
		"patriarchs", "rebel", "government", "rebeltypes", "states_edicts", "dynasty",
		"revolution", "parliament_seats",
	],
	"map": [
		"diplomatic", "military_access", "opinion", "coalition", "truce", "federations",
		"trade_leagues", "rival", "players_small", "great_powers", "victorycards",
	],
	"geographical": [
		"terrain", "simple_terrain", "areas", "region", "super_region", "states_territories",
		"overseas", "colonial_regions", "supplylimit", "fortlevel", "great_projects", "weather", "climate",
	],
	"economical": [
		"trade", "economical", "buildings", "manpower", "local_autonomy", "colonial", "trade_goods",
		"tech", "institutions", "tradevalue", "loot", "devastation", "piracy", "razing",
		"scorched_earth", "improved_infrastructure",
	],
}
const TEXT_KEYS := {
	"acceptedculture": "ACCEPTEDCULTURES", "rebel": "UNREST",
	"diplomatic": "DIPLOMACY", "rival": "RIVALS", "players_small": "PLAYERS",
	"colonial_regions": "COLONIALANDTRADECOMPANYREGIONS", "supplylimit": "SUPPLY_LIMIT",
	"economical": "ECONOMY", "tech": "TECH_COST", "tradevalue": "TRADE_VALUE",
}

# 原版分类和顺序由 MODES 定义。槽位顺序对应原版 custom_mapmode_1…10。
const SLOTS: Array[String] = ["terrain", "political", "trade", "economical", "religion",
	"diplomatic", "culture", "institutions", "local_autonomy", "supplylimit"]
const SPECIAL: Dictionary = {
	"terrain": MapMode.Surface.TERRAIN, "political": MapMode.Surface.POLITICAL,
	"trade": MapMode.Surface.TRADE, "institutions": MapMode.Surface.INSTITUTIONS,
}
const UNAVAILABLE: Dictionary = {
	"areas": "尚未提供地区着色。",
	"great_projects": "尚未提供伟大工程数据。",
}
enum Selection { NONE, OWNER, ARMIES }
const THEMES: Dictionary = {
	"diplomatic": {
		"domains": AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_RIVALRY | AugustusSession.DIRTY_IDENTITY | AugustusSession.DIRTY_MAP_CONTROL,
		"selection": Selection.OWNER,
		"legend": "绿 本国 · 红 交战 · 青 附属 · 蓝 盟友 · 紫 历史宿敌 · 褐 其他\n斜纹 停战 · 圆点 通行",
		"hover": "选择已知国家或省份，查看与其相关的外交关系。",
	},
	"religion": {
		"domains": AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_FAITH | AugustusSession.DIRTY_PAPACY | AugustusSession.DIRTY_SCRIPT,
		"selection": Selection.NONE,
		"legend": "宗教定义色 · 斜纹 非国教 · 白边 传教中 · 金点 改革中心",
		"hover": "查看省份宗教及所属国国教。",
	},
	"culture": {
		"domains": AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_MAP_CONTROL,
		"selection": Selection.OWNER,
		"legend": "同色为同文化组 · 由亮至暗为主流、接纳、同组未接纳、其他",
		"hover": "选择国家或省份，查看该国的文化接纳情况。",
	},
	"economical": {
		"domains": AugustusSession.DIRTY_PROVINCE_ECO, "selection": Selection.NONE,
		"legend": "红 0 · 橙 10 · 黄 20 · 浅绿 30 · 绿 40+",
		"hover": "查看税收、生产和人力发展度及合计。",
	},
	"local_autonomy": {
		"domains": AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_MODIFIERS,
		"selection": Selection.NONE,
		"legend": "绿 0% · 浅绿 25% · 黄 50% · 橙 75% · 红 100%",
		"hover": "查看本国省份的有效自治度、下限和存储值。",
	},
	"supplylimit": {
		"domains": AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MODIFIERS,
		"selection": Selection.ARMIES,
		"legend": "红 0 · 橙 15 · 黄 30 · 浅绿 45 · 绿 60+\n选军后显示余量 · 红 ≤−10 · 黄 0 · 绿 ≥10",
		"hover": "选择己方军队，以所选团数比较补给上限。",
	},
}


static func title_key(mode: String) -> String:
	return "MAPMODE_" + TEXT_KEYS.get(mode, mode.to_upper())


static func entry(key: String) -> Dictionary:
	var theme: Dictionary = THEMES.get(key, {})
	return {
		"id": key, "slot": SLOTS.find(key) + 1, "title": title_key(key),
		"sprite": "GFX_mapmode_" + key, "renderer": key if key in SLOTS else "",
		"surface": SPECIAL.get(key, MapMode.Surface.THEMATIC),
		"domains": theme.get("domains", 0), "selection": theme.get("selection", Selection.NONE),
		"legend": theme.get("legend", ""), "hover": theme.get("hover", ""),
	}


static func matches_renderer(keys: PackedStringArray) -> bool:
	var actual: PackedStringArray = keys.duplicate()
	var expected: PackedStringArray = PackedStringArray(THEMES.keys())
	expected.sort()
	actual.sort()
	return expected == actual
