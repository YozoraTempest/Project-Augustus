# Project Augustus 架构规范（Architecture Specification）

> **文档状态**：正式基线（v1.6 · 同步 M2-A、模拟框架与 EU4 界面）
> **适用范围**：`crates/augustus-core`、`crates/augustus-eu4`、`crates/augustus-godot`、`apps/augustus-cli`、`godot/`
> **基线依据**：以已合入 [M2-A 验收 #57](https://github.com/YozoraTempest/Project-Augustus/pull/57)、[模拟与界面更新 #58](https://github.com/YozoraTempest/Project-Augustus/pull/58) 和 [GUI 接入更新 #60](https://github.com/YozoraTempest/Project-Augustus/pull/60) 的 `main` 为准。已合入不等于整个 M2 已验收，实际覆盖与待办见[路线图](ROADMAP.md)。

---

## 1. 北极星定位与演进原则

### 1.1 长期定位
**Project Augustus（奥古斯都）是一个通用大战略游戏引擎；Europa Universalis IV（EU4）是其首个官方内容/规则模块（插件），且引擎必须兼容 EU4 第三方 Mod（含数据覆盖、`.gui`/`.gfx` 布局修改及未来 `scripted_gui`）。**

引擎不内置、不分发任何受版权保护的 EU4 资产；所有外部资产仅从玩家本地安装目录或 Mod 目录只读加载。

### 1.2 “EU4-first，边界先行，成熟后沉淀回引擎”演进原则
现阶段不做空中楼阁式的提前过度抽象，一切功能围绕 EU4 真实玩法做深落地，并持续贯彻两项纪律：
1. **边界清晰先行**：在现有仓库布局下，严格区分“**引擎通用原语**”与“**EU4 模块专属实现**”。严禁把 EU4 精灵名、`.gui` 文件名、私有脚本语法或中文展示文案反向渗入核心模拟层或通用 UI IR。
2. **成熟后再物理抽仓**：M0–M2 保持当前 4-crate（`augustus-core` / `augustus-eu4` / `augustus-godot` / `augustus-cli`）结构以减少跨 crate 重构摩擦；每个阶段将验证成熟的共性原语收口到清晰模块并由自动化门禁守护，待 M3 生态化阶段再正式抽出独立 `crates/augustus-engine` 底座 crate。

### 1.3 已落地阶段与架构决策映射
| 决策项 | 当前落地状态与工程约束 |
| --- | --- |
| 1. 引擎与 EU4 定位 | `augustus-core` 保持内容无关；EU4 数据/规则/UI 适配收归 `augustus-eu4`；M3 抽离 `augustus-engine` |
| 2. UI 技术路线 | M1.5 已落地 **5 层响应式声明式 UI 架构**（通用 `UiDocument`/`UiNode` IR + EU4 `.gui`/`.gfx` 适配器 + Godot 保留式运行时 + 首批 4 个薄 Binder），全面替代粗粒度全量刷新与静态空壳 |
| 3. M1 内政与经济闭环 | 已落地君主点数、稳定度、过扩、造核、地方自治度、生产、要塞封存、陆军维护、贷款/破产、战争赔款与和平期 AI，并纳入 20 年无头确定性验证 |
| 4. Debug 与 AI 可游玩协议 | Debug MVP 已落地：单一共享协议源 `augustus-core::debug::protocol` 同时服务无头 MCP 与实时 Godot Loopback IPC（`--debug` / `--debug-ipc` 门控，生产默认态零开销） |
| 5. 存档策略 | 已演进至 **`SaveCodec` v4**（收归 `augustus-core`，支持 `v1 → v2 → v3 → v4` 逐级迁移、`debug_tainted` 标记与观战模式存档，干净存档保持逐字节确定性一致） |
| 6. M3 生态边界 | `ContentStack` 多层叠加与 `replace_paths`、`UiOverlayPatch` 及 `UiRuntime.register_dynamic_overlay` 钩子已就位；完整 Mod / Trigger-Effect 脚本虚拟机排入 M3 |

### 1.4 仓库协作与发布流程（GitHub Flow）

仓库统一采用 **GitHub Flow**，`main` 是唯一受保护的主干。日常开发从 `main` 创建特性分支，并通过以 `main` 为目标的 Pull Request 合入。`Check (ubuntu-latest)` 与 `Check (windows-latest)` 均通过后方可合入。合并后 GitHub 自动删除特性分支，版本发布使用 `v*` Tag。

---

## 2. 现行分层架构与 Crate 依赖边界

### 2.1 分层架构图

```mermaid
flowchart TD
    subgraph External["外部只读内容（不入库）"]
        BaseDir["EU4 安装目录 (Base Layer)"]
        ModDirs["DLC / 第三方 Mod 目录 (M3 启用叠加)"]
    end

    subgraph ModuleLayer["游戏内容与适配层 · crates/augustus-eu4"]
        ContentStack["ContentStack 内容叠加栈\n(单层 Base / 预留 DLC+Mod 与 replace_path)"]
        WorldLoader["OpeningWorld 与规则加载\n(地图/历史/建筑/兵种/书签/DLC)"]
        LocAndAssets["统一资产与本地化\n(LocalisationCatalog / DDS / BMFont)"]
        Eu4UiAdapter["通用 UI IR 与 EU4 适配\n(ir.rs / eu4_adapter.rs / rich_text.rs)"]
    end

    subgraph CoreLayer["大战略模拟核心 · crates/augustus-core"]
        World["World 单一真相源\n(DirtyDomains / WorldChangeLog · 零 UI 文案)"]
        CommandBus["Command / CommandError & EventSink\n(玩家与 AI 同源执行 · 零开销可选事件流)"]
        SimKernel["Simulation 确定性内核\n(GameClock / Money / RNG / Modifier / 观战 AI)"]
        SaveCodec["SaveCodec v4 Schema\n(v1 → v2 → v3 → v4 / debug_tainted / 原子读写)"]
        DebugProto["debug & debug::protocol\n(共享控制台 / 状态查询 / 合法动作 / 观测协议)"]
    end

    subgraph BridgeLayer["薄 GDExtension 桥接层 · crates/augustus-godot"]
        Session["AugustusSession\n(会话 / 命令 / UiSubscriptionEngine / TooltipProvider / Debug IPC)"]
        MapRenderer["AugustusMapRenderer\n(地图纹理 / 政治归属刷新 / ArmyMarkerDiff)"]
        AssetBridge["AugustusAssetBridge\n(原生 VarDictionary IR / 纹理 / 字体 / 富文本编译)"]
    end

    subgraph FrontendLayer["Godot 表现层 · godot/"]
        UiRuntime["5 层响应式声明式 UI 运行时\n(godot/ui/runtime: DataContext / BindingEngine / List / Tooltip)"]
        ThinBinders["薄业务 Binder\n(Topbar / SpeedControls / ProvinceView / EconomyView)"]
        DebugShell["局内调试壳与语义 UI 驱动\n(godot/scenes/debug & godot/ui/debug: Console / Hover / Inspector / Driver)"]
        MapView["2D/3D 地图视图与军队渲染\n(godot/scenes/map)"]
    end

    subgraph ToolingLayer["无头工具与 MCP 服务 · apps/augustus-cli"]
        CliTool["augustus-cli\n(map / ui / headless-sim / mcp: headless + attached 双模式)"]
    end

    BaseDir --> ContentStack
    ModDirs -.-> ContentStack
    ContentStack --> WorldLoader & LocAndAssets & Eu4UiAdapter
    WorldLoader --> World
    CoreLayer --> Session & CliTool
    WorldLoader --> MapRenderer
    LocAndAssets & Eu4UiAdapter --> AssetBridge
    Session --> ThinBinders & MapView & DebugShell
    MapRenderer --> MapView
    AssetBridge --> UiRuntime
    UiRuntime --> ThinBinders & DebugShell
    CliTool -.->|Loopback HTTP/JSON-RPC| Session
```

### 2.2 Crate 职责与依赖禁令（M0–M2）

| 层 / 目录 | 唯一职责 | 允许直接依赖 | 严禁出现的内容 |
| --- | --- | --- | --- |
| `crates/augustus-core` | 纯规则状态机、确定性 Tick（含观战模式 AI）、统一 `Command`/结构化错误、瞬态 `DirtyDomains`/`WorldChangeLog`、零开销 `EventSink`/`SimulationEvent`、`SaveCodec` v4（含 `v1/v2/v3 → v4` 迁移与 `debug_tainted`）、通用 `Modifier` 聚合器、共享 `debug` 与 `debug::protocol` | 纯 Rust 基础库（`serde`, `serde_json`, `rust_decimal`, `pathfinding`, `rayon`, `thiserror`, `tempfile`） | 任何 EU4 文件路径、精灵图标名、UI 成员（`tooltip`/`bbcode`/`sprite`/`texture_path`）、中文展示文案、Godot 类型、`jomini` |
| `crates/augustus-eu4` | `ContentStack` 虚拟文件系统、EU4 地图/历史/规则/书签/DLC 加载、唯一 `LocalisationCatalog`、统一 DDS/BMFont 解码、引擎无关 `UiDocument`/`UiNode` IR（`ir.rs`）、EU4 `.gui`/`.gfx` 适配器（`eu4_adapter.rs`）与 `RichSegment` 富文本编译（`rich_text.rs`） | `augustus-core`, `jomini`, `csv`, `image` | Godot 绑定类型、硬编码假业务 `"0"`（`mock.rs`）、在 `ir.rs` 中泄漏 EU4 解析类型或资源名 |
| `crates/augustus-godot` | Rust ↔ Godot 类型转换与资源句柄缓存；拆分暴露 `AugustusSession`（含 `UiSubscriptionEngine`、`TooltipProvider`、受控 `DebugIpcServer`）、`AugustusMapRenderer`、`AugustusAssetBridge` | `augustus-core`, `augustus-eu4`, `godot` | 游戏规则运算、存档版本迁移逻辑、重复的 DDS/文本解析器 |
| `apps/augustus-cli` | 地图/UI 离线检查、无头推演与存读档逐字节确定性验证（`headless-sim`）、AI 可游玩与调试用 `mcp` stdio 服务（13 工具，支持 `headless` 与 `attached` 双模式） | `augustus-core`, `augustus-eu4` | 依赖 Godot 运行时进程内嵌入（`attached` 仅通过 Loopback HTTP/JSON-RPC 连接外部 Godot 进程） |
| `godot/` | 5 层响应式声明式 UI 运行时（`godot/ui/runtime/`）、按逻辑名绑定的薄 Binder（`godot/scenes/game/binders/`）、受控局内调试壳与语义 UI 检查/驱动（`godot/scenes/debug/`、`godot/ui/debug/`）、2D/3D 地图视图（`godot/scenes/map/`） | GDExtension 暴露的 3 个桥接类 | 用 `FileAccess` 直接解析 EU4 `.txt`/`.dlc`/`.dds`/`.fnt`/`.yml`、复制游戏规则校验、在 Binder 中写深节点路径或循环 `queue_free()`、在前端手工解析 `§` 色码或在 UI 运行时调用 `JSON.parse_string`/`Expression`/`eval` |

### 2.3 引擎底座沉淀清单（未来 `crates/augustus-engine` 候选边界）

为防止提前抽仓导致过度设计，同时避免引擎逻辑与 EU4 逻辑粘连，所有新增代码必须按以下归属表落位：

| 类别 | 引擎通用原语（M3 沉淀进 `augustus-engine`） | EU4 模块专属（永久保留在 `augustus-eu4`） |
| --- | --- | --- |
| 内容与 Mod | `ContentStack`、`ContentLayer`、`ReplacePath`、虚拟路径安全校验、`GameContentModule` 插件 trait | EU4 目录结构校验、`default.map`/`definition.csv`/Clausewitz 历史回放、`defines.lua`、`bookmarks/*.txt`、`dlc/*.dlc` |
| 模拟与观测内核 | `GameClock`、`GameDate`、`GameSpeed`、`Simulation`、`RandomStream`、定点 `Money`、`Command`/`EventSink` 总线、`DirtyDomains`/`WorldChangeLog`、分层 `Modifier` 聚合器、`SaveEnvelope`/`SaveCodec`、`debug::protocol` | EU4 1.37.5 陆战/围城/补给/内政经济公式参数、科技组/兵种表、建筑/奇观/国家理念映射、开局历史装配 |
| UI 与资产 | 通用声明式 UI IR（`UiDocument`/`UiNode`/`UiWidgetKind`/`UiOverlayPatch`）、`RichSegment`、`UiSubscriptionEngine`、`TooltipDocument`、Godot `godot/ui/runtime/`、`scripted_gui` 挂载契约、DDS/BMFont 通用解码器 | Clausewitz `.gui`/`.gfx` 语法适配器（`eu4_adapter.rs`）、`interface/colors.txt`、EU4 `§` 色码与 `£icon£` 编译规则（`rich_text.rs`）、`localisation/*_l_*.yml` 解析 |
| 地图渲染 | 省份 ID 图/归属图/政治图/边框图管线、脏区刷新接口、军队标记差分 `ArmyMarkerDiff` | EU4 `terrain.bmp` 调色板映射、`colormap_summer.dds`、`atlas0.dds` 采样约定 |

---

## 3. 核心边界与接口规范

### 3.1 `ContentStack` 内容叠加栈与模块边界（`crates/augustus-eu4/src/content.rs`）

`crates/augustus-eu4/src/content.rs` 为 `world`、`map`、`interface`、`assets` 全部模块提供统一的内容虚拟文件系统，杜绝在 GDScript 侧复制安装目录校验或直接读取 EU4 资产文件：

```rust
// crates/augustus-eu4/src/content.rs

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerKind { Base, Dlc, Mod }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentLayer {
    pub id: String,
    pub kind: LayerKind,
    pub root: PathBuf,
    /// 高优先级层声明的目录将截断低层同路径枚举（M3 接入 .mod）。
    pub replace_paths: Vec<PathBuf>,
}

impl ContentStack {
    pub fn single_base(root: impl Into<PathBuf>) -> Self;
    pub fn from_layers(layers: Vec<ContentLayer>) -> Self;
    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error>;
    pub fn list_files(&self, relative: &str, ext: &str, recursive: bool) -> Result<Vec<PathBuf>, Error>;
    pub fn resolve_existing_texture(&self, relative: impl AsRef<Path>) -> Result<PathBuf, Error>;
    pub fn validate_module_root(root: &Path) -> Result<InstallValidation, Error>;
}
```

- **单一资产与本地化入口**：本地化统一收口于 `crates/augustus-eu4/src/interface/localisation.rs`（`LocalisationCatalog`）；DDS 解码、BMFont 解析、`bookmarks/*.txt` 与 `dlc/*/*.dlc` 均由 `crates/augustus-eu4/src/assets/` 纯 Rust 实现并经 `AugustusAssetBridge` 暴露给 Godot。

### 3.2 `World` 单一真相源、统一 `Command`、变更与事件契约、`SaveCodec` v4（`crates/augustus-core`）

#### (1) 核心去 UI 化与单一真相源
- `augustus-core::World` + `Simulation` 是全部可变游戏状态的唯一真相源。`crates/augustus-core/src/` 严禁包含 UI 展示字段（如 `tooltip` / `bbcode` / `sprite` / `texture_path`）或面向玩家的中文文案，相关规则由 `scripts/check_architecture.py` 规则 10 自动门禁强制执行。

正式对局由一个 Rust 模拟线程持有可写世界。Godot 只轮询已提交快照；经济汇总和批量寻路共用一个 CPU 池，按输入次序收回结果。新增命令、并行任务和 HUD 字段请按[模拟框架后续接入指南](模拟框架后续接入指南.md)接线。

#### (2) 统一 `Command` 与观战模式 AI
- 玩家输入、AI（战时 AI 与和平期内政经济 AI）与 CLI/MCP 全部经由 `World::execute` / `World::execute_with_events` 下达状态变更，涵盖内政（`BoostStability`、`StartCoring`、`CancelCoring`、`ChangeAutonomy`）、经济（`SetFortMothballed`、`SetArmyMaintenance`、`TakeLoan`、`RepayLoan`、`DeclareBankruptcy`）、建造/招募、陆军行军/组织、宣战与和谈（`MakePeace`、`MakePeaceWithDucats`）。
- 所有核心错误枚举仅携带结构化数据与稳定英文错误码（`error_code(&self) -> &'static str`）；玩家可见中文文案由 `crates/augustus-godot/src/error_text.rs` 按错误码统一渲染。
- `Simulation` 支持常规玩家模式（`advance_one_day_for_with_events` / `advance_days_with_events`）与**观战模式 AI**（`advance_one_day_observe_with_events` / `advance_days_observe_with_events`，无玩家标签时由 AI 接管全部国家）。

#### (3) 瞬态脏域追踪与零开销事件流
- **`DirtyDomains` + `WorldChangeLog`（`crates/augustus-core/src/dirty.rs`）**：
  - `DirtyDomains` 维护 10 个位域：`CLOCK`、`TREASURY`、`MONARCH_PWR`、`MANPOWER`、`PROVINCE_ECO`、`CONSTRUCTION`、`MILITARY`、`DIPLOMACY`、`MODIFIERS`、`MAP_CONTROL`；
  - `WorldChangeLog` 记录单调递增的 `revision: u64`、本次变更的 `domains`、`countries`、`provinces`、`armies` 与 `month_ticked`；
  - 变更日志属于**纯瞬态运行期状态**，绝不进入 `SavedGame`，不改变存档字节；`World::take_change_log()` 清空集合但保留 `revision` 且不消耗地图纹理刷新标志 `take_control_changed()`。
- **零开销 `EventSink`（`crates/augustus-core/src/events.rs`）**：
  - `World::execute_with_events` 与 `Simulation::advance_*_with_events` 接收 `Option<&mut EventSink>`；
  - 调用方传入 `None` 时，`emit` 直接短路。正式对局使用提交期间的事件收集器，将国家消息交给 HUD；显式开启调试才保留调试历史；
  - 调试/MCP 启用时，`EventSink` 在有界环形队列（默认容量 512）中按单调 `seq` 记录 `EventKind` / `EventType`（包括战争、和平、联盟变化、包围网及内政经济事件），支持按 `(since_seq, country, kind)` 增量查询。

#### (4) 核心 `SaveCodec` v4（`crates/augustus-core/src/save.rs`）

```rust
// crates/augustus-core/src/save.rs

pub const SAVE_SCHEMA_VERSION: u32 = 4;
pub const MIN_SUPPORTED_SAVE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveEnvelope {
    pub schema_version: u32,
    pub module_id: String,
    pub content_root: String,
    pub opening_date: GameDate,
    #[serde(default, skip_serializing_if = "is_clean")]
    pub debug_tainted: bool,
    pub game: SavedGame,
}
```

- **版本与迁移**：写入只接受 v4；读取 v4 直接解码，v1、v2、v3 从各自版本进入下列迁移链。不支持的版本返回 `SaveCodecError::UnsupportedSchemaVersion`（`save.unsupported_schema_version`）。
  - `migrate_v1_to_v2` 补齐开局日期及 M1 的稳定度、君主点数、贷款/维护/破产、造核/自治度/要塞封存字段，保留已显式存储的值。
  - `migrate_v2_to_v3` 是 M2-A 外交迁移。补默认外交状态，把旧双边战争的攻守国按开战日期恢复为各方领导者，不覆盖已有参战方，并为旧形态补默认无 CB、非包围网防御及空战斗记录。
  - `migrate_v3_to_v4` 是 #58 的时钟迁移。旧 1×/2×/4×/8× 映射到 2/3/4/5 档，旧日内比例换算为新档位已运行的纳秒数，旧暂停映射为 0。#60 保留此链。
  - 读档分为解码迁移与依据开局内容恢复世界两步。`world/saved_state.rs` 恢复并验证权威状态，UI 投影和瞬态变更日志不进存档。历史用例见 [存档编解码](../crates/augustus-core/src/save.rs) 与 [外交迁移测试](../crates/augustus-core/tests/diplomacy.rs)，其中部分测试名仍带 v2。
- **调试污染与确定性**：干净存档省略 `debug_tainted` 字段，确保同一状态编解码与无头续算保持**逐字节确定性一致**；任一修改状态的调试命令都会置位 `debug_tainted = true` 并随存读档传播。
- **观战模式与原子落盘**：`SavedGame::capture_observing` / `restore_with_observer` 支持空 `player_country` 观战存档；`SaveCodec::write_atomic` 通过同目录 `NamedTempFile` + `sync_all()` + `persist()` 保证原子替换。`crates/augustus-godot/src/save.rs` 仅做极薄封装与错误映射。

### 3.3 三类 GDExtension 桥接组件（`crates/augustus-godot`）

`godot/autoload/game_session.gd` 持有三个职责单一的 `GodotClass` 实例，并通过 `bind_session` 共享只读数据与状态，禁止重新合并为 God Object：

| GDExtension 类 | 源码模块 | 核心职责与关键接口 |
| --- | --- | --- |
| **`AugustusSession`** | `session.rs`、`ui_bridge.rs`、`tooltip.rs`、`debug_ipc.rs`、`save.rs`、`info.rs`、`construction.rs`、`military.rs`、`movement.rs`、`organization.rs`、`manpower.rs`、`military_overview.rs` | ① 会话生命周期与时钟（`load_opening` / `begin_opening` / `finish_opening` / `start_game` / `save_game` / `load_saved_game` / `advance_time` / `validate_eu4_dir`）；② 统一命令分发 `dispatch_command`；③ **`UiSubscriptionEngine` 批次投影**（`subscribe_slice` / `set_subscription_active` / `rebind_subscription` / `unsubscribe_slice` / `poll_ui_patches` / `get_world_revision` / `ui_bridge_stats`）；④ **按需 `TooltipProvider`**（`get_tooltip`）；⑤ **受控 Debug/IPC 入口**（`set_debug_enabled` / `is_debug_enabled` / `is_debug_tainted` / `exec_console_line` / `dispatch_debug_command` / `advance_days` / `poll_events` / `query_debug_json` / `start_debug_ipc` / `stop_debug_ipc` / `poll_ipc_requests` / `respond_ipc_request` / `dispatch_ipc_core` / `debug_save_path`） |
| **`AugustusMapRenderer`** | `map_renderer.rs`、`terrain_textures.rs` | 管理地图纹理、地表细节（`get_surface_details`）与军队标记差分 `ArmyMarkerDiff`。政治色与归属由 `get_political_palette` 提供；实时地图按变更省份更新查找表 |
| **`AugustusAssetBridge`** | `asset_bridge.rs` | 按路径去重缓存原生 `VarDictionary` 格式的 `UiDocument` IR（`load_ui_document`，零运行时 JSON 往返）、共享 `textures: HashMap<PathBuf, Gd<ImageTexture>>`、BMFont 字体数据、颜色表、本地化、书签/DLC 查询，以及统一富文本编译入口 `compile_rich_text` / `localise_rich_text`（输出 `RichSegment` 列表） |

### 3.4 M1.5 响应式声明式 UI 架构（已落地）

M1.5 已按 [《细粒度响应式声明式 UI 架构 RFC》](./RFC_REACTIVE_UI.md) 落地完整的 **5 层响应式声明式 UI 架构**，采用“保留式控件树 + 按需订阅投影 + 字段级短路分发”模式：

1. **L1 · Core 脏域追踪（`crates/augustus-core/src/dirty.rs`）**：
   模拟推进或命令执行仅写入轻量 `DirtyDomains` 与受影响实体 ID，不感知任何 UI 结构。
2. **L2 · Bridge 订阅投影与按需 Tooltip（`crates/augustus-godot/src/{ui_bridge.rs, tooltip.rs}`）**：
   - `UiSubscriptionEngine` 维护活跃订阅表，支持 9 类 `SliceKind`（`clock`、`finances`、`economy`、`politics`、`manpower`、`province.core`、`province.politics`、`ledger.countries`、`ledger.provinces`）、4 类 `SliceScope`（`root`、`player`、`country:<tag>`、`province:<id>`）与 3 种 `RefreshPolicy`（`immediate`、`throttled` 150ms、`month_or_manual`）。
   - 仅对活跃且命中的订阅重算投影并做字段级差量对比；未打开或隐藏面板零投影、零 FFI 分配。
   - `tooltip.rs` 在鼠标悬停时按 `(tooltip_id, scope_args)` 按需组装 `TooltipDocument`（含 `ModifierBreakdown` 来源拆解与 `ConceptLink`），避免日更期间空拼 Tooltip 字符串。
3. **L3 · Godot 层级数据上下文（`godot/ui/runtime/ui_data_context.gd`）**：
   - `GameSession._process` 每帧最多调用一次 `session.poll_ui_patches(_ui_revision, Time.get_ticks_msec())`，由根上下文 `GameSession.ui_root_context.route_patches()` 路由至对应子 `UiDataContext`。
   - `UiRuntime` 监听 `visibility_changed` / `tree_entered` / `tree_exited` 自动调用 `context.set_active(is_visible_in_tree())`，隐藏面板自动休眠其下全部订阅并在树退出时 `dispose()` 释放。
   - `UiDataContext.apply_patch()` 执行字段级等性短路，仅唤醒值真正变化的 watcher。
4. **L4 · 白名单声明式绑定、反馈总线与 4 层池化嵌套 Tooltip（`godot/ui/runtime/{ui_binding_engine.gd, ui_feedback_bus.gd, ui_tooltip_manager.gd}`）**：
   - `UiBindingEngine` 消费 Binder 顶部的 `BINDINGS` / `ACTIONS` 表，严格限定在白名单能力集内执行（11 种 `TARGETS`：`text` / `rich_text` / `visible` / `disabled` / `sprite_frame` / `color_token` / `range_value` / `button_text` / `tooltip_ref` / `list_items` / `grid_items`；6 种 `FORMATS`；6 种 `PREDICATES`），**零 `Expression` / `eval`**，控件缺失时安全降级并记入 `UiDiagnostics`。
   - `UiFeedbackBus` 按频道（如 `"topbar"` / `"province"` / `"economy"`）路由命令失败的 `(code, message)`，统一承接面板内联提示或降级弹窗。
   - `UiTooltipManager`（`CanvasLayer(layer = 100)`）实现 **4 层池化嵌套锁定 Tooltip**（`MAX_DEPTH = 4`、`HOVER_OPEN_MS = 220`、`LOCK_DELAY_MS = 600`、`CLOSE_GRACE_MS = 180`；支持中键立即锁定、`ui_cancel` 一键关闭、锁定后自动订阅刷新，并自动拦截循环概念链接）。
5. **L5 · 引擎无关 IR、保留式构建器与 4 模式增量列表（`crates/augustus-eu4/src/interface/{ir.rs, eu4_adapter.rs, rich_text.rs}` + `godot/ui/runtime/{ui_runtime.gd, ui_builder.gd, ui_view.gd, ui_spec.gd, ui_rich_text.gd, ui_list_controller.gd, ui_diagnostics.gd}`）**：
   - `ir.rs` 定义引擎无关 `UiDocument` / `UiNode` / `UiWidgetKind` / `UiLayoutMode`（`Absolute` / `Flex` / `Grid`）与 `UiOverlayPatch` 合并器；`eu4_adapter.rs` 的 `lower_gui_document` 将 EU4 `.gui` 降级为统一 IR；原生面板直接用 `UiSpec` 构造只读 IR 文档，与 EU4 界面共享同一 `UiBuilder` 与 `UiView`。
   - `UiView` 维护 $O(1)$ 逻辑名索引（随 `child_entered_tree` / `child_exiting_tree` 增量更新）、别名解析、脏值短路与模板复用；缺失控件安全 no-op 并记录 `UiDiagnostics`。
   - `UiRichText` 消费 Rust 编译的 `RichSegment`（`plain` / `push_color` / `pop_color` / `icon` / `concept`），用 `add_text` 规避 BBCode 注入并自动转义 `[`，彻底消除前端 `§` 手工解析。
   - `UiListController` 提供 4 种模式：`POOLED`（带稳定 `key` + `_ver` 增量复用与对象池）、`GRID`（网格容量约束）、`VIRTUAL`（固定行高窗口虚拟滚动 + `overscan`）与 `OVERLAPPING`（自动负间距重叠排布与悬停抬升）。

#### 四项已锁定 UI 演进决策
1. **IR 演进路径**：通用 `UiDocument` / `UiNode` IR 先在 `crates/augustus-eu4/src/interface/ir.rs` 演进（由 `check_architecture.py` IR 纯净守卫防止任何 EU4 依赖渗入），M3 整体迁入 `crates/augustus-engine`。
2. **绑定声明存放**：EU4 `.gui` 绑定表在 M1.5 集中置于薄 Binder 顶部 GDScript 常量（`BINDINGS` / `ACTIONS` / `TOOLTIPS`），M3 为第三方 Mod 与 `scripted_gui` 补外置 JSON 通道。
3. **面板实现分层**：局内高频面板统一走 IR / `UiSpec`（EU4 `.gui` 缺失关键控件时以 `UiSpec` 优雅降级）；低频系统弹窗（如确认框、启动器/设置页）保留 `.tscn` 并接入统一命令派发。
4. **跨 FFI 节流与短路**：跨 FFI 更新采用 Slice + Revision 批次拉取，每帧最多 1 次；Godot 侧在 `UiDataContext` 与 `UiView` 双重执行字段级短路分发，未变字段零控件写入。

#### 已迁入的 4 个薄 Binder（`godot/scenes/game/binders/`）
| 薄 Binder | 订阅 Slice / Scope | 职责与特性 |
| --- | --- | --- |
| `topbar_binder.gd`（`TopbarBinder`） | `finances` / `manpower` / `politics`（`player`） | 声明式绑定国库/月收支/人力/三点/稳定度与 `TOOLTIPS`，接入 `UiFeedbackBus("topbar")`，对缺失槽位以 `UiSpec` 补充降级，未实现 M2 指标显式占位 `—` |
| `speed_controls_binder.gd`（`SpeedControlsBinder`） | `clock`（`root`） | 绑定日期、暂停态和五个速度档位；空格暂停，正负键切档，隐藏时休眠订阅 |
| `province_view_binder.gd`（`ProvinceViewBinder`） | `province.core` / `province.politics`（`province:<id>`）、`clock`（`root`） | 切换选中省份时通过 `rebind_entity` 无重建切流，绑定生产/自治度/造核进度/要塞封存命令与动态 `scope_path` Tooltip |
| `economy_view_binder.gd`（`EconomyViewBinder`） | `economy`（`player`） | 绑定收支总览、收支明细与未偿贷款 `UiListController`（`list_items` + 行级 `LOAN_SHEET`）、陆军维护滑块 `commit` 动作与破产二次确认 |

### 3.5 薄 Binder 协议、容错规范与 `scripted_gui` 预留

业务 Binder 严禁依赖控件树层级路径、像素坐标或具体控件类型假设，必须通过顶部声明表 + `UiDataContext` + `UiRuntime.bind_sheet` + `UiFeedbackBus` 交互：

```gdscript
# 现行薄 Binder 写法示例（对照 topbar_binder.gd / province_view_binder.gd）
const TOOLTIPS := {
	"treasury": {"id": "finance.treasury", "scope": "player"},
	"stability": {"id": "country.stability", "scope": "player"},
}
const BINDINGS := {
	"treasury": {"aliases": ["text_gold"], "text": "finances.treasury", "tooltip_ref": TOOLTIPS.treasury,
		"color": {"if_true": "finances.treasury_negative", "true": "debt", "false": "positive"}},
	"treasury_icon": {"aliases": ["icon_gold"], "tooltip_ref": TOOLTIPS.treasury,
		"sprite_frame": {"frame_if": "finances.treasury_negative", "true": 2, "false": 1}},
}
const ACTIONS := {
	"boost_stability": {"trigger": "click", "command": "boost_stability",
		"disabled": {"not": "politics.can_boost_stability"}, "feedback_channel": "topbar"},
}

var context := GameSession.ui_root_context.create_child("topbar")
runtime.attach_context(context)
context.subscribe("finances", "player")
runtime.bind_sheet({"BINDINGS": BINDINGS, "ACTIONS": ACTIONS}, context, _dispatch)
_feedback_id = GameSession.ui_feedback_bus.register_consumer("topbar", _show_error)
```

- **EU4 Mod 容错铁律（Missing-Control Resilience）**：Mod 删除、重命名或移动 `.gui` 控件时，`UiView` 与 `UiBindingEngine` 必须安全降级并写入去重 `UiDiagnostics`，严禁空指针崩溃；Mod 新增静态装饰由运行时自动渲染；核心未实现指标禁止喂假 `"0"`，须显式隐藏或显示 `—` 占位符。
- **`scripted_gui` 挂载点预留**：Rust IR 层已具备 `apply_overlay_patches`（`UiOverlayPatch` / `UiPatchOp`），Godot 运行时已预留 `UiRuntime.register_dynamic_overlay(host_window, overlay_id, scope_provider)`，M3 接入 Trigger/Effect VM 后直接启用。

### 3.6 调试、可观测性与 AI 可游玩协议架构（Debug / Observability / Attached IPC）

#### (1) 单一共享协议源
`crates/augustus-core/src/debug.rs`、`crates/augustus-core/src/debug/protocol.rs` 与 `crates/augustus-core/src/debug/protocol/{command_args.rs, console.rs, legal.rs, state_reports.rs}` 是全部调试命令、状态报告、合法动作报价与事件游标的唯一协议源，同时服务无头 `augustus-cli mcp` 与实时 Godot 进程，保证两种模式下 JSON 载荷、错误码与语义 100% 一致。

#### (2) 生产零开销与安全红线
- **生产默认态零开销**：未显式开启 `--debug` 或 `--debug-ipc` 时，不启动任何网络监听端口、不保留调试事件历史、不执行帧级调试轮询；`DebugContext::when_enabled(false, ...)` 在核心层硬拒绝所有调试命令（返回 `debug.disabled`）。
- **显式启动门控**：
  - `--debug`：开启局内调试权限并挂载控制台与悬浮诊断；
  - `--debug-ipc --debug-dir <dir>`：开启调试权限并启动本地 Loopback IPC 服务（`crates/augustus-godot/src/debug_ipc.rs`）。
- **Loopback 认证与发现**：
  - `DebugIpcServer` 仅绑定 `127.0.0.1:0`（临时端口），通过 OS CSPRNG（Unix `/dev/urandom` / Windows `BCryptGenRandom`）生成 256-bit（64 位十六进制）会话令牌；
  - 原子写入 `<debug-dir>/ipc.json`（含 `pid`、`port`、`token`、`started_at`），退出时校验内容后自动清理；
  - 仅接受 `POST / HTTP/1.1` JSON-RPC 2.0 请求，且强制校验请求头 `X-Augustus-Token`，缺失或错误一律返回 `401 Unauthorized`（单请求头上限 8 KB、请求体上限 1 MB）。
- **请求与回执**：后台监听线程只解析 HTTP/JSON 并把请求放入有界队列（容量 16）。Godot 主线程轮询并分发，查询读取已提交状态；写操作交给模拟线程，回执到达后再响应 IPC。监听线程不访问世界或场景树。
- **存档路径沙箱与污染徽标**：
  - Attached IPC 的 `session_save` / `session_load` 仅接受 `.augustus` 或 `.json` 安全文件名，通过 `DebugIpcServer::save_path` 与 `canonicalize` 严格限制在 `<debug-dir>/saves/` 内，阻断路径穿越与符号链接逃逸；
  - 任何修改世界状态的调试命令都会标记 `debug_tainted = true`，随 `SaveEnvelope` 持久化，并在非 headless 局内右上角常驻渲染 `DEBUG` 徽标（`DebugBadge`）；`augustus headless-sim` 读取受污染存档时默认拒绝，需显式传入 `--allow-debug-save`。

#### (3) 局内调试壳与语义 UI 检查/驱动
- **`godot/scenes/debug/debug_console.gd`**：挂载于 `CanvasLayer(layer = 90)` 的原生 `UiSpec` 面板。`UiDataContext` 绑定开关、暂停状态和右上角 `DEBUG` 徽标，`UiFeedbackBus` 传递执行错误。支持 `` ` `` / `F10` 开关、命令历史、`Tab` 补全以及 `+1d`/`+30d`/`+1y` 步进。
- **`godot/scenes/debug/debug_hover.gd`**：`F9` 开关只读悬浮诊断；通过 `UiTooltipManager` 和 `TooltipProvider` 展示光标下省份概况及 `ModifierBreakdown` 来源。按住 `Alt` 查看悬停控件的逻辑名、来源文档、绑定与 `UiRuntime.diagnostic_snapshot()`。
- **`godot/ui/debug/{ui_inspector.gd, ui_driver.gd}`**：
  - `UiInspector` 按活跃面板 `panel_id` 与逻辑 `control_name` 导出控件语义属性（`name`、`kind`、`visible`、`disabled`、`text`、`value`、`tooltip_ref`、`rect`）、`UiDiagnostics`、按属性列出的绑定路径及其最后应用的 Slice revision，并提供 `UiDataContext.debug_snapshot()` 与当前 Tooltip 栈；
  - `UiDriver` 通过正常 Godot 交互信号驱动语义操作（`click`、`toggle`、`set_range`、`set_text`、`select_list_item`）与地图动作（`map_action`：`select_province`、`focus_province`、`select_army`、`set_mode`），严格尊重隐藏与禁用校验。

#### (4) CLI / MCP 双模式与 13 工具能力边界（`apps/augustus-cli`）
`augustus mcp [--enable-debug]` 通过 stdio 提供 **13 个 MCP 工具**，在 `headless`（进程内 `RunningGame`）与 `attached`（经 `AttachedGame` 连接外部 Godot Loopback IPC）双模式下复用同一协议：

| 工具分组 | MCP 工具名 | `headless` 模式 | `attached` 模式 |
| --- | --- | --- | --- |
| 会话与存档 | `session_start`、`session_save`、`session_load` | 需 `game_dir` + `country`；任意路径存读档 | 需 `debug_dir` 发现 `ipc.json`；存档受限于 `<debug-dir>/saves/` 沙箱 |
| 状态观测 | `observe_summary`、`query_state`、`legal_actions`、`poll_events` | 直接调用 `augustus-core::debug::protocol` | 经 `debug_ipc_router.gd` → `session.dispatch_ipc_core` 同源执行 |
| 玩法推进 | `execute_command`、`advance` | 推进进程内世界，支持 `stop_on` 事件断点 | 模拟线程执行；Godot 收到已提交结果后刷新界面并返回响应 |
| 受控调试 | `debug_exec` | 需 `--enable-debug` 或 `session_start.enable_debug` | 由 Godot `--debug-ipc` 门控并同步更新 `DEBUG` 徽标与地图标签 |
| 视觉与语义 UI | `screenshot`、`ui_inspect`、`ui_action` | `screenshot` 仅在提供 `--debug-dir` 时经文件桥接抓图；`ui_inspect` / `ui_action` 返回 `ui.requires_attached_mode` | 全部原生支持：主线程 `RenderingServer.frame_post_draw` 截屏，经 `UiInspector` / `UiDriver` 检查与驱动 UI |

---

### 3.7 M2-A 外交、战争与和平界面

- **装配与执行分离**。EU4 的 `world/diplomacy.rs` 装配开局外交历史；Core 的 `DiplomacyState` 和 `world/{diplomacy,war,peace}.rs` 持有方向性好感、外交官与冷却、盟约、通行权、属国、宣称/CB、休战、AE 和包围网。战争按 ID 管理攻守方、角色与领导国。独立媾和移除对应参战者而非一律结束主战，和谈预览及提交区分指定战争、领导国权限与单独和谈。
- **规则与 AI 同源**。和平期 AI 在 `world/peace_ai.rs` 评估盟友、关系槽、联盟双方实力与宣战机会，并在宣战后报价和召集盟友；战时 AI 在 `world/ai.rs` 负责军队任务及媾和决策。实际命令走权威校验，预览/接受度不代替提交校验；调试 `yesman` 不代表普通 AI 行为。
- **桥接和 Godot 是不同的交付层**。`ui_bridge.rs` 按玩家与对象投影外交关系、参战信息和选定战争的和平数据。`declaration.rs` 与 `war_overview.rs` 提供宣战报价、盟友/敌方预览与战争总览。Godot 已接入 `eu4_diplomacy_page.gd`、宣战/和谈对话框和战争总览，可从外交页选择 CB、处理盟友、发出已实现的外交命令并提交指定战争的和约。不得用展现节点或预览字段推断整套 EU4 外交条款都可玩。
- **原版布局来自实际加载的声明**。`countrydiplomacyview.gui`、`peaceview.gui` 等通过适配器与运行时解释父子关系、锚点、位置、尺寸、文字对齐、列表间距、分辨率条件和显隐动画；依赖素材的尺寸读 `.gfx`/素材。#60 扩展了声明接入，包括军队与招募、围城、战争总览、省份、经济和 HUD 等多个视图；页面绑定数据和交互，只补原版未声明的动态排布，资源缺失保留独立备用界面。[外交界面测试](../godot/tests/m2a_diplomacy_smoke.gd) 修改和平窗口取消按钮坐标，并确认旧点不响应、新点可点击。这是布局覆盖，不等同于原版全玩法人工验收。

### 3.8 #58 模拟框架、陆战与内容边界（含 #60 后续）

| 领域 | 当前接口与边界 |
| --- | --- |
| 提交与计算 | `simulation/stages.rs` 按稳定节点 ID、依赖和条件执行。只读准备与权威提交分开，预算与贡金资格可同批准备，月结随后按实际税额结算；军队抵达先于野战，月度损耗、士气和补员先于新兵入列。共享计算池用 `per_owner`、`propose_then_resolve`、`ordered` 区分独立计算、竞争资源与有序写入。大批陆路寻路才使用自适应分包，线程调度不决定资源、事件或随机数顺序。 |
| 陆路、作战与围城 | EU4 提供邻接、地形与兵种规则开局输入；Core 处理陆路报价/路点、通行权变化后的重新验证与流亡返乡、到达接战、步骑火力/冲击/士气/撤退及多方战争归属。围城含驻军、兵力门槛、阶段骰、破口与失陷，战斗和围城使用各自的确定性随机流。围城炮兵公式有测试，但实际调用炮兵力量仍为零，不构成炮兵兵种或后排作战。陆路通行约束也不等同于要塞 ZOC 或海军航路。 |
| 探索与视野 | `world/visibility.rs` 区分永久探索、当前视野与本地投影。单机保留玩家视角缓存；锁步记录各国永久探索，席位决定哪些国家不由 AI 接管，本地切换视角不改写权威历史。Godot 通过快照和地图桥接渲染迷雾，不自行决定探索。 |
| 锁步与桥接 | Core `lockstep.rs` 封有序命令帧，主机封帧前校验席位，规则拒绝在执行阶段生成业务回执。检查点恢复后可补连续帧；CLI 的 `augustus-lockstep` 提供真实 TCP 双端入口。正式 Godot 单机复用本地封帧和 Rust 模拟线程，轮询已提交快照与异步回执，暂停时也可发令。没有 Godot 联机大厅或正式互联网联机交付。 |
| 科技与经济 | EU4 加载科技组、开局 ADM/DIP/MIL 等级、军事参数与建筑解锁表。当前等级已用于开局兵种/战斗参数和建筑科技要求，不能据此推断科技研发命令、AI 升级或完整的解锁循环。国库、预算、借还款、维护、贡金和补员由 Core 结算；EU4 加载的部分科技、国家传统、政府改革和宗教收入修正已参与实际结算（`world/economy.rs`），并非都只是展示。经济面板与理念、奇观资料不等于贸易、理念组研发或完整奇观升级规则。 |

调度、快照及 TCP 接线细节见[模拟框架介绍](模拟框架介绍.md)与[后续接入指南](模拟框架后续接入指南.md)。新增可跨日状态应同时考虑存档恢复和锁步检查点，不能把 UI 缓存作为权威输入。

---

## 4. 不可突破的架构铁律与自动化门禁索引

以下架构铁律适用于所有 PR（含自动生成代码）；违反任意一条即视为 **Request Changes**，其中规则 7–10、IR 纯净守卫及路径/符号禁令已由 `scripts/check_architecture.py` 在双平台 CI 中自动强制执行：

1. **单一真相源**：所有可变游戏状态只存在于 `augustus-core::World` 与 `Simulation`；前端、桥接层、CLI 均不得维护第二份可写业务状态。
2. **核心纯净性（规则 10）**：`crates/augustus-core/src/` 严禁在结构体字段或枚举变体中引入 UI 成员名（`tooltip` / `bbcode` / `sprite` / `texture_path`）、严禁非注释代码出现中文展示文本、严禁回流已淘汰符号（`country.rs` 中的 `DiplomaticTie`/`government_reforms`/`icon: String` 与 `save.rs` 中的 `uses_unified_military`）；全部错误必须使用结构化错误码与参数载荷。
3. **单一内容与资产入口**：GDScript（除白名单 `game_session.gd` 与 `eu4_install.gd` 外）严禁使用 `FileAccess` 直接读取 EU4 `.txt`/`.dlc`/`.dds`/`.fnt`/`.yml`/`default.map`/`bookmarks`；一切内容读取必经 `augustus-eu4::ContentStack` 与 `AugustusAssetBridge`。
4. **禁止 God Object 与缓存泄漏**：`AugustusSession` / `AugustusMapRenderer` / `AugustusAssetBridge` 三类职责严禁重新合并；UI 文档、精灵纹理、字体与本地化必须按路径/键去重缓存，严禁在点击回调或场景切换中重复加载全量资产；`country_select.gd` 保持 ≤ 450 行上限。
5. **垂直切片与零孤儿脚本**：严禁为未实现规则批量生成空壳 `.gui` 包装或空 `.tscn` 场景；`FORBIDDEN_PATHS`（已清除的旧静态壳、`mock.rs`、`map_session.rs` 等）与已退役符号（`AugustusMap`、`gui_placeholders`）严禁回流；`godot/scenes/` 下不得出现未被 `.tscn`/`.gd`/`project.godot` 引用的孤儿玩法脚本。
6. **对局可玩闭环与生产零调试开销**：任何 UI 迁移严禁拆除仍在使用的对局功能面板，须待替换切片跑通自动化验收后移除；生产默认态必须保持调试零端口、零事件分配、零帧开销。
7. **松耦合容错绑定（规则 7）**：`godot/scenes/game/binders/` 下严禁出现 `get_node("A/B")`、`get_node_or_null("A/B")`、`$"A/B"` 等含 `/` 的深层节点路径；只允许按逻辑 `name` 通过 `UiView` 与声明式 `BINDINGS`/`ACTIONS` 绑定，缺失控件必须优雅降级并记入 `UiDiagnostics`。
8. **增量列表与对象池（规则 8）**：`godot/scenes/game/binders/` 下严禁在 `for` 循环体内调用 `.queue_free()`；动态列表必须使用 `UiView.bind_keyed_list` / `UiListController`（稳定 `key` + 对象池复用）。
9. **UI 运行时与 IR 纯净性（规则 9 + IR 纯净守卫）**：
   - `godot/ui/runtime/` 与 `godot/scenes/` 严禁手工解析 EU4 `§` 色码（统一经 `AugustusAssetBridge.compile_rich_text` / `localise_rich_text` + `UiRichText`）；
   - `godot/ui/runtime/` 严禁调用 `JSON.parse_string()`（UI 文档走原生 `VarDictionary`）及 `Expression` / `eval()`（绑定严格走白名单）；
   - `crates/augustus-eu4/src/interface/ir.rs` 严禁依赖 `GuiDocument`/`GuiNode`、`EU4_*` 常量、EU4 资源路径（`interface/`、`gfx/`、`localisation/`、`common/`、`history/`）、扩展名（`.gui`/`.gfx`/`.dds`/`.tga`/`.fnt`）、EU4 字体名或 `§` 色码。
10. **存档与确定性闭环**：任何新增核心状态必须同步纳入 `SavedGame` 与 `SaveCodec` v4 往返及历史版本迁移测试，正确传播 `debug_tainted`，并保持 `BTreeMap` + 定点 `Money`/`Decimal` + 确定性 `RandomStream` 约束。

### PR 自检 Checklist（Codex / Reviewer 共用）
- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --locked -- -D warnings`、`cargo test --workspace --locked` 全绿
- [ ] `python -m doctest scripts/check_architecture.py` 与 `python scripts/check_architecture.py` 全绿
- [ ] Godot headless 冒烟与专项验收全绿：`godot/tests/headless_smoke.gd`、`godot/tests/m15_acceptance_smoke.gd`、`godot/tests/debug_attached_smoke.gd`
- [ ] 未向 `crates/augustus-core` 新增中文面向玩家文案或 UI 成员；未在 `ir.rs` 泄漏 EU4 专属依赖
- [ ] 未在 `godot/` 新增对 EU4 资产文件的直接 `FileAccess` 解析，未在 Binder 中新增深路径、循环 `queue_free()` 或手工 `§` 色码解析
- [ ] 若改动涉及模拟状态或调试命令：已补充核心单测、`SaveCodec` v4 存读档确定性一致性测试与 `debug_tainted` 验证
