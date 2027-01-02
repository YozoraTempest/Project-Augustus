// SPDX-License-Identifier: GPL-3.0-only

//! 要塞围城与驻军。
//!
//! 围城和驻军共用建筑等级之和与当前首都加成。建筑维护与控制区只看建筑。
//! 人数 = 条数 × `GARRISON_SIZE` × (1000 + 国家 `garrison_size` 千分比) / 1000，向零截断。
//! Country and province contributions include monuments owned by the current country.
//! 奇观易主后上限按新所有者重算，已经在营的人数不立刻下调，只在读档时截到当时上限。
//! 推进围城所需的是满员团数，不是当前驻军人数的三倍。
//! 真实等级大于 0 且当前驻军为 0 时要 1 个满员团。否则团数是
//! 等级 × `SIEGE_FORCE_NEEDED_MULTIPLIER` × (1000 + 国家 `garrison_size` 千分比) / 1000，
//! 向零截断，再乘 `GARRISON_SIZE`。省份 `local_garrison_size` 不接。不足时暂停，不退已有天数。
//! 驻军少于 `SIEGE_GARRISON_SURRENDER` 时同样要达到这个人数才当天结束。
//! 围攻军全部离开、撤退或继续行军时清除围城。交战当天暂停。
//! 换一个交战方时进度作废，与无要塞占领使用同一条项目规则。破墙次数一并清掉。
//! Phase length combines tactics, defensiveness and siege ability.
//! 骰子 14 面。
//! 顺序是投降、疾病、破墙，然后才按 `< 5`、`< SIEGE_WIN - 8`、`< SIEGE_WIN - 6`、`< SIEGE_WIN - 4`、`< SIEGE_WIN` 分档。
//! 达到 `SIEGE_WIN` 投降。自然 1 造成疾病，除非修正后已经达到投降。
//! 破墙分 = 骰子 + 过时要塞项 / 2 + 炮兵加成 / 2。两项都再向零截断。次数未满 `MAX_BREACH` 且总点数未到投降才破墙。
//! 过时要塞项在攻方为空或要塞停用时为 0。国家 `fort_level` 还没有来源，调用处传 0，所以这项目前是 0。
//! 炮兵加成按当前围城一侧的有效炮兵兵力计算；将领取参战军队最高围城点数，沿海封锁按当前覆盖率减少未封锁惩罚。
//! 破墙：次数 +1，状态 +2。不改控制者，不改要塞等级。
//! 驻军按当前人数的整千数扣除：缺补给 10、缺粮 30、缺水及破墙 50、逃兵 100。
//! 疾病按 `SIEGE_DISEASE_IMPACT` 乘团的最大兵力 `REGIMENT_STRENGTH` 扣除。
//! 停用会立刻清空驻军，但不取消攻守反转。
//! 月度恢复以驻军上限为基数，合计城市和基础人力增速后向零截断。
//! 满员增量为 0，不扣人力池。围城进行中本月不恢复。
//! 启用且控制者是所有者才恢复，这是产品规则。
//! 围城只改变控制者。状态上限是 `SIEGE_MEMORY + trunc(等级 * SIEGE_MEMORY_SCALED)`，向零截断。

mod assault;
use crate::DirtyDomains as D;
use crate::combat::CombatDice;
use std::collections::BTreeMap;

use crate::{
    Army, BuildingDefinition, Country, GameDate, ModifierAccumulator, ModifierBreakdown,
    ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money,
    OCCUPATION_PHASE_DAYS, Province, ProvinceKind, REGIMENT_STRENGTH, SiegeProgress, SiegeRoll,
    UnitKind, WorldError,
};

use crate::combat::thousandths;
use crate::events::{EventKind, EventSink, emit};

use super::{World, occupation::ArmiesByProvince};

/// `GARRISON_SIZE`。
const GARRISON_SIZE: u32 = 1_000;
/// `SIEGE_FORCE_NEEDED_MULTIPLIER`。
const SIEGE_FORCE_NEEDED_MULTIPLIER: u64 = 3;
/// `SIEGE_GARRISON_SURRENDER`。
const SIEGE_GARRISON_SURRENDER: u32 = 100;
/// `SIEGE_WIN`。
const SIEGE_WIN: u32 = 20;
/// `DAYS_PER_SIEGE_PHASE`。
const BASE_PHASE_DAYS: u32 = 30;
const MAX_TACTICS_TERM: i32 = 500;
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
/// 围城骰面数。对 14 取余后加 1。
const SIEGE_DICE_SIDES: u32 = 14;

