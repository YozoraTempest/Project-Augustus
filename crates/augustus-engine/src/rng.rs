// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

/// Resumable SplitMix64 stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RandomStream {
    #[serde(default = "default_random_state")]
    state: u64,
    #[serde(default)]
    count: u64,
}

fn default_random_state() -> u64 {
    0xA5A5_1444_8D9B_994B
}

impl Default for RandomStream {
    fn default() -> Self {
        Self {
            state: default_random_state(),
            count: 0,
        }
    }
}

impl RandomStream {
    /// 新增的独立随机流必须完整恢复，不能沿用旧存档的缺项默认值。
    pub fn deserialize_complete<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct SavedStream {
            state: u64,
            count: u64,
        }
        let SavedStream { state, count } = SavedStream::deserialize(d)?;
        Ok(Self { state, count })
    }

    pub fn seeded(state: u64) -> Self {
        Self { state, count: 0 }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        self.count = self.count.wrapping_add(1);
        mixed ^ (mixed >> 31)
    }

    /// Draw in 0..bound using the original modulo mapping. Panics for a zero bound.
    pub fn next_bounded(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    pub fn state(&self) -> u64 {
        self.state
    }

    pub fn count(&self) -> u64 {
        self.count
    }
}
