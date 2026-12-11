// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::BTreeMap;

use crate::{
    Army, GameDate, Money, REGIMENT_STRENGTH, UnitKind,
    compute::{BatchSize, propose_then_resolve},
};

use super::World;
use super::supply::{next_supply_date, province_at, regiment_loss};

#[derive(Debug, Clone, PartialEq, Eq)]
/// 月初结算时一支军队得到的补员人数、费用以及资源短缺情况。
pub struct ArmyReinforcement {
    pub men: u64,
    pub cost: Money,
    full: bool,
    pub short_manpower: bool,
    pub short_treasury: bool,
}

impl ArmyReinforcement {
    fn label(&self) -> String {
        if self.full {
            return "core_text：core_text".to_owned();
        }
        let mut text = format!(
            "core_text：+{} core_text，{:.3} core_text",
            self.men, self.cost
        );
        let mut reasons = Vec::new();
        if self.short_manpower {
            reasons.push("core_text");
        }
        if self.short_treasury {
            reasons.push("core_text");
        }
        if !reasons.is_empty() {
            text.push('（');
            text.push_str(&reasons.join("、"));
            text.push('）');
        }
        text
    }
}

#[derive(Debug)]
struct CountryReinforcement {
    men: u64,
    cost: Money,
    grants: Vec<(u32, usize, u32)>,
    armies: BTreeMap<u32, ArmyReinforcement>,
}

struct RegimentDemand {
    index: usize,
    kind: UnitKind,
    wanted: u64,
}

struct ArmyDemand {
    id: u32,
    full: bool,
    regiments: Vec<RegimentDemand>,
}

impl World {
    /// 下一次月初结算军费、恢复人力、抵达并损耗之后，这支军队会得到的补员。
    pub fn army_reinforcement_text(&self, army_id: u32, date: GameDate) -> Option<String> {
        self.army_reinforcement(army_id, date)
            .as_ref()
            .map(ArmyReinforcement::label)
    }

    /// 返回 `army_id` 对应军队在 `date` 后下一次月初结算的补员预测；不参加结算时返回空。
    pub fn army_reinforcement(&self, army_id: u32, date: GameDate) -> Option<ArmyReinforcement> {
        let tag = &self.armies().get(&army_id)?.country;
        let next = next_supply_date(date)?;
        let mut plan = self.reinforcement_plan(tag, Some(next), || {
            let (budget, annual_income) = self.budget_before_reinforcement(tag);
            (
                self.forecast_settled_treasury(tag, next, annual_income, budget.balance()),
                self.manpower_before_reinforcement(tag),
            )
        });
        plan.armies.remove(&army_id)
    }

    pub(super) fn forecast_reinforcement_cost(
        &self,
        tag: &str,
        date: GameDate,
        annual_income: Money,
        operating_balance: Money,
    ) -> Money {
        if self.military_rules.extra_land_reinforce_cost.is_zero()
            || self.military_rules.land_maintenance_factor.is_zero()
            || self.monthly_reinforcement_men(tag, Money::ONE) == 0
        {
            return Money::ZERO;
        }
        let Some(next) = next_supply_date(date) else {
            return Money::ZERO;
        };
        let treasury = self.forecast_settled_treasury(tag, next, annual_income, operating_balance);
        if treasury <= Money::ZERO {
            return Money::ZERO;
        }
        self.reinforcement_plan(tag, Some(next), || {
            (treasury, self.manpower_before_reinforcement(tag))
        })
        .cost
    }

    /// 使用当前国库和人力给各国不满编团补员。调用方须先完成月初军费、人力恢复和损耗。
    pub(crate) fn reinforce_armies(&mut self) {
        let tags: Vec<_> = self.countries.keys().cloned().collect();
        for tag in tags {
            let treasury = self.countries[&tag].finances.treasury();
            let manpower = self.countries[&tag]
                .manpower
                .as_ref()
                .expect("core_text")
                .available;
            let plan = self.reinforcement_plan(&tag, None, || (treasury, manpower));
            for (army_id, index, men) in plan.grants {
                self.change_log.army(D::MILITARY, army_id, &tag);
                self.military
                    .armies
                    .get_mut(&army_id)
                    .expect("core_text")
                    .regiments[index]
                    .strength += men;
            }
            let country = self.countries.get_mut(&tag).expect("core_text");
            country.finances.settle_reinforcement(plan.cost);
            country.manpower.as_mut().expect("core_text").available -= plan.men;
            if plan.men > 0 {
                self.change_log.country(D::TREASURY | D::MANPOWER, &tag);
            }
        }
    }