/// 由贸易政策投影按国家和节点整体刷新，不在围城进度中固化。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct NodeSiegeModifiers {
    pub artillery_levels: i32,
    pub siege_ability_permille: i32,
}

pub(super) type NodeSiegeIndex = BTreeMap<String, BTreeMap<String, NodeSiegeModifiers>>;

#[derive(Clone, Copy, Debug)]
pub struct SiegeContext<'a> {
    pub attacker: Option<&'a str>,
    pub province: u32,
    pub node: Option<&'a str>,
    pub fort: u32,
    pub artillery_strength: u64,
    pub artillery_cap: i64,
    pub siege_ability_permille: i64,
}

impl SiegeContext<'_> {
    pub fn artillery_bonus(&self) -> i32 {
        capped_artillery_bonus(self.fort, self.artillery_strength, self.artillery_cap)
    }
}

fn capped_artillery_bonus(level: u32, strength: u64, cap: i64) -> i32 {
    if cap <= 0 {
        return 0;
    }
    let fort = i32::try_from(level).unwrap_or(i32::MAX);
    let bonus = artillery_bonus(
        fort,
        strength.min((i64::MAX / ARTILLERY_LEVEL_FACTOR) as u64) as i64,
        cap,
        ARTILLERY_LEVEL_FACTOR,
    );
    i32::try_from(bonus).unwrap_or(i32::MAX)
}

struct SiegeSide<'a> {
    lead: &'a str,
    members: &'a [&'a str],
    includes_owner: bool,
}

struct PhaseOutcome {
    result: SiegeRoll,
    status_bonus: u32,
    garrison_loss_per_thousand: u32,
    disease: bool,
    surrender: bool,
}

fn building_levels(province: &Province, buildings: &BTreeMap<String, BuildingDefinition>) -> u32 {
    province
        .buildings
        .iter()
        .filter_map(|id| buildings.get(id))
        .fold(0u32, |sum, b| sum.saturating_add(b.fort_level))
}

