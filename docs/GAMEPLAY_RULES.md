# 核心玩法与数值规则口径（EU4 模块实现边界）

本文记录 `augustus-core` 与 `augustus-eu4` 当前已合入主干的核心玩法规则、数值公式及已知简化边界。所有规则由引擎读取加载的 EU4 内容并在模拟层裁决；UI 仅展示报价与回执。

---

## 1. 陆战、要塞控制区（ZOC）与科技衔接

### 1.1 要塞控制区（6 条陆路口径）

依据 EU4 1.37.5 `common/buildings/00_buildings.txt` 既有建筑 `fort_level` 区分建成堡垒与首都固有防御（不照搬原版返回省距离特例）：

1. **投射归属与范围**：未封存堡垒由**当前控制者**向自身及同一控制者的相邻陆省投射控制区，不跨不同控制者边界；正在围城或驻军未恢复不改变投射，围城易手和封存会重算。
2. **通行与重叠**：区外可进入受控省或直接进堡（仍须有通行权）；从受控非堡垒省出发，只能返回入区前省份或进入覆盖当前位置的敌堡。多个敌堡重叠时取并集，不因重叠开放同区或跨区穿行；站在敌堡上只能沿进堡的那条边退出。
3. **返回省上下文**：普通行军记录最近跨边起点和当前控制区返回省（走进堡垒再退回前沿不丢失外层返程）；启用要塞覆盖原本自由的驻地时，以最近跨边起点作为退路。旧档缺上下文时能从已走路段补上则用之，否则只放行相邻己方控制地或允许进入的覆盖敌堡。
4. **豁免场景**：对非敌对堡垒无此限制；战斗撤退绕过控制区（仍受原有撤退、外交和地形规则约束）；停战后失去站立权的流亡军保留原有回国通道。
5. **同源复核**：新路线、途中改道、追加路点与 AI 批量路价共用同一跨边规则。
6. **逐边重验与存档**：抵达每条边前按当前战争、控制与封存状态复核，失效则停在本边起点并清空余下路线；已排路线及必要上下文沿用 `SaveCodec` v18 保存，不保存派生的控制区。

### 1.2 科技研究与陆军型号换装

- **科技报价**：`World::quote_technology` 同时服务玩家与和平 AI；`AdvanceTechnology` 只接受下一级、重报价后扣点。报价使用 `PS_ADVANCE_TECH`、`TECH_AHEAD_OF_TIME`、`TECH_TIME_COST`（按当前等级历史年份计算时代代价）与 `TechnologyLevel::expects_institution`（未拥抱预期思潮按年递增科技惩罚）。**已知简化**：当前暂不计邻国折扣与理念折扣。`TechnologyLevel` 另维护 `colonial_range: u32`，与理念百分比 `ModifierKey::ColonialRange` 物理隔离。
- **C01 科技与招募/造舰接口约束**：
  - 陆军招募通过 `World::quote_recruitment` 读取 `CountryMilitary::unit`。提升 `Country.mil_tech` 时必须同时刷新 `CountryMilitary` 等级、军事数值与解锁结果（复用 `OpeningMilitary::resolve`），并填补首次解锁的兵种槽；**只改国家等级字段不会解锁炮兵报价**。
  - 升级 MIL 不主动替换已选兵种、受理中的招募订单或已服役团；升级 DIP 后 `World::ship_model` / `quote_ship` 直接按新 `dip_tech` 与 `ShipDefinition.dip_tech` 选择已解锁船型，现有建造订单和舰船保留原型号。
- **陆军型号选择与战斗中延迟换装**：
  - 军事科技 `enable` 与兵种 `unit_type` 共同决定资格，已解锁旧型号仍可选；重复提交当前型号返回错误且不扣士气。
  - 选择新型号后，同类已服役团保留兵力、替换型号和点数并降至零士气。**战斗中延迟生效**：正在战斗中的团保留原有战斗点数和士气，离场或战斗结束时才一次性换装（期间再次改选以离场最新选择为准，选回原型号则不换）；战斗仍读取所属国家当前科技系数。
  - 招募订单在受理时写入型号和团点数，后续主动换装不影响旧订单及旧订单完工入列的团。
  - 和平 AI 优先选总战斗点数更高的已解锁型号，在收支和上限允许时优先补第一门围城炮；若本轮确定宣战，将换装延后至和平期。

---

## 2. 海军、海战、运输与远征 AI

### 2.1 造舰、海路与水手

- **建造与编组**：本国自有且控制港口的造船队列在独立船台依次排队，与陆军招募和建筑互不阻塞；下单扣金币与水手，完工在港生成船只与可选舰队；同地静止可合并或拆分，舰队与舰船 ID 独立于陆军系统。
- **船型与海路**：四类船（轻型、重型、桨帆、运输）读取 `common/technologies/dip.txt` 与 `common/units/`，费用、工期和维护系数取 `defines.lua`。海边自省份位图共边导入并服从不可通行边；**只有 Sea 可作海路中间节点**（湖、荒地与陆地不是海路）。港口按原版**第四组港口坐标**选相邻海区（未给坐标时由海岸接触与位置决定），港口不作陆地捷径，不开放未实现条件的运河。
- **水手口径**：自有港口按发展度、有效自治度与原版水手系数提供容量；海上舰队消耗月度金币与水手。**已知简化**：水手短缺暂不换算为船体、士气或海战惩罚，也不阻塞锁步。

### 2.2 海战与海峡封锁

- **海战结算**：舰队按实际在位海区、同一战争对立面判定敌对（盟友同海区不交战）；每日按舰船编号稳定选取目标，先算双方伤害再同时扣船体与士气；炮数、船体与桨舰内海加成取 EU4 内容。无士气停止攻击，全舰队士气耗尽后退出战斗与封锁，撤往安全友港（恢复船体与士气）或相邻安全海区（仅回士气），无安全路线则留在原海区待撤。**已知简化**：确定性基础伤害与士气退出，不复刻原版随机脱离、海军学说、战利船或沿海经济封锁。
- **海峡封锁**：`adjacencies.csv` 的 `Through` 指定海峡所在海区（不以港口、最近海区或画线位置代替）；航行舰队在抵达当天转移在位海区。敌舰在位封住海峡，**同一场战争中行军方及同侧参战国控制双岸时可通行**；**封锁与要塞是独立约束**，不可用双岸例外穿越要塞控制区。陆军报价、AI 可达性与实际抵达共用同一规则。

### 2.3 运兵与登陆

- **装载规则**：在自有且控制港口装船；**每艘存活运输舰提供 1 个团的容量，空位不足时整支陆军拒绝装船**（须先手动拆分）；交战、撤退、流放、行军或敌军在港时禁止装船。
- **在船状态**：装船时从陆地军队表移走该 Army（唯一位置为所载舰队），但**继续计入军费、陆军上限、外交实力并占用将领**；载运中不走陆路、不接战、不占城、不补员、不耗陆地补给、不恢复陆地士气。
- **登陆与战损**：驶至目标海区后点击登陆并满足相邻海岸与陆地通行权，每次登陆舰上编号最小的陆军；登陆为静止舰队向相邻岸的即时作战入口（无登陆计时、海陆联动路线或两栖惩罚；未接管自动运输）。合并时货载随并入舰队；分舰后留原舰队（拆至容量不足则拒绝）；海战不可装卸，撤退时若运力下降则按陆军编号与团顺序保留前缀、剩余团损失；舰队覆灭则全部货载损失；失去港口控制不自动上岸。

### 2.4 海陆联动远征 AI

- **触发与选材**：常规陆军 AI 处理完陆地任务后，每个交战 AI 国家每轮最多安排 1 支远征：选第一支有足够士气、无陆地任务且可由空载运输舰整军运送的陆军；目标须敌方拥有并控制、无敌军驻守、正常陆路报价不可达（若有要塞须达到围城兵力）；候选按会合行军天数、海路段数、省份与舰队编号固定排序。
- **设计取舍**：参考 Freeciv 乘客与渡船配对机制，保留独立陆路与航行报价；**采用等待航路安全的策略，不另派护航舰队**，不允许 AI 用专用命令绕过运输与登陆规则。
- **中断与回撤**：航路遇敌舰时未装船陆军等待在港；若载运后被截击、运力受损、出发港失守或目标失效，任务不可逆地改为撤回并优先择近安全自有港登陆。远征状态作为 `NavalState` 内可缺省权威字段参与锁步（旧档缺该字段读为空，不反推历史意图）。

### 2.5 轻舰护航贸易

- **指派与航路**：含轻型舰船且未装载陆军、未处于战斗中的舰队，可指派至可达海运贸易节点执行巡航护航（`AssignFleetProtectTrade` / `CancelFleetMission`）。指派前按舰队归属与已探索贸易节点提供即时报价（`FleetTradeMissionQuote`），展示预计增加的贸易权重与月度贸易收入变化。
- **贸易权重与修正**：护航舰队在目标节点海域巡航时，按存活轻型舰船的基础贸易力叠加 `GlobalShipTradePower` 修正计入本国在该节点的贸易权重，提升收税或引导分流份额。
- **自动巡航与任务清理**：舰队自动在目标贸易节点海域间巡航；当国家进入战争、舰队发生合并或拆分、战败撤退或全部轻型舰船沉没时，护航任务自动清理。

---

## 3. 理念、宗教、文化与贸易

### 3.1 理念组与国家理念

- **槽位与费用**：复用行政科技表，EU4 1.37.5 开局无空槽，**首槽为 ADM 5**；选组不扣点，购买依组别消耗 ADM/DIP/MIL，基础价读取 `PS_BUY_IDEA`（原版 400）；每累计购买 **3 项**解锁 1 项国家理念，购齐全部国家理念启用野心，组内购满启用组奖励；开局传统不依赖购买。`SaveCodec` v18 只保存已选组顺序与各组购买数量，读档由内容重算修正。
- **统一修正体系（119 键 `ModifierKey`）**：`IdeaEffect` 支持 `ModifierValue`（`Flat` + `Permille`），消除早期 `ideas.rs` 的 6 键硬截断；`event_modifiers` / `ideas` / `buildings` / `economy` / `religions` / `technologies` 共用 [`parse_modifier_value`](../crates/augustus-eu4/src/script/event_modifiers.rs) 统一解析，[`ModifierKey`](../crates/augustus-core/src/modifier.rs) 涵盖基础 57 键与后续扩展的叛军、思潮/种田（含 `DevelopmentCost`）、殖民、外交吞并（`DiplomaticAnnexationCost`）、时代/专制主义（如 `MaxAbsolutism`、`YearlyAbsolutism`）、阶级/文化/护航（如 `NumAcceptedCultures`、`GlobalShipTradePower`、`AllEstateLoyaltyEquilibrium`、`AllEstateInfluenceModifier`）、政府改革（`ReformProgressGrowth`、`MonthlyReformProgressModifier`、`MonthlyReformProgress`、`MonthlyReformProgressBuilding`）、信仰资源（`MonthlyPiety`、`MonthlyKarma`、`YearlyHarmony`、`MonthlyFervorIncrease`）、国家政策（`PossiblePolicy`/`PossibleAdmPolicy`/`PossibleDipPolicy`/`PossibleMilPolicy` 与 `FreePolicy`/`FreeAdmPolicy`/`FreeDipPolicy`/`FreeMilPolicy` 八个槽位与免费来源键）、议会（`LocalSailorsModifier`、`NumOfParliamentIssues`）及神罗/教廷（如 `ImperialAuthority`、`ImperialAuthorityValue`、`PapalInfluence`）、天朝（`MonthlyMandate`、`YearlyMeritocracy`）等共 **119 个真实消费变体**并全部绑定对应玩法公式与 Tooltip 拆解。**已知简化**：不支持带动态触发条件的选组、同系比例限制、弃组或历史年份赠送理念；国家政策另见第 19 节。
- **AI 口径**：和平 AI 先为一年内可研究的科技保留预算，再从含已支持效果的组中选组并逐项购买。

### 3.2 宗教统一度与传教

- **统一度公式**：以拥有陆地的发展度加权；同信仰贡献 **100%**，其他信仰按有效容忍度从负值至 `+3` 分别贡献 **0% / 25% / 50% / 75% / 100%**；负容忍进入地方税收修正，低统一度进入提升稳定度报价。无宗教定义时不显示可用传教士数，也不凭空加惩罚。**已知简化**：未模拟宗教叛乱或 DLC 专属宗教机制；国教变更现支持脚本、叛军诉求与开局历史路径（同教保留状态、异教重置信仰资源，见第 18 节），但仍不提供手动改教 UI 或新增宗教脉冲。
- **传教报价与退款**：须自有、自控、异信仰、有空闲传教士、正强度且国库充足；强度与费用在受理时固定，月强度换算为整数天数，费用采用发展度、自治度与维护修正的确定性线性近似并一次预付。被占领时仍占用传教士但暂停进度；手动召回**按剩余工作天数退款并向下截取到千分位**；**省份易手立即取消且不退款**。

### 3.3 文化、晋升与转文化

- **文化税收三档**（取自 1.37.5 静态修正）：主流与接受文化 **0%**、同组未接受文化 **−15%**、异组未接受文化 **−33%**；未识别组别无惩罚。**已知简化**：仅接地方税收，未建模文化联盟。
- **文化晋升与降级**：满足发展度门槛（本国拥有该文化省份总发展度 **≥ 20**）且存在可用接受文化槽位（基础槽位受 `NumAcceptedCultures` 等修正影响）时，可消耗外交点将非接受文化晋升为接受文化（`PromoteCulture`），消除其地方税收惩罚；也可消耗外交点降级已接受文化（`DemoteCulture`），降级后对该文化所属省份施加为期 **5 年**的局部叛乱惩罚。
- **转文化规则**：向本国主流文化转换，须自有、自控陆地、本国核心、与国教相同宗教、目标已知且异于当前文化、足额 DIP。费用每点发展度 **10 DIP**、工期每点发展度 **300 天**，**首版两者均按最多 30 发展度计**，受理后一次预付。被占领暂停，复控续算；主动取消按剩余工作天数比例退还整点 DIP（向下取整并受上限约束）；易手立即取消且不退款。AI 仅在可降低负文化税收修正时推进（每国同时最多 1 项）。

### 3.4 贸易节点与商人

- **拓扑与主节点**：读取 `common/tradenodes` 成员与出边；节点 ID 排序决定并列拓扑顺序；重复成员、悬空边或有环网络均视为内容错误。主节点取当前政治首都所属节点，不可单独迁移贸易港。
- **本地价值与权重**：本地节点价值 = 有效陆地省份 `商品产量 × 价格` 汇总 ÷ 12（向下截到千分之一金币，不受生产效率与自治度影响）。自有成员省与在节点海域巡航的护航轻型舰队共同贡献本国贸易权重（不含贸易公司、距离与上游贸易力量）。商人基础容量默认 `2` 并支持经 `defines.lua` 动态覆写，同国同节点最多 1 名商人，无旅程时间或切换手续费。
- **收税与分流顺序**：主节点自动收税（不消耗商人）；派商人异地收税**仅使用一半本国权重**（另一半留给下游）；未收税权重流向下游出边（有引导按引导国权重分流，否则平分；终点未收税份额留为未认领）。整数份额先向下取整，**余数按稳定 ID 逐份补齐（转出槽排在国家标签之前）**；**贸易效率在收税之后应用**，国库按千分之一金币入账；生产与贸易在预算和上月结算独立记账。AI 仅在边际收益严格改善时提交收税、引导或召回命令。

---

## 4. 脚本层、决议、事件与修正口径

