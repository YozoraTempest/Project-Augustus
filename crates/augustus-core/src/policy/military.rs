// SPDX-License-Identifier: GPL-3.0-only

// 追加到统一登记表末尾，沿用相同的链接、单位检查和变更域。
macro_rules! with_military_consumers {
    ($($base:tt)*) => {
        economy::with_economic_consumers! { policy_consumers {
            $($base)*
            FireDamageReceived => FireDamageReceived, Permille, "world.fire_damage_received", D::MILITARY;
            ShockDamageReceived => ShockDamageReceived, Permille, "world.shock_damage_received", D::MILITARY;
            LandMaintenanceModifier => LandMaintenanceModifier, Permille, "world.land_maintenance_modifier", D::MILITARY | D::TREASURY;
            FortMaintenanceModifier => FortMaintenanceModifier, Permille, "world.fort_maintenance_modifier", D::MILITARY | D::TREASURY;
            LandForcelimitModifier => LandForcelimitModifier, Permille, "world.land_forcelimit_modifier", D::MILITARY | D::TREASURY;
            NavalForcelimitModifier => NavalForcelimitModifier, Permille, "world.naval_forcelimit_modifier", D::MILITARY | D::TREASURY;
            ArmyTradition => ArmyTradition, Flat, "world.army_tradition", D::MILITARY;
            NavyTradition => NavyTradition, Flat, "world.navy_tradition", D::MILITARY;
            ArmyTraditionDecay => ArmyTraditionDecay, Permille, "world.army_tradition_decay", D::MILITARY;
            NavyTraditionDecay => NavyTraditionDecay, Permille, "world.navy_tradition_decay", D::MILITARY;
            CavalryPower => CavalryPower, Permille, "world.cavalry_power", D::MILITARY;
            MoraleDamage => MoraleDamage, Permille, "world.morale_damage", D::MILITARY;
            LandMoraleModifier => LandMoraleModifier, Permille, "world.land_morale_modifier", D::MILITARY;
            NavalMoraleModifier => NavalMoraleModifier, Permille, "world.naval_morale_modifier", D::MILITARY;
            RecoverArmyMoraleSpeed => RecoverArmyMoraleSpeed, Permille, "world.recover_army_morale_speed", D::MILITARY;
            SiegeAbility => SiegeAbility, Permille, "world.siege_ability", D::MILITARY;
            Defensiveness => Defensiveness, Permille, "world.defensiveness", D::MILITARY;
            GarrisonSizeModifier => GarrisonSizeModifier, Permille, "world.garrison_size_modifier", D::MILITARY;
            GlobalManpowerModifier => GlobalManpowerModifier, Permille, "world.global_manpower_modifier", D::MILITARY | D::MANPOWER;
            ManpowerRecoverySpeed => ManpowerRecoverySpeed, Permille, "world.manpower_recovery_speed", D::MILITARY | D::MANPOWER;
            GlobalSailorsModifier => GlobalSailorsModifier, Permille, "world.global_sailors_modifier", D::MILITARY | D::MANPOWER | D::BLOCKADES;
            LeaderLandFire => LeaderLandFire, Flat, "world.leader_land_fire", D::MILITARY;
            LeaderLandShock => LeaderLandShock, Flat, "world.leader_land_shock", D::MILITARY;
            LeaderLandManeuver => LeaderLandManeuver, Flat, "world.leader_land_maneuver", D::MILITARY;
            LeaderSiege => LeaderSiege, Flat, "world.leader_siege", D::MILITARY;
            LeaderNavalFire => LeaderNavalFire, Flat, "world.leader_naval_fire", D::MILITARY;
            LeaderNavalShock => LeaderNavalShock, Flat, "world.leader_naval_shock", D::MILITARY;
            LeaderNavalManeuver => LeaderNavalManeuver, Flat, "world.leader_naval_maneuver", D::MILITARY;
            HeavyShipPower => HeavyShipPower, Permille, "world.heavy_ship_power", D::MILITARY;
            GalleyPower => GalleyPower, Permille, "world.galley_power", D::MILITARY;
            MoraleDamageReceived => MoraleDamageReceived, Permille, "world.morale_damage_received", D::MILITARY;
            MercenaryCost => MercenaryCost, Permille, "world.mercenary_cost", D::MILITARY | D::MERCENARIES | D::TREASURY;
            MercMaintenanceModifier => MercMaintenanceModifier, Permille, "world.merc_maintenance_modifier", D::MILITARY | D::MERCENARIES | D::TREASURY;
            MercenaryManpower => MercenaryManpower, Permille, "world.mercenary_manpower", D::MILITARY | D::MERCENARIES | D::TREASURY;
            ArtilleryLevelsAvailableVsFort => ArtilleryLevelsAvailableVsFort, Flat, "world.artillery_levels_available_vs_fort", D::MILITARY;
            BlockadeEfficiency => BlockadeEfficiency, Permille, "world.blockade_efficiency", D::MILITARY | D::BLOCKADES | D::TRADE | D::TREASURY | D::PROVINCE_ECO;
            AllowedMarineFraction => AllowedMarineFraction, Flat, "world.allowed_marine_fraction", D::MILITARY | D::MANPOWER;
            ManpowerInTrueFaithProvinces => ManpowerInTrueFaithProvinces, Permille, "world.manpower_in_true_faith_provinces", D::MILITARY | D::MANPOWER | D::PROVINCE_ECO;
        }}
    };
}
