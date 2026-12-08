// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    error::Error,
    path::Path,
    time::{Duration, Instant},
};

use augustus_core::{
    Construction, Coring, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY, MIN_STABILITY, Money,
    PeaceAiAction, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, World,
};

#[derive(Debug, Default)]
pub struct Evolution {
    pub wars: usize,
    pub cores_completed: usize,
    pub buildings_completed: usize,
    pub bankruptcies: usize,
    pub maintenance_changes: usize,
}

pub struct HeadlessRun<'a> {
    pub start_date: GameDate,
    pub player: &'a str,
    pub content_root: &'a str,
    pub checkpoint_day: u32,
    pub compare_on_days: &'a [u32],
}

pub struct HeadlessReport {
    pub checkpoint_date: GameDate,
    pub final_date: GameDate,
    pub days: u32,
    pub bytes: usize,
    pub elapsed: Duration,
    pub evolution: Evolution,
}

impl HeadlessRun<'_> {
    /// Run both continuations with the same orders and compare the encoded save bytes.
    pub fn verify(
        &self,
        content: &World,
        checkpoint_path: &Path,
        orders: impl Fn(u32, &mut World, GameDate),
    ) -> Result<HeadlessReport, Box<dyn Error>> {
        let started = Instant::now();
        let days = self
            .compare_on_days
            .last()
            .copied()
            .ok_or("missing end day")?;
        if self.checkpoint_day >= self.compare_on_days[0]
            || !self
                .compare_on_days
                .windows(2)
                .all(|pair| pair[0] < pair[1])
            || self.start_date.checked_add_days(days).is_none()
        {
            return Err("checkpoint and comparison days must be in calendar order".into());
        }
        if !content
            .provinces()
            .values()
            .any(|p| p.owner.as_deref() == Some(self.player))
        {
            return Err(format!("{} has no provinces at {}", self.player, self.start_date).into());
        }
        let mut continuous = content.clone();
        let mut simulation = Simulation::new(self.start_date);
        let mut tracker = ActivityTracker::new(&continuous);
        orders(0, &mut continuous, self.start_date);
        tracker.observe(&continuous);
        let mut resumed = (self.checkpoint_day == 0)
            .then(|| self.restore_checkpoint(content, checkpoint_path, &continuous, &simulation, 0))
            .transpose()?;
        let mut checkpoint_date = self.start_date;
        let mut bytes = 0;
        for day in 1..=days {
            let advance = simulation.advance_days(&mut continuous, 1, Some(self.player));
            let date = simulation.clock().date();
            orders(day, &mut continuous, date);
            tracker.stats.wars += advance
                .peace_decisions
                .iter()
                .flat_map(|decision| &decision.actions)
                .filter(|action| matches!(action, PeaceAiAction::DeclareWar { .. }))
                .count();
            tracker.observe(&continuous);
            if date.day() == 1 {
                validate_month(&continuous, date)?;
            }

            if let Some(restored) = &mut resumed {
                let augustus_core::RestoredGame {
                    simulation: resumed_simulation,
                    world,
                    player_country,
                } = restored;
                resumed_simulation.advance_days(world, 1, Some(player_country));
                orders(day, world, date);
                if date.day() == 1 {
                    validate_month(world, date)?;
                }
                if self.compare_on_days.contains(&day) {
                    let expected = SaveCodec::encode_json(&self.save(&continuous, &simulation))?;
                    let actual = SaveCodec::encode_json(&self.save(world, resumed_simulation))?;
                    if expected != actual {
                        let offset = expected
                            .iter()
                            .zip(&actual)
                            .position(|(left, right)| left != right)
                            .unwrap_or(expected.len().min(actual.len()));
                        return Err(format!("save bytes diverged on {date} at offset {offset} ({} continuous bytes, {} resumed bytes)", expected.len(), actual.len()).into());
                    }
                    bytes = expected.len();
                }
            } else if day == self.checkpoint_day {
                checkpoint_date = date;
                resumed = Some(self.restore_checkpoint(
                    content,
                    checkpoint_path,
                    &continuous,
                    &simulation,
                    day,
                )?);
            }
        }
        Ok(HeadlessReport {
            checkpoint_date,
            final_date: simulation.clock().date(),
            days,
            bytes,
            elapsed: started.elapsed(),
            evolution: tracker.stats,
        })
    }

    fn restore_checkpoint(
        &self,
        content: &World,
        path: &Path,
        world: &World,
        simulation: &Simulation,
        day: u32,
    ) -> Result<augustus_core::RestoredGame, Box<dyn Error>> {
        SaveCodec::write_atomic(path, &self.save(world, simulation))?;
        let saved = SaveCodec::read_file(path)?;
        let date = simulation.clock().date();
        Ok(saved
            .game
            .restore(content)
            .map_err(|error| format!("restore checkpoint on {date} (day {day}): {error}"))?)
    }

    fn save(&self, world: &World, simulation: &Simulation) -> SaveEnvelope {
        SaveEnvelope {
            debug_tainted: false,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".to_owned(),
            content_root: self.content_root.to_owned(),
            opening_date: self.start_date,
            game: SavedGame::capture(world, simulation, self.player),
        }
    }
}

