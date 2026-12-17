# Project Augustus 开发路线图（Roadmap）

> **文档状态**：正式基线（同步至 `main` · 涵盖通用引擎抽离、大战略核心模拟、政府改革动态闭环、政府机制资源与交互、殖民领动态国家/独立战争与事件链、外交吞并、Mod 与脚本生态、服务端权威 TCP v4 联机与同步 TLS 公网中继、QoL 与视听表现及四层自动化测试体系）
> **配合规范**：架构约束与门禁见 [ARCHITECTURE.md](./ARCHITECTURE.md)；已实现玩法口径见 [GAMEPLAY_RULES.md](./GAMEPLAY_RULES.md)。

---

## 架构演进概览

```mermaid
flowchart LR
    Engine["通用引擎底座\naugustus-engine · VFS / UI IR\n并发计算 · 独立示例模块"]
    Sim["核心大战略模拟\n42 节点日结 · 103 键修正与 104 命令\n政府改革 / 政府机制 / 外交吞并 / 海陆战 / 阶级 / 文化与护航"]
    ModScript["Mod 与脚本生态\n.mod 拓扑 / defines.lua\nClausewitz 脚本 / scripted_gui"]
    Depth["大战略纵深闭环\n叛军 / 思潮种田 / 任务树 / 殖民与殖民领\n政府改革 / 政府机制 / 时代专制 / 灾难 / 神罗与教廷"]
    Net["服务端权威联机\nTCP v4 增量同步 / 慢客合批\nMultiSeatFog / 公网中继与房间码 / augustus-server"]
    QoL["QoL 与视听表现\nMacrobuilder / Ledger 总账\n动态国家地图 / 3D 舰船 / 动态音乐"]

    Engine --> Sim --> ModScript --> Depth
    ModScript -.-> Net
    Depth -.-> QoL
    Net --> QoL
```

---

## 一、已实现的核心能力

### 1. 通用引擎与内容栈

- **独立通用引擎 `crates/augustus-engine`**：零 EU4 / Godot / `jomini` / `rust_decimal` 依赖，导出 `ModuleDescriptor`、`vfs::{ContentStack, ContentLayer, ZipLayer, ResolvedAsset, MAX_ENTRY_BYTES}`（纯 Rust 线程安全 ZIP VFS 与 `replace_paths` 遮蔽）、`ui::{UiDocument, UiNode, UiOverlayPatch}`、`time`、`dirty::DirtyBits`、`save::SaveCodecError`、`rng::RandomStream`、泛型 `modifier::ModifierAccumulator<K, Scope, Source, F>` 与基于纯 Rust `rayon` 的 `compute`（含 `adaptive` 自适应分包器）。
- **引擎独立性验证**：[`examples/sample-module`](../examples/sample-module/Cargo.toml) 作为第二消费方仅依赖 `augustus-engine`（接入 `RandomStream`、`ModifierAccumulator` 与 VFS），验证无头推演与存档往返。
- **架构与红线守卫**：彻底清理早期静态 `.gui` 空壳与孤儿场景，将 `country_select.gd` 控制在 450 行以内；桥接层拆分为 `AugustusSession`、`AugustusMapRenderer` 与 `AugustusAssetBridge`，由 `scripts/check_architecture.py` 13 类门禁机械守护。

### 2. 大战略模拟与玩法闭环

