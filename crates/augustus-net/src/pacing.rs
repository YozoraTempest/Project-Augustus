// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{Simulation, lockstep::Host};
use std::time::{Duration, Instant};
#[derive(Default)]
pub struct Pacing {
    last: Option<Instant>,
    blocked: bool,
}
impl Pacing {
    pub fn blocked(&mut self, lag: u64) -> bool {
        self.blocked = lag >= 31 || (self.blocked && lag > 16);
        if self.blocked {
            self.last = None;
        }
        self.blocked
    }
    pub fn due(&mut self, simulation: &mut Simulation) -> bool {
        if self.blocked || simulation.clock().time_until_day().is_none() {
            self.last = None;
            return false;
        }
        let now = Instant::now();
        simulation.accrue_time(self.last.replace(now).map_or(Duration::ZERO, |t| now - t));
        Host::day_due(simulation)
    }
}