    /// 下一次补员看到的国库：税额按控制者计入，再扣除维护，允许余额为负。
    /// 本月恢复的人力可以当月补进部队。超过上限的储备不再增长。
    fn manpower_before_reinforcement(&self, tag: &str) -> u64 {
        let summary = self.country_manpower(tag).expect("core_text");
        summary.available + summary.monthly_recovery
    }

    fn reinforcement_plan(
        &self,
        tag: &str,
        on: Option<GameDate>,
        available: impl FnOnce() -> (Money, u64),
    ) -> CountryReinforcement {
        let targets: Vec<_> = self
            .military
            .armies
            .values()
            .filter(|army| army.country == tag && army.battle_id().is_none() && !army.retreating)
            .collect();
        let supply = on.map(|on| self.reinforcement_supply_load(&targets, on));
        propose_then_resolve(
            &targets,
            16,
            BatchSize::Ordinary,
            |army| army.regiments.len(),
            |army| {
                let province = on.map_or(army.province, |on| province_at(army, on));
                let overload = supply
                    .as_ref()
                    .and_then(|loads| loads.get(&province).copied());
                self.reinforcement_demand(tag, army, province, overload)
            },
            |demands| {
                let (treasury, manpower) = if demands.iter().any(|army| !army.regiments.is_empty())
                {
                    available()
                } else {
                    (Money::ZERO, 0)
                };
                self.resolve_reinforcement(treasury, manpower, demands)
            },
        )
    }

    fn reinforcement_demand(
        &self,
        tag: &str,
        army: &Army,
        province: u32,
        overload: Option<(u32, u32)>,
    ) -> ArmyDemand {
        let rate = self.monthly_reinforcement_men(tag, self.reinforcement_location(province, tag));
        let mut has_live_regiment = false;
        let mut all_live_full = true;
        let mut regiments = Vec::new();
        for (index, regiment) in army.regiments.iter().enumerate() {
            let loss = overload.map_or(0, |(total, limit)| {
                regiment_loss(regiment.strength, total, limit)
            });
            let strength = regiment.strength.saturating_sub(loss);
            if strength == 0 {
                continue;
            }
            has_live_regiment = true;
            if strength < REGIMENT_STRENGTH {
                all_live_full = false;
                let wanted = u64::from(REGIMENT_STRENGTH - strength).min(rate);
                if wanted > 0 {
                    regiments.push(RegimentDemand {
                        index,
                        kind: regiment.kind,
                        wanted,
                    });
                }
            }
        }
        ArmyDemand {
            id: army.id(),
            full: has_live_regiment && all_live_full,
            regiments,
        }
    }

    // 军队按编号、团按表内顺序竞争同一国库和人力；每次分配会改变后续可用额度。
    fn resolve_reinforcement(
        &self,
        mut treasury: Money,
        mut manpower: u64,
        demands: Vec<ArmyDemand>,
    ) -> CountryReinforcement {
        let mut grants = Vec::new();
        let mut armies = BTreeMap::new();
        let mut total_men = 0_u64;
        let mut total_cost = Money::ZERO;
        let mut blocked: Option<ReinforcementBlock> = None;
        for army in demands {
            let mut report = ArmyReinforcement {
                men: 0,
                cost: Money::ZERO,
                full: army.full,
                short_manpower: false,
                short_treasury: false,
            };
            for RegimentDemand {
                index,
                kind,
                wanted,
            } in army.regiments
            {
                let cost_of = |men| self.military_rules.reinforcement_cost(kind, men);
                if let Some(reason) = blocked {
                    match reason {
                        ReinforcementBlock::Treasury => report.short_treasury = true,
                        ReinforcementBlock::Manpower => report.short_manpower = true,
                    }
                    if manpower < wanted {
                        report.short_manpower = true;
                    }
                    if affordable_men(cost_of, wanted, treasury) < wanted {
                        report.short_treasury = true;
                    }
                    continue;
                }
                let by_manpower = wanted.min(manpower);
                if by_manpower == 0 {
                    blocked = Some(ReinforcementBlock::Manpower);
                    report.short_manpower = true;
                    if affordable_men(cost_of, wanted, treasury) < wanted {
                        report.short_treasury = true;
                    }
                    continue;
                }
                let affordable = affordable_men(cost_of, by_manpower, treasury);
                if affordable == 0 {
                    blocked = Some(ReinforcementBlock::Treasury);
                    report.short_treasury = true;
                    if by_manpower < wanted {
                        report.short_manpower = true;
                    }
                    continue;
                }
                let cost = cost_of(affordable);
                treasury -= cost;
                manpower -= affordable;
                total_men += affordable;
                total_cost += cost;
                report.men += affordable;
                report.cost += cost;
                grants.push((
                    army.id,
                    index,
                    u32::try_from(affordable).expect("core_text"),
                ));
                if affordable < by_manpower {
                    report.short_treasury = true;
                }
                if by_manpower < wanted {
                    report.short_manpower = true;
                }
            }
            armies.insert(army.id, report);
        }
        CountryReinforcement {
            men: total_men,
            cost: total_cost,
            grants,
            armies,
        }
    }