- **三值逻辑与步数上限**：[`crates/augustus-core/src/script/`](../crates/augustus-core/src/script/mod.rs) 采用 `TriBool` 三值逻辑求值触发器（`Unsupported` 不等同于 `false`）；执行受限 `EffectStmt` 效果集，单次效果执行受 `MAX_EFFECT_STEPS` 步数上限约束；`DirtyDomains::SCRIPT` 参与 UI 失效。
- **参数化宏展开与覆盖率审计**：[`Compiler`](../crates/augustus-eu4/src/script/compiler.rs) 支持 `$PARAM$` 替换与 `[[PARAM]]` / `[[!PARAM]]` 条件内联展开，受 `MAX_MACRO_DEPTH = 8` 与 `MAX_MACRO_NODES = 4096` 预算保护；[`augustus scripts-audit`](../apps/augustus-cli/src/scripts_audit.rs) 提供只读分类 Top-N 未知键与 Clean / Partial / Blocked 覆盖率统计。
- **扩展作用域、分桶剪枝与缓存**：支持 `Overlord`、`EventTarget`、`GlobalEventTarget`、`any/all/every/random_country`、`neighbor`、`subject` 作用域与确定性迭代，`event_targets` 跨延迟事件与存档保留；[`ScriptIndex`](../crates/augustus-core/src/script/index.rs) 执行静态三值剪枝与按 `tag` 分桶，[`cache.rs`](../crates/augustus-core/src/script/cache.rs) 按次缓存脚本查询中的收入与贸易值，保持存档逐字节一致。
- **定点脚本变量与动态 `scripted_gui` 帧**：[`ScriptState`](../crates/augustus-core/src/script/state.rs) 维护纯千分位 `i64` 定点变量（`country_variables` / `province_variables`，支持 `set/change/multiply/divide/check_variable`，零浮点、除零 no-op、零值清键）；`CustomGuiDef::frames` 按原版首条命中帧语义求值（默认 `1`）并泛化省份宿主 `.gui` 扫描。
- **MTTH 与事件自动结算**：平均触发时间（MTTH）采用纯整数毫秒基（`MtthSpec.base_days_milli`：`days×1000`、`months×30000`、`years×365000`，`total == 0` 判非法）；事件弹出后若在 `triggered_on + 120 天` 内未响应，默认自动按首选项结算。
- **独立随机流与限时修正**：脚本层使用独立 `RandomStream`（种子 `0x5343_5249_5054_1444`，原语位于 `augustus_engine::rng`），与战斗/围城随机流隔离；`TimedModifier` 经 `ModifierSource::TimedModifier` 接入分层修正聚合，并在每日日初 `105 TimedModifiers` 节点按日过期清理。
- **殖民领脚本扩展与四年脉冲**：新增 `HadCountryFlag(flag, days)` 触发器（旗标自最近一次置位起连续保持不少于指定天数，日期存于 `ScriptState.country_flag_dates`，清除旗标时同步移除）、`TariffValue` 度量（名义关税千分比）、`ColonialParent` 作用域（仅当前殖民领属国解析为其宗主）及 `add_liberty_desire`、`add_tariff_value`、`create_general` 效果（将领点数滚动次数 = 4 + min(传统, 100) / 25，单项上限 6）。`common/on_actions` 的 `on_four_year_pulse` 在能被 4 整除年份的 1 月于脚本日结中触发一次，仅执行触发器完整且比较关税或独立倾向的国家触发事件；选项中的 `tooltip` 块仅作原版预告不执行效果，原住民/专属 CB 的 `.10` 起殖民战争系列与完整四年随机事件池仍按三值逻辑安全降级。
- **`defines.lua` 动态取数**：由 [`lua_defines.rs`](../crates/augustus-eu4/src/script/lua_defines.rs) 声明式沙盒求值器统一加载并支持 `common/defines/*.lua` 补丁覆写（受 Token、拼接大小与递归深度预算约束）。

---

## 5. 威望与正统度闭环

- **威望（`prestige_milli`）**：范围 `[-100_000, 100_000]`，月度衰减合入 `204 Politics` 节点，接入战斗、和谈与原版静态修正来源，消费 `YearlyPrestige` 与 `PrestigeDecay` 修正键并在顶栏展示拆解。
- **正统度（`legitimacy_milli`）**：接入 `YearlyLegitimacy` 修正驱动并联动 `GlobalUnrest` 与 `DiplomaticReputation`，在顶栏与宫廷 `election_info` 面板提供 Tooltip 拆解；两者随 `SaveCodec` v18 持久化。

---

## 6. 叛军与分离主义

叛军占领或执行要求时，首都的原始自治度保持为零，存读档也沿用该值。

- **双层抽象与派系映射**：保留 `"REB"` 伪标签 + `RebelState` 派系映射 + 战术敌对/战斗配置双层抽象，零污染外交 `WarState`；加载 50 份 `common/rebel_types/*.txt`，收口为 6 大行为抽象（`RebelBehavior`）。
- **叛乱度、分离主义与镇压**：分离主义（`separatism`）与驻军镇压计入 `province_unrest_breakdown`；支持 `YearsOfNationalism`、`HarshTreatmentCost` 修正键与 `spawn_rebels`/`add_nationalism` 脚本效果。
- **命令与 AI**：支持 `HarshTreatment`（严厉镇压）、`AcceptRebelDemands`（接受要求）与 `ProvokeRevolt`（挑动起义）；每日 `407 Rebels` 节点推进叛军进度与起义，军事 AI 自动剿叛；稳定页原版 `countrystabilityview.gui` 叛军面板与地图兵牌接入实盘，**隔离 `NATIVE_RAID_KIND`（`native_uprising`）仅在地图显示 `Native Uprising` 而不进入叛军面板**。

---

## 7. 思潮、种田与思潮地图模式

- **内容加载与历史回放**：加载 `common/institutions/00_Core.txt`（8 大思潮）；1444 开局按历史回放封建制（376 国 / 1,723 省）。读取 `v1..v6` 缺思潮旧档时按存档日期回放历史思潮，`v7` 及以上存档严格不回放。
- **发源、传播与拥抱**：每月 `209 Institutions` 节点推进动态发源与相邻/海路月度传播；拥抱门槛按有效（10% 自治修正）发展度比例计算，消费 `GlobalInstitutionSpread`、`LocalInstitutionSpread`、`EmbracementCost` 等修正；和平 AI 自动在财政允许时拥抱思潮。
- **种田与科技惩罚**：支持 `DevelopProvince`（ADM/DIP/MIL 种田，消费 `DevelopmentCost`）同步推进省内未拥有思潮进度；未拥抱预期思潮通过 `TechnologyLevel::expects_institution` 逐年递增科技惩罚。
- **界面与思潮地图模式**：接通 `countrytechnologyview.gui` 与 `provinceview.gui` 思潮抽屉及种田三按钮；新增原版经济分类思潮地图模式（`I` 键轮换、色阶渲染与小地图切换）。

---

## 8. 任务树

- **复用脚本管线**：零第二套求值器，直接复用同一套 `Compiler` / 参数化宏展开 / `TriBool` 三值求值 / `EffectStmt` 执行管线加载原版 228 份 `missions/*.txt`（1,422 分支 / 4,813 任务）。
- **语义补齐与领奖**：补齐 `map_setup`、`was_tag`、地域名省份集合作用域（Trigger/Effect）、永久宣称/属国控制/计数语句；玩家通过 `CompleteMission` 领奖，和平 AI 在每月检查并领取可完成任务。
- **界面接入**：接通 `countrymissionsview.gui`（解锁 `tab_missions`、5 列原版网格与 10 项原版箭头子控件、`missionicons_*.gfx` 与 `provinces_to_highlight` 悬停地图高亮）。

---

## 9. 母国直属殖民、殖民领动态国家、独立战争与事件链

- **数据与修正**：加载 `common/natives`（原版 7 组原住民）与 `common/colonial_regions`（原版 12 个有效殖民区；同名声明由后加载文件覆盖，跨区重复省份按加载顺序归属，解析配色、带触发条件的本地化国名模板及税收/原住民/商品/文化/宗教权重字段）与省份气候；读取 `common/static_modifiers` 中的 `subject_nation`（作用于属国）与 `large_colonial_nation`（作用于拥有大型殖民领的宗主国）；消费 `Colonists`、`GlobalColonialGrowth`、`ColonialRange`、`ColonistPlacementChance`、`NativeUprisingChance` 5 个殖民修正键（其中 `TechnologyLevel::colonial_range` 基础殖民距离与理念百分比 `ModifierKey::ColonialRange` 物理隔离）。`defines.lua` 控制初始人口、年增长、殖民者行程、成城最低自治、起义冷却与概率等参数（缺省时使用引擎默认值：初始殖民地 10 人口、年增长 25、行程系数 300‰/距离、成城最低自治 50%、起义冷却 12 个月）。
- **行程、维护费与成长**：支持 `SendColonist`、`RecallColonist`、`AbandonColony`；目标须为有发展度数据、无主或本国已有的可殖民陆地，已探索且在有效殖民距离内（与本国已核心化陆地相邻为 0，否则取与本国核心港口海运可达的最短海距，须不超过科技基础殖民距离乘以 `ColonialRange` 修正）。行程天数 = 距离 × 行程系数 / 1000（至少 1 天），召回按同距离返程；`106 ColonistTasks` 推进殖民者行程与到达，`210 Colonies` 推进月度人口增长与殖民者概率增员。月度成长把年增长按 12 个月均摊并按月份补齐余数；驻留殖民者的月度额外增员概率 = 50% + 人口 × 0.5% + `ColonistPlacementChance` 修正 × 1% − 气候惩罚（热带/干旱 1%、极地 2%），限制在 0%–100%，命中额外 +25 人口；破产期间按 `BANKRUPTCY_COLONIAL_GROWTH_PENALTY` 扣减年增长。进行中的殖民地每个每月承担 2 金币基础维护；殖民地数超过殖民者上限时，再按超限序号的平方和追加 `2 × Σ_{k=1..超限数} k²` 金币/月，并入 `BudgetForecast`/`MonthlyFinances` 与经济页。
- **商品、起义与成城**：殖民地满 400 人口由 [`colonial_goods.rs`](../crates/augustus-eu4/src/world/colonial_goods.rs) 与殖民区/地形等权重确定性抽定商品并揭示；原住民起义按攻击性 × 基础概率 × `NativeUprisingChance` 计算月度概率（本国非行军、非流亡驻军在场时不触发），触发后进入 12 个月冷却并以 `NATIVE_RAID_KIND` 叛军战斗管线结算，破袭成功按每千原住民减少 100 移民；满 1000 人口自动转化为母国直属城市（母国核心、主流文化、国教；与首都陆地相连时自治 0，否则取 `COLONY_MIN_AUTONOMY`，原版默认 50%）。
- **殖民领成国阈值与自动划转**：
  - 母国须为非动态国家、自身不是殖民领属国，且首都位于殖民区之外；按每个殖民区统计母国所有已建城并持有核心的省份。
  - 同一殖民区内母国直属城市不超过 `MAX_CROWN_COLONIES`（原版默认 4）时维持母国直属；**达到 5 个城市时立即建立殖民领**，这 5 个省份一并划归新殖民领。该区一旦存在母国的殖民领，**第 6 省起**新成城或新核心化的省份自动划归该殖民领；尚未成城的直属殖民地在达到 1000 人口成城后同样自动划转，其他殖民区不受影响。
  - 动态殖民领标签按 `C00..C74` 顺序分配（受 `MAX_COLONIAL_NATIONS` 限制，原版默认 75、引擎硬上限 100）；每月殖民结算以及殖民者抵达、成城、造核完成与和约割地等时点都会触发建国/划转检查。
- **殖民领国名、配色与国家属性**：首都取殖民区内发展度最高的城市；国名取殖民区 `names` 中在母国作用域下首个触发条件命中的本地化键，支持 `[Root.GetName]`/`[Root.GetAdjective]` 展开，未命中时回退殖民区 ID；配色取殖民区声明颜色并在同区已有殖民领配色冲突时按确定性步进避让；殖民领沿用母国主流文化、宗教、三系科技、军事配置与已拥抱思潮，获得一位能力 1–6 的本地总督、50 金币初始国库、满额人力与对殖民区全部活跃省份的探索记忆；自动登记为母国的殖民领属国（不占用外交关系槽位，母国与殖民领互享基础好感加成）。
- **殖民领关税、贸易转移、自治与独立倾向**：母国按 `subject_nation` 静态修正让殖民领获得属国修正；属国关系保存**关税偏置** `tariff_delta_permille` 与**独立倾向偏置** `liberty_delta`（默认 0，由 `add_tariff_value`/`add_liberty_desire` 等脚本效果写入）。名义关税 = 基础税率 10%（`BASE_TARIFF`）+ 关税偏置，截断 0–100%；殖民领每月按“名义关税 × 宗主 `GlobalTariffs` 修正”（截断 0–100%，含修正）以自身税收的一部分向宗主上缴关税，并把有效贸易权重的 50% 转移给宗主（双方预算与贸易投影同口径结算）。殖民领在成城时保留其自治度（新成城按 0% 或 50% 判定，划转不重置既有自治）；独立倾向按属国与宗主兵力比（统计宗主全部属国军队）、属国发展度权重（由 `common/subject_types` 的 `liberty_desire_development_ratio` 提供）、属国对宗主的好感、`ReducedLibertyDesire` 与 `LibertyDesireFromSubjectDevelopment` 修正计算，再叠加独立倾向偏置，范围为 0–100；该独立倾向同时参与外交吞并的发起与推进以及殖民领独立宣战判定。
- **大型殖民领修正**：殖民领拥有至少 `LARGE_COLONIAL_NATION_LIMIT`（原版默认 10）个城市省份时，其宗主获得 `common/static_modifiers` 中 `large_colonial_nation` 声明的全部修正，来源标注对应殖民领。
- **AI 殖民行为边界**：和平 AI 仅在非战争、非破产且月度财政预测为正时，于每月 1 日评估殖民；当在途/驻留殖民者已达殖民者容量、现有殖民地与待建殖民地合计达到容量，或月结余不足以覆盖新增殖民地维护费（`2 × (待建殖民地数 + 1)` 金币）时不发起新殖民；候选目标限定为已探索、无主、非极地且在殖民距离内的省份，始终遵守殖民距离、探索与维护费规则，并优先选择发展度最高、航程最近（同分按省份 ID）的省份。
- **殖民领脚本语义**：`is_colonial_nation`、`is_colonial_nation_of` 与 `colonial_parent` 仅对当前仍为殖民领属国（`SubjectKind::Colony`）的国家成立，独立后的前殖民领不再满足；`tariff_value` 返回名义关税千分比（10% 为 100）；`had_country_flag = { flag = ... days = N }` 表示该旗标自最近一次置位起已连续保持不少于 N 天（`clr_country_flag` 同步清除日期记录）。
- **殖民领独立战争**：
  - **专属 CB 与宣战**：`CasusBelli::ColonialIndependence` 仅适用于殖民领对宗主，且仅在内容声明 `cb_colonial_independence_war`（`independence = yes`）并指向 `defend_capital` 型、攻方和平选项含 `po_independence` 的战争目标时可用；此时殖民领对宗主的可用 CB 只有该 CB，双方须各有陆地省份，宗主不能反向对本国殖民领宣战。宣战与应召沿用既有盟约与停战校验。
  - **守都战争目标分**：每月 `201 MonthlyDiplomacy` 结算时，若攻方首都当前由攻方阵营控制则守都分 +0.4，由守方阵营控制则 −0.4（取 `NMilitary.DEFAULT_WARGOAL_TICKINGWARSCORE_BONUS`，默认 0.4/月），累计截断 ±25（`NMilitary.WARGOAL_MAX_BONUS`），其余控制者不变。该分数以 `goal_milli` 计入战争分（攻方为正、守方为负，单独和约不计），与战斗分（±40 封顶）和占领分相加后总战争分截断 ±100，直接用于和约接受判定。
  - **独立和约**：`Command::DemandIndependence { proposer, target }` 提交独立条款（`PeaceTerms.independence`）；仅限殖民领独立战争，不能用于单独和约或携带贡赋，且攻方须为战争发起者、目标为其宗主。条款费用 = `PEACE_COST_INDEPENDANCE` × 攻方 `peace_cost_factor`（默认 30 × 0.75 = 22.5），攻方战争分不低于费用即被接受，签订后按条款点生成停战期（默认 22.5 点对应 87 个月，与普通和约同口径）。
  - **结果与继承**：独立成功即移除殖民领的属国关系并广播 `SubjectChanged`（`kind = null`，消息流按释放属国样式呈现），保留动态国家标签、`DynamicCountryMeta`、本地化国名、配色、半拼旗、领土与首都；同时停止关税上缴、50% 贸易权重转移与 `subject_nation` 属国修正，属国页与地图不再将其显示为属国。白和、宗主获胜或以其他和约结束战争时保留属国关系及关税、贸易转移与属国修正。
  - **战时视野与外交**：独立战争宣战与和约结束时通过 `sync_shared_sight` 重算共享视野；宗主与殖民领敌对期间不再互享实时视野、探索记忆与战争迷雾受益资格（`sight_providers`、`MultiSeatFog` 与确定性受益人表均过滤敌对宗主—殖民领对，抵达记忆不再共享）。战时双方之间不能发起改善关系或释放属国（返回 `diplomacy.at_war`），宣战时针对对方的外交官改善关系/伪造宣称任务转入返程。
  - **AI 评估**：和平 AI 在殖民领自身未卷入战争、宗主未卷入任何战争、独立倾向 ≥ `HIGH_LIBERTY_DESIRE`（原版默认 50）、宣战校验通过且自身集团军力（本国及其属国）大于 0 并不低于宗主集团其余部分军力时，对宗主宣战并选用独立 CB。和平期 AI 作为攻方在战争分 ≥ 0 且独立条款报价被接受时提出独立；作为防守方在战争分 < 0 时不主动求和，其余情形沿用既有白和/割让逻辑。
  - **未覆盖范围**：通用属国（附庸、联统等其他属国类型）的独立战争、第三国支持独立或外交干预独立战争均未实装；独立后的前殖民领作为普通独立动态国家存在，不再满足殖民领专属条件（`is_colonial_nation` 为假）。
