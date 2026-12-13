# 核心玩法与数值规则口径（EU4 模块实现边界）

本文记录 `augustus-core` 与 `augustus-eu4` 当前已合入主干的核心玩法规则、数值公式及已知简化边界（M1–M4-B）。所有规则由引擎读取加载的 EU4 内容并在模拟层裁决；UI 仅展示报价与回执。

---

## 1. 陆战、要塞控制区（ZOC）与科技衔接

### 1.1 要塞控制区（6 条陆路口径）

依据 EU4 1.37.5 `common/buildings/00_buildings.txt` 既有建筑 `fort_level` 区分建成堡垒与首都固有防御（不照搬原版返回省距离特例）：

1. **投射归属与范围**：未封存堡垒由**当前控制者**向自身及同一控制者的相邻陆省投射控制区，不跨不同控制者边界；正在围城或驻军未恢复不改变投射，围城易手和封存会重算。
2. **通行与重叠**：区外可进入受控省或直接进堡（仍须有通行权）；从受控非堡垒省出发，只能返回入区前省份或进入覆盖当前位置的敌堡。多个敌堡重叠时取并集，不因重叠开放同区或跨区穿行；站在敌堡上只能沿进堡的那条边退出。
3. **返回省上下文**：普通行军记录最近跨边起点和当前控制区返回省（走进堡垒再退回前沿不丢失外层返程）；启用要塞覆盖原本自由的驻地时，以最近跨边起点作为退路。旧档缺上下文时能从已走路段补上则用之，否则只放行相邻己方控制地或允许进入的覆盖敌堡。
4. **豁免场景**：对非敌对堡垒无此限制；战斗撤退绕过控制区（仍受原有撤退、外交和地形规则约束）；停战后失去站立权的流亡军保留原有回国通道。
5. **同源复核**：新路线、途中改道、追加路点与 AI 批量路价共用同一跨边规则。
6. **逐边重验与存档**：抵达每条边前按当前战争、控制与封存状态复核，失效则停在本边起点并清空余下路线；已排路线及必要上下文沿用 `SaveCodec` v7 保存，不保存派生的控制区。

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

---

## 3. 理念、宗教、文化与贸易

### 3.1 理念组与国家理念

- **槽位与费用**：复用行政科技表，EU4 1.37.5 开局无空槽，**首槽为 ADM 5**；选组不扣点，购买依组别消耗 ADM/DIP/MIL，基础价读取 `PS_BUY_IDEA`（原版 400）；每累计购买 **3 项**解锁 1 项国家理念，购齐全部国家理念启用野心，组内购满启用组奖励；开局传统不依赖购买。`SaveCodec` v7 只保存已选组顺序与各组购买数量，读档由内容重算修正。
- **统一修正体系（71 键 `ModifierKey`）**：M4-A 起，`IdeaEffect` 升级支持 `ModifierValue`（`Flat` + `Permille`），消除早期 `ideas.rs` 的 6 键硬截断；`event_modifiers` / `ideas` / `buildings` / `economy` / `religions` / `technologies` 共用 [`parse_modifier_value`](../crates/augustus-eu4/src/script/event_modifiers.rs) 统一解析，[`ModifierKey`](../crates/augustus-core/src/modifier.rs) 经 M4-A（57 键）与 M4-B（新增叛军 2 键、思潮/种田 7 键含 `DevelopmentCost`、殖民 5 键）扩容至 **71 个真实消费变体**并全部绑定对应玩法公式与 Tooltip 拆解。**已知简化**：不支持带动态触发条件的选组、同系比例限制、弃组、政策或历史年份赠送理念。
- **AI 口径**：和平 AI 先为一年内可研究的科技保留预算，再从含已支持效果的组中选组并逐项购买。

### 3.2 宗教统一度与传教

