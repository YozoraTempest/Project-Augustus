# Project Augustus 架构规范（Architecture Specification）

> **文档状态**：正式基线（同步至 `main@f091753` · 含 M0–M2 全量玩法、单轨 UI、FX 隔离与内容视图共享）
> **适用范围**：`crates/augustus-core`、`crates/augustus-eu4`、`crates/augustus-godot`、`apps/augustus-cli`、`godot/`

---

## 1. 北极星定位与演进原则

### 1.1 长期定位
**Project Augustus 是一个基于 Rust + Godot 4 的通用大战略游戏引擎；《欧陆风云 IV》（EU4）是其首个官方内容/规则模块，且引擎面向 EU4 第三方 Mod 兼容（数据覆盖、`replace_path`、`.gui`/`.gfx` 修改及后续 `scripted_gui`）。**

引擎不内置、不分发任何受版权保护的 EU4 资产；所有外部资产仅从玩家本地安装目录或 Mod 目录只读加载。

### 1.2 “EU4-first，边界先行，成熟后再抽仓”原则
1. **边界清晰先行**：严禁把 EU4 文件路径、精灵名、`.gdshader` 源码或玩家展示文案反向渗入 `augustus-core` 或通用 UI IR（`ir.rs`）。
2. **成熟后再物理抽仓**：M0–M2 维持 4-crate（`augustus-core` / `augustus-eu4` / `augustus-godot` / `augustus-cli`）结构减少重构摩擦；边界由 `scripts/check_architecture.py` 机械守护，待 M3 正式抽离独立 `crates/augustus-engine`。

### 1.3 已落地架构决策总览

| 决策域 | `main@f091753` 当前落地状态 |
| --- | --- |
| **引擎与模块** | `augustus-core` 零 EU4/Godot/UI 依赖；EU4 数据/规则/`.gui`/FX 源解析收归 `augustus-eu4`；M3-A 抽离 `crates/augustus-engine` |
| **UI 单轨终态** | 全面收口至**单一 `poll_simulation()` / `world_committed` 失效流 + `UiRefreshController` + 有界只读查询 + L5 声明式运行时**（已彻底废除双轨推送与订阅表） |
| **FX 与内容视图** | `ContentStack` 落实 `replace_paths` 遮蔽并由会话持有共享 `Arc<ContentStack>`（`ContentView`）；`augustus-eu4` 保留 0 行 `.gdshader`，13 个 `.gdshader` 发射器集中于 `crates/augustus-godot/src/fx/` 并经 `fx_shader.gd` 统一编译 |
| **玩家本地化口径** | 唯一解析链：EU4 原版英文词条优先，缺失或项目专有文案走项目英文 `.po`/`.yml` 结构化回退（`error_text.rs`）；零玩家可见硬编码中文 |
| **模拟与存档** | 30 节点编译期日结 DAG + 常驻 Rayon 计算池 + `SaveCodec` v4（`v1 → v2 → v3 → v4` 迁移、`debug_tainted` 传播、逐字节确定性一致）+ 协议 v5 锁步核心 |
| **Debug 与 AI 协议** | `augustus-core::debug::protocol` 同时服务无头 `mcp`（13 工具）与 Godot Loopback IPC（`--debug` / `--debug-ipc` 门控，生产默认态零开销） |

### 1.4 仓库协作流程（GitHub Flow）
`main` 为唯一受保护主干，所有改动通过目标为 `main` 的 PR 合入，须通过 `Check (ubuntu-latest)` 与 `Check (windows-latest)` 双平台门禁。PR #65 起，CI 负责构建、Clippy、架构守卫与 Godot headless 导入；**新增、恢复或实质改写独立自动化测试行为必须由维护者逐条批准**。

---

## 2. 现行分层架构与 Crate 边界

### 2.1 分层架构图