- **原版殖民领事件链（`events/ColonialNation.txt`）**：
  - **四年脉冲**：`common/on_actions` 的 `on_four_year_pulse` 每四年（能被 4 整除年份的 1 月）在脚本日结中评估一次，对每个殖民领及其宗主执行触发器完整且含关税/独立倾向比较的触发式国家事件，按原版权重 × 1000 / MTTH 天数与 `0` 空权重一同确定性抽取。原版 1.37.5 命中 `colonial_nation.1`、`.4`、`.77`（革命精神：独立倾向 ≥ 75 且未交战），以及依赖前置货物旗标的 `.140`–`.176` 商品关税系列（相关旗标未由本脉冲产出，正常不会触发）；`colonial_nation.10` 起的原住民/殖民战争等其余系列与完整四年随机事件池仍按三值逻辑安全降级。
  - **关税过高（`.1`–`.3`）**：`.1` 在任一殖民领名义关税 ≥ 25% 且未置 `increased_tariffs`/`reduced_tariffs` 旗标，或该旗标已保持 ≥ 3650 天（`had_country_flag` 语义）时触发。选项 A 为 `random_country` 选中的殖民领设置 `increased_tariffs` 并次日触发 `.2`，选项 B 设置 `reduced_tariffs` 并触发 `.3`；选项中 `tooltip` 块只作原版预告不结算，真实变化在 `.2`/`.3` 由殖民领执行一次：独立倾向 `+10` 且关税 `+0.10`，或独立倾向 `−10` 且关税 `−0.10`。关税与独立倾向按属国偏置持久化，名义关税截断 0–100%，独立倾向偏置截断 ±100。
  - **自由斗士（`.4`–`.6`）**：`.4` 在殖民领独立倾向 ≥ 50 且未置 `colonial_nation_freedom_fighter` 时触发，触发即置该旗标（终身一次）。选项「晋升为将领」以传统 100 执行 `create_general` 并 +1 独立倾向，选项「处决」+10 独立倾向；两者都经 `colonial_parent` 作用域向宗主延迟触发 `.5`/`.6` 叙事事件（`FROM` 指向起事的殖民领）。`.5`/`.6` 选项内的 `FROM = { add_liberty_desire = ... }` 位于原版 `tooltip` 块，仅作预告，不重复结算。
- **调试入口、错误文案与存档**：
  - 调试命令协议支持 `demand_independence`（`execute_command`）；`legal_actions` 在 `war:<TAG>` 作用域始终给出 `declare_war` 的合法性（殖民领对宗主即独立宣战），并在本国作为攻方领袖处于殖民领独立战争时额外给出 `demand_independence` 及和约报价或战争分不足错误。
  - 独立条款非法返回 `peace.invalid_independence`，殖民领与宗主战时外交动作受限返回 `diplomacy.at_war`，均提供英文玩家文案（`command_errors_l_english.yml`）。
  - `SaveCodec` v18 保存 `War.capital_score_milli`、属国关系 `tariff_delta_permille`/`liberty_delta`、`ScriptState.country_flag_dates`、`DiplomacyRules` 的独立战争费用、守都分步长/上限与高独立倾向阈值字段，以及政府公开状态、进度余额、私有履历、每国私有机制台账、信仰、政策与议会状态，以及天朝和直属朝贡关系；v11..v14 新增字段均带 serde 默认值以兼容旧档，v12 经 `11→12` 迁移读入旧档并按开局内容重建政府种子、恢复零余额/余数，v13 经 `12→13` 迁移为每国补空机制台账并标记待恢复（旧档带 `government_mechanics` 字段则解码拒绝），v14 经 `13→14` 迁移为每国补规范空信仰状态并标记 `legacy_faith` 待恢复（旧档 JSON 带 `faith_resources` 字段含 `null` 则解码拒绝），v15 经 `14→15` 迁移为每国补规范空政策状态并标记 `legacy_policies` 待恢复（旧档 JSON 带 `policies` 字段含 `null` 则解码拒绝，旧档须恢复并重新捕获后方可再编码且不重放开局历史）；当前版本常量为 `SAVE_SCHEMA_VERSION = 18` / `PROTOCOL_VERSION = 18` / `RULES_VERSION = 17`。读档校验独立战争须配置合法独立条款、攻守双方为殖民领—宗主且守都分不超过上限，非独立战争的守都分必须为 0；属国关系独立倾向偏置绝对值不超过 100、名义关税落在 0–1000‰ 且非殖民领属国不得带关税偏置；`country_flag_dates` 的旗标须仍处于置位状态且日期不晚于存档日；政府、机制、信仰与政策状态校验见第 16、17、18、19 节与 [ARCHITECTURE.md](./ARCHITECTURE.md)，非法机制/信仰/政策状态分别返回 `save.invalid_mechanics` / `save.invalid_faith` / `save.invalid_policies`。
- **界面与清债**：激活 `colonisationpanel.gui` 进度与按钮、顶栏 `icon_settler`/`text_settlers`；属国页与地图已接入殖民领展示（本地化国名、染图、半拼旗与殖民区/关税，详见 [GUI与渲染现状及余项](./GUI与渲染现状及余项.md)）。[`eu4_colonial_window.gd`](../godot/scenes/game/binders/eu4_colonial_window.gd) 已清偿全部 6 处 UI 硬编码红线违例。

---

## 10. 外交吞并

- **可发起条件**：只能对本国附庸（`SubjectKind::Vassal`）发起，且目标未处于吞并中；属国自建立起须满 `INTEGRATE_VASSAL_MIN_YEARS`（原版默认 10 年，无建立日期视为满足）；属国对宗主的好感须不低于 190（100 分制，引擎默认 `annex_min_opinion = 190`）；属国独立倾向须低于 `DIPLOANNEX_LIBERTY_THRESHOLD`（原版默认 50）；宗主与属国均不处于任何战争；宗主须有空闲外交官槽位。命令为 `StartAnnexation` / `CancelAnnexation`，属国页与外交页均复用原版吞并入口。
- **总点数（按当前发展度重算）**：基础为属国当前拥有的陆地省份发展度合计，**剔除宗主已持有核心的省份**；每点发展度基准 **8 外交点**（`annex_dip_per_dev` 默认），再乘组合系数（千分比）。组合系数 = `(1000 + DiplomaticAnnexationCost) × (1000 − clamp(AdministrativeEfficiency, 0, 900)) × (1000 + AllPowerCost) / 1,000,000`（逐级整数取整，`DiplomaticAnnexationCost` 与 `AllPowerCost` 系数下限 100‰，行政效率最多抵减 90%），且不低于 `annex_min_cost_permille`（默认 100‰，即折后不低于原价 10%）。总价（以千分之一外交点计）= 有效发展度 × 8 × 组合系数（千分比），下限为 1 外交点；属国发展度、宗主已有核心或修正变化时，每月结算都会重算总价。
- **月度 DIP 速率与暂停**：每月按 **基础 2 + floor(外交声誉加成) + 同宗教 1（双方均有宗教且相同）+ 同文化组 1（主流文化相同或同文化组）** 计算月速率（下限 0）；实际支付取“月速率、当前可用 DIP、付清剩余所需点数”三者最小值，进度以千分点记账，扣至 0 为止，付满即完成。以下任一条件成立即暂停推进并保留已付进度，解除后自动恢复：宗主或属国处于战争；宗主或属国有军队正在战斗；属国独立倾向达到或超过阈值；属国未控制自身首都；宗主可用 DIP 不足以支付当月进度或月速率为 0。暂停期间若重算总价低于已付进度，总价保持不低于已付进度，保证存档往返一致。
- **取消、自动终止与恢复**：宗主可主动 `CancelAnnexation`，清除进度并把占用的外交官转入返程（15 天后归队）；属国灭亡、属国关系消失或属国类型改变（不再是附庸）时自动取消并释放外交官；属国若正在吞并其他国家，随属国一并取消并释放其外交官。重新发起从 0 进度开始。
- **完成继承**：吞并完成时，属国全部省份并入宗主并加入宗主核心；取消属国正在进行的造核、传教、转文化与招募队列，控制者由属国改为宗主（被第三方占领的省份保留占领状态）；每省本地自治度至少提高到 `AUTONOMY_AT_DIPLO_ANNEX`（原版默认 60%），并按新归属同步要塞状态；进行中的殖民地转归宗主、召回殖民者并结束原住民袭击；未在战斗中的属国陆军、将领、舰队（含货载陆军）转归宗主，若舰队护航任务与宗主既有任务在同一贸易节点冲突则取消该任务；属国的外交关系、同盟、军通、好感、宣称、包围网成员资格与外交官任务清理，正在改善与属国关系的外交官返程。宗主获得 `ANNEX_OR_INTEGRATE_PRESTIGE`（原版默认 +5）威望，并获得持续 **10 年**的 **−3 外交声誉**修正（`annexed_penalty_years = 10`、`annexed_dip_rep_penalty = -3`）。AI 在惩罚期内不会发起新的吞并；玩家仍可发起（好感、独立倾向等条件照常受修正影响）。`AnnexationStarted` / `AnnexationCancelled` / `AnnexationCompleted` 事件按当事方可见性广播。
- **AI 行为边界**：和平 AI 在非战争、无外交声誉惩罚、当前 DIP ≥ 200 时评估附庸吞并：从外交报价合法且可接受的附庸中选择独立倾向最低者发起；若唯一/可用外交官正用于改善与目标关系，则先召回再发起；属国建立满（最低建属年限 − 2 年）后若好感仍未达门槛，AI 会优先对其改善关系；已暂停的吞并不阻塞宗主在有空闲外交官时对另一附庸并行发起吞并。AI 不会对殖民领、联合统治或其他非附庸属国发起外交吞并。
- **存档与恢复**：v18 存档保存 `DiplomacyRules`（含独立战争费用、守都分与高独立倾向阈值）、进行中的吞并、外交官任务、外交声誉惩罚到期日、属国关系关税/独立倾向偏置、独立战争守都分、`country_flag_dates` 以及政府公开状态/进度余额/私有履历、每国私有机制台账、信仰、政策与议会状态，以及天朝和直属朝贡关系；v11..v14 新增字段带 serde 默认值兼容旧档，v12 经 `11→12` 迁移读入旧档并按开局内容重建政府种子、恢复零余额/余数，v13 经 `12→13` 迁移为每国补空机制台账并标记待恢复（旧档带 `government_mechanics` 字段则解码拒绝），v14 经 `13→14` 迁移为每国补规范空信仰状态并标记待恢复（旧档带 `faith_resources` 字段含 `null` 则解码拒绝），v15 经 `14→15` 迁移为每国补规范空政策状态并标记 `legacy_policies` 待恢复（旧档带 `policies` 字段则解码拒绝），当前版本常量为存档 v18 / 锁步协议 18 / 规则 17（`v1..v18` 迁移链）。读档时校验属国关系（合法宗主、关税偏置范围、独立倾向偏置与无循环）、附庸吞并条件、独立战争状态、政府状态、机制状态、信仰、政策、议会与天朝状态，非法状态拒绝载入（校验口径见 [ARCHITECTURE.md](./ARCHITECTURE.md)）。

---

## 11. 时代与专制主义

- **时代数据与推进**：数据驱动加载原版 4 个时代、30 条目标、44 项能力与过渡倒计时（`defines.lua`）；每月 `211 Ages` 节点推进辉煌点累计、目标达成追踪、时代过渡与黄金时代到期。宗教改革时代已切换为教廷动态宗教改革欲望（`reform_desire`）驱动衔接。
- **能力解锁与黄金时代**：支持消耗辉煌点解锁时代能力与开启持续 50 年的黄金时代；和平期 AI 按权重解锁时代能力并择机开启黄金时代。
- **专制主义闭环**：进入专制时代自动激活专制主义，支持严厉镇压、提升稳定度、降低自治度、强行推进等动作增减专制值，并真实接入行政效率（造核、割省）、全点数花费折扣、纪律与属国自由渴望修正消费。
- **界面与联机隐私**：完整直绑 `ages_view.gui`（时代面板）与 `countrygovernmentview.gui` 专制主义槽位，顶栏显示真实时代状态（无原版资产时均提供可交互备用界面）。联机按视野公开同步时代能力与黄金时代到期，辉煌点与目标达成仅发给本国席位及聚焦该国的旁观者。

---

## 12. 灾难

- **灾难数据与周期闭环**：完整支持 55 个原版灾难数据解析与月度酝酿、进度增减、爆发、月度随机事件、结束及叛军破国联动闭环（`408 Disasters` 节点）。
- **原版兼容与安全降级**：原版核心通用与大国经典灾难（如农民战争、内战、内部冲突、法国宗教战争、玫瑰战争、卡斯蒂利亚内战、宫廷与国家等）已原生跑通；依赖尚未实装子系统的专属灾难按三值脚本逻辑（`TriBool`）安全降级。
- **AI 自救与界面**：AI 在灾难酝酿进度达到 50% 或已爆发、且稳定度低于 `+1` 且行政点数足够时，优先提稳自救；完整直绑 `countrystabilityview.gui` 灾难子视图（无原版资产时提供可交互备用界面）与顶栏灾难警报。联机按视野公开同步已爆发灾难，酝酿中的灾难进度严格私密，仅发给本国席位及聚焦该国的旁观者。

---

## 13. 阶级、王领与特权

- **数据驱动与土地守恒**：数据驱动加载原版阶级定义、特权与议程（覆盖教士、贵族、市民三大通用阶级并支持可扩展阶级）。开局默认保留 **30%** 王领份额，剩余份额按各阶级权重分配，王领与所有阶级土地份额总和严格保持 **100%** 守恒；并随特权授予、王领互动与脚本土地份额变更严格保持 **100%** 守恒再平衡。
- **忠诚度与影响力**：每月 `212 Estates` 节点推进各阶级忠诚度向当前忠诚度均衡点回归；影响力按基础值、土地份额、特权与修正聚合计算，依据忠诚度与影响力划分三档加成档位并实时注入国家修正。
- **特权槽位与授/撤规则**：每个阶级最多可授予 **6 项**特权（`GrantEstatePrivilege`）；特权可提供修正、改变忠诚度均衡、影响力与最大专制主义上限；撤回特权（`RevokeEstatePrivilege`）要求该阶级当前忠诚度 **≥ 影响力**。
- **王领互动与阶级议程**：提供「出售王领」「召集阶级会议」「收回土地」3 项王领互动，各自独立维护 **60 个月**冷却期；低忠诚度下收回土地会触发阶级叛军起义；召集阶级会议生成议程提案，选定议程（`SelectEstateAgenda`）后追踪目标达成与过期结算，完成议程发放对应奖励与忠诚度加成。
- **AI 与界面/联机隐私**：和平期 AI 自动管理王领互动、议程选择与特权授撤；前端直绑 `countryestatesview.gui` 与 `estate_privileges.gui`（无原版资产时提供可交互备用界面）。联机仅本国席位及聚焦该国的旁观者可见完整王领、忠诚度、影响力、议程与冷却明细，已知外国仅公开已授予的阶级特权。

---

## 14. 神圣罗马帝国（HRE）

- **选举与皇帝传承**：维护选帝侯集合、选帝侯投票（`CastImperialVote`）与投票冷却期；君主死亡时按选帝侯得票重新选举皇帝，支持世袭制锁定（`inheritable`）与帝国解散（`DismantleHre`）。
- **帝国权威与双轨改革**：每月 `213 Hre` 节点结算帝国权威（`authority_milli`）增减（含自由市、选帝侯、内部和平、异端成员与 `ImperialAuthority` 修正等因子），支持颁布主线与分歧线双轨帝国改革（`EnactImperialReform`）。
- **成员、选侯与宗教同盟**：支持国家加入/退出帝国（`JoinHre` / `LeaveHre`）、省份加入/移出帝国（`SetProvinceInHre` / `AddAllProvincesToHre`）、皇帝授/撤选帝侯（`GrantElectorate` / `RevokeElectorate`）、自由市维护，以及宗教同盟（天主教同盟/新教同盟）与官方信仰/宗教和约状态。
- **界面与联机隐私**：前端直绑 `hre.gui`、`hre_vote.gui`、`menubar` 浮条入口（`f_button_2`）与 `provinceview` 帝国省份按钮（`hre_button`），无原版资产时提供 `UiSpec` 备用界面；联机按已知国过滤选帝侯、投票、自由市与宗教同盟成员，选帝侯投票冷却仅对本国席位及聚焦该国的旁观者可见。

---

## 15. 教廷与动态宗教改革欲望