- **统一度公式**：以拥有陆地的发展度加权；同信仰贡献 **100%**，其他信仰按有效容忍度从负值至 `+3` 分别贡献 **0% / 25% / 50% / 75% / 100%**；负容忍进入地方税收修正，低统一度进入提升稳定度报价。无宗教定义时不显示可用传教士数，也不凭空加惩罚。**已知简化**：未模拟宗教叛乱、宗教中心、国教变更或 DLC 专属宗教机制。
- **传教报价与退款**：须自有、自控、异信仰、有空闲传教士、正强度且国库充足；强度与费用在受理时固定，月强度换算为整数天数，费用采用发展度、自治度与维护修正的确定性线性近似并一次预付。被占领时仍占用传教士但暂停进度；手动召回**按剩余工作天数退款并向下截取到千分位**；**省份易手立即取消且不退款**。

### 3.3 文化与转文化

- **文化税收三档**（取自 1.37.5 静态修正）：主流与接受文化 **0%**、同组未接受文化 **−15%**、异组未接受文化 **−33%**；未识别组别无惩罚。**已知简化**：仅接地方税收，未建模文化联盟、晋升文化与其他地方效果/折扣。
- **转文化规则**：向本国主流文化转换，须自有、自控陆地、本国核心、与国教相同宗教、目标已知且异于当前文化、足额 DIP。费用每点发展度 **10 DIP**、工期每点发展度 **300 天**，**首版两者均按最多 30 发展度计**，受理后一次预付。被占领暂停，复控续算；主动取消按剩余工作天数比例退还整点 DIP（向下取整并受上限约束）；易手立即取消且不退款。AI 仅在可降低负文化税收修正时推进（每国同时最多 1 项）。

### 3.4 贸易节点与商人

- **拓扑与主节点**：读取 `common/tradenodes` 成员与出边；节点 ID 排序决定并列拓扑顺序；重复成员、悬空边或有环网络均视为内容错误。主节点取当前政治首都所属节点，不可单独迁移贸易港。
- **本地价值与权重**：本地节点价值 = 有效陆地省份 `商品产量 × 价格` 汇总 ÷ 12（向下截到千分之一金币，不受生产效率与自治度影响）。**每个自有成员省提供相同贸易权重**（首版不计轻舰保护、贸易公司、距离与上游贸易力量）。商人基础容量默认 `2` 并支持经 `defines.lua` 动态覆写，同国同节点最多 1 名商人，无旅程时间或切换手续费。
- **收税与分流顺序**：主节点自动收税（不消耗商人）；派商人异地收税**仅使用一半本国权重**（另一半留给下游）；未收税权重流向下游出边（有引导按引导国权重分流，否则平分；终点未收税份额留为未认领）。整数份额先向下取整，**余数按稳定 ID 逐份补齐（转出槽排在国家标签之前）**；**贸易效率在收税之后应用**，国库按千分之一金币入账；生产与贸易在预算和上月结算独立记账。AI 仅在边际收益严格改善时提交收税、引导或召回命令。

---

## 4. 脚本层、决议、事件与修正口径（M3-C / M4-A）