pub(super) fn fort_level<'a>(
    province: &Province,
    id: u32,
    country: impl FnOnce(&str) -> Option<&'a Country>,
    buildings: &BTreeMap<String, BuildingDefinition>,
    capital_level: Option<i32>,
) -> u32 {
    if province.kind != ProvinceKind::Land {
        return 0;
    }
    let building = building_levels(province, buildings);
    if province
        .owner
        .as_deref()
        .and_then(country)
        .and_then(|c| c.capital)
        == Some(id)
    {
        building.saturating_add_signed(capital_level.unwrap_or_default())
    } else {
        building
    }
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

impl SiegeProgress {
    fn limit_to_fort(&mut self, level: u32) {
        self.status = self.status.min(max_siege_status(level));
    }
}

// v28 capitals could reach the level-two status ceiling without a building.
// Reconcile only the excess status of a live siege, as for a capital move.
pub(super) fn reconcile_saved_capital(
    id: u32,
    p: &mut Province,
    level: u32,
    wars: &crate::WarState,
    military: &crate::MilitaryState,
) {
    let Some(progress) = &mut p.siege else { return };
    if progress.status > max_siege_status(level)
        && progress.status <= max_siege_status(2)
        && p.occupation.is_none()
        && !p.fort_mothballed
        && p.garrison.is_some_and(|men| men > 0)
        && progress
            .last_roll
            .is_some_and(|roll| (1..=SIEGE_DICE_SIDES).contains(&u32::from(roll)))
        && !matches!(progress.last_result, None | Some(SiegeRoll::Surrender))
        && p.controller.as_ref().is_some_and(|tag| {
            wars.active
                .values()
                .any(|war| war.binds(tag, &progress.besieger))
        })
        && military.armies.values().any(|army| {
            army.country == progress.besieger
                && army.province == id
                && army.movement.is_none()
                && army.strength() > 0
                && !army.is_exiled()
                && !army.is_retreating()
        })
    {
        progress.limit_to_fort(level);
    }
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
    pub fn province_fort_level(&self, id: u32) -> u32 {
        self.province(id).map_or(0, |p| {
            fort_level(
                p,
                id,
                |tag| self.country(tag),
                &self.buildings,
                self.military_rules.war_costs.capital_level,
            )
        })
    }

    /// 按目标日期的省份、所属国和当前内容栈的建筑定义计算预览要塞等级。
    pub fn preview_fort_level(&self, id: u32, province: &Province, country: &Country) -> u32 {
        fort_level(
            province,
            id,
            |tag| (tag == country.tag()).then_some(country),
            &self.buildings,
            self.military_rules.war_costs.capital_level,
        )
    }

    pub fn province_garrison(&self, id: u32) -> Option<u32> {
        self.province(id).and_then(|province| province.garrison)
    }

    pub fn province_garrison_cap(&self, id: u32) -> u32 {
        garrison_cap(
            self.province_fort_level(id),
            province_garrison_permille(self, id),
        )
    }

    pub fn set_node_siege_modifiers(
        &mut self,
        attacker: &str,
        nodes: BTreeMap<String, NodeSiegeModifiers>,
    ) {
        if nodes.is_empty() {
            self.node_siege.remove(attacker);
        } else {
            self.node_siege.insert(attacker.to_owned(), nodes);
        }
        self.change_log.country(D::MILITARY, attacker);
    }

    /// 未指定主攻国时只使用全局基础值，不能用省主或控制者代替。
    pub fn siege_context<'a>(
        &'a self,
        attacker: Option<&'a str>,
        province: u32,
        artillery_strength: u64,
    ) -> SiegeContext<'a> {
        let node = self.trade_graph.province_node(province);
        let policy = self.siege_policy(attacker, node);
        SiegeContext {
            attacker,
            province,
            node,
            fort: self.province_fort_level(province),
            artillery_strength,
            artillery_cap: self.siege_artillery_cap(attacker, policy),
            siege_ability_permille: self.siege_ability(
                attacker,
                province,
                policy,
                self.army_rows().values(),
            ),
        }
    }

    fn siege_artillery_cap(&self, attacker: Option<&str>, policy: NodeSiegeModifiers) -> i64 {
        let key = ModifierKey::ArtilleryLevelsAvailableVsFort;
        // 已加载的 base_values 已包含在国家汇总中，只在缺声明时补默认值。
        let base = self.economy_rules.base_modifiers.get(&key);
        let levels = match attacker.filter(|tag| self.country(tag).is_some()) {
            Some(tag) => {
                self.country_flat(tag, key)
                    + if base.is_none() {
                        Money::from(ARTILLERY_LEVEL_CAP)
                    } else {
                        Money::ZERO
                    }
            }
            None => match base {
                Some(ModifierValue::Flat(value)) => *value,
                _ => Money::from(ARTILLERY_LEVEL_CAP),
            },
        };
        i64::try_from(levels.trunc()).unwrap_or_default() + i64::from(policy.artillery_levels)
    }

    fn siege_policy(&self, attacker: Option<&str>, node: Option<&str>) -> NodeSiegeModifiers {
        attacker
            .and_then(|tag| self.node_siege.get(tag)?.get(node?))
            .copied()
            .unwrap_or_default()
    }

    fn siege_ability<'a>(
        &self,
        attacker: Option<&str>,
        province: u32,
        policy: NodeSiegeModifiers,
        armies: impl Iterator<Item = &'a Army>,
    ) -> i64 {
        attacker.map_or(0, |tag| self.country_rate(tag, ModifierKey::SiegeAbility))
            + attacker
                .and_then(|tag| {
                    let controller = self.province(province)?.controller.as_deref()?;
                    armies
                        .filter(|a| a.country == tag && self.can_besiege(a, province, controller))
                        .filter_map(|a| {
                            Some((
                                self.army_general(a.id())?.siege,
                                self.leader_rate(a.general, "siege_ability"),
                            ))
                        })
                        .max()
                        .map(|(_, bonus)| bonus)
                })
                .unwrap_or_default()
            + i64::from(policy.siege_ability_permille)
            + attacker
                .zip(self.province(province).and_then(|p| p.owner.as_deref()))
                .map_or(0, |(actor, host)| self.spy_siege_bonus(actor, host))
    }

    pub fn artillery_bonus_at_siege(&self, id: u32, strength: u64) -> i32 {
        self.artillery_bonus_at_siege_for(id, strength, None)
    }

    /// 开围前按计划主攻国预览。已有围城时，增援沿用当前主攻国的修正。
    pub fn artillery_bonus_at_siege_for(
        &self,
        id: u32,
        strength: u64,
        prospective: Option<&str>,
    ) -> i32 {
        self.siege_artillery_calculator(id, prospective)(strength)
    }

    /// 固定本次选择的要塞和主攻方，候选军队与集结后的炮兵人数分别代入。
    pub(super) fn siege_artillery_calculator(
        &self,
        id: u32,
        prospective: Option<&str>,
    ) -> impl Fn(u64) -> i32 + use<> {
        let attacker = self
            .province_siege(id)
            .map(|siege| siege.besieger.as_str())
            .or(prospective);
        let policy = self.siege_policy(attacker, self.trade_graph.province_node(id));
        let level = self.province_fort_level(id);
        let cap = self.siege_artillery_cap(attacker, policy);
        move |strength| capped_artillery_bonus(level, strength, cap)
    }

    /// 推进围城所需的人数。没有要塞时为空。
    /// 驻军为 0 时是 1 个满员团。否则按要塞等级换算团数，不按当前人数的三倍。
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
            (Some(siege), Some(controller)) => self.phase_days_for(id, &siege.besieger, controller),
            _ => BASE_PHASE_DAYS,
        }
    }

    fn phase_days_for(&self, id: u32, attacker: &str, defender: &str) -> u32 {
        self.phase_days_with_armies(id, attacker, defender, self.army_rows().values())
    }

    fn phase_days_with_armies<'a>(
        &self,
        id: u32,
        attacker: &str,
        defender: &str,
        armies: impl Iterator<Item = &'a Army>,
    ) -> u32 {
        let profile = |tag: &str, table: &BTreeMap<u32, u32>| {
            if tag == crate::REBEL_TAG {
                self.country_military(&self.rebels.factions.get(table.get(&id)?)?.owner_country)
            } else {
                self.country_military(tag)
            }
        };
        let tactics = profile(attacker, &self.rebels.besiegers)
            .zip(profile(defender, &self.rebels.province_occupiers))
            .map_or(0, |(attack, defense)| {
                tactics_difference(thousandths(attack.tactics), thousandths(defense.tactics))
            });
        let defense = self
            .province_modifier_breakdown(id, crate::ModifierKey::Defensiveness)
            .unwrap()
            .permille_total;
        let policy = self.siege_policy(Some(attacker), self.trade_graph.province_node(id));
        let ability = self.siege_ability(Some(attacker), id, policy, armies);
        phase_length_days(defense as i32, 0, ability as i32, tactics)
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
                    let outcome =
                        self.siege_phase_outcomes(id, &side, siege, self.army_rows().values());
                    let wins = (1..=SIEGE_DICE_SIDES)
                        .filter(|&roll| outcome(roll).surrender)
                        .count();
                    wins as u32 * 100 / SIEGE_DICE_SIDES
                };
                (chance, self.phase_days_for(id, side.lead, controller))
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

    /// 控制区和维护费只计实际建筑。
    pub fn building_fort_levels(&self, id: u32) -> u32 {
        self.province(id)
            .map_or(0, |p| building_levels(p, &self.buildings))
    }

    /// 停用立刻清空驻军。重新启用后靠每月恢复，不立即补满。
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
                D::TREASURY | D::PROVINCE_ECO | D::MILITARY | D::MODIFIERS | D::ESTATES,
                id,
                province.owner.as_deref(),
            );
        }
        province.fort_mothballed = mothballed;
        if mothballed {
            if let Some(s) = &mut province.siege {
                s.assault = None;
            }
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
        let level = self.province_fort_level(id);
        if level == 0 {
            let province = self.provinces.get_mut(&id).expect("core_text");
            province.garrison = None;
            province.fort_mothballed = false;
            province.siege = None;
            return;
        }

        let cap = garrison_cap(level, province_garrison_permille(self, id));
        let province = self.provinces.get_mut(&id).expect("core_text");
        province.garrison = Some(if province.fort_mothballed {
            0
        } else {
            province.garrison.unwrap_or(cap).min(cap)
        });
        province.occupation = None;
        if let Some(progress) = &mut province.siege {
            progress.limit_to_fort(level);
        }
    }

    pub(super) fn collect_fort_modifiers(
        &self,
        id: u32,
        p: &Province,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let rules = &self.military_rules.war_costs;
        let mut push = |source, amount| {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source,
                value: ModifierValue::Flat(amount),
            })
        };
        match key {
            ModifierKey::FortLevel
                if p.owner
                    .as_deref()
                    .and_then(|tag| self.country(tag))
                    .and_then(|c| c.capital)
                    == Some(id) =>
            {
                if let Some(level) = rules.capital_level {
                    push(ModifierSource::CapitalCity, Money::from(level));
                }
            }
            ModifierKey::GarrisonGrowth => {
                if let Some(rate) = rules.city_growth
                    && self.is_city(id)
                {
                    push(ModifierSource::City, rate);
                }
                if let (Some(rate), Some(base)) = (rules.manpower_growth, p.development.manpower) {
                    push(ModifierSource::BaseManpower, rate * Money::from(base));
                }
            }
            _ => {}
        }
    }

    /// 城市与基础人力保留原始比例，额外地方修正可沿用千分率。
    pub fn garrison_growth_rate(&self, id: u32) -> Option<Money> {
        let rates = self.province_modifier_breakdown(id, ModifierKey::GarrisonGrowth)?;
        Some(rates.flat_total + Money::new(rates.permille_total, 3))
    }

    /// 每月 1 日结算，停用、围城、敌占时不补，不扣国家人力。
    pub(crate) fn reinforce_garrisons(&mut self) {
        let ids: Vec<u32> = self.active_provinces.iter().copied().collect();
        for id in ids {
            let level = self.province_fort_level(id);
            if level == 0 {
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
            let cap = garrison_cap(level, size_permille);
            let current = province.garrison.unwrap_or(0);
            if current >= cap {
                continue;
            }
            let modifier = self
                .garrison_growth_rate(id)
                .unwrap_or_default()
                .clamp(Money::ZERO, Money::ONE);
            let gain = u32::try_from((Money::from(cap) * modifier).trunc())
                .unwrap()
                .min(cap.saturating_sub(current));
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
            *garrison += gain;
        }
    }

    pub(crate) fn tick_sieges(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        self.tick_provinces_with_besiegers(
            |province| province.siege.is_some(),
            |world, province, armies| world.tick_siege(province, date, armies, sink.as_deref_mut()),
        );
    }

    fn tick_siege(
        &mut self,
        id: u32,
        date: GameDate,
        armies: &ArmiesByProvince,
        sink: Option<&mut EventSink>,
    ) -> bool {
        if self.province_fort_level(id) == 0 {
            self.clear_siege(id);
            return false;
        }
        if self.battle_in_province(id).is_some() {
            return false;
        }
        let Some(controller) = self.provinces[&id].controller.clone() else {
            self.clear_siege(id);
            return false;
        };
        let owner = self.provinces[&id].owner.clone().expect("core_text");
        let men = self.count_besiegers(id, &controller, armies.at(self, id));
        self.track_rebel_besieger(id, &controller, men.contains_key(crate::REBEL_TAG));
        if men.is_empty() {
            self.clear_siege(id);
            return false;
        }
        let garrison = self.provinces[&id].garrison.unwrap_or(0);
        let required = self.siege_required_men(id).expect("core_text");
        let groups = self.siege_groups(&men);
        let leading = self.leading_side(&men, &groups, &owner, required);
        if let Some(progress) = self.province_siege(id)
            && let Some(assault) = progress.assault.clone()
        {
            let attacker = progress.besieger.clone();
            if let Some(side) = self.leading_side(&men, &groups, &owner, 1)
                && side.lead == attacker
                && assault.controller == controller
                && garrison > 0
                && self.assault_infantry_from(&attacker, id, armies.at(self, id)) > 0
            {
                if self.resolve_assault(id, &attacker, assault, armies) {
                    return self.finish_siege(id, &side, date, sink);
                }
                return false;
            }
            self.provinces
                .get_mut(&id)
                .unwrap()
                .siege
                .as_mut()
                .unwrap()
                .assault = None;
            self.change_log.province(D::MILITARY, id, Some(&owner));
        }
        if garrison < SIEGE_GARRISON_SURRENDER {
            if let Some(side) = leading {
                return self.finish_siege(id, &side, date, sink);
            }
            return false;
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
            return false;
        };
        let continued = recorded
            .as_ref()
            .is_some_and(|progress| self.same_war_side(&progress.besieger, side.lead));
        let previous = if continued {
            recorded.expect("core_text")
        } else {
            SiegeProgress {
                assault: None,
                besieger: side.lead.to_owned(),
                days: 0,
                status: 0,
                breaches: 0,
                last_roll: None,
                last_result: None,
            }
        };
        self.change_log
            .province(self.siege_domains(!continued), id, Some(&owner));
        let days = previous.days + 1;
        if days >= self.phase_days_with_armies(id, side.lead, &controller, armies.at(self, id)) {
            return self.resolve_siege_phase(id, &side, &previous, armies, date, sink);
        }
        self.provinces.get_mut(&id).expect("core_text").siege = Some(SiegeProgress {
            assault: None,
            besieger: side.lead.to_owned(),
            days,
            status: previous.status,
            breaches: previous.breaches,
            last_roll: previous.last_roll,
            last_result: previous.last_result,
        });
        false
    }

    fn siege_phase_outcomes<'a>(
        &self,
        id: u32,
        side: &SiegeSide<'_>,
        progress: &SiegeProgress,
        armies: impl Iterator<Item = &'a Army>,
    ) -> impl Fn(u32) -> PhaseOutcome {
        let (status, breaches) = (progress.status, progress.breaches);
        let controller = self.provinces[&id].controller.as_deref().unwrap();
        let mut leader = 0;
        let mut strength = 0;
        for army in armies {
            if side.members.contains(&army.country.as_str())
                && self.can_besiege(army, id, controller)
            {
                if let Some(general) = self.army_general(army.id()) {
                    leader = leader.max(i32::from(general.siege));
                }
                strength += army.composition(UnitKind::Artillery).1;
            }
        }
        let fort_level = self.province_fort_level(id);
        let mothballed = self
            .province(id)
            .is_some_and(|province| province.fort_mothballed);
        let province_fort = i32::try_from(fort_level).unwrap_or(i32::MAX);
        // 能进结算说明攻方侧非空。国家 fort_level 仍传 0。
        let obsolete = obsolete_fort_term(true, mothballed, 0, province_fort);
        // 轮到另一方接手时，旧进度的围城国可能与本次主攻国不同。
        let attacker = Some(side.lead);
        let policy = self.siege_policy(attacker, self.trade_graph.province_node(id));
        let artillery = capped_artillery_bonus(
            fort_level,
            strength,
            self.siege_artillery_cap(attacker, policy),
        );
        // Unblockaded coastal forts impose a two-point siege penalty.
        let leader = leader
            - if self.port_sea(id).is_some() {
                i32::try_from(((Money::ONE - self.blockade_coverage(id)) * Money::from(2)).round())
                    .unwrap()
            } else {
                0
            };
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
        progress: &SiegeProgress,
        armies: &ArmiesByProvince,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> bool {
        let roll = self.military.siege_random.roll_to(SIEGE_DICE_SIDES);
        let (status, breaches) = (progress.status, progress.breaches);
        let outcome = self.siege_phase_outcomes(id, side, progress, armies.at(self, id))(roll);
        if outcome.surrender {
            return self.finish_siege(id, side, date, sink);
        }
        if outcome.disease {
            self.apply_siege_disease(id, side.members, armies);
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
        // 疾病可移除整军。按原驻地编号重读存活军队，其他围城方也能维持进度。
        let controller = self.provinces[&id].controller.as_deref().unwrap();
        if !armies
            .at(self, id)
            .any(|army| self.can_besiege(army, id, controller))
        {
            self.clear_siege(id);
            return false;
        }
        self.provinces.get_mut(&id).expect("core_text").siege = Some(SiegeProgress {
            assault: None,
            besieger: side.lead.to_owned(),
            days: 0,
            status: next_status,
            breaches: next_breaches,
            last_roll: Some(u8::try_from(roll).unwrap_or(u8::MAX)),
            last_result: Some(outcome.result),
        });
        false
    }

    fn apply_siege_disease(&mut self, province: u32, members: &[&str], armies: &ArmiesByProvince) {
        let controller = self.provinces[&province]
            .controller
            .as_deref()
            .expect("core_text");
        let ids: Vec<u32> = armies
            .at(self, province)
            .filter(|army| {
                members.contains(&army.country.as_str())
                    && self.can_besiege(army, province, controller)
            })
            .map(Army::id)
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
            if let Some(a) = self.military.armies.remove(&id) {
                self.end_mercenary(id);
                self.forget_rebel_army(&a);
            }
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
    ) -> bool {
        let owner = self.provinces[&id].owner.clone().expect("core_text");
        let next = if side.includes_owner
            || (side.lead != crate::REBEL_TAG
                && self.provinces[&id].controller.as_deref() == Some(crate::REBEL_TAG)
                && !self.at_war(side.lead.as_ref(), &owner))
        {
            owner
        } else {
            self.occupation_recipient(side.lead, &owner).to_owned()
        };
        self.clear_siege(id);
        if next != crate::REBEL_TAG
            && self.provinces[&id].controller.as_deref() == Some(next.as_str())
        {
            return false;
        }
        let lost = self.provinces[&id].controller.clone();
        emit(sink, date, || EventKind::SiegeCompleted {
            province: id,
            occupier: next.clone(),
            previous_controller: self.provinces[&id].controller.clone().unwrap(),
        });
        // 仅实际攻陷后给主攻国一次奖励，按攻陷前等级每级四分之一点。
        let level = self.province_fort_level(id);
        self.finish_control(id, &next, date);
        if level > 0 && self.provinces[&id].controller.as_deref() == Some(next.as_str()) {
            use crate::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
            self.change_tradition(
                side.lead,
                Branch::Army,
                i64::from(level) * MICRO_PER_POINT / 4,
                TraditionSource::Fort(id),
                date,
            );
        }
        if side.lead != crate::REBEL_TAG
            && let Some(lost) = lost
        {
            use crate::script::{OnAction, ScopeTarget::*};
            self.scoped_hook(
                OnAction::SiegeWonCountry,
                Country(side.lead.into()),
                Province(id),
                date,
            );
            self.scoped_hook(
                OnAction::SiegeWonProvince,
                Province(id),
                Country(lost),
                date,
            );
        }
        next == crate::REBEL_TAG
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
            .province(self.siege_domains(true), id, province.owner.as_deref());
        self.provinces.get_mut(&id).unwrap().siege = None;
    }
}

impl World {
    pub(crate) fn resume_capital_occupation(
        &mut self,
        record: &crate::ResumedCapitalOccupation,
    ) -> Result<(), WorldError> {
        let id = record.province;
        let siege = &record.siege;
        let invalid = WorldError::InvalidSiege { province: id };
        let Some(controller) = self.provinces[&id].controller.as_deref() else {
            return Err(invalid);
        };
        // 旧首都无建筑时按二级围城，但只有一团驻军。等级和驻军不能互推。
        let bonus = self
            .military_rules
            .war_costs
            .capital_level
            .unwrap_or_default();
        if self.building_fort_levels(id) != 0
            || bonus != 0
            || record.garrison == 0
            || record.garrison > garrison_cap(1, province_garrison_permille(self, id))
            || !siege.valid_capital_phase()
            || !self.at_war(controller, &siege.besieger)
            || self.phase_days_for(id, &siege.besieger, controller) != OCCUPATION_PHASE_DAYS
            || !self.can_resume_occupation(id, controller, &siege.besieger)
        {
            return Err(invalid);
        }
        // 只保留等长阶段内已经过的有效天数。第 0 日没有占领行，次日照常推进。
        if siege.days > 0 {
            self.provinces.get_mut(&id).unwrap().occupation = Some(crate::OccupationProgress {
                occupier: siege.besieger.clone(),
                days: siege.days,
            });
        }
        Ok(())
    }
}

impl SiegeProgress {
    fn valid_capital_phase(&self) -> bool {
        if self.assault.is_some()
            || self.days >= OCCUPATION_PHASE_DAYS
            || self.status > max_siege_status(2)
            || !breach_count_allowed(self.breaches)
            || self.status < self.breaches * BREACH_STATUS_BONUS
        {
            return false;
        }
        match (self.last_roll, self.last_result) {
            (None, None) => self.days > 0 && self.status == 0,
            (Some(roll), Some(result)) if (1..=SIEGE_DICE_SIDES).contains(&u32::from(roll)) => {
                if (roll == 1) != (result == SiegeRoll::Disease) {
                    return false;
                }
                match result {
                    SiegeRoll::Surrender => false,
                    SiegeRoll::Breach => self.breaches > 0,
                    SiegeRoll::Disease | SiegeRoll::StatusQuo => true,
                    SiegeRoll::SuppliesShortage => self.status >= SIEGE_BONUS_SUPPLIES_SHORTAGE,
                    SiegeRoll::FoodShortage => self.status >= SIEGE_BONUS_FOOD_SHORTAGE,
                    SiegeRoll::WaterShortage => self.status >= SIEGE_BONUS_WATER_SHORTAGE,
                    SiegeRoll::DefendersDesert => self.status >= SIEGE_BONUS_DEFENDERS_DESERT,
                }
            }
            _ => false,
        }
    }
}
