// SPDX-License-Identifier: GPL-3.0-only

//! 特殊订单跨队列、身份和实付记录保存。仅在保存和恢复时按稳定编号连接这些记录。
//! 这是存档内部一致性检查，不能检测所有关联字段被一起改写或删除。

use super::{RegimentClass, SpecialShip, World};
use crate::{GameDate, Money, ShipOrder, UnitKind, UnitPips};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum SpecialBinding {
    FlagshipOrder {
        port: u32,
        order: ShipOrder,
    },
    Flagship {
        id: u32,
        origin: String,
        owner: String,
        model: String,
        fleet: Option<u32>,
    },
    Assault {
        province: u32,
        country: String,
        state: crate::Assault,
    },
    Landing {
        fleet: u32,
        army: u32,
        country: String,
        origin: u32,
        landing: crate::Landing,
    },
    Recruitment {
        id: u32,
        class: RegimentClass,
        province: u32,
        site_order: u64,
        country: String,
        kind: UnitKind,
        unit: (String, Option<UnitPips>),
        started_on: GameDate,
        completes_on: GameDate,
        paid_cost: Money,
        paid_manpower: u64,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::military::paid_sailors"
        )]
        paid_sailors: Option<u32>,
    },
    Construction {
        port: u32,
        order: ShipOrder,
        class: SpecialShip,
        paid_cost: Money,
        paid_sailors: u32,
    },
    Regiment {
        army: u32,
        slot: usize,
        class: RegimentClass,
        country: String,
        kind: UnitKind,
        unit: String,
    },
    Ship {
        id: u32,
        class: SpecialShip,
        fleet: u32,
        country: String,
        model: String,
    },
    PendingLoss {
        id: u32,
        class: SpecialShip,
        sea: u32,
        owner: String,
        model: String,
    },
}

impl SpecialBinding {
    fn key(&self) -> (u8, u32, usize) {
        match self {
            Self::FlagshipOrder { order, .. } => (7, order.id, 0),
            Self::Flagship { id, .. } => (8, *id, 0),
            Self::Assault { province, .. } => (6, *province, 0),
            Self::Landing { army, .. } => (5, *army, 0),
            Self::Recruitment { id, .. } => (0, *id, 0),
            Self::Construction { order, .. } => (1, order.id, 0),
            Self::Regiment { army, slot, .. } => (2, *army, *slot),
            Self::Ship { id, .. } => (3, *id, 0),
            Self::PendingLoss { id, .. } => (4, *id, 0),
        }
    }
}

impl World {
    pub(crate) fn special_bindings(&self) -> Vec<SpecialBinding> {
        let mut rows = Vec::new();
        for (&province, queue) in self.recruitments() {
            for q in queue.iter().filter(|q| q.class.is_special_construction()) {
                rows.push(SpecialBinding::Recruitment {
                    id: q.id(),
                    class: q.class,
                    province,
                    site_order: q.site_order,
                    country: q.country.clone(),
                    kind: q.kind,
                    unit: q.unit.clone().expect("recruitment with locked unit"),
                    started_on: q.started_on,
                    completes_on: q.completes_on,
                    paid_cost: q.paid_cost,
                    paid_manpower: q.paid_manpower,
                    paid_sailors: q.paid_sailors,
                });
            }
        }
        for army in self.all_armies() {
            for (slot, r) in army.regiments.iter().enumerate() {
                if r.class.is_special_construction() {
                    rows.push(SpecialBinding::Regiment {
                        army: army.id(),
                        slot,
                        class: r.class,
                        country: army.country.clone(),
                        kind: r.kind,
                        unit: r.unit.clone(),
                    });
                }
            }
        }
        for &province in &self.active_provinces {
            if let Some(s) = self.province_siege(province)
                && let Some(state) = &s.assault
            {
                rows.push(SpecialBinding::Assault {
                    province,
                    country: s.besieger.clone(),
                    state: state.clone(),
                });
            }
        }
        for (&fleet, cargo) in &self.naval.cargo {
            for (&army, a) in cargo {
                if let Some(landing) = a.landing {
                    rows.push(SpecialBinding::Landing {
                        fleet,
                        army,
                        country: a.country.clone(),
                        origin: self.naval.fleets[&fleet].province,
                        landing,
                    });
                }
            }
        }
        for (&port, queue) in &self.naval.orders {
            for order in queue.iter().filter(|q| q.flagship_payment.is_some()) {
                rows.push(SpecialBinding::FlagshipOrder {
                    port,
                    order: order.clone(),
                });
            }
        }
        for (&fleet, group) in &self.naval.fleets {
            for (&id, origin) in &group.flagships {
                rows.push(SpecialBinding::Flagship {
                    id,
                    origin: origin.clone(),
                    owner: group.country.clone(),
                    model: group.ships[&id].clone(),
                    fleet: Some(fleet),
                });
            }
        }
        for (&id, loss) in &self.naval.pending_ship_losses {
            if let Some(origin) = &loss.flagship {
                rows.push(SpecialBinding::Flagship {
                    id,
                    origin: origin.clone(),
                    owner: loss.owner.clone(),
                    model: loss.model.clone(),
                    fleet: None,
                });
            }
        }
        let classes = &self.naval.special_ships;
        if !classes.is_empty() {
            for (&port, queue) in &self.naval.orders {
                for q in queue {
                    if let Some(&class) = classes.get(&q.id) {
                        let (paid_cost, paid_sailors) = self.naval.ship_payments[&q.id];
                        rows.push(SpecialBinding::Construction {
                            port,
                            order: q.clone(),
                            class,
                            paid_cost,
                            paid_sailors,
                        });
                    }
                }
            }
            for (&fleet, group) in &self.naval.fleets {
                for (&id, model) in &group.ships {
                    if let Some(&class) = classes.get(&id) {
                        rows.push(SpecialBinding::Ship {
                            id,
                            class,
                            fleet,
                            country: group.country.clone(),
                            model: model.clone(),
                        });
                    }
                }
            }
            for (&id, loss) in &self.naval.pending_ship_losses {
                if let Some(&class) = classes.get(&id) {
                    rows.push(SpecialBinding::PendingLoss {
                        id,
                        class,
                        sea: loss.sea,
                        owner: loss.owner.clone(),
                        model: loss.model.clone(),
                    });
                }
            }
        }
        rows.sort_unstable_by_key(SpecialBinding::key);
        rows
    }
}