- **三值逻辑与步数上限**：[`crates/augustus-core/src/script/`](../crates/augustus-core/src/script/mod.rs) 采用 `TriBool` 三值逻辑求值触发器（`Unsupported` 不等同于 `false`）；执行受限 `EffectStmt` 效果集，单次效果执行受 `MAX_EFFECT_STEPS` 步数上限约束；`DirtyDomains::SCRIPT` 参与 UI 失效。
- **参数化宏展开与覆盖率审计（M4-A）**：[`Compiler`](../crates/augustus-eu4/src/script/compiler.rs) 支持 `$PARAM$` 替换与 `[[PARAM]]` / `[[!PARAM]]` 条件内联展开，受 `MAX_MACRO_DEPTH = 8` 与 `MAX_MACRO_NODES = 4096` 预算保护；[`augustus scripts-audit`](../apps/augustus-cli/src/scripts_audit.rs) 提供只读分类 Top-N 未知键与 Clean / Partial / Blocked 覆盖率统计。
- **扩展作用域、分桶剪枝与缓存（M4-A）**：支持 `Overlord`、`EventTarget`、`GlobalEventTarget`、`any/all/every/random_country`、`neighbor`、`subject` 作用域与确定性迭代，`event_targets` 跨延迟事件与存档保留；[`ScriptIndex`](../crates/augustus-core/src/script/index.rs) 执行静态三值剪枝与按 `tag` 分桶，[`income.rs`](../crates/augustus-core/src/script/income.rs) 按次缓存脚本查询中的收入与贸易值，保持存档逐字节一致。
- **定点脚本变量与动态 `scripted_gui` 帧（M4-A）**：[`ScriptState`](../crates/augustus-core/src/script/state.rs) 维护纯千分位 `i64` 定点变量（`country_variables` / `province_variables`，支持 `set/change/multiply/divide/check_variable`，零浮点、除零 no-op、零值清键）；`CustomGuiDef::frames` 按原版首条命中帧语义求值（默认 `1`）并泛化省份宿主 `.gui` 扫描。
- **MTTH 与事件自动结算**：平均触发时间（MTTH）采用纯整数毫秒基（`MtthSpec.base_days_milli`：`days×1000`、`months×30000`、`years×365000`，`total == 0` 判非法）；事件弹出后若在 `triggered_on + 120 天` 内未响应，默认自动按首选项结算。
- **独立随机流与限时修正**：脚本层使用独立 `RandomStream`（种子 `0x5343_5249_5054_1444`，原语位于 `augustus_engine::rng`），与战斗/围城随机流隔离；`TimedModifier` 经 `ModifierSource::TimedModifier` 接入分层修正聚合，并在每日日初 `105 TimedModifiers` 节点按日过期清理。
- **`defines.lua` 动态取数**：由 [`lua_defines.rs`](../crates/augustus-eu4/src/script/lua_defines.rs) 声明式沙盒求值器统一加载并支持 `common/defines/*.lua` 补丁覆写（受 Token、拼接大小与递归深度预算约束）。

---

## 5. 威望与正统度闭环（M4-A）

- **威望（`prestige_milli`）**：范围 `[-100_000, 100_000]`，月度衰减合入 `204 Politics` 节点，接入战斗、和谈与原版静态修正来源，消费 `YearlyPrestige` 与 `PrestigeDecay` 修正键并在顶栏展示拆解。
- **正统度（`legitimacy_milli`）**：接入 `YearlyLegitimacy` 修正驱动并联动 `GlobalUnrest` 与 `DiplomaticReputation`，在顶栏与宫廷 `election_info` 面板提供 Tooltip 拆解；两者随 `SaveCodec` v7 持久化。

---

## 6. 叛军与分离主义（M4-B1）

- **双层抽象与派系映射**：保留 `"REB"` 伪标签 + `RebelState` 派系映射 + 战术敌对/战斗配置双层抽象，零污染外交 `WarState`；加载 50 份 `common/rebel_types/*.txt`，收口为 6 大行为抽象（`RebelBehavior`）。
- **叛乱度、分离主义与镇压**：分离主义（`separatism`）与驻军镇压计入 `province_unrest_breakdown`；支持 `YearsOfNationalism`、`HarshTreatmentCost` 修正键与 `spawn_rebels`/`add_nationalism` 脚本效果。
- **命令与 AI**：支持 `HarshTreatment`（严厉镇压）、`AcceptRebelDemands`（接受要求）与 `ProvokeRevolt`（挑动起义）；每日 `407 Rebels` 节点推进叛军进度与起义，军事 AI 自动剿叛；稳定页原版 `countrystabilityview.gui` 叛军面板与地图兵牌接入实盘，**隔离 `NATIVE_RAID_KIND`（`native_uprising`）仅在地图显示 `Native Uprising` 而不进入叛军面板**。