| 功能域 | 已合入主干的核心能力 | 已知边界（详细数值见 [GAMEPLAY_RULES.md](./GAMEPLAY_RULES.md)） |
| --- | --- | --- |
| **内政经济与核心状态** | 分层 `Modifier` 聚合与来源追溯、ADM/DIP/MIL 君主点数、稳定度（`−3..=+3`）、过扩与造核、省份自治度、商品生产收入、要塞封存维护、陆军维护滑条、贷款/利息/破产、威望与正统度闭环（`prestige_milli`/`legitimacy_milli`）及和平期 AI | — |
| **政府改革与政府等级** | 声明驱动加载五类政体（君主、共和、神权、部落、原住民）、改革层级、基础项、旧制映射、互斥组与等级修正；运行态维护当前政体/基础等级/各层槽位、公开进度余额（千分点整数）与私有履历（曾采用/永久许可/已开放层/精确余数）；月结 `215 Government` 节点按开发加权自治归一、`ReformProgressGrowth` 增长率、建筑与固定月增、`MonthlyReformProgressModifier` 总月率分层计算年化精确净额，余数按 12,000 分母逐月结转、负增量扣减至零为止且不封顶；只读报价含费用、可负担性、预计月份/日期与锁定报价参数，`EnactGovernmentReform` 命令与五类脚本写效果在统一事务中处理钩子顺序、跨政体迁移保留、阶级资格同步、递归拒绝与整笔回滚；配 `GovernmentReformChanged`/`GovernmentChanged` 事件、月度和平 AI 择优推进、`GovernmentOverview`/`GovernmentSummary` 只读查询与调试协议；联机按公开/私有/列表位投影并裁剪他国余额与履历；直绑原版 `countryreformview.gui`、顶栏进度与政府页政体图标，无原版资产时提供 `UiSpec` 备用窗 | 革命、议会、行政扩张按钮与通用等级变更命令未实现；神权/原住民图标帧按五帧美术互补定位，尚未经原版实机核对；原版数值未逐项实机校准 |
| **国家机制（政府能力资源与交互）** | 解析 `common/government_mechanics`（30 个机制、37 个资源、67 个交互 / 64 个唯一动作 ID），按声明/触发器/效果/费用/冷却/修正/事件做支持性分流与稳定阻断码；真实支持 6 个可执行交互与 18 个资源（其中 `tribal_allegiance` 带未校准发展度缩放标记），其余 61 交互 / 19 资源按缺口阻断；国家私有稀疏资源台账（千分点余额 + 微点余数 + 冻结 + 共享冷却 + 交互序号）随 `215 Government` 节点按月初快照结算，支持定点/余数/钳制/冻结/端点边沿/整国回滚与君主继位/Pretender 重置；脚本触发器 `HasGovernmentPower`/`GovernmentPowerFrozen`/`LocalAutonomyAboveMin` 与 `add/set/freeze/unfreeze` 写效果、`ModifierSource::GovernmentPower` 动态修正窗口、静态修正链接与 `EmbracementCost` 等真实收益已接通；`UseGovernmentInteraction` 命令（第 104 个命令）在整笔事务中处理费用、共享冷却、序号幂等、预检阻断与 `GovernmentInteractionUsed` 事件（事件线 58）；`GovernmentMechanics` 只读查询（仅本国）、调试/MCP 操作、联机私有整行（`CountryOwnPatch` bit 4）与 `QueryCache` 私有域已接入 | 61 交互 / 19 资源按缺省冷却语义、有类型无价格、未校准缩放、外部依赖等阻断；君主技能月增长未校准（`RULER_MONTHLY_MICRO_PER_SKILL = None`）；发展负值/封顶/双极运行时 Unsupported、未映射修正键（如 `yearly_corruption`）、`history_requires_seat` 未自动补发；首期 AI 不主动使用机制，原版机制条/交互模板 UI 暂缓（仅查询/MCP 操作）；原版 EU4 引擎内数值校准未执行，不宣称逐项等价 |
| **多边外交与战争** | 方向性好感、外交官与冷却、盟约、通行权、属国、CB、多方战争与领导权、独立媾和、AE 与包围网；属国页与外交页原版吞并入口、宣战/盟友预览、战争总览与指定战争和谈 UI；和平外交 AI 与战时 AI | 不将已挂载控件等同于覆盖原版全部外交条款与特殊事件 |
| **立体陆战与海陆联动** | 将领招募与委任、地形与渡河惩罚、炮兵后排作战与围城加成、6 条规则要塞 ZOC、4 类舰船造舰与水手池、海战与海峡封锁、运兵与登陆、海陆联动远征 AI；相关 Godot 面板与地图兵牌/海峡线 | 不覆盖原版全部海陆国策、随机脱离、海军学说、战利船、沿海经济封锁或自动运输 |
| **科技、理念、宗教文化与贸易** | 三系科技升级与解锁、陆军型号选择与战斗中延迟换装、理念组与国家理念（103 键 `ModifierKey` 统一解析、`IdeaEffect` 支持 `Flat` + `Permille`）、宗教统一度与传教、文化税收三档/转文化与文化晋升/降级（发展度门槛、接受文化槽位上限与 5 年降级叛乱惩罚）、贸易节点拓扑/收税/引导、轻舰护航贸易巡航及商人 AI | 科技暂不计邻国折扣；理念不含政策/弃组/动态触发；传教费用为线性近似；文化未接文化联盟；贸易不含贸易公司/迁港/旅程时间 |
| **叛军与分离主义** | 保留 `"REB"` 伪标签 + `RebelState` 派系映射 + 战术敌对/战斗配置双层抽象（零污染 `WarState`），加载 50 份 `common/rebel_types/*.txt`；落地分离主义（`separatism`）、驻军镇压、剿叛 AI、`countrystabilityview.gui` 叛军面板与地图兵牌（隔离 `NATIVE_RAID_KIND` 仅地图显 `Native Uprising`） | — |
| **思潮与种田** | 加载 `common/institutions/00_Core.txt`（8 大思潮）、开局历史回放 1444 封建制（376 国 / 1,723 省）、动态发源与月度传播、10% 自治修正发展度拥抱门槛、`TechnologyLevel::expects_institution` 科技惩罚、`DevelopProvince` 种田推思潮、和平 AI 拥抱及思潮地图模式（`I` 键轮换） | — |
| **任务树** | 复用同一 `ScriptIndex` / `TriBool` / `EffectStmt` 管线加载原版 228 份 `missions/*.txt`（1,422 分支 / 4,813 任务），支持 `map_setup`、`was_tag`、地域名省份集合作用域、永久宣称/属国控制/计数语句、`countrymissionsview.gui` 5 列网格与地图悬停高亮及和平 AI 月度领奖 | — |
| **母国直属殖民与殖民领动态国家** | 加载 `common/natives`（7 组）、`common/colonial_regions`（12 个原版殖民区，含配色/条件国名模板/权重）与气候修正；实现殖民者行程/派遣/召回/放弃、超上限维护费、满 400 人口 [`colonial_goods.rs`](../crates/augustus-eu4/src/world/colonial_goods.rs) 确定性抽定商品、原住民起义、满 1000 成城转化、`TechnologyLevel::colonial_range`（与理念百分比隔离）、`colonisationpanel.gui` 面板与和平 AI 殖民；殖民领动态国家在 5 省成国（`C00..C74`，`DynamicCountryMeta`）、第 6 省起自动划转、10 省大型殖民领修正、本地化国名/配色/半拼旗、关税与 50% 贸易转移、自治/独立倾向与 `subject_nation` 修正，并对 AI 殖民施加探索/距离/容量/维护费边界；殖民领独立战争（专属 CB、守都战争目标分、独立和约、AI 独立评估与战时视野分隔）与 `ColonialNation` 事件链（`.1`–`.6` 关税过高、自由斗士与 `.5`/`.6` 叙事） | 通用属国独立与第三国支持独立未覆盖；`.10` 起原住民/殖民战争系列与其余四年随机事件池按三值脚本逻辑降级 |
| **外交吞并** | 附庸吞并闭环：校验附庸类型、建属年限、好感、独立倾向、双方和平与空闲外交官；按属国当前发展度（剔除宗主已有核心省份）与 `DiplomaticAnnexationCost`/行政效率/`AllPowerCost` 重算总 DIP；月度按基础 2 + 外交声誉 + 同宗教 +1 + 同文化组 +1 支付；战争/战斗/独立倾向超限/首都失守/无 DIP/零月速暂停并保留进度；支持取消与自动终止；完成继承省份（宗主核心、60% 最低自治、要塞同步）、军队/舰队/殖民地与外交清理，并获得威望与 10 年 `-3` 外交声誉修正；AI 择优发起并协调外交官；属国页/外交页复用原版吞并入口 | 仅附庸可发起，联合统治、殖民领与其他属国类型不适用外交吞并 |
| **时代与专制主义** | 数据驱动加载原版 4 个时代、30 条目标、44 项能力与过渡倒计时（`defines.lua`）；支持月度辉煌点累计、目标达成追踪、解锁时代能力、开启 50 年黄金时代（宗教改革时代由教廷动态宗教改革欲望驱动衔接）；进入专制时代自动激活专制主义，镇压/升稳/降自治/强行推进等动作增减专制值并真实接入行政效率（造核、割省）、全点数花费折扣、纪律与属国自由渴望修正；和平期 AI 按权重解锁能力并择机开启黄金时代 | — |
| **灾难** | 完整支持 55 个原版灾难数据解析与月度酝酿/进度增减/爆发/月度随机事件/结束及叛军破国联动闭环；原版核心通用与大国经典灾难（农民战争、内战、内部冲突、法国宗教战争、玫瑰战争、卡斯蒂利亚内战、宫廷与国家等）已原生跑通；AI 在灾难酝酿/爆发且稳定度偏低时优先提稳自救 | 依赖尚未实装子系统的专属灾难按三值脚本逻辑安全降级 |
| **阶级、王领与特权** | 数据驱动加载原版阶级定义、特权与议程（涵盖三大通用阶级及可扩展阶级）；实现 30% 开局王领与 100% 土地守恒、忠诚度均衡与月度回归、影响力与三档加成、最多 6 槽特权授/撤（撤回须忠诚 >= 影响力）、卖地/开议会/收地 3 项 60 个月冷却互动与议程闭环、和平期 AI 自动管理及联机隐私隔离 | 专属阶层灾难与极少数跨子系统特权按脚本三值逻辑安全降级 |
| **神圣罗马帝国（HRE）** | 皇帝选举（选帝侯投票、投票冷却与君主死亡换届重选）、帝国权威月度增减、双轨帝国改革（主线与分歧线）颁布、加入/退出帝国、省份入/出帝国、授/撤选帝侯、自由市与宗教同盟/官方信仰锁定及帝国解散；接入直绑 `hre.gui` / `hre_vote.gui`、`menubar` 浮条与 `provinceview` 帝国省份按钮，支持 `HreOverview` 查询与 AI 决策 | 帝国事件链按脚本覆盖率逐批扩展 |
| **教廷与动态宗教改革欲望** | 教廷国库与教廷控制者争夺（投资教廷影响力）、9 项教廷互动（按条件过滤）与赦罪券、黄金诏书（Golden Bull）、十字军与绝罚、枢机主教省份、动态宗教改革欲望（`reform_desire`）累计与新教/改革宗启用及改革中心传播（驱动宗教改革时代自动衔接）；接入直绑 `papacy.gui` 与 `menubar` 浮条，支持 `PapacyOverview` 查询与 AI 决策 | — |
| **日结、存档与确定性** | 42 节点编译期日结 DAG、24 位域 `DirtyDomains`（bits 0..23，含 `HRE`/`PAPACY`/`DYNAMIC_COUNTRIES`/`GOVERNMENT`/`GOVERNMENT_MECHANICS`）、103 键 `ModifierKey`、104 变体 `Command`、59 变体 `EventKind`、`SaveCodec` v13（`v1..v13` 链式迁移；v11 纳入 `DiplomacyRules`、动态殖民领元数据、外交吞并进度与外交声誉惩罚、独立战争守都分、属国关税/独立倾向偏置与 `country_flag_dates`；v12 纳入国家公开政体/槽位、进度余额与私有政府履历，11→12 旧档由开局内容重建政府种子并恢复零余额/余数，旧档解码须恢复重捕获后方可再编码；v13 纳入每国私有机制台账，12→13 旧档补空台账并标记待恢复，旧档带机制字段则解码拒绝；新档严格校验政体、层级、槽位、等级、履历、许可、余数、孤儿记录与机制台账，非法状态分别返回 `save.invalid_government`/`save.invalid_mechanics`；恢复校验静态国家 + `C00..C74` 动态国家、`restore_annexations`、独立战争、政府状态与机制状态）、`PROTOCOL_VERSION = 13` / `RULES_VERSION = 12` / `RANDOM_VERSION = 1` / `TCP_PROTOCOL_VERSION_V4 = 4`；1444→1454 十年默认脚本四件套第 5 年存读档续算与直跑终档 22 域指纹 100% 逐字节一致 | — |

