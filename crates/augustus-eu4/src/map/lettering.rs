// SPDX-License-Identifier: GPL-3.0-only

//! 在地图坐标中沿真实像素截面寻找文字中线。省名共用静态布局，同国的近邻领土共用国名。
use super::ProvinceMap;
use std::collections::{BTreeMap, HashMap};

/// 两岸之间的短水道只用于排国名；海域、省份和游戏所有权保持原样。
#[derive(Debug, Default)]
pub(super) struct InkStraits {
    water: Vec<bool>,
    cols: usize,
    banks: HashMap<usize, Vec<(u32, u32)>>,
}

impl ProvinceMap {
    pub(crate) fn prepare_ink_straits(&mut self, water: Vec<bool>) {
        const STEP: usize = 2;
        let w = self.summary.width as usize;
        let h = self.summary.height as usize;
        let cols = w.div_ceil(STEP);
        let rows = h.div_ceil(STEP);
        let mut water_links = std::collections::HashSet::new();
        let mut banks = HashMap::<usize, Vec<(u32, u32)>>::new();
        let sample = |x: usize, y: usize| self.pixels[(y * STEP) * w + x * STEP];
        for y in 0..rows {
            for x in 0..cols {
                let left = sample(x, y);
                if left == 0 || water[left as usize] {
                    continue;
                }
                for (dx, dy) in [(1isize, 0isize), (0, 1), (1, 1), (-1, 1)] {
                    let cap = if dx != 0 && dy != 0 { 9 } else { 13 };
                    let mut cells = [0usize; 13];
                    for n in 1..=cap {
                        let yy = (y as isize + dy * n as isize) as usize;
                        if yy >= rows {
                            break;
                        }
                        let xx = (x as isize + dx * n as isize).rem_euclid(cols as isize) as usize;
                        let right = sample(xx, yy);
                        if !water[right as usize] {
                            if right != 0 {
                                let pair = (left.min(right), left.max(right));
                                if n > 1 && left != right {
                                    water_links.insert(pair);
                                }
                                for cell in &cells[..n - 1] {
                                    let list = banks.entry(*cell).or_default();
                                    if !list.contains(&pair) {
                                        list.push(pair);
                                    }
                                }
                            }
                            break;
                        }
                        cells[n - 1] = yy * cols + xx;
                    }
                }
            }
        }
        // 陆上的距离再短也不跨过他国省份。隐式近邻须有两岸之间连续的水像素。
        self.nearby.retain(|&(a, b, _)| {
            water_links.contains(&(a, b)) || self.sea_crossings.contains_key(&(a, b))
        });
        // 相邻国家地块可合排，不能因为两个海岸像素近就把两座大岛或两个大区接成一片。
        let mut mass: Vec<u32> = (0..water.len() as u32).collect();
        for &(a, b) in &self.land_contacts {
            if !water[a as usize] && !water[b as usize] {
                let x = root(&mut mass, a);
                let y = root(&mut mass, b);
                mass[x as usize] = y;
            }
        }
        let mut sizes = vec![0usize; mass.len()];
        for &p in &self.mapped_ids {
            let m = root(&mut mass, p);
            sizes[m as usize] += 1;
        }
        // 单省岛只挂在最近的大块陆地，不能当成连接两岸的跳板。
        let mut nearest = HashMap::<u32, (i32, u32)>::new();
        for &(a, b, d) in &self.nearby {
            if water[a as usize]
                || water[b as usize]
                || self.regions.region(a) != self.regions.region(b)
            {
                continue;
            }
            let (ma, mb) = (mass[a as usize], mass[b as usize]);
            for (small, large) in [(ma, mb), (mb, ma)] {
                if sizes[small as usize] == 1 && sizes[large as usize] > 1 {
                    let entry = nearest.entry(small).or_insert((d, large));
                    *entry = (*entry).min((d, large));
                }
            }
        }
        self.nearby.retain(|&(a, b, _)| {
            if water[a as usize] || water[b as usize] {
                return false;
            }
            let (ra, rb) = (self.regions.region(a), self.regions.region(b));
            let (ma, mb) = (mass[a as usize], mass[b as usize]);
            let coast = |m| nearest.get(&m).map(|v| v.1).unwrap_or(m);
            self.sea_crossings.contains_key(&(a, b))
                || ra == rb
                    && (ra == 0
                        || ma == mb
                        || coast(ma) == coast(mb)
                        || sizes[ma as usize] == 1
                            && sizes[mb as usize] == 1
                            && !nearest.contains_key(&ma)
                            && !nearest.contains_key(&mb))
        });
        self.ink_straits = InkStraits { water, cols, banks };
    }