- **教廷控制与影响力投资**：每月 `214 Papacy` 节点推进教廷影响力累计与枢机主教省份维护；天主教国家可消耗影响力投资教廷席位争夺控制者（`InvestPapalInfluence`），或购买赦罪券（`BuyIndulgence`）及触发 9 项教廷互动（按条件过滤，`TriggerPapalAction`）。
- **教廷控制者特权**：教廷控制者可颁布黄金诏书（`PickGoldenBull`）、对异教/异端发起十字军（`CallCrusade`）及对天主教国家施加或解除绝罚（`ExcommunicateRuler` / `LiftExcommunication`）。
- **动态宗教改革欲望与宗教改革时代**：累计全球宗教改革欲望（`reform_desire_milli` / `reform_desire_scale_permille`），达标后自动启用新教与改革宗并生成改革中心（`reformation_centers`）向周边省份传播宗教，同步驱动时代系统由大发现时代过渡至宗教改革时代。
- **界面与联机隐私**：前端直绑 `papacy.gui` 与 `menubar` 浮条入口（`f_button_1`），无原版资产时提供 `UiSpec` 备用界面；联机中绝罚对象与他国教廷投资额按已知国过滤，枢机省份与改革中心按已探索省份过滤，自身教廷影响力与赦罪券到期仅对本国席位及聚焦该国的旁观者可见。

---

## 16. 政府改革与政府等级

- **政体与改革声明**：读取 `common/governments`（政体基础项、`reform_levels` 层级与候选、`legacy_government` 旧制列表、`exclusive_reforms` 互斥组与配色）、`common/government_reforms`（图标、行为标志与许可、`fixed_rank`、`legacy_equivalent`、`potential`/`trigger`/条件载荷、修正、入退钩子、AI 权重、自定义属性与政体能力）、`common/government_ranks`（等级修正）与 `common/government_mechanics`（机制完整声明：`available` 资格门、资源、交互与修正窗口，详见第 17 节）；`pre_dharma_mapping` 将旧政体 ID 映射到现代政体并在首层落入兼容旧制项。当前 EU4 1.37.5 内容覆盖五类政体（君主、共和、神权、部落、原住民）。同一 ID 的改革或机制声明以后加载文件整份替换，不继承旧字段；缺引用、层级歧义、基础项带钩子、映射不完整、机制声明非法或重名等进入装配诊断。未知条件保持三值“未知”，不当作已满足。
- **基础项、旧制与费用**：基础改革（`basic_reform`）提供常驻能力与标志，不占改革槽位；旧制改革（`legacy_government`）在首层以兼容占位存在，与首槽互斥且不能手动直接选用，替换旧制占位的手动改选当前不支持（返回 `government.legacy_conversion_unsupported`）。手动选择规则：
  - 首层空位或任一已开放层的空位免费补选（`Select`，费用 0）；
  - 推进尚未开放的下一层按“基础费用 + 每多一层递增费用”收费（`Advance`，从第 2 层起；当前引擎默认第 2 层 100 点、第 3 层 140 点，此后每层加 40 点）；
  - 已占槽的同层改选按固定改选费用收费（`Replace`，默认 50 点）；
  - 以上费用与年基础进度从 `defines.lua` 的 `NGovernment`（`GOVERNMENT_REFORM_BASE_COST`、`GOVERNMENT_REFORM_COST_INCREASE`、`GOVERNMENT_REFORM_CHANGE_PROGRESS_COST`、`GOVERNMENT_REFORM_YEARLY_BASE_PROGRESS`）读取，内容未提供时使用上述引擎缺省值。这些是当前规则的实现口径，并非宣称与原版逐项数值等同或已经实机校准；生效的进度与费用参数纳入规则版本和内容指纹。
- **采用限制与可见性**：候选改革在 `potential` 确定为真时才对本国可见（当前已选项即使 `potential` 后续不再满足仍保留展示）；隐藏候选不返回条件、私有参数或名称。手动采用/推进还要求 `trigger` 确定通过（未知返回 `government.unknown_condition`）、前置层均已占用、不与已选其他层或旧制项处于同一互斥组、不被当前在位项的 `lock_level_when_selected` 锁定（`government.locked`）、候选项允许普通转换（`allow_normal_conversion`；候选项未声明时回退 `defaults_reform`，均未声明时允许）；否则返回对应稳定阻断码。手动提交仅限当前可游玩国家且必须是国家作用域，否则返回权限/作用域错误。
- **政府等级**：政体的基础等级来自历史记录（缺省时内容存在等级 2 则取 2，否则取 1）；有效等级从基础项到当前各层，按声明顺序取最后一个正的固定等级（`fixed_rank`）覆盖，其余情况沿用基础等级；等级修正在获得时计入国家修正，并在只读摘要中标注来源。
- **进度累计与月结**：每月 `215 Government` 节点（位于政治结算之后、神罗等后续月度节点之前）为本国推进一次改革进度。进度余额以千分点整数记账（`reform_progress_milli`，1 点 = 1000 千分点），月增量按以下分层计算：
  1. **自治归一基础**：`年基础进度 ÷ 12 × 1 ÷ (1 + 自治率)`。自治率取本国自有活跃陆地省份的有效自治度按发展度加权平均；这些省份总发展度为 0 时改用省份简单平均；无自有陆地省份时跳过当月结算（报价返回无陆地原因）。
  2. **增长率修正**：`ReformProgressGrowth`（千分比，换算系数不低于 0）只乘在自治归一基础上，不放大固定月增。
  3. **固定月增**：自有陆地省份建筑提供的 `MonthlyReformProgressBuilding` 之和，加上国家层 `MonthlyReformProgress` 固定值。
  4. **总月率修正**：`MonthlyReformProgressModifier`（千分比，换算系数不低于 0）最后统一作用于“增长率修正后的自治基础 + 固定月增”。

  计算使用精确有理数，年化净额只在年化处舍入一次至百万分点；月结把年化净额的 1/12 累加到进度余额，并以分母 `12,000` 的余数精确结转（`12 × 1000`，余数始终位于 `[0, 12000)` 并随档保存）。月净增量为负时照常从余额与余数中扣减，扣至 0 及以下时余额与余数清零（不出现负余额）；进度无上限；余数只在月结时结转，界面展示与报价预测不会提前消费余数。配置非法、余数越界或算术溢出会记录诊断并跳过相应结算，不会静默污染余额。报价中的“还需几个月/预计日期”复用同一余额、余数与年化净额推算，年化净额不大于 0 且余额不足时不给出预计日期。
- **动态修正与阶级资格**：当前政体的基础项、已选改革（含旧制项）与有效等级贡献国家修正，修正来源分别标注为 `GovernmentReform { id }`、`GovernmentRank { rank }` 与机制窗口的 `GovernmentPower { mechanic_id, power_id }`（见第 17 节）；DLC 闭包可判定的条件载荷直接计入，条件含运行期或未知门时界面只展示可静态确定部分并标注仍有条件效果未计入。采用、移除或跨政体切换时重算阶级资格：新满足资格的阶级建立初始槽位（忠诚 50%，土地份额 0）；失去资格的阶级把土地份额并入王领、清除其待处理议程并执行失效效果，若该阶级有活跃议程、持有带撤回钩子或含未支持失效效果的特权、或阶级土地份额不守恒，则拒绝本次改选/切换。变更结束后按最终上限收敛一次专制主义值。
- **历史与当前查询语义**：开局按 `history/countries` 文件顺序重放政体、等级与改革增删构造运行状态，只构建状态，不执行改革效果、不扣进度、不运行 AI；历史冲突/未知引用等记录诊断。正式政府内容下，`government` 与 `has_reform` 查询当前生效政体/选中项；`have_had_reform` 查询私有履历中的“曾经采用”（含已移除项与旧制项）；`has_reform_on_level` 查询指定层是否占用；`has_unlocked_government_reform` 查询永久许可；`government_reform_progress`（千分点）、`government_rank`、`reform_level` 读取同一运行态。未装配正式政府声明的旧夹具/旧档回退到 per-tag 静态展示映射，该映射仅作种子/兼容回退，不参与正式运行态与内容指纹。
- **脚本触发与五类写效果**：
  - 触发与条件：`government`（未知政体 ID 返回未知，经 `NOT` 也不会变成真）、`has_reform`、`have_had_reform`、`has_reform_on_level`、`has_government_mechanic`、`has_unlocked_government_reform`、`is_revolutionary`、`has_parliament`、`has_government_attribute`/`has_government_attribute_short_desc`、`has_disabled_estate`/`has_enabled_estate`/`has_unlocked_estate` 与指标 `government_reform_progress`/`government_rank`/`reform_level`。其中 `is_revolutionary` 与 `has_parliament` 只读取改革声明/条件中的 `revolutionary` 与 `has_parliament` 标志，普通议会资格还须满足第 20 节的条件；`has_government_mechanic` 仅在当前政体授予该能力、机制声明了 `available` 门且该门确定为真时为真（未授予能力为假，缺声明或未知条件返回未知）；机制的资源与交互规则见第 17 节。
  - `add_government_reform`：在当前层强制采用或替换（旧制项落入首层兼容占位；不扣进度、不经过手动报价的锁定/前置层门槛），仍校验互斥、钩子可执行、阶级安全与递归；`remove_government_reform`：移除已选或旧制项并保留“曾采用”履历，基础项不可移除；`change_government`：跨政体切换，按新政府声明保留能落入对应层或旧制位的已选项，失项按旧层从高到低执行移除钩子，旧/新基础项带任何钩子时拒绝切换；`change_government_reform_progress`：按有符号点数换算千分点增减，负值最多扣至 0，零变化不标脏；`unlock_government_reform`：幂等写入永久许可，不占槽、不扣费、不改变当前修正。效果中的 `tooltip`/`log` 不执行。
  - 与政府写入同事务的已知但未实现配套动作（如 `lose_reforms`、`adopt_reform_progress`、`set_government_rank` 等）会使整笔事务以 `government.unsupported_companion` 拒绝，不会静默跳过；机制资源写效果已实现（见第 17 节），钩子或候选中出现未支持语句/非法政府效果时分别拒绝为 `government.unsupported_effect`/`government.unsupported_base_reform`/`government.invalid_effect`。
  - **统一事务与顺序**：采用/替换、移除与跨政体切换都在统一暂存事务内执行，任一步失败整笔回滚（状态、已扣费用、事件、标志与变更日志均不落盘）。成功顺序为：旧项 `removed_effect` → 槽位/政体提交 → 阶级资格同步（含失效效果）→ 发出政府事件 → 新项 `effect` / 失项 `post_removed_effect` → 专制上限收敛与结构不变量复核；同一改革在移除钩子中递归移除自身或重复触发时返回 `government.recursion_cycle`。
- **命令、事件与 AI**：手动采用/替换的唯一命令是 `EnactGovernmentReform`，提交时携带与当前报价一致的 `expected_government`、`expected_current` 与 `expected_cost_milli`；报价过期返回 `government.quote_changed`，余额不足返回 `government.insufficient_progress`，已选/基础项返回 `government.already_selected`，校验通过后按报价一次性扣除进度并走同一事务。采用/移除/政体切换产生 `GovernmentReformChanged` 与 `GovernmentChanged` 事件（联机事件线编码 56/57）。和平 AI 在每月 1 日检查最早缺失层：仅考虑该层 `potential` 明确通过、已在前述报价中可负担且动作为采用或推进的候选（不替换已占槽）；按改革 `ai` 权重计算最终权重（权重为 0 或未知零分支保守跳过，同权按声明顺序），至多选一个提交锁定报价命令，并将候选、跳过原因与余额变化记入调试 trace/诊断。
- **界面、查询与联机隐私**：原版 `countryreformview.gui` 直绑改革窗，按层级展示候选、当前选中修正与说明、进度条和确认对话框；顶栏显示 `government_reforms_button` 与真实进度比例条，政府页显示五类政体图标帧与等级名；无原版资产时提供 `UiSpec` 备用窗，`expand_administration_button` 当前保持禁用并提示尚未支持，神权/原住民图标帧按五帧美术互补定位（尚未经原版实机核对）。只读 `GovernmentOverview`（完整层级/候选）与 `GovernmentSummary`（轻量摘要）仅对本国席位及聚焦该国的旁观者开放，联机经 `QueryCache` 异步刷新并以加载态代替伪造候选；玩家可见错误走原版英文词条优先、项目英文 `.yml`/`.po` 回退的结构化映射。联机中公开政体、基础等级与各层槽位按已知国同步（公开字段位 20，首次发现与重新发现均投影公开状态）；进度余额（私有字段位 3）与完整履历（私有列表位 30：曾采用/永久许可/已开放层/余数）仅发给本国席位及聚焦该国的旁观者，他国余额恒为 0 且履历不可见；失联或遗忘后清空并按重新发现重投影，换席重建视图且不跨视图重放事件；动态国家登记必须携带公开政府状态。存档 v18 保存上述公开状态、进度余额与私有履历，并另存每国私有机制台账、信仰、政策与议会状态，以及天朝和直属朝贡关系；旧档经 `11→12` 迁移后按开局内容重建政府种子、余额与余数归零，再经 `12→13` 迁移补空机制台账、经 `13→14` 迁移补规范空信仰状态，并经 `14→15` 迁移补规范空政策状态，严格校验见 [ARCHITECTURE.md](./ARCHITECTURE.md)；机制查询、交互与隐私见第 17 节，信仰资源见第 18 节，国家政策见第 19 节，普通议会见第 20 节，天朝见第 21 节。
- **未覆盖范围**：革命玩法、行政扩张按钮、通用等级修改命令、旧制占位的手动转换、未列出的政府配套脚本效果，以及原版逐项数值与自然长局校准尚未实现或不作保证；政府机制的支持面、阻断与未校准边界见第 17 节，信仰资源的支持面、阻断与未校准边界见第 18 节。

---

## 17. 国家机制（政府能力资源与交互）

### 17.1 声明、资格门与支持面

- **声明解析**：读取 `common/government_mechanics` 下的机制声明（`available` 资格门、`powers` 资源、`interactions` 交互、`alert_icon_gfx`/`alert_icon_index` 等显示字段）。同一 ID 的后声明整份覆盖前声明，不继承旧字段；非法结构、重名资源/交互、修正窗口非法、跨机制同名资源导致生成键歧义、`cost_type` 缺失或未指向本机制资源、改革引用缺失机制等记入装配诊断。当前 EU4 1.37.5 内容共解析 **30 个机制、37 个资源、67 个交互（64 个唯一动作 ID）**。
- **资格门**：机制必须同时满足「当前政体生效改革层（默认项、基础项、已选层与旧制项）通过直接或条件载荷授予该能力」且 `available` 门确定为真。缺少 `available` 声明或条件求值为未知时资格为未知（阻断）；未授予为假；资格实时按日期与人类席位求值，不缓存永久激活位。条件载荷按 DLC 与条件求值，未知条件保持三值“未知”。
- **支持性检查**：每个机制、资源与交互在声明层做纯读支持性检查，区分阻断项（声明/触发器/效果/费用/冷却/修正/事件）与非阻断报告项（显示、AI 权重、校准提示、数值覆盖缺口）。按首个阻断码分类：
  - **资源**：37 个中 18 个通过声明支持，19 个阻断——`UnverifiedSource` 15、`UnsupportedKey` 3、`UnsupportedTrigger` 1。
  - **交互**：67 个中 6 个通过声明支持，61 个阻断——`UnverifiedSource` 30、`UnsupportedTrigger` 17、`UnsupportedCost` 6、`UnsupportedKey` 4、`UnsupportedEffect` 2、`EmptyModifier` 2。
  - 阻断原因涵盖缺省冷却语义缺失、有类型无价格、未校准缩放、外部依赖/未接入来源、未支持触发器/效果/键与空修正等；`tribal_federation_mechanic` 的 `tribal_allegiance` 通过声明支持但带 `unverified_development_scaling` 校准阻断，其 3 项交互（与幕府机制 3 项）均以 `UnsupportedCost` 阻断。

**实际支持表摘要**

| 类别 | 支持的交互（6 项） | 支持的资源（18 项，按机制归组） |
| --- | --- | --- |
| 支持性检查通过 | `iqta_mechanic.lenient_taxation`、`mamluk_mechanic.promote_culture_in_government`、`perfectionism_mechanic.inward_focus` / `outward_focus` / `expansion_focus`、`russian_mechanic.RUSABIL_SUDEBNIK` | `cossacks_mechanic`（ADM/DIP/MIL 3 项）、`land_of_the_christian_sun_mechanic`（`christian_japan_1..3`）、`mamluk_mechanic`（ADM/DIP/MIL 3 项）、`russian_mechanic`（ADM/DIP/MIL 3 项）、`russian_rule_mechanic`（`russian_administrative_rule`、`russian_diplomatic_rule`）、`the_three_royal_fires_mechanic`（`adur_burzhen_mihr`、`adur_farnbag`、`adur_gushnasp`）、`tribal_federation_mechanic.tribal_allegiance`（带校准阻断，见下） |

> 说明：`tribal_allegiance` 在声明支持性检查中通过，但因发展度封顶缩放未校准，运行时月结、读写与费用结算仍按 `Unsupported` 阻断，其 3 项交互均被 `UnsupportedCost` 阻断；其余 61 个交互 / 19 个资源不可执行。

