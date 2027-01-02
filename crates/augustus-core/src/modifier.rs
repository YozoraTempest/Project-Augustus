// SPDX-License-Identifier: GPL-3.0-only

use crate::Money;
use augustus_engine::modifier;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierKey {
    ImperialAuthority,
    ImperialAuthorityValue,
    PapalInfluence,
    CuriaPowersCost,
    CuriaTreasuryContribution,
    GlobalHereticMissionaryStrength,
    ImproveRelationModifier,
    GlobalTaxIncome,
    GlobalManpower,
    Diplomats,
    InflationReduction,
    LocalDevelopmentCost,
    LocalBuildCost,
    GlobalInstitutionSpread,
    LocalInstitutionSpread,
    EmbracementCost,
    FreeLeaderPool,
    Merchants,
    CultureConversionCost,
    DevelopmentCost,
    LocalTaxModifier,
    GlobalTaxModifier,
    LocalProductionEfficiency,
    ProductionEfficiency,
    TradeEfficiency,
    GlobalTariffs,
    VassalIncome,
    LocalManpowerModifier,
    GlobalManpowerModifier,
    LocalUnrest,
    Colonists,
    GlobalColonialGrowth,
    ColonialRange,
    ColonistPlacementChance,
    NativeUprisingChance,
    YearsOfNationalism,
    HarshTreatmentCost,
    ArmyTraditionDecay,
    ArmyTraditionFromBattle,
    AvailableProvinceLoot,
    LeaderLandManeuver,
    LeaderLandShock,
    LeaderNavalShock,
    MercMaintenanceModifier,
    MonthlyBlood,
    MoraleDamage,
    RazePowerGain,
    ShipDurability,
    ShockDamage,
    UnrestCatholicProvinces,

    GlobalUnrest,
    CoreCreationCost,
    InterestRate,
    LandMoraleModifier,
    FortMaintenanceModifier,
    StateMaintenanceModifier,
    LocalStateMaintenanceModifier,
    GarrisonSizeModifier,
    MonthlyAutonomyChange,
    LocalAutonomyEffect,
    LandForcelimitFlat,
    BuildCost,
    BuildTime,
    GreatProjectUpgradeCost,
    LocalGreatProjectUpgradeCost,
    GreatProjectUpgradeTime,
    LocalGreatProjectUpgradeTime,
    GoodsProducedModifier,
    GoodsProducedFlat,
    GlobalAutonomy,
    LandMaintenanceModifier,
    Discipline,
    InfantryPower,
    CavalryPower,
    ArtilleryPower,
    ManpowerRecoverySpeed,
    LandForcelimitModifier,
    SiegeAbility,
    Defensiveness,
    NavalMoraleModifier,
    BlockadeEfficiency,
    CaptureShipChance,
    NavalForcelimitModifier,
    NavalForcelimitFlat,
    GlobalTradePower,
    TradeSteering,
    TradeRange,
    EnvoyTravelTime,
    TradeRangeFromTechnology,
    PrivateerEfficiency,
    EmbargoEfficiency,
    ProvinceTradePowerValue,
    ProvinceTradePowerModifier,
    TechnologyCost,
    AdmTechCostModifier,
    DipTechCostModifier,
    MilTechCostModifier,
    IdeaCost,
    StabilityCostModifier,
    WarExhaustion,
    YearlyPrestige,
    PrestigeDecay,
    MonthlyMandate,
    YearlyMeritocracy,
    AdvisorCost,
    AdvisorPool,
    YearlyCorruption,
    YearlyLegitimacy,
    YearlyRepublicanTradition,
    YearlyDevotion,
    YearlyHordeUnity,
    SailorsRecoverySpeed,
    DiplomaticAnnexationCost,
    DiplomaticReputation,
    DiplomaticUpkeep,
    AeImpact,
    GlobalMissionaryStrength,
    ToleranceOwn,
    ToleranceHeretic,
    ToleranceHeathen,
    AdministrativeEfficiency,
    AllPowerCost,
    MaxAbsolutism,
    YearlyAbsolutism,
    NumAcceptedCultures,
    GlobalShipTradePower,
    CountryAdminPower,
    CountryDiplomaticPower,
    CountryMilitaryPower,
    AllEstateLoyaltyEquilibrium,
    AllEstateInfluenceModifier,
    LibertyDesireFromSubjectDevelopment,

    MonthlySplendor,
    ReducedLibertyDesire,

    ReformProgressGrowth,
    MonthlyReformProgressModifier,
    MonthlyReformProgress,
    MonthlyReformProgressBuilding,
    MonthlyPiety,
    MonthlyKarma,
    YearlyHarmony,
    MonthlyFervorIncrease,
    ChurchPowerModifier,
    SameReligionAdvisorCost,
    SameCultureAdvisorCost,
    ToleranceOfHereticsCapacity,
    ManpowerInTrueFaithProvinces,
    InstitutionSpreadFromTrueFaith,
    WarscoreCostVsOtherReligion,
    WarTaxesCostModifier,
    PossiblePolicy,
    PossibleAdmPolicy,
    PossibleDipPolicy,
    PossibleMilPolicy,
    FreePolicy,
    FreeAdmPolicy,
    FreeDipPolicy,
    FreeMilPolicy,
    LocalSailorsModifier,
    NumOfParliamentIssues,
    StabilityCostToDeclareWar,
    CenterOfTradeUpgradeCost,
    LocalCenterOfTradeUpgradeCost,
    MayExplore,
    GoverningCapacity,
    ToleranceOfHeathensCapacity,
    GlobalRebelSuppressionEfficiency,
    RivalChangeCost,
    SupplyLimitModifier,
    GlobalSailors,
    ArmyTradition,
    NavyTradition,
    MoveCapitalCostModifier,
    NavyTraditionDecay,
    AllowedNumOfBuildings,
    RecoverArmyMoraleSpeed,
    ArtilleryLevelsAvailableVsFort,

    GoverningCapacityModifier,
    LocalGoverningCost,
    LocalGoverningCostIncrease,
    StateGoverningCost,
    TradeCompanyGoverningCost,
    ExpandAdministrationCost,
    TradeValueModifier,
    MinLocalAutonomy,
    TradeCompanyInvestmentCost,
    MovementSpeed,
    LocalFriendlyMovementSpeed,
    LocalHostileMovementSpeed,
    LandAttrition,
    ReinforceSpeed,
    FireDamage,
    CavalryCost,
    InfantryCost,
    GlobalRegimentCost,
    NavalMaintenanceModifier,
    GlobalShipCost,
    GlobalShipRecruitSpeed,
    RecoverNavyMoraleSpeed,
    SunkShipMoraleHitRecieved,
    VassalForcelimitBonus,
    HostileAttrition,
    ReligiousUnity,
    Missionaries,
    ChurchLoyaltyModifier,
    NoblesLoyaltyModifier,
    LocalProsperityGrowth,
    LocalMonthlyDevastation,
    DevelopmentCostInPrimaryCulture,
    SpyOffence,
    GlobalSpyDefence,
    SpyActionCostModifier,
    RebelSupportEfficiency,
    FabricateClaimsCost,
    CanChainClaim,
    CanClaimStates,
    NoClaimCostIncreasement,
    HeirChance,
    CavToInfRatio,
    UnjustifiedDemands,
    MissionaryMaintenanceCost,
    HasMarines,
    CaravanPower,
    GlobalOwnTradePower,
    PlacedMerchantPowerModifier,
    GlobalSailorsModifier,
    NumOfPronoiars,
    PronoiaAmountCheckInfluence,
    NumOfSoyurghals,
    SoyurghalsAmountCheckInfluence,
    LocalReligiousUnityContribution,
    ColonyCostModifier,
    ArtilleryCost,
    HeavyShipCost,
    LightShipCost,
    GalleyCost,
    TransportCost,
    MercenaryCost,
    GlobalRegimentRecruitSpeed,
    ColonialSubjectTypeUpgradeCostModifier,
    BrahminsHinduLoyaltyModifier,
    BrahminsMuslimLoyaltyModifier,
    BrahminsOtherLoyaltyModifier,
    MarathaLoyaltyModifier,
    BurghersLoyaltyModifier,
    VaisyasLoyaltyModifier,
    CossacksLoyaltyModifier,
    NomadicTribesLoyaltyModifier,
    DhimmiLoyaltyModifier,
    JainsLoyaltyModifier,
    RajputLoyaltyModifier,
    EunuchsLoyaltyModifier,
    JanissariesLoyaltyModifier,
    QizilbashLoyaltyModifier,
    GhulamsLoyaltyModifier,
    MonthlyHeirClaimIncrease,
    PlacedMerchantPower,
    MercenaryManpower,
    HasSamurai,
    AllowedSamuraiFraction,
    AmountOfSamurai,
    HasTercio,
    AllowedTercioFraction,
    AmountOfTercio,
    HasGeobukseon,
    AllowedGeobukseonFraction,
    AmountOfGeobukseon,
    HasGalleass,
    AllowedGalleassFraction,
    AmountOfGalleass,
    HasVocIndiamen,
    AllowedVocIndiamenFraction,
    AmountOfVocIndiamen,
    CannotDeclareWar,
    LocalHasSamurai,
    LocalHasTercio,
    LocalHasGeobukseon,
    LocalHasGalleass,
    LocalHasVocIndiamen,
    FortLevel,
    GarrisonGrowth,
    RegimentRecruitSpeed,
    ShipRecruitSpeed,
    AllowedNumOfManufactories,
    LocalShipRepair,
    ExpandInfrastructureCost,
    CanRecruitHussars,
    AmountOfHussars,
    HasMamluks,
    AllowedMamluksFraction,
    AmountOfMamluks,
    LocalHasMamluks,
    HasQizilbash,
    AllowedQizilbashFraction,
    AmountOfQizilbash,
    LocalHasQizilbash,
    HasMusketeer,
    AllowedMusketeerFraction,
    AmountOfMusketeer,
    LocalHasMusketeer,
    HasCaravel,
    AllowedCaravelFraction,
    AmountOfCaravel,
    LocalHasCaravel,
    HasGalleon,
    AllowedGalleonFraction,
    AmountOfGalleon,
    LocalHasGalleon,
    HasManOfWar,
    AllowedManOfWarFraction,
    AmountOfManOfWar,
    LocalHasManOfWar,
    AllowedMarineFraction,
    CanRecruitJanissaries,
    JanissariesOwnFaith,
    HasBanners,
    LocalHasBanners,
    PrimaryCultureBanners,
    AmountOfBanners,
    AmountOfCawa,
    HasStreltsy,
    LocalHasStreltsy,
    HasCarolean,
    LocalHasCarolean,
    CanRecruitCossacks,
    CanRecruitRajputs,
    AllowedStreltsyFraction,
    AmountOfStreltsy,
    AmountOfCarolean,
    AllowedCossackFraction,
    AllowedRajputFraction,
    FireDamageReceived,
    ShockDamageReceived,
    MaxFlagships,
    FlagshipCost,
    MonthlyPietyAccelerator,
    PietyChurchLoyaltyModifier,
    PietyDhimmiLoyaltyModifier,
    SubjectLibertyDesire,
    YearlyDoomReduction,
    ManpowerInOwnCultureProvinces,
    ManpowerInAcceptedCultureProvinces,
    YearlyInnovativeness,
    MonthlyPersianInfluence,
    YearsToIntegratePersonalUnion,
    ReducedLibertyDesireOnSameContinent,
    LeaderLandFire,
    LeaderSiege,
    LeaderNavalFire,
    LeaderNavalManeuver,
    HeavyShipPower,
    GalleyPower,
    MoraleDamageReceived,
    LibertyDesire,
    YearlyArmyProfessionalism,
    NativeAssimilation,
    MayBuildSupplyDepot,
    PromoteCultureCost,
    GlobalProsperityGrowth,
}
impl ModifierKey {
    /// 判断修正是否是脚本许可项。每个来源以 0 或 1 计入，合计大于零即生效。
    pub fn is_boolean(self) -> bool {
        use ModifierKey::*;
        matches!(
            self,
            CannotDeclareWar
                | MayExplore
                | CanChainClaim
                | MayBuildSupplyDepot
                | CanClaimStates
                | NoClaimCostIncreasement
                | HasMarines
                | HasSamurai
                | HasTercio
                | HasGeobukseon
                | HasGalleass
                | HasVocIndiamen
                | LocalHasSamurai
                | LocalHasTercio
                | LocalHasGeobukseon
                | LocalHasGalleass
                | LocalHasVocIndiamen
                | CanRecruitHussars
                | HasMamluks
                | LocalHasMamluks
                | HasQizilbash
                | LocalHasQizilbash
                | HasMusketeer
                | LocalHasMusketeer
                | HasCaravel
                | LocalHasCaravel
                | HasGalleon
                | LocalHasGalleon
                | HasManOfWar
                | LocalHasManOfWar
                | CanRecruitJanissaries
                | JanissariesOwnFaith
                | HasBanners
                | LocalHasBanners
                | PrimaryCultureBanners
                | HasStreltsy
                | LocalHasStreltsy
                | HasCarolean
                | LocalHasCarolean
                | CanRecruitCossacks
                | CanRecruitRajputs
        )
    }

