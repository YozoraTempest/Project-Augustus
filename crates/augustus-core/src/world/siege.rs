// SPDX-License-Identifier: GPL-3.0-only

//! 要塞围城与驻军。
//!
//! 项目首都的围城等级最低为 2，和建筑 `fort_level` 取较大值。原版 `capital_city.fort_level` 为 1。
//! 围城惩罚和状态上限用这个较大值。驻军仍按首都的 1 条与各建筑的 `fort_level` 相加。
//! 人数 = 条数 × `GARRISON_SIZE` × (1000 + 国家 `garrison_size` 千分比) / 1000，向零截断。
//! 千分比只来自开局奇观的 `country_modifiers`，按奇观所在省份的当前所有者相加。
//! 同一修正名的多处来源在引擎写入时相加。1444 只有马里恩堡一处实测，加法按这条写入规则实现。
//! 理念、政体改革、特权、事件和省份 `local_garrison_size` 不接：内容侧没有这些来源，1444 也不生效。
//! 奇观易主后上限按新所有者重算，已经在营的人数不立刻下调，只在读档时截到当时上限。
//! 推进围城所需的是满员团数，不是当前驻军人数的三倍。
//! 真实等级大于 0 且当前驻军为 0 时要 1 个满员团。否则团数是
//! 等级 × `SIEGE_FORCE_NEEDED_MULTIPLIER` × (1000 + 国家 `garrison_size` 千分比) / 1000，
//! 向零截断，再乘 `GARRISON_SIZE`。省份 `local_garrison_size` 不接。不足时暂停，不退已有天数。
//! 驻军少于 `SIEGE_GARRISON_SURRENDER` 时同样要达到这个人数才当天结束。
//! 围攻军全部离开、撤退或继续行军时清除围城。交战当天暂停。
//! 换一个交战方时进度作废，与无要塞占领使用同一条项目规则。破墙次数一并清掉。
//! 阶段天数以双方的军事战术差调整 `DAYS_PER_SIEGE_PHASE`；防御和围城能力暂时没有来源。
//! 骰子 14 面。
//! 顺序是投降、疾病、破墙，然后才按 `< 5`、`< SIEGE_WIN - 8`、`< SIEGE_WIN - 6`、`< SIEGE_WIN - 4`、`< SIEGE_WIN` 分档。
//! 达到 `SIEGE_WIN` 投降。自然 1 造成疾病，除非修正后已经达到投降。
//! 破墙分 = 骰子 + 过时要塞项 / 2 + 炮兵加成 / 2。两项都再向零截断。次数未满 `MAX_BREACH` 且总点数未到投降才破墙。
//! 过时要塞项在攻方为空或要塞停用时为 0。国家 `fort_level` 还没有来源，调用处传 0，所以这项目前是 0。
//! 炮兵加成按当前围城一侧的有效炮兵兵力计算；将领取参战军队最高围城点数，封锁尚未接入。
//! 破墙：次数 +1，状态 +2。不改控制者，不改要塞等级。
//! 驻军按当前人数的整千数扣除：缺补给 10、缺粮 30、缺水及破墙 50、逃兵 100。
//! 疾病按 `SIEGE_DISEASE_IMPACT` 乘团的最大兵力 `REGIMENT_STRENGTH` 扣除。
//! 停用会立刻清空驻军，但不取消攻守反转。
//! 月度恢复以驻军上限为基数：上限 ×（城市 50‰ + 基础人力每点 10‰）/ 1000，向零截断后夹到上限。
//! 满员增量为 0，不扣人力池。围城进行中本月不恢复。
//! 启用且控制者是所有者才恢复，这是产品规则。
//! `expanded_infrastructure`、叛乱者倍率和国家 `global_garrison_growth` 没有数据来源，不接入。
//! 围城只改变控制者。状态上限是 `SIEGE_MEMORY + trunc(等级 * SIEGE_MEMORY_SCALED)`，向零截断。

use crate::DirtyDomains as D;
use std::collections::BTreeMap;

use crate::{
    Army, BuildingDefinition, Country, GameDate, ModifierAccumulator, ModifierBreakdown,
    ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money,
    OCCUPATION_PHASE_DAYS, Province, ProvinceKind, REGIMENT_STRENGTH, SiegeProgress, SiegeRoll,
    UnitKind, WorldError,
};

use crate::combat::thousandths;
use crate::events::{EventKind, EventSink, emit};

use super::World;

/// `GARRISON_SIZE`。
const GARRISON_SIZE: u32 = 1_000;
/// 项目规则：首都没有堡垒建筑时仍有 2 级防御。
const CAPITAL_FORT_MIN_LEVEL: u32 = 2;
/// `SIEGE_FORCE_NEEDED_MULTIPLIER`。
const SIEGE_FORCE_NEEDED_MULTIPLIER: u64 = 3;
/// `SIEGE_GARRISON_SURRENDER`。
const SIEGE_GARRISON_SURRENDER: u32 = 100;
/// `SIEGE_WIN`。
const SIEGE_WIN: u32 = 20;
/// `DAYS_PER_SIEGE_PHASE`。
const BASE_PHASE_DAYS: u32 = 30;
const MAX_TACTICS_TERM: i32 = 500;
/// 有战术差、没有防御或围城能力修正的最长阶段。存档中已累计天数必须小于该值。
pub(super) const MAX_SIEGE_PHASE_DAYS: u32 =
    BASE_PHASE_DAYS * (1_000 + MAX_TACTICS_TERM as u32) / 1_000;
/// `SIEGE_DISEASE_IMPACT`，以千分比保存。
const SIEGE_DISEASE_IMPACT_PERMILLE: u64 = 50;
/// `SIEGE_MEMORY`。
const SIEGE_MEMORY: u32 = 11;
/// `SIEGE_MEMORY_SCALED`，以千分比保存。
const SIEGE_MEMORY_SCALED_PERMILLE: u32 = 500;
/// `SIEGE_BONUS_SUPPLIES_SHORTAGE`。
const SIEGE_BONUS_SUPPLIES_SHORTAGE: u32 = 1;
/// `SIEGE_BONUS_FOOD_SHORTAGE`。
const SIEGE_BONUS_FOOD_SHORTAGE: u32 = 2;
/// `SIEGE_BONUS_WATER_SHORTAGE`。
const SIEGE_BONUS_WATER_SHORTAGE: u32 = 3;
/// `SIEGE_BONUS_DEFENDERS_DESERT`。
const SIEGE_BONUS_DEFENDERS_DESERT: u32 = 2;
/// `MAX_BREACH`。达到这次数后不再破墙，已有次数仍计入总点数。
const MAX_BREACH: u32 = 3;
/// 破墙分门槛。结算里的字面量，不跟骰面绑在一起。
const BREACH_SCORE: i64 = 14;
/// 破墙状态加成。千分槽里的字面量 2000，显示值是 2。
const BREACH_STATUS_BONUS: u32 = 2;
/// 炮兵可用等级的缺省底数。修正为 0 时上限就是它。
const ARTILLERY_LEVEL_CAP: i64 = 5;
/// `artillery_level_modifier` 缺省因子。修正为 0 时因子是 1000。
const ARTILLERY_LEVEL_FACTOR: i64 = 1_000;
/// 城市静态修正 `garrison_growth`，脚本 0.05，按千分位加一次。
const CITY_GARRISON_GROWTH_PERMILLE: u64 = 50;
/// 基础人力发展度每点的 `garrison_growth` 千分位。
const MANPOWER_GARRISON_GROWTH_PERMILLE: u64 = 10;
/// 围城骰面数。对 14 取余后加 1。
const SIEGE_DICE_SIDES: u32 = 14;

struct SiegeSide<'a> {
    lead: &'a str,
    members: &'a [&'a str],
    includes_owner: bool,
}

/// 围城等级和驻军条数分开算。等级取较大值，条数相加。
#[derive(PartialEq, Eq)]
pub(super) struct FortSources {
    pub level: u32,
    pub regiments: u32,
}

struct PhaseOutcome {
    result: SiegeRoll,
    status_bonus: u32,
    garrison_loss_per_thousand: u32,
    disease: bool,
    surrender: bool,
}

pub(super) fn fort_sources<'a>(
    province: &Province,
    id: u32,
    country: impl FnOnce(&str) -> Option<&'a Country>,
    buildings: &BTreeMap<String, BuildingDefinition>,
) -> FortSources {
    if province.kind != ProvinceKind::Land {
        return FortSources {
            level: 0,
            regiments: 0,
        };
    }
    let mut level = 0;
    let mut regiments: u32 = 0;
    if let Some(owner) = province.owner.as_deref()
        && country(owner).and_then(|country| country.capital) == Some(id)
    {
        level = CAPITAL_FORT_MIN_LEVEL;
        regiments = 1;
    }
    for building in &province.buildings {
        if let Some(definition) = buildings.get(building) {
            level = level.max(definition.fort_level);
            regiments = regiments.saturating_add(definition.fort_level);
        }
    }
    FortSources { level, regiments }
}

/// 人数 = 条数 × `GARRISON_SIZE` × (1000 + 千分比) / 1000，向零截断。
/// 千分比为负且乘积小于 0 时人数为 0。
pub(super) fn garrison_cap(regiments: u32, permille: i32) -> u32 {
    let men = ModifierBreakdown::rate(Money::ZERO, i64::from(permille))
        .apply(
            Money::from(GARRISON_SIZE) * Money::from(regiments),
            Money::ZERO,
        )
        .trunc();
    u32::try_from(men).unwrap_or(u32::MAX)
}

/// Country-wide contributions follow the current owner of the monument province.
pub(super) fn monument_garrison_modifiers<'a>(
    province_at: impl Fn(u32) -> Option<&'a Province> + 'a,
    monuments: &'a BTreeMap<u32, i32>,
) -> impl Iterator<Item = (&'a str, ModifierEntry)> {
    monuments.iter().filter_map(move |(&province, &permille)| {
        let owner = province_at(province)?.owner.as_deref()?;
        Some((
            owner,
            ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Monument { province },
                value: ModifierValue::Permille(i64::from(permille)),
            },
        ))
    })
}

pub(super) fn garrison_permille_by_owner<'a>(
    province_at: impl Fn(u32) -> Option<&'a Province> + 'a,
    monuments: &'a BTreeMap<u32, i32>,
) -> BTreeMap<String, i32> {
    let mut by_owner = BTreeMap::new();
    for (owner, entry) in monument_garrison_modifiers(province_at, monuments) {
        by_owner
            .entry(owner)
            .or_insert_with(|| ModifierAccumulator::new(ModifierKey::GarrisonSizeModifier))
            .push(entry);
    }
    by_owner
        .into_iter()
        .map(|(owner, modifiers)| {
            let breakdown = modifiers.finish();
            (owner.to_owned(), breakdown.permille_total as i32)
        })
        .collect()
}

fn province_garrison_permille(world: &World, id: u32) -> i32 {
    world
        .province_modifier_breakdown(id, ModifierKey::GarrisonSizeModifier)
        .map_or(0, |modifiers| modifiers.permille_total as i32)
}

/// `SIEGE_MEMORY + trunc(SIEGE_MEMORY_SCALED * level)`。向零截断，1 级是 11。
pub(super) fn max_siege_status(level: u32) -> u32 {
    SIEGE_MEMORY.saturating_add(level.saturating_mul(SIEGE_MEMORY_SCALED_PERMILLE) / 1_000)
}

fn breach_bonus(breach: u32) -> u32 {
    breach.min(MAX_BREACH)
}

pub(super) fn breach_count_allowed(breaches: u32) -> bool {
    breaches <= MAX_BREACH
}

/// 过时要塞项。攻方侧为空，或要塞停用时为 0。
/// 否则是 max(0, (攻击方 `fort_level` − max(省份要塞, 2)) / 2)，向零截断。
/// 破墙分还会把这一项再除以 2。国家 `fort_level` 还没有来源，结算传入 0。
fn obsolete_fort_term(
    has_attacker: bool,
    mothballed: bool,
    attacker_fort: i32,
    province_fort: i32,
) -> i32 {
    if !has_attacker || mothballed {
        return 0;
    }
    let gap = i64::from(attacker_fort) - i64::from(province_fort.max(2));
    i32::try_from((gap / 2).max(0)).unwrap_or(i32::MAX)
}

