// SPDX-License-Identifier: GPL-3.0-only
//! 招募时预留军队编号。合同随军队进入运输、战斗和撤退，储备则跟随雇主实例和模板。
//! 同名模板允许不同国家同时雇用。再次雇用沿用余额，重新生成外籍团将领。
mod ai;
mod catalog;
mod contract;
mod quote;
mod settle;
pub use catalog::*;
pub use contract::*;
pub use quote::*;
#[cfg(test)]
#[path = "../../../tests/unit/world/mercenaries.rs"]
mod tests;