### 17.2 资源字段、单位与月结

- **单位与精度**：余额以千分点整数 `value_milli` 记账（1 点 = 1000 毫点），另存不足 1 毫点的微点余数 `remainder_micro`（绝对值 < 1000，与千分点商同号；零商允许正负余数；1 点 = 1,000,000 微点）。月增以微点/月计（1 点/月 = 1,000,000 微点），交互费用与 `has_government_power` 阈值以毫点计。资源声明 `min`（缺省 0）、`max`（必须声明）、`default`（缺省 0，须落在 `[min, max]`）、`base_monthly_growth`（缺省 0）、`monarch_power`（ADM/DIP/MIL）、`development_scaled_monthly_growth`（正系数，按 `NCountry.COUNTRY_DEVELOPMENT_SCALE` 折算）、`development_scaled_capped_monthly_growth` 与 `development_scale_cap`、`reset_on_new_ruler`、`increases_with_global`、`is_good`、`modifiers`（修正窗口）、`on_max_reached`/`on_min_reached` 端点效果、`gui`/`show_before_interactions`。缺省字段的“省略”与显式 0 在内容指纹中保持区分；默认三元组（声明初值、余数 0、未冻结）不写入稀疏台账。
- **月结顺序与月初快照**：每月 `215 Government` 节点先结算政府改革进度，再结算政府机制，随后才进入 `213 Hre` 等后续月度节点。只有拥有自有活跃陆地省份、非叛军、当前改革层实际引用该机制且资格确定为真的国家参与；每个国家的月增先基于同一个月初状态计算成计划，再统一应用写入（因此其它国家的当月月结计划不会看到这些写入；端点效果在整国计划安装后执行）。资格未知的机制跳过并记录诊断。
- **月增构成**：
  1. 基础月增：`base_monthly_growth`。
  2. 君主技能月增：按 `monarch_power` 选择君主 ADM/DIP/MIL 技能乘以换算系数；当前换算系数未校准（`RULER_MONTHLY_MICRO_PER_SKILL = None`），该项为 0 并显式报告 `ruler_unverified`，不猜测斜率、不读取库存。
  3. 发展度缩放月增：仅支持正系数 `development_scaled_monthly_growth`，按本国自有陆地总发展度与 `NCountry.COUNTRY_DEVELOPMENT_SCALE` 四舍五入到微点；负系数、带封顶的缩放与双极资源窗口属于未校准项，运行时按 `Unsupported` 阻断。
  4. 其它月增来源：生效定时国家修正、改革/等级条件载荷的 `power_values`、以及其它已授予且受支持机制的修正窗口 `power_values`（按当前余额计算窗口比例），来源逐条记录；`increases_with_global = no` 时这些来源被抑制并单独统计。
  5. 月增总和按声明 `[min, max]` 钳制到精确真值；余额无额外上限，声明上限即边界；冻结时月增不落地（`held_frozen`），既不触发端点也不写表。
- **增益修正**：资源可被 `monthly_<power>`（月增）与 `<power>_gain_modifier`（相对增益）引用；只有资源 ID 在最终机制表中全局唯一时才能解析这两个生成键。正向 `add_government_power` 按 `1 + 增益 / 1,000,000` 缩放一次并四舍五入到微点；增益为负，或负向写入同时存在非零增益时，均视为未校准组合，返回 `mechanic.uncalibrated_gain`，不猜测数值。
- **端点边沿**：资源真值从边界内部跨入 `max` 或 `min` 时触发 `on_max_reached` / `on_min_reached`；已停在边界继续停留或从边界返回内部不触发。月结、脚本写效果与交互扣费共用同一边沿判定；君主继位重置直接写回初值，不触发端点。含端点效果的月结批次在整国事务中执行，失败则回滚整国当月写入、端点副作用与事件，并记录 `mechanic.endpoint_failed` 诊断；端点递归回到同一边沿返回 `mechanic.cycle`。脚本或交互写端点同样受递归防环与整笔回滚保护。
- **冻结、设值与重置**：`Freeze` 置冻结标志（后续月增不落地，增/设/消费被拒绝），`Unfreeze` 解除；`set_government_power` 直接覆盖为钳制后的整毫点值并将余数清零，`add_government_power` 在精确真值上累加并保留微点余数；`Reset` 回到钳制后的声明初值、余数清零并保留冻结标志。
- **新君与 Pretender 继位重置**：君主自然驾崩（`204 Politics`）与 Pretender 叛军满足要求后继位时，对已授予、已支持且声明 `reset_on_new_ruler = yes` 的资源重置为钳制后的声明初值、余数归零；保留冻结与冷却，不触发端点，不消耗君主随机流（Pretender 新君技能仍用叛军随机流生成）。
- **开局历史**：`history/countries` 仅装配机制/改革效果实际引用的初始国家修正（按 DLC 与日期条件求值，永久/限时修正写入初始脚本修正表）；依赖 `ai = no` 等席位条件的 `add_government_power` 不会在开局自动执行，仅记入待补发集合 `history_requires_seat`（当前尚未接入自动补发）。

### 17.3 交互、事务与事件

- **交互声明**：`cost_type`（本机制内资源 ID）+ `cost`（毫点，须非负）、`cooldown_years`（必须声明；缺失阻断为 `mechanic.missing_cooldown_semantics`，0 表示无冷却）、`cooldown_token`（缺省用动作 ID）、`trigger`、`effect`、`ai_chance`/`gui`/`icon`/`center` 等。费用必须类型与金额成对声明，或声明免费动作；无声明费用的动作若效果含外部扣款（负向国库/点数/稳定/进度等）或负向资源写入，按 `mechanic.unsupported_cost` 阻断。多个机制的同名默认冷却动作在正年限下存在令牌歧义时阻断。
- **报价与锁定**：`quote_government_interaction` 同时服务查询、`legal_actions` 与提交，返回资格、支持性、阻断码、可负担性、冷却到期日、效果类别范围与锁定快照 `InteractionExpectation`（当前政体 ID、交互序号 `serial`、支付快照 `None` 或 `{power_id, cost_milli, balance_milli, remainder_micro}`、归一冷却令牌、尚未到期的 `ready_on`、`cooldown_years`）。触发器按扣款前状态求值，效果在扣款后执行；资格未授予、未知门、未支持、触发器不满足、冷却中、冻结或余额不足分别返回稳定阻断码，均不改状态。
- **命令提交**：`UseGovernmentInteraction`（`Command` 第 104 变体）只接受当前可游玩国家提交本国动作；`expected` 必须与当前报价逐字段一致（已过期的 `ready_on` 归一为 `None` 后比较），否则返回 `mechanic.stale_quote`。校验通过后按精确毫点扣费，写入共享冷却（正年限为 `date + years × 12 月`，同令牌跨动作共享；0 年不写冷却）并递增 `interaction_serial`（序号单调递增，阻止旧报价重放，即使余额变化后回到原值）。动作效果必须产生至少一项可观测变更（变更日志推进），否则返回 `mechanic.unsupported_effect`。整笔提交在克隆世界 + 暂存事件中执行，任一步失败整笔回滚费用、冷却、序号、效果、事件与随机流；扣费前递归预检效果树中的未支持效果、政府钩子可执行性、端点递归与缺定义。成功后发出 `GovernmentInteractionUsed { country, mechanic_id, interaction_id }`（`EventKind`/`EventType` 第 59 变体，联机事件线 58），只携带国家与动作名，不携带账本、费用或余额。日初 `105 TimedModifiers` 清理到期冷却；到期日当天即使尚未清理，报价也按 `date < ready_on` 视为可用。
- **脚本触发与效果**：
  - `has_government_power = { mechanic_type = ... power_type = ... value = N }`：比较精确真值是否 ≥ `N` 毫点；未授予为假，未知机制/资源、未支持或命中校准阻断为未知。
  - `government_power_frozen = { mechanic_type = ... power_type = ... }`：读取冻结标志，语义同上。
  - `local_autonomy_above_min = N`（省份作用域）：有效自治减去下限（首都为 0，非核心省取非核心下限）是否 ≥ N 毫点；仅陆地省有效，其它返回未知。
  - `add_government_power` / `set_government_power = { mechanic_type = ... power_type = ... value = N }`：严格对象解析，增/设走统一稀疏表、边界钳制与端点判定；`add_government_power` 的正增量按增益修正缩放一次，负增量与负增益按未校准阻断；冻结时拒绝增/设。
  - `freeze_government_power` / `unfreeze_government_power = { mechanic_type = ... power_type = ... }`：切换冻结标志。
  - `add_local_autonomy_no_authority_effect = N`（省份作用域）：仅自有非首都陆地省，静默调整原始自治值并钳制到 0–100%，不走手动自治的冷却、专制与叛乱惩罚。
  - 与政府写入同事务的未实现配套动作（`lose_reforms`、`adopt_reform_progress`、`set_government_rank` 等）仍使整笔事务以 `government.unsupported_companion` 拒绝；机制写入本身不再视为未支持伴随动作。

### 17.4 动态修正、静态链接与真实收益

- **动态修正窗口**：资源声明 `scaled_modifier` / `reverse_scaled_modifier` / `range_modifier` 等修正窗口（`start_value` 缺省 0、`end_value` 缺省 100 点、`extend_beyond_value`、`trigger`、`values`、`power_values`）。`scaled` 按 `(真值 - 起点) / (终点 - 起点)` 钳制到 0–1；`reverse_scaled` 取 `1 - 比例`；`range` 在区间内为 1、区间外不生效；缩放窗口在 `extend_beyond_value = no` 时超出区间不生效。窗口按当前余额计算，不修改余额，结果以 `ModifierSource::GovernmentPower { mechanic_id, power_id }` 进入统一修正聚合；窗口递归有栈防环，未授予机制或未支持/校准阻断的资源不参与。
- **真实消费方**：接入统一修正聚合后由真实玩法公式读取，例如缩放窗口对 `EmbracementCost` 的修正会改变拥抱思潮报价，交互附带的定时修正（如 `promote_culture_in_government_modifier` 的 `AllPowerCost`）会进入修正拆解并影响对应报价；不会只在查询里展示数值而不生效。
- **静态修正链接与生成键**：只装配被机制或改革效果引用的 `common/static_modifiers` 条目；同名修正跨目录冲突时标记歧义并阻断引用该修正的动作，已知但格式非法的键阻断，空修正阻断；未映射的普通修正键（如 `yearly_corruption`）只作为非阻断的数值覆盖缺口报告，不伪造数值。`monthly_<power>` 与 `<power>_gain_modifier` 生成键仅在资源 ID 全局唯一时解析；未接入来源目录中出现非零生成键时按 `UnverifiedSource` 阻断该资源。
- **定时与改革/等级来源**：事件修正、改革与等级声明可携带资源 `power_values`，按月增/增益来源计入资源月增分解；相关数值键纳入内容指纹的语义域，显示字段（图标、GUI 绑定、提示键、AI 权重等）不进入内容指纹。

### 17.5 未校准、阻断与暂缓边界

- **阻断与未校准**：其余 61 个交互 / 19 个资源按支持性缺口阻断，主要包括缺省冷却语义缺失、有类型无价格、未校准缩放、外部依赖/未接入来源、未支持触发器/效果/键与空修正；`tribal_federation_mechanic` 的 `tribal_allegiance` 通过声明支持但发展度封顶缩放未校准，运行时结算/读写阻断，其 3 项交互（与幕府 3 项）均按 `UnsupportedCost` 阻断。君主技能月增长未校准（`RULER_MONTHLY_MICRO_PER_SKILL = None`）；负向发展缩放、发展度封顶缩放与双极资源缩放窗口未校准并按 `Unsupported` 阻断；未映射修正键（如 `yearly_corruption`）只报告覆盖缺口，不伪造数值；未接入来源目录中的生成资源键按 `UnverifiedSource` 阻断；`history_requires_seat` 未自动补发；政府机制 AI 决策尚未启用（`ai_chance` 仅解析与报告，不驱动 AI）；原版机制条/交互模板 UI 暂缓，当前仅通过查询 RPC、调试协议与 MCP 操作；未在真实 EU4 引擎内执行数值校准，不宣称与原版数值逐项等价。

### 17.6 查询、MCP 操作与联机隐私

- **查询与 MCP**：`QueryRequest::GovernmentMechanics` 无目标国家参数，只返回当前玩家本国的机制、资源报价、交互报价与支持性缺口（观察焦点只读，`can_submit = false`；无焦点或未知焦点返回 `NoCountry`；`LedgerPolicy::Limited` 不削弱本国视图），`QueryCache` 以 `GOVERNMENT_MECHANICS | GOVERNMENT | MODIFIERS | SCRIPT` 为私有失效域并丢弃过期、异席、切席或重置后的迟到回复。调试协议 `query_state` 支持 `government_mechanics` 作用域（仅当前玩家、无参数）并在 `country` 报告附带仅本国的轻量资源摘要；`legal_actions` 在 `government_mechanics` 作用域（可选 `mechanic_id` 过滤）输出 `use_government_interaction` 动作、报价与 `can_submit`；`execute_command` 接受 `use_government_interaction` 并严格校验完整 `expected` 快照；观察者席位只读不可提交。MCP 仍为 13 工具，仅更新查询/合法动作/执行命令的工具描述，不新增工具或独立余额接口。
- **联机隐私与同步**：公开政府字段位于 `CountryPublicPatch` bits 0..20（bit 20 为公开政府）；机制私有台账位于 `CountryOwnPatch` bit 4（整行 `government_mechanics`），仅发给本国席位及聚焦该国的旁观者，他国余额/余数/冻结/冷却/序号裁剪为空；`ListPatch` bit 30 为私有 `own_government_history`；变更脏域新增 `GOVERNMENT_MECHANICS`（`DirtyDomains` 共 28 域，机制为 bit 23、信仰 `FAITH` 为 bit 24、政策 `POLICIES` 为 bit 25，议会 `PARLIAMENT` 为 bit 26，天朝 `CELESTIAL` 为 bit 27，见第 18.6、19.3、20、21 节）；机制 `Record` 使用内容字典中的机制/资源/动作/冷却令牌名与帧内动态符号编码，解码校验重复、计数边界、非法布尔与 `i16` 余数溢出，增量/恢复再由状态校验拒绝越界真值与非规范余数；事件 58 `GovernmentInteractionUsed` 仅发给对应本国与聚焦旁观者，不携带账本。遗忘清空私有台账，重新发现只投影公开状态，换席/切换焦点重建基线并清空待合批与事件环，Resume 不跨视图重放；慢客合批时机制整行按最新状态覆盖而非并集，事件按序追加且不同目标拒绝合并。
- **存档与严格校验**：机制台账自存档 v13 引入、v14 至 v18 继续随档保存，12→13 旧档迁移补空台账并标记待恢复（旧档带 `government_mechanics` 字段则解码拒绝），13→14 再补规范空信仰状态（旧档带 `faith_resources` 字段含 `null` 则解码拒绝），14→15 补规范空政策状态（旧档带 `policies` 字段则解码拒绝），旧档须恢复/重新捕获后方可再编码；新档严格校验未知机制/资源、空资源表、越界真值、非规范余数、冗余默认行、未知或无正年限来源的冷却令牌、过期或超出最大声明年限的冷却日期，以及信仰与政策状态（见第 18.5、19 节），非法机制/信仰/政策状态分别返回 `save.invalid_mechanics` / `save.invalid_faith` / `save.invalid_policies` 并拒绝载入。旧档 `history_requires_seat` 不自动补发。

---

## 18. 信仰与国家资源

### 18.1 四类资源、国教资格与声明数值