### 3. Mod 生态与 Clausewitz 脚本

- **多层 `ContentStack` 与编码兼容**：[`assets/mods.rs`](../crates/augustus-eu4/src/assets/mods.rs)（`.mod`/`descriptor.mod` 解析、依赖拓扑排序、`replace_path` 截断）与 [`assets/playset.rs`](../crates/augustus-eu4/src/assets/playset.rs)（`rusqlite` 只读 `launcher-v2.sqlite`），配套启动器 `mod_manager_dialog.gd`；[`encoding.rs`](../crates/augustus-eu4/src/encoding.rs) 统一 `Utf8OrWindows1252` 解码，同时兼容原版 Windows-1252 与汉化 Mod UTF-8。
- **声明式 `defines.lua`**：[`lua_defines.rs`](../crates/augustus-eu4/src/script/lua_defines.rs) 沙盒求值器（受 Token/字符串拼接/递归深度预算约束），驱动 `defines.lua` 动态取数与 `common/defines/*.lua` 补丁覆写。
- **Clausewitz 脚本层与多书签回放**：落地 `TriBool`、`EffectStmt`、`TimedModifier`、参数化宏展开（`$PARAM$` 与 `[[PARAM]]`/`[[!PARAM]]` 条件内联，深度 8 / 节点 4096 上限）、扩展作用域（`Overlord`/`EventTarget`/`GlobalEventTarget`/`any|all|every|random_country`/`neighbor`/`subject`）、纯千分位 `i64` 定点变量（`country_variables`/`province_variables`）、`ScriptIndex` 静态三值剪枝与按 `tag` 分桶及收入缓存；支持多书签历史回放（CLI/Godot/MCP 支持 `--start-date`、`--bookmark` 与 `--no-scripts`）。
- **明确不做（Non-Goals）**：不承诺 100% 兼容 Paradox 全部冷门隐藏脚本效果（按主流 Mod 实际使用频次迭代白名单）；不内置 Mod 编辑器或 Steam Workshop 客户端。

