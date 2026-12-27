// SPDX-License-Identifier: GPL-3.0-only

//! Restricted script interpreter. The content adapter normalizes wrappers to their
//! bodies, constants to Always, and numeric comparisons to explicit operators.
//! Control flow and effect amounts are independent of the source language.
//! GUI scopes use the selected target as ROOT and the acting country as FROM.

pub mod ast;
mod cache;
pub(crate) use cache::IndexedMissions;
mod diplomatic_actions;
pub use diplomatic_actions::{
    DiplomaticActionAlert, DiplomaticActionScript, DiplomaticAiEntry, DiplomaticCondition,
    DiplomaticConditionFailure, DiplomaticScore, DiplomaticScoreArithmetic, DiplomaticScoreOp,
    DiplomaticScoreValue, ScriptedDiplomaticAction,
};
pub mod eval;
pub mod exec;
pub use exec::hooks::{HookAction, OnAction};
mod index;
pub(crate) use index::ScriptIndex;
mod peace_treaties;
pub use peace_treaties::{ScriptedPeaceTreaty, ScriptedWarscoreCost};
pub mod state;
pub use ast::*;
pub use eval::*;
pub use exec::MAX_EFFECT_STEPS;
pub use state::*;
