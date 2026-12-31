// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::{content::ContentStack, world::OpeningWorld};

mod celestial;
mod delta_extensions;
mod leader_sync;
mod opening_rivals;

// 仅共享指定日期、无覆盖层的原始开局。各席位使用自己的世界和连接。
fn opening() -> &'static OpeningWorld {
    static GAME: std::sync::LazyLock<OpeningWorld> = std::sync::LazyLock::new(|| {
        let stack = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
            .unwrap()
            .0
    });
    &GAME
}