    /// 在两岸属同一组时，水道可以容纳连接两岸的国名字形。
    pub fn ink_region(&self, x: usize, y: usize, regions: &[u32]) -> u32 {
        let province = self.pixels[y * self.summary.width as usize + x] as usize;
        let s = &self.ink_straits;
        if s.water.get(province) == Some(&true)
            && let Some(banks) = s.banks.get(&((y / 2) * s.cols + x / 2))
        {
            for &(a, b) in banks {
                let region = regions[a as usize];
                if region != 0 && region == regions[b as usize] {
                    return region;
                }
            }
        }
        regions[province]
    }
}

#[derive(Clone, Debug)]
pub struct InkPath {
    pub id: u32,
    pub group: u32,
    pub text: String,
    pub spine: Vec<[f32; 2]>,
    pub height: f32,
    /// 地块包围框的像素索引，顺序为左、上、右、下，包含右侧和下侧。
    pub bounds: [i32; 4],
}

/// 一批文字与其对应的省份分组快照；同一份分组用于路径选择和最终字形贴地。
pub struct InkLayout {
    pub paths: Vec<InkPath>,
    pub groups: Vec<u32>,
}

#[derive(Default)]
struct Territory {
    bounds: [i32; 4],
    count: usize,
    regions: BTreeMap<u32, usize>,
    members: Vec<u32>,
}
impl Territory {
    fn dominant_region(&self) -> u32 {
        self.regions
            .iter()
            .max_by_key(|(id, n)| (**n, std::cmp::Reverse(**id)))
            .map_or(0, |(&id, _)| id)
    }
}

fn root(table: &mut [u32], mut a: u32) -> u32 {
    while table[a as usize] != a {
        table[a as usize] = table[table[a as usize] as usize];
        a = table[a as usize];
    }
    a
}

impl ProvinceMap {
    pub fn ink_paths(&self, owners: Option<&[u32]>) -> Vec<InkPath> {
        self.letter_paths(owners, &BTreeMap::new(), |_, _| (String::new(), 7.))
            .paths
    }