/// 炮兵加成。`strength` 是当前炮兵兵力千分比之和，满编一团是 1000。
/// `cap` 与 `factor` 用原始千分比。定义对象为空时二进制原样使用，虚函数体还没接。
/// `per` 为 0 时比值改用 `cap * 1000`。比值大于 0 且整除结果是 0 时，加成抬到 1。这一步在取较小值之后。
fn artillery_bonus(fort_level: i32, strength: i64, cap: i64, factor: i64) -> i64 {
    let per = i64::from(fort_level) / 2 + 1;
    let scaled = strength * factor / 1_000;
    let ratio = if per == 0 { cap * 1_000 } else { scaled / per };
    let mut bonus = cap.min(ratio / 1_000);
    if ratio > 0 && bonus == 0 {
        bonus = 1;
    }
    bonus
}

/// Shared by phase resolution, AI and the siege readout.
fn siege_artillery_bonus(fort_level: u32, strength: u64) -> i32 {
    let fort = i32::try_from(fort_level).unwrap_or(i32::MAX);
    let bonus = artillery_bonus(
        fort,
        i64::try_from(strength).unwrap(),
        ARTILLERY_LEVEL_CAP,
        ARTILLERY_LEVEL_FACTOR,
    );
    i32::try_from(bonus).unwrap_or(0)
}

/// 战术差。(攻方 − 守方) × 250 / 1000，再钳到 [-500, 500]。
/// 两边传入军事战术的千分值。
fn tactics_difference(attacker: i64, defender: i64) -> i32 {
    let term = attacker.saturating_sub(defender) / 4;
    let max = i64::from(MAX_TACTICS_TERM);
    term.clamp(-max, max) as i32
}

/// 阶段天数。百分比 = max(100, 1000 + 防御 + 本地防御 − 围城能力 − 战术差)。
/// 天数 = `DAYS_PER_SIEGE_PHASE` × 百分比 / 1000。百分比下限 100 时是 3 天。
fn phase_length_days(
    defensiveness: i32,
    local_defensiveness: i32,
    siege_ability: i32,
    tactics: i32,
) -> u32 {
    let percent = 1_000 + i64::from(defensiveness) + i64::from(local_defensiveness)
        - i64::from(siege_ability)
        - i64::from(tactics);
    let percent = percent.max(100);
    let days = i64::from(BASE_PHASE_DAYS) * percent / 1_000;
    u32::try_from(days).unwrap_or(u32::MAX)
}

/// 修正后的点数决定结果。分档相对 `SIEGE_WIN`，不把 4/11/13/15 写成常数。
/// 封锁和将领保持 0，不进总点数。炮兵用完整加成，过时要塞项用完整项；破墙分只用二者的一半。
fn phase_outcome(
    roll: u32,
    status: u32,
    fort_level: u32,
    breaches: u32,
    obsolete: i32,
    artillery: i32,
    leader: i32,
) -> PhaseOutcome {
    let total = i64::from(roll)
        + i64::from(status)
        + i64::from(breach_bonus(breaches))
        + i64::from(artillery)
        + i64::from(leader)
        + i64::from(obsolete)
        - i64::from(fort_level);
    if total >= i64::from(SIEGE_WIN) {
        return PhaseOutcome {
            result: SiegeRoll::Surrender,
            status_bonus: 0,
            garrison_loss_per_thousand: 0,
            disease: false,
            surrender: true,
        };
    }
    if roll == 1 {
        return PhaseOutcome {
            result: SiegeRoll::Disease,
            status_bonus: 0,
            garrison_loss_per_thousand: 0,
            disease: true,
            surrender: false,
        };
    }
    let score = i64::from(roll) + i64::from(obsolete) / 2 + i64::from(artillery) / 2;
    if score >= BREACH_SCORE && breaches < MAX_BREACH {
        return PhaseOutcome {
            result: SiegeRoll::Breach,
            status_bonus: BREACH_STATUS_BONUS,
            garrison_loss_per_thousand: 50,
            disease: false,
            surrender: false,
        };
    }
    let total = u32::try_from(total).unwrap_or(0);
    let (result, status_bonus, garrison_loss_per_thousand) = if total < 5 {
        (SiegeRoll::StatusQuo, 0, 0)
    } else if total < SIEGE_WIN.saturating_sub(8) {
        (
            SiegeRoll::SuppliesShortage,
            SIEGE_BONUS_SUPPLIES_SHORTAGE,
            10,
        )
    } else if total < SIEGE_WIN.saturating_sub(6) {
        (SiegeRoll::FoodShortage, SIEGE_BONUS_FOOD_SHORTAGE, 30)
    } else if total < SIEGE_WIN.saturating_sub(4) {
        (SiegeRoll::WaterShortage, SIEGE_BONUS_WATER_SHORTAGE, 50)
    } else {
        (
            SiegeRoll::DefendersDesert,
            SIEGE_BONUS_DEFENDERS_DESERT,
            100,
        )
    };
    PhaseOutcome {
        result,
        status_bonus,
        garrison_loss_per_thousand,
        disease: false,
        surrender: false,
    }
}

/// 驻军损失按整千计算，不足一千的尾数不参与。
fn phase_garrison_loss(men: u32, loss_per_thousand: u32) -> u32 {
    men / 1_000 * loss_per_thousand
}

fn next_status(status: u32, bonus: u32, fort_level: u32) -> u32 {
    status
        .saturating_add(bonus)
        .min(max_siege_status(fort_level))
}

/// 所需满员团数换成人数。驻军为 0 时是 1 个团。否则先按等级截断团数，再乘 `GARRISON_SIZE`。
fn required_men(level: u32, garrison: u32, permille: i32) -> u64 {
    let regiments: u64 = if garrison == 0 {
        1
    } else {
        let count = ModifierBreakdown::rate(Money::ZERO, i64::from(permille))
            .apply(
                Money::from(level) * Money::from(SIEGE_FORCE_NEEDED_MULTIPLIER),
                Money::ZERO,
            )
            .trunc();
        u64::try_from(count).unwrap_or(u64::MAX)
    };
    regiments.saturating_mul(u64::from(GARRISON_SIZE))
}

/// 疾病扣除的是最大兵力的百分之五，不是当前兵力。不足这一数额时扣到 0。
fn disease_loss(strength: u32) -> u32 {
    let loss = u64::from(REGIMENT_STRENGTH) * SIEGE_DISEASE_IMPACT_PERMILLE / 1_000;
    let loss = u32::try_from(loss).unwrap_or(strength);
    strength.min(loss)
}

impl World {
    pub(super) fn fort_sources_at(&self, id: u32) -> FortSources {
        let Some(province) = self.province(id) else {
            return FortSources {
                level: 0,
                regiments: 0,
            };
        };
        fort_sources(province, id, |tag| self.country(tag), &self.buildings)
    }

    /// 返回省份的围城等级，首都至少为 2；无要塞时返回 0。
    pub fn province_fort_level(&self, id: u32) -> u32 {
        self.fort_sources_at(id).level
    }

    pub fn province_garrison(&self, id: u32) -> Option<u32> {
        self.province(id).and_then(|province| province.garrison)
    }

    pub fn province_garrison_cap(&self, id: u32) -> u32 {
        garrison_cap(
            self.fort_sources_at(id).regiments,
            province_garrison_permille(self, id),
        )
    }

    /// 推进围城所需的人数。没有要塞时为空。
    /// 驻军为 0 时是 1 个满员团。否则按要塞等级换算团数，不按当前人数的三倍。
    pub fn artillery_bonus_at_siege(&self, id: u32, strength: u64) -> i32 {
        siege_artillery_bonus(self.province_fort_level(id), strength)
    }

    pub fn siege_required_men(&self, id: u32) -> Option<u64> {
        let level = self.province_fort_level(id);
        if level == 0 {
            return None;
        }
        let garrison = self.province_garrison(id).unwrap_or(0);
        Some(required_men(
            level,
            garrison,
            province_garrison_permille(self, id),
        ))
    }

    /// 省份当前围城的阶段长度。尚无围城时返回基础天数。
    pub fn siege_phase_days(&self, id: u32) -> u32 {
        let Some(province) = self.province(id) else {
            return BASE_PHASE_DAYS;
        };
        match (&province.siege, &province.controller) {
            (Some(siege), Some(controller)) => self.phase_days_for(&siege.besieger, controller),
            _ => BASE_PHASE_DAYS,
        }
    }

    fn phase_days_for(&self, attacker: &str, defender: &str) -> u32 {
        let tactics = self
            .country_military(attacker)
            .zip(self.country_military(defender))
            .map_or(0, |(attack, defense)| {
                tactics_difference(thousandths(attack.tactics), thousandths(defense.tactics))
            });
        phase_length_days(0, 0, 0, tactics)
    }

    pub fn province_siege(&self, id: u32) -> Option<&SiegeProgress> {
        self.province(id)
            .and_then(|province| province.siege.as_ref())
    }

    /// 从指定省份的军队中返回围城方的部队编号、攻陷百分比和 0 到 1 的阶段进度。
    /// 无要塞占领完成一个阶段即成功；有要塞围城暂停时概率为零。没有参与部队时返回空。
    pub fn siege_counter(&self, id: u32, armies: &[&Army]) -> Option<(Vec<u32>, u32, f64)> {
        let province = self.province(id)?;
        let siege = province.siege.as_ref();
        let (besieger, days, minimum) = if let Some(siege) = siege {
            (
                siege.besieger.as_str(),
                siege.days,
                self.siege_required_men(id)?,
            )
        } else {
            let occupation = province.occupation.as_ref()?;
            (
                occupation.occupier.as_str(),
                occupation.days,
                u64::from(REGIMENT_STRENGTH),
            )
        };
        let controller = province.controller.as_deref()?;
        let owner = province.owner.as_deref()?;
        let mut men = BTreeMap::new();
        for army in armies
            .iter()
            .filter(|army| self.can_besiege(army, id, controller))
        {
            *men.entry(army.country.clone()).or_default() += army.strength();
        }
        let groups = self.siege_groups(&men);
        let next = self
            .leading_side(&men, &groups, owner, minimum)
            .filter(|side| {
                self.battle_in_province(id).is_none() && self.same_war_side(side.lead, besieger)
            });
        let members = next.as_ref().map(|side| side.members).or_else(|| {
            groups
                .iter()
                .find(|group| group.contains(&besieger))
                .or_else(|| {
                    groups
                        .iter()
                        .find(|group| group.iter().all(|tag| self.same_war_side(tag, besieger)))
                })
                .map(Vec::as_slice)
        })?;
        let participants = armies
            .iter()
            .filter(|army| {
                members.contains(&army.country.as_str()) && self.can_besiege(army, id, controller)
            })
            .map(|army| army.id())
            .collect();
        let (chance, phase_days) = match (siege, next) {
            (None, _) => (100, OCCUPATION_PHASE_DAYS),
            (Some(siege), Some(side)) => {
                let chance = if province.garrison.unwrap_or(0) < SIEGE_GARRISON_SURRENDER {
                    100
                } else {
                    let leader = self.siege_general_pips(id, controller, side.members);
                    let artillery = self.siege_artillery_strength(id, controller, side.members);
                    let outcome = self.siege_phase_outcomes(
                        id,
                        siege.status,
                        siege.breaches,
                        leader,
                        artillery,
                    );
                    let wins = (1..=SIEGE_DICE_SIDES)
                        .filter(|&roll| outcome(roll).surrender)
                        .count();
                    wins as u32 * 100 / SIEGE_DICE_SIDES
                };
                (chance, self.phase_days_for(side.lead, controller))
            }
            (Some(_), None) => (0, self.siege_phase_days(id)),
        };
        Some((
            participants,
            chance,
            (f64::from(days) / f64::from(phase_days)).min(1.0),
        ))
    }

