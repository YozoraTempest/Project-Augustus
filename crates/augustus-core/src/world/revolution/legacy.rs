// SPDX-License-Identifier: GPL-3.0-only

//! 旧灾难沿用灾难进度、活动槽、人物和目标存储。入口由灾难与事件调度器调用。

use crate::{
    DirtyDomains as D, DisasterDef, GameDate, REBEL_TAG, World,
    revolution_types::{MilliPoints, RevolutionBlock as Block, TargetChangeCause},
    script::{
        EffectStmt as E, Evaluator, ScopeContext, ScopeKind, ScopeTarget, VariableOp,
        VariableOperand,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    RestoreOrder,
    LongLiveTheKing,
    LongLiveTheRepublic,
}

#[derive(Debug)]
pub struct LegacyDisaster {
    pub potential: bool,
    pub can_start: bool,
    pub can_stop: bool,
    pub monthly_milli: i32,
    pub ending: Option<Ending>,
}

impl World {
    pub fn legacy_revolution_enabled(&self) -> bool {
        self.shadow_target.is_none() && !self.script_catalog.enabled_dlcs.contains("Emperor")
    }

    /// 两个跨国/场景条件由同一批次的调用方提供。旧制不读取中心、传播或列强排名。
    pub fn legacy_disaster(
        &self,
        tag: &str,
        def: &DisasterDef,
        date: GameDate,
        normal_or_historical: bool,
        strongest_in_europe: bool,
    ) -> Option<LegacyDisaster> {
        if !self.legacy_revolution_enabled()
            || !matches!(def.id.as_str(), "revolution" | "french_revolution")
        {
            return None;
        }
        let c = self.country(tag)?;
        let french = def.id == "french_revolution";
        let monarchy = self.government(tag).is_some_and(|g| g.kind == "monarchy");
        let age = self.ages.current_age == "age_of_revolutions";
        let europe = c
            .capital
            .and_then(|p| self.script_geography.get(&p))
            .and_then(|g| g.continent.as_deref())
            == Some("europe");
        let potential = (tag == "FRA" && monarchy) == french
            && tag != "PAP"
            && !self.revolution_flag(tag, "had_revolution")
            && self.is_revolutionary(tag) != Some(true)
            && self.government_flag(tag, "uses_doom") != Some(true)
            && self.diplomacy().subject(tag).is_none()
            && self.owned_land_provinces(tag).count() >= 30
            && europe
            && self.revolution_target().is_none()
            && if french {
                normal_or_historical && self.has_reform(tag, "celestial_empire") != Some(true)
            } else {
                age
            };
        let occupied = |id: u32| self.provinces[&id].controller.as_deref() == Some(REBEL_TAG);
        let rebels = self
            .owned_land_provinces(tag)
            .filter(|&id| occupied(id))
            .count();
        let army = |kind: Option<&str>| {
            self.rebels().factions.iter().any(|(id, f)| {
                f.owner_country == tag
                    && kind.is_none_or(|k| f.kind == k)
                    && self.rebels().has_army(*id)
            })
        };
        let revolt =
            c.capital.is_some_and(occupied) && rebels >= 8 && army(Some("revolutionary_rebels"));
        let busy = self.disasters.active.contains_key(tag);
        let can_start = potential
            && age
            && !busy
            && (c.stability < 2 || revolt)
            && (c.stability < 0
                || c.finances.loans().len() >= 50
                || (!french && c.finances.bankruptcy().is_some())
                || c.finances.inflation >= crate::Money::from(10)
                || c.war_exhaustion_milli >= 10000
                || c.prestige_milli < 0
                || strongest_in_europe
                || revolt);
        let monthly_milli = Evaluator::new(self, date, None)
            .eval_disaster_progress_milli(&ScopeContext::country(tag), &def.progress);
        let ending = self.legacy_ending(tag, &def.id, date, monarchy, rebels == 0 && !army(None));
        Some(LegacyDisaster {
            potential,
            can_start,
            can_stop: busy || c.stability >= 3,
            monthly_milli,
            ending,
        })
    }

    fn legacy_ending(
        &self,
        tag: &str,
        id: &str,
        date: GameDate,
        monarchy: bool,
        peaceful: bool,
    ) -> Option<Ending> {
        if self.disasters.active.get(tag)?.id != id {
            return None;
        }
        let french = id == "french_revolution";
        let formal = self.has_reform(tag, "revolutionary_republic_reform") == Some(true);
        let foreign = self.revolution_target().is_some() && !self.is_revolution_target(tag);
        let restored = (monarchy || formal)
            && (self.countries[tag].stability >= 3
                || self
                    .flag_age(tag, "had_revolution", date)
                    .is_some_and(|days| days >= 7300));
        let bonaparte = french && formal && self.is_revolution_target(tag) && self.bonaparte(tag);
        (foreign || peaceful && (restored || bonaparte)).then(|| {
            if !french {
                Ending::RestoreOrder
            } else if self.revolutionary_republic(tag) {
                Ending::LongLiveTheRepublic
            } else {
                Ending::LongLiveTheKing
            }
        })
    }

    /// 活动槽由通用灾难调度器在起始事件前写入。旧选项直接起兵，无阵营选择。
    pub fn start_legacy_revolution(&mut self, tag: &str, date: GameDate) -> Result<(), Block> {
        self.check_legacy_active(tag)?;
        if self.revolution_flag(tag, "had_revolution") {
            return Err(Block::HadRevolution);
        }
        if self.revolution_target().is_some() {
            return Err(Block::StaleTarget);
        }
        self.start_revolution_disaster(tag, date);
        let site = self.owned_land_provinces(tag).find(|p| {
            self.script_state
                .province_flags
                .get(p)
                .is_some_and(|flags| flags.contains("revolution_spawn_rebels_here"))
        });
        if let Some(site) = site {
            self.script_state
                .province_flags
                .get_mut(&site)
                .unwrap()
                .remove("revolution_spawn_rebels_here");
            self.revolution_rebels(site, "revolutionary_rebels", 3, date);
        }
        if let Some(capital) = self.countries[tag].capital {
            self.revolution_rebels(capital, "revolutionary_rebels", 2, date);
        }
        self.script_country_change(tag, &E::AddPrestige(-10000), date);
        Ok(())
    }

    fn check_legacy_active(&self, tag: &str) -> Result<(), Block> {
        if !self.legacy_revolution_enabled()
            || !self.owned_land.contains_key(tag)
            || !self.disasters.active.get(tag).is_some_and(|d| {
                d.id == "revolution" || (tag == "FRA" && d.id == "french_revolution")
            })
        {
            return Err(Block::Unavailable);
        }
        Ok(())
    }

    pub fn enact_legacy_revolution(
        &mut self,
        tag: &str,
        date: GameDate,
        instance: u64,
    ) -> Result<(), Block> {
        self.check_legacy_active(tag)?;
        if self.revolution_target().is_some() {
            return Err(Block::StaleTarget);
        }
        if self.is_revolutionary(tag) == Some(true) {
            return Err(Block::AlreadyRevolutionary);
        }
        self.revolution_transaction(|next| {
            let armies: Vec<_> = next
                .rebels()
                .army_factions
                .iter()
                .filter_map(|(army, faction)| {
                    let rebels = next.rebels().factions.get(faction)?;
                    (rebels.owner_country == tag
                        && matches!(
                            rebels.kind.as_str(),
                            "revolutionary_rebels" | "anti_tax_rebels"
                        ))
                    .then_some(*army)
                })
                .collect();
            for id in armies {
                let army = next.army_rows().get(&id).ok_or(Block::Unavailable)?.clone();
                next.disband_army(REBEL_TAG, id)
                    .map_err(|_| Block::Unavailable)?;
                next.forget_rebel_army(&army);
            }
            let subjects: Vec<_> = next
                .diplomacy()
                .subjects
                .iter()
                .filter(|(_, tie)| tie.overlord == tag)
                .map(|(t, _)| t.clone())
                .collect();
            for subject in subjects {
                next.revolution_effects(
                    &subject,
                    &[E::RemoveModifier("colony_inspired_by_revolution".into())],
                    date,
                )?;
            }
            next.dismantle_revolution_celestial(tag);
            next.revolution_reform(tag, "republic", "revolutionary_republic_reform", date)?;
            let breaks: Vec<_> = next
                .diplomacy()
                .allies_of(tag)
                .filter(|other| {
                    next.government(other).is_some_and(|g| g.kind != "republic")
                        && next.is_revolutionary(other) != Some(true)
                })
                .map(|other| E::Alliance(crate::script::ScopeRef::CountryTag(other.into()), false))
                .collect();
            next.revolution_effects(tag, &breaks, date)?;
            next.install_first_target(tag, date, TargetChangeCause::Disaster)?;
            for reform in ["parliamentary_reform", "states_general_reform"] {
                if next.has_reform(tag, reform) == Some(true) {
                    next.revolution_effects(
                        tag,
                        &[E::RemoveGovernmentReform(reform.into())],
                        date,
                    )?;
                }
            }
            if next.disasters.active[tag].id == "french_revolution"
                || next.revolution_flag(tag, "use_french_disaster_exile_effect")
            {
                next.exile_french_court(tag, date, instance);
            } else {
                next.execute_revolution_ruler(tag);
            }
            next.set_revolution_flag(tag, "revolutionary_republic_flag", true, date);
            if tag == "FRA" && next.script_catalog.enabled_dlcs.contains("Domination") {
                next.swap_non_generic_missions(tag);
            }
            next.revolution_effects(tag, &[E::AddYearlyManpower(5000)], date)
        })
    }

    pub fn add_legacy_authority(&mut self, tag: &str, delta: MilliPoints) -> Result<(), Block> {
        if !self.legacy_revolution_enabled()
            || !self.is_absolutism_active()
            || self.country(tag).is_none()
        {
            return Err(Block::Unavailable);
        }
        self.adjust_absolutism(tag, delta.0);
        Ok(())
    }

    pub fn finish_legacy_revolution(
        &mut self,
        tag: &str,
        def: &DisasterDef,
        date: GameDate,
        option: Ending,
    ) -> Result<(), Block> {
        self.check_legacy_active(tag)?;
        if self
            .legacy_disaster(tag, def, date, false, false)
            .and_then(|d| d.ending)
            != Some(option)
        {
            return Err(Block::StaleQuote);
        }
        self.revolution_transaction(|next| {
            next.script_state.update_variable(
                &ScopeTarget::Country(tag.into()),
                "total_disasters_completed_counter",
                VariableOp::Change,
                &VariableOperand::Literal(1000),
            );
            next.disasters.active.remove(tag);
            if option == Ending::LongLiveTheRepublic && next.bonaparte(tag) {
                next.revolution_effects(
                    tag,
                    &[E::ScheduleEvent {
                        kind: ScopeKind::Country,
                        id: "french_revolution.9".into(),
                        days: 365,
                        random: 730,
                    }],
                    date,
                )?;
            }
            next.script_country_change(tag, &E::AddStabilityOrAdmPower(1), date);
            next.script_country_change(tag, &E::AddLegitimacy(25000), date);
            for flag in [
                "religious_revolution",
                "serfdom",
                "social_reform",
                "royal_bureaucracy",
                "deplorable_reign",
                "road_to_bankruptcy",
                "financial_crisis",
                "revolutionary_philosopher",
            ] {
                next.set_revolution_flag(tag, flag, false, date);
            }
            let cleanup: Vec<_> = [
                "religious_intolerance",
                "religious_tolerance",
                "restrict_serfdom",
                "enforce_serfdom",
                "suppress_free_thinkers",
                "bureaucratic_reduction",
                "bureaucratic_expansion",
                "support_monarch",
                "oppose_monarch",
                "mint_money",
                "fight_inflation",
                "disarmament",
                "financial_disaster",
            ]
            .into_iter()
            .map(|id| E::RemoveModifier(id.into()))
            .collect();
            next.revolution_effects(tag, &cleanup, date)?;
            next.change_log
                .country(D::DISASTERS | D::MODIFIERS | D::SCRIPT, tag);
            Ok(())
        })
    }
}

#[cfg(test)]
mod f40_legacy {
    use super::super::examples::*;
    use super::*;
    use crate::{
        AbsolutismAction, ActiveDisaster, AgeDef, AgeRules, revolution_types::EffectiveAuthority,
        script::TriggerExpr,
    };

    #[test]
    fn unspread_france_keeps_absolutism_and_only_the_first_disaster_can_install_a_target() {
        let mut w = world().with_age_rules(
            AgeRules {
                base_max_absolutism: 100,
                definitions: vec![AgeDef {
                    id: "age_of_revolutions".into(),
                    start_year: 1700,
                    can_start: TriggerExpr::Always(true),
                    religious_conflicts: false,
                    papacy_factor_permille: 0,
                    absolutism_actions: [(AbsolutismAction::Stability, 1)].into(),
                    objectives: vec![],
                    abilities: vec![],
                }],
                ..Default::default()
            },
            date(),
        );
        let def = disaster("french_revolution");
        let route = |w: &World| w.legacy_disaster("FRA", &def, date(), true, false);
        assert!(route(&w).is_none());
        std::sync::Arc::make_mut(&mut w.script_catalog)
            .enabled_dlcs
            .remove("Emperor");
        w.country_mut("FRA").unwrap().stability = -1;
        assert!(!route(&w).unwrap().potential);
        for id in 5..=31 {
            w.provinces.insert(id, w.provinces[&3].clone());
            w.active_provinces.insert(id);
        }
        w.reindex_owned_land();
        assert!(route(&w).unwrap().can_start);
        for (tag, id) in [("FRA", "french_revolution"), ("BBB", "revolution")] {
            w.disasters.active.insert(
                tag.into(),
                ActiveDisaster {
                    id: id.into(),
                    started_on: date(),
                },
            );
        }
        w.start_legacy_revolution("FRA", date()).unwrap();
        w.country_mut("FRA").unwrap().stability = 3;
        assert_eq!(route(&w).unwrap().ending, Some(Ending::LongLiveTheKing));
        w.country_mut("FRA").unwrap().absolutism_milli = 42000;
        w.enact_legacy_revolution("FRA", date(), 7).unwrap();
        assert_eq!(w.revolution_target(), Some(&country("FRA")));
        assert_eq!(
            w.enact_legacy_revolution("BBB", date(), 8),
            Err(Block::StaleTarget)
        );
        assert_eq!(
            w.legacy_disaster("BBB", &disaster("revolution"), date(), true, false)
                .unwrap()
                .ending,
            Some(Ending::RestoreOrder)
        );
        assert!(w.country("FRA").unwrap().monarch.is_none());
        w.add_legacy_authority("FRA", MilliPoints(5000)).unwrap();
        assert_eq!(
            w.effective_authority("FRA"),
            (EffectiveAuthority::Absolutism, MilliPoints(47000))
        );
        assert_eq!(
            w.finish_legacy_revolution("FRA", &def, date(), Ending::LongLiveTheKing),
            Err(Block::StaleQuote)
        );
        w.finish_legacy_revolution("FRA", &def, date(), Ending::LongLiveTheRepublic)
            .unwrap();
        assert!(w.revolutionary_zeal("FRA").is_none());
        assert!(w.restore_french_exile("FRA", false, date()).is_some());
        assert!(route(&w).unwrap().ending.is_none());
    }
}