    pub(crate) fn letter_paths(
        &self,
        owners: Option<&[u32]>,
        capitals: &BTreeMap<u32, u32>,
        label: impl Fn(u32, Option<&str>) -> (String, f32) + Sync,
    ) -> InkLayout {
        let mut ids: Vec<u32> = (0..self.ink_bounds.len() as u32).collect();
        if let Some(owner) = owners {
            for (a, b) in self
                .adjacent_pairs()
                .iter()
                .copied()
                .chain(self.nearby.iter().map(|&(a, b, _)| (a, b)))
            {
                if owner[a as usize] != 0 && owner[a as usize] == owner[b as usize] {
                    let x = root(&mut ids, a);
                    let y = root(&mut ids, b);
                    ids[x as usize] = y;
                }
            }
            for i in 0..ids.len() {
                ids[i] = root(&mut ids, i as u32);
            }
        }
        let (w, h) = (self.summary.width as i32, self.summary.height as i32);
        let mut groups = BTreeMap::<u32, Territory>::new();
        for &id in self.mapped_province_ids() {
            if id == 0 || owners.is_some_and(|t| t[id as usize] == 0) {
                continue;
            }
            let b = self.ink_bounds[id as usize];
            let group = groups.entry(ids[id as usize]).or_insert_with(|| Territory {
                bounds: b,
                ..Default::default()
            });
            group.count += 1;
            if owners.is_some() {
                group.members.push(id);
                let region = self.regions.region(id);
                if region != 0 {
                    *group.regions.entry(region).or_default() += 1;
                }
            }
            let g = &mut group.bounds;
            let shift = (((g[0] + g[2] - b[0] - b[2]) as f32 / (2 * w) as f32).round() as i32) * w;
            g[0] = g[0].min(b[0] + shift);
            g[2] = g[2].max(b[2] + shift);
            g[1] = g[1].min(b[1]);
            g[3] = g[3].max(b[3]);
        }
        // 首都决定本土；没有有效首都时，省份最多的一块仍保留普通国名。
        let mut homes = BTreeMap::new();
        if let Some(owners) = owners {
            for (&key, group) in &groups {
                let owner = owners[key as usize];
                let seat = capitals
                    .get(&owner)
                    .copied()
                    .filter(|&p| ids.get(p as usize) == Some(&key));
                let rank = (seat.is_some(), group.count, std::cmp::Reverse(key));
                let home_region = seat
                    .map(|p| self.regions.region(p))
                    .filter(|&r| r != 0)
                    .unwrap_or_else(|| group.dominant_region());
                let home = homes.entry(owner).or_insert((rank, key, home_region));
                if rank > home.0 {
                    *home = (rank, key, home_region);
                }
            }
        }
        let group_at = |x: f32, y: f32| -> u32 {
            let y = y.floor() as i32;
            if y < 0 || y >= h {
                return 0;
            }
            let x = (x.floor() as i32).rem_euclid(w) as usize;
            if owners.is_some() {
                self.ink_region(x, y as usize, &ids)
            } else {
                self.pixels[y as usize * w as usize + x]
            }
        };
        let solve = |(&key, group): (&u32, &Territory)| {
            let id = owners.map_or(key, |t| t[key as usize]);
            // 不为离散的一省飞地重复标国名；单省国家的主体仍有名称。
            if group.count < 2 && homes.get(&id).is_some_and(|&(_, main, _)| key != main) {
                return None;
            }
            let b = group.bounds;
            let center = [
                (b[0] + b[2] + 1) as f32 * 0.5,
                (b[1] + b[3] + 1) as f32 * 0.5,
            ];
            let size = [(b[2] - b[0] + 1) as f32, (b[3] - b[1] + 1) as f32];
            let mut best = 0.;
            let mut result = None;
            let region = group.dominant_region();
            let away = homes.get(&id).and_then(|&(_, main, home_region)| {
                if key != main && home_region != 0 && home_region != region {
                    self.regions.key(region)
                } else {
                    None
                }
            });
            let (text, aspect) = label(id, away);
            let capital = capitals
                .get(&id)
                .copied()
                .filter(|&p| ids.get(p as usize) == Some(&key));
            let cache_key = (group.members.clone(), id, capital, text.clone());
            if owners.is_some()
                && let Some(path) = self.ink_cache.lock().unwrap().get(&cache_key)
            {
                return Some(path.clone());
            }
            let aspect = aspect.max(1.);
            let mut seat = capitals
                .get(&id)
                .filter(|p| ids.get(**p as usize) == Some(&key))
                .and_then(|p| self.province_anchor(*p))
                .map(|[x, y]| {
                    let x = x as f32 + 0.5;
                    [
                        x + ((center[0] - x) / w as f32).round() * w as f32,
                        y as f32 + 0.5,
                    ]
                });
            // 对整片领土求局部覆盖率，海峡和狭小海湾不把一个国名截成两半。
            let silhouette = if owners.is_some() && size[0].min(size[1]) >= 25. {
                Some(Silhouette::sample(b, |x, y| group_at(x, y) == key))
            } else {
                None
            };
            let inside = |x: f32, y: f32| {
                silhouette
                    .as_ref()
                    .map_or_else(|| group_at(x, y) == key, |s| s.contains(x, y))
            };
            // 国名的方向和中心取自整块领土的面积，不让一个宽半岛抢走整行字。
            let mut centroid = center;
            let mut axis = 0.;
            let mut elongation = 0.;
            let mut angles = vec![0f32, 0.44, -0.44, 0.88, -0.88, 1.32, -1.32];
            if owners.is_some() {
                let stride = (size[0].max(size[1]) / 76.).clamp(1., 8.) as usize;
                let (mut n, mut sx, mut sy, mut xx, mut xy, mut yy) = (0f32, 0., 0., 0., 0., 0.);
                for y in (b[1]..=b[3]).step_by(stride) {
                    for x in (b[0]..=b[2]).step_by(stride) {
                        let px = x as f32 + 0.5;
                        let py = y as f32 + 0.5;
                        if group_at(px, py) != key {
                            continue;
                        }
                        let (u, v) = (px - center[0], py - center[1]);
                        n += 1.;
                        sx += u;
                        sy += v;
                        xx += u * u;
                        xy += u * v;
                        yy += v * v;
                    }
                }
                if n > 1. {
                    centroid = [center[0] + sx / n, center[1] + sy / n];
                    xx -= sx * sx / n;
                    xy -= sx * sy / n;
                    yy -= sy * sy / n;
                    axis = 0.5 * (2. * xy).atan2(xx - yy);
                    elongation = (xx - yy).hypot(2. * xy) / (xx + yy).max(1.);
                    angles.extend([axis, axis - 0.19, axis + 0.19]);
                    // 领土隔海相望时，让国名靠向首都所在的一岸；连续大陆只按其形状排字。
                    seat = seat.filter(|p| {
                        (0..9)
                            .filter(|&i| {
                                let t = (i as f32 + 0.5) / 9.;
                                let x = ((centroid[0] + t * (p[0] - centroid[0])).floor() as i32)
                                    .rem_euclid(w) as usize;
                                let y = (centroid[1] + t * (p[1] - centroid[1])).floor() as usize;
                                let province = self.pixels[y * w as usize + x] as usize;
                                self.ink_straits.water.get(province) == Some(&true)
                            })
                            .count()
                            >= 3
                    });
                    if let Some(p) = seat {
                        let a = (centroid[1] - p[1]).atan2(centroid[0] - p[0]);
                        angles.push(a);
                    }
                }
            }
            for angle in angles {
                let (sn, cs) = angle.sin_cos();
                let width = size[0] * cs.abs() + size[1] * sn.abs();
                let depth = size[0] * sn.abs() + size[1] * cs.abs();
                let step = (depth / 110.).clamp(0.5, 2.);
                let point =
                    |x: f32, y: f32| [center[0] + cs * x - sn * y, center[1] + sn * x + cs * y];
                let mut slices: Vec<[f32; 3]> = Vec::with_capacity(13);
                let mut prev =
                    seat.map_or(0., |p| -sn * (p[0] - center[0]) + cs * (p[1] - center[1]));
                for i in 0..13 {
                    let ax = ((i as f32 + 0.5) / 13. - 0.5) * width * 0.96;
                    let (mut span, mut mid, mut quality) = (0., 0., 0.);
                    let mut y = -depth * 0.5;
                    let mut start = y;
                    while y <= depth * 0.5 + step {
                        let p = point(ax, y);
                        if y <= depth * 0.5 && inside(p[0], p[1]) {
                            y += step;
                            continue;
                        }
                        let len = y - start;
                        let at = (y + start - step) * 0.5;
                        let score = len / (1. + (at - prev).abs() / depth.max(1.));
                        if len > 0. && score > quality {
                            span = len;
                            mid = at;
                            quality = score;
                        }
                        y += step;
                        start = y;
                    }
                    if span < 0.5 {
                        slices.clear();
                        continue;
                    }
                    slices.push([ax, mid, span]);
                    prev = mid;
                    // 一段缓弧穿过各截面，而非让字形随每个海湾或内湖急转。
                    for first in 0..slices.len().saturating_sub(2) {
                        let part = &slices[first..];
                        let last = part.len() - 1;
                        let x0 = part[0][0];
                        let y0 = part[0][1];
                        let dx = ax - x0;
                        let dy = mid - y0;
                        let mut numerator = 0.;
                        let mut denom = 0.;
                        for [x, y, _] in part {
                            let t = (x - x0) / dx;
                            let k = 4. * t * (1. - t);
                            numerator += (y - y0 - t * dy) * k;
                            denom += k * k;
                        }
                        let cap = dx * if owners.is_some() { 0.15 } else { 0.115 };
                        let arch = (numerator / denom.max(1e-5)).clamp(-cap, cap);
                        let length = dx.hypot(dy);
                        let inclination = (sn * dx + cs * dy).abs() / length;
                        // 直线可在横截面的共同空间内平移，不必穿过两端的截面中心。
                        let gentle = if owners.is_none() && aspect >= 8. {
                            arch.clamp(-dx * 0.035, dx * 0.035)
                        } else {
                            0.
                        };
                        for index in 0..(if gentle != 0. && gentle != arch { 3 } else { 2 }) {
                            let bend = [0., arch, gentle][index];
                            let line = |t: f32| y0 + t * dy + 4. * t * (1. - t) * bend;
                            let (mut low, mut high) = (f32::NEG_INFINITY, f32::INFINITY);
                            for [x, y, span] in part {
                                let offset = y - line((x - x0) / dx);
                                low = low.max(offset - span * 0.5);
                                high = high.min(offset + span * 0.5);
                            }
                            let shift = (low + high) * 0.5;
                            let mut height = (high - low) * 0.81 * dx / length;
                            if height <= 0. {
                                continue;
                            }
                            let middle = point(x0 + dx * 0.5, line(0.5) + shift);
                            let major_miss = (angle + dy.atan2(dx) - axis).sin().powi(2);
                            let off_center = ((middle[0] - centroid[0]) / size[0].max(1.))
                                .hypot((middle[1] - centroid[1]) / size[1].max(1.));
                            let orientation_cost = if owners.is_some() {
                                1. + 1.35 * elongation * major_miss
                                    + 1.8 * off_center
                                    + seat.map_or(0., |p| {
                                        let mx = middle[0] - p[0];
                                        let my = middle[1] - p[1];
                                        let direction = angle + dy.atan2(dx);
                                        // 在可容纳整行的候选中优先采用首都所在一岸。
                                        (mx * direction.sin() - my * direction.cos()).abs()
                                            / size[0].hypot(size[1])
                                            * 3.6
                                    })
                                    + 0.22 * (1. - elongation) * inclination * inclination
                            } else {
                                1. + inclination * inclination * 0.65
                            };
                            // 国名跟随领土截面的整体趋势；宽地块的小幅不规则不改变基线。
                            let bend_cost = if bend == 0. {
                                1.
                            } else if owners.is_some() {
                                0.96 + 0.25 * (bend / length).abs()
                            } else if aspect >= 8.
                                && bend.abs() <= dx * 0.035
                                && bend.abs() >= dx * 0.008
                            {
                                0.91
                            } else if height < length * 0.20 {
                                1. + 0.4 * (bend / length).abs()
                            } else {
                                1.17 + (bend / length).abs()
                            };
                            let merit = |h: f32| {
                                let extent = if owners.is_some() {
                                    length.min(h * aspect) * length.sqrt()
                                } else {
                                    length * h.min(length * 0.38).sqrt()
                                };
                                extent / (orientation_cost * bend_cost)
                            };
                            if merit(height) <= best {
                                continue;
                            }
                            let at = |t: f32| point(x0 + dx * t, line(t) + shift);
                            let n = (length / 1.5).ceil().max(1.) as usize;
                            // 两端截面合适并不表示中间的海湾也放得下首字的大写笔画。
                            let fits = |h: f32| {
                                (0..=n).all(|j| {
                                    let t = j as f32 / n as f32;
                                    let p = at(t);
                                    let slope = dy + 4. * (1. - 2. * t) * bend;
                                    let len = dx.hypot(slope);
                                    let normal = [
                                        (-sn * dx - cs * slope) / len,
                                        (cs * dx - sn * slope) / len,
                                    ];
                                    [-0.5, -0.25, 0., 0.25, 0.5].into_iter().all(|k| {
                                        inside(p[0] + normal[0] * h * k, p[1] + normal[1] * h * k)
                                    })
                                })
                            };
                            while merit(height) > best && height > 0.15 && !fits(height) {
                                height *= 0.78;
                            }
                            let score = merit(height);
                            if score <= best || height <= 0.15 {
                                continue;
                            }
                            let mut spine = if bend == 0. {
                                vec![at(0.), at(1.)]
                            } else {
                                (0..=last).map(|i| at(i as f32 / last as f32)).collect()
                            };
                            if spine[0][0] > spine.last().unwrap()[0] {
                                spine.reverse();
                            }
                            best = score;
                            result = Some((spine, height));
                        }
                    }
                }
            }
            let path = result
                .or_else(|| {
                    self.province_anchor(key).map(|[x, y]| {
                        (
                            vec![
                                [x as f32 + 0.15, y as f32 + 0.5],
                                [x as f32 + 0.85, y as f32 + 0.5],
                            ],
                            0.65,
                        )
                    })
                })
                .map(|(spine, height)| InkPath {
                    id,
                    group: key,
                    text,
                    spine,
                    height,
                    bounds: b,
                })?;
            if owners.is_some() {
                let mut cache = self.ink_cache.lock().unwrap();
                if cache.len() >= 16000 {
                    cache.clear();
                }
                cache.insert(cache_key, path.clone());
            }
            Some(path)
        };
        let entries: Vec<_> = groups.iter().collect();
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8);
        let paths = std::thread::scope(|scope| {
            entries
                .chunks(entries.len().div_ceil(threads).max(1))
                .map(|chunk| {
                    scope.spawn(|| chunk.iter().copied().filter_map(&solve).collect::<Vec<_>>())
                })
                .collect::<Vec<_>>()
                .into_iter()
                .flat_map(|job| job.join().expect("map lettering worker"))
                .collect()
        });
        InkLayout {
            paths,
            groups: if owners.is_some() { ids } else { Vec::new() },
        }
    }
}

