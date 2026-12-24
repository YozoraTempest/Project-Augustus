// SPDX-License-Identifier: GPL-3.0-only

#[path = "opencl.rs"]
mod opencl;

use super::{World, project_levels, sight_providers};
use crate::compute::{BatchSize, map_batch};
use std::{collections::BTreeMap, fmt, sync::Mutex, time::Instant};

const LANES: usize = u32::BITS as usize;

/// One queue per immutable map. A busy device never serializes concurrent simulations.
pub(super) struct Projection {
    graph: Vec<u32>,
    device: Mutex<Option<Device>>,
}

struct Device {
    kernel: opencl::Kernel,
    mode: Mode,
}

enum Mode {
    Auto { samples: u8, wins: u8 },
    On,
    Verify,
}

impl fmt::Debug for Projection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Projection")
            .field("width", &self.graph[0])
            .finish_non_exhaustive()
    }
}

impl Projection {
    /// Compile during map loading, outside the first monthly settlement. Small maps use the CPU.
    pub(super) fn prepare(world: &World, neighbors: &BTreeMap<u32, Vec<u32>>) -> Option<Self> {
        if world.owned_land.len() < LANES || neighbors.is_empty() {
            return None;
        }
        let mode = match std::env::var("AUGUSTUS_GPU_VISIBILITY").as_deref() {
            Ok("off") => return None,
            Ok("on") => Mode::On,
            Ok("verify") => Mode::Verify,
            _ => Mode::Auto {
                samples: 0,
                wins: 0,
            },
        };
        let width = world.active_provinces.last()?.checked_add(1)?;
        // Header, absolute offsets (including the sentinel), contacts, then per-batch masks.
        let mut graph = vec![0; (width as usize).checked_add(2)?];
        graph[0] = width;
        for id in 0..width {
            graph[id as usize + 1] = u32::try_from(graph.len()).ok()?;
            if let Some(adjacent) = neighbors.get(&id) {
                graph.extend_from_slice(adjacent);
            }
        }
        graph[width as usize + 1] = u32::try_from(graph.len()).ok()?;
        let kernel = opencl::Kernel::new(include_str!("project.cl"))?;
        Some(Self {
            graph,
            device: Mutex::new(Some(Device { kernel, mode })),
        })
    }

    /// Expand direct sight in parallel, then apply exactly the same memory and shore rules as the CPU.
    /// Return no result on submission failure so the caller recomputes the entire pass.
    pub(super) fn project(
        &self,
        world: &World,
        tags: &[&String],
        sources: &BTreeMap<String, Vec<u32>>,
        cpu: impl FnOnce() -> Vec<Vec<u8>>,
    ) -> Option<Vec<Vec<u8>>> {
        if tags.len() < LANES {
            return None;
        }
        let mut device = self.device.try_lock().ok()?;
        let Device { kernel, mode } = device.as_mut()?;
        let start = Instant::now();
        let width = self.graph[0] as usize;
        let groups: Vec<_> = tags.chunks(LANES).collect();
        let masks = map_batch(&groups, 2, BatchSize::Ordinary, |group| {
            let mut bits = vec![0u32; width];
            for (lane, tag) in group.iter().enumerate() {
                for provider in sight_providers(&world.diplomacy, &world.war_state, tag) {
                    for &id in sources.get(provider).into_iter().flatten() {
                        bits[id as usize] |= 1u32 << lane;
                    }
                }
            }
            bits
        });
        let mut input = Vec::with_capacity(self.graph.len() + groups.len() * width);
        input.extend_from_slice(&self.graph);
        for mask in masks {
            input.extend_from_slice(&mask);
        }
        let mut result = vec![0; groups.len() * width];
        let submitted = Instant::now();
        if !kernel.run(&input, &mut result) {
            *device = None;
            return None;
        }
        let transfer = submitted.elapsed();
        let fog = &world.visibility;
        let blocks: Vec<_> = groups.into_iter().zip(result.chunks_exact(width)).collect();
        let levels: Vec<_> = map_batch(&blocks, 2, BatchSize::Ordinary, |&(group, bits)| {
            let mut direct = vec![Vec::new(); group.len()];
            for (id, &mask) in bits.iter().enumerate() {
                let mut visible = mask;
                while visible != 0 {
                    direct[visible.trailing_zeros() as usize].push(id as u32);
                    visible &= visible - 1;
                }
            }
            group
                .iter()
                .copied()
                .zip(direct)
                .map(|(tag, direct)| {
                    let tech = world.countries[tag]
                        .military
                        .as_ref()
                        .map(|m| m.technology_group.as_str());
                    let mut levels = vec![0; width];
                    project_levels(
                        &fog.map,
                        &mut levels,
                        fog.memory.get(tag),
                        fog.map.discoveries_for(tag, tech),
                        direct.into_iter(),
                    );
                    levels
                })
                .collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect();
        if !matches!(mode, Mode::On) {
            let elapsed = start.elapsed();
            let baseline = Instant::now();
            let reference = cpu();
            let cpu_time = baseline.elapsed();
            let matched = reference == levels;
            if matches!(mode, Mode::Verify) || !matched {
                eprintln!(
                    "visibility: {} x {width} gpu={elapsed:?} transfer+kernel={transfer:?} cpu={cpu_time:?} match={matched}",
                    tags.len()
                );
            }
            if !matched {
                *device = None;
                return Some(reference);
            }
            // Count complete projections, including packing and readback. A single
            // cold dispatch or a busy CPU should not decide the rest of the game.
            if let Mode::Auto { samples, wins } = mode {
                *samples += 1;
                *wins += u8::from(elapsed < cpu_time);
                if *samples == 3 {
                    if *wins < 2 {
                        *device = None;
                    } else {
                        *mode = Mode::On;
                    }
                }
            }
        }
        Some(levels)
    }
}