- **四类资源与 8 个国教**：信仰资源分 **虔诚（`piety`）**、**业力（`karma`）**、**和谐（`harmony`）**与**热忱（`fervor`）**，以微点整数定点记账（1 点 = 1,000,000 micro）。EU4 1.37.5 共解析 28 个宗教，其中 **8 个国教**可操作：`sunni`/`shiite`/`ibadi` 使用虔诚，`buddhism`/`vajrayana`/`mahayana` 使用业力，`confucianism` 使用和谐，`reformed` 使用热忱；其余 20 个非资源宗教只保持识别/阻断，不授予资源余额（无资源资格返回 `faith.inactive`，未知宗教返回 `faith.unknown_religion`，资源开关冲突或规则阻断返回 `faith.unsupported_rule`）。资格还要求国家可游玩、当前宗教已启用、资源开关无冲突且对应资源声明为受支持。
- **初值与边界（声明值，未与原版实机校准）**：虔诚默认 0、范围 `[-1,000,000, 1,000,000]` micro；业力默认 0、范围 `[-100,000,000, 100,000,000]` micro，±33,000,000 micro 为业力三档边界；和谐默认 50,000,000 micro、范围 `[0, 100,000,000]` micro；热忱默认 0、范围 `[0, 100,000,000]` micro。声明 `bounds_calibrated = false`，上下限与参数记录用于当前规则与内容指纹，不宣称与原版逐项等价。余额等于声明默认值时不写入存档行，读取时按当前国教与资源资格取默认值。
- **声明来源与审计**：读取 `common/religions`（宗教组、四资源开关与特殊特征）、`common/fervor`（8 个热忱焦点）、`common/static_modifiers`（9 个静态收入来源与 15 组被动段，`defender_of_faith`/`devotion` 同时属于两类，共 22 个静态段）与 `defines.lua`；8 类候补目录仅做结构/引用审计，不在首期消费。每个声明带支持性状态（`supported`/`partial`/`blocked`/`deferred`）与稳定缺口码（未知键、非法值、未支持触发器与效果、延后来源或阈值、延后 AI 等），阻断项限制对应宗教、收入、被动或焦点的读取与付费，非阻断报告项仅记录缺口。真实 1.37.5 内容解析 7 组、28 宗教、8 焦点，装配报告记录 8 类候补目录共 **149 项**与 6 条 AI 缺口（键均为 `trade_income_percentage`）。
- **固定收入键与修正来源**：新增 4 个真实消费的 `ModifierKey`：`MonthlyPiety`、`MonthlyKarma`、`YearlyHarmony`、`MonthlyFervorIncrease`（连同国家政策 8 个槽位/免费键，`ModifierKey` 共 **119** 变体）；新增 2 个 `ModifierSource`：`FaithResource { religion, kind, section }` 与 `FervorFocus { focus_id }`（连同国家政策来源 `Policy { policy_id }`，`ModifierSource` 共 **55** 变体）。

### 18.2 月结、精度、条件收入、被动修正与真实收益

- **月结位置与月初快照**：每月 `215 Government` 节点先结算政府改革进度，再结算政府机制，最后调用信仰月结，随后才进入 `213 Hre`（日结仍为编译期 **42** 节点）。月结前先清理失去全部自有陆地的可游玩国家：若其信仰状态非空，则递增修订号、清空余额与焦点，并按其原活跃焦点逐个发出 `eligibility_lost` 事件；再为拥有自有陆地、非叛军且当前宗教有资源或已存内容的可游玩国家按同一个月初状态生成计划，确认基础状态未变化且结果合法后统一安装。余额与焦点均无变化时不写状态行、不递增修订号；每次实际状态变化递增一次修订号。
- **收入构成与精度**：月收入全部以微点定点累加：静态收入段的 `base_values` 与已支持条件来源、外部收入键（`MonthlyPiety`/`MonthlyKarma`/`MonthlyFervorIncrease` 为月度固定微点；`YearlyHarmony` 与和谐全部收入按年率折算），再按当前余额加总并钳制到声明上下限（截断标记 `clipped`）。条件收入按当前状态对声明值加权并四舍五入到微点：正稳定度取 `max(stability, 0)`、负稳定度取 `min(stability, 0)`、威望按 `prestige_milli / 100,000`、宗教统一度按 `religious_unity_permille / 1,000`、和平在无战争时取 1、破产在破产期未结束时取 1；`defender_of_faith` 与 `devotion` 条件来源作为延后缺口不计入，被阻断的收入段返回 `faith.unsupported_rule`。
- **年率→月率前缀舍入**：和谐类年率收入先把年额累加为前缀，再按 `round_half_away_from_zero(prefix × 月份 / 12)` 计算当月累计值；每条来源的当月分摊等于加入该来源前后的两次前缀舍入之差，因此 12 个月的月分摊之和精确等于年度声明总额，不累计浮点误差。
- **被动修正与真实消费方**：正/负虔诚分别按当前真值占正/负上界的比例缩放 `positive_piety`/`negative_piety` 中已支持的修正（`Flat` 按微点缩放、`Permille` 按千分比缩放并 half-away-from-zero 舍入）；业力按真值与 ±33,000,000 micro 边界恰好选择 `karma_too_low`、`karma_too_high` 或 `karma_just_right` 单档（边界值进入 `just_right`）；高低和谐组不发放；部分支持组只使用已支持的修正键并披露未支持键。修正是真实生效值而非展示值：被动与焦点持续修正以统一 `ModifierSource` 进入修正聚合，实际影响贸易权重/贸易效率/商品产量、发展成本、全国叛乱、全阶级忠诚均衡、科技/理念/建造/稳定花费、外交声誉、纪律与拥抱思潮花费等真实消费方。
- **传教与和谐损失**：普通传教使省份改信传教国的国教时，若传教国当前资源为和谐，按该省发展度 × `HARMONY_LOSS_PER_DEV_CONVERTED`（声明值 1,000,000 micro/发展度）扣减和谐一次；非和谐国、未易主或宗教未实际改变时不扣。传教本身仍按第 3.2 节的进度、退款与占领暂停规则执行。

### 18.3 热忱焦点

- **焦点声明与支持面**：`common/fervor` 共声明 **8 个热忱焦点**：`fervor_trade`/`fervor_trade_buffed`、`fervor_stability`/`fervor_stability_buffed`、`fervor_war`/`fervor_war_buffed`、`fervor_diplomacy`/`fervor_diplomacy_buffed`，声明费用均为 **8,000,000 micro**（8 点）。贸易与稳定焦点及对应增强版本完整支持（各 3 条持续修正，真实影响贸易权重/效率/商品产量或发展成本/全国叛乱/全阶级忠诚均衡等）；战争焦点缺 `morale_damage`、外交焦点缺 `spy_action_cost_modifier`，连同各自增强版本阻断付费（不扣费、不部分生效，报价返回 `faith.unsupported_effect`）。增强版本使用内容声明的 `potential`/`trigger` 门槛（例如特定旗标），与普通版本共享同一报价与续费规则。
- **报价与预期快照**：`quote_fervor_focus` 同时服务只读查询、`legal_actions` 与命令提交，返回当前宗教、修订号、余额与范围、费用、此前是否生效、可负担性、阻断码与完整预期快照 `FervorExpectation { focus_id, active, religion, revision, balance_micro, cost_micro, previously_active }`。阻断码包括 `faith.inactive`（非热忱或无资格）、`faith.unknown_focus`、`faith.unsupported_rule`、`faith.unsupported_effect`、`faith.condition_failed`、`faith.unknown_condition`、`faith.insufficient`、`faith.already_set` 与 `faith.invalid_value`；只读与失败报价不改状态、不加修订号。
- **命令与生命周期**：`SetFervorFocus`（`Command` 第 **105** 个变体，现共 **111** 个）只允许当前可游玩国家操作本国，携带 `focus_id`、`active` 与完整 `expected` 快照；字段不一致或与当前报价快照不符返回 `faith.stale_quote`（旧报价重放即使余额回到原值也拒绝），其余阻断按报价返回。启用立即扣除声明费用（余额不足拒绝；恰好扣至 0 仍保持生效），取消不退费；每次成功启停递增修订号并发出 `FervorFocusChanged { country, focus_id, active, reason }`（`EventKind`/`EventType` 第 **60** 个变体、现共 **63** 个，联机事件线 **59**），`reason` 为 `manual`（手动启停）、`insufficient`（月结续费余额不足）、`eligibility_lost`（条件失效或失地）或 `converted`（异教改教）；事件不携带余额、费用或账本，只发给目标本国与聚焦该国的旁观者。
- **月结续费与自动停用**：月结先按当前 `potential` 与 `trigger` 重验所有活跃焦点，条件失效者逐个停止并按 `eligibility_lost` 发出事件，不自动换焦点；其余焦点把各自声明费用累加为当月续费总额。收入结算后的可用余额（已钳制）足额时一次性扣除全部续费、保留全部已合格焦点（同一月可同时续费多个兼容焦点）；不足时 **全部停止**、不扣任何续费、不保留部分焦点，并按 `insufficient` 为每个被停焦点发事件。取消焦点不退款，且取消后下月不再计入续费。
- **幂等、改教与失地**：重复启用已生效焦点或取消未生效焦点返回 `faith.already_set`；同教改教保留余额、焦点与修订号；异教改教立即清空余额与焦点（修订号递增一次），并对原活跃焦点发出 `converted`；国家失去全部自有陆地时同样清空并按 `eligibility_lost` 发事件，再获地时从默认值和空焦点开始。当前没有 AI 主动选择焦点的策略；AI 接管既有国家时沿用其焦点状态，并继续接受月结续费、条件失效停用与余额不足全停约束。

### 18.4 脚本触发、效果与跨系统生命周期

- **脚本触发器**：支持 `uses_piety`/`uses_karma`/`uses_harmony`/`uses_fervor`（当前国教是否授权该资源；资源资格不成立为假，规则缺失/开关冲突/阻断返回未知）、`has_active_fervor = no|yes|<focus_id>`（无资格或未知焦点返回未知）与数值比较 `piety`/`karma`/`harmony`/`fervor`（严格解析并换算到微点，按比较符读取当前真值；无资格或阻断返回未知）。三值逻辑遵循 `TriBool`，未知不当作假。
- **脚本效果**：支持 `add_piety`/`add_karma`/`add_harmony`/`add_fervor`（严格标量解析，换算为微点增量；按声明边界钳制，零变化不标脏，无资源资格或未支持规则拒绝）与 `change_religion`（合法目标可为已注册宗教字面 ID，或国家/省份/`event_target:`/`global_event_target:` 作用域引用；拒绝空值、包含空白/特殊字符/`:` 的非作用域令牌、`yes`/`no`/`true`/`false` 与未注册宗教；省份作用域仅限陆地省，改教同时清除该省进行中的传教进度并维护枢机）。已知但首期未实现的信仰效果（如 `add_active_fervor`、`change_personal_deity`、`update_fervor_effects`、教会力量/守护者/神祇/圣会/隔离主义/和谐进度等）在通用路径保留名称，在涉及信仰的决策、事件、`custom_gui`、任务与命令中作为阻断项或未支持伴随写整体拒绝。
- **预检、伴随写与 `Unknown` 保守**：涉及信仰词法的决策、事件、`custom_gui`、任务与命令先做纯读审计与预检：阻断触发器/效果、未知条件、跨国家条件批处理、未支持伴随写与非法作用域；线性信仰效果用只读模拟器验证“改教后再写资源”的资源种类与资格，复合控制流在候选世界试跑并丢弃全部副作用与随机进度。实际执行在克隆世界与暂存事件中进行，任一步失败整笔回滚状态、修订号、事件、标志与变更日志。事件选项必须同时通过选项效果与事件 `after` 的预检才合法；挂起事件在结算时重新求值合法选项，若已无可执行选项则移除事件并关闭、不执行 `after`；`debug_event` 亦先预检、失败回滚。
- **开局历史与改教生命周期**：新开局按 `history/countries` 的可证事实顺序回放 `religion`、在位者变化与 `add_piety`/`add_karma`/`add_harmony`/`add_fervor`（`revision = 0`，不发事件、不标脏）；依赖席位条件（如 `ai = no`）或未知条件的修正只记诊断不自动执行，重名文件冲突则整国不种子化，最终宗教不一致或不合格时回退空壳。改教统一经 `change_state_religion`：同教仅刷新派生状态并保留既有余额/焦点/修订号；异教清空余额与焦点、修订号递增一次、对原焦点发 `converted`、失效机制资格缓存并刷新相关修正。叛军改教走同一入口；`change_religion` 脚本效果、开局历史与叛军诉求为首期合法入口，暂不提供手动改教 UI/命令或新增宗教脉冲。
- **跨系统生命周期**：君主自然驾崩按 `PIETY_PERCENTAGE_AT_NEW_RULER` 缩放虔诚（声明值为 0，即清零到默认）、按 `KARMA_RESTORE_ON_RULER_DEATH` 将业力向零恢复最多 25,000,000 micro（不越过零）、并重验热忱焦点门；Pretender 篡位只重验焦点门，不视为自然死亡；和谐与热忱余额不因继位直接改变。传教完成按发展度扣和谐；殖民地建国、自动划转、和平割地、外交吞并与殖民领独立完成后均按最终领土清理失去全部陆地的国家；动态殖民地只继承宗主国教等公开属性，同帧不复制宗主私有信仰状态。信仰写入与政府改革/机制交互/事件/决议混合时共用契约预检、统一事务与整笔回滚；`FaithResource`/`FervorFocus` 与 `GovernmentPower` 等私有来源共同进入生效修正聚合。

### 18.5 支持面、阻断与未校准边界

- **实际支持面（8/28 宗教）**：可操作国教仅 `sunni`、`shiite`、`ibadi`（虔诚）、`buddhism`、`vajrayana`、`mahayana`（业力）、`confucianism`（和谐）、`reformed`（热忱）；其余 20 个非资源宗教保持识别/阻断，不授予余额。8 个热忱焦点中仅贸易与稳定及各自增强版本 4 个可用，战争与外交及增强版本阻断付费（缺 `morale_damage`/`spy_action_cost_modifier`）。静态收入 9 源中 7 个支持（`base_values`、正负稳定、威望、统一、和平、破产），`defender_of_faith`/`devotion` 延后；15 组被动中 `church_power`/`papal_influence`/`fervor` 与 6 个业力段支持，`positive_piety`/`negative_piety`/`defender_of_faith`/`devotion` 部分支持，`high_harmony`/`low_harmony` 延后（不发放高低和谐修正）。
- **候补目录（8 类 / 149 项，首期不接入）**：`church_aspects` 56、`personal_deities` 13、`defender_of_faith` 5、`holy_orders` 28、`fetishist_cults` 30、`isolationism` 5、`religious_reforms` 3、`religious_conversions` 9。真实内容审计 `missing_references = 0`；这些目录只记录结构与引用，不提供余额、焦点或交互。
- **AI 与 UI 边界**：AI 存在 6 条 `trade_income_percentage` 缺口（归贸易焦点与增强版本）；首期不启用主动焦点策略，AI 接管国家时仅沿用既有焦点并受月结续费、失效停用与余额不足全停约束。未提供原版宗教面板 UI（`countryreligionview.gui` 的机制条/交互模板、各宗教 `specific_window`、`personal_deity`、`fervor_specific_window`、`powers`、守护者/神祇/信条模板、`holy_orders_view` 等）、桥接层会话信仰读模型与 GDScript 信仰面板；当前信仰操作只通过查询 RPC、调试协议与 MCP 完成，不以占位控件冒充界面。宗教页既有的背景、主副教名称/图标、宗教统一度及传教士/传教操作继续可用。
- **未校准数值与投影偏差**：`bounds_calibrated = false`，未在原版 EU4 引擎内做月度数值对拍，不宣称与原版数值逐项等价。月结投影只基于当前可见状态与已知规则，真实收入示例出现 **2,500 micro/月**偏差（预测 2,897,000 vs 实际 2,894,500；双焦点预测 8,897,000 vs 实际 8,894,500），预测值不是权威结算，交易与停用判定以真实结算余额为准。真实事件证据覆盖 `confucian_events.19` 正反选项（选项 0 加和谐并限时封锁重触发、选项 1 减和谐并设置长周期旗标及触发条件真/假对照）与原创微世界自然派发/预检拒绝，未在真实 1444 引擎中长跑观察多十年自然概率触发。
- **存档与恢复**：v18 保存每国私有 `faith_resources` 与 `policies`；`v1..v13` 旧档经 `13→14` 迁移补规范空信仰状态（`revision = 0`、`balance = null`、`active_foci = []`）并标记 `legacy_faith` 待恢复，v14 及更早档再经 `14→15` 迁移补规范空政策状态（`revision = 0`、`active = {}`）并标记 `legacy_policies` 待恢复；早于各自引入版本的旧档 JSON 已带 `faith_resources` 或 `policies` 字段（含 `null`）则在解码阶段拒绝，旧档不重放开局历史且须完成读档恢复与重新捕获后方可再编码；新档严格校验国家资格、宗教启用、资源开关、余额种类与上下界、禁止冗余默认行、焦点合法性与当前条件门，以及政策声明/资格门/启用日/容量上限，非法状态分别返回 `save.invalid_faith` / `save.invalid_policies` 并整体拒绝载入。

### 18.6 查询、MCP 操作与联机隐私

