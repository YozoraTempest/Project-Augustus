// SPDX-License-Identifier: GPL-3.0-only

// 追加到统一登记表末尾，沿用相同的链接、单位检查和变更域。
macro_rules! with_military_consumers {
    ($($base:tt)*) => {
        policy_consumers! {
            $($base)*
            FireDamageReceived => FireDamageReceived, Permille, "world.fire_damage_received", D::MILITARY;
            ShockDamageReceived => ShockDamageReceived, Permille, "world.shock_damage_received", D::MILITARY;
        }
    };
}
