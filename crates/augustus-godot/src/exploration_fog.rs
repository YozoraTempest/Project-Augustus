// SPDX-License-Identifier: GPL-3.0-only

const UNIT: i8 = 12;
const DIAGONAL: i8 = 17;
const LIMIT: i8 = 105;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceKey {
    pub generation: u64,
    pub grid: [usize; 2],
    pub known: Vec<bool>,
}

impl SurfaceKey {
    /// 判断旧地表能否继续显示：它只能包含本次视野也已探索的地形。
    pub(crate) fn can_show_in(&self, current: &Self) -> bool {
        self.generation == current.generation
            && self.grid == current.grid
            && self
                .known
                .iter()
                .enumerate()
                .all(|(id, &known)| !known || current.known.get(id) == Some(&true))
    }
}

/// 将按行存放的省份编号转成世界坐标距离图，横向跨接缝。R8 的 128 表示边界，12 表示一地图单位。
pub(crate) fn rim(ids: &[u32], known: &[bool], width: usize) -> Vec<u8> {
    let mut field: Vec<i8> = ids
        .iter()
        .map(|&id| {
            let id = id as usize;
            if known.get(id) == Some(&true) {
                LIMIT
            } else {
                -LIMIT
            }
        })
        .collect();
    let mut fronts: [Vec<usize>; LIMIT as usize] = std::array::from_fn(|_| Vec::new());
    // 先找四邻接边缘，只向边缘附近扩展；海洋及大片内部不用传播距离。
    let mut seed = |a: usize, b: usize| {
        if (field[a] ^ field[b]) < 0 {
            for i in [a, b] {
                if field[i].abs() == LIMIT {
                    field[i] = field[i].signum() * UNIT;
                    fronts[UNIT as usize].push(i);
                }
            }
        }
    };
    for row in (0..ids.len()).step_by(width) {
        seed(row, row + width - 1);
        for i in row..row + width - 1 {
            seed(i, i + 1);
        }
    }
    for i in width..ids.len() {
        seed(i - width, i);
    }
    for distance in UNIT..LIMIT {
        for i in std::mem::take(&mut fronts[distance as usize]) {
            if field[i].abs() != distance {
                continue;
            }
            let x = i % width;
            let left = if x > 0 { i - 1 } else { i + width - 1 };
            let right = if x + 1 < width { i + 1 } else { i + 1 - width };
            let sign = field[i].signum();
            let mut visit = |n: usize, step: i8| {
                let old = field[n];
                let next = if old.signum() == sign {
                    distance + step
                } else {
                    step
                };
                if next < old.abs() {
                    field[n] = old.signum() * next;
                    fronts[next as usize].push(n);
                }
            };
            visit(left, UNIT);
            visit(right, UNIT);
            if i >= width {
                visit(i - width, UNIT);
                visit(left - width, DIAGONAL);
                visit(right - width, DIAGONAL);
            }
            if i < ids.len() - width {
                visit(i + width, UNIT);
                visit(left + width, DIAGONAL);
                visit(right + width, DIAGONAL);
            }
        }
    }
    field
        .into_iter()
        .map(|d| (i16::from(d) + 128) as u8)
        .collect()
}

/// 从已探索顶点向羊皮延展高度，六格内降到零；未知原始高度不参与延展。
pub(crate) fn relief(
    ids: &[u32],
    known: &[bool],
    width: usize,
    grid_width: usize,
    ground: &[f32],
) -> Vec<f32> {
    const PASSES: u8 = 6;
    let height = ids.len() / width;
    let rows = ground.len() / grid_width;
    let period = grid_width - 1;
    let mut field = Vec::with_capacity(ground.len());
    for (y, row) in ground.chunks_exact(grid_width).enumerate() {
        let map_y = (y * height / (rows - 1)).min(height - 1);
        for (x, &altitude) in row[..period].iter().enumerate() {
            let id = ids[map_y * width + x * width / period] as usize;
            field.push(if known.get(id) == Some(&true) {
                (0, altitude)
            } else {
                (PASSES, 0.0)
            });
        }
    }
    let mut next = field.clone();
    for pass in 1..PASSES {
        for (i, &(reached, _)) in field.iter().enumerate() {
            if reached < pass {
                continue;
            }
            let mut sum = 0.0;
            let mut n = 0;
            let x = i % period;
            let y = i / period;
            for row in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for column in [(x + period - 1) % period, x, (x + 1) % period] {
                    let (step, altitude) = field[row * period + column];
                    if step < pass {
                        sum += altitude;
                        n += 1;
                    }
                }
            }
            if n > 0 {
                next[i] = (pass, sum / n as f32);
            }
        }
        field.copy_from_slice(&next);
    }
    field
        .chunks_exact(period)
        .flat_map(|row| row.iter().chain(&row[..1]))
        .map(|&(step, altitude)| {
            let t = f32::from(step) / f32::from(PASSES);
            altitude * (1.0 - t * t * (3.0 - 2.0 * t))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_surface_can_only_show_a_subset_of_the_current_map_and_view() {
        let old = SurfaceKey {
            generation: 1,
            grid: [3, 2],
            known: vec![false, true, false],
        };
        let mut current = old.clone();
        current.known[2] = true;
        assert!(old.can_show_in(&current));
        current.known[1] = false;
        assert!(!old.can_show_in(&current));
        current = old.clone();
        current.known.truncate(1);
        assert!(!old.can_show_in(&current));
        current = old.clone();
        current.generation += 1;
        assert!(!old.can_show_in(&current));
        current = old.clone();
        current.grid = [4, 2];
        assert!(!old.can_show_in(&current));
    }

    #[test]
    fn distances_feather_diagonals_wrap_and_keep_small_islands() {
        let width = 40;
        let mut ids = vec![0; width * 9];
        for y in 2..7 {
            for x in [0, 1, 2, width - 1, width - 2] {
                ids[y * width + x] = 1;
            }
        }
        ids[4 * width + 20] = 1;
        let field = rim(&ids, &[false, true], width);
        let at = |x, y| field[y * width + x];
        assert_eq!(at(2, 4), 128 + UNIT as u8);
        assert_eq!(at(width - 1, 4), at(1, 4));
        assert_eq!(at(0, 4), 128 + 3 * UNIT as u8);
        assert_eq!(at(3, 1), 128 - DIAGONAL as u8);
        assert_eq!(at(20, 4), 128 + UNIT as u8);
        assert_eq!(at(19, 4), 128 - UNIT as u8);
    }

    #[test]
    fn parchment_relief_extends_known_height_only_and_joins_the_seam() {
        let width = 18;
        let mut ids = vec![0; width * 3];
        for row in ids.chunks_exact_mut(width) {
            row[0] = 1;
        }
        let mut heights = vec![400.0; (width + 1) * 3];
        for row in heights.chunks_exact_mut(width + 1) {
            row[0] = 18.0;
        }
        let first = relief(&ids, &[false, true], width, width + 1, &heights);
        for row in heights.chunks_exact_mut(width + 1) {
            row[1..].fill(0.0);
        }
        assert_eq!(
            first,
            relief(&ids, &[false, true], width, width + 1, &heights)
        );
        assert_eq!(first[0], 18.0);
        assert_eq!(first[0], first[width]);
        assert_eq!(first[1], first[width - 1]);
        assert!(first[1] > first[2] && first[2] > first[3]);
        assert_eq!(first[6], 0.0);
    }
}