/// 只平滑国名的排版轮廓。积分图让每次面积取样不随半径增加工作量。
struct Silhouette {
    origin: [i32; 2],
    step: f32,
    cols: usize,
    rows: usize,
    cells: Vec<bool>,
}

impl Silhouette {
    fn sample(b: [i32; 4], contains: impl Fn(f32, f32) -> bool) -> Self {
        let (w, h) = ((b[2] - b[0] + 1) as usize, (b[3] - b[1] + 1) as usize);
        let unit = w.max(h).div_ceil(170).clamp(1, 7);
        let (cols, rows) = (w.div_ceil(unit), h.div_ceil(unit));
        let mut cells = vec![false; cols * rows];
        let mut sum = vec![0u32; (cols + 1) * (rows + 1)];
        for y in 0..rows {
            let mut row = 0;
            for x in 0..cols {
                let own = contains(
                    b[0] as f32 + (x as f32 + 0.5) * unit as f32,
                    b[1] as f32 + (y as f32 + 0.5) * unit as f32,
                );
                cells[y * cols + x] = own;
                row += u32::from(own);
                sum[(y + 1) * (cols + 1) + x + 1] = row + sum[y * (cols + 1) + x + 1];
            }
        }
        let radius = ((w.min(h) as f32 * 0.10).clamp(2., 20.) / unit as f32).ceil() as usize;
        for y in 0..rows {
            for x in 0..cols {
                let (l, r) = (x.saturating_sub(radius), (x + radius + 1).min(cols));
                let (t, d) = (y.saturating_sub(radius), (y + radius + 1).min(rows));
                let n = sum[d * (cols + 1) + r] + sum[t * (cols + 1) + l]
                    - sum[t * (cols + 1) + r]
                    - sum[d * (cols + 1) + l];
                cells[y * cols + x] |= n as f32 > (2 * radius + 1).pow(2) as f32 * 0.46;
            }
        }
        Self {
            origin: [b[0], b[1]],
            step: unit as f32,
            cols,
            rows,
            cells,
        }
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        let x = ((x - self.origin[0] as f32) / self.step).floor() as i32;
        let y = ((y - self.origin[1] as f32) / self.step).floor() as i32;
        x >= 0
            && y >= 0
            && (x as usize) < self.cols
            && (y as usize) < self.rows
            && self.cells[y as usize * self.cols + x as usize]
    }
}