```mermaid
flowchart TD
    External["外部只读内容（EU4 安装目录 / DLC / Mod）"] --> ContentStack

    subgraph ModuleLayer["游戏内容与适配层 · crates/augustus-eu4"]
        ContentStack["ContentStack + ContentView\n(replace_paths 遮蔽 / 唯一内容视图)"]
        WorldLoader["OpeningWorld 与规则加载\n(地图/历史/科技/理念/宗教/文化/贸易)"]
        LocAndAssets["LocalisationCatalog / DDS / BMFont"]
        Eu4UiAndFx["UiDocument IR (ir.rs) / eu4_adapter.rs\nrich_text.rs / interface/fx/* (0 .gdshader)"]
    end

    subgraph CoreLayer["大战略模拟核心 · crates/augustus-core"]
        World["World 单一真相源\n(DirtyDomains 11 域 / WorldChangeLog)"]
        CommandBus["Command / CommandError & EventSink"]
        SimKernel["30 节点 Simulation / Rayon 池 / Lockstep v5"]
        SaveCodec["SaveCodec v4 (v1..v4 迁移 / debug_tainted)"]
        DebugProto["debug & debug::protocol"]
    end

    subgraph BridgeLayer["薄 GDExtension 桥接层 · crates/augustus-godot"]
        Session["AugustusSession\n(DIRTY_* / poll_simulation / 读模型 / Debug IPC)"]
        MapRenderer["AugustusMapRenderer\n(地图纹理 / 政治调色板 / ArmyMarkerDiff)"]
        AssetBridge["AugustusAssetBridge + fx/ (13 模块)\n(VarDictionary IR / 缓存 / .gdshader 发射)"]
    end

    subgraph FrontendLayer["Godot 表现层 · godot/"]
        UiRuntime["UiRefreshController + L5 运行时\n(UiRuntime/UiBuilder/UiView/UiListController/UiTooltipManager/fx_shader.gd)"]
        ThinBinders["薄业务 Binder (godot/scenes/game/binders/)"]
        DebugShell["Debug Console/Hover + UiInspector/UiDriver"]
        MapView["2D/3D 地图视图与军队/舰队渲染"]
    end

    CliTool["apps/augustus-cli\n(map / headless-sim / augustus-lockstep / mcp 13 工具)"]

    ContentStack --> WorldLoader & LocAndAssets & Eu4UiAndFx
    WorldLoader --> World & MapRenderer
    CoreLayer --> Session & CliTool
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
| `crates/augustus-core` | 纯规则状态机、30 节点确定性日结、统一 `Command`/结构化错误、11 域 `DirtyDomains`/`WorldChangeLog`、零开销 `EventSink`、`SaveCodec` v4、锁步 v5、`debug::protocol` | 纯 Rust 基础库（`serde`, `serde_json`, `rust_decimal`, `pathfinding`, `rayon`, `thiserror`, `tempfile`）、`jomini`（仅 `time.rs` 历法暂用，M3-A 剥离） | EU4 文件路径/精灵名、UI 成员（`tooltip`/`bbcode`/`sprite`/`texture_path`）、非注释 CJK 文案、Godot 类型 |
| `crates/augustus-eu4` | `ContentStack`（含 `replace_paths`）、地图/历史/规则/书签/DLC 加载、`LocalisationCatalog`、DDS/BMFont 解码、引擎无关 UI IR（`ir.rs`）、`.gui`/`.gfx` 适配器、FX 源解析与参数规格（`interface/fx/`）、`RichSegment` 编译 | `augustus-core`, `jomini`, `csv`, `image` | Godot 类型、`mock.rs` 假 `"0"`、`ir.rs` 泄漏 EU4 类型或资源名、任何 `.gdshader`/Godot shader 语法 |
| `crates/augustus-godot` | 类型转换、资源缓存、`ContentView` 会话共享、有界读模型投影、`fx/`（13 模块 `.gdshader` 发射）、`error_text.rs`（`command_errors_l_english.yml` / `tooltip_l_english.yml`）、`DebugIpcServer` | `augustus-core`, `augustus-eu4`, `godot` | 规则运算、存档版本迁移逻辑、重复的 DDS/文本解析 |
| `apps/augustus-cli` | `map`/`ui`/`headless-sim` 离线验证、`augustus-lockstep` TCP 双端调试、`mcp` 13 工具（`headless` 与 `attached` 双模式） | `augustus-core`, `augustus-eu4` | 进程内嵌入 Godot 运行时 |
| `godot/` | `UiRefreshController`、L5 声明式运行时（`godot/ui/runtime/`）、薄 Binder（`godot/scenes/game/binders/`）、调试壳（`godot/scenes/debug/`、`godot/ui/debug/`）、地图视图 | 3 个 GDExtension 桥接类 | 未注册 `FileAccess`/`ZIPReader` 直读、前端规则校验、Binder 深 `/` 路径或循环 `queue_free()`、手写 `1 << N`、裸连 `world_committed`、手写 `§` 解析、`JSON.parse_string`/`Expression`/`eval` |

### 2.3 未来 `crates/augustus-engine` 抽仓归属（M3-A 目标）

| 类别 | 引擎通用原语（迁入 `augustus-engine`） | EU4 模块专属（保留在 `augustus-eu4`） |
| --- | --- | --- |
| 内容与 Mod | `ContentStack`（含 M3-A 线程安全纯 Rust ZIP 层与 `ResolvedAsset`）、`ContentLayer`、`ReplacePath`、路径安全校验 | EU4 安装校验、`default.map`/`definition.csv`/Clausewitz 历史回放、`defines.lua`、`bookmarks/*.txt`、`dlc/*.dlc`、`.mod` |
| 模拟与观测 | `GameClock`/`GameDate`/`GameSpeed`、`Simulation`、`RandomStream`、`Money`、`Command`/`EventSink`、`DirtyDomains`/`WorldChangeLog`、`Modifier` 聚合器、`SaveCodec`、`lockstep`、`debug::protocol` | EU4 1.37.5 军事/ZOC/海战/科技/理念/宗教/文化/贸易公式与开局装配 |
| UI 与资产 | 通用 UI IR（`UiDocument`/`UiNode`/`UiOverlayPatch`）、`RichSegment`、`godot/ui/runtime/`、DDS/BMFont 解码、`scripted_gui` 挂载契约 | `.gui`/`.gfx` 适配（`eu4_adapter.rs`）、`interface/colors.txt`、`rich_text.rs`、`.yml` 本地化、`interface/fx/*` Clausewitz FX 源解析 |
| 地图渲染 | 省份 ID/归属/政治/边框管线、脏区刷新接口、`ArmyMarkerDiff` | `terrain.bmp` 调色板、`colormap_summer.dds`、`atlas0.dds` 采样约定 |

---

## 3. 核心边界与运行机制

### 3.1 `ContentStack` 与会话级 `ContentView`（`crates/augustus-eu4/src/content.rs`）

- **`replace_paths` 遮蔽生效**：`ContentStack::lookup()` 在 `read()`、`resolve()`、`resolve_first()` 与 `list_files()` 中均执行高优先级层 `blocked.extend(&layer.replace_paths)`，阻断低层穿透；并提供 `resolve_existing_texture()` 与 `ContentRoot::from_stack()`。
- **会话共享视图**：`AugustusSession` 在预开局（`opening_content_view`）与正式会话持有共享不可变 `ContentView`（`Arc<ContentStack>`）；`AssetBridge::for_content` 与 `content_identity` 按内容视图代号建键缓存纹理、UI 文档与材质程序，消除单层/单根旁路。
- **M3-A 遗留冻结项**：`godot/scenes/map/{map_landmarks,settlement_assets,model_materials}.gd` 的 DLC ZIP IO 由 `check_architecture.py` `FROZEN_MODEL_ACCESS` 暂时白名单冻结，待 M3-A 为 `ContentStack` 引入纯 Rust 线程安全 ZIP 层后连同 `SoldierAssets` 一并迁回 Rust。

### 3.2 `World` 单一真相源、`Command` 与 `SaveCodec` v4（`crates/augustus-core`）

- **单一真相源与玩家文案口径**：`World` + `Simulation` 由模拟线程独占写权。核心错误枚举仅携带结构化载荷与稳定英文错误码；玩家可见文案统一走「EU4 原版英文词条优先 + 项目英文 `.po`/`.yml`（`command_errors_l_english.yml` / `tooltip_l_english.yml`）回退」，由 `error_text.rs` 渲染，UI 边界不透出开发诊断或硬编码中文。
- **瞬态 `DirtyDomains`（11 域）与 `EventSink`**：`crates/augustus-core/src/dirty.rs` 维护 `CLOCK`、`TREASURY`、`MONARCH_PWR`、`MANPOWER`、`PROVINCE_ECO`、`CONSTRUCTION`、`MILITARY`、`DIPLOMACY`、`MODIFIERS`、`MAP_CONTROL`、`TRADE`（共 11 位域，`ALL = (1 << 11) - 1`）。`WorldChangeLog` 为纯瞬态运行状态，绝不入档；`EventSink` 在传入 `None` 时零开销短路，开启调试后以有界环形缓冲按单调 `seq` 记录事件。
- **`SaveCodec` v4（`crates/augustus-core/src/save.rs`）**：只写入 `SAVE_SCHEMA_VERSION = 4`；读取兼容 `v1 → v2 → v3 → v4` 逐级迁移（M1 内政字段 → M2-A 多方战争外交 → 时钟五档），通过 `NamedTempFile` + `sync_all()` + `persist()` 原子落盘。干净存档省略 `debug_tainted`，保持逐字节确定性一致；调试修改命令会传播 `debug_tainted = true`。

### 3.3 三类 GDExtension 桥接组件（`crates/augustus-godot`）

`godot/autoload/game_session.gd` 持有三个职责分离的 `GodotClass` 实例（禁止合并为 God Object）：

| 桥接类 | 核心模块 | 职责与主要接口 |
| --- | --- | --- |
| **`AugustusSession`** | `session.rs`、`session/{read_models,runtime,ui_version,land_combat}.rs`、`tooltip.rs`、`debug_ipc.rs`、`save.rs`、`info.rs`、`economy.rs`、`military*.rs`、`naval.rs`、`war_overview.rs` 等 | 会话与开局/存档生命周期（`begin_opening`/`finish_opening`/`start_game`/`save_game`/`load_saved_game`）；异步命令派发（`dispatch_command`）；单轨失效流 `poll_simulation()` 与 `DIRTY_*` 常量；按需 `get_tooltip`；有界只读查询（`get_province_info`/`get_country_info`/`get_shipyard`/`get_peace_view` 等）；受控 Debug/IPC 接口 |
| **`AugustusMapRenderer`** | `map_renderer.rs`、`terrain_textures.rs` | 地图/地形/水体/边界纹理、地表细节（`get_surface_details`）、政治调色板（`get_political_palette`）、探索迷雾与 `ArmyMarkerDiff` |
| **`AugustusAssetBridge`** | `asset_bridge.rs`、`fx/`（13 模块） | 按内容视图缓存原生 `VarDictionary` `UiDocument` IR（`load_ui_document`）、`ImageTexture`、BMFont 字体、颜色表、本地化（`localise_eu4` / `localisation_source`）、富文本编译（`compile_rich_text` / `localise_rich_text`）、书签/DLC 查询，以及按钮/进度条/旗帜/地图/模型 `.gdshader` 组装输出 |

### 3.4 UI 单轨运行时与 FX 组装（L1–L5）

1. **L1–L3 · 单一失效流与统一刷新控制器**：
   - `GameSession._process` 每帧调用一次 `session.poll_simulation()`，取得 `batch.change`（含 `epoch`、`revision`、`dirty_domains`、`dirty_countries`、`dirty_provinces`、`date_changed`、`month_ticked`、`reset`、`clock_changed`）及 `replies` 回执，发出 `world_committed(change)`。
   - 页面不裸连 `world_committed`，统一向 `GameSession.ui_refresh`（`UiRefreshController`）注册逻辑锚点、过滤函数（使用 `AugustusSession.DIRTY_*`）与刷新回调，自动处理可见性休眠/唤醒、同帧合批、重置全刷与可选尾端节流。
2. **L4 · 按需 Tooltip 与有界读模型**：
   - 面板按需调用 `session` 有界只读查询获取数据；所有悬停提示统一经 `UiTooltipManager`（`godot/ui/runtime/ui_tooltip_manager.gd`，`CanvasLayer(layer=100)`，最大 4 层嵌套锁定、循环链接拦截与四象限避边）对接 Rust `get_tooltip`。
3. **L5 · 引擎无关 IR、保留式构建器与安全着色器编译**：
   - `ir.rs` 定义 `UiDocument`/`UiNode`/`UiOverlayPatch`，`eu4_adapter.rs` 负责 `.gui` 降级，原生页通过 `UiSpec` 构造同构 IR，共享 `UiRuntime`、`UiBuilder`、`UiView`（$O(1)$ 逻辑名索引 + 别名 + `mount_template`/`move_template`）与 4 模式 `UiListController`（`POOLED`/`GRID`/`VIRTUAL`/`OVERLAPPING`）。
   - `UiRichText` 消费 Rust 编译的 `RichSegment`，用 `add_text` 防止 BBCode 注入（颜色只解析一次）。
   - `godot/ui/runtime/fx_shader.gd` 作为唯一动态着色器编译器，以 `candidate()` 注入哨兵 uniform `augustus_candidate_uniform` 校验模式与必需采样器/参数，headless 或校验失败时安全退回内置材质。

### 3.5 调试与 AI 可游玩协议（Debug / Loopback IPC / MCP）

- **生产零开销**：未传 `--debug` / `--debug-ipc` 时，不监听端口、不留事件历史、核心拒绝全部调试命令（`debug.disabled`）。
- **Loopback IPC 安全边界**：`DebugIpcServer` 仅绑定 `127.0.0.1:0`，生成 256-bit 随机令牌写入 `<debug-dir>/ipc.json`，校验 `X-Augustus-Token`（单请求头 ≤ 8 KB、体 ≤ 1 MB），后台监听线程仅入队容量 16 的有界队列，由 Godot 主线程轮询处理；`session_save`/`session_load` 通过 `canonicalize` 严格沙箱于 `<debug-dir>/saves/`；任何改状态调试命令置位 `debug_tainted = true` 并显示右上角 `DEBUG` 徽标（`augustus-cli headless-sim` 默认拒读受污染存档，须显式 `--allow-debug-save`）。
- **局内壳与 `mcp` 13 工具**：`debug_console.gd`（`` ` ``/`F10`）、`debug_hover.gd`（`F9` + `Alt`）、`UiInspector` / `UiDriver` 与 `augustus mcp` 共用 `augustus-core::debug::protocol`。13 个工具在 `headless` 与 `attached` 双模式下语义一致：`session_start`、`session_save`、`session_load`、`observe_summary`、`query_state`、`legal_actions`、`poll_events`、`execute_command`、`advance`、`debug_exec`、`screenshot`、`ui_inspect`、`ui_action`。

---

## 4. 不可突破的架构铁律与自动化门禁索引

### 4.1 10 条核心架构铁律

1. **单一真相源**：可变游戏状态只存于 `augustus-core::World` 与 `Simulation`，前端/桥接层/CLI 不维护第二份可写业务状态。
2. **核心纯净性**：`crates/augustus-core/src/` 严禁 UI 成员名、非注释 CJK 文案或退化符号；错误统一使用结构化英文错误码。
3. **单一内容与资产入口**：除白名单与 M3-A 冻结列表外，`godot/` 严禁 `FileAccess`/`ZIPReader` 直读本地或 EU4 文件，统一走 `ContentStack` + `AugustusAssetBridge`。
4. **Shader 与 IR 边界纯净**：`crates/augustus-eu4/src/` 严禁出现 `.gdshader` 或 Godot 着色器语法；`ir.rs` 严禁泄漏 EU4 路径、扩展名或 `GuiDocument`/`EU4_*` 类型。
5. **禁止 God Object 与重复加载**：三大桥接类职责保持分离；`ContentView` 与 `AssetBridge` 按内容视图去重缓存；`country_select.gd` ≤ **450 行**。
6. **零空壳与零退役回流**：严禁铺设未接规则的空壳面板或孤儿玩法脚本，严禁恢复 `FORBIDDEN_PATHS` 与 `RETIRED_SYMBOLS`。
7. **松耦合容错绑定**：`godot/scenes/game/binders/` 严禁出现含 `/` 的 `get_node`/`$` 深路径；只按逻辑 `name` 经 `UiView` 操作控件并静默容忍缺失。
8. **增量列表复用**：Binder 严禁在 `for` 循环体内调用 `.queue_free()`；动态列表使用 `UiView.bind_keyed_list` / `UiListController`。
9. **单轨刷新与统一色码**：禁止在 `godot/scenes/game/` 手写 `1 << N` 位掩码（一律 `AugustusSession.DIRTY_*`）；禁止绕开 `UiRefreshController` 裸连 `world_committed`；禁止前端手写 `§` 色码解析器、`JSON.parse_string` UI 文档或 `Expression`/`eval`。
10. **存档与确定性闭环**：新增核心状态须纳入 `SavedGame` 与 `SaveCodec` 迁移并传播 `debug_tainted`，保持 `BTreeMap`、定点 `Money`/`Decimal` 与确定性 `RandomStream` 约束。

### 4.2 `scripts/check_architecture.py` 10 类自动化检查对照

| 检查项 | 覆盖范围与核心拦截规则 |
| --- | --- |
| 1. `forbidden paths` | 拦截 `FORBIDDEN_PATHS` 中 18 条已退役路径（双轨上下文/绑定/反馈/大厅提示脚本、旧桥接与 `mock.rs`/`map_session.rs`/旧静态空壳目录等） |
| 2. `orphan scripts` | 检查 `godot/scenes/**/*.gd`，拦截含 `panel`/`dialog`/`overview`/`binder`/`preview`/`play`/`new_game` 且未被 `.tscn`/`.gd`/`project.godot` 引用的孤儿脚本 |
| 3. `FileAccess rules` | 扫描 `godot/**/*.gd`，拦截 `LOCAL_FILE_ACCESS` 与 `FROZEN_MODEL_ACCESS` 白名单外的一切 `FileAccess`/`ZIPReader` 及冻结 ZIP 句柄操作 |
| 4. `Binder rules 7/8` | 扫描 `godot/scenes/game/binders/**/*.gd`，拦截含 `/` 的 `get_node`/`$`（规则 7）与 `for` 循环内 `.free()`/`.queue_free()`（规则 8） |
| 5. `UI runtime (rule 9) and IR purity` | 拦截 `godot/ui/runtime/` 与 `godot/scenes/` 手工 `§` 解析、运行时 `JSON.parse_string`/`Expression`/`eval`（规则 9），以及 `ir.rs` 中的 EU4 路径/扩展名/`GuiDocument`/`EU4_*` |
| 6. `EU4 shader purity` | 扫描 `crates/augustus-eu4/src` 全部 `.rs`/着色器/文本/Lua 字面量，拦截 `.gdshader`/`.gdshaderinc`、`shader_type`、`render_mode`、`uniform sampler2D` 等 Godot 语法 |
| 7. `core purity (rule 10)` | 扫描 `crates/augustus-core/src/**/*.rs`，拦截 UI 成员名、非注释 CJK 字符及 `country.rs`/`save.rs` 禁用历史符号 |
| 8. `country_select limit` | 校验 `godot/scenes/country_select/country_select.gd` 行数 ≤ 450 |
| 9. `retired symbols` | 扫描 `crates/`、`apps/`、`godot/` 代码及场景资源，拦截 `RETIRED_SYMBOLS`（23 个已退役双轨订阅/推送与旧地图符号）及 4 个退役 UID |
| 10. `commit rules 11/12` | 拦截 `godot/scenes/game/` 中的 `1 <<` 位掩码手写（规则 11）及 `WORLD_LISTENERS` 11 项白名单之外的 `world_committed` 连接（规则 12） |
