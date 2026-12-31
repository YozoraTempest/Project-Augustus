// SPDX-License-Identifier: GPL-3.0-only

use super::OpeningWorld;
use crate::encoding::Eu4Tape;
use crate::{Error, content::ContentRoot, script};
use augustus_core::{ColonyRules, ColonySite, Money, NativeGroup, ProvinceKind};

pub(super) fn load(content: &ContentRoot, opening: &OpeningWorld) -> Result<ColonyRules, Error> {
    let geo = &opening.geography;
    let defines = &geo.defines;
    let read = |section, key, scale: u32, fallback| -> Result<u32, Error> {
        Ok(defines
            .money(section, key)?
            .and_then(|n| u32::try_from((n * Money::from(scale)).round()).ok())
            .unwrap_or(fallback))
    };
    let mut rules = ColonyRules::default();
    rules.initial_population = read(
        "NCountry",
        "INITIAL_REGULAR_COLONY",
        1,
        rules.initial_population,
    )?;
    rules.annual_growth = read("NCountry", "REGULAR_COLONY_GROWTH", 1, rules.annual_growth)?;
    rules.travel_milli = read("NEconomy", "COLONIST_TIME", 1000, rules.travel_milli)?;
    rules.autonomy_milli = read(
        "NEconomy",
        "COLONY_MIN_AUTONOMY",
        1000,
        rules.autonomy_milli,
    )?;
    rules.cooldown_months = read(
        "NCountry",
        "NATIVE_UPRISING_COOLDOWN_MONTHS",
        1,
        rules.cooldown_months,
    )?;
    rules.uprising_per_point_bp = read(
        "NCountry",
        "NATIVE_UPRISING_CHANCE_PER_AGGRESSIVENESS",
        100,
        rules.uprising_per_point_bp,
    )?;
    rules.bankruptcy_growth = defines
        .i64("NCountry", "BANKRUPTCY_COLONIAL_GROWTH_PENALTY")?
        .unwrap_or(rules.bankruptcy_growth);
    rules
        .regions
        .clone_from(&geo.province_view.colonial_regions);
    for path in content.text_files("common/natives")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let mut group = NativeGroup {
                icon: 0,
                provinces: vec![],
            };
            for (name, _, v) in value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?
                .fields()
            {
                match name.read_str().as_ref() {
                    "icon" => {
                        group.icon = v
                            .read_str()
                            .ok()
                            .and_then(|n| n.parse().ok())
                            .ok_or_else(|| Error::invalid(&file.path, "invalid native icon"))?
                    }
                    "provinces" => group.provinces.extend(script::province_list(&v, &file)?),
                    _ => (),
                }
            }
            rules.native_groups.insert(key.read_string(), group);
        }
    }
    for (&id, p) in opening.state.province_entries() {
        if p.kind != ProvinceKind::Land {
            continue;
        }
        let history = opening.colony_history(id);
        let goods = geo
            .colonial_goods
            .weights(opening, id)
            .into_iter()
            .map(|(k, w)| (k.to_owned(), w))
            .collect();
        rules.sites.insert(
            id,
            ColonySite {
                native_population: history.and_then(|h| h.native_size).unwrap_or_default() * 100,
                aggressiveness: history
                    .and_then(|h| h.native_aggressiveness)
                    .unwrap_or_default(),
                ferocity: history.and_then(|h| h.native_ferocity).unwrap_or_default(),
                placement_penalty_bp: match geo
                    .province_view
                    .geography
                    .weather
                    .climate
                    .get(&id)
                    .map(String::as_str)
                {
                    Some("arctic") => 200,
                    Some("arid" | "tropical") => 100,
                    _ => 0,
                },
                climate: geo
                    .province_view
                    .geography
                    .weather
                    .climate
                    .get(&id)
                    .cloned(),
                goods,
                original_good: p.trade_good.clone(),
            },
        );
    }
    Ok(rules)
}

impl OpeningWorld {
    pub fn native_portrait_frame(&self, id: u32) -> Option<u32> {
        self.state
            .colony_rules()
            .native_groups
            .values()
            .find(|g| g.provinces.contains(&id))
            .map(|g| g.icon)
    }
}