### 4. 服务端权威多人联机与独立专用服

- **纯 `std::net` 传输层与同步 TLS 中继 `crates/augustus-net`**：零 `tokio`/`async-std` 实现 TCP v4（`TCP_PROTOCOL_VERSION_V4 = 4`）二进制增量同步：`FrameTag` 控制帧 + Deflate 二进制帧（`WireDictionary` + 字段掩码，字典含政体/层键/改革/旧制映射 ID、机制/资源/交互/冷却令牌名、殖民区/殖民领国名键、动态国家登记与私有列表字段；国家公开补丁 bits 0..20 承接公开字段（bit 20 为公开政府），私有补丁 bit 3 承载进度余额、bit 4 承载机制私有整行，`ListPatch` bit 30 承载本国政府履历（最高位 30，bit 31 留空），事件线编码 56/57/58 承载政府改革、政体变更与机制交互（58 仅国家与动作名、无账本））、Per-Client `DeltaCoalescer` 慢客合批不拖全房、换席清空待合批与事件环不跨视图重放、超限/断线 32 字节令牌 Hot Resync（含 `last_event_seq` 256 条环形事件补发）与 `AuthorityRoom` 统一房间引擎；公网中继提供 `ConnectEndpoint`（直连、`relay://` 明文、`relays://` 同步 TLS，内置根证书与可选 `--tls-ca`）、6 位房间码配对、主机 32 字节密钥、默认房间/来源/对端配额与超时清理，入房与重连版本/内容不匹配时分别返回 `version_mismatch`/`content_mismatch`。
- **多席防开图与三态驱动**：[`world/visibility.rs`](../crates/augustus-core/src/world/visibility.rs) `MultiSeatFog` 与 [`world/sync.rs`](../crates/augustus-core/src/world/sync.rs) 按席位/旁观视角隔离基线与增量（动态殖民领元数据按已知国或母国共享视野下发，吞并进度仅发给宗主国/属国席位与旁观者，未探索殖民领与孤立引用不泄露；政府当前政体/等级/槽位对已知国公开同步，进度余额、完整履历与机制私有台账仅发给本国席位及聚焦该国的旁观者，他国机制余额/余数/冻结/冷却/序号裁剪为空，事件 58 仅发给对应本国与聚焦旁观者，遗忘后重新发现与热基线重建按当前视野重置投影；时代能力、黄金时代到期与已爆发灾难按视野公开同步，辉煌点、目标达成与酝酿中灾难进度仅发给本国席位及聚焦该国的旁观者；神罗选帝侯、选帝侯投票、自由市、成员国与宗教同盟及教廷绝罚/已投资国家按已知国过滤，枢机省与改革中心按已探索省份过滤，选帝侯投票冷却及自身教廷影响力与赦罪券到期仅发给本国席位及聚焦该国的旁观者）；`RuntimeDriver::{Local, NetHost, NetClient}` 实现房主 FoW 裁剪影子视图（存盘用完整权威 `World`）与零模拟瘦客户端（`lockstep.rs` 仅服务于单机 `Local` 驱动、内容指纹与离线确定性校验）。
- **按需 Query RPC 与专用服务端**：`augustus-core/src/query.rs` 支持 `LedgerPolicy::{Standard, Limited}` 竞技总账，`QueryCache`（Stale-While-Revalidate）非阻塞服务总账/外交/和谈/贸易及时代、灾难、阶级、政府、政府机制、神罗、教廷总览（`AgesOverview` / `DisastersOverview` / `EstatesOverview` / `GovernmentOverview` / `GovernmentSummary` / `GovernmentMechanics` / `HreOverview` / `PapacyOverview`）与轻舰护航报价（`FleetTradeMissionQuote`）查询；政府机制查询无目标国家参数、仅当前玩家本国（聚焦观察者只读，受限账本不削弱本国视图），`QueryCache` 以 `GOVERNMENT_MECHANICS | GOVERNMENT | MODIFIERS | SCRIPT` 为私有失效域并丢弃过期/异席/重置后的迟到回复；[`apps/augustus-server`](../apps/augustus-server/src/main.rs) 为零 `tokio`/零 `rmcp` 独立无头专用服（`serve` 支持直连或 `--relay` 中继开房、房主/管理员口令、自动开局与定期干净 v13 自动存档；`relay` 独立运行明文/TLS 中继；`probe` 提供 V1–V3/V5 自动化验收，V2 含动态国家、吞并、政府与政府机制隐私审计（机制私有基线/增量/查询仅本国、聚焦观察者只读、旧报价拒绝与事件 58 隔离，机制查询与增量 ≤ 64 KiB），V3 保留普通日均 ≤ 2,500 B/day、月首峰值 ≤ 15,000 B、热基线 ≤ 250,000 B、8 客户端等效带宽 < 1.5 Mbps 阈值，并新增政府首次发现/改革增量、长履历、普通月结、阶级总览弹窗 RPC 的字节上限检查与 365 天机制带宽子项（2 次基线、查询 ≤ 64 KiB、重型启动基线 ≤ 250,000 B 且私有载荷 > 0）；V1 慢客 60 秒截止与 3% 差异阈值未放宽）。
- **原版联机大厅、中继入口与局内管理**：接入 `frontend.gui` / `matchmaking.gui`、`country_select.gd` + `lobby_multiplayer.gd`（支持干净 v13 存档开房、`LimitedLedger` 开关、过滤 `169.254.x.x` 链路本地地址、大厅聊天与校验面板展示并复制 6 位房间码）、`chat.gui` 局内聊天、`menubar.gui` + `ingamelobby.gui`（踢人/原席归还/掉线 AI 接管/旁观者上帝视野切国）；原版地址栏兼容 `host:port` 与 `relay://`/`relays://` URI，`multiplayer_menu.gd` 以 F2 打开独立 `UiSpec` 中继对话框（地址/房间码/TLS 校验与预览），不改动原版 `.gui` 静态控件；联机权限隔离确保任意人类席位可暂停、仅房主/Operator 可恢复与调速，禁用 Debug IPC 与 `yesman`。直连与 `relay://` 为明文传输仅限可信网络，公网应使用 `relays://` 同步 TLS 与可信中继，并设置房间密码与管理员口令。

