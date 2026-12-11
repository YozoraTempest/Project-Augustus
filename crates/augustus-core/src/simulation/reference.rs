// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// 阶段计划接入前的日结顺序；保留为迁移对照。
pub(super) fn run_day_reference(
    world: &mut World,
    date: GameDate,
    ai: AiControl<'_>,
    opening_date: GameDate,
    mut sink: Option<&mut EventSink>,
) -> (Vec<WarAiDecision>, Vec<PeaceAiDecision>) {
    world.change_log.mark(crate::DirtyDomains::CLOCK);
    world.change_log.month_ticked |= date.day() == 1;
    let mut peace = match ai {
        AiControl::Disabled => Vec::new(),
        AiControl::Enabled(humans) => world.mobilize_war_economies(humans, date),
    };
    world.expire_bankruptcies(date);
    world.settle_diplomat_tasks(date, sink.as_deref_mut());
    if date.day() == 1 {
        world.settle_monthly_diplomacy(date, sink.as_deref_mut());
        let budgets = world.settle_monthly_finances(date);
        world.recover_monthly_manpower();
        world.recover_sailors();
        world.settle_monthly_politics();
        for (tag, budget) in budgets {
            world.settle_country_debt(
                &tag,
                budget.tax + budget.production,
                date,
                sink.as_deref_mut(),
            );
        }
    }
    // 月初先结算上月收支，再完成当天建设，避免新项目影响上月账目。
    world.complete_constructions(date, sink.as_deref_mut());
    world.advance_navy(date);
    // 先抵达再结算补给，当天完成的招募不计入这次损耗。
    world.complete_movements(date, sink.as_deref_mut());
    if date.day() == 1 {
        // 损耗先按抵达后的省份扣减兵力，再用本月恢复的人力补员。
        world.settle_attrition(date);
        // 交战中的军队不恢复。当天才会接战的军队先恢复再开战。
        world.recover_monthly_morale();
        world.reinforce_armies();
        world.reinforce_garrisons();
    }
    world.complete_recruitments(date, sink.as_deref_mut());
    // 行军、损耗和招募落地后，同一日期只结算一次。
    world.resolve_battles(date, sink.as_deref_mut());
    // 交战结算之后才推进占领：撤退离开的军队不再计进度，当天仍在进行的战斗也不会完成占领。
    world.tick_occupations(date);
    world.tick_sieges(date, sink.as_deref_mut());
    world.complete_corings(date, sink.as_deref_mut());
    world.advance_conversions(date);
    world.advance_culture_conversions(date);
    if date.day() == 1
        && let AiControl::Enabled(humans) = ai
    {
        peace.extend(world.direct_peace_ai(humans, date, opening_date, sink.as_deref_mut()));
        peace.extend(world.mobilize_war_economies(humans, date));
    }
    let war = match ai {
        AiControl::Disabled => Vec::new(),
        AiControl::Enabled(humans) => world.direct_war_ai_observed(humans, date, sink),
    };
    if let AiControl::Enabled(humans) = ai {
        world.direct_naval_ai(humans, date);
    }
    world.refresh_player_visibility();
    (war, peace)
}
