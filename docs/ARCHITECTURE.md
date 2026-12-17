# Project Augustus 架构规范（Architecture Specification）

> **文档状态**：正式基线（同步至 `main` · 含全量已合入玩法、政府改革动态闭环、政府机制资源与交互、殖民领动态国家/独立战争与事件链、外交吞并、`augustus-engine` 原语抽离、服务端权威 TCP v4 联机与同步 TLS 公网中继、独立专用服 `augustus-server`、单轨 UI、FX 隔离、Macrobuilder/Ledger、舰队兵牌/地图图标/财政通胀折线与 3D 舰船/动态音乐）
> **适用范围**：`crates/augustus-engine`、`crates/augustus-net`、`crates/augustus-core`、`crates/augustus-eu4`、`crates/augustus-godot`、`apps/augustus-cli`、`apps/augustus-server`、`examples/sample-module`、`godot/`

---

## 1. 北极星定位与演进原则

### 1.1 长期定位
**Project Augustus 是一个基于 Rust + Godot 4 的通用大战略游戏引擎；《欧陆风云 IV》（EU4）是其首个官方内容/规则模块，且引擎面向 EU4 第三方 Mod 兼容（数据覆盖、`replace_path`、`.gui`/`.gfx` 修改、`defines.lua`、Clausewitz 脚本与 `scripted_gui`）。**

引擎不内置、不分发任何受版权保护的 EU4 资产；所有外部资产仅从玩家本地安装目录或 Mod 目录只读加载。

### 1.2 “边界先行，成熟后抽仓”原则
1. **边界清晰先行**：严禁把 EU4 文件路径、精灵名、`.gdshader` 源码或玩家展示文案反向渗入 `augustus-engine`、`augustus-core` 或通用 UI IR（`augustus-engine/src/ui/ir.rs`）。
2. **已完成物理抽仓**：早期维持 4-crate 结构减少重构摩擦，后续依次抽离独立 `crates/augustus-engine` 与 `examples/sample-module`、抽离共享纯 `std::net` 传输层 `crates/augustus-net`，并新增独立零 `tokio` 专用服务端 `apps/augustus-server`（现共 8 个 workspace 成员）；公网中继位于 `crates/augustus-net/src/relay/`，同样只依赖 `std::net` 与同步 `rustls`；全部边界由 `scripts/check_architecture.py` 13 类门禁机械守护。

### 1.3 已落地架构决策总览

| 决策域 | `main` 当前落地状态（含服务端权威联机收口基线） |
| --- | --- |
| **引擎与模块** | `crates/augustus-engine` 零 EU4/Godot/`jomini`/`rust_decimal` 依赖（导出 `ModuleDescriptor`、VFS、UI IR、基础时间、`DirtyBits`、`rng::RandomStream`、泛型 `modifier::ModifierAccumulator` 与基于纯 Rust `rayon` 的 `compute` 批处理）；`crates/augustus-net` 为纯 `std::net`（零 `tokio`/`async-std`）服务端权威 TCP v4 传输层（`v4/` + `lobby` + `identity`）及同步 `rustls` 公网中继（`relay/{endpoint, protocol, client, server}`，内置根证书并支持自定义 CA）；`apps/augustus-server` 为零 `tokio`/零 `rmcp` 独立无头专用服（`serve` / `relay` / `probe`）；`augustus-core` 零 `jomini`/EU4/Godot/UI 依赖，包含动态国家、殖民领/独立战争与外交吞并规则；`examples/sample-module` 作为第二消费方验证引擎独立性；EU4 数据/规则/`.gui`/脚本/FX/舰船/音乐源解析收归 `augustus-eu4` |
| **UI 单轨终态** | 全面收口至**单一 `poll_simulation()` / `world_committed` 失效流 + `UiRefreshController` + 有界只读查询（含 `macrobuilder.rs` / `ledger.rs` / `session/government.rs` 与联机非阻塞 `QueryCache`）+ L5 声明式运行时**，支持 `UiRuntime.register_templates_from` 伴生模板只读登记、`augustus/ui_overlays/*.json` 与动态帧 `scripted_gui` 覆盖；动态殖民领使用追加式渲染编号、政治调色板局部刷新与按渲染编号裁剪的战争迷雾可见性，属国/外交页复用原版吞并入口，中继入口使用独立 `UiSpec` 对话框；政府改革窗直绑 `countryreformview.gui`、顶栏进度与政府页五类政体图标（缺原版资产时提供 `UiSpec` 备用窗）；舰队面板补齐 `unitpanel_card.gui` 的兵种槽位、装载与空船位，地图按根名接入 `mapicons.gui` 四类图标与完整 `navy_combat_mapicon`，财政页以源驱动 `linechart` 折线呈现真实通胀历史（详见 3.7、3.8） |
| **FX 与内容视图** | `augustus-engine::vfs` 落实 `LayerKind::{Base, Dlc, Mod}` 与 `replace_paths` 遮蔽，`augustus-eu4/src/content.rs` 为适配层（`encoding.rs` 统一 `Utf8OrWindows1252` 解码兼容原版与汉化 Mod），会话持有共享 `Arc<ContentStack>`（`ContentView`）；`augustus-eu4` 保留 0 行 `.gdshader`，13 个动态 `.gdshader` 发射器集中于 `crates/augustus-godot/src/fx/`（含 `linechart` 折线源驱动转译；另有静态手写 `.gdshader`/`.gdshaderinc` 位于 `godot/`） |
| **玩家本地化口径** | 唯一解析链：EU4 原版英文词条优先，缺失或项目专有文案走项目英文 `.po`/`.yml` 结构化回退（`error_text.rs`）；零玩家可见硬编码中文 |
| **政府改革** | `augustus-core::government` 声明层（五类政体/改革层级/改革/等级/机制/旧制映射，零国家运行态）由 `augustus-eu4/src/script/governments.rs` 装配；`ScriptCatalog.government_rules` 经 `World::government_rules()` 读取，`World` 持有 `government_progress_rules` 与私有 `government_history`，`Country` 持有公开 `government` 与私有 `reform_progress_milli`；历史文件仅重放构造初始状态，月度 `215 Government` 节点（政治后、神罗前）按精确有理数推进进度与余数；只读报价、`EnactGovernmentReform`、五类脚本写效果统一暂存事务/钩子/整笔回滚，事件 56/57、`GovernmentOverview`/`GovernmentSummary`、和平 AI、联机公开/私有/列表投影与 `countryreformview.gui` 直绑（详见 3.2、3.8） |
| **政府机制（政府能力资源与交互）** | `augustus-core::government::mechanics` 定义资源、交互、修正窗口与支持性缺口，`augustus-eu4/src/script/government_mechanics.rs` 解析 `common/government_mechanics`（30 个机制、37 个资源、67 个交互 / 64 个唯一动作 ID）；`Country` 私有 `GovernmentMechanicState`（稀疏资源台账、共享冷却令牌与交互序号）随 `215 Government` 节点月初快照结算，支持定点/余数/钳制/冻结/端点边沿/整国回滚与君主继位/Pretender 重置；脚本触发器与写效果、`ModifierSource::GovernmentPower` 动态修正窗口、改革/等级与定时修正资源来源、静态修正链接及真实消费方（如 `EmbracementCost`）已接通；`UseGovernmentInteraction`（第 104 个命令）在整笔事务中处理费用、共享冷却、序号幂等、预检阻断与 `GovernmentInteractionUsed` 事件；`GovernmentMechanics` 查询、调试/MCP 操作、`CountryOwnPatch` bit 4 私有整行、事件线 58 与 `QueryCache` 私有失效域已接入；实际支持 6 个交互与 18 个资源，其余 61/19 按支持性缺口阻断，原版机制 UI、AI 主动使用与实机数值校准尚未接入（详见 3.2、3.6、3.8） |
| **模拟与存档** | 42 节点编译期日结 DAG + 24 位域 `DirtyDomains`（bits 0..23）+ 104 变体 `Command` + 59 变体 `EventKind` + `augustus-engine::compute` 常驻 Rayon 池 + `RuntimeDriver::{Local, NetHost, NetClient}` 三态驱动（`NetHost` 运行权威房间与房主 FoW 裁剪影子视图，`NetClient` 为零模拟瘦客户端）+ `MultiSeatFog` 多席防开图 + 动态殖民领（`C00..C74` / `DynamicCountryMeta`）、外交吞并与殖民领独立战争状态 + `SaveCodec` v13（`v1..v13` 迁移、静态国家与合法动态国家校验、`restore_annexations` 严格校验、`DiplomacyRules` 与独立战争守都分/属国关税与独立倾向偏置/`country_flag_dates` 随档恢复、政府公开政体/进度余额与私有履历随档保存与严格校验、旧档 11→12 按开局内容重建政府种子并恢复零余额/余数、12→13 为每国补空机制台账并严格校验非法机制状态（`save.invalid_mechanics`）、22 域 `StateFingerprint` 逐字节确定性一致）；`lockstep.rs`（`PROTOCOL_VERSION = 13` / `RULES_VERSION = 12` / `RANDOM_VERSION = 1`）仅服务于单机 `Local` 驱动、内容指纹校验与离线确定性验证；联机传输协议为 `TCP_PROTOCOL_VERSION_V4 = 4` |
| **公网中继** | `crates/augustus-net/src/relay/` 以纯 `std::net` + 同步 `rustls`（`ring` 提供者，零 `tokio`/`async-std`）实现主机与客端配对：`ConnectEndpoint` 支持直连 `host:port`、明文 `relay://host:port[/CODE]` 与同步 TLS `relays://host:port[/CODE]`，带超时 DNS 解析、SNI 校验及内置根证书/可选自定义 CA；主机注册获得 6 位房间码（`ABCDEFGHJKMNPQRSTUVWXYZ23456789`），中继只转发不透明 v4 字节，按来源 IP 限制房间配额并设每房人数/等待/空闲超时；入房与重连校验协议/规则/存档版本与内容指纹，不匹配时分别返回 `version_mismatch` / `content_mismatch` |
| **Debug 与 AI 协议** | `augustus-core::debug::protocol` 同时服务无头 `mcp`（13 工具，其中 `ui_inspect`/`ui_action` 仅限 `attached` 模式）与 Godot Loopback IPC（`--debug` / `--debug-ipc` 门控，生产默认态零开销）；`execute_command` 支持 `demand_independence` 与 `enact_government_reform`，`legal_actions` 在 `war:<TAG>` 作用域输出殖民领独立战争报价、在 `government` 作用域输出锁定报价的 `enact_government_reform` 动作，`query_state` 增加 `government` 与 `government_mechanics` 作用域并在 `country` 报告附带政府/机制摘要（机制仅当前玩家本国）；`legal_actions` 支持 `government_mechanics` 作用域（可带 `mechanic_id` 过滤）输出 `use_government_interaction` 报价；`execute_command` 支持 `use_government_interaction` 并严格校验完整报价快照；MCP 仍为 13 工具（仅更新描述，无新工具或独立余额接口）；和平 AI 在每月 1 日按权重确定性选择一个政府改革候选并提交同一锁定报价命令，政府机制 AI 决策尚未启用 |