---

## 7. 思潮、种田与思潮地图模式（M4-B2）

- **内容加载与历史回放**：加载 `common/institutions/00_Core.txt`（8 大思潮）；1444 开局按历史回放封建制（376 国 / 1,723 省）。读取 `v1..v6` 缺思潮旧档时按存档日期回放历史思潮，`v7` 存档严格不回放。
- **发源、传播与拥抱**：每月 `209 Institutions` 节点推进动态发源与相邻/海路月度传播；拥抱门槛按有效（10% 自治修正）发展度比例计算，消费 `GlobalInstitutionSpread`、`LocalInstitutionSpread`、`EmbracementCost` 等修正；和平 AI 自动在财政允许时拥抱思潮。
- **种田与科技惩罚**：支持 `DevelopProvince`（ADM/DIP/MIL 种田，消费 `DevelopmentCost`）同步推进省内未拥有思潮进度；未拥抱预期思潮通过 `TechnologyLevel::expects_institution` 逐年递增科技惩罚。
- **界面与思潮地图模式**：接通 `countrytechnologyview.gui` 与 `provinceview.gui` 思潮抽屉及种田三按钮；新增原版经济分类思潮地图模式（`I` 键轮换、色阶渲染与小地图切换）。

---

## 8. 任务树（M4-B3）

- **复用脚本管线**：零第二套求值器，直接复用 M4-A 的 `Compiler` / 参数化宏展开 / `TriBool` 三值求值 / `EffectStmt` 执行管线加载原版 228 份 `missions/*.txt`（1,422 分支 / 4,813 任务）。
- **语义补齐与领奖**：补齐 `map_setup`、`was_tag`、地域名省份集合作用域（Trigger/Effect）、永久宣称/属国控制/计数语句；玩家通过 `CompleteMission` 领奖，和平 AI 在每月检查并领取可完成任务。
- **界面接入**：接通 `countrymissionsview.gui`（解锁 `tab_missions`、5 列原版网格与 10 项原版箭头子控件、`missionicons_*.gfx` 与 `provinces_to_highlight` 悬停地图高亮）。

---

## 9. 母国直属殖民闭环（M4-B4，殖民领留待 M5）

- **数据与修正**：加载 `common/natives/00_natives.txt`（7 组原住民）、`00_colonial_regions.txt`（12 殖民区）与气候修正；消费 `Colonists`、`GlobalColonialGrowth`、`ColonialRange`、`ColonistPlacementChance`、`NativeUprisingChance` 5 个殖民修正键（其中 `TechnologyLevel::colonial_range` 基础殖民距离与理念百分比 `ModifierKey::ColonialRange` 物理隔离）。
- **行程、维护费与成长**：支持 `SendColonist`、`RecallColonist`、`AbandonColony`；`106 ColonistTasks` 推进殖民者行程，`210 Colonies` 推进月度人口增长与殖民者概率增员；超出殖民者上限按 `2 * (1 + k²)` 计算二次维护费并入 `BudgetForecast`/`MonthlyFinances` 与经济页。
- **商品、起义与成城**：殖民地满 400 人口由 [`colonial_goods.rs`](../crates/augustus-eu4/src/world/colonial_goods.rs) 按殖民区/地形等权重确定性抽定商品；原住民起义复用叛军战斗管线（`NATIVE_RAID_KIND`）；满 1000 人口自动转化为母国直属城市（母国核心/主流文化/国教/对应自治度）；和平 AI 在空余殖民者与距离允许时自动殖民。
- **界面与清债**：激活 `colonisationpanel.gui` 进度与按钮、顶栏 `icon_settler`/`text_settlers`，并彻底清偿 [`eu4_colonial_window.gd`](../godot/scenes/game/binders/eu4_colonial_window.gd) 全部 6 处 UI 硬编码红线违例。**已知边界**：殖民领（Colonial Nations）留待 M5。