    /// 返回该国正在参与的省份围城进度。未参与时返回空。
    pub fn province_siege_for(&self, id: u32, country: &str) -> Option<&SiegeProgress> {
        let province = self.province(id)?;
        let siege = province.siege.as_ref()?;
        let controller = province.controller.as_deref()?;
        (self.same_war_side(country, &siege.besieger)
            && self
                .hostile_stopped_men(id, controller)
                .contains_key(country))
        .then_some(siege)
    }

    /// 停在省内、与控制者交战的兵力合计。
    pub fn besieging_men(&self, id: u32) -> u64 {
        let Some(controller) = self
            .province(id)
            .and_then(|province| province.controller.clone())
        else {
            return 0;
        };
        self.hostile_stopped_men(id, &controller).values().sum()
    }

    /// 停用立刻清空驻军。重新启用后靠每月恢复，不立即补满。
    pub(super) fn building_fort_levels(&self, id: u32) -> u32 {
        self.provinces[&id]
            .buildings
            .iter()
            .map(|building| self.buildings[building].fort_level)
            .sum()
    }

    pub fn set_country_fort_mothballed(
        &mut self,
        tag: &str,
        id: u32,
        mothballed: bool,
    ) -> Result<(), crate::EconomyError> {
        use crate::EconomyError;

        self.country(tag).ok_or(EconomyError::UnknownCountry)?;
        let province = self
            .province(id)
            .filter(|province| {
                self.active_provinces.contains(&id) && province.kind == ProvinceKind::Land
            })
            .ok_or(EconomyError::InvalidProvince)?;
        if province.owner.as_deref() != Some(tag) || province.controller.as_deref() != Some(tag) {
            return Err(EconomyError::NotOwnedAndControlled);
        }
        if self.building_fort_levels(id) == 0 {
            return Err(EconomyError::NoMaintainableFort);
        }
        self.set_fort_mothballed(id, mothballed)
            .map_err(|_| EconomyError::NoMaintainableFort)
    }

    pub fn set_fort_mothballed(&mut self, id: u32, mothballed: bool) -> Result<(), WorldError> {
        if self.province_fort_level(id) == 0 {
            return Err(WorldError::InvalidSiege { province: id });
        }
        let province = self.provinces.get_mut(&id).expect("core_text");
        if province.fort_mothballed != mothballed || (mothballed && province.garrison != Some(0)) {
            self.change_log.province(
                D::TREASURY | D::PROVINCE_ECO | D::MILITARY,
                id,
                province.owner.as_deref(),
            );
        }
        province.fort_mothballed = mothballed;
        if mothballed {
            province.garrison = Some(0);
        }
        Ok(())
    }

    pub(super) fn ensure_garrisons(&mut self) {
        let uninitialized: Vec<_> = self
            .active_provinces
            .iter()
            .copied()
            .filter(|&id| {
                self.provinces[&id].garrison.is_none() && self.province_fort_level(id) > 0
            })
            .collect();
        for id in uninitialized {
            let cap = self.province_garrison_cap(id);
            let province = self.provinces.get_mut(&id).expect("core_text");
            province.garrison = Some(if province.fort_mothballed { 0 } else { cap });
        }
    }

    /// 在所有权、首都或要塞建筑变更后同步省份状态。已有驻军只裁到新上限。
    pub(super) fn sync_province_fort(&mut self, id: u32) {
        let sources = self.fort_sources_at(id);
        if sources.level == 0 {
            let province = self.provinces.get_mut(&id).expect("core_text");
            province.garrison = None;
            province.fort_mothballed = false;
            province.siege = None;
            return;
        }

        let cap = garrison_cap(sources.regiments, province_garrison_permille(self, id));
        let province = self.provinces.get_mut(&id).expect("core_text");
        province.garrison = Some(if province.fort_mothballed {
            0
        } else {
            province.garrison.unwrap_or(cap).min(cap)
        });
        province.occupation = None;
        if let Some(progress) = &mut province.siege {
            progress.status = progress.status.min(max_siege_status(sources.level));
        }
    }

    /// 每月 1 日恢复驻军。增量 = 上限 × 千分位 / 1000，向零截断，再夹到上限。
    /// 千分位是城市 `garrison_growth` 50，加上基础人力发展度每点 10。人力字段缺失时不加该项。
    /// 基数是上限，满员增量为 0，不从人力池扣人。`siege` 存在时本月不恢复。
    /// 控制者是所有者且未停用才恢复。这是产品规则，不是已证实的原版对应关系。
    /// 未接入：`expanded_infrastructure` 没有扩建次数，叛乱者控制没有状态，
    /// 国家 `global_garrison_growth` 没有修正来源。
    pub(crate) fn reinforce_garrisons(&mut self) {
        let ids: Vec<u32> = self.active_provinces.iter().copied().collect();
        for id in ids {
            let sources = self.fort_sources_at(id);
            if sources.level == 0 {
                continue;
            }
            let size_permille = province_garrison_permille(self, id);
            let province = &self.provinces[&id];
            if province.fort_mothballed || province.siege.is_some() {
                continue;
            }
            if province.owner.is_none() || province.controller != province.owner {
                continue;
            }
            let mut modifier = CITY_GARRISON_GROWTH_PERMILLE;
            if let Some(manpower) = province.development.manpower {
                modifier += u64::from(manpower) * MANPOWER_GARRISON_GROWTH_PERMILLE;
            }
            let cap = garrison_cap(sources.regiments, size_permille);
            let current = province.garrison.unwrap_or(0);
            let room = u64::from(cap.saturating_sub(current));
            // 人力发展度是 u32，与上限相乘后可能超过 u64。
            let gain = (u128::from(cap) * u128::from(modifier) / 1_000).min(u128::from(room));
            if gain == 0 {
                continue;
            }
            self.change_log
                .province(D::MILITARY, id, province.owner.as_deref());
            let garrison = self
                .provinces
                .get_mut(&id)
                .expect("core_text")
                .garrison
                .get_or_insert(0);
            *garrison = garrison.saturating_add(u32::try_from(gain).unwrap_or(u32::MAX));
        }
    }

    pub(crate) fn tick_sieges(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let provinces: Vec<u32> = self.active_provinces.iter().copied().collect();
        for province in provinces {
            self.tick_siege(province, date, sink.as_deref_mut());
        }
    }

    fn tick_siege(&mut self, id: u32, date: GameDate, sink: Option<&mut EventSink>) {
        if self.province_fort_level(id) == 0 {
            self.clear_siege(id);
            return;
        }
        if self.battle_in_province(id).is_some() {
            return;
        }
        let Some(controller) = self.provinces[&id].controller.clone() else {
            self.clear_siege(id);
            return;
        };
        let owner = self.provinces[&id].owner.clone().expect("core_text");
        let men = self.hostile_stopped_men(id, &controller);
        if men.is_empty() {
            self.clear_siege(id);
            return;
        }
        let garrison = self.provinces[&id].garrison.unwrap_or(0);
        let required = self.siege_required_men(id).expect("core_text");
        let groups = self.siege_groups(&men);
        let leading = self.leading_side(&men, &groups, &owner, required);
        if garrison < SIEGE_GARRISON_SURRENDER {
            if let Some(side) = leading {
                self.finish_siege(id, &side, date, sink);
            }
            return;
        }
        let recorded = self.provinces[&id].siege.clone();
        let Some(side) = leading else {
            let keep = recorded.as_ref().is_some_and(|progress| {
                men.iter()
                    .any(|(tag, count)| *count > 0 && self.same_war_side(tag, &progress.besieger))
            });
            if !keep {
                self.clear_siege(id);
            }
            return;
        };
        let continued = recorded
            .as_ref()
            .is_some_and(|progress| self.same_war_side(&progress.besieger, side.lead));
        let previous = if continued {
            recorded.expect("core_text")
        } else {
            SiegeProgress {
                besieger: side.lead.to_owned(),
                days: 0,
                status: 0,
                breaches: 0,
                last_roll: None,
                last_result: None,
            }
        };
        self.change_log.province(D::MILITARY, id, Some(&owner));
        let days = previous.days + 1;
        if days >= self.phase_days_for(side.lead, &controller) {
            self.resolve_siege_phase(id, &side, previous.status, previous.breaches, date, sink);
            return;
        }
        self.provinces.get_mut(&id).expect("core_text").siege = Some(SiegeProgress {
            besieger: side.lead.to_owned(),
            days,
            status: previous.status,
            breaches: previous.breaches,
            last_roll: previous.last_roll,
            last_result: previous.last_result,
        });
    }

    fn siege_general_pips(&self, id: u32, controller: &str, members: &[&str]) -> i32 {
        self.armies()
            .values()
            .filter(|army| {
                members.contains(&army.country.as_str()) && self.can_besiege(army, id, controller)
            })
            .filter_map(|army| self.army_general(army.id()))
            .map(|general| i32::from(general.siege))
            .max()
            .unwrap_or_default()
    }

    fn siege_artillery_strength(&self, id: u32, controller: &str, members: &[&str]) -> u64 {
        self.armies()
            .values()
            .filter(|army| {
                members.contains(&army.country.as_str()) && self.can_besiege(army, id, controller)
            })
            .map(|army| army.composition(UnitKind::Artillery).1)
            .sum()
    }

    fn siege_phase_outcomes(
        &self,
        id: u32,
        status: u32,
        breaches: u32,
        leader: i32,
        artillery_strength: u64,
    ) -> impl Fn(u32) -> PhaseOutcome + use<> {
        let fort_level = self.province_fort_level(id);
        let mothballed = self
            .province(id)
            .is_some_and(|province| province.fort_mothballed);
        let province_fort = i32::try_from(fort_level).unwrap_or(i32::MAX);
        // 能进结算说明攻方侧非空。国家 fort_level 仍传 0。
        let obsolete = obsolete_fort_term(true, mothballed, 0, province_fort);
        let artillery = siege_artillery_bonus(fort_level, artillery_strength);
        move |roll| {
            phase_outcome(
                roll, status, fort_level, breaches, obsolete, artillery, leader,
            )
        }
    }

    fn resolve_siege_phase(
        &mut self,
        id: u32,
        side: &SiegeSide<'_>,
        status: u32,
        breaches: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let roll = self.military.siege_random.roll_to(SIEGE_DICE_SIDES);
        let controller = self.provinces[&id].controller.as_deref().unwrap();
        let leader = self.siege_general_pips(id, controller, side.members);
        let artillery = self.siege_artillery_strength(id, controller, side.members);
        let outcome = self.siege_phase_outcomes(id, status, breaches, leader, artillery)(roll);
        if outcome.surrender {
            self.finish_siege(id, side, date, sink);
            return;
        }
        if outcome.disease {
            self.apply_siege_disease(id, side.members);
        }
        if outcome.garrison_loss_per_thousand != 0 {
            let cap = self.province_garrison_cap(id);
            let province = self.provinces.get_mut(&id).expect("core_text");
            let men = province.garrison.unwrap_or(0);
            let loss = phase_garrison_loss(men, outcome.garrison_loss_per_thousand);
            let left = men.saturating_sub(loss).min(cap);
            province.garrison = Some(left);
        }
        let next_breaches = if outcome.result == SiegeRoll::Breach {
            breaches.saturating_add(1).min(MAX_BREACH)
        } else {
            breaches
        };
        let next_status = next_status(status, outcome.status_bonus, self.province_fort_level(id));
        if self.besieging_men(id) == 0 {
            self.clear_siege(id);
            return;
        }
        self.provinces.get_mut(&id).expect("core_text").siege = Some(SiegeProgress {
            besieger: side.lead.to_owned(),
            days: 0,
            status: next_status,
            breaches: next_breaches,
            last_roll: Some(u8::try_from(roll).unwrap_or(u8::MAX)),
            last_result: Some(outcome.result),
        });
    }

