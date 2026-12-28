// SPDX-License-Identifier: GPL-3.0-only
use super::{CountryPresentation, history::CountryGroups};
use crate::{Defines, Error, content::ContentStack};
use augustus_core::{InstitutionDef, InstitutionRules};
use std::collections::BTreeMap;

mod trade_centers;

pub(super) fn load(
    stack: &ContentStack,
    d: &Defines,
    definitions: Vec<InstitutionDef>,
    trade_centers: BTreeMap<u32, u8>,
    country_presentations: &BTreeMap<String, CountryPresentation>,
    groups: BTreeMap<String, CountryGroups>,
    legacy_government_seed: bool,
) -> Result<InstitutionRules, Error> {
    let mut r = InstitutionRules {
        definitions,
        trade_centers,
        ..Default::default()
    };
    r.trade_center_tiers = trade_centers::load(stack)?;
    r.trade_center_inflation_cost = trade_centers::inflation_cost(stack)?;
    r.trade_center_downgrade_prestige_milli = d
        .money("NEconomy", "COT_DOWNGRADE_PRESTIGE_COST")?
        .and_then(|cost| i32::try_from((cost * augustus_core::Money::from(1000)).round()).ok());
    if let Some(cost) = d.money("NCountry", "EMBRACE_INSTITUTION_COST")? {
        r.embrace_cost = cost;
    }
    for (key, value) in [
        ("PS_IMPROVE_PROVINCE_BASE", &mut r.development_cost),
        (
            "INSTITUTION_BONUS_FROM_IMP_DEVELOPMENT",
            &mut r.development_bonus,
        ),
        ("INSTITUTION_CAP_IMP_DEVELOPMENT", &mut r.development_cap),
        ("INSTITUTION_BASE_IMP_DEVELOPMENT", &mut r.development_base),
    ] {
        if let Some(n) = d.u32("NCountry", key)? {
            *value = n;
        }
    }
    // 正式政府规则装配后由国家运行态派生读取；这里只保留未装配规则夹具的种子转换。
    if legacy_government_seed {
        for (tag, info) in country_presentations {
            if let Some(g) = &info.government {
                r.governments.insert(tag.clone(), g.clone());
            }
            r.reforms
                .insert(tag.clone(), info.government_reforms.clone());
        }
    }
    for (tag, info) in groups {
        if let Some(group) = info.technology_group {
            r.technology_groups.insert(tag, group);
        }
    }

    Ok(r)
}
