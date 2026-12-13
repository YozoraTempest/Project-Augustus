// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{GameDate, Simulation, World};

use super::{FrameError, FrameState};

/// 按权威领域对账；同一领域计入数据边界、字段名与按稳定键排序的记录。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateFingerprint {
    pub domains: BTreeMap<String, u64>,
}

impl StateFingerprint {
    pub fn diff_domains(&self, other: &Self) -> Vec<String> {
        self.domains
            .keys()
            .chain(other.domains.keys())
            .filter(|key| self.domains.get(*key) != other.domains.get(*key))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect()
    }

    pub(crate) fn entries<T: Serialize>(
        &mut self,
        domain: &str,
        entries: impl IntoIterator<Item = T>,
    ) -> Result<(), FrameError> {
        // FNV-1a 用于快速找出分歧领域；长度和类型是编码的一部分。
        let mut digest = Digest(0xcbf29ce484222325);
        for entry in entries {
            digest.value(&serde_json::to_value(entry)?)?;
        }
        self.domains.insert(domain.into(), digest.0);
        Ok(())
    }

    pub(crate) fn field(&mut self, domain: &str, value: impl Serialize) -> Result<(), FrameError> {
        self.entries(domain, [value])
    }
}

struct Digest(u64);

impl Digest {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    }

    fn length(&mut self, len: usize) {
        self.write(&(len as u64).to_le_bytes());
    }

    fn string(&mut self, value: &str) {
        self.length(value.len());
        self.write(value.as_bytes());
    }

    fn value(&mut self, value: &Value) -> Result<(), FrameError> {
        match value {
            Value::Null => self.write(&[0]),
            Value::Bool(value) => self.write(&[1, u8::from(*value)]),
            Value::Number(number) => {
                if let Some(value) = number.as_u64() {
                    self.write(&[2]);
                    self.write(&value.to_le_bytes());
                } else if let Some(value) = number.as_i64() {
                    self.write(&[3]);
                    self.write(&value.to_le_bytes());
                } else {
                    return Err(FrameError::FloatingPoint);
                }
            }
            Value::String(value) => {
                self.write(&[4]);
                self.string(value);
            }
            Value::Array(values) => {
                self.write(&[5]);
                self.length(values.len());
                for value in values {
                    self.value(value)?;
                }
            }
            Value::Object(fields) => {
                self.write(&[6]);
                self.length(fields.len());
                for (key, value) in fields {
                    self.string(key);
                    self.value(value)?;
                }
            }
        }
        Ok(())
    }
}

fn calendar_date(date: GameDate) -> (i16, u8, u8) {
    (date.year(), date.month(), date.day())
}

pub(super) fn state(
    frame: &FrameState,
    world: &World,
    simulation: &Simulation,
) -> Result<StateFingerprint, FrameError> {
    super::ensure_replayable(world)?;
    let mut result = StateFingerprint::default();
    let clock = simulation.clock();
    result.field("session", frame)?;
    result.field(
        "calendar",
        (
            calendar_date(simulation.opening_date()),
            calendar_date(clock.date()),
            clock.is_paused(),
            clock.speed().level(),
        ),
    )?;
    world.fingerprint_state(&mut result)?;
    Ok(result)
}

/// 编码实际载入的玩法规则、导航图和视野输入。开局实体另由检查点指纹验证。
pub fn content_fingerprint(world: &World) -> Result<StateFingerprint, FrameError> {
    let mut result = StateFingerprint::default();
    result.field("day_systems", Simulation::day_systems())?;
    world.fingerprint_content(&mut result)?;
    Ok(result)
}