    pub(crate) fn is_political_rate(self) -> bool {
        matches!(
            self,
            Self::YearlyPrestige
                | Self::PrestigeDecay
                | Self::YearlyLegitimacy
                | Self::YearlyRepublicanTradition
                | Self::YearlyDevotion
                | Self::YearlyHordeUnity
        )
    }
    pub fn lower_is_better(self) -> bool {
        use ModifierKey::*;
        matches!(
            self,
            LandAttrition
                | PromoteCultureCost
                | InfantryCost
                | MercenaryCost
                | MercMaintenanceModifier
                | CavalryCost
                | ArtilleryCost
                | HeavyShipCost
                | LightShipCost
                | GalleyCost
                | TransportCost
                | GlobalRegimentCost
                | NavalMaintenanceModifier
                | FlagshipCost
                | GlobalShipCost
                | GlobalRegimentRecruitSpeed
                | GlobalShipRecruitSpeed
                | SunkShipMoraleHitRecieved
                | LocalMonthlyDevastation
                | DevelopmentCostInPrimaryCulture
                | WarTaxesCostModifier
                | YearsToIntegratePersonalUnion
                | WarscoreCostVsOtherReligion
                | YearlyCorruption
                | ColonyCostModifier
                | ColonialSubjectTypeUpgradeCostModifier
                | AdvisorCost
                | SameReligionAdvisorCost
                | SameCultureAdvisorCost
                | AllPowerCost
                | DiplomaticAnnexationCost
                | UnjustifiedDemands
                | MissionaryMaintenanceCost
                | SpyActionCostModifier
                | FabricateClaimsCost
                | RivalChangeCost
                | CuriaPowersCost
                | LocalDevelopmentCost
                | LocalBuildCost
                | GlobalUnrest
                | SubjectLibertyDesire
                | LibertyDesireFromSubjectDevelopment
                | LocalUnrest
                | NativeUprisingChance
                | YearsOfNationalism
                | HarshTreatmentCost
                | InterestRate
                | CoreCreationCost
                | FortMaintenanceModifier
                | StateMaintenanceModifier
                | LocalStateMaintenanceModifier
                | MonthlyAutonomyChange
                | BuildCost
                | BuildTime
                | GreatProjectUpgradeCost
                | LocalGreatProjectUpgradeCost
                | GreatProjectUpgradeTime
                | LocalGreatProjectUpgradeTime
                | GlobalAutonomy
                | LandMaintenanceModifier
                | TechnologyCost
                | AdmTechCostModifier
                | DipTechCostModifier
                | MilTechCostModifier
                | CultureConversionCost
                | DevelopmentCost
                | EmbracementCost
                | IdeaCost
                | StabilityCostModifier
                | StabilityCostToDeclareWar
                | WarExhaustion
                | PrestigeDecay
                | CenterOfTradeUpgradeCost
                | LocalCenterOfTradeUpgradeCost
                | MoveCapitalCostModifier
                | ArmyTraditionDecay
                | NavyTraditionDecay
                | AeImpact
                | LocalGoverningCost
                | LocalGoverningCostIncrease
                | StateGoverningCost
                | TradeCompanyGoverningCost
                | ExpandAdministrationCost
                | MinLocalAutonomy
                | TradeCompanyInvestmentCost
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierScope {
    Global,
    Country,
    Province,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalYieldSource {
    City,
    Land,
    FullCore,
    NonCore,
    PartialCore,
    TerritoryCore,
    TerritoryNonCore,
    Port,
    InState,
    InCapitalState,
    ProvincialTaxIncome,
    ActiveMissionary,
    NationalDefense,
    Unrest,
    DevelopmentScaled,
    ProvincialProductionSize,
    ColonyLevel,
    NoAdjacentControlled,
    NativeAssimilation,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierSource {
    Campaign {
        block: String,
    },
    GovernmentBasis {
        id: String,
    },
    CelestialReform {
        reform_id: String,
    },
    Advisor {
        id: String,
    },
    CelestialDecree {
        decree_id: String,
    },
    Celestial {
        id: String,
    },
    AnnexedSubjects,
    LargeColonialNation {
        colony_tag: String,
    },
    SubjectStatus {
        kind: crate::SubjectKind,
    },
    HreStatus {
        role: String,
    },
    HreReform {
        reform_id: String,
    },
    PowerProjection,
    Embargo,
    GreatPower,
    CuriaController,
    GoldenBull {
        bull_id: String,
    },
    BoughtIndulgence,
    Excommunicated,
    Separatism,
    RebelSuppression,
    Climate {
        id: String,
    },
    AgeAbility {
        id: String,
    },
    GoldenEra,
    Absolutism {
        permille: u32,
    },
    Disaster {
        id: String,
    },
    EstateStatus {
        estate_id: String,
    },
    EstatePrivilege {
        privilege_id: String,
    },
    CrownLand {
        level_key: String,
    },
    InstitutionBonus {
        id: String,
    },
    InstitutionPenalty {
        id: String,
    },
    TradeCenter {
        id: String,
    },
    TimedModifier {
        id: String,
    },
    WarExhaustion,
    Prestige,
    Legitimacy,
    Mercantilism,
    BaseRule,
    Building {
        id: String,
    },
    Stability {
        level: i8,
    },
    Technology {
        branch: usize,
        level: u32,
    },
    NationalTraditions {
        id: String,
    },
    Idea {
        group: String,
        idea: String,
    },
    IdeaGroupBonus {
        id: String,
    },
    NationalIdea {
        group: String,
        idea: String,
    },
    NationalAmbition {
        id: String,
    },
    GovernmentReform {
        id: String,
    },
    Religion {
        id: String,
    },
    LocalAutonomy {
        permille: u32,
    },
    Overextension {
        permille: u32,
    },
    NonCorePenalty,
    ReligiousIntolerance,
    CulturalDifference,
    Occupied,
    UnderSiege,
    Devastation,
    Prosperity,
    AutonomyChange,
    ArmyMaintenance {
        permille: u32,
    },
    Inflation,
    Bankruptcy,
    Monument {
        province: u32,
    },
    PeaceStatus,
    WarStatus,
    GovernmentRank {
        rank: u8,
    },
    /// 政府机制资源的缩放/区间修正窗口当前生效的贡献。
    GovernmentPower {
        mechanic_id: String,
        power_id: String,
    },
    /// 宗教静态条件收入或被动分量当前生效的贡献。
    FaithResource {
        religion: String,
        kind: crate::FaithResourceKind,
        section: String,
    },
    /// 已启用热忱焦点提供的持续修正。
    FervorFocus {
        focus_id: String,
    },
    ParliamentIssue {
        issue_id: String,
    },
    ParliamentSeat {
        province: u32,
    },
    /// 当前已启用的国家政策声明提供的修正。
    Policy {
        policy_id: String,
    },
    SubjectUpgrade {
        upgrade_id: String,
        subject_tag: String,
    },
    Tradition {
        id: String,
        balance_micro: i64,
    },
    OverGoverningCapacity,
    TradeCompany {
        region: String,
    },
    TradeCompanyStrong {
        region: String,
    },
    TradeCompanyBonus {
        region: String,
        owner: String,
    },
    ArmyProfessionalism {
        high: bool,
        balance: Money,
    },
    LeftTradeCompany {
        until: crate::GameDate,
    },
    TradeCompanyInvestment {
        investor: String,
        region: String,
        area: String,
        investment: String,
    },
    LocalYield {
        source: LocalYieldSource,
    },
    ImplicitYieldBase,
    CapitalCity,
    City,
    BaseManpower,
    Blockaded,
    TotalBlockaded,
    WarTaxes,
    Infrastructure {
        levels: u32,
    },
    TradeLeagueLeader {
        members: usize,
    },
    TradeLeagueMember {
        leader: String,
    },
    SentOfficers {
        overlord: String,
    },
    RoyalMarriages {
        count: u32,
    },
    TotalOccupation,
    DaimyoAtPeace {
        count: usize,
    },
    CentralizedState,
    Pasha,
    DaimyoIsolationism {
        same: usize,
        different: usize,
        incomplete: bool,
    },
}

pub type ModifierValue = modifier::ModifierValue<Money>;
pub type ModifierEntry = modifier::ModifierEntry<ModifierScope, ModifierSource, Money>;

#[derive(Debug, Clone)]
pub struct ModifierAccumulator(
    modifier::ModifierAccumulator<ModifierKey, ModifierScope, ModifierSource, Money>,
);

impl ModifierAccumulator {
    pub fn new(key: ModifierKey) -> Self {
        Self(modifier::ModifierAccumulator::new(key))
    }

    pub(crate) fn entries(&self) -> &[ModifierEntry] {
        self.0.entries()
    }

    pub(crate) fn finish_with_local(&self, local: &Self) -> ModifierBreakdown {
        let mut combined = self.clone();
        for entry in local.entries() {
            combined.push(entry.clone());
        }
        combined.finish()
    }

    pub fn push(&mut self, entry: ModifierEntry) {
        self.0.push(entry);
    }

    pub fn finish(self) -> ModifierBreakdown {
        // Legacy monument data uses source-ordered i32 saturation.
        let bounds = (*self.0.key() == ModifierKey::GarrisonSizeModifier)
            .then_some((i32::MIN.into(), i32::MAX.into()));
        let result = self.0.finish_with_permille_clamp(bounds);
        ModifierBreakdown {
            key: result.key,
            flat_total: result.flat_total,
            permille_total: result.permille_total,
            entries: result.entries,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ModifierBreakdown {
    pub key: Option<ModifierKey>,
    pub flat_total: Money,
    pub permille_total: i64,
    pub entries: Vec<ModifierEntry>,
}

impl ModifierBreakdown {
    /// Build a rate modifier without allocating diagnostic source entries.
    pub(crate) fn rate(flat_total: Money, permille_total: i64) -> Self {
        Self {
            flat_total,
            permille_total,
            ..Self::default()
        }
    }

    pub fn factor_with_floor(&self, min_factor: Money) -> Money {
        (Money::ONE + Money::new(self.permille_total, 3)).max(min_factor)
    }

    pub fn apply(&self, base: Money, min_factor: Money) -> Money {
        (base + self.flat_total) * self.factor_with_floor(min_factor)
    }
}