#[derive(Default)]
struct Projects {
    construction: Option<Construction>,
    coring: Option<Coring>,
}

#[derive(Default)]
struct ActivityTracker {
    stats: Evolution,
    projects: BTreeMap<u32, Projects>,
    finances: Vec<(Option<GameDate>, u32)>,
}

impl ActivityTracker {
    fn new(world: &World) -> Self {
        let mut tracker = Self::default();
        tracker.stats.wars = world
            .countries()
            .keys()
            .map(|tag| {
                world
                    .wars_of(tag)
                    .filter(|war| war.attacker() == tag)
                    .count()
            })
            .sum();
        tracker.finances = world
            .countries()
            .values()
            .map(|country| {
                let finances = &country.finances;
                (
                    finances.bankrupt_until(),
                    finances.army_maintenance_permille(),
                )
            })
            .collect();
        tracker.observe(world);
        tracker
    }

    fn observe(&mut self, world: &World) {
        for (previous, country) in self.finances.iter_mut().zip(world.countries().values()) {
            let finances = &country.finances;
            let current = (
                finances.bankrupt_until(),
                finances.army_maintenance_permille(),
            );
            self.stats.bankruptcies += usize::from(current.0.is_some() && current.0 != previous.0);
            self.stats.maintenance_changes += usize::from(current.1 != previous.1);
            *previous = current;
        }
        self.projects.retain(|id, projects| {
            let province = &world.provinces()[id];
            if let Some(project) = &projects.construction
                && province.construction.as_ref() != Some(project)
            {
                self.stats.buildings_completed +=
                    usize::from(province.buildings.contains(&project.building));
                projects.construction = None;
            }
            if let Some(project) = &projects.coring
                && province.coring.as_ref() != Some(project)
            {
                self.stats.cores_completed +=
                    usize::from(province.cores.contains(&project.country));
                projects.coring = None;
            }
            projects.construction.is_some() || projects.coring.is_some()
        });
        for (&id, province) in world.provinces() {
            if province.construction.is_some() || province.coring.is_some() {
                let projects = self.projects.entry(id).or_default();
                if projects.construction.is_none() {
                    projects.construction.clone_from(&province.construction);
                }
                if projects.coring.is_none() {
                    projects.coring.clone_from(&province.coring);
                }
            }
        }
    }
}

fn validate_month(world: &World, date: GameDate) -> Result<(), Box<dyn Error>> {
    for (tag, country) in world.countries() {
        let finances = &country.finances;
        let settlement = finances
            .last_settlement()
            .filter(|settlement| settlement.settled_on == date)
            .ok_or_else(|| format!("missing monthly settlement for {tag} on {date}"))?;
        // Decimal has no nonfinite values. Check that monthly net income fits in the same type.
        let net = settlement
            .tax
            .checked_add(settlement.production)
            .and_then(|income| income.checked_sub(settlement.army_maintenance))
            .and_then(|income| income.checked_sub(settlement.fort_maintenance))
            .and_then(|income| income.checked_sub(settlement.loan_interest));
        if net.is_none()
            || [
                settlement.production,
                settlement.fort_maintenance,
                settlement.loan_interest,
            ]
            .into_iter()
            .any(|amount| amount < Money::ZERO)
        {
            return Err(format!("invalid monthly finances for {tag} on {date}").into());
        }
        if finances
            .loans()
            .iter()
            .any(|loan| loan.principal <= Money::ZERO)
        {
            return Err(format!("invalid loan principal for {tag} on {date}").into());
        }
        let power = &country.monarch_power;
        if !(MIN_STABILITY..=MAX_STABILITY).contains(&country.stability)
            || [power.adm, power.dip, power.mil]
                .into_iter()
                .any(|points| points > power.cap)
        {
            return Err(format!("invalid stability or monarch power for {tag} on {date}").into());
        }
    }
    for (id, province) in world.provinces() {
        if province.local_autonomy_milli > MAX_AUTONOMY_MILLI {
            return Err(format!("invalid autonomy for province {id} on {date}").into());
        }
    }
    Ok(())
}