### 1.4 仓库协作流程（GitHub Flow）
`main` 为唯一受保护主干，所有改动通过目标为 `main` 的 PR 合入，须通过 `Check (ubuntu-latest)` 与 `Check (windows-latest)` 双平台门禁。现行轻量化四层公共 CI 基线包含 `check_architecture.py`、工作区构建/格式/Clippy、`cargo test --workspace --locked` 215 项公开契约测试通过（另有 4 项本机 EU4 实机用例默认忽略，共 219 项；`augustus-engine` 10、`augustus-eu4` 45（含政府机制声明/装配/支持性与改革窗 GUI 适配）、`augustus-core` 105（集成 104：`government` 46、`save_migrations` 26、`script` 13、`estates_trade_culture` 4、`ages_and_disasters` 5、`hre_papacy_reformation` 6、`annexation_and_colonies` 4；库内 1）、`augustus-godot` 3、`mini_eu4` CLI 18、`augustus-net` 13（中继 1 + 合批/换席 6 + 机制 Record/事件/握手 6）、`mini_eu4` 进程内隐私 21）、`augustus-sample` 自检及 `scripts/godot_ci_check.py` 5 项 Godot headless 校验（另有本机只读 `scripts/verify_real_eu4.py` 实资产护栏，不进公共 CI）。遵循[《测试规范》](测试规范.md)，建议随代码改动配套高杠杆对外契约测试，在 PR 中逐条写明用途与故障注入红灯结果。坚持“接口即测试面”，不做逐 EU4 面板像素回归或引入重型测试插件（详见 [`CONTRIBUTING.md`](../CONTRIBUTING.md#4-提交-pr-前的本地门禁与四层测试基线)）。

---

## 2. 现行分层架构与 Crate 边界

### 2.1 分层架构图

```mermaid
flowchart TD
    External["外部只读内容（EU4 安装目录 / DLC / .mod / ZIP / launcher-v2.sqlite）"] --> VfsLayer

    subgraph EngineLayer["通用引擎原语 · crates/augustus-engine"]
        VfsLayer["vfs::ContentStack + ZipLayer\n(LayerKind::{Base, Dlc, Mod} / replace_paths)"]
        UiIr["ui::ir (UiDocument / UiNode / UiOverlayPatch)"]
        EngineBase["time / DirtyBits / SaveCodecError / ModuleDescriptor\nrng::RandomStream / modifier::ModifierAccumulator / compute"]
    end

    SampleMod["examples/sample-module\n(仅依赖 augustus-engine 的独立验证模块)"] --> EngineLayer

    subgraph ModuleLayer["EU4 内容与适配层 · crates/augustus-eu4"]
        ContentAdapt["content.rs 适配层 + assets/{mods,playset}.rs\n(ContentView / .mod 拓扑序 / 只读 SQLite)"]
        WorldLoader["OpeningWorld 与规则加载\n(多书签历史 / 战争 / lua_defines / Clausewitz 脚本)"]
        LocAndAssets["LocalisationCatalog / DDS / BMFont\nships.rs / music.rs"]
        Eu4UiAndFx["eu4_adapter.rs / overlay_patches.rs\nrich_text.rs / interface/fx/* (0 .gdshader)"]
    end

    subgraph CoreLayer["大战略模拟核心 · crates/augustus-core"]
        World["World 单一真相源\n(DirtyDomains 24 域 / WorldChangeLog)"]
        SyncAndFog["world/visibility.rs (MultiSeatFog)\nworld/sync.rs (席位基线/增量/修补) / query.rs (LedgerPolicy)\nworld/colonies + world/diplomacy/annexation"]
        CommandBus["Command (104 变体) / CommandError & EventSink"]
        SimKernel["42 节点 Simulation / lockstep (仅 Local/指纹/离线校验)"]
        ScriptKernel["script (TriBool / ScriptIndex / EffectStmt / TimedModifier / 定点变量 / EventTarget)"]
        SaveCodec["SaveCodec v13 (v1..v13 迁移 / debug_tainted)"]
        DebugProto["debug & debug::protocol"]
    end

    subgraph NetLayer["服务端权威传输层 · crates/augustus-net (纯 std::net 零 tokio/async-std)"]
        NetTransport["v4/{wire, link, codec, coalesce, room, client, transport}\nlobby / identity / relay/{endpoint, protocol, client, server}\n(TCP v4 + 同步 TLS 中继)"]
    end

    subgraph BridgeLayer["薄 GDExtension 桥接层 · crates/augustus-godot"]
        Session["AugustusSession\n(Local/NetHost/NetClient / QueryCache / poll_simulation / Debug IPC)"]
        MapRenderer["AugustusMapRenderer\n(256 宽 LUT / 脏省局部刷新 / ArmyMarkerDiff)"]
        AssetBridge["AugustusAssetBridge + fx/ (13 模块)\n(VarDictionary IR / mod_stack / .gdshader 发射)"]
    end

    subgraph FrontendLayer["Godot 表现层 · godot/"]
        UiRuntime["UiRefreshController + L5 运行时\n(UiRuntime / UiBuilder / UiView / UiScriptedOverlay / fx_shader.gd)"]
        ThinBinders["薄业务 Binder (Macrobuilder / Ledger / 联机大厅与聊天 / 5 处宿主面板)"]
        DebugShell["Debug Console/Hover + UiInspector/UiDriver + Mod 管理器"]
        MapView["2D/3D 地图视图、军队与 3D 舰船模型渲染"]
    end

    CliTool["apps/augustus-cli\n(map / ui / scripts-audit / headless-sim / mcp 13 工具)"]
    DedicatedServer["apps/augustus-server\n(零 tokio/rmcp 独立专用服 · serve / relay / probe)"]

    VfsLayer --> ContentAdapt
    ContentAdapt --> WorldLoader & LocAndAssets & Eu4UiAndFx
    UiIr --> Eu4UiAndFx
    EngineBase --> CoreLayer
    WorldLoader --> World & MapRenderer & DedicatedServer
    CoreLayer --> NetLayer & Session & CliTool & DedicatedServer
    NetLayer --> Session & DedicatedServer
    LocAndAssets & Eu4UiAndFx --> AssetBridge
    Session --> ThinBinders & MapView & DebugShell
    MapRenderer --> MapView
    AssetBridge --> UiRuntime
    UiRuntime --> ThinBinders & DebugShell
    CliTool -.->|Loopback HTTP/JSON-RPC| Session
```

### 2.2 Crate 职责与依赖禁令

| 层 / 目录 | 核心职责 | 允许直接依赖 | 严禁出现 |
| --- | --- | --- | --- |
| `crates/augustus-engine` | 通用 VFS（纯 Rust ZIP / `replace_paths`）、引擎无关 UI IR（`UiDocument`/`UiNode`/`UiOverlayPatch`）、基础时钟历法、`DirtyBits`、`SaveCodecError`、`ModuleDescriptor`、`rng::RandomStream`、泛型 `modifier::ModifierAccumulator`、`compute` 并行批处理与自适应分包器 | `crc32fast`, `flate2`, `rayon`, `serde`, `serde_json`, `tempfile`, `thiserror`, `zip`（纯 Rust 基础库） | `augustus-core`/`augustus-eu4`/`augustus-godot`/`godot`/`jomini`/`rust_decimal`、EU4 资源路径与扩展名、`GuiDocument`/`EU4_*`、`§`、非 `src/ui` UI 成员名与非注释 CJK |
| `crates/augustus-core` | 纯规则状态机、42 节点确定性日结、103 键 `ModifierKey`、统一 `Command`（104 变体）/结构化错误、59 变体 `EventKind`、24 域 `DirtyDomains`/`WorldChangeLog`、`MultiSeatFog` 多席视野、`world/sync.rs` 席位基线/增量/修补、`world/colonies/` 殖民与殖民领动态国家、殖民领独立战争（`CasusBelli::ColonialIndependence`/守都分/`DemandIndependence`）与四年事件脉冲、`government/mechanics.rs` 机制声明/支持性缺口与 `world/mechanics.rs` 机制私有台账/月结/交互事务/动态修正窗口、`world/government.rs` 政府运行态/月结进度/报价/不变量与 `government.rs` 声明类型、`world/diplomacy/annexation.rs` 外交吞并、`query.rs` 按需只读查询聚合（含 `LedgerPolicy`、`AgesOverview`、`DisastersOverview`、`EstatesOverview`、`GovernmentOverview`、`GovernmentSummary`、`GovernmentMechanics`、`HreOverview`、`PapacyOverview`、`FleetTradeMissionQuote`）、脚本核（`TriBool`/`ScriptIndex`/`EffectStmt`/政府与机制脚本触发/写效果/事务/定点变量/`EventTarget`）、叛军/思潮/任务树/政府改革/政府机制/时代专制/灾难/阶级王领/神罗/教廷/轻舰护航与文化晋升子系统、零开销 `EventSink`、`SaveCodec` v13（`v1..v13`、政府运行态与机制私有台账、`DiplomacyRules` 与动态国家/吞并/独立战争/旧档政府重建/机制严格校验）、`lockstep.rs`（`PROTOCOL_VERSION = 13` / `RULES_VERSION = 12`，仅单机 `Local` 驱动、内容指纹与离线确定性校验）、`debug::protocol` | `augustus-engine`, `pathfinding`, `rayon`, `rust_decimal`, `serde`, `serde_json`, `thiserror`（零 `jomini`、零 `tempfile`） | EU4 文件路径/精灵名、UI 成员（`tooltip`/`bbcode`/`sprite`/`texture_path`）、非注释 CJK 文案、Godot 类型 |
| `crates/augustus-net` | 纯 `std::net`（零 `tokio`/`async-std`）TCP v4 权威传输与房间引擎：`v4/{wire, link, codec, coalesce, room, client, transport}`、`lobby`、`identity` 与同步 `rustls` 中继 `relay/{endpoint, protocol, client, server}`，含 Deflate 分块基线/增量、慢客 `DeltaCoalescer` 合批、32 字节令牌 Hot Resync、Query RPC、直连/`relay://`/`relays://` 端点解析、6 位房间码配对、TLS 证书校验与中继配额/心跳/超时 | `augustus-core`, `flate2`, `getrandom`, `serde`, `serde_json`, `thiserror`, `rustls`, `rustls-pemfile`, `webpki-roots`, `subtle` | `tokio`/`async-std`/异步运行时、Godot 类型、UI 逻辑 |
| `crates/augustus-eu4` | 适配 `augustus-engine::vfs`、`encoding.rs` 统一 `Utf8OrWindows1252` 解码、`.mod` 拓扑排序与只读 `launcher-v2.sqlite` Playset、地图/多书签历史/战争/规则/DLC 加载、政府改革与政府机制声明装配（`common/governments`、`common/government_reforms`、`common/government_ranks`、`common/government_mechanics`、`pre_dharma_mapping`，含支持性检查、生成修正键收口与装配诊断）、`history/countries` 政府操作回放、机制相关初始修正子集回放与 `NGovernment`/`NCountry` 参数读取、`lua_defines`、Clausewitz 脚本编译器（参数化宏展开/统一修正解析/政府与机制触发和写效果/`CustomGuiDef::frames`/`common/on_actions` 四年脉冲与殖民领事件扩展）、殖民区/殖民规则、`common/cb_types`/`wargoal_types` 独立条款与 `common/static_modifiers` 属国/大型殖民领及机制引用修正解析、`LocalisationCatalog`、DDS/BMFont 解码、`.gui`/`.gfx` 适配（`eu4_adapter.rs`，含改革窗横向列表声明归一）、`overlay_patches.rs`、FX 源解析（`interface/fx/`）、`RichSegment` 编译、舰船模型（`assets/ships.rs`）与 `songs.txt` 音乐（`assets/music.rs`） | `augustus-engine`, `augustus-core`, `csv`, `image`, `jomini`, `rusqlite`, `serde`, `serde_json`, `thiserror`, `tempfile` | Godot 类型、`mock.rs` 假 `"0"`、任何 `.gdshader`/Godot shader 语法 |
| `crates/augustus-godot` | 类型转换、资源缓存、`ContentView` 会话共享、`RuntimeDriver::{Local, NetHost, NetClient}` 三态驱动（`NetClient` 零模拟只应用权威补丁）、`session/query_cache.rs` 非阻塞 `QueryCache`（政府查询脏域、机制查询私有失效域与过期/异席/回滚回复丢弃）、有界单趟读模型（`session/script_views.rs`、`session/read_models.rs`、`session/government.rs`、`macrobuilder.rs`、`ledger.rs`、`get_map_icons` 与通胀历史）、动态国家渲染编号/标签/半拼旗读模型、中继端点与房间码桥接、`mod_stack.rs`/`soldier_dlc.rs`/`ship_assets.rs`、`fx/`（13 模块 `.gdshader` 发射）、`error_text.rs`、`DebugIpcServer` | `augustus-engine`, `augustus-core`, `augustus-net`, `augustus-eu4`, `godot` | 规则运算、存档版本迁移逻辑、重复的 DDS/文本解析、`ZipReader` |
| `apps/augustus-cli` | `map`/`ui`（`inspect`/`window`）/`scripts-audit`（只读脚本覆盖率与未知键审计）/`headless-sim` 离线验证（`--mod`/`--overlays`/`--start-date`/`--bookmark`/`--no-scripts`）/`mcp` 13 工具（含政府机制查询、合法动作与交互执行描述，无新工具或独立余额接口；已移除 `augustus-lockstep` 与 `augustus-net` 依赖） | `augustus-core`, `augustus-eu4`, `base64`, `clap`, `rmcp`, `tokio`, `serde`, `serde_json`, `tempfile` | 进程内嵌入 Godot 运行时、`augustus-net` |
| `apps/augustus-server` | 零 `tokio` / 零 `rmcp` 独立无头专用服务端：`serve`（`HostKind::Dedicated`、直连或 `--relay` 中继开房、Room Operator、自动开局/定期干净 v13 自动存档、内置查询处理）、`relay`（独立明文/TLS 中继）与 `probe`（V1–V3 / V5 验收套件，V2 含动态国家、吞并与政府/机制隐私审计，V3 含政府增量/履历/月结、阶级总览弹窗 RPC 与机制带宽子项） | `augustus-core`, `augustus-net`, `augustus-eu4`, `clap`, `serde`, `serde_json`, `tempfile`, `rustls-pemfile` | `tokio`、`rmcp`、Godot 类型 |
| `examples/sample-module` | 最小非 EU4 示例模块（产出 `augustus-sample`），验证引擎独立性与存档往返 | `augustus-engine`, `serde`, `serde_json`, `tempfile`, `zip` | 同 `crates/augustus-engine` 纯净性禁令 |
| `godot/` | `UiRefreshController`、L5 声明式运行时（`godot/ui/runtime/`，含 `ui_scripted_overlay.gd` 与动态半拼旗缓存 `ui_flag_cache.gd`）、薄 Binder（`godot/scenes/game/binders/`，含属国吞并/殖民领与外交页吞并入口、政府改革窗 `eu4_government_reforms_view.gd`、顶栏进度与政府页政体图标）、独立 `UiSpec` 中继对话框（`lobby_relay_dialog.gd`）、启动器 Mod 管理器（`mod_manager_dialog.gd`）、调试壳（`godot/scenes/debug/`、`godot/ui/debug/`）、地图视图与动态国名排字、舰队兵牌（`navy_combat_mapicon`）/地图四类根图标（`mapicons.gui`）/财政通胀折线（`eu4_linechart.gd`） | 3 个 GDExtension 桥接类 | 未注册 `FileAccess`、任何 `ZIPReader` 直读、前端规则校验、Binder 深 `/` 路径或循环 `queue_free()`、手写 `1 << N`、裸连 `world_committed`、手写 `§` 解析、`JSON.parse_string`/`Expression`/`eval`、向原版 `.gui` 搬移/隐藏静态控件 |

### 2.3 已落地的引擎与模块边界（引擎原语抽离实况）

| 类别 | 已迁入 `crates/augustus-engine` 的通用原语 | 保留在 `crates/augustus-core` / `crates/augustus-eu4` |
| --- | --- | --- |
| 内容与 Mod | `vfs::{ContentStack, ContentLayer, ContentSource, ZipLayer, ResolvedAsset, LayerKind, MAX_ENTRY_BYTES}`、路径安全校验 | EU4 安装校验、`content.rs` 适配层、`assets/{mods,playset}.rs`、`.mod`/DLC/`default.map`/Clausewitz 历史回放、`lua_defines.rs` |
| 模拟与观测 | `ModuleDescriptor`、`time` 基础历法、`dirty::DirtyBits`、`save::SaveCodecError`、`rng::RandomStream`、泛型 `modifier::{ModifierValue, ModifierEntry, ModifierAccumulator, ModifierBreakdown}`（零 `rust_decimal`）、`compute::{BatchSize, map_batch, per_owner, propose_then_resolve, ordered, adaptive}`（纯 Rust `rayon`） | `augustus-core`（`World`/42 节点 `Simulation` DAG 与 `Lockstep` 暂缓抽离、`ModifierKey` 103 变体、`Command` 104 变体/`EventKind` 59 变体/`DirtyDomains` 24 域/`SaveCodec` v13/脚本核）与 `augustus-eu4` 规则装配 |
| UI 与资产 | 通用 UI IR（`ui::ir::{UiDocument, UiNode, UiOverlayPatch, apply_overlay_patches}`、`ui::value::UiValue` 7 变体） | `.gui`/`.gfx` 适配（`eu4_adapter.rs`）、`overlay_patches.rs`、DDS/BMFont、`rich_text.rs`、`.yml` 本地化、`interface/fx/*` |
| 地图渲染 | —（未迁入引擎） | `augustus-eu4` 地图资产解析与 `augustus-godot` `AugustusMapRenderer`（256 宽 LUT + `refresh_dirty_provinces`） |

---

## 3. 核心边界与运行机制

### 3.1 `ContentStack` 与会话级 `ContentView`（`crates/augustus-engine/src/vfs/` + `crates/augustus-eu4/src/content.rs`）

- **引擎 VFS 与 `replace_paths` 遮蔽**：`ContentStack` 实现已迁至 `crates/augustus-engine/src/vfs/`（含纯 Rust 线程安全 `ZipLayer` 与 `ResolvedAsset`），按 `LayerKind::{Base, Dlc, Mod}` 叠加；`augustus-eu4/src/content.rs` 作为适配层对接 EU4 安装与只读 Playset（`assets/playset.rs` 只读 `launcher-v2.sqlite`）及 `.mod` 拓扑排序（`assets/mods.rs`）。`stack.rs` 在读取、解析与目录枚举时均执行高层 `replace_paths` 遮蔽，阻断低层穿透。
- **会话共享视图**：`AugustusSession` 在预开局（`opening_content_view`）与正式会话持有共享不可变 `ContentView`（`Arc<ContentStack>`）；`AssetBridge::for_content` 与 `content_identity` 按内容视图代号建键缓存纹理、UI 文档与材质程序，消除单层/单根旁路。
- **地图、兵模、3D 舰船与音乐资产**：地图模型、`SoldierAssets`（`assets/soldiers.rs`）与 3D 舰船模型（`assets/ships.rs`、`ship_assets.rs`）开局时按挂载顺序解析并保留 `layer_id`；`AugustusAssetBridge` 异步读取模型与动画（`asset_bridge/async_reader.rs`），Godot 工作线程在内存中解码，主线程提交网格；`assets/music.rs` 解析 `songs.txt` 战时/殖民权重供播放器动态选曲。DDS 纹理由 Rust 按内容视图、来源层和虚拟路径缓存。

### 3.2 `World` 单一真相源、`Command` 与 `SaveCodec` v13（`crates/augustus-core`）

- **单一真相源与玩家文案口径**：`World` + `Simulation` 由模拟线程独占写权。核心错误枚举仅携带结构化载荷与稳定英文错误码；玩家可见文案统一走「EU4 原版英文词条优先 + 项目英文 `.po`/`.yml`（`command_errors_l_english.yml` / `tooltip_l_english.yml`）回退」，由 `error_text.rs` 渲染，UI 边界不透出开发诊断或硬编码中文。
- **瞬态 `DirtyDomains`（24 域）与 `EventSink`**：`crates/augustus-core/src/dirty.rs` 基于 `augustus-engine::dirty::DirtyBits` 维护 `CLOCK`、`TREASURY`、`MONARCH_PWR`、`MANPOWER`、`PROVINCE_ECO`、`CONSTRUCTION`、`MILITARY`、`DIPLOMACY`、`MODIFIERS`、`MAP_CONTROL`、`TRADE`、`SCRIPT`、`REBELS`（`1<<12`）、`INSTITUTIONS`（`1<<13`）、`MISSIONS`（`1<<14`）、`COLONIES`（`1<<15`）、`AGES`（`1<<16`）、`DISASTERS`（`1<<17`）、`ESTATES`（`1<<18`）、`HRE`（`1<<19`）、`PAPACY`（`1<<20`）、`DYNAMIC_COUNTRIES`（`1<<21`）、`GOVERNMENT`（`1<<22`，政府进度、政体、槽位或私有履历变化）、`GOVERNMENT_MECHANICS`（`1<<23`，政府机制私有资源、冻结、冷却或交互序号变化）（共 24 位域，bits `0..23`）。`WorldChangeLog` 为纯瞬态运行状态，绝不入档；`EventSink` 在传入 `None` 时零开销短路，开启调试后以有界环形缓冲按单调 `seq` 记录事件。
- **`SaveCodec` v13（`crates/augustus-core/src/save.rs`）**：只写入 `SAVE_SCHEMA_VERSION = 13`（`MIN_SUPPORTED_SAVE_SCHEMA_VERSION = 1`；`GOVERNMENT_SCHEMA_VERSION = 12`、`MECHANICS_SCHEMA_VERSION = 13`）；读取兼容 `v1 → v2 → … → v12 → v13` 逐级迁移（v5 纳入 `SavedGame.script: ScriptState`；v6 新增 `prestige_milli`、`legitimacy_milli`、`global_event_targets`、`event_targets` 与定点脚本变量；v7 纳入叛军 `rebels`、思潮 `institutions`、任务 `missions` 与殖民 `colonies`；v8 纳入时代 `ages`、灾难 `disasters` 与已启用宗教 `enabled_religions`；v9 纳入阶级 `estates` 状态；v10 纳入神罗 `hre`、教廷 `papacy` 与君主随机流 `monarch_rng`；v11 纳入 `DiplomacyRules`（补齐独立战争费用/守都分步长与上限/高独立倾向阈值字段）、动态国家元数据（`DynamicCountryMeta`，位于国家记录内）、进行中的外交吞并与外交声誉惩罚记录、属国关系 `tariff_delta_permille`/`liberty_delta`、`ScriptState.country_flag_dates` 与 `War.capital_score_milli`；v12 纳入国家公开政府（`Country.government`：政体、基础等级、各层槽位与旧制占位）、`Country.reform_progress_milli` 与私有 `government_history`（`ever`/`unlocked`/`opened`/`remainder`）；v13 纳入每国私有政府机制台账 `Country.government_mechanics`（资源余额/余数/冻结、共享冷却令牌到期日与交互序号）），旧档经迁移与 serde 默认值补齐缺失字段且 `DiplomacyRules` 缺失时回退到当前内容规则，版本常量为 `SAVE_SCHEMA_VERSION = 13` / `PROTOCOL_VERSION = 13` / `RULES_VERSION = 12`；旧档按存档日期补全时代与已启用宗教，缺思潮旧档读入按存档日期回放历史思潮、`v7` 及以上严格不回放，`v1..v8` 缺阶级旧档读入时按当前开局规则初始化守恒阶级与王领份额、`v1..v9` 缺神罗/教廷/君主随机流旧档由开局历史与已保存领土回填、`v10` 及以上直接校验并恢复，v13 通过 `NamedTempFile` + `sync_all()` + `persist()` 原子落盘。干净存档省略 `debug_tainted`，保持逐字节确定性一致（22 域 `StateFingerprint`；内容指纹以语义域纳入 `government_rules`（含机制语义字段）与 `government_progress_rules`（含发展度缩放参数），排除图标/配色/诊断、AI 权重与迁走的旧 per-tag 静态映射；状态指纹仍为 22 域，机制私有台账位于 `countries` 域、政府履历位于 `government_history` 域）；调试修改命令会传播 `debug_tainted = true`。
  - **v12 政府存档、迁移与严格恢复**：v12 新档保存公开政府、进度余额与私有履历；`v1..v11` 旧档解码时经 11→12 迁移，若旧档 JSON 已带非空政府字段/非零余额则直接拒绝解码；旧档标记为待重建，必须完成读档恢复与重新捕获后才能再次编码。恢复时旧档按开局内容重建静态国家政府种子，动态国家（不在开局内容内）在建国/登记时按唯一殖民政体候选初始化，余额与余数归零、履历按开局种子回填（缺行按当前状态补默认履历）。新档与国家/席位增量校验：无政府国家不得有进度余额或履历；有政府国家须有对应政体声明、非负余额、余数位于 `[0, 12_000)`、层槽数与声明层数一致、槽位只含本层声明改革且不重复、旧制占位合法且首槽为空、基础项不在槽内、当前已选项都在 `ever` 且对应层已开放、首层始终已开放、`ever`/`unlocked` 仅引用已知改革、有效等级合法，且履历键都指向已有国家；任一非法状态返回 `InvalidGovernment`（`save.invalid_government`）并拒绝载入。
  - **v13 机制存档、迁移与严格恢复**：v13 新档保存每国私有机制台账（稀疏资源行 `powers`、共享冷却令牌 `cooldowns`、`interaction_serial`）；默认余额行不写入稀疏表。`v1..v12` 旧档经 `12→13` 迁移为每国补入空台账（`powers: {}`、`cooldowns: {}`、`interaction_serial: 0`）并标记 `legacy_mechanics` 待恢复，若旧档 JSON 已带 `government_mechanics` 字段（含 `null`）则在解码阶段拒绝；旧档必须完成读档恢复与重新捕获后才能再次编码，恢复后机制台账为空。新档恢复逐国校验：机制/资源必须存在于最终声明且资源唯一；不得有空资源子表、越界真值、非规范余数（绝对值 < 1000 且与千分点商同号，零商允许正负余数）、冗余默认行；冷却令牌必须由交互声明、有正年限来源、到期日严格晚于存档日且不超过最大声明年限；任一非法状态返回 `InvalidMechanics`（`save.invalid_mechanics`）并整体拒绝载入。国家/席位增量同样校验机制状态与交互序号单调不减。
  - **v12 恢复校验（既有实体与外交）**：国家记录只接受内容静态国家全集与合法动态国家；额外国家必须使用 `C00..C74` 形式的殖民领标签（上限受原版 `MAX_COLONIAL_NATIONS` 约束，默认 75、硬上限 100），且 `DynamicCountryMeta` 的类型、母国标签（须为存档内已有国家且非自身）、殖民区（须存在于内容殖民区表）、非空国名键、成立日期不晚于存档日期与首都合法陆地全部通过校验；静态国家不得携带动态元数据。`restore_annexations()` 逐条校验进行中的吞并：被吞并国须为宗主国的附庸、属国建立日期距吞并开始日已满 `INTEGRATE_VASSAL_MIN_YEARS`、恰好由宗主国的一个 `AnnexingSubject` 外交官任务占用、开始日不晚于存档日期、总价至少 1 DIP 且已付进度不超过总价；外交声誉惩罚记录的标签须存在且到期日不超过存档日期加 `annexed_penalty_years` 期限。属国关系须满足 `|liberty_delta| <= 100`、名义关税（基础税率 + 关税偏置）落在 0–1000‰ 且仅殖民领属国可带关税偏置；`country_flag_dates` 中的旗标须仍在 `country_flags` 置位且日期不晚于存档日；殖民领独立战争须存在合法独立条款配置、攻方为守方的殖民领属国且 `|capital_score_milli| <= goal_cap_milli`，其他战争的 `capital_score_milli` 必须为 0。任一非法状态返回存档错误并拒绝载入。
- **大战略纵深子系统边界**：
  - **叛军与分离主义**：保留 `"REB"` 伪标签 + `RebelState` 派系映射 + 战术敌对/战斗配置双层抽象，零污染 `WarState`；隔离 `NATIVE_RAID_KIND` 仅地图显 `Native Uprising` 不入叛军面板。
  - **思潮与种田**：`InstitutionState` 与 `TechnologyLevel::expects_institution` 接入发源/月度传播/10% 自治修正发展度拥抱与科技惩罚，思潮地图模式（`institution_map.rs`）以 `I` 键轮换并按色阶渲染。
  - **任务树**：直接复用同一 `ScriptIndex` / `TriBool` / `EffectStmt` 管线（零第二套求值器）加载 228 份原版 `missions/*.txt`（1,422 分支 / 4,813 任务）。
  - **殖民与殖民领动态国家**：`ColonyState`、殖民区解析（`common/colonial_regions` 的 12 个原版有效殖民区、配色、条件国名模板与权重）、`colonial_goods.rs`（满 400 人口确定性抽定商品）、`TechnologyLevel::colonial_range`（与理念百分比 `ModifierKey::ColonialRange` 物理隔离）及超上限二次维护费；母国在同一殖民区达到 5 个核心城市时建立殖民领（`C00..C74`，`DynamicCountryMeta`），第 6 省起自动划转，10 个城市省触发 `large_colonial_nation` 修正；殖民领拥有本地化国名与配色、殖民区关税、50% 贸易权重转移、母国可配置的属国修正（`subject_nation`）、自治与独立倾向（属国关系保存关税偏置与独立倾向偏置并随档持久化），并对和平 AI 的殖民评估施加探索/距离/容量/维护费边界。`eu4_colonial_window.gd` 已清偿全部 6 处 UI 硬编码红线违例。
  - **殖民领独立战争与事件链**：`CasusBelli::ColonialIndependence` 仅限殖民领对宗主（由 `common/cb_types` 与 `wargoal_types` 声明独立条款，默认费用 22.5），`201 MonthlyDiplomacy` 每月按攻方首都控制方累计守都分（默认 ±0.4/月、±25 封顶）并计入战争分；`DemandIndependence`（`PeaceTerms.independence`）在战争分达标后移除属国关系、广播 `SubjectChanged` 并保留动态国家身份/国名/配色/半旗/领土，白和或宗主获胜保留属国关系；战争起止与和约后经 `sync_shared_sight` 重算共享视野，敌对宗主—殖民领对不互享视野与探索记忆；和平 AI 在独立倾向达到 `HIGH_LIBERTY_DESIRE`、双方和平且军力达标时发起独立战争。`common/on_actions` 的 `on_four_year_pulse` 每四年评估一次触发器完整且比较关税/独立倾向的殖民领事件，接通 `colonial_nation.1`–`.6`（关税过高、自由斗士与 `.5`/`.6` 叙事调度，`tooltip` 仅预览不结算），`.10` 起原住民/殖民战争系列与其余随机池按三值脚本逻辑降级；`add_tariff_value`/`add_liberty_desire` 写入属国偏置，`had_country_flag` 依据 `country_flag_dates` 判断连续天数。
  - **外交吞并**：`world/diplomacy/annexation.rs` 与 `DiplomacyState` 驱动附庸吞并：校验附庸类型、建属年限、好感、独立倾向、双方和平与空闲外交官；按属国当前发展度（剔除宗主已有核心省份）及 `DiplomaticAnnexationCost`、行政效率、`AllPowerCost` 重算总价；每月按基础 2 + 外交声誉 + 同宗教 +1 + 同文化组 +1 支付，战争、战斗、独立倾向超限、属国首都失守、无 DIP 或月速为 0 时暂停并保留已付进度；完成后并入省份（宗主核心、最低 60% 自治、要塞同步）、继承军队/舰队/殖民地与外交清理，给予威望与 10 年 `-3` 外交声誉修正；AI 在和平、无惩罚、DIP 充足时按独立倾向择优发起并协调外交官。
  - **动态国家与吞并联机同步**：`world/sync.rs` 以 `dynamic_countries` 列表按“已知目标或母国共享视野”下发动态国家元数据，以私有 `own_annexations` 仅向宗主国/属国席位与旁观者下发吞并进度；增量列表经 `ListPatch` 位图下发，当前 bit 27 为动态国家登记、bit 28 为私有吞并进度、bit 29 为仅限本国席位的私有 `country_flag_dates`、bit 30 为仅限本国/聚焦旁观者的私有 `own_government_history`（最高位为 30，bit 31 留空）；增量校验拒绝非法动态标签、无效元数据与未登记国家引用，失联动态国家重置为占位并清除残留修正，`ColonialNationFormed` 与吞并事件按当事方可见性过滤；宗主与殖民领独立战争期间互不共享视野（`sight_providers`、受益人表与抵达记忆过滤敌对宗主—殖民领对，宣战与和约时经 `sync_shared_sight` 重算）。
  - **时代与专制主义**：`AgeState` 驱动 4 个时代、30 条目标、44 项能力、50 年黄金时代与专制主义（行政效率/全点数折扣/纪律/属国自由渴望）；时代能力、黄金时代到期按视野公开同步，辉煌点与目标达成仅发给本国席位及聚焦该国的旁观者。
  - **灾难**：`DisasterState` 驱动 55 个原版灾难月度酝酿/爆发/月度事件/结束与叛军破国联动（依赖未实装子系统的专属灾难按三值脚本逻辑安全降级）；已爆发灾难按视野公开同步，酝酿进度仅发给本国席位及聚焦该国的旁观者。
  - **阶级、王领与特权**：`EstateState` 驱动王领 30% 开局与 100% 土地守恒、忠诚均衡与月度回归、影响力与三档加成、最多 6 槽特权授/撤、60 个月冷却互动与议程闭环及和平 AI 管理；联机中仅本国席位及聚焦该国的旁观者可见完整王领/忠诚/影响/议程/冷却，已知外国仅公开已授予特权，前端通过 `EstatesOverview`（`get_estates_overview`）按需查询。
  - **政府改革声明、装配与运行态所有权**：`augustus-core::government` 只定义声明与装配数据类型（`GovernmentRules`、`GovernmentDef`、`ReformTier`、`ReformDef`、`GovernmentRankDef`、`PreDharmaMapping`、`ReformHookSupport`、`GovernmentAssemblyReport`/`Issue`；机制声明、修正窗口与支持性类型位于 `government/mechanics.rs`，含 `GovernmentMechanicDef`、`MechanicPower`、`MechanicInteraction`、`SupportGapCode` 等，不保存国家运行态）；`augustus-eu4/src/script/{governments,government_mechanics}.rs` 装配 `common/governments`、`common/government_reforms`、`common/government_ranks`、`common/government_mechanics` 与 `pre_dharma_mapping`（同 ID 后声明整份覆盖；缺基础项/改革引用、基础项带钩子、层级歧义、旧制映射不完整、机制声明非法等进入装配诊断）。规则存入 `ScriptCatalog.government_rules`，经 `World::government_rules()` 读取；`World` 另持有 `government_progress_rules`（由 `world.rs` 读取 `defines.lua` 的 `NGovernment` 费用/年基础进度与 `NCountry.COUNTRY_DEVELOPMENT_SCALE` 参数，缺失用引擎默认值）与私有 `government_history`（`ever`/`unlocked`/`opened`/`remainder`）；`Country` 持有公开 `government: Option<GovernmentPublic>`（政体、基础等级、按层槽位与旧制占位）与私有 `reform_progress_milli`（非负千分点）。`world/history.rs` 按 `history/countries` 文件顺序回放 `government`、`government_rank`、`government_reform`/`add_government_reform`、`remove_government_reform` 构造初始状态，只构建状态、不执行改革效果、不扣进度、不运行 AI；未知/非法操作与跨文件历史冲突记诊断。机制相关历史仅装配机制/改革效果实际引用的初始国家修正（按 DLC/日期条件求值），依赖 `ai = no` 等席位条件的 `add_government_power` 记入 `history_requires_seat` 待补发集合，不在开局自动执行。旧 `CountryPresentation` 政府展示字段与 per-tag `institution_rules` 政府/改革映射保留为兼容回退/旧夹具种子，不进入正式政府运行态、内容指纹或 v13 政府/机制状态校验。`World::government_invariant_violations` 校验结构不变量；完整诊断与查询诊断不进入存档或指纹。
  - **月结进度、精确余数与只读报价**：每月 `215 Government` 节点位于 `204 Politics` 之后、`213 Hre` 之前，为每个有政府且拥有自有活跃陆地省份的国家推进进度：自治归一基础 = 年基础进度 ÷ 12 × 1 / (1 + 开发加权平均有效自治率)（总发展为 0 时用省份简单平均；无自有陆地跳过）；`ReformProgressGrowth` 千分比只作用于自治基础；固定月增 = 自有陆地建筑提供的 `MonthlyReformProgressBuilding` 之和 + 国家 `MonthlyReformProgress`；`MonthlyReformProgressModifier` 千分比最后统一作用。计算以精确有理数进行，年化净额只舍入一次至百万分点；月结按余额（千分点）× 12,000 + 余数 + 年化净额结转，负净额照常扣减并在合计不大于 0 时清零、不封顶，余数只在月结消费。`quote_government_reform` / `quote_government_next_tier` 与月结共用同一进度分解与有理数，输出行动（免费选择/付费推进/同层改选/已选）、锁定报价参数、隐藏与稳定阻断码、可负担性及预计月份/日期；不向客户端暴露隐藏候选、条件树或私有参数。`EnactGovernmentReform` 只允许可游玩国家提交，校验 `expected_government`/`expected_current`/`expected_cost_milli`（过期返回 `government.quote_changed`）并一次性扣除费用。
  - **脚本、统一暂存事务、阶级资格与事件**：脚本编译并执行政府触发器（`government`、`has_reform`、`have_had_reform`、`has_reform_on_level`、`has_government_mechanic`、`has_unlocked_government_reform`、`is_revolutionary`、`has_parliament`、`has_government_attribute`、`has_disabled_estate` 等与 `government_reform_progress`/`government_rank`/`reform_level` 指标）和五类写效果（`add_government_reform` 强制采用/替换、`remove_government_reform`、`change_government` 跨政体映射保留与失项钩子、`change_government_reform_progress` 有符号千分点增减、`unlock_government_reform` 永久许可）；`tooltip`/`log` 不执行，合法配套未实现动作（`lose_reforms`/`adopt_reform_progress`/`set_government_rank` 等）与政府写入同事务时整体拒绝为 `government.unsupported_companion`，含未支持语句的钩子会阻止采用/移除/跨制切换。改革/移除/跨制切换都在统一暂存事务（克隆世界 + 暂存 `EventSink`，成功才提交）中按“旧项 `removed_effect` → 槽位/政体提交 → 阶级资格重算（失格阶级土地并入王领、不可安全处置则拒绝，执行 `on_invalid` 效果）→ `GovernmentReformChanged`/`GovernmentChanged` 事件 → 新项 `effect`/旧项 `post_removed_effect` → 专制上限收敛一次与结构不变量复核”执行；递归移除报 `government.recursion_cycle`，任一步失败整笔回滚状态、费用、事件与变更日志。`EventKind` 共 59 变体（含政府改革变更、政体变更与机制交互事件），与动态等级/修正来源 `GovernmentReform { id }` / `GovernmentRank { rank }` 及机制窗口来源 `GovernmentPower { mechanic_id, power_id }` 一同进入生效修正聚合；革命与议会玩法尚未实装，只提供标志/资格门读取。
  - **AI、查询/调试与同步隐私**：和平 AI 在每月 1 日于最早缺失层筛选可见、可负担且动作为采用/推进的候选，按改革 `ai` 权重（未知零分支保守跳过，同权按声明顺序）选择一个提交锁定报价命令，并记录 trace/诊断。只读 `GovernmentOverview`（层级与可见候选）与 `GovernmentSummary`（顶栏轻量摘要）仅允许本国玩家席位及聚焦该国的旁观者查询，联机经 `QueryCache` 异步刷新并仅在 `GOVERNMENT|MODIFIERS` 变脏时标脏，旧请求/旧 tick 的晚到响应不会回滚更新读数；调试协议 `query_state` 支持 `government` 作用域并在 `country` 报告附带公开/本国政府状态（他国仅公开字段），`legal_actions` 支持 `government` 作用域输出锁定报价动作，`execute_command` 接受 `enact_government_reform`。联机投影：`CountryPublicPatch` bit 20 下发公开政府（仅已知国，含首次发现/重新发现）、`CountryOwnPatch` bit 3 下发本国进度余额（他国裁剪为 0）、`ListPatch` bit 30 下发私有 `own_government_history`（仅本国/聚焦该国的旁观者）；动态国家登记须携带显式公开政府字段，失联/遗忘/热基线重建清空政府/余额/履历，换席重置视图并丢弃旧目标补丁，事件 56/57 只发给对应本国/聚焦旁观者。内容指纹将政府规则语义与生效进度规则纳入独立域，排除图标/配色/诊断与旧静态映射；状态指纹新增 `government_history` 域（公开政府与国家余额位于 `countries` 域）。
  - **政府机制声明、支持性与缺口**：`common/government_mechanics` 声明经 `augustus-eu4/src/script/government_mechanics.rs` 解析并整份覆盖同 ID 声明，装配诊断覆盖非法根/资源/交互/修正窗口、重名资源/交互、跨机制同名资源生成键歧义、缺失 `cost_type` 或 `cost_type` 未指向本机制资源、改革引用的缺失机制等；`GovernmentRules::mechanic_support`/`power_support`/`interaction_support` 与 `ScriptCatalog` 版本做纯读支持性检查，按 `SupportGapCode`（`UnknownGate`、`UnsupportedKey`、`UnsupportedTrigger`、`UnsupportedEffect`、`UnsupportedCost`、`MissingCooldownSemantics`、`MissingCostAmount`、`EmptyModifier`、`UnverifiedSource`、`UnverifiedDevelopmentScaling`、`UnverifiedBipolarWindow`、`NumericCoverageGap` 等）与能力面区分阻断项与非阻断报告项。真实内容解析 30 个机制、37 个资源、67 个交互（64 个唯一动作 ID）；支持性检查通过 6 个交互与 18 个资源，其余 61 个交互 / 19 个资源按首个阻断码分类阻断（资源：`UnverifiedSource` 15、`UnsupportedKey` 3、`UnsupportedTrigger` 1；交互：`UnverifiedSource` 30、`UnsupportedTrigger` 17、`UnsupportedCost` 6、`UnsupportedKey` 4、`UnsupportedEffect` 2、`EmptyModifier` 2）。`tribal_federation_mechanic` 的 `tribal_allegiance` 通过声明支持但带 `unverified_development_scaling` 校准阻断，其 3 项交互均以 `UnsupportedCost` 阻断（幕府机制另 3 项）。
  - **政府机制状态、月结、冻结、端点与继任重置**：`Country` 私有 `GovernmentMechanicState`（`powers` 稀疏表、`cooldowns`、`interaction_serial`）以 `PowerBalance { value_milli, remainder_micro, frozen }` 保存余额：1 点 = 1000 毫点 = 1,000,000 微点，余数绝对值 < 1000 且与千分点商同号（零商允许正负余数），默认值行不落表；`validate_mechanic_state` 在存档与增量共用。`215 Government` 节点在 `settle_monthly_government` 后、`213 Hre` 前按月初快照为有自有陆地、非叛军、被当前改革层引用且资格为真的国家结算：月增 = 基础月增 + 君主技能月增（当前 `RULER_MONTHLY_MICRO_PER_SKILL = None`，该项为 0 并报告 `ruler_unverified`）+ 发展度缩放月增 + 计入的其它来源；`ReformProgressGrowth` 等改革进度字段不参与机制；定时修正、改革/等级 `power_values` 与其它机制窗口 `power_values` 汇入来源分解；`increases_with_global = no` 时抑制其它月增来源；冻结跳过月增且拒绝增/设/消费，`Reset` 与继任重置保留冻结；真值按声明 `[min, max]` 钳制，越界截断标记 `capped`，不额外封顶；月结写入仅在余额/余数/冻结变化时落表，所有国家的月结计划先基于同一月初状态计算再应用。资源从内部跨入上/下界时触发 `on_max_reached`/`on_min_reached` 端点（已在界内不重复触发），脚本写入、月结与交互扣费共用边沿判定；含端点的月结整国在克隆世界 + 暂存事件的事务中执行，失败整国回滚并记 `mechanic.endpoint_failed` 诊断；端点递归同边沿返回 `mechanic.cycle`。君主自然驾崩（`204 Politics`）与 Pretender 叛军满足要求后继位时调用 `on_ruler_changed`，仅重置已授予且声明 `reset_on_new_ruler = yes` 的已支持资源到钳制后的声明初值、余数归零，保留冻结与冷却且不触发端点、不消耗君主随机流（Pretender 技能仍用叛军随机流）。
  - **政府机制脚本读写、动态修正与静态链接**：触发器 `has_government_power`（毫点阈值，比较精确微点真值；未授予为假，未知/未支持/校准阻断为未知）、`government_power_frozen`、`local_autonomy_above_min`（省份作用域，有效自治减下限：首都为 0、非核心取非核心下限，仅陆地省）；效果 `add_government_power`/`set_government_power`/`freeze_government_power`/`unfreeze_government_power`（严格解析 `mechanic_type`/`power_type`/`value`，写操作共用稀疏表、边界钳制与端点判定，冻结时拒绝增/设）、`add_local_autonomy_no_authority_effect`（仅自有非首都陆地省，静默调整原始自治值并钳制 0–100%，不走手动自治的冷却、专制与叛乱惩罚）；交互效果树在扣费前递归预检未支持效果、钩子可执行性、端点环与缺定义，未声明费用的负向资源写入/外部扣款按 `UnsupportedCost` 阻断。`ModifierSource::GovernmentPower { mechanic_id, power_id }` 将已授予、已支持且未命中校准阻断的资源修正窗口（`scaled`/`reverse_scaled`/`range`，按当前余额真值计算比例，缩放窗口受 `extend_beyond_value` 与触发器门控，递归窗口有栈防环）接入统一 `ModifierAccumulator`，由 `EmbracementCost`、`AllPowerCost` 等真实消费方读取；定时修正、改革与等级也可携带 `power_values` 注入资源月增/增益来源。`common/static_modifiers` 中仅装配被机制/改革效果引用的修正，跨目录同名修正标记歧义并阻断引用动作，未映射键（如 `yearly_corruption`）只报告非阻断数值覆盖缺口；`monthly_<power>` 与 `<power>_gain_modifier` 仅在资源 ID 全局唯一时解析，未接入来源目录中的非零生成键按 `UnverifiedSource` 阻断该资源。
  - **政府机制交互事务、命令与事件**：`UseGovernmentInteraction`（第 104 个 `Command` 变体）只允许可游玩国家提交本国动作，载荷携带 `mechanic_id`、`interaction_id` 与完整 `InteractionExpectation`（当前政体、交互序号、支付快照 `None` 或资源/费用/余额/余数、归一冷却令牌、未到期可用日与冷却年限）。报价 `quote_government_interaction` 与提交、查询、`legal_actions` 共用同一函数：资格门与支持性先于触发器；触发器在扣款前求值、效果在扣款后执行；费用按精确毫点扣除并校验冻结/余额不足；`cooldown_years` 缺失按 `MissingCooldownSemantics` 阻断，0 年不写冷却，正年限写 `date + years × 12 月` 的共享令牌（显式 `cooldown_token` 优先，否则动作 ID），同令牌跨交互共享；成功提交递增 `interaction_serial`。提交时过期 `ready_on` 归一为 `None` 后与当前报价逐字段比较，不匹配返回 `mechanic.stale_quote`；动作效果无任何可观测变更（变更日志未推进）返回 `mechanic.unsupported_effect`。整个提交在克隆世界 + 暂存事件中执行，失败整笔回滚费用、冷却、序号、效果、事件与随机流；成功广播 `GovernmentInteractionUsed { country, mechanic_id, interaction_id }`（`EventKind`/`EventType` 第 59 变体、联机事件线 58，仅国家与动作名、不含账本/费用/余额）。日初 `105 TimedModifiers` 清理到期冷却并标脏 `GOVERNMENT_MECHANICS`。
  - **政府机制查询/调试/MCP、联机隐私与探针子项**：`QueryRequest::GovernmentMechanics` 无目标国家参数，只返回当前玩家本国机制（观察焦点只读可看报价但 `can_submit = false`；无焦点或未知焦点返回 `NoCountry`；`LedgerPolicy::Limited` 不削弱本国视图），`QueryCache` 以 `GOVERNMENT_MECHANICS | GOVERNMENT | MODIFIERS | SCRIPT` 为私有失效域并按席位 tick/epoch 丢弃过期、异席、切席与 reset 后的迟到回复。调试协议 `query_state` 支持 `government_mechanics` 作用域（仅当前玩家、无参数）并在 `country` 报告附带轻量机制摘要；`legal_actions` 在 `government_mechanics` 作用域（可选 `mechanic_id` 过滤）输出带报价与 `can_submit` 的 `use_government_interaction`；`execute_command` 接受 `use_government_interaction` 并严格校验 `expected` 形状；观察者席位只读不可提交；MCP 仍为 13 工具，仅更新上述工具描述，无新工具或独立余额端点。联机投影：公开政府字段位于 `CountryPublicPatch` bits 0..20（bit 20 为公开政府）；机制私有台账为 `CountryOwnPatch` bit 4（`government_mechanics` 整行，只发本国席位及聚焦该国的旁观者，他国裁剪为空）；`ListPatch` 最高 bit 30 为私有 `own_government_history`，bit 31 留空；机制 `Record` 使用 `WireDictionary` 中的机制/资源/动作/冷却令牌名与帧内动态符号编码序号、稀疏余额与冷却日期，解码校验重复、计数边界、非法布尔与 `i16` 余数溢出，增量/恢复再由 `validate_mechanic_state` 拒绝越界真值与非规范余数；遗忘清空私有台账、重新发现只投影公开状态、换席与聚焦切换重建基线并清空待合批/事件环、Resume 不跨视图重放；`CoalescedDelta` 合并 `CountryOwnPatch` 时机制整行按最新值覆盖而非并集，事件按序追加且不同目标拒绝合并；事件 58 仅发给对应本国与聚焦旁观者。专用服 `probe` 的机制子项在 V2 校验上述私有基线/增量/查询/只读观察者/旧报价拒绝/热重连恢复与事件 58 隔离（机制查询与增量 ≤ 64 KiB），在 V3 追加 365 天机制带宽子项（多机制状态行、共享冷却令牌与长历史场景；2 次基线、普通日均 ≤ 2,500 B/day、月首峰值 ≤ 15,000 B、热基线 ≤ 250,000 B、8 客户端等效带宽 < 1.5 Mbps、查询 ≤ 64 KiB、重型启动基线 ≤ 250,000 B 且私有载荷 > 0）；V1 慢客 60 秒截止与 3% 差异阈值未放宽（共享机高负载下可能逼近截止）。
  - **神圣罗马帝国（HRE）**：`HreState` 驱动皇帝选举（选帝侯投票、投票冷却与君主死亡换届重选）、帝国权威月度增减、双轨帝国改革颁布、加入/退出帝国、省份入/出帝国、授/撤选帝侯、自由市、宗教同盟与帝国解散，前端通过 `HreOverview`（`get_hre_overview`）按需查询；联机中帝国全局状态（皇帝、权威、已颁布改革、官方信仰、宗教锁/和约、世袭与解散）公开同步，选帝侯、投票、自由市与宗教同盟成员按已知国过滤，选帝侯投票冷却仅发给本国席位及聚焦该国的旁观者。
  - **教廷与动态宗教改革欲望**：`PapacyState` 驱动教廷控制者争夺、教廷国库、9 项教廷互动（按条件过滤）与赦罪券、黄金诏书、十字军/绝罚、枢机主教省份与动态宗教改革欲望（`reform_desire`）及新教/改革宗启用与改革中心传播（驱动宗教改革时代自动衔接），前端通过 `PapacyOverview`（`get_papacy_overview`）按需查询；联机中教廷控制者、教廷国库、改革欲望、当前黄金诏书与十字军目标公开同步，绝罚对象与他国教廷投资额按已知国过滤，枢机省与改革中心按已探索省份过滤，自身教廷影响力与赦罪券到期仅发给本国席位及聚焦该国的旁观者。
  - **轻舰护航与文化晋升**：`NavalState` 支持轻舰护航贸易巡航（`AssignFleetProtectTrade` / `CancelFleetMission`）与 `FleetTradeMissionQuote` 报价校验（校验舰队归属与已探索节点，护航舰队按视野裁剪）；`PromoteCulture` / `DemoteCulture` 支持基于发展度门槛与接受文化槽位上限的晋升/降级及 5 年降级叛乱惩罚。

### 3.3 三类 GDExtension 桥接组件（`crates/augustus-godot`）

`godot/autoload/game_session.gd` 持有三个职责分离的 `GodotClass` 实例（禁止合并为 God Object）：

| 桥接类 | 核心模块 | 职责与主要接口 |
| --- | --- | --- |
| **`AugustusSession`** | `session.rs`、`session/{read_models,runtime,runtime/network,network,query_cache,ui_version,land_combat,script_views,government}.rs`、`macrobuilder.rs`、`ledger.rs`、`tooltip.rs`、`debug_ipc.rs`、`save.rs`、`info.rs`、`economy.rs`、`military*.rs`、`naval.rs`、`war_overview.rs` 等 | 会话与开局/存档生命周期（`begin_opening`/`finish_opening`/`start_game`/`save_game`/`load_saved_game`）；`RuntimeDriver::{Local, NetHost, NetClient}` 三态模拟驱动（`NetHost` 运行权威房间与 FoW 影子视图，`NetClient` 零模拟只应用补丁）、直连或 `ConnectEndpoint` 中继开房/入房、房间大厅/聊天/踢人/重同步接口与房间码/分享串通知；非阻塞 `QueryCache`（Stale-While-Revalidate，含政府总览/摘要与机制查询私有失效域，过期/异席/切席/重置回复丢弃）；异步命令派发（`dispatch_command`，含 `enact_government_reform`/`use_government_interaction`）；单轨失效流 `poll_simulation()` 与 `DIRTY_*`（含 `DIRTY_SCRIPT`、`DIRTY_DYNAMIC_COUNTRIES`、`DIRTY_GOVERNMENT`）常量；按需 `get_tooltip`；单趟有界只读查询（含政府总览/摘要、政府机制、脚本、Macrobuilder、Ledger、属国吞并/殖民领与动态国旗读模型、`get_map_icons` 与本国 40 个月通胀历史采样）；受控 Debug/IPC 接口 |
| **`AugustusMapRenderer`** | `map_renderer.rs`、`terrain_textures.rs`、`political_map.rs` | 地图/地形/水体/边界纹理、地表细节（`get_surface_details`）、256 宽政治调色板 LUT 与 `refresh_dirty_provinces` 局部脏刷新、探索迷雾与 `ArmyMarkerDiff`；动态国家未进入本帧渲染编号表时保持无效归属并回退默认底色 |
| **`AugustusAssetBridge`** | `asset_bridge.rs`、`asset_bridge/async_reader.rs`、`mod_stack.rs`、`soldier_dlc.rs`、`fx/`（13 模块） | 按内容视图缓存原生 `VarDictionary` `UiDocument` IR（`load_ui_document` + `load_overlay_patches`）、`ImageTexture`、BMFont 字体、颜色表、本地化（`localise_eu4` / `localisation_source`）、富文本编译（`compile_rich_text` / `localise_rich_text`）、书签/DLC/Mod 查询，以及动态 `.gdshader` 组装输出（含 `linechart` 折线源驱动转译、`linecharttype` 精灵尺寸/线宽与 DXT1 透明点击层 alpha 修复） |

### 3.4 UI 单轨运行时与 FX 组装（L1–L5）

1. **L1–L3 · 单一失效流与统一刷新控制器**：
   - `GameSession._process` 每帧调用一次 `session.poll_simulation()`，取得 `batch.change`（含 `epoch`、`revision`、`dirty_domains`、`dirty_countries`、`dirty_provinces`、`date_changed`、`month_ticked`、`reset`、`clock_changed`）及 `replies` 回执，发出 `world_committed(change)`。
   - 页面不裸连 `world_committed`，统一向 `GameSession.ui_refresh`（`UiRefreshController`）注册逻辑锚点、过滤函数（使用 `AugustusSession.DIRTY_*`）与刷新回调，自动处理可见性休眠/唤醒、同帧合批、重置全刷与可选尾端节流。
2. **L4 · 按需 Tooltip 与有界读模型**：
   - 面板按需调用 `session` 有界只读查询获取数据；所有悬停提示统一经 `UiTooltipManager`（`godot/ui/runtime/ui_tooltip_manager.gd`，`CanvasLayer(layer=100)`，最大 4 层嵌套锁定、循环链接拦截与四象限避边）对接 Rust `get_tooltip`。
3. **L5 · 引擎无关 IR、保留式构建器与安全着色器编译**：
   - `augustus-engine/src/ui/ir.rs` 定义 `UiDocument`/`UiNode`/`UiOverlayPatch` 及 `apply_overlay_patches`，`eu4_adapter.rs` 负责 `.gui` 降级，原生页通过 `UiSpec` 构造同构 IR，共享 `UiRuntime`（含 `register_templates_from` 伴生模板只读登记，支持 `macrobuildinterface_override.gui` + `macrobuildinterface.gui` 等组合挂载且不修改模板字典）、`UiBuilder`、`UiView`（$O(1)$ 逻辑名索引 + 别名 + `mount_template`/`move_template`）与 4 模式 `UiListController`（`POOLED`/`GRID`/`VIRTUAL`/`OVERLAPPING`）。
   - `scripted_gui` 数据流：`ScriptCatalog`（`augustus-eu4/src/script/custom_gui.rs`）→ `session/script_views.rs` → `augustus/ui_overlays/*.json` 经 `apply_overlay_patches` 注入 → `UiRuntime.register_dynamic_overlay` + `ui_scripted_overlay.gd` 按作用域挂接到 5 处宿主面板。
   - `UiRichText` 消费 Rust 编译的 `RichSegment`，用 `add_text` 防止 BBCode 注入（颜色只解析一次）。
   - `godot/ui/runtime/fx_shader.gd` 作为唯一动态着色器编译器，以 `candidate()` 注入哨兵 uniform `augustus_candidate_uniform` 校验模式与必需采样器/参数，headless 或校验失败时安全退回内置材质。

### 3.5 动态国家、外交吞并与公网中继界面

- **动态殖民领即时刷新**：`AugustusSession` 为运行时新增的动态国家按 `max_id + 1` 追加渲染编号（不重排既有编号），新殖民领的领土立即进入政治调色板 LUT 局部刷新；地图排字为动态国家生成首都标签与完整本地化合成国名（领土不足以排字时在首都附近海面合成），战争迷雾可见性掩码按最大渲染编号开表并按渲染编号裁剪，未探索殖民领的省份、国名与标签不泄露。
- **殖民领半拼旗缓存**：`godot/ui/runtime/ui_flag_cache.gd` 在缺少 `gfx/flags/<tag>.tga` 时为动态殖民领按母国旗面左半与殖民领配色右半合成半拼旗并缓存；盾徽/旗面请求先登记或回查 `get_dynamic_country_flag` 元数据，避免重复合成。
- **属国页与外交页吞并入口**：`eu4_subjects_view.gd` 直绑 `countrysubjectsview.gui`，在行与详情中展示殖民领标识、殖民区、关税及吞并进度/暂停原因/预计完成日期，并复用原版 `subject_interaction_window` 模板承载吞并/取消操作；`eu4_diplomacy_page.gd` 在 `influence` 行动组复用原版 `ANNEXVASSAL`/`CANCELANNEX` 行。两个页面的吞并报价只读本国影子世界中的属国关系与私有进度，联机中不依赖公开 Query 动作集；错误码映射到原版本地化文案，无原版资产时提供 `UiSpec` 备用操作。
- **中继入口与 `.gui` 零搬移**：原版 `multiplayer_menu.gui` 的地址栏继续接受直连 `host:port` 与 `relay://host:port[/CODE]`、`relays://host:port[/CODE]` URI；`multiplayer_menu.gd` 另以 F2 打开独立 `UiSpec` 对话框 `lobby_relay_dialog.gd`（地址/房间码/TLS 预览与校验），`lobby_multiplayer.gd` 在大厅聊天与校验面板显示并复制 6 位房间码；不向原版 `.gui` 增删、搬移或隐藏静态控件。

### 3.6 调试与 AI 可游玩协议（Debug / Loopback IPC / MCP）

- **生产零开销**：未传 `--debug` / `--debug-ipc` 时，不监听端口、不留事件历史、核心拒绝全部调试命令（`debug.disabled`）。
- **Loopback IPC 安全边界**：`DebugIpcServer` 仅绑定 `127.0.0.1:0`，生成 256-bit 随机令牌写入 `<debug-dir>/ipc.json`，校验 `X-Augustus-Token`（单请求头 ≤ 8 KB、体 ≤ 1 MB），后台监听线程仅入队容量 16 的有界队列，由 Godot 主线程轮询处理；`session_save`/`session_load` 通过 `canonicalize` 严格沙箱于 `<debug-dir>/saves/`；任何改状态调试命令置位 `debug_tainted = true` 并显示右上角 `DEBUG` 徽标（`augustus-cli headless-sim` 默认拒读受污染存档，须显式 `--allow-debug-save`）。
- **局内壳与 `mcp` 13 工具**：`debug_console.gd`（`` ` ``/`F10`）、`debug_hover.gd`（`F9` + `Alt`）、`UiInspector` / `UiDriver` 与 `augustus mcp` 共用 `augustus-core::debug::protocol`。前 11 个工具（`session_start`、`session_save`、`session_load`、`observe_summary`、`query_state`、`legal_actions`、`poll_events`、`execute_command`、`advance`、`debug_exec`、`screenshot`）在 `headless` 与 `attached` 双模式下语义一致；`ui_inspect` 与 `ui_action` 仅限 `attached` 模式（否则返回 `ui.requires_attached_mode`）。`execute_command` 支持 `demand_independence`、`enact_government_reform` 与 `use_government_interaction`；`legal_actions` 在 `war:<TAG>` 作用域输出 `declare_war` 与殖民领独立战争攻方领袖的 `demand_independence` 报价及战争分不足错误，在 `government` 作用域按可见候选输出 `enact_government_reform` 及锁定报价参数，在 `government_mechanics` 作用域（可选 `mechanic_id` 过滤）输出带报价、`can_submit` 与阻断码的 `use_government_interaction`；`query_state` 支持 `government` 与 `government_mechanics` 作用域（后者仅当前玩家、无参数）并在 `country` 报告附带政府状态与仅本国的轻量机制摘要，他国仅返回公开政体与槽位摘要、本国返回完整摘要与报价进度；`use_government_interaction` 严格校验 `expected` 快照形状，观察者席位只读不可提交；MCP 仍为 13 工具，仅更新上述描述，无新工具或独立余额接口；政府机制 AI 决策尚未启用。

### 3.7 舰队兵牌、地图图标与财政通胀折线

- **舰队面板与海战兵牌**：`eu4_fleet_view.gd` 补齐 `unitpanel_card.gui` 的 `naval_units`（四类船数与原版槽位提示）、`embarked_unit`（装载数、空余船位与 `EMBARKED_UNITS`/`EMBARKED_UNITS_FREE_SLOTS` 提示）与 `unitstrength_ship`（舰数）；`ship_assets.rs` 的舰队标记补充阵营 `stance` 与海战对手的舰数/平均士气，`fleet_markers.gd` 以完整 `navy_combat_mapicon` 渲染攻守盾徽、关系框、舰数与士气条（普通舰队沿用 `navy_mapicon`），并在可见舰队海战兵牌或陆军兵牌已承载时隐藏重复的陆/海战斗地图图标。
- **地图图标**：`map_markers.gd` 按根名接入 `mapicons.gui` 的 `fort_mapicon`、`construction_progress_mapicon`、`trade_mapicon` 与 `battle_mapicon` 四类模板，消费 `AugustusSession::get_map_icons` 的只读模型（按玩家视野裁剪的要塞、建筑/征兵/造船进度、贸易节点价值/影响力/商人/护航轻舰/潜力条与陆海战斗）；进度条统一复用 `ui_progress.gd` 的 `TextureProgressBar` 挂载，点击贸易节点打开贸易页，图标按地图投影定位并在陆军兵牌或舰队海战兵牌已承载时去重。
- **财政通胀折线**：`fx/progress.rs` 将原版 `linechart` FX 源转译为 `canvas_item` 着色器并经 `fx_shader.gd` 候选编译；`eu4_linechart.gd` 读取 `linecharttype` 精灵声明的线宽并绘制最多 40 个采样的折线；会话按本国逐月记录 `(年, 月, 通胀率)`（同月更新为最新值，读档、返回主菜单与重开时清空），经济页展示 `inflation_info` 百分比与 `inflation_linechart` 折线（不再隐藏）。
- **贴图与构建器修复**：`asset_bridge.rs` 对 DXT1 透明模式（`color0 <= color1`）的索引 3 补齐 `alpha = 0`，恢复原版透明点击层热区；`ui_builder.gd` 使帧切片覆盖所有布局、非根 `CENTER` 子控件按父中心定位（文档根与模板根仍按中心对齐自身）、带贴图按钮不再强制 `flat`；按钮着色器表达式补齐 `int`/`ivec` 强转、数组下标、`rgba`/`xyzw` swizzle 与 `mul`。

### 3.8 政府改革界面、查询门控与错误文案

- **原版 `countryreformview.gui` 直绑**：`eu4_government_reforms_view.gd` 在 `godot/scenes/game/game.gd` 中常驻并挂到菜单层，消费 `get_government_overview()` 的总览模型，按原版模板 `gov_view_reform_select`、`gov_view_reform_entry` 与 `gov_view_reform_level_entry_1..4` 挂载层级/候选、当前选中修正与说明、进度条（复用 `ui_progress.gd` 的 `TextureProgressBar` 挂载）、`reform_upgrades_available`/`reform_upgrades_next`、确认对话框与返回按钮；`expand_administration_button` 保持禁用并提示尚未支持；`eu4_adapter.rs` 仅将 `countryreformview.gui` 中声明为 `horizontal = 2` 的行列表框归一为运行时横向列表，不改坐标、模板尺寸或其他静态控件。
- **顶栏与政府页**：`topbar_binder.gd` 绑定 `government_reforms_button` 与 `government_reforms_progress`，以真实进度余额/下一费用或末层状态驱动进度条与提示，无政府内容时禁用按钮并走英文回退提示；`eu4_country_politics_page.gd` 在政府页展示 `government_type_icon` 五类政体图标帧、政体名与等级名。图标帧以原版 `countrytechnologyview.gui` 声明为主（君主/共和/部落），神权/原住民按五帧美术互补定位并在界面保留核对提示，尚未经原版实机核对。
- **备用窗口、错误与加载门控**：无原版改革窗资源时使用 `UiSpec` 备用窗展示政体、等级、进度、下一层与可见候选并支持确认提交；玩家文案优先读取 EU4 原版英文词条，缺失时走 `tooltip_l_english.yml`、`command_errors_l_english.yml` 与 `project_en.po` 回退，结构化政府错误码统一映射英文提示。联机中 `get_government_overview()`/`get_government_summary()` 经 `QueryCache` 异步请求，缓存未命中时返回加载态而非伪造空候选，过期回复不覆盖更新读数。
- **政府机制界面暂缓**：政府机制的数据解析、支持性检查、只读查询 RPC、调试协议与 MCP 操作已接入，但原版机制条、交互模板与独立机制面板 UI 尚未接入（暂缓，待后续单独实机接入）；`government_mechanics/*` 仍列在 GUI 余项清单中，不以占位控件冒充可用界面。

---

## 4. 不可突破的架构铁律与自动化门禁索引

### 4.1 10 条核心架构铁律

1. **单一真相源**：可变游戏状态只存于 `augustus-core::World` 与 `Simulation`，前端/桥接层/CLI 不维护第二份可写业务状态。
2. **核心纯净性**：`crates/augustus-core/src/` 严禁 UI 成员名、非注释 CJK 文案或退化符号；错误统一使用结构化英文错误码。
3. **单一内容与资产入口**：除登记的本地 FileAccess 操作外，`godot/` 严禁 `FileAccess`/`ZIPReader` 直读本地或 EU4 文件，`augustus-godot` 禁用 `ZipReader`，统一走 `augustus-engine::vfs` + `AugustusAssetBridge`。
4. **Shader、引擎与 IR 边界纯净**：`crates/augustus-eu4/src/` 严禁出现 `.gdshader` 或 Godot 着色器语法；`crates/augustus-engine` 与 `examples/sample-module` 严禁依赖 `augustus-core`/`augustus-eu4`/`augustus-godot`/`godot`/`jomini` 或泄漏 EU4 资源路径、`GuiDocument`/`EU4_*`、`§` 色码及非 `src/ui` UI 成员名与非注释 CJK。
5. **禁止 God Object 与重复加载**：三大桥接类职责保持分离；`ContentView` 与 `AssetBridge` 按内容视图去重缓存；`country_select.gd` ≤ **450 行**。
6. **零空壳与零退役回流**：严禁铺设未接规则的空壳面板或孤儿玩法脚本，严禁恢复 `FORBIDDEN_PATHS` 与 `RETIRED_SYMBOLS`。
7. **松耦合容错绑定**：`godot/scenes/game/binders/` 严禁出现含 `/` 的 `get_node`/`$` 深路径；只按逻辑 `name` 经 `UiView` 操作控件并静默容忍缺失。`move_template` 仅允许移动已挂载的动态模板实例，`place_template` 仅允许动态模板实例或顶层根窗口在自身运行时内就地停靠。两者均拒绝搬移原版 `.gui` 静态子控件。需求与生效的原版 `.gui` 父子层级、显示条件或槽位归属冲突时，必须立即停工上报维护者确认，禁止私改父节点、隐藏无关控件借位或用外置补丁强加入口。
8. **增量列表复用**：`godot/scenes/**/*.gd` 严禁在 `for` 循环体内调用 `.free()`/`.queue_free()`；动态列表使用 `UiView.bind_keyed_list` / `UiListController`。
9. **单轨刷新与统一色码**：禁止在 `godot/scenes/game/` 手写 `1 << N` 位掩码（一律 `AugustusSession.DIRTY_*`）；禁止绕开 `UiRefreshController` 裸连 `world_committed`；禁止在 `godot/scenes/` 出现裸 `§` 色码字面量及前端手写 `§` 解析器、`JSON.parse_string` UI 文档或 `Expression`/`eval`。
10. **存档与确定性闭环**：新增核心状态须纳入 `SavedGame` 与 `SaveCodec` 迁移并传播 `debug_tainted`，保持 `BTreeMap`、定点 `Money`/`Decimal` 与确定性 `RandomStream` 约束。

### 4.2 `scripts/check_architecture.py` 13 类自动化检查对照

| 检查项 | 覆盖范围与核心拦截规则 |
| --- | --- |
| 1. `forbidden paths` | 拦截 `FORBIDDEN_PATHS` 中 21 条已退役路径（双轨上下文/绑定/反馈/大厅提示脚本、旧 `world/localisation.rs`、`ui_bridge.rs`、`mock.rs`/`map_session.rs`/旧静态空壳目录等） |
| 2. `orphan scripts` | 检查 `godot/scenes/**/*.gd`，拦截含 `panel`/`dialog`/`overview`/`binder`/`preview`/`play`/`new_game` 且未被 `.tscn`/`.gd`/`project.godot` 引用的孤儿脚本 |
| 3. `FileAccess rules` | 拦截 GDScript 中未登记（`LOCAL_FILE_ACCESS` 6 个作用域之外）的 `FileAccess`（含 `eu4_install.gd::_read_text` 专项放行之外）和全部 `ZIPReader`，禁止 `augustus-godot/src` 使用 `ZipReader` |
| 4. `Binder rules 7/8` | 规则 7 扫描 `godot/scenes/game/binders/**/*.gd`，拦截含 `/` 的 `get_node`/`$`；规则 8 扫描全 `godot/scenes/**/*.gd`，拦截 `for` 循环内 `.free()`/`.queue_free()` |
| 5. `UI runtime (rule 9)` | 拦截 `godot/ui/runtime/` 与 `godot/scenes/` 手工 `§` 解析、裸 `§` 色码字面量（仅 `godot/ui/runtime/` 组合输出允许受控使用），以及运行时 `JSON.parse_string`/`Expression`/`eval`（规则 9） |
| 6. `engine purity` | 扫描 `crates/augustus-engine`，拦截 `augustus-core`/`augustus-eu4`/`augustus-godot`/`godot`/`jomini` 依赖、EU4 资源路径与扩展名、`GuiDocument`/`EU4_*`、`§`，以及 `src/ui` 之外的 UI 成员名与非注释 CJK |
| 7. `sample module purity` | 对 `examples/sample-module` 执行与 `augustus-engine` 同等的纯净性拦截 |
| 8. `EU4 shader purity` | 扫描 `crates/augustus-eu4/src` 全部 `.rs`/着色器/文本/Lua 字面量，拦截 `.gdshader`/`.gdshaderinc`、`shader_type`、`render_mode`、`uniform sampler2D` 等 Godot 语法 |
| 9. `core purity (rule 10)` | 扫描 `crates/augustus-core/src/**/*.rs`，拦截 UI 成员名、非注释 CJK 字符及 `country.rs`/`save.rs` 禁用历史符号 |
| 10. `country_select limit` | 校验 `godot/scenes/country_select/country_select.gd` 行数 ≤ 450 |
| 11. `retired symbols` | 扫描 `crates/`、`apps/`、`examples/`、`godot/` 代码及场景资源（含 `.tscn`/`.tres`），拦截 `RETIRED_SYMBOLS`（23 个已退役双轨订阅/推送与旧地图符号）及 4 个退役 UID |
| 12. `commit rules 11/12` | 拦截 `godot/scenes/game/` 中的 `1 <<` 位掩码手写（规则 11）、`Signal(...)` 形式连接及 `WORLD_LISTENERS` 11 项白名单之外的 `world_committed` 连接（规则 12） |
| 13. `scene tree rules` | `godot/scenes/` 中的 `reparent()` 与 `remove_child()`（含隐式 `self` 调用）按文件、函数和方法冻结现有 9 个文件的 11 处调用，未登记或超出次数即拦截。动态内容使用 `mount_template` 或 `UiListController`。 |