### 5. 原版 UI、视听表现与地图渲染

- **单轨 UI 与 `scripted_gui`**：全面收口至 `poll_simulation()` / `world_committed` + `UiRefreshController` + 有界只读查询 + `UiTooltipManager` + L5 声明式运行时；支持 `UiRuntime.register_templates_from` 伴生模板只读登记、`augustus/ui_overlays/*.json` 外置补丁与动态帧 `CustomGuiDef::frames` 挂接 5 处宿主面板；`eu4_decisions_view.gd`、`eu4_event_window.gd`（单人自动暂停）及全场景 GUI 红线均已清零；读取 `.gfx` `bitmapfont.color` 默认字体色，修复事件羊皮纸等深色文字显色。
- **高频 QoL 面板、动态国家界面与视听**：接入原版 Macrobuilder（`macrobuildinterface_override.gui` + `macrobuildinterface.gui`，8 个生产/内政页 + 外交 4 子类与地图点击联动）、Ledger 总账（`ledger.gui` 5 大章节 7 页 + 20 行虚拟滚动池）、属国页吞并与殖民领展示（`countrysubjectsview.gui`）、外交页影响力组吞并/取消动作、时代面板（`ages_view.gui`）、稳定页灾难子视图（`countrystabilityview.gui`）、政府页专制主义/文化晋升区与五类政体图标（`countrygovernmentview.gui`）、政府改革窗（`countryreformview.gui`，层级模板与横向列表声明归一、进度条、确认对话框、顶栏 `government_reforms_progress` 进度条）与备用 `UiSpec` 改革窗、阶级主页与特权弹窗（`countryestatesview.gui` + `estate_privileges.gui`）、神圣罗马帝国与选侯投票弹窗（`hre.gui` + `hre_vote.gui`）、教廷面板（`papacy.gui`）、右下角 `menubar` 浮条入口（`f_button_1` 教廷 / `f_button_2` 神罗）与 `provinceview` 帝国省份按钮（`hre_button`）、舰队面板 `unitpanel_card.gui`（`embarked_unit`/`naval_units`/`unitstrength_ship`）、地图图标（`mapicons.gui` 的 `fort_mapicon`/`construction_progress_mapicon`/`trade_mapicon`/`battle_mapicon` 及完整 `navy_combat_mapicon`）、财政通胀折线 FX（`linechart.shader` 源驱动转译与真实历史采样）、舰队护航按钮与贸易节点选单（`unitpanel_main.gui` + `navalmissions.gui`，无原版资产时上述面板均提供 `UiSpec` 可交互备用界面，顶栏显示真实时代状态与灾难警报）、动态殖民领国名标签与首都标签（按渲染编号裁剪战争迷雾）、殖民领半拼旗缓存（`ui_flag_cache.gd`）、3D 舰船模型与航行/海战动画（`assets/ships.rs` / `ship_assets.rs`）及 `songs.txt` 战时/殖民加权动态选曲（`assets/music.rs`）与高频音效；政府机制查询与 MCP 操作已接入，原版机制条/交互模板 UI 暂缓（见 [GUI与渲染现状及余项.md](./GUI与渲染现状及余项.md)）。
- **FX 隔离与地图局部脏刷新**：13 个动态 `.gdshader` 发射器集中于 `augustus-godot/src/fx/` 并由 `fx_shader.gd` 统一编译（`augustus-eu4` 保留 0 行 `.gdshader`，另有 29 个静态手写着色器位于 `godot/`）；`AugustusMapRenderer::refresh_dirty_provinces` 与 256 宽 60 KB 政治调色板 LUT 实现局部脏刷新（实机 EU4 验收单省占领 P95 10 μs、割让 P95 59 μs，月度自治度衰减触发 0 次纹理上传），并修复冷开局 Mapfont 加载与山坡裁切。已接与未接原版 `.gui` 清单见 [GUI与渲染现状及余项.md](./GUI与渲染现状及余项.md)。

