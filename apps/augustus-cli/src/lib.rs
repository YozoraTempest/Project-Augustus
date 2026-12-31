// SPDX-License-Identifier: GPL-3.0-only

pub mod content_args;

use std::{
    collections::BTreeMap,
    error::Error,
    path::Path,
    time::{Duration, Instant},
};

use augustus_core::{
    EventType, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY, MIN_STABILITY, Money, RestoredGame,
    SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, World,
};

#[derive(Debug, Default)]
pub struct Evolution {
    pub wars: usize,
    pub alliance_activity: usize,
    pub multilateral_war_activity: usize,
    pub separate_peace_activity: usize,
    pub coalition_activity: usize,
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

/// A checked save and the state restored from it for headless continuation.
pub struct HeadlessStart {
    game: RestoredGame,
    opening_date: GameDate,
    debug_tainted: bool,
}

impl HeadlessStart {
    pub fn restore(save: SaveEnvelope, content: &World) -> Result<Self, augustus_core::SaveError> {
        Ok(Self {
            game: save.game.restore(content)?,
            opening_date: save.opening_date,
            debug_tainted: save.debug_tainted,
        })
    }

    pub fn date(&self) -> GameDate {
        self.game.simulation.clock().date()
    }
}

impl HeadlessRun<'_> {
    /// Run both continuations with the same orders and compare the encoded save bytes.
    pub fn verify(
        &self,
        content: &World,
        checkpoint_path: &Path,
        orders: impl Fn(u32, &mut World, GameDate),
    ) -> Result<HeadlessReport, Box<dyn Error>> {
        self.verify_from(content, checkpoint_path, None, orders)
    }