- **只读查询 `FaithResources`**：`QueryRequest::FaithResources` 无目标国家参数，只返回当前玩家本国视图（`country`、`as_of`、`religion`、`status` ∈ `active/inactive/blocked`、`block`、`revision`、`read_only`、`can_submit`、`resource` 余额视图、`monthly` 与月结同源的当月分解/续费/预测、`focuses` 焦点声明行与报价、`gaps` 支持性缺口）。观察焦点只读（`read_only = true`、`can_submit = false`、`expected = None`），无焦点或未知焦点返回 `NoCountry`，无资源宗教按原因返回 `Inactive`/`Blocked`，`LedgerPolicy::Limited` 不削弱本国完整视图。`QueryCache` 以 `FAITH` 及影响月结、收益、条件与静态来源的相关域为失效域，并按席位 tick/epoch 丢弃过期、异席、切席或重置后的迟到回复。
- **调试协议与 MCP**：`query_state` 支持 `faith_resources` 作用域（仅当前玩家、无参数）并在 `country` 报告仅向当前玩家附带轻量信仰摘要（国教、资源种类、余额与焦点数；他国不带）；`legal_actions` 在 `faith_resources` 作用域（可选 `focus_id` 过滤）输出 `set_fervor_focus` 的启用/取消动作、报价、阻断码与完整 `expected`；`execute_command` 接受 `set_fervor_focus` 并严格校验国家只能为当前席位、字段同形与快照一致，观察焦点不可提交。`modifiers` 查询对非本人视角剔除 `FaithResource`/`FervorFocus`（以及 `GovernmentPower`/`Policy`）私有来源条目并重算合计、标记 `restricted`，不通过条目数量或合计暴露对方是否持有焦点或余额正负。MCP 仍为 **13 工具**，只更新上述工具描述，无新工具、无独立或任意写余额接口。
- **联机隐私与同步**：公开补丁 `CountryPublicPatch` bits `0..20` 保持不变，信仰资源不新增公开字段；私有整行 `faith_resources` 位于 `CountryOwnPatch` bit **5**，仅发给本国席位及聚焦该国的旁观者，他国裁剪为规范空壳（修订号 0、无余额、无焦点）。`ListPatch` bits 29/30 保持不变。慢客合批时信仰整行按最新状态整行覆盖（含清空与取消）而非合并旧焦点集合，焦点事件按序追加；不同目标席位拒绝合批，换席或切换旁观焦点时清空待合批与事件环并开启新基线，Resume 不跨视图重放旧席位的原事件环。遗忘国家时清空私有信仰行与事件授权，重新发现只投影公开状态；热基线重建同样先清空再按当前席位投影；动态殖民地同帧不复制宗主私有信仰行。受限总账不削弱本国查询，观察焦点只读且不可提交；受限 modifiers 按上文重投影。
- **联机编码与校验**：`WireDictionary` 始终包含全部声明宗教名与焦点名（含当前世界无状态者），`faith_resources` 以紧凑 `Record` 编码修订号（u64 varint）、余额种类标签 0–4 与有符号微点余额、焦点集合（字典名或帧内动态符号，严格升序且去重）；解码拒绝非法种类标签、越界计数、重复/乱序焦点、截断或尾随字节；增量/恢复再按严格状态校验拒绝越界余额、冗余默认行、非法焦点、修订号回退或同修订号改内容、改教后仍带内容或修订号未递增、基线缺少本国信仰行、错投事件 59 或他国私有行。事件 59 `FervorFocusChanged` 仅发给目标本国及聚焦该国的旁观者，只含国家、焦点 ID、启用与否与原因码，不含余额/费用/账本；握手 `Versions` 为 `transport = 4`、`protocol = 16`、`rules = 15`、`rng = 1`、`schema = 16`，旧组合被拒绝。
- **探针与测试基线**：专用服 `probe` 的 `faith` 子项在 V2 校验声明审计、真实 DLC 栈（67 个实际 DLC 层、134 个启用 DLC，必需 Mandate of Heaven/Common Sense/Wealth of Nations/Cradle of Civilization）与无 DLC 对照、真实开局/后期样本、开局历史种子、`confucian_events.19` 正反选项与条件求值、原创微世界自然派发/拒绝、焦点交易与月结、被动边界及隐私（`checks = 29`、`leaks = 0`，含 7 种席位基线、6 种增量投影、换席/遗忘/重发现/坏包恢复、受限总账、观察焦点只读、受限 modifiers 重投影、动态殖民地不复制宗主私有行）；V3 追加 365 天双席位双焦点带宽子项，普通日均 ≤ 2,500 B/day、月首峰值 ≤ 15,000 B、热基线 ≤ 250,000 B、8 客户端等效带宽 < 1.5 Mbps、查询 ≤ 65,536 B、重型启动基线 ≤ 250,000 B、私有载荷差 > 0，并校验 3 次开关、事件 59 包/事件 ≥ 3、含信仰月包 ≥ 10 与纯信仰月增量 > 0；另有真实 MCP 进程完整链覆盖查询、合法动作与 `set_fervor_focus` 提交。低负载批次实测外层 230.98 B/7,506 B/46,169 B/0.681 Mbps、信仰子项 123.39 B/7,843 B/42,811 B/0.666 Mbps，仅代表该批次而非永久保证，V3 耗时随机器负载波动且阈值未放宽，V1 慢客 60 秒截止在本机低负载约 52 秒完成（余量约 8 秒）。国家政策探针与测试见第 19 节。

---

## 19. 国家政策

### 19.1 政策声明、三系、双理念门与支持面

- **声明与分类**：解析 `common/policies` 下政策声明，真实 1.37.5 内容（无 DLC 与全 DLC 栈规则一致）共 **203 条唯一政策声明**，按 `monarch_power` 分为 ADM 67、DIP 71、MIL 65。同一 ID 后加载声明整份覆盖先声明且不继承旧字段；被覆盖的损坏声明不会回退到旧版本。每条政策由 `monarch_power`、`potential`（可见性门）、`allow`（理念完成门）、修正项、可选 `effect`/`removed_effect` 钩子与 `ai_will_do` 构成。
- **双理念门**：`potential` 常用 `has_idea_group`（已选该理念组），`allow` 常用 `full_idea_group`（该理念组全部理念购满）；真实内容两项各 **406** 对引用。门条件按三值逻辑求值，未知门阻断购买/保留并使对应政策不进入可执行面；政策修改不改变理念组既有的选择/购买规则。
- **静态参数（项目默认模型，未与原版实机逐项校准）**：从 `common/defines.lua` 的 `NCountry` 段读取六项政策参数：`BASE_POSSIBLE_POLICIES = 3`（每系基础槽位）、`BASE_FREE_POLICIES = 1`（每系基础免费位；缺失时回退 `FREE_POLICIES_PER_CATEGORY = 1`，两者均有值优先前者）、`FREE_POLICIES_PER_CATEGORY = 1`、`MAX_ACTIVE_POLICIES = 5`（三系合计总上限）、`POLICY_COST = 1`（每项付费政策每月 1 点对应系君主点数）、`MINIMUM_POLICY_TIME = 10` 年（最短在任锁期，最早撤销日 = 启用日 + 120 个月）。参数缺失/非法会以 `policy.missing_parameter`/`policy.invalid_parameter` 阻断对应报价和月结；容量、费用、首月预付、免费优先、欠费与税序等项目模型项标注为未校准/未验证（`bounds_calibrated = false`），不宣称与原版数值逐项等价。
- **槽位与免费来源**：每系可用槽位 = `BASE_POSSIBLE_POLICIES + possible_policy + possible_<系>_policy`（下限 0）；每系免费位 = `BASE_FREE_POLICIES + free_policy + free_<系>_policy`（钳制在 `[0, 槽位上限]`）。八个修正键即 `possible_policy`、`possible_adm_policy`、`possible_dip_policy`、`possible_mil_policy`、`free_policy`、`free_adm_policy`、`free_dip_policy`、`free_mil_policy`，均为 `Flat` 整数；当前真实内容中理念/国家理念/传统、政府改革与事件修正（含限时修正）可提供容量，容量变化会即时重算并可在事务后触发超额清理。声明装配另审计 `common/ideas`、`common/government_reforms`、`common/event_modifiers`（已接线）与 `common/custom_ideas`、`common/church_aspects`、`common/great_projects`、`common/ages`、`common/technologies`、`common/static_modifiers`、`common/policies`（仅报告缺口）共 10 类目录；真实内容共 58 条槽位来源引用（48 已接线 / 10 未接线按缺口报告）。
- **首期支持面（8/203 可操作）**：真实 203 条政策按首个阻断原因归类为：首批可操作 8 条（ADM 3、DIP 2、MIL 3）；条件组缺失 96 条（ADM 33 / DIP 35 / MIL 28）；未映射修正键 59 条（ADM 17 / DIP 15 / MIL 27）；超出首批 40 条（ADM 14 / DIP 19 / MIL 7）；未解析 0 条。阻断项保留具名诊断（`policy.*` 缺口码，含 `policy.unsupported_modifier`、`policy.missing_consumer`、`policy.missing_reference`、`policy.unknown_gate` 与 `policy.unverified_model` 等），不执行部分收益，也不进入可选/可保留集合。真实内容另有 3 条声明缺 `effect`/`removed_effect` 钩子（`indigenous_development_act`、`mercenary_registration_act`、`native_emissaries_act`），200 条为空钩子；含非空钩子的政策声明不进入可执行集。`mandatory_service` 等 5 处 `has_active_policy` 引用（PirateEvents、MercenaryEvents 与脚本触发器）因该政策不支持而保持阻断/`Unknown`。AI `ai_will_do` 共报告 **53** 条权重缺口（仅报告，不阻断政策支持面），AI 不主动启用或取消政策。当前内容**仅 8/203 条政策可操作**，其余 195 条保持阻断。

**八条原型政策（首批真实收益，项目默认模型）**：

| 政策 | 系 | 声明修正（原键 → 消费键 / 值） | 首期真实收益（项目默认数值模型） |
| --- | --- | --- | --- |
| `the_royal_commission_act` | ADM | `advisor_cost` −20%，`yearly_corruption` −0.15 | 调低顾问聘费与月薪，并计入年腐败变化 |
| `the_dissolution_act` | ADM | `global_tax_modifier` → `global_tax_modifier` +150‰；`global_autonomy` → `global_autonomy` −0.05 | 税收与月结自治：真实 1618/FRA 月预算税 28.355 → 31.64250；真实月结自治差 50 毫（−0.05） |
| `the_statute_of_monopolies` | ADM | `production_efficiency` → `production_efficiency` +100‰；`trade_efficiency` → `trade_efficiency` +100‰ | 生产与贸易：月预算生产 15.081 → 16.33775、贸易 15.733 → 16.944 |
| `cloth_quality_edict` | DIP | `trade_efficiency` → `trade_efficiency` +150‰ | 贸易：月预算与真实贸易投影收入 15.733 → 17.549 |
| `production_quota_act` | DIP | `global_trade_goods_size_modifier` → `goods_produced_modifier` +150‰ | 商品产出与贸易货值：商品省产出与货值 ×1.15，省年生产 0.720 → 0.828 |
| `horse_artillery` | MIL | `artillery_power` → `artillery_power` +100‰ | 炮兵：真实 5 日战斗对照敌损 319 → 322 |
| `modern_firearm_techniques` | MIL | `infantry_power` → `infantry_power` +150‰ | 步兵：同战斗对照敌损 319 → 354 |
| `weapon_quality_standards` | MIL | `discipline` → `discipline` +50‰ | 纪律：同战斗对照敌损 319 → 329 |

> 上述数值来自真实 1618 场景与项目当前默认规则模型，仅说明政策修正确实进入既有税收、自治、生产、贸易、商品产出与战斗消费方；未在原版 EU4 引擎内逐项实机校准，不构成与原版公式逐项相等的承诺。387 条政策修正中，219 条已映射，其中 41 条有政策消费者，178 条已映射但缺少政策消费者，另有 168 条（112 个去重键）未映射。例如 `the_licensing_of_the_press_act` 的 `meritocracy` 识别为每年增加 0.5 贤能，但没有政策消费者，且缺少 `aristocracy_ideas`，因此该政策不可执行，贤能月账不会计入这项收入。

### 19.2 容量、报价、`SetPolicy` 与月结维护

- **状态与私有行**：每国私有 `policies` 行保存修订号 `revision` 与活跃政策集合（各含启用日 `started_on`）；规范空壳为 `revision = 0, active = {}`。政策不新增公开国家字段；任何成功启停/清理导致状态变化时修订号递增一次，仅月结扣费不改集合时不递增修订号，但会标脏 `MONARCH_PWR`；政策状态变化标脏 `POLICIES` 及本次生效修正/月结依赖域。
- **报价与预期快照**：`quote_policy` 是唯一报价源，同时服务只读查询、`legal_actions` 与 `SetPolicy` 提交，返回当前容量、三系用量/免费位/付费位/月费、当前池余额与完整 `PolicyExpectation` 快照（目标国、政策、启停方向、日期、修订号、系别、原启用日、系槽位/免费位/已用、总上限/总使用、扣费前余额、首期扣费 `charge_now`、启用后月费 `monthly_after`、最早撤销日）。启用动作先校验双门与容量（`policy.not_visible`、`policy.ideas_incomplete`、`policy.unknown`、`policy.no_slot`、`policy.total_limit`），再按“新增后当月应付月费 − 新增前当月应付月费”计算首期扣费：占用新增免费位时为 0，占用付费位时为 `POLICY_COST`（默认 1）；余额不足返回 `policy.insufficient`。停用动作校验已激活（`policy.not_active`）与 10 年锁期（早于最早撤销日返回 `policy.locked`）。
- **`SetPolicy` 与原子提交**：`SetPolicy` 只接受当前可游玩国家提交本国政策，载荷包含 `policy_id`、`active` 与完整 `expected`。`expected` 必须与当前报价快照逐字段一致，字段篡改、目标不符或已过期（包括重复提交同一报价）返回 `policy.stale_quote`；未知/不支持/隐藏/未满足理念门/无槽位/总限已满/锁期/无余额等分别返回对应 `policy.*` 稳定码。提交在整笔事务中完成并校验最终状态，失败回滚状态、点数、事件与日志；成功时抛出 `PolicyChanged { country, policy_id, active, reason }`（`EventKind`/`EventType` 第 **61** 变体，联机 wire **60**），`reason` 为 `manual`、`insufficient`、`ineligible` 或 `capacity_lost`。启用立即扣首期费用，取消不退款；已激活重复启用或未激活取消分别返回 `policy.already_active`/`policy.not_active`。
- **月初续费与余额不足早停**：每月 1 日由 `105 TimedModifiers` 在清理到期定时修正（以及失格/容量缩减复核）之后执行政策维护，位于 `204 Politics` 君主点数月收入入账之前，不新增日结节点。先按 `started_on` 升序、同日按政策 ID 升序排列每系活跃项：最前面的在役项占用该系免费位并形成**免费前缀**（始终保留、不扣费）；其余为付费项，按同序逐个从该系当前君主点数余额扣除 `POLICY_COST`（ADM/DIP/MIL 三系分别从各自池扣除，互不挪用；不享受理念/全点数折扣）。余额在某一付费项处不足时**早停**：保留免费前缀与已负担的前序付费项，停止该项及更晚的付费项，并逐个发出 `PolicyChanged { active: false, reason: insufficient }`；不产生部分扣费、不为这些项目补扣未来费用。续费后 `204 Politics` 按通常收入规则向点数池入账并受池上限封顶；`monthly_monarch_power` 预测扣除当月计划政策费用一次。真实 1618/FRA 样本中余额不足时付费的 `the_statute_of_monopolies` 在 6 月 1 日自动停用（`insufficient`），免费保留的 `the_dissolution_act` 继续生效。免费项不产生月费，取消或月度停用均不退款。
- **失格、容量缩减与跨系统资格复核**：政策资格与容量是实时状态。每系槽位上限缩减时按 `(started_on, id)` 保留最早项、其余记 `capacity_lost`；总上限缩减时同样保留最早项；双门不再满足（如失去已购满理念组）、国家不可游玩/失去全部陆地时记 `ineligible`。所有清理均发起 `PolicyChanged { active: false, reason }`、递增修订号并清空对应修正，不收取费用。清理入口覆盖：国家命令与脚本事务提交后对活跃项统一复核、定时修正到期、政府改革/事件修正等改变容量的路径、外交吞并/和平割地/殖民地建国与划转/殖民领独立完成后的失地检查、每月月初维护。发起国或目标非可游玩国家、未知政策、未支持政策或容量/日期溢出返回稳定 `policy.*` 阻断；政策状态损坏时跳过月结并记录诊断，不静默污染修正或余额。

### 19.3 脚本触发、预检、查询与联机隐私