    fn apply_siege_disease(&mut self, province: u32, members: &[&str]) {
        let controller = self.provinces[&province]
            .controller
            .as_deref()
            .expect("core_text");
        let ids: Vec<u32> = self
            .military
            .armies
            .iter()
            .filter(|(_, army)| {
                members.contains(&army.country.as_str())
                    && self.can_besiege(army, province, controller)
            })
            .map(|(id, _)| *id)
            .collect();
        let mut empty = Vec::new();
        for id in ids {
            let army = self.military.armies.get_mut(&id).expect("core_text");
            army.regiments.retain_mut(|regiment| {
                regiment.strength = regiment
                    .strength
                    .saturating_sub(disease_loss(regiment.strength));
                regiment.strength > 0
            });
            if army.regiments.is_empty() {
                empty.push(id);
            }
        }
        for id in empty {
            self.military.armies.remove(&id);
        }
    }

    fn leading_side<'a>(
        &self,
        men: &BTreeMap<String, u64>,
        groups: &'a [Vec<&'a str>],
        owner: &str,
        minimum: u64,
    ) -> Option<SiegeSide<'a>> {
        let mut best: Option<(u64, SiegeSide<'a>)> = None;
        for members in groups {
            let total: u64 = members.iter().map(|member| men[*member]).sum();
            if total < minimum {
                continue;
            }
            let lead = members
                .iter()
                .copied()
                .max_by(|left, right| men[*left].cmp(&men[*right]).then_with(|| right.cmp(left)))
                .expect("core_text");
            let includes_owner = members
                .iter()
                .any(|member| *member == owner || self.same_war_side(member, owner));
            let replace = best.as_ref().is_none_or(|(current_men, current)| {
                total > *current_men || (total == *current_men && lead < current.lead)
            });
            if replace {
                best = Some((
                    total,
                    SiegeSide {
                        lead,
                        members,
                        includes_owner,
                    },
                ));
            }
        }
        best.map(|(_, side)| side)
    }

    fn siege_groups<'a>(&self, men: &'a BTreeMap<String, u64>) -> Vec<Vec<&'a str>> {
        let tags: Vec<_> = men.keys().map(String::as_str).collect();
        let mut grouped = vec![false; tags.len()];
        let mut sides = Vec::new();
        for (index, &tag) in tags.iter().enumerate() {
            if grouped[index] {
                continue;
            }
            let mut members = vec![tag];
            grouped[index] = true;
            for (other_index, &other) in tags.iter().enumerate().skip(index + 1) {
                if !grouped[other_index]
                    && members
                        .iter()
                        .all(|member| self.same_war_side(member, other))
                {
                    grouped[other_index] = true;
                    members.push(other);
                }
            }
            sides.push(members);
        }
        sides
    }

    fn finish_siege(
        &mut self,
        id: u32,
        side: &SiegeSide<'_>,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let owner = self.provinces[&id].owner.clone().expect("core_text");
        let next = if side.includes_owner {
            owner
        } else {
            self.occupation_recipient(side.lead, &owner).to_owned()
        };
        self.clear_siege(id);
        if self.provinces[&id].controller.as_deref() == Some(next.as_str()) {
            return;
        }
        emit(sink, date, || EventKind::SiegeCompleted {
            province: id,
            occupier: next.clone(),
            previous_controller: self.provinces[&id].controller.clone().unwrap(),
        });
        self.set_province_controller(id, &next);
        self.cancel_uncontrolled_recruitment(id, &next, date);
    }

    fn clear_siege(&mut self, id: u32) {
        let Some(province) = self
            .provinces
            .get(&id)
            .filter(|province| province.siege.is_some())
        else {
            return;
        };
        self.change_log
            .province(D::MILITARY, id, province.owner.as_deref());
        self.provinces.get_mut(&id).unwrap().siege = None;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use crate::{
        Army, BuildingDefinition, Construction, Country, Development, GameDate, GameSpeed,
        LandConnection, ManpowerRules, MilitaryRules, Money, Province, ProvinceKind, Regiment,
        SavedGame, SiegeProgress, SiegeRoll, Simulation, UnitKind, WarParticipant, WarRole,
        WarSide, World, WorldError,
    };

    use super::{
        MAX_SIEGE_PHASE_DAYS, SIEGE_WIN, artillery_bonus, disease_loss, garrison_cap,
        max_siege_status, next_status, obsolete_fort_term, phase_garrison_loss, phase_length_days,
        phase_outcome, required_men, tactics_difference,
    };

    fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn rules() -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 60,
            cavalry_days: 90,
            infantry_speed: Money::from(1),
            cavalry_speed: Money::from(1),
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::from(1),
            recruitment_full_refund_progress: Money::ONE,
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 6,
            base_land_forcelimit: Money::ZERO,
            development_land_forcelimit: Money::ONE,
            land_forcelimit_extra_cost_factor: Money::from(2),
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 1_000,
                per_development: 1_000,
                recovery_months: 10,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: crate::CombatRules::baseline(),
        }
    }

    fn land(owner: &str, tax: u32) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.to_owned());
        province.controller = Some(owner.to_owned());
        province.development = Development {
            tax: Some(tax),
            production: Some(1),
            manpower: Some(1),
        };
        province
    }

    fn fort_building() -> BuildingDefinition {
        BuildingDefinition {
            id: "fort_15th".to_owned(),
            cost: Money::from(200),
            months: 30,
            tax_modifier: Money::ZERO,
            local_production_efficiency: Money::ZERO,
            land_forcelimit: Money::ZERO,
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 2,
            replaces: None,
            constructible: false,
        }
    }

    fn world_of(
        countries: Vec<Country>,
        provinces: Vec<(u32, Province)>,
        buildings: Vec<BuildingDefinition>,
        links: Vec<LandConnection>,
    ) -> World {
        let ids: Vec<_> = provinces.iter().map(|(id, _)| *id).collect();
        World::new(
            countries,
            provinces.into_iter().collect(),
            ids,
            buildings,
            rules(),
            links,
        )
        .unwrap()
    }

    fn world_with_monuments(
        countries: Vec<Country>,
        provinces: Vec<(u32, Province)>,
        buildings: Vec<BuildingDefinition>,
        monuments: BTreeMap<u32, i32>,
    ) -> World {
        let ids: Vec<_> = provinces.iter().map(|(id, _)| *id).collect();
        World::with_garrison_monuments(
            countries,
            provinces.into_iter().collect(),
            ids,
            buildings,
            rules(),
            Vec::<LandConnection>::new(),
            monuments,
        )
        .unwrap()
    }

    fn capital_world() -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        world_of(
            vec![aaa, Country::new("BBB"), Country::new("CCC")],
            vec![(1, land("AAA", 12))],
            vec![],
            vec![],
        )
    }

    fn owned_capital(manpower: u32, with_fort: bool) -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut province = land("AAA", 4);
        province.development.manpower = Some(manpower);
        let mut buildings = Vec::new();
        if with_fort {
            province.buildings.insert("fort_15th".to_owned());
            buildings.push(fort_building());
        }
        world_of(
            vec![aaa, Country::new("BBB")],
            vec![(1, province)],
            buildings,
            vec![],
        )
    }

    fn station(world: &mut World, id: u32, country: &str, province: u32, men: u32) {
        world.military.armies.insert(
            id,
            Army {
                id,
                country: country.to_owned(),
                province,
                regiments: vec![Regiment::fresh(UnitKind::Infantry, men)],
                movement: None,
                battle_id: None,
                retreating: false,
                retreat_shattered: Some(false),
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general: None,
            },
        );
        world.military.next_army_id = world.military.next_army_id.max(id + 1);
    }

    fn station_regiments(world: &mut World, id: u32, country: &str, province: u32, count: usize) {
        world.military.armies.insert(
            id,
            Army {
                id,
                country: country.to_owned(),
                province,
                regiments: (0..count)
                    .map(|_| Regiment::fresh(UnitKind::Infantry, 1_000))
                    .collect(),
                movement: None,
                battle_id: None,
                retreating: false,
                retreat_shattered: Some(false),
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general: None,
            },
        );
        world.military.next_army_id = world.military.next_army_id.max(id + 1);
    }

    fn tick(world: &mut World, days: u32) {
        let mut simulation = Simulation::new(date());
        let advanced = simulation.advance_days(world, days, None);
        assert_eq!(advanced.days, days);
    }

    #[test]
    fn disease_takes_a_share_of_maximum_strength() {
        assert_eq!(disease_loss(1_000), 50);
        assert_eq!(disease_loss(400), 50);
        assert_eq!(disease_loss(40), 40);

        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 400);
        world
            .military
            .armies
            .get_mut(&1)
            .unwrap()
            .regiments
            .push(Regiment::fresh(UnitKind::Infantry, 40));
        world.apply_siege_disease(1, &["BBB"]);
        let army = &world.armies()[&1];
        assert_eq!(army.regiments.len(), 1);
        assert_eq!(army.regiments[0].strength, 350);
    }

    #[test]
    fn phase_table_uses_win_relative_bands_and_natural_one_disease() {
        assert_eq!(max_siege_status(1), 11);
        assert_eq!(max_siege_status(2), 12);
        assert_eq!(max_siege_status(3), 12);

        let outcome = |roll, status, fort| phase_outcome(roll, status, fort, 0, 0, 0, 0);
        let quiet = outcome(4, 0, 0);
        assert_eq!(quiet.result, SiegeRoll::StatusQuo);
        assert_eq!(quiet.status_bonus, 0);
        let supplies = outcome(5, 0, 0);
        assert_eq!(supplies.result, SiegeRoll::SuppliesShortage);
        assert_eq!(supplies.status_bonus, 1);
        let still_supplies = outcome(SIEGE_WIN - 9, 0, 0);
        assert_eq!(still_supplies.result, SiegeRoll::SuppliesShortage);
        let food = outcome(SIEGE_WIN - 8, 0, 0);
        assert_eq!(food.result, SiegeRoll::FoodShortage);
        assert_eq!(food.status_bonus, 2);
        // 骰子 14 先被破墙拿走。缺水带用 13 加上状态，凑到 `SIEGE_WIN - 6`。
        let water = outcome(SIEGE_WIN - 7, 1, 0);
        assert_eq!(water.result, SiegeRoll::WaterShortage);
        assert_eq!(water.status_bonus, 3);
        let desert = outcome(SIEGE_WIN - 7, 3, 0);
        assert_eq!(desert.result, SiegeRoll::DefendersDesert);
        assert_eq!(desert.status_bonus, 2);
        assert!(!desert.surrender);
        let last_desert = outcome(SIEGE_WIN - 7, 6, 0);
        assert_eq!(last_desert.result, SiegeRoll::DefendersDesert);
        let win = outcome(SIEGE_WIN, 0, 0);
        assert!(win.surrender);
        assert_eq!(win.result, SiegeRoll::Surrender);

        let disease = outcome(1, 0, 1);
        assert_eq!(disease.result, SiegeRoll::Disease);
        assert!(disease.disease);
        assert!(!disease.surrender);
        let disease_loses_to_surrender = outcome(1, SIEGE_WIN, 1);
        assert!(disease_loses_to_surrender.surrender);
        assert!(!disease_loses_to_surrender.disease);

        // 1 级要塞把 14 点的总点数压成 13，但破墙分仍是 14。
        let pressed = outcome(14, 0, 1);
        assert_eq!(pressed.result, SiegeRoll::Breach);
        assert_eq!(pressed.status_bonus, 2);
        assert!(!pressed.surrender);
    }

    #[test]
    fn breach_score_orders_surrender_disease_then_breach() {
        let breach = phase_outcome(14, 0, 1, 0, 0, 0, 0);
        assert_eq!(breach.result, SiegeRoll::Breach);
        assert_eq!(breach.status_bonus, 2);

        let capped = phase_outcome(14, 0, 1, 3, 0, 0, 0);
        assert_eq!(capped.result, SiegeRoll::DefendersDesert);
        assert!(!capped.surrender);

        let surrendered = phase_outcome(14, 10, 0, 0, 0, 0, 0);
        assert!(surrendered.surrender);
        assert_eq!(surrendered.result, SiegeRoll::Surrender);

        // 过时项 26 使破墙分达到 14，但总点数被要塞等级压到 20 以下。自然 1 仍是疾病。
        let disease = phase_outcome(1, 0, 10, 0, 26, 0, 0);
        assert_eq!(disease.result, SiegeRoll::Disease);
        assert!(disease.disease);
        assert!(!disease.surrender);

        // 炮兵加成为 1 时，进破墙分的一半仍是 0。13 不破墙，完整加成把总点数推进缺水。
        let half = phase_outcome(13, 0, 0, 0, 0, 1, 0);
        assert_eq!(half.result, SiegeRoll::WaterShortage);

        // 完整项 3 再除以 2 是 1，骰子 13 的破墙分是 14。
        let helped = phase_outcome(13, 0, 8, 0, 3, 0, 0);
        assert_eq!(helped.result, SiegeRoll::Breach);
        assert_eq!(next_status(10, helped.status_bonus, 1), 11);
        assert_eq!(phase_garrison_loss(1_000, 50), 50);
        assert_eq!(phase_garrison_loss(1_150, 50), 50);
        assert_eq!(phase_garrison_loss(1_500, 50), 50);
        assert_eq!(phase_garrison_loss(999, 100), 0);
    }

    #[test]
    fn obsolete_fort_and_artillery_follow_the_binary_rounding() {
        assert_eq!(obsolete_fort_term(false, false, 8, 2), 0);
        assert_eq!(obsolete_fort_term(true, true, 8, 2), 0);
        assert_eq!(obsolete_fort_term(true, false, 8, 2), 3);
        assert_eq!(obsolete_fort_term(true, false, 2, 2), 0);
        assert_eq!(obsolete_fort_term(true, false, 3, 1), 0);
        assert_eq!(obsolete_fort_term(true, false, 0, 4), 0);

        assert_eq!(artillery_bonus(2, 0, 5, 1_000), 0);
        assert_eq!(artillery_bonus(2, 1_000, 5, 1_000), 1);
        assert_eq!(artillery_bonus(2, 4_000, 5, 1_000), 2);
        assert_eq!(artillery_bonus(1, 1_000, 5, 1_000), 1);
        assert_eq!(artillery_bonus(2, 1_000, 0, 1_000), 1);
        assert_eq!(artillery_bonus(0, 0, 5, 1_000), 0);
    }

    #[test]
    fn phase_length_floors_at_three_days_and_required_men_truncate() {
        assert_eq!(tactics_difference(0, 0), 0);
        assert_eq!(tactics_difference(4_000, 0), 500);
        assert_eq!(tactics_difference(0, 4_000), -500);
        assert_eq!(phase_length_days(0, 0, 0, 0), 30);
        assert_eq!(phase_length_days(1_000, 0, 0, 0), 60);
        assert_eq!(phase_length_days(0, 0, 2_000, 0), 3);
        assert_eq!(phase_length_days(0, 0, 0, 500), 15);

        assert_eq!(required_men(1, 1_000, 0), 3_000);
        assert_eq!(required_men(1, 1_150, 150), 3_000);
        assert_eq!(required_men(2, 2_300, 150), 6_000);
        assert_eq!(required_men(1, 0, 0), 1_000);
        assert_eq!(required_men(1, 1_000, 334), 4_000);
        assert_eq!(required_men(20, 20_000, 0), 60_000);
    }

    #[test]
    fn full_garrison_siege_changes_controller_only() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        // 单团避免按团数计算的补给损耗。疾病只扣满编的 5%。
        station(&mut world, 1, "BBB", 1, 20_000);
        let mut captured = false;
        for _ in 0..200 {
            tick(&mut world, 30);
            if world.province(1).unwrap().controller.as_deref() == Some("BBB") {
                captured = true;
                break;
            }
        }
        assert!(captured);
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("AAA"));
        assert!(world.province_siege(1).is_none());
        let war = world.war_between("BBB", "AAA").unwrap().id();
        assert!(world.war_score("BBB", war).unwrap().occupation_milli > 0);
    }

    #[test]
    fn three_breaches_cut_garrison_without_changing_controller() {
        let mut fort = land("AAA", 4);
        fort.buildings.insert("fort_high".to_owned());
        let mut owner = Country::new("AAA");
        owner.capital = Some(2);
        let building = BuildingDefinition {
            id: "fort_high".to_owned(),
            cost: Money::from(200),
            months: 30,
            tax_modifier: Money::ZERO,
            local_production_efficiency: Money::ZERO,
            land_forcelimit: Money::ZERO,
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 20,
            replaces: None,
            constructible: false,
        };
        let mut world = world_of(
            vec![owner, Country::new("BBB")],
            vec![(1, fort), (2, land("AAA", 3))],
            vec![building],
            vec![],
        );
        assert_eq!(world.province_fort_level(1), 20);
        assert_eq!(world.province_garrison(1), Some(20_000));
        assert_eq!(world.siege_required_men(1), Some(60_000));
        assert_eq!(world.siege_phase_days(1), 30);
        world.declare_war("BBB", "AAA", date()).unwrap();
        // 20 级要塞让连续破墙也不触发投降。
        station(&mut world, 1, "BBB", 1, 200_000);

        let mut breaches = 0u32;
        let mut status = 0u32;
        let mut garrison = 20_000u32;
        for _ in 0..3 {
            // 该随机流的第一骰是 14。
            world.military.siege_random =
                serde_json::from_value(serde_json::json!({"state": 17})).unwrap();
            for _ in 0..30 {
                world.tick_siege(1, date(), None);
            }
            let progress = world.province_siege(1).expect("core_text");
            assert_eq!(
                world.province(1).unwrap().controller.as_deref(),
                Some("AAA")
            );
            assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("AAA"));
            assert_eq!(progress.breaches, breaches + 1);
            assert_eq!(progress.last_result, Some(SiegeRoll::Breach));
            garrison -= garrison / 1_000 * 50;
            assert_eq!(world.province_garrison(1), Some(garrison));
            assert_eq!(
                progress.status,
                status.saturating_add(2).min(max_siege_status(20))
            );
            breaches = progress.breaches;
            status = progress.status;
        }
        assert_eq!(breaches, 3);
        assert_eq!(garrison, 17_150);
        world.military.siege_random =
            serde_json::from_value(serde_json::json!({"state": 17})).unwrap();
        for _ in 0..30 {
            world.tick_siege(1, date(), None);
        }
        let progress = world.province_siege(1).expect("core_text");
        assert_eq!(progress.breaches, 3);
        assert_eq!(progress.last_result, Some(SiegeRoll::StatusQuo));
        assert_eq!(world.province_garrison(1), Some(garrison));
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );
    }

    #[test]
    fn normal_progress_reduces_each_whole_thousand_in_the_garrison() {
        for (seed, status, result, remaining) in [
            (0, 0, SiegeRoll::SuppliesShortage, 2_530),
            (14, 1, SiegeRoll::FoodShortage, 2_490),
            (14, 3, SiegeRoll::WaterShortage, 2_450),
            (14, 5, SiegeRoll::DefendersDesert, 2_350),
        ] {
            let mut world = owned_capital(3, true);
            world.declare_war("BBB", "AAA", date()).unwrap();
            station_regiments(&mut world, 1, "BBB", 1, 7);
            let province = world.provinces.get_mut(&1).unwrap();
            province.garrison = Some(2_550);
            province.siege = Some(SiegeProgress {
                besieger: "BBB".into(),
                days: 29,
                status,
                breaches: 0,
                last_roll: None,
                last_result: None,
            });
            world.military.siege_random =
                serde_json::from_value(serde_json::json!({"state": seed})).unwrap();

            world.tick_siege(1, date(), None);

            assert_eq!(world.province_garrison(1), Some(remaining));
            assert_eq!(world.province_siege(1).unwrap().last_result, Some(result));
        }
    }

    #[test]
    fn capital_and_fort_building_use_distinct_garrisons() {
        let world = capital_world();
        assert!(world.province(1).unwrap().buildings.is_empty());
        assert_eq!(world.province_fort_level(1), 2);
        assert_eq!(world.province_garrison(1), Some(1_000));
        assert_eq!(world.siege_required_men(1), Some(6_000));

        let mut province = land("AAA", 3);
        province.buildings.insert("fort_15th".to_owned());
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let stacked = world_of(
            vec![aaa, Country::new("BBB")],
            vec![(1, province)],
            vec![fort_building()],
            vec![],
        );
        assert_eq!(stacked.province_fort_level(1), 2);
        assert_eq!(stacked.province_garrison(1), Some(3_000));
        assert_eq!(stacked.province_garrison_cap(1), 3_000);
        assert_eq!(stacked.siege_required_men(1), Some(6_000));

        let mut fort = land("AAA", 3);
        fort.buildings.insert("fort_15th".to_owned());
        let mut owner = Country::new("AAA");
        owner.capital = Some(2);
        let building_only = world_of(
            vec![owner, Country::new("BBB")],
            vec![(1, fort), (2, land("AAA", 3))],
            vec![fort_building()],
            vec![],
        );
        assert_eq!(building_only.province_fort_level(1), 2);
        assert_eq!(building_only.province_garrison(1), Some(2_000));
        assert_eq!(building_only.province_garrison_cap(1), 2_000);
        assert_eq!(building_only.siege_required_men(1), Some(6_000));
        assert_eq!(building_only.province_garrison(2), Some(1_000));

        let open = world_of(
            vec![Country::new("AAA"), Country::new("BBB")],
            vec![(1, land("AAA", 3))],
            vec![],
            vec![],
        );
        assert_eq!(open.province_fort_level(1), 0);
        assert_eq!(open.province_garrison(1), None);
        assert_eq!(open.siege_required_men(1), None);
    }

    #[test]
    fn replacing_a_fort_clamps_siege_status_and_clears_it_when_the_fort_is_removed() {
        let strong = BuildingDefinition {
            fort_level: 4,
            ..fort_building()
        };
        let weak = BuildingDefinition {
            id: "weak_fort".to_owned(),
            replaces: Some(strong.id.clone()),
            ..fort_building()
        };
        let non_fort = BuildingDefinition {
            id: "non_fort".to_owned(),
            fort_level: 0,
            replaces: Some(weak.id.clone()),
            ..fort_building()
        };
        let mut province = land("AAA", 3);
        province.buildings.insert(strong.id.clone());
        let opening = world_of(
            vec![Country::new("AAA"), Country::new("BBB")],
            vec![(1, province)],
            vec![strong, weak, non_fort],
            vec![],
        );
        let mut world = opening.clone();
        world.declare_war("BBB", "AAA", date()).unwrap();
        world.provinces.get_mut(&1).unwrap().siege = Some(SiegeProgress {
            besieger: "BBB".to_owned(),
            days: 8,
            status: max_siege_status(4),
            breaches: 1,
            last_roll: None,
            last_result: None,
        });

        let complete = |world: &mut World, building: &str| {
            world.provinces.get_mut(&1).unwrap().construction = Some(Construction {
                building: building.to_owned(),
                country: "AAA".to_owned(),
                paid_cost: Money::ZERO,
                started_on: date(),
                completes_on: date(),
            });
            world.complete_constructions(date(), None);
        };
        let restore = |world: &World| {
            SavedGame::capture(world, &Simulation::new(date()), "AAA")
                .restore(&opening)
                .unwrap()
                .world
        };

        complete(&mut world, "weak_fort");
        let restored = restore(&world);
        for state in [&world, &restored] {
            assert_eq!(state.province_fort_level(1), 2);
            assert_eq!(state.province_garrison(1), Some(2_000));
            let siege = state.province_siege(1).unwrap();
            assert_eq!(siege.status, max_siege_status(2));
            assert_eq!(siege.days, 8);
            assert_eq!(siege.breaches, 1);
        }

        world.set_fort_mothballed(1, true).unwrap();
        complete(&mut world, "non_fort");
        let restored = restore(&world);
        for state in [&world, &restored] {
            assert_eq!(state.province_fort_level(1), 0);
            assert_eq!(state.province_garrison(1), None);
            assert!(state.province_siege(1).is_none());
            assert!(!state.province(1).unwrap().fort_mothballed);
        }
    }

    #[test]
    fn garrison_cap_uses_thousandths_and_truncates_toward_zero() {
        assert_eq!(garrison_cap(1, 0), 1_000);
        assert_eq!(garrison_cap(1, 150), 1_150);
        assert_eq!(garrison_cap(2, 150), 2_300);
        assert_eq!(garrison_cap(1, -1), 999);
        assert_eq!(garrison_cap(1, -1_000), 0);
        assert_eq!(garrison_cap(1, -1_001), 0);
        assert_eq!(garrison_cap(0, 150), 0);
        assert_eq!(garrison_cap(u32::MAX, i32::MAX), u32::MAX);
    }

    #[test]
    fn monument_country_garrison_scales_every_owned_fort() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut bbb = Country::new("BBB");
        bbb.capital = Some(3);
        let mut fort = land("AAA", 3);
        fort.buildings.insert("fort_15th".to_owned());
        let mut other_fort = land("BBB", 3);
        other_fort.buildings.insert("fort_15th".to_owned());
        let world = world_with_monuments(
            vec![aaa, bbb],
            vec![
                (1, land("AAA", 4)),
                (2, fort),
                (3, land("BBB", 4)),
                (4, other_fort),
                (10, land("AAA", 1)),
            ],
            vec![fort_building()],
            BTreeMap::from([(10, 150)]),
        );
        assert_eq!(world.province_garrison(1), Some(1_150));
        assert_eq!(world.province_garrison_cap(1), 1_150);
        assert_eq!(world.siege_required_men(1), Some(6_000));
        assert_eq!(world.province_garrison(2), Some(2_300));
        assert_eq!(world.province_garrison_cap(2), 2_300);
        assert_eq!(world.siege_required_men(2), Some(6_000));
        assert_eq!(world.province_garrison(3), Some(1_000));
        assert_eq!(world.siege_required_men(3), Some(6_000));
        assert_eq!(world.province_garrison(4), Some(2_000));
        assert_eq!(world.siege_required_men(4), Some(6_000));
        assert_eq!(world.province_garrison(10), None);
    }

    #[test]
    fn monuments_of_one_owner_add_and_an_ownerless_one_does_not() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut empty = Province::new(ProvinceKind::Land);
        empty.development.tax = Some(1);
        let world = world_with_monuments(
            vec![aaa],
            vec![
                (1, land("AAA", 4)),
                (10, land("AAA", 1)),
                (11, land("AAA", 1)),
                (12, empty),
            ],
            vec![],
            BTreeMap::from([(10, 150), (11, 100), (12, 80), (99, 500)]),
        );
        assert_eq!(world.province_garrison(1), Some(1_250));
        assert_eq!(world.province_garrison_cap(1), 1_250);
        assert_eq!(world.siege_required_men(1), Some(7_000));
    }

    #[test]
    fn garrison_breakdown_keeps_the_legacy_source_order_when_totals_saturate() {
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        let mut capital = land("AAA", 4);
        capital.garrison = Some(2_000);
        let world = world_with_monuments(
            vec![country],
            vec![(1, capital), (2, land("AAA", 1)), (3, land("AAA", 1))],
            vec![],
            BTreeMap::from([(1, i32::MAX), (2, 100), (3, -i32::MAX)]),
        );
        let result = world
            .province_modifier_breakdown(1, crate::ModifierKey::GarrisonSizeModifier)
            .unwrap();
        assert_eq!(result.entries.len(), 3);
        assert_eq!(result.permille_total, 0);
        assert_eq!(world.province_garrison(1), Some(1_000));
        assert_eq!(world.province_garrison_cap(1), 1_000);
    }

    #[test]
    fn garrison_above_the_modified_cap_is_clamped_when_the_world_is_built() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut capital = land("AAA", 4);
        capital.garrison = Some(5_000);
        let mut bare = land("AAA", 1);
        bare.garrison = Some(10);
        let content = world_with_monuments(
            vec![aaa],
            vec![(1, capital), (10, land("AAA", 1))],
            vec![],
            BTreeMap::from([(10, 150)]),
        );
        assert_eq!(content.province_garrison(1), Some(1_150));

        let error = World::with_garrison_monuments(
            [Country::new("AAA")],
            BTreeMap::from([(1, bare)]),
            [1],
            [],
            rules(),
            Vec::<LandConnection>::new(),
            BTreeMap::from([(10, 150)]),
        );
        assert!(matches!(
            error,
            Err(WorldError::InvalidSiege { province: 1 })
        ));

        let saved = SavedGame::capture(&content, &Simulation::new(date()), "AAA");
        let mut over = serde_json::to_value(&saved).unwrap();
        over["provinces"]["1"]["garrison"] = serde_json::json!(5_000);
        let loaded = serde_json::from_value::<SavedGame>(over)
            .unwrap()
            .restore(&content)
            .unwrap();
        assert_eq!(loaded.world.province_garrison(1), Some(1_150));

        let mut missing = serde_json::to_value(&saved).unwrap();
        missing["provinces"]["1"]
            .as_object_mut()
            .unwrap()
            .remove("garrison");
        let loaded = serde_json::from_value::<SavedGame>(missing)
            .unwrap()
            .restore(&content)
            .unwrap();
        assert_eq!(loaded.world.province_garrison(1), Some(1_150));
    }

    #[test]
    fn negative_modifier_floors_men_at_zero() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let world = world_with_monuments(
            vec![aaa],
            vec![(1, land("AAA", 4)), (10, land("AAA", 1))],
            vec![],
            BTreeMap::from([(10, -1_500)]),
        );
        assert_eq!(world.province_garrison(1), Some(0));
        assert_eq!(world.province_garrison_cap(1), 0);
        assert_eq!(world.siege_required_men(1), Some(1_000));
    }

    #[test]
    fn garrison_bonus_follows_the_monument_owner_without_shrinking_men() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut bbb = Country::new("BBB");
        bbb.capital = Some(2);
        let mut world = world_with_monuments(
            vec![aaa, bbb],
            vec![
                (1, land("AAA", 4)),
                (2, land("BBB", 4)),
                (10, land("AAA", 1)),
            ],
            vec![],
            BTreeMap::from([(10, 150)]),
        );
        assert_eq!(world.province_garrison_cap(1), 1_150);
        assert_eq!(world.province_garrison_cap(2), 1_000);

        world.provinces.get_mut(&10).unwrap().owner = Some("BBB".to_owned());
        assert_eq!(world.province_garrison_cap(1), 1_000);
        assert_eq!(world.province_garrison(1), Some(1_150));
        assert_eq!(world.siege_required_men(1), Some(6_000));
        assert_eq!(world.province_garrison_cap(2), 1_150);
        assert_eq!(world.province_garrison(2), Some(1_000));
        assert_eq!(world.siege_required_men(2), Some(6_000));
    }

    #[test]
    fn short_force_pauses_and_replenishing_keeps_days() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        station_regiments(&mut world, 1, "BBB", 1, 6);
        world.military.armies.get_mut(&1).unwrap().regiments[0].strength = 999;
        tick(&mut world, 10);
        assert!(world.province_siege(1).is_none());
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );

        world.military.armies.get_mut(&1).unwrap().regiments[0].strength = 1_000;
        tick(&mut world, 4);
        let progress = world.province_siege(1).unwrap().clone();
        assert_eq!(progress.besieger, "BBB");
        assert_eq!(progress.days, 4);
        assert_eq!(progress.status, 0);

        world.military.armies.get_mut(&1).unwrap().regiments[0].strength = 999;
        tick(&mut world, 3);
        assert_eq!(world.province_siege(1).unwrap().days, 4);
        world.military.armies.get_mut(&1).unwrap().regiments[0].strength = 1_000;
        tick(&mut world, 1);
        assert_eq!(world.province_siege(1).unwrap().days, 5);
    }

    #[test]
    fn siege_for_country_requires_stopped_troops_on_the_besieging_side() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut world = world_of(
            vec![
                aaa,
                Country::new("BBB"),
                Country::new("CCC"),
                Country::new("DDD"),
                Country::new("EEE"),
                Country::new("FFF"),
            ],
            vec![(1, land("AAA", 4)), (2, land("CCC", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        let war = world.declare_war("BBB", "AAA", date()).unwrap();
        world.war_state.add_participant(
            war,
            WarSide::Attacker,
            "CCC".into(),
            WarParticipant {
                role: WarRole::Ally,
                joined_on: date(),
                overlord: None,
            },
        );
        world.declare_war("DDD", "AAA", date()).unwrap();
        world.war_state.add_participant(
            war,
            WarSide::Attacker,
            "EEE".into(),
            WarParticipant {
                role: WarRole::Subject,
                joined_on: date(),
                overlord: Some("BBB".into()),
            },
        );
        station(&mut world, 1, "BBB", 1, 4_000);
        station(&mut world, 2, "CCC", 1, 1_000);
        station(&mut world, 3, "CCC", 1, 1_000);
        station(&mut world, 4, "DDD", 1, 4_000);
        station(&mut world, 5, "EEE", 1, 2_000);
        station(&mut world, 6, "FFF", 1, 6_000);
        world.tick_siege(1, date(), None);

        let recorded = world.province_siege(1).unwrap();
        assert_eq!(recorded.besieger, "BBB");
        assert_eq!(world.province_siege_for(1, "CCC"), Some(recorded));
        assert!(world.province_siege_for(1, "DDD").is_none());
        let counter =
            |world: &World| world.siege_counter(1, &world.armies().values().collect::<Vec<_>>());
        assert_eq!(counter(&world), Some((vec![1, 2, 3, 5], 0, 1. / 30.)));
        world
            .provinces
            .get_mut(&1)
            .unwrap()
            .siege
            .as_mut()
            .unwrap()
            .status = 11;
        assert_eq!(counter(&world), Some((vec![1, 2, 3, 5], 28, 1. / 30.)));

        world.move_army("CCC", 2, 2, date()).unwrap();
        assert!(world.province_siege_for(1, "CCC").is_some());
        world.military.armies.get_mut(&3).unwrap().retreating = true;
        assert!(world.province_siege_for(1, "CCC").is_none());
        assert!(world.province_siege_for(1, "BBB").is_some());
        assert_eq!(counter(&world), Some((vec![1, 5], 28, 1. / 30.)));
        world.clear_siege(1);
        assert_eq!(counter(&world), None);
    }

    #[test]
    fn leaving_retreating_and_changing_side_drop_progress() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut world = world_of(
            vec![aaa, Country::new("BBB"), Country::new("CCC")],
            vec![(1, land("AAA", 4)), (2, land("BBB", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        world.declare_war("CCC", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 6_000);
        tick(&mut world, 6);
        assert_eq!(world.province_siege(1).unwrap().days, 6);

        // 每次 tick 都从开局日重开时钟，一天路程用开局日下单，下一天抵达。
        world.move_army("BBB", 1, 2, date()).unwrap();
        tick(&mut world, 1);
        assert!(world.province_siege(1).is_none());
        assert_eq!(world.armies()[&1].province, 2);

        world.move_army("BBB", 1, 1, date()).unwrap();
        tick(&mut world, 1);
        assert_eq!(world.province_siege(1).unwrap().days, 1);
        world.military.armies.get_mut(&1).unwrap().retreating = true;
        tick(&mut world, 1);
        assert!(world.province_siege(1).is_none());
        assert_eq!(world.armies()[&1].province, 1);

        world.military.armies.get_mut(&1).unwrap().retreating = false;
        tick(&mut world, 3);
        assert_eq!(world.province_siege(1).unwrap().days, 3);
        assert_eq!(world.province_siege(1).unwrap().status, 0);
        world.military.armies.remove(&1);
        station(&mut world, 2, "CCC", 1, 6_000);
        tick(&mut world, 1);
        let progress = world.province_siege(1).unwrap();
        assert_eq!(progress.besieger, "CCC");
        assert_eq!(progress.days, 1);
        assert_eq!(progress.status, 0);
    }

    #[test]
    fn only_eligible_artillery_changes_the_same_siege_roll() {
        let mut defender = Country::new("AAA");
        defender.capital = Some(1);
        let mut world = world_of(
            vec![defender, Country::new("BBB"), Country::new("CCC")],
            vec![(1, land("AAA", 4)), (2, land("BBB", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        station_regiments(&mut world, 1, "BBB", 1, 6);
        station_regiments(&mut world, 2, "CCC", 1, 10);
        station_regiments(&mut world, 3, "BBB", 2, 10);
        for army in [2, 3] {
            for regiment in &mut world.military.armies.get_mut(&army).unwrap().regiments {
                regiment.kind = UnitKind::Artillery;
            }
        }
        let mut damaged = world.clone();
        let mut full = world.clone();
        for branch in [&mut damaged, &mut full] {
            branch
                .military
                .armies
                .get_mut(&1)
                .unwrap()
                .regiments
                .extend((0..10).map(|_| crate::Regiment::fresh(UnitKind::Artillery, 1_000)));
        }
        for regiment in &mut damaged.military.armies.get_mut(&1).unwrap().regiments[6..] {
            regiment.strength = 200;
        }
        let strength = |branch: &World| branch.siege_artillery_strength(1, "AAA", &["BBB"]);
        assert_eq!(
            [strength(&world), strength(&damaged), strength(&full)],
            [0, 2_000, 10_000]
        );
        assert_eq!(
            [&world, &damaged, &full].map(|w| w.artillery_bonus_at_siege(1, strength(w))),
            [0, 1, 5]
        );
        let days = world.siege_phase_days(1) + 1;
        for branch in [&mut world, &mut damaged] {
            tick(branch, days);
        }
        let mut simulation = crate::Simulation::new(date());
        simulation.advance_days(&mut full, 1, None);
        let save = crate::SavedGame::capture(&full, &simulation, "BBB");
        let decoded: crate::SavedGame =
            serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
        let mut restored = decoded.restore(&full).unwrap();
        simulation.advance_days(&mut full, days - 1, None);
        restored
            .simulation
            .advance_days(&mut restored.world, days - 1, None);
        assert_eq!(
            serde_json::to_vec(&crate::SavedGame::capture(&full, &simulation, "BBB")).unwrap(),
            serde_json::to_vec(&crate::SavedGame::capture(
                &restored.world,
                &restored.simulation,
                "BBB"
            ))
            .unwrap(),
        );
        let progress = [&world, &damaged, &full].map(|w| w.province_siege(1).unwrap());
        assert_eq!(progress[0].last_roll, progress[2].last_roll);
        assert!(progress[2].status > progress[0].status);
    }

    #[test]
    fn siege_general_changes_the_same_phase_roll() {
        use crate::Command;

        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut bbb = Country::new("BBB");
        bbb.monarch_power.mil = 50;
        let mut world = world_of(
            vec![aaa, bbb],
            vec![(1, land("AAA", 4)), (2, land("BBB", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 2, 6_000);
        world
            .execute(
                Command::RecruitGeneral {
                    country: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        world.military.generals.get_mut(&1).unwrap().siege = 4;
        let mut without = world.clone();
        world
            .execute(
                Command::AssignGeneral {
                    country: "BBB".into(),
                    army_id: 1,
                    general: Some(1),
                },
                date(),
            )
            .unwrap();
        for branch in [&mut world, &mut without] {
            branch
                .execute(
                    Command::MoveArmy {
                        country: "BBB".into(),
                        army_id: 1,
                        destination: 1,
                    },
                    date(),
                )
                .unwrap();
            tick(branch, branch.siege_phase_days(1) + 1);
        }
        let led = world.province_siege(1).unwrap();
        let unled = without.province_siege(1).unwrap();
        assert_eq!(led.last_roll, unled.last_roll);
        assert!(led.last_roll.is_some());
        assert!(led.status > unled.status);
    }

    #[test]
    fn battle_pauses_the_phase_and_relief_arrives_as_defender() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut world = world_of(
            vec![aaa, Country::new("BBB")],
            vec![(1, land("AAA", 4)), (2, land("BBB", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 6_000);
        station(&mut world, 2, "AAA", 2, 6_000);
        tick(&mut world, 2);
        assert_eq!(world.province_siege(1).unwrap().days, 2);
        world.move_army("AAA", 2, 1, date()).unwrap();
        tick(&mut world, 1);
        let battle = world.battle_in_province(1).unwrap();
        assert_eq!(battle.side_armies(0), &[2]);
        assert_eq!(battle.side_armies(1), &[1]);
        assert_eq!(world.province_siege(1).unwrap().days, 2);
    }

    #[test]
    fn mothballed_fort_still_makes_the_besieger_the_attacker() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut world = world_of(
            vec![aaa, Country::new("BBB")],
            vec![(1, land("AAA", 4)), (2, land("BBB", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 6_000);
        station(&mut world, 2, "AAA", 2, 6_000);
        tick(&mut world, 2);
        world.set_fort_mothballed(1, true).unwrap();
        assert_eq!(world.province_garrison(1), Some(0));
        world.move_army("AAA", 2, 1, date()).unwrap();
        tick(&mut world, 1);
        let battle = world.battle_in_province(1).unwrap();
        assert_eq!(battle.side_armies(0), &[2]);
        assert_eq!(battle.side_armies(1), &[1]);
        assert_eq!(world.province_siege(1).unwrap().days, 2);
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );
    }

    #[test]
    fn garrison_under_one_hundred_needs_the_fort_level_requirement() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        world.provinces.get_mut(&1).unwrap().garrison = Some(99);
        // 2 级、修正 0 仍要 6 个满员团，不是 99 的三倍。
        station(&mut world, 1, "BBB", 1, 5_999);
        tick(&mut world, 1);
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );
        assert!(world.province_siege(1).is_none());

        world.military.armies.get_mut(&1).unwrap().regiments[0].strength = 6_000;
        tick(&mut world, 1);
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("AAA"));
        assert!(world.province_siege(1).is_none());
    }

    #[test]
    fn mothballed_fort_falls_the_day_an_enemy_stops() {
        let mut world = capital_world();
        world.set_fort_mothballed(1, true).unwrap();
        assert_eq!(world.province_garrison(1), Some(0));
        assert_eq!(world.siege_required_men(1), Some(1_000));
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 1_000);
        tick(&mut world, 1);
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("AAA"));
        assert!(world.province_siege(1).is_none());
        let war = world.war_between("BBB", "AAA").unwrap().id();
        let score = world.war_score("BBB", war).unwrap();
        assert!(score.occupation_milli > 0);
    }

    #[test]
    fn siege_event_reports_capture_and_both_countries() {
        use crate::{EventKind, EventSink, EventType, Simulation};
        let mut world = capital_world();
        world.set_fort_mothballed(1, true).unwrap();
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 1_000);
        let mut sink = EventSink::default();
        Simulation::new(date()).advance_days_with_events(&mut world, 1, None, Some(&mut sink));
        let event = sink
            .query(0, Some("AAA"), Some(EventType::SiegeCompleted))
            .next()
            .unwrap();
        assert_eq!(event.date, date().checked_add_days(1).unwrap());
        assert_eq!(
            event.kind,
            EventKind::SiegeCompleted {
                province: 1,
                occupier: "BBB".into(),
                previous_controller: "AAA".into()
            }
        );
    }

    #[test]
    fn forced_peace_releases_occupied_land_and_clears_siege_and_occupation() {
        use crate::debug::{DebugContext, execute_debug, parse_console_line};
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 6_000);
        tick(&mut world, 5);
        assert!(world.province_siege(1).is_some());
        let province = world.provinces.get_mut(&1).unwrap();
        province.controller = Some("BBB".into());
        province.occupation = Some(crate::OccupationProgress {
            occupier: "AAA".into(),
            days: 3,
        });
        let mut sim = crate::Simulation::new(date().checked_add_days(5).unwrap());
        let mut player = Some("BBB".into());
        let mut tainted = false;
        let mut ctx =
            DebugContext::when_enabled(true, &mut world, &mut sim, &mut player, &mut tainted)
                .unwrap();
        execute_debug(&mut ctx, parse_console_line("peace AAA").unwrap()).unwrap();
        let province = world.province(1).unwrap();
        assert_eq!(province.controller.as_deref(), Some("AAA"));
        assert_eq!(province.siege, None);
        assert_eq!(province.occupation, None);
        assert!(world.take_control_changed());
        assert!(tainted);
    }

    #[test]
    fn low_garrison_capture_changes_controller_only_and_peace_clears_progress() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        world.provinces.get_mut(&1).unwrap().garrison = Some(50);
        station_regiments(&mut world, 1, "BBB", 1, 6);
        tick(&mut world, 1);
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("AAA"));
        assert!(world.province_siege(1).is_none());
        let war = world.war_between("BBB", "AAA").unwrap().id();
        assert!(world.war_score("BBB", war).unwrap().occupation_milli > 0);

        let mut again = capital_world();
        again.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut again, 1, "BBB", 1, 6_000);
        tick(&mut again, 5);
        assert!(again.province_siege(1).is_some());
        again
            .make_peace("BBB", "AAA", &[], date().checked_add_days(5).unwrap())
            .unwrap();
        assert!(again.province_siege(1).is_none());
        assert_eq!(
            again.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );
    }

    #[test]
    fn siege_counter_phase_advances_freezes_and_resets_without_changing_chance() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        station_regiments(&mut world, 1, "BBB", 1, 7);
        // 固定下一骰为 1（疾病），它扣围城军兵力而不增加围城状态。
        world.military.siege_random =
            serde_json::from_value(serde_json::json!({"state": 23})).unwrap();
        let mut simulation = Simulation::new(date());
        simulation.set_speed(GameSpeed::Two);
        simulation.advance_days(&mut world, 1, None);
        world
            .provinces
            .get_mut(&1)
            .unwrap()
            .siege
            .as_mut()
            .unwrap()
            .status = 11;
        let counter = |world: &World| {
            let (_, chance, phase) = world.siege_counter(1, &[&world.armies()[&1]]).unwrap();
            (chance, phase)
        };

        assert_eq!(counter(&world), (28, 1. / 30.));
        simulation.advance_days(&mut world, 28, None);
        assert_eq!(counter(&world), (28, 29. / 30.));
        simulation.set_paused(true);
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(3)), 0);
        assert_eq!(counter(&world), (28, 29. / 30.));
        simulation.set_paused(false);
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(1)), 1);
        assert_eq!(
            world.province_siege(1).unwrap().last_result,
            Some(SiegeRoll::Disease)
        );
        assert_eq!(counter(&world), (28, 0.));
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(1)), 1);
        assert_eq!(counter(&world), (28, 1. / 30.));
    }

    #[test]
    fn unrelated_lead_change_gives_the_old_siege_no_capture_chance() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        world.declare_war("CCC", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 6_000);
        world.provinces.get_mut(&1).unwrap().siege = Some(SiegeProgress {
            besieger: "BBB".into(),
            days: 29,
            status: 11,
            breaches: 0,
            last_roll: None,
            last_result: None,
        });
        let counter =
            |world: &World| world.siege_counter(1, &world.armies().values().collect::<Vec<_>>());
        assert_eq!(counter(&world), Some((vec![1], 28, 29. / 30.)));
        station(&mut world, 2, "CCC", 1, 7_000);
        let random_before = serde_json::to_value(&world.military.siege_random).unwrap();
        assert_eq!(counter(&world), Some((vec![1], 0, 29. / 30.)));

        world.tick_siege(1, date(), None);

        let next = world.province_siege(1).unwrap();
        assert_eq!(next.besieger, "CCC");
        assert_eq!((next.days, next.status, next.last_roll), (1, 0, None));
        assert_eq!(
            serde_json::to_value(&world.military.siege_random).unwrap(),
            random_before
        );
    }

    #[test]
    fn a_slower_siege_keeps_its_phase_and_next_roll_after_reload() {
        let mut world = capital_world();
        for (tag, tactics) in [("AAA", Money::new(25, 1)), ("BBB", Money::new(5, 1))] {
            let mut military = crate::CountryMilitary::from_shared(&rules().combat);
            military.tactics = tactics;
            world.countries.get_mut(tag).unwrap().military = Some(military);
        }
        world.declare_war("BBB", "AAA", date()).unwrap();
        station_regiments(&mut world, 1, "BBB", 1, 7);
        for _ in 0..44 {
            world.tick_siege(1, date(), None);
        }
        assert_eq!(world.siege_phase_days(1), 45);
        assert_eq!(world.province_siege(1).unwrap().days, 44);
        assert_eq!(
            world.siege_counter(1, &[&world.armies()[&1]]).unwrap().2,
            44. / 45.
        );
        let saved = SavedGame::capture(&world, &Simulation::new(date()), "AAA");
        let mut restored = saved.restore(&world).unwrap().world;
        restored.tick_siege(1, date(), None);
        world.tick_siege(1, date(), None);
        let rolled = restored.province_siege(1).unwrap();
        assert_eq!(rolled.days, 0);
        assert!(rolled.last_roll.is_some());
        assert_eq!(Some(rolled), world.province_siege(1));
    }

    #[test]
    fn pause_speed_and_reload_keep_the_same_phase() {
        let prepare = |men: u32| {
            let mut world = capital_world();
            world.declare_war("BBB", "AAA", date()).unwrap();
            station(&mut world, 1, "BBB", 1, men);
            world
        };
        let mut paused = Simulation::new(date());
        let mut world = prepare(6_000);
        paused.set_paused(true);
        assert_eq!(paused.advance(&mut world, Duration::from_secs(30)), 0);
        assert!(world.province_siege(1).is_none());

        let mut normal = Simulation::new(date());
        normal.set_paused(false);
        normal.set_speed(GameSpeed::Two);
        let mut fast = Simulation::new(date());
        fast.set_paused(false);
        fast.set_speed(GameSpeed::Five);
        let mut slow_world = prepare(6_000);
        let mut fast_world = prepare(6_000);
        assert_eq!(normal.advance(&mut slow_world, Duration::from_secs(8)), 8);
        for _ in 0..8 {
            assert_eq!(fast.advance(&mut fast_world, Duration::ZERO), 1);
        }
        assert_eq!(slow_world.province_siege(1), fast_world.province_siege(1));

        // 读档使用每团 1000 人的正常编制；7 团超过围城门槛且不超过补给上限。
        let mut left = prepare(6_000);
        let mut right = prepare(6_000);
        station_regiments(&mut left, 1, "BBB", 1, 7);
        station_regiments(&mut right, 1, "BBB", 1, 7);
        tick(&mut left, 30);
        tick(&mut right, 30);
        let rolled = left.province_siege(1).unwrap().clone();
        assert_eq!(rolled.days, 0);
        assert!(
            rolled
                .last_roll
                .is_some_and(|roll| (1..=14).contains(&roll))
        );
        assert!(rolled.last_result.is_some());
        assert_eq!(left.province(1).unwrap().controller.as_deref(), Some("AAA"));
        let saved = SavedGame::capture(
            &left,
            &Simulation::new(date().checked_add_days(30).unwrap()),
            "AAA",
        );
        let restored = serde_json::from_value::<SavedGame>(serde_json::to_value(&saved).unwrap())
            .unwrap()
            .restore(&left)
            .unwrap();
        let mut loaded = restored.world;
        let mut continued = right;
        tick(&mut loaded, 30);
        tick(&mut continued, 30);
        assert_eq!(loaded.province_siege(1), continued.province_siege(1));
        assert_eq!(
            loaded.province(1).unwrap().controller,
            continued.province(1).unwrap().controller
        );
    }

    #[test]
    fn old_saves_gain_a_full_garrison_and_reject_broken_sieges() {
        let world = capital_world();
        let saved = SavedGame::capture(&world, &Simulation::new(date()), "AAA");
        let mut legacy = serde_json::to_value(&saved).unwrap();
        let province = legacy["provinces"]["1"].as_object_mut().unwrap();
        province.remove("garrison");
        province.remove("fort_mothballed");
        province.remove("siege");
        let loaded = serde_json::from_value::<SavedGame>(legacy)
            .unwrap()
            .restore(&world)
            .unwrap();
        assert_eq!(loaded.world.province_garrison(1), Some(1_000));
        assert!(loaded.world.province_siege(1).is_none());

        let mut legacy_siege = serde_json::to_value(&saved).unwrap();
        legacy_siege["provinces"]["1"]["siege"] = serde_json::json!({
            "besieger": "BBB",
            "days": 4,
            "status": 2
        });
        let loaded = serde_json::from_value::<SavedGame>(legacy_siege)
            .unwrap()
            .restore(&world)
            .unwrap();
        let progress = loaded.world.province_siege(1).unwrap();
        assert_eq!(progress.breaches, 0);
        assert_eq!(progress.days, 4);
        assert_eq!(progress.status, 2);

        let mut broken = land("AAA", 1);
        broken.siege = Some(SiegeProgress {
            besieger: "BBB".to_owned(),
            days: MAX_SIEGE_PHASE_DAYS,
            status: 0,
            breaches: 0,
            last_roll: None,
            last_result: None,
        });
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let error = World::new(
            [aaa, Country::new("BBB")],
            BTreeMap::from([(1, broken)]),
            [1],
            [],
            rules(),
            Vec::<LandConnection>::new(),
        );
        assert!(matches!(
            error,
            Err(WorldError::InvalidSiege { province: 1 })
        ));

        let mut over = land("AAA", 1);
        over.siege = Some(SiegeProgress {
            besieger: "BBB".to_owned(),
            days: 1,
            status: 0,
            breaches: 4,
            last_roll: None,
            last_result: None,
        });
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let error = World::new(
            [aaa, Country::new("BBB")],
            BTreeMap::from([(1, over)]),
            [1],
            [],
            rules(),
            Vec::<LandConnection>::new(),
        );
        assert!(matches!(
            error,
            Err(WorldError::InvalidSiege { province: 1 })
        ));
    }

    #[test]
    fn garrison_regrows_from_cap_without_spending_manpower() {
        // 上限 1000、基础人力 3：城市 50‰ + 人力 30‰，每月 +80。
        let mut small = owned_capital(3, false);
        assert_eq!(small.province_garrison_cap(1), 1_000);
        small.provinces.get_mut(&1).unwrap().garrison = Some(200);
        let before = small.country_manpower("AAA").unwrap().available;
        tick(&mut small, 20);
        assert_eq!(small.province_garrison(1), Some(280));
        assert_eq!(small.country_manpower("AAA").unwrap().available, before);

        small.provinces.get_mut(&1).unwrap().garrison = Some(960);
        tick(&mut small, 20);
        assert_eq!(small.province_garrison(1), Some(1_000));
        assert_eq!(small.country_manpower("AAA").unwrap().available, before);

        small.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        tick(&mut small, 20);
        assert_eq!(small.province_garrison(1), Some(1_000));
        assert_eq!(small.country_manpower("AAA").unwrap().available, before);

        // 上限 3000、基础人力 6：50‰ + 60‰，每月 +330。维也纳样本。
        let mut vienna = owned_capital(6, true);
        assert_eq!(vienna.province_garrison_cap(1), 3_000);
        vienna.provinces.get_mut(&1).unwrap().garrison = Some(1_000);
        let before = vienna.country_manpower("AAA").unwrap().available;
        tick(&mut vienna, 20);
        assert_eq!(vienna.province_garrison(1), Some(1_330));
        assert_eq!(vienna.country_manpower("AAA").unwrap().available, before);

        vienna.provinces.get_mut(&1).unwrap().garrison = Some(3_000);
        tick(&mut vienna, 20);
        assert_eq!(vienna.province_garrison(1), Some(3_000));
        assert_eq!(vienna.country_manpower("AAA").unwrap().available, before);

        // 11 月 30 日置围城，下一天月初仍不恢复。随后的围城结算可能清掉进度。
        let mut besieged = owned_capital(3, false);
        besieged.provinces.get_mut(&1).unwrap().garrison = Some(200);
        besieged.provinces.get_mut(&1).unwrap().siege = Some(SiegeProgress {
            besieger: "BBB".to_owned(),
            days: 1,
            status: 0,
            breaches: 0,
            last_roll: None,
            last_result: None,
        });
        let before = besieged.country_manpower("AAA").unwrap().available;
        let mut simulation = Simulation::new(GameDate::new(1444, 11, 30).unwrap());
        assert_eq!(simulation.advance_days(&mut besieged, 1, None).days, 1);
        assert_eq!(besieged.province_garrison(1), Some(200));
        assert_eq!(besieged.country_manpower("AAA").unwrap().available, before);

        // 停用、控制者不是所有者：产品规则，不恢复。
        let mut mothballed = owned_capital(3, false);
        mothballed.set_fort_mothballed(1, true).unwrap();
        tick(&mut mothballed, 20);
        assert_eq!(mothballed.province_garrison(1), Some(0));

        let mut occupied = owned_capital(3, false);
        occupied.provinces.get_mut(&1).unwrap().garrison = Some(200);
        occupied.provinces.get_mut(&1).unwrap().controller = Some("BBB".to_owned());
        let before = occupied.country_manpower("AAA").unwrap().available;
        tick(&mut occupied, 20);
        assert_eq!(occupied.province_garrison(1), Some(200));
        assert_eq!(occupied.country_manpower("AAA").unwrap().available, before);

        // 人力字段缺失时只留城市 50‰。人力池为空也不扣、也不挡住恢复。
        let mut missing = owned_capital(3, false);
        missing.provinces.get_mut(&1).unwrap().development.manpower = None;
        missing.provinces.get_mut(&1).unwrap().garrison = Some(200);
        missing
            .countries
            .get_mut("AAA")
            .unwrap()
            .manpower
            .as_mut()
            .unwrap()
            .available = 0;
        missing.reinforce_garrisons();
        assert_eq!(missing.province_garrison(1), Some(250));
        assert_eq!(
            missing.countries["AAA"]
                .manpower
                .as_ref()
                .unwrap()
                .available,
            0
        );
    }

    #[test]
    fn ai_holds_a_legal_siege_and_ignores_one_it_cannot_feed() {
        let mut world = capital_world();
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 6_000);
        let decision = world.direct_war_ai(Some("AAA"), date());
        let army = decision
            .iter()
            .find(|decision| decision.country == "BBB")
            .unwrap()
            .armies
            .first()
            .unwrap();
        assert_eq!(army.action, "stay");
        assert_eq!(army.reason, "advance_on_target");

        world.military.armies.get_mut(&1).unwrap().regiments[0].strength = 2_000;
        let decision = world.direct_war_ai(Some("AAA"), date());
        let army = decision
            .iter()
            .find(|decision| decision.country == "BBB")
            .unwrap()
            .armies
            .first()
            .unwrap();
        assert_ne!(army.reason, "advance_on_target");
    }

    #[test]
    fn ai_marches_onto_an_enemy_fort_it_can_besiege() {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        let mut world = world_of(
            vec![aaa, Country::new("BBB")],
            vec![(1, land("AAA", 4)), (2, land("BBB", 4))],
            vec![],
            vec![LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            }],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 2, 6_000);
        let decision = world.direct_war_ai(Some("AAA"), date());
        let army = &decision[0].armies[0];
        assert_eq!(army.action, "move");
        assert_eq!(army.destination, Some(1));
    }

    #[test]
    fn unfortified_occupation_still_finishes_without_a_siege() {
        let mut world = world_of(
            vec![Country::new("AAA"), Country::new("BBB")],
            vec![(1, land("AAA", 4))],
            vec![],
            vec![],
        );
        world.declare_war("BBB", "AAA", date()).unwrap();
        station(&mut world, 1, "BBB", 1, 1_000);
        tick(&mut world, 30);
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert!(world.province_siege(1).is_none());
        assert!(world.province(1).unwrap().occupation.is_none());
    }
}