    /// Resume a previously selected save and verify its next checkpoint in the same way.
    pub fn verify_from(
        &self,
        content: &World,
        checkpoint_path: &Path,
        source: Option<HeadlessStart>,
        orders: impl Fn(u32, &mut World, GameDate),
    ) -> Result<HeadlessReport, Box<dyn Error>> {
        let started = Instant::now();
        let debug_tainted = source.as_ref().is_some_and(|save| save.debug_tainted);
        let opening_date = source
            .as_ref()
            .map_or(self.start_date, |save| save.opening_date);
        let (mut continuous, mut simulation) = if let Some(source) = source {
            let restored = source.game;
            if restored.player_country != self.player
                || restored.simulation.clock().date() != self.start_date
            {
                return Err("start date and player must match the loaded save".into());
            }
            (restored.world, restored.simulation)
        } else {
            (content.clone(), Simulation::new(self.start_date))
        };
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
        if !continuous
            .provinces()
            .values()
            .any(|p| p.owner.as_deref() == Some(self.player))
        {
            return Err(format!("{} has no provinces at {}", self.player, self.start_date).into());
        }
        let mut evolution = Evolution {
            wars: continuous
                .countries()
                .keys()
                .map(|tag| {
                    continuous
                        .wars_of(tag)
                        .filter(|war| war.attacker() == tag)
                        .count()
                })
                .sum(),
            ..Evolution::default()
        };
        let mut maintenance = ArmyMaintenance::new(&continuous);
        orders(0, &mut continuous, self.start_date);
        evolution.maintenance_changes += maintenance.observe(&continuous);
        let save = |world: &World, simulation: &Simulation| SaveEnvelope {
            rules_selection: world.rules_selection().clone(),
            debug_tainted,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".to_owned(),
            content_root: self.content_root.to_owned(),
            opening_date,
            game: SavedGame::capture(world, simulation, self.player),
        };
        let restore_checkpoint =
            |world: &World, simulation: &Simulation| -> Result<_, Box<dyn Error>> {
                SaveCodec::write_atomic(checkpoint_path, &save(world, simulation))?;
                let saved = read_headless_save(checkpoint_path, debug_tainted)?;
                Ok(saved.game.restore(content)?)
            };
        let mut resumed = (self.checkpoint_day == 0)
            .then(|| restore_checkpoint(&continuous, &simulation))
            .transpose()?;
        let mut checkpoint_date = self.start_date;
        let mut bytes = 0;
        for day in 1..=days {
            let mut events = daily_events(&continuous);
            simulation.advance_days_with_events(
                &mut continuous,
                1,
                Some(self.player),
                Some(&mut events),
            );
            for event in events.query(0, None, None) {
                match event.kind.event_type() {
                    EventType::WarDeclared => evolution.wars += 1,
                    EventType::AllianceFormed | EventType::AllianceBroken => {
                        evolution.alliance_activity += 1;
                    }
                    EventType::WarJoined => evolution.multilateral_war_activity += 1,
                    EventType::SeparatePeaceSigned => evolution.separate_peace_activity += 1,
                    EventType::CoalitionJoined | EventType::CoalitionLeft => {
                        evolution.coalition_activity += 1;
                    }
                    EventType::CoreCompleted => evolution.cores_completed += 1,
                    EventType::BuildingCompleted => evolution.buildings_completed += 1,
                    EventType::BankruptcyDeclared => evolution.bankruptcies += 1,
                    _ => {}
                }
            }
            let date = simulation.clock().date();
            orders(day, &mut continuous, date);
            evolution.maintenance_changes += maintenance.observe(&continuous);
            if date.day() == 1 {
                validate_month(&continuous, date)?;
            }

            if let Some(restored) = &mut resumed {
                let augustus_core::RestoredGame {
                    simulation: resumed_simulation,
                    world,
                    player_country,
                    ..
                } = restored;
                resumed_simulation.advance_days(world, 1, Some(player_country));
                orders(day, world, date);
                if date.day() == 1 {
                    validate_month(world, date)?;
                }
                if self.compare_on_days.contains(&day) {
                    let expected = SaveCodec::encode_json(&save(&continuous, &simulation))?;
                    let actual = SaveCodec::encode_json(&save(world, resumed_simulation))?;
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
                resumed = Some(restore_checkpoint(&continuous, &simulation)?);
            }
        }
        Ok(HeadlessReport {
            checkpoint_date,
            final_date: simulation.clock().date(),
            days,
            bytes,
            elapsed: started.elapsed(),
            evolution,
        })
    }
}

pub fn read_headless_save(
    path: &Path,
    allow_debug_save: bool,
) -> Result<SaveEnvelope, Box<dyn Error>> {
    let save = SaveCodec::read_file(path)?;
    if save.debug_tainted && !allow_debug_save {
        return Err("save.debug_tainted: debug-tainted save requires --allow-debug-save".into());
    }
    Ok(save)
}

/// Game-day consumers must see events before the session's smaller history can evict them.
/// Size the buffer to the world's provinces, countries and current armies. This includes
/// simultaneous completions across the map and the monthly economy/AI transitions.
#[doc(hidden)]
pub use augustus_core::debug::protocol::daily_events;

/// Army maintenance changes have no core event. Only this statistic needs a daily comparison.
struct ArmyMaintenance(BTreeMap<String, u32>);

impl ArmyMaintenance {
    fn new(world: &World) -> Self {
        Self(
            world
                .countries()
                .iter()
                .map(|(tag, country)| (tag.clone(), country.finances.army_maintenance_permille()))
                .collect(),
        )
    }

    fn observe(&mut self, world: &World) -> usize {
        let mut changes = 0;
        for (tag, previous) in &mut self.0 {
            let current = world.countries()[tag].finances.army_maintenance_permille();
            changes += usize::from(current != *previous);
            *previous = current;
        }
        changes
    }
}

fn validate_month(world: &World, date: GameDate) -> Result<(), Box<dyn Error>> {
    for (tag, country) in world.countries() {
        if tag == augustus_core::REBEL_TAG {
            continue;
        }
        let finances = &country.finances;
        // 殖民国在月结之后才成立，不能带入宗主的上月账单。次月起正常核对。
        if country
            .dynamic_meta
            .as_ref()
            .is_some_and(|meta| meta.founded_on == date)
        {
            if finances.last_settlement().is_some() {
                return Err(
                    format!("unexpected pre-founding settlement for {tag} on {date}").into(),
                );
            }
        } else {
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