- **`has_active_policy` 三值触发**：语法 `has_active_policy = <policy_id>`。仅当目标政策存在、声明可执行且国家为当前作用域国家时，已激活返回真、未激活返回假；未知政策 ID、已知但被阻断/不支持的声明（如 `mandatory_service`）、不可执行声明或非国家作用域（省份等）返回**未知**。三值逻辑下 `NOT = { has_active_policy = ... }` 不把未知翻成真；`potential`/`allow` 门中的 `has_active_policy` 属于未验证模型依赖，使该政策声明保持阻断而不是猜测结果。
- **静态审计与预检回滚**：凡涉及政策词法的决策、事件、事件选项、`after`、挂起/延迟事件预检与脚本任务，先对整棵触发/效果树做纯读静态审计：`has_active_policy` 引用未知、被阻断或位于错误作用域，或同一棵树内出现未知/未支持伴随键，均返回 `policy.unknown`/`policy.unsupported`；纯读审计失败时整笔不执行、不写状态、不扣费、不产生事件。通过审计的效果在候选世界试跑，再与事件 `after` 共同预检；实际执行在克隆世界与暂存事件中进行，任一步失败整笔回滚状态、点数、修正、事件、标志与变更日志。事件选项必须同时通过选项效果与 `after` 预检才可用；挂起事件在结算时重新求值合法选项，若已无可执行选项则移除并关闭且不执行 `after`；`debug_event` 同样先预检并在失败时回滚。真实内容中引用 `has_active_policy` 的 5 处事件/触发器（均指向 `mandatory_service`）保持阻断，不自然派发；不相关事件不受影响。
- **只读查询 `Policies` 与调试/MCP**：`QueryRequest::Policies` 无参数，仅返回当前玩家本国视图（`country`、`as_of`、`revision`、`status`、`block`、`read_only`、`can_submit`、`capacity`、`monthly` 预算/计划停止项、`policies` 可见项与启停报价、`catalog` 支持面摘要）；观察焦点只读（`read_only = true`、`can_submit = false`、`expected = None`），无焦点或未知焦点返回 `NoCountry`，`LedgerPolicy::Limited` 不削弱本国视图；默认列出可见或已激活项，调试按 `policy_id` 过滤可逐项查看。`QueryCache` 以 `POLICIES | SCRIPT | MODIFIERS | GOVERNMENT | MONARCH_PWR | TRADE | DIPLOMACY | AGES | GOVERNMENT_MECHANICS | FAITH | TREASURY | MILITARY | PROVINCE_ECO | CLOCK` 为失效域，并丢弃过期修订、旧 tick/epoch、异席、切席与 reset 后的迟到回复。调试协议 `query_state` 支持 `policies` 作用域并在 `country` 报告仅向当前玩家附带轻量政策摘要（修订、活跃数、总量/上限、月费、下次扣费与计划停止数）；`legal_actions` 在 `policies` 作用域（可选 `policy_id` 过滤）输出 `set_policy` 启停动作、报价、阻断码与完整 `expected`；`execute_command` 接受 `set_policy` 并严格校验字段与快照，观察席位不可提交。`modifiers` 查询对非本人视角剔除 `Policy` 私有来源条目并重算合计、标记 `restricted`。MCP 仍为 **13 工具**，仅更新上述描述，无新工具或任意写余额接口。原版政策 UI 暂缓：`eu4_decisions_view.gd` 继续裁剪决议页的 `policies_window`、`new_policy_window`、`decision_checkbox` 子控件，`countrydecisionsview.gui` 的原版政策窗口/选择窗/checkbox 尚未恢复，当前只提供 Rust 查询、调试与 MCP 操作。
- **联机隐私与同步**：公开补丁 `CountryPublicPatch` bits `0..20` 不变；政策私有整行位于 `CountryOwnPatch` bit **6**（仅发给本国席位及聚焦该国的旁观者；他国裁剪为规范空壳 `revision = 0, active = {}`；`ListPatch` bits 29/30 保持不变，`DirtyDomains` bit 25 为 `POLICIES`）。`WireDictionary` 收录全部已声明与被禁用政策 ID（含当前世界无状态者）。政策状态以紧凑 `Record` 编码：修订号规范 varint、活跃项数量、逐项字典政策名与启用日；解码拒绝非规范 varint、越界计数、重复/乱序政策 ID、未知字典目标、非法/截断/尾随字节。基线必须携带本国政策行；增量与恢复按严格状态校验拒绝修订号回退、同修订号改内容、未知/不支持/不可执行政策、未满足当前双门、启用日晚于存档日、非可游玩国家持有政策行或容量超限；错投事件 60、他国私有政策行或非本国事件一律拒绝。慢客合批时政策整行按最新状态整行覆盖（含清空与取消，不合并旧集合或旧启用日），事件 60 按序追加且不同目标拒绝合并；换席或切换旁观焦点清空待合批与事件环并开启新基线，Resume 不跨视图重放旧事件；遗忘国家清空私有政策行与事件授权，重新发现只重投影公开状态；热基线重建先清空再按当前席位投影；动态殖民地只继承公开属性，同帧不复制宗主私有政策行。受限总账不削弱本国政策视图，观察焦点只读且不可提交。
- **存档 v15、迁移与严格校验**：存档 v15（`POLICY_SCHEMA_VERSION = 15`）新增每国私有 `policies` 行（`revision` 与按政策 ID 排序的 `active` 启用日映射）；规范空壳为 `revision = 0, active = {}`。`v1..v14` 旧档经 `14→15` 迁移为每国补入规范空壳并标记 `legacy_policies` 待恢复；旧档 JSON 若在迁移前已带 `policies` 字段（含 `null`）在解码阶段直接拒绝；旧档不重放开局历史，读档恢复只接受全部国家为规范空壳（否则返回 `save.invalid_policies`），且必须完成恢复与重新捕获后才能再次编码。v15 新档恢复逐国校验：活跃项非空时须可游玩、修订号非 0；每项须为已知且可执行声明、当前双门确定通过、启用日不晚于存档日且可再经过 10 年锁期计算；每系用量不超过槽位上限且总用量不超过总上限；任一非法状态返回 `save.invalid_policies` 并整体拒绝载入（失败不修改原世界）。旧档恢复的政府重建、机制空台账、空信仰壳与政策空壳按 `11→12→13→14→15` 顺序补齐，互不重放历史。存档恢复同时接受实时可保留的旧士气（见 [ARCHITECTURE.md](./ARCHITECTURE.md)），不影响政策校验。
- **探针与测试基线**：专用服 `probe` 的 `policies` 子项在 V2 校验真实 DLC 栈（67 个实际 DLC 层、134 个启用 DLC）与无 DLC 基础栈的 203 条声明审计、8 条原型、双门/事件/槽位引用、真实开局与后期样本、门槛链与 `SetPolicy` 真实命令、交易/月结/余额不足停用/最早撤销/容量缩减/失格清理、8 条原型真实收益消费、脚本三值/自然派发与阻断、v14→v15 迁移及隐私（`checks = 32`、`leaks = 0`，覆盖 7 种席位基线、增量/错投拒绝、换席/遗忘/重发现/坏包恢复、观察焦点只读、受限总账、`modifiers` 重投影、动态殖民地不复制私有行）；V3 追加 365 天真实 1618 世界政策带宽子项（2 次基线、3 次真实启停、3 次月首政策补丁、事件 60 包/事件 ≥ 3、月结续费校验 ≥ 8 且全部保留、查询 ≤ 65,536 B、普通日均 ≤ 2,500 B/day、月首峰值 ≤ 15,000 B、热基线 ≤ 250,000 B、8 客户端等效带宽 < 1.5 Mbps、重型启动基线 ≤ 250,000 B 且私有载荷差 > 0，阈值均未放宽）。该批次实测 `policies` 子项：日均 122.147 B、月首峰值 9,041 B、热基线 46,822 B、8 客户端等效 0.7014 Mbps、查询最大 2,068 B、事件 60 为 3 包/3 事件、续费 9/9；这些数字仅代表该批次而非永久保证，V3 耗时随机器负载波动。另有真实 MCP 进程完整链覆盖查询、合法动作与 `set_policy` 提交（13 工具不变），以及真实 20 年存档恢复与续跑（政策月结与启停订单）验证。

### 19.4 限制、未实现与设计排除

- **仅 8/203 可操作**：其余 195 条按条件组缺失、未映射/缺消费修正键、超出首批等保持阻断；不执行部分收益、不伪造数值。`mandatory_service` 及 3 条缺钩子声明、5 处引用保持阻断/`Unknown`。
- **数值模型未校准**：当前容量/免费池/总限/月费/锁期/首期扣费/月结顺序与清理规则为首期项目默认模型，`bounds_calibrated = false`，未与原版实机逐项对拍；真实内容样本只证明修正链接与消费，不宣称为原版公式或逐项等价。
- **AI 与 UI 暂缓**：AI 不主动启用或取消政策（53 条 `ai_will_do` 缺口仅报告）；原版 `countrydecisionsview.gui` 政策子窗/选择窗/checkbox 与 `eu4_decisions_view.gd` 对应裁剪保持暂缓，未接入桥接读模型或 GDScript 政策面板，当前仅 Rust 查询、调试协议与 MCP 操作。
- **其他系统**：普通议会的选题和让步独立于政策槽位。贸易节点政策、殖民地指令与殖民政策等其他子系统按设计不混入国家政策；真实事件入口、财务收益与原创微世界分别验证，未在真实 1444 长局中观察全部自然概率触发。

## 20. 普通议会

### 资格与席位

独立国家须拥有陆地省份，且生效改革满足 `has_parliament`。革命政体、States General、英国专属等特殊形式和附庸议会暂不支持。阶级会议产生第 13 节的议程，国家政策使用第 19 节的理念和政策槽位，两者都不会开启普通议会辩论。

开局按日期读取 `seat_in_parliament` 历史，资格不符的记录不授席。授席要求省份是本国核心、归本国所有、与首都同洲，新增时还须由本国控制。省份面板会显示授席对专制主义的影响，具体数值取决于时代。缺席时月初优先从可授席省份中选择发展度最高者补足一席，额外席位可手动授予。辩论期间不能增席。暂时失去控制不会单独导致撤席，失去所有权或核心则会失席。失去全部席位或国家失格会中断辩论。

### 选题、让步与表决

- **选题**。从议会窗口打开候选列表，比较即时收益、限时修正与预估到期日。候选受生效声明、条件和权重影响。预览按当日通过计算，资源上限可能使实际增加量为零，修正期限从真正通过之日算起。
- **争取支持**。开题后每席一票。逐席查看反对席的让步类型、资源门槛、实际成本和支付后余额。门槛与扣款可能不同，例如受测条件要求至少有 10 点改革进度，实际扣 2 点。威望和改革进度报价还需核对半价及昂贵辩论条件。当前支持逐席让步，达到内容声明的全国让步门槛后，普通辩论会被阻断。
- **确认付款**。跨日、票型或报价变化后重新获取报价。已付款、已结案或过期的订单不能重复扣款（`parliament.stale_quote`）。若付款触发的通过收益无法写入，扣款、票型与相关脚本变更一起撤销。
- **等待表决**。支持率决定结案时通过的概率。达到最早表决日后，每月先判断是否结案，再按支持票占比决定结果。单席初始支持、多席全票都要等待。唯一例外是单席议会确认让步，转为支持后当天通过。失败按规则扣威望，通过后可查看生效收益及到期日。议题空窗期的腐败结算暂未接入。

例如，在受测的 1444 年内容下，最短辩论期为 5 年，之后每月有 10% 的概率结案。四席中两席支持时，结案当次有 50% 的概率通过。受测议题通过后修正持续 10 年，失败扣 20 威望。这些数值随内容变化。

### AI、脚本与查询

AI 根据声明权重、票数、资源与收益决定是否补席、选题和让步。玩家接管后沿用已有候选和票型，AI 停止代选、代付。月初自动补缺仍适用于玩家。

Mod 可通过 `common/parliament_issues` 与 `common/parliament_bribes` 提供议题和让步。`has_parliament` 读取政体标志，`current_size_of_parliament`、`has_active_debate`、`current_debate` 与省份条件 `has_seat_in_parliament` 查询当前状态。`set_seat_in_parliament`、`start_debate`、`end_current_debate`、`back_current_issue` 和 `current_bribe` 等脚本写入尚未支持。无法解析的条件、效果和特殊机制可能阻断候选。实际验证覆盖部分原版议题、中文本地化组合和受控 Mod 覆写，不保证所有脚本可执行。

调试协议和 MCP 通过 `query_state` 的 `parliament` 查询当前国家，用 `legal_actions` 的同名作用域获取合法操作。可按 `issue_id` 或 `province` 与 `bribe_id` 筛选。将可用行的 `kind` 和 `args` 原样传给 `execute_command`，分别执行 `assign_parliament_seat`、`start_parliament_debate` 或 `concede_parliament_seat`。观察者只读。详见[存档与联机](模拟与联机框架.md#普通议会的存档与联机)。

## 21. 天朝

### 帝位与直属朝贡

单机须实际加载“天命”（Mandate of Heaven）规则。开局取截至书签日最后一条帝位记录，同日多条记录取最后一条。候选国须已知、有自有陆地且不是叛军，候选无效时帝位空缺，不回退到前朝。帝位属于国家，君主继位不换国。在位国失去最后一块自有陆地或触发拆解时，天朝解体，不自动另立新君。

从小地图旁打开天朝窗口，点击已知朝贡国的盾徽可查看外交。开局外交史与游戏中缔结的有效直属朝贡关系都计入天命，普通附庸和间接属国不计。同一国家的普通属国关系优先。朝贡发展度取当前自有陆地的总发展度，割地会改变下次结算，占领和自治度不改变基数。

### 天命与贤能

- **天命**随帝位，初值由规则指定。正稳定度、繁荣直属州数、直属州荒废、每百点直属朝贡发展度、每满五笔贷款、腐败和生效修正参与月结。发展度按比例计算，例如朝贡发展度 150 点按 1.5 份计。直属州中一省发展度 20、荒废 25% 时，按 5 点荒废发展度计，即 0.05 份。非朝贡邻国发展度尚未计入。
- **省份荒废**随省份保留。占领和围攻按月增加荒废，恢复控制后逐月消退，无主省份按被动恢复规则结算。当前未计入劫掠、封锁和要塞额外恢复。
- **直属州繁荣**需要启用天命。开局按本国核心和首都所在地区建州。同一地区各国分别结算，丢失最后一省时撤州，新取得的地区仅在成为首都所在地时自动建州。月初先按期初值结算天命，再更新荒废和繁荣。稳定度为正且州内本国省份均无荒废时，每点君主能力提供 5% 的月增长机会，满 100 才算繁荣。稳定度为负或州内有荒废时衰退，零稳定且无荒废时保持。
- **贤能**随国家。拥有陆地且政府启用贤能的国家，新开局从 100 开始。顶栏提示可查看上月收支与下月预测。在任顾问技能与年度贤能修正按月折算，两项资源都在月初按同一期初值结算，保留余数，余额限制在 0 至 100。天命以规则指定的阈值为界，贤能以 50 为界，偏离分界越远，对应的高值或低值修正越强。

### 颁令与强化政府

在位国有足够贤能时，可在天朝窗口确认颁令。资助庠序（`fund_new_centers_of_education_decree`）影响科技花费与思潮传播，昭告国号（`proclaim_dynastic_name_decree`）影响每月天命与各阶级忠诚均衡。费用和期限以当前声明为准。一次只能施行一道，到期当天失效。还可选择增置职官与颁布六法，确认前可查看有效期、耗费与收益。

使用贤能的国家也可从政府页确认**强化政府**，花军事点数补充贤能，无须持有帝位。接近上限时只补到 100，费用不打折，已满时不能购买。若日期或余额改变，请重新查看报价后确认。

在位国 AI 每月在没有生效诏令时评估收益和脚本权重，颁令后至少保留 50 贤能。战时仍可颁令。和平时若下月仍不足以颁令，AI 才考虑强化政府，并为军事科技留出点数。玩家控制期间由玩家自行决定。

### 改革、顾问与朝贡

在天朝窗口选择可用改革，确认天命和稳定度两项支出。余额、任期或条件发生变化时重新打开报价。同一天失位又复位也会开启新任期，旧任诏令、改革收益和未确认报价随之失效。

在宫廷选择行政、外交或军事顾问，核对一次性聘费和每月薪资后确认。候选人不提供收益。在任顾问提高对应君主点收入，启用贤能的政府还会获得相应贤能收入。解雇后查看新候选与预算。国家腐败按年变化折算到月，低贤能可影响年腐败，天命以月初的腐败值结算。

在外交页提议对方成为朝贡国，或向对方申请朝贡。由收件国控制席在消息中接受或拒绝。解除时查看发起方对应的代价和停战日期。关系改变会更新预计天命，不改写已结算月份。

### 争夺帝位

符合条件时在宣战窗口手选夺取天命，并复核盟友和费用。控制首都不会直接转移帝位。进攻主战国须在对应战争的和谈中单独索取天命，不能混入割地或其他条款。守方已失位时，即便同国复位也不能用旧战争夺位，仍可普通议和。

### 存档与联机

v16 的议会与 v17 的帝位、月账及诏令在升级时保留。更早的存档按书签与现状恢复帝位，不补发朝贡关系或历史收支。v18 记录任期、已通过的改革、顾问、朝贡提议、腐败、省州状态和战争理由。旧档需先在单机恢复并另存为 v18，再以内容匹配、未经调试污染的存档开房。

正式大厅会过滤 DLC 规则，常规专服没有显式启用天命的选项。

**同机 TCP 专项**使用单独保留天命规则的权威房间和客户端，检查席位与视野限制。观察者不能下令，未探索全部直属朝贡国领土时，在位国也看不到可反推出发展度的天命月账。详见[存档与联机](模拟与联机框架.md#普通议会的存档与联机)。