/// 地图载入时一次性记录每省像素范围。
pub(super) fn bounds(pixels: &[u32], w: u32, n: usize) -> Vec<[i32; 4]> {
    let mut out = vec![[i32::MAX, i32::MAX, i32::MIN, i32::MIN]; n];
    for (y, row) in pixels.chunks_exact(w as usize).enumerate() {
        let mut x = 0;
        while x < row.len() {
            let start = x;
            let id = row[x];
            x += 1;
            while x < row.len() && row[x] == id {
                x += 1;
            }
            let b = &mut out[id as usize];
            b[0] = b[0].min(start as i32);
            b[2] = b[2].max(x as i32 - 1);
            b[1] = b[1].min(y as i32);
            b[3] = b[3].max(y as i32);
        }
    }
    out
}

/// 各省边缘每四个像素采一次样，登记相隔不超过二十四个地图像素的省对。
/// 一次计算供所有日期共用，只有当日同一所有者的省才合并为一个国名。
pub(super) fn nearby(ids: &[u32], w: usize) -> Vec<(u32, u32, i32)> {
    const STEP: usize = 4;
    const R: i32 = 24;
    let h = ids.len() / w;
    let cols = w.div_ceil(R as usize);
    let mut cells = vec![Vec::<(i32, i32, u32)>::new(); cols * h.div_ceil(R as usize)];
    let mut pairs = HashMap::new();
    for y in (0..h).step_by(STEP) {
        for x in (0..w).step_by(STEP) {
            let id = ids[y * w + x];
            if id == 0 {
                continue;
            }
            let xs = (x + STEP).min(w - 1);
            let ys = (y + STEP).min(h - 1);
            if [
                ids[y * w + xs],
                ids[ys * w + x],
                ids[ys * w + xs],
                ids[y.saturating_sub(STEP) * w + x],
                ids[y * w + x.saturating_sub(STEP)],
            ]
            .iter()
            .all(|&v| v == id)
            {
                continue;
            }
            let (cx, cy) = ((x / R as usize) as i32, (y / R as usize) as i32);
            for ny in (cy - 1).max(0)..=cy {
                for nx in cx - 1..=cx + 1 {
                    for &(ox, oy, other) in
                        &cells[ny as usize * cols + nx.rem_euclid(cols as i32) as usize]
                    {
                        if other == id {
                            continue;
                        }
                        let dx = (x as i32 - ox).abs();
                        let dx = dx.min(w as i32 - dx);
                        let dy = y as i32 - oy;
                        if dx * dx + dy * dy <= R * R {
                            let d = dx * dx + dy * dy;
                            let pair = pairs.entry((other.min(id), other.max(id))).or_insert(d);
                            *pair = (*pair).min(d);
                        }
                    }
                }
            }
            cells[cy as usize * cols + cx as usize].push((x as i32, y as i32, id));
        }
    }
    let mut pairs: Vec<_> = pairs.into_iter().map(|((a, b), d)| (a, b, d)).collect();
    pairs.sort_unstable();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::MapSummary;

    fn map(w: usize, h: usize, at: impl Fn(usize, usize) -> u32) -> ProvinceMap {
        let mut pixels = vec![0; w * h];
        for (i, p) in pixels.iter_mut().enumerate() {
            *p = at(i % w, i / w);
        }
        let ids = pixels
            .iter()
            .copied()
            .filter(|&id| id != 0)
            .collect::<std::collections::BTreeSet<_>>();
        let n = *ids.last().unwrap() as usize + 1;
        ProvinceMap {
            summary: MapSummary {
                width: w as u32,
                height: h as u32,
                defined_provinces: ids.len(),
                mapped_provinces: ids.len(),
                unassigned_pixels: 0,
            },
            defined_ids: ids.clone(),
            mapped_ids: ids,
            names: Default::default(),
            ink_bounds: bounds(&pixels, w as u32, n),
            nearby: nearby(&pixels, w),
            ink_cache: Default::default(),
            sea_crossings: Default::default(),
            regions: Default::default(),
            anchors: Default::default(),
            ink_straits: Default::default(),
            land_contacts: super::super::adjacency::calculate(&pixels, w as u32),
            neighbors: super::super::adjacency::calculate(&pixels, w as u32),
            pixels,
        }
    }

    #[test]
    fn offshore_island_cannot_join_two_mainlands_and_separate_regions_follow_the_capital() {
        let mut m = map(240, 72, |x, y| {
            if !(20..52).contains(&y) {
                8
            } else {
                match x {
                    18..44 => 1,
                    44..65 => 2,
                    72..80 => 3,
                    94..111 => 4,
                    111..130 => 5,
                    140..158 => 6,
                    158..186 => 7,
                    _ => 8,
                }
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("map");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(
            folder.join("districts.txt"),
            b"isles={ color={ 6 7 8 } 1 2 3 4 5 } mainland={ 6 7 }",
        )
        .unwrap();
        std::fs::write(folder.join("zones.txt"),b"islands_region={ areas={ isles } } coast_region={ monsoon={ 1 2 } areas={ mainland } }").unwrap();
        m.regions = crate::map::regions::LabelRegions::load(
            &crate::content::ContentRoot::new(dir.path()),
            "districts.txt",
            "zones.txt",
            9,
        )
        .unwrap();
        let mut water = vec![false; 9];
        water[8] = true;
        m.prepare_ink_straits(water);
        let owners = [0, 9, 9, 9, 9, 9, 9, 9, 0];
        let labels = |seat| {
            m.letter_paths(Some(&owners), &BTreeMap::from([(9, seat)]), |_, key| {
                (key.unwrap_or("home").to_owned(), 7.)
            })
        };
        let ink = labels(1);
        assert_eq!(ink.groups[1], ink.groups[3]);
        assert_ne!(ink.groups[1], ink.groups[4]);
        assert_ne!(ink.groups[4], ink.groups[6]);
        let name = |ink: &InkLayout, p: usize| {
            ink.paths
                .iter()
                .find(|r| r.group == ink.groups[p])
                .unwrap()
                .text
                .clone()
        };
        assert_eq!(
            [name(&ink, 1), name(&ink, 4), name(&ink, 6)],
            ["home", "home", "coast_region"]
        );
        let moved = labels(6);
        assert_eq!(
            [name(&moved, 1), name(&moved, 4), name(&moved, 6)],
            ["islands_region", "islands_region", "home"]
        );
        assert!(moved.paths.iter().all(|r| r.id == 9));
    }

    #[test]
    fn foreign_land_separates_names_even_when_the_borders_are_near() {
        let mut m = map(180, 60, |x, y| {
            if !(10..50).contains(&y) {
                0
            } else {
                match x {
                    15..40 => 1,
                    40..65 => 2,
                    65..77 => 3,
                    77..109 => 4,
                    109..140 => 5,
                    _ => 0,
                }
            }
        });
        m.prepare_ink_straits(vec![false; 6]);
        let divided = m.ink_paths(Some(&[0, 7, 7, 9, 7, 7]));
        assert_eq!(divided.iter().filter(|p| p.id == 7).count(), 2);
        let united = m.ink_paths(Some(&[0, 7, 7, 7, 7, 7]));
        assert_eq!(united.len(), 1);
    }

    #[test]
    fn room_for_a_straight_name() {
        let m = map(200, 100, |x, y| {
            let mid = 36. + 16. * (std::f32::consts::PI * x as f32 / 160.).sin();
            u32::from((15..175).contains(&x) && (y as f32 - mid).abs() < 30.)
        });
        let path = m.ink_paths(None).pop().unwrap();
        let a = path.spine[0];
        let b = *path.spine.last().unwrap();
        assert!((b[0] - a[0]).hypot(b[1] - a[1]) > 135.);
        for p in path.spine {
            assert!(
                ((p[1] - a[1]) * (b[0] - a[0]) - (p[0] - a[0]) * (b[1] - a[1])).abs() < 0.1,
                "wide land bent the baseline"
            );
        }
    }

    #[test]
    fn slender_bowed_territory_follows_a_shallow_arc() {
        let m = map(200, 86, |x, y| {
            let t = (x as f32 - 10.) / 178.;
            let spine = 29. + 52. * t * (1. - t);
            u32::from((10..189).contains(&x) && (y as f32 - spine).abs() < 7.)
        });
        let path = m.ink_paths(Some(&[0, 1])).pop().unwrap();
        assert!(path.spine.len() > 2);
        let a = path.spine[0];
        let b = *path.spine.last().unwrap();
        assert!(b[0] - a[0] > 147.);
    }

    #[test]
    fn name_uses_both_banks_but_not_a_foreign_land_corridor() {
        let mut m = map(154, 80, |x, y| {
            if !(20..60).contains(&y) || !(12..142).contains(&x) {
                0
            } else if (69..82).contains(&x) {
                3
            } else if x < 69 {
                1
            } else {
                2
            }
        });
        m.prepare_ink_straits(vec![false, false, false, true]);
        let p = m.ink_paths(Some(&[0, 7, 7, 0])).pop().unwrap();
        assert!(p.spine[0][0] < 38. && p.spine.last().unwrap()[0] > 116.);
        assert_eq!(m.ink_region(74, 40, &[0, 7, 7, 0]), 7);
        assert_eq!(m.ink_region(74, 40, &[0, 7, 9, 0]), 0);
        assert_eq!(m.ink_region(74, 11, &[0, 7, 7, 0]), 0);
        m.prepare_ink_straits(vec![false; 4]);
        assert_eq!(m.ink_region(74, 40, &[0, 7, 7, 9]), 9);
    }

    #[test]
    fn group_close_islands_not_distant_colonies_or_other_owners() {
        let m = map(224, 64, |x, y| {
            if !(16..48).contains(&y) {
                0
            } else {
                match x {
                    16..40 => 1,
                    49..72 => 2,
                    76..90 => 3,
                    144..176 => 4,
                    _ => 0,
                }
            }
        });
        let owners = [0, 77, 77, 88, 77];
        let named = m.letter_paths(Some(&owners), &BTreeMap::new(), |id, _| {
            (id.to_string(), 2.)
        });
        let homeland = named.paths.iter().find(|p| p.id == 77).unwrap();
        assert_eq!(homeland.bounds, [16, 16, 71, 47]);
        assert_eq!(named.paths.iter().filter(|p| p.id == 77).count(), 1);
        assert_eq!(named.paths.iter().filter(|p| p.id == 88).count(), 1);
        assert_ne!(named.groups[4], homeland.group);
    }
}
