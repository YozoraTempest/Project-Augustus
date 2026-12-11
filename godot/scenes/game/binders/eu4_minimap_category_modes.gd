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


static func title_key(mode: String) -> String:
	return "MAPMODE_" + TEXT_KEYS.get(mode, mode.to_upper())
