// SPDX-License-Identifier: GPL-3.0-only

mod border;
mod button;
mod hlsl_lower;
mod map_ink;
mod model;
mod post_effect;
mod progress;
mod river;
mod terrain;
mod text;
mod war_fog;
mod water;

use augustus_eu4::interface::fx::FxSource;

pub(crate) use button::translate_expression;
pub(crate) use map_ink::{MapArrow, map_arrows};
pub(crate) use model::ModelEffect;
pub(crate) use war_fog::war_fog_source;

pub(crate) struct Programs<'a>(pub &'a FxSource);

impl std::ops::Deref for Programs<'_> {
    type Target = FxSource;

    fn deref(&self) -> &FxSource {
        self.0
    }
}