### 6. 无头工具链与四层测试体系

- **无头 CLI 与调试服务**：[`apps/augustus-cli`](../apps/augustus-cli/Cargo.toml) 提供 `map`、`ui`（`inspect`/`window`）、`scripts-audit`（FRA 开局基线：事件 6,366 / 决议 516 / 任务分支 1,422 / 任务 4,813）、`headless-sim` 多年推演及 13 工具 `mcp`（其中 `ui_inspect`/`ui_action` 仅限 `attached` 模式）；`DebugIpcServer` 默认零开销，受 `--debug` / `--debug-ipc` 与 256-bit 令牌保护。
- **轻量化四层公共 CI 与本机实资产护栏**（详情见 [`CONTRIBUTING.md`](../CONTRIBUTING.md#4-提交-pr-前的本地门禁与四层测试基线)）：
  - 公共双平台 CI 顺序运行 `check_architecture.py`、工作区构建/格式/Clippy、`cargo test --workspace --locked`（215 项公开契约测试通过，另有 4 项本机 EU4 实机用例默认忽略，共 219 项：`augustus-engine` 10 项、`augustus-eu4` 45 项（含政府改革/机制声明/装配/支持性与改革窗 GUI 适配）、`augustus-core` 105 项（集成 104：`government` 46、`v1..v13` 存档迁移与拒收 26、脚本 13、时代灾难 5、殖民领独立战争与外交吞并 4、阶级贸易文化 4、神罗教廷与宗教改革 6；库内 1）、`augustus-godot` 3 项（查询缓存私有域与过期回复丢弃 2、错误文案渲染 1）、`mini_eu4` CLI 18 项（含政府改革与机制月度/交互/报价/协议/MCP 闭环）、`augustus-net` 13 项（中继传输、合批/换席 Resume、机制 Record/own bit 4/事件 58/版本握手）、`mini_eu4` 进程内房间权限与隐私 21 项（含政府/机制公开与私有字段、事件 58 与旧协议握手拒绝））、`augustus-sample` 自检及 `scripts/godot_ci_check.py`（使用 `tests/fixtures/{mini_eu4,audio}` 执行 `import` / `load check` / `audio check` / `session check` / `ui mechanics check` 5 项校验）；
  - 受信任本机另可通过 `scripts/verify_real_eu4.py --mode quick|full` 运行只读 EU4 实资产护栏（不进公共 CI）。
  - 遵循[《测试规范》](测试规范.md)，建议随代码改动配套高杠杆对外契约测试，在 PR 中逐条写明用途与故障注入红灯结果。坚持“接口即测试面”，不做逐 EU4 面板像素回归、不引入 GUT/GdUnit4 重型插件、不在生产代码加测试专用跳过分支、不搭自托管真机 Runner 或每日定时 cron。

---

## 二、后续规划方向

以下能力按功能域列为后续演进方向，均尚未合入主干：

- **高阶大战略机制扩展**：国家宗教与信仰资源、天朝/帝位等专属政府机制、革命以及政策/议会/贸易公司与节点政策等子系统，政府机制 AI 决策与其余阻断补齐，原版机制条/交互模板 UI 的实机接入，以及依赖尚未实装子系统的专属灾难、事件链与脚本覆盖补齐。
- **UI 与视听细节补完**：部分原版面板细分项（含设置页 VSync 行与小地图单位颜色）、肖像 `portrait.shader`（项目当前无对应入口与肖像场景）及少数保留为项目常数的界面/后处理着色器项（含后处理链、天空、贸易路线、粒子与尾流等，详见 [GUI与渲染现状及余项.md](./GUI与渲染现状及余项.md#4-尚未接入或局部保留的原版余项清单)）。
- **公网联机体验**：在现有直连与 `relay://`/`relays://` 中继之上，推进 NAT 穿透与自动发现、跨主机延迟与弱网稳定性实测，进一步降低跨网开房门槛。
- **架构演进前瞻**：关于早期模拟并行度与联机演进讨论的历史提案，参见 [模拟并行与联机架构革新方案](./模拟并行与联机架构革新方案.md)（现行框架以 [模拟与联机框架](./模拟与联机框架.md) 为准）。