    /// 补员人数按维护滑条和地点缩放，再向下取整。
    fn monthly_reinforcement_men(&self, tag: &str, location: Money) -> u64 {
        let maintenance = Money::new(
            i64::from(self.countries[tag].finances.army_maintenance_permille()),
            3,
        );
        let amount = Money::from(REGIMENT_STRENGTH)
            * self.military_rules.monthly_reinforce
            * location
            * maintenance;
        let whole = amount.floor();
        if whole <= Money::ZERO {
            return 0;
        }
        u64::try_from(whole).unwrap_or(u64::MAX)
    }

    /// 本国且控制为 100%，无主陆地为 10%，外国或被占领为 50%。
    fn reinforcement_location(&self, province_id: u32, country: &str) -> Money {
        let province = self.province(province_id).expect("core_text");
        if province.owner.as_deref() == Some(country)
            && province.controller.as_deref() == Some(country)
        {
            Money::ONE
        } else if province.owner.is_none() {
            Money::new(1, 1)
        } else {
            Money::new(5, 1)
        }
    }
}

#[derive(Clone, Copy)]
enum ReinforcementBlock {
    Manpower,
    Treasury,
}

fn affordable_men(cost_of: impl Fn(u64) -> Money, men: u64, treasury: Money) -> u64 {
    if men == 0 || treasury < Money::ZERO {
        return 0;
    }
    let mut low = 0_u64;
    let mut high = men;
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if cost_of(mid) <= treasury {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, time::Duration};

    use crate::{
        Army, ArmyMovement, CombatRules, Country, Development, GameDate, ManpowerRules,
        MilitaryRules, Money, MovementLeg, Province, ProvinceKind, REGIMENT_STRENGTH, Regiment,
        SavedGame, Simulation, UnitKind, World,
    };

    fn rules() -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 30,
            cavalry_days: 30,
            infantry_speed: Money::ONE,
            cavalry_speed: Money::ONE,
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::ONE,
            recruitment_full_refund_progress: Money::new(1, 1),
            land_maintenance_factor: Money::new(25, 2),
            monthly_reinforce: Money::new(1, 1),
            extra_land_reinforce_cost: Money::from(2),
            supply_base: 100,
            base_land_forcelimit: Money::from(10),
            development_land_forcelimit: Money::ZERO,
            land_forcelimit_extra_cost_factor: Money::from(2),
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 0,
                per_development: 1_000,
                recovery_months: 120,
                minimum_monthly: 100,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        }
    }

    fn land(owner: Option<&str>, controller: Option<&str>, manpower: u32) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = owner.map(str::to_owned);
        province.controller = controller.map(str::to_owned);
        province.cores.extend(province.owner.clone());
        province.development = Development {
            tax: Some(0),
            production: Some(0),
            manpower: Some(manpower),
        };
        province
    }

    fn world() -> World {
        World::new(
            [Country::new("AAA"), Country::new("BBB")],
            BTreeMap::from([
                (1, land(Some("AAA"), Some("AAA"), 10)),
                (2, land(Some("BBB"), Some("BBB"), 1)),
                (3, land(None, None, 0)),
                (4, land(Some("AAA"), Some("BBB"), 0)),
            ]),
            [1, 2, 3, 4],
            [],
            rules(),
            [],
        )
        .unwrap()
    }

    fn fund(world: &mut World, tag: &str, gold: Money) {
        world.countries.get_mut(tag).unwrap().finances.refund(gold);
    }

    fn set_manpower(world: &mut World, tag: &str, available: u64) {
        world
            .countries
            .get_mut(tag)
            .unwrap()
            .manpower
            .as_mut()
            .unwrap()
            .available = available;
    }

    fn add_army(world: &mut World, country: &str, province: u32, regiments: Vec<Regiment>) -> u32 {
        let id = world.military.next_army_id;
        world.military.next_army_id += 1;
        world.military.armies.insert(
            id,
            Army {
                id,
                country: country.to_owned(),
                province,
                regiments,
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
        id
    }

    fn regiment(kind: UnitKind, strength: u32) -> Regiment {
        Regiment::fresh(kind, strength)
    }

    fn strength(world: &World, army: u32, index: usize) -> u32 {
        world.armies().get(&army).unwrap().regiments[index].strength
    }

    fn reinforcement_text(world: &World, army: u32) -> String {
        world
            .army_reinforcement_text(army, GameDate::new(1444, 11, 30).unwrap())
            .unwrap()
    }

    #[test]
    fn owned_infantry_reinforces_one_hundred_without_changing_maintenance() {
        let mut world = world();
        fund(&mut world, "AAA", Money::from(10));
        set_manpower(&mut world, "AAA", 10_050);
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 500)],
        );
        let budget = world.country_monthly_budget("AAA").unwrap();
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+100 core_text，0.500 core_text"
        );

        world.reinforce_armies();

        assert_eq!(strength(&world, army, 0), 600);
        assert_eq!(world.country_manpower("AAA").unwrap().available, 9_950);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(10) - Money::new(5, 1)
        );
        assert_eq!(world.country_monthly_budget("AAA").unwrap(), budget);
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+100 core_text，0.500 core_text"
        );
    }

    #[test]
    fn location_sets_the_monthly_cap() {
        let mut world = world();
        fund(&mut world, "AAA", Money::from(10));
        let owned = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 800)],
        );
        let foreign = add_army(
            &mut world,
            "AAA",
            2,
            vec![regiment(UnitKind::Infantry, 800)],
        );
        let unowned = add_army(
            &mut world,
            "AAA",
            3,
            vec![regiment(UnitKind::Infantry, 800)],
        );
        let occupied = add_army(
            &mut world,
            "AAA",
            4,
            vec![regiment(UnitKind::Infantry, 800)],
        );

        world.reinforce_armies();

        assert_eq!(strength(&world, owned, 0), 900);
        assert_eq!(strength(&world, foreign, 0), 850);
        assert_eq!(strength(&world, unowned, 0), 810);
        assert_eq!(strength(&world, occupied, 0), 850);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(10) - Money::new(105, 2)
        );
    }

    #[test]
    fn gap_cavalry_and_full_regiments_follow_the_cost_rule() {
        let mut world = world();
        fund(&mut world, "AAA", Money::from(10));
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![
                regiment(UnitKind::Infantry, 980),
                regiment(UnitKind::Cavalry, 999),
                regiment(UnitKind::Infantry, REGIMENT_STRENGTH),
            ],
        );

        world.reinforce_armies();

        assert_eq!(strength(&world, army, 0), 1_000);
        assert_eq!(strength(&world, army, 1), 1_000);
        assert_eq!(strength(&world, army, 2), 1_000);
        // 步兵 20 人 0.100，骑兵 1 人 0.012，满编团不扣费。
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(10) - Money::new(112, 3)
        );
        assert_eq!(
            world.country_manpower("AAA").unwrap().available,
            10_000 - 21
        );
        assert_eq!(reinforcement_text(&world, army), "core_text：core_text");
    }

    #[test]
    fn scarce_manpower_follows_army_and_regiment_order_including_surplus() {
        let mut world = world();
        fund(&mut world, "AAA", Money::from(10));
        fund(&mut world, "BBB", Money::from(10));
        // 恢复量压到 0，预览和立即补员使用同一份人力。
        world.military_rules.manpower.minimum_monthly = 0;
        world.military_rules.manpower.recovery_months = u32::MAX;
        set_manpower(&mut world, "AAA", 150);
        let first = add_army(
            &mut world,
            "AAA",
            1,
            vec![
                regiment(UnitKind::Infantry, 900),
                regiment(UnitKind::Infantry, 900),
            ],
        );
        let second = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 900)],
        );
        let other = add_army(
            &mut world,
            "BBB",
            2,
            vec![regiment(UnitKind::Infantry, 900)],
        );

        assert_eq!(
            reinforcement_text(&world, first),
            "core_text：+150 core_text，0.750 core_text（core_text）"
        );
        assert_eq!(
            reinforcement_text(&world, second),
            "core_text：+0 core_text，0.000 core_text（core_text）"
        );

        world.reinforce_armies();

        assert_eq!(strength(&world, first, 0), 1_000);
        assert_eq!(strength(&world, first, 1), 950);
        assert_eq!(strength(&world, second, 0), 900);
        assert_eq!(strength(&world, other, 0), 1_000);
        assert_eq!(world.country_manpower("AAA").unwrap().available, 0);
        assert_eq!(world.country_manpower("BBB").unwrap().available, 900);
    }

    #[test]
    fn reversed_army_demands_award_shared_resources_in_army_order() {
        use crate::compute::testing::{Mode, with_plan};

        let mut world = world();
        fund(&mut world, "AAA", Money::new(75, 2));
        set_manpower(&mut world, "AAA", 150);
        let armies: Vec<_> = (0..16)
            .map(|_| {
                add_army(
                    &mut world,
                    "AAA",
                    1,
                    vec![regiment(UnitKind::Infantry, 900)],
                )
            })
            .collect();
        for (workers, mode) in [(1, Mode::Serial), (4, Mode::Reversed)] {
            let mut actual = world.clone();
            with_plan(workers, mode, || actual.reinforce_armies());
            assert_eq!(strength(&actual, armies[0], 0), 1_000);
            assert_eq!(strength(&actual, armies[1], 0), 950);
            assert!(
                armies[2..]
                    .iter()
                    .all(|&id| strength(&actual, id, 0) == 900)
            );
            assert_eq!(actual.country_manpower("AAA").unwrap().available, 0);
            assert_eq!(
                actual.country("AAA").unwrap().finances.treasury(),
                Money::ZERO
            );
        }
    }

    #[test]
    fn unaffordable_regiment_blocks_later_cheaper_regiments() {
        let mut world = world();
        fund(&mut world, "AAA", Money::new(1, 2));
        let blocked = add_army(
            &mut world,
            "AAA",
            1,
            vec![
                regiment(UnitKind::Cavalry, 900),
                regiment(UnitKind::Infantry, 900),
            ],
        );
        world.reinforce_armies();
        assert_eq!(strength(&world, blocked, 0), 900);
        assert_eq!(strength(&world, blocked, 1), 900);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::new(1, 2)
        );
    }

    #[test]
    fn partial_payment_continues_with_a_later_cheaper_regiment() {
        let mut world = world();
        fund(&mut world, "AAA", Money::new(2, 2));
        let partial = add_army(
            &mut world,
            "AAA",
            1,
            vec![
                regiment(UnitKind::Cavalry, 900),
                regiment(UnitKind::Infantry, 900),
            ],
        );
        // 国库 0.020：骑兵 1 人花费 0.012，剩余还能补 1 名步兵。
        world.reinforce_armies();
        assert_eq!(strength(&world, partial, 0), 901);
        assert_eq!(strength(&world, partial, 1), 901);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::new(3, 3)
        );

        world
            .countries
            .get_mut("AAA")
            .unwrap()
            .finances
            .spend(Money::from(1));
        world.reinforce_armies();
        assert_eq!(strength(&world, partial, 0), 901);
        assert!(world.country("AAA").unwrap().finances.treasury() < Money::ZERO);
    }

    #[test]
    fn month_tick_settles_and_recovers_before_reinforcing_once() {
        let mut world = world();
        fund(&mut world, "AAA", Money::new(6, 1));
        set_manpower(&mut world, "AAA", 50);
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 900)],
        );
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+78 core_text，0.390 core_text（core_text）"
        );

        let start = GameDate::new(1444, 11, 30).unwrap();
        let mut simulation = Simulation::new(start);
        simulation.set_paused(false);
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(1)), 1);

        assert_eq!(strength(&world, army, 0), 978);
        assert_eq!(world.country_manpower("AAA").unwrap().available, 72);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::new(2, 3)
        );
        let maintenance = world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(maintenance.army_maintenance, Money::new(208, 3));
        assert_eq!(maintenance.excess_maintenance, Money::ZERO);

        let saved = SavedGame::capture(&world, &simulation, "AAA");
        let restored = saved.restore(&world).unwrap();
        assert_eq!(strength(&restored.world, army, 0), 978);
        assert_eq!(
            restored.world.country("AAA").unwrap().finances.treasury(),
            Money::new(2, 3)
        );
        assert!(restored.simulation.clock().is_paused());
    }

    #[test]
    fn reinforcement_on_arrival_day_uses_the_destination_province() {
        let mut world = world();
        fund(&mut world, "AAA", Money::from(10));
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 900)],
        );
        let depart = GameDate::new(1444, 11, 30).unwrap();
        world.military.armies.get_mut(&army).unwrap().movement = Some(ArmyMovement {
            legs: vec![MovementLeg {
                from: 1,
                to: 2,
                started_on: depart,
                arrives_on: GameDate::new(1444, 12, 1).unwrap(),
            }],
            leg_index: 0,
        });
        // 补给和补员都在抵达之后，外国省份每月最多 50 人。
        // 行军推进会拒绝进入非交战领土，因此这场抵达发生在宣战之后。
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+50 core_text，0.250 core_text"
        );
        world.declare_war("AAA", "BBB", depart).unwrap();
        let mut simulation = Simulation::new(depart);
        simulation.set_paused(false);
        simulation.advance(&mut world, Duration::from_secs(1));

        let arrived = world.armies().get(&army).unwrap();
        assert_eq!(arrived.province, 2);
        assert!(arrived.movement.is_none());
        assert_eq!(arrived.regiments[0].strength, 950);
    }

    #[test]
    fn attrition_losses_are_refilled_in_the_same_tick() {
        let mut world = world();
        world.military_rules.supply_base = 1;
        fund(&mut world, "AAA", Money::from(10));
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 1_000)],
        );
        let start = GameDate::new(1444, 11, 30).unwrap();
        add_army(
            &mut world,
            "BBB",
            2,
            vec![regiment(UnitKind::Infantry, 1_000); 5],
        );
        let next = start.add_days(1);
        let peaceful = world.reinforcement_plan("AAA", Some(next), || {
            panic!("a full army within its supply limit should not query manpower or treasury")
        });
        assert!(peaceful.armies[&army].full);
        assert_eq!(
            world
                .forecast_country_monthly_budget("AAA", start)
                .unwrap()
                .army_reinforcement,
            Money::ZERO
        );
        world.diplomacy.grant_military_access("BBB", "AAA");
        add_army(
            &mut world,
            "BBB",
            1,
            vec![regiment(UnitKind::Infantry, 1_000)],
        );
        assert_eq!(
            world
                .forecast_country_monthly_budget("AAA", start)
                .unwrap()
                .army_reinforcement,
            Money::new(25, 2)
        );
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+50 core_text，0.250 core_text"
        );

        let mut simulation = Simulation::new(start);
        simulation.set_paused(false);
        simulation.advance(&mut world, Duration::from_secs(1));

        assert_eq!(strength(&world, army, 0), 1_000);
        assert_eq!(world.country_manpower("AAA").unwrap().available, 9_950);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(10) - Money::new(208, 3) - Money::new(25, 2)
        );
    }

    #[test]
    fn over_force_limit_does_not_change_reinforcement_cost_or_maintenance() {
        let mut world = world();
        world.military_rules.base_land_forcelimit = Money::ONE;
        fund(&mut world, "AAA", Money::from(10));
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![
                regiment(UnitKind::Infantry, 1_000),
                regiment(UnitKind::Infantry, 900),
            ],
        );
        let budget = world.country_monthly_budget("AAA").unwrap();
        assert!(budget.excess_army_maintenance > Money::ZERO);

        world.reinforce_armies();

        assert_eq!(strength(&world, army, 1), 1_000);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(10) - Money::new(5, 1)
        );
        assert_eq!(world.country_monthly_budget("AAA").unwrap(), budget);
    }

    #[test]
    fn reinforcement_preview_accounts_for_occupation_and_automatic_loans() {
        let mut world = world();
        let province = world.provinces.get_mut(&4).unwrap();
        province.development.tax = Some(12);
        province.controller = Some("AAA".to_owned());
        // 军队留在本国控制的省份，每月补员上限不变，只有税额归属变化。
        let army = add_army(
            &mut world,
            "AAA",
            1,
            vec![regiment(UnitKind::Infantry, 500)],
        );
        let taxed = world.country_monthly_budget("AAA").unwrap().tax;
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+100 core_text，0.500 core_text"
        );

        world.provinces.get_mut(&4).unwrap().controller = Some("BBB".to_owned());
        assert!(world.country_monthly_budget("AAA").unwrap().tax < taxed);
        assert_eq!(
            reinforcement_text(&world, army),
            "core_text：+100 core_text，0.500 core_text"
        );
    }
}
