# Project-Augustus 细粒度响应式声明式 UI 架构 RFC

> **文档状态**：已拍板（RFC v1.0 · Accepted 2026-12-08）
> **审计基线**：`main@61be348`（已融合 M0 终验收提交 `88e3582` 与 Konata `445397d`）
> **适用范围**：`crates/augustus-core`、`crates/augustus-eu4`、`crates/augustus-godot`、`godot/ui/runtime/`、`godot/scenes/`、`scripts/check_architecture.py`、`godot/tests/headless_smoke.gd`
> **演进路线**：M1（内政经济闭环期防返工）→ M1.5（响应式核心与增量列表落地）→ M2（重型大战略面板验证）→ M3（抽离 `augustus-engine` 与完整 Mod/`scripted_gui` 生态）

---

## 目录

1. [现状基线审计与痛点定位](#1-现状基线审计与痛点定位)
2. [目标分层架构与数据流](#2-目标分层架构与数据流)
3. [引擎无关 `UiNode` IR 与 EU4 `.gui` / Mod 兼容契约](#3-引擎无关-uinode-ir-与-eu4-gui--mod-兼容契约)
4. [细粒度响应式 `DataContext` 与绑定协议](#4-细粒度响应式-datacontext-与绑定协议)
5. [带 `key` 的增量列表、对象池与虚拟滚动（`UiListController`）](#5-带-key-的增量列表对象池与虚拟滚动uilistcontroller)
6. [大战略专属硬骨头专题设计](#6-大战略专属硬骨头专题设计)
7. [M1 → M1.5/M2 → M3 渐进演进路线图与《M1 UI/Binder 防返工铁律》](#7-m1--m15m2--m3-渐进演进路线图与m1-uibinder-防返工铁律)
8. [关键权衡、风险与待拍板的开放决策](#8-关键权衡风险与待拍板的开放决策)

---

## 1. 现状基线审计与痛点定位

### 1.1 当前 M0（已融合 Konata）真实 UI 管线结构

基于已合入 Konata 的 `main@61be348` 源码，Project Augustus 当前的 UI 管线可概括为 **“Rust 解析 EU4 `.gui`/`.gfx` → JSON 跨 FFI → Godot 构建保留式控件树 → 粗粒度信号驱动 Binder 命令式刷新”**：

1. **模拟与命令层（`crates/augustus-core`）**：
   - `World` 与 `Simulation`（`crates/augustus-core/src/world.rs`, `simulation.rs`）已实现单一真相源与去 UI 化；
   - `Command` / `CommandOutcome` / `CommandError`（`crates/augustus-core/src/command.rs`）已收口全部 11 类写操作，提供稳定 `error_code()`；
   - 仅存在一个极粗粒度的变更标记：`World.control_changed: bool`（`world.rs:85`）。
2. **内容与 UI 解析层（`crates/augustus-eu4`）**：
   - `ContentStack`（`crates/augustus-eu4/src/content.rs`）已支持多层优先级与 `replace_paths` 截断；
   - `interface/gui.rs` 与 `interface/model.rs` 将 EU4 `.gui` 归一化为 `GuiDocument` / `GuiNode`（`GuiNodeKind::from_type_key` 已大小写不敏感，覆盖 `Window` / `ContainerWindow` / `Button` / `Icon` / `InstantTextBox` / `TextBox` / `GridBox` / `ListBox` / `OverlappingElementsBox` / `EditBox` / `CheckBox` / `Scrollbar`）；
   - `interface/localisation.rs` 与 `interface/colors.rs` 已统一本地化与 `InterfaceColors` / `textcolors` 解析，提供 `format_eu4_text_with()`。
3. **GDExtension 桥接层（`crates/augustus-godot`）**：
   - 已拆分为 `AugustusSession`（`session.rs`）、`AugustusMapRenderer`（`map_renderer.rs`）、`AugustusAssetBridge`（`asset_bridge.rs`）；
   - `AugustusSession` 已有**增量差分先例**：`army_marker_fp: BTreeMap<u32, u64>` 配合 `map_renderer::diff_army_markers()`（`session.rs:38, 372-417`），仅重建指纹变化或在屏的军队字典；
   - `AugustusAssetBridge` 已按规范化路径在 `UiSession.documents: HashMap<PathBuf, GuiDocument>` 去重缓存，并以 `textures: HashMap<PathBuf, Gd<ImageTexture>>` 缓存纹理。
4. **Godot 保留式运行时与薄 Binder（`godot/ui/runtime/` & `godot/scenes/`）**：
   - `UiRuntime`、`UiBuilder`、`UiView`、`UiScrollbar`、`UiFontCache`、`UiDiagnostics`、`UiType` 构成 M0 运行时，实现了缺失控件静默降级、去重诊断（`UiDiagnostics`）与 `register_dynamic_overlay` 钩子预留；
   - `main@61be348` 已合入 Konata 带来的能力：`responsive_layout`、`if_resolution` + `fit_window()`、`instance_template()`、作用域 `find_named(name, within)`、`UiFlagCache`、以及 `game.gd` 的 `_queue_world_refresh()` 同帧去重刷新；
   - `scripts/check_architecture.py`（6 项硬规则）与 `godot/tests/headless_smoke.gd` 已接入 CI。

### 1.2 已做对的架构资产（必须保留与放大）

- **Retained 控件树底座**：控件树在窗口打开时一次性由 `UiBuilder` 构建并长期留存，避免了每帧 Virtual-DOM 全树重算与光标/滚动态丢失。
- **命名解耦与容错协议**：`UiView` 按控件 `name` 访问并记录 `UiDiagnostics`，天然满足 EU4 第三方 Mod 删改控件不崩溃的底线。
- **Rust 单一真相源 + 同源 `Command`**：AI、玩家、CLI/MCP 共享 `World::execute`，为后续声明式 Action 派发提供了干净的强类型靶点。
- **指纹差分意识已萌芽**：`diff_army_markers`（Rust 侧）与 `military_overview.gd:64-82` 的 `_army_rows` 按 `id` 复用（Godot 侧）已经证明了增量更新在实战中的必要性。

### 1.3 面向 M1/M2（15～30 个重型面板）的 7 大实证痛点

随着 M1（经济页、君主点数/稳定、核心化、要塞开关、贷款）与 M2（外交视图、多方和谈、科技/理念、贸易节点、账本 Ledger、Outliner、修饰符图标、嵌套 Tooltip）面板数量从当前的 3 个薄 Binder 膨胀至 15～30 个，当前实现会在以下 7 处触发明显工程与性能瓶颈：

| # | 痛点类别 | 源码实证位置 | M1/M2 规模化后的具体后果 |
| --- | --- | --- | --- |
| **P1** | **粗粒度广播 + 隐藏/全量快照风暴** | `game_session.gd:4-5, 64-67`<br>`game.gd:58-59, 138-157`<br>`province_info_panel.gd:58-104` | 仅有 `clock_changed` / `world_changed` 两个全局信号。8× 倍速下每日推进都触发 `game.gd:_refresh_selection(false)`，一次性跨 FFI 构造 6 份 `VarDictionary`（`get_army_info` / `get_province_info` / `get_country_info` / `get_construction_info` / `get_recruitment_info` / `get_army_organization_info`），且 `province_info_panel.gd` 不管当前在哪个 Tab 都会拼完 4 个页签的文本。扩至 20+ 面板后，即使只有 2 个面板打开，未严格判空的面板也会持续产生无用 FFI 分配与 GC 压力。 |
| **P2** | **UI 文档仍走 JSON 字符串往返 & 字体缓存未跨窗口共享** | `asset_bridge.rs:274-283, 312`<br>`report.rs:98-105`<br>`ui_runtime.gd:32-38` | `load_eu4_ui_document` 每次命中缓存仍重新执行 `document_json(stored)` 序列化整棵 `GuiDocument`，GDScript 再 `JSON.parse_string()` 反序列化；同时 `ui_runtime.gd:38` 每次 `open()` 都新建 `UiFontCache`，导致 `FontFile` 与字形表按窗口重复构造。频繁开关子弹窗或动态实例化模板时卡顿明显。 |
| **P3** | **`UiView` 线性 DFS 查找 + 重复分配纹理/样式对象** | `ui_view.gd:15-18, 67-76, 78-83, 143-150` | 每次 `set_text` / `set_visible` / `set_tooltip` / `set_sprite_frame` 都全树递归 `_find(root, name)`（$O(N)$），200 节点的重型 EU4 `.gui` 刷新 40 字段即遍历 ~8,000 次节点。`set_sprite_frame` 每次无条件 `AtlasTexture.new()` + `StyleBoxTexture.new()`；`bind_button` 未做重复连接保护；且每个 Binder 都在手写 `_set_text(names: Array, ...)` 别名循环（`topbar_binder.gd:117-141`、`speed_controls_binder.gd:89-100`、`province_view_binder.gd:71-75`）。 |
| **P4** | **`bind_list` 破坏保留态且存在模板自毁 Bug** | `ui_view.gd:92-135`<br>`military_panel.gd:69-102`<br>`military_overview.gd:64-82` | `UiView.bind_list` 每次刷新全量 `child.queue_free()` 后重建行控件，既丢失滚动位置/焦点，又在 `template` 位于 `item_host` 内部时（如 `headless_smoke.gd:120-122`）**于首次调用后把模板本身销毁**，二次刷新退化为裸 `Button.new()`！`bind_overlapping` 与 `military_panel.gd` 同样每帧全销毁重建；反观 `military_overview.gd` 被迫手工自建 `_army_rows` 字典复用，导致同类逻辑四处重复。更无法承载 300+ 国家 / 4,000+ 省份的账本与 Outliner。 |
| **P5** | **Binder 胶水与多层信号透传膨胀** | `province_info_panel.gd:5-15, 39-50`<br>`game.gd:44-57, 131-291`<br>`topbar_binder.gd:67-110` | `province_info_panel.gd` 为 11 个操作声明了 11 个纯透传 `signal`，`game.gd` 又写 11 个回调再转发给 `GameSession` 再转发给 `AugustusSession`。同时 `topbar_binder.gd` 在每次日更中无条件拼接 11 字段的 `_finance_tooltip` 字符串（哪怕鼠标根本没悬停）。进入 M1/M2 增加 30+ 新命令后，胶水代码将成为主要维护负担。 |
| **P6** | **IR 耦合 EU4 专属假设，原生面板被迫双轨分裂** | `model.rs:200-236`<br>`ui_runtime.gd:42`<br>`ui_builder.gd:74, 256-267` | `GuiNode` 驻留在 `augustus-eu4` 且字段紧贴 EU4 私有命名；`ui_runtime.gd:42` 硬编码 EU4 相对路径决定 `baseline_layout`；所有元数据键前缀为 `eu4_*`；运行时只懂 EU4 绝对定位，缺少现代 `Flex`/`Grid` 与 `ThemeToken` 原语。导致原生面板（经济/建造/军事过渡页、调试器、启动器、未来非 EU4 游戏）无法复用同一运行时。 |
| **P7** | **富文本双套分裂且缺乏内联图标与嵌套锁定 Tooltip** | `localisation.rs:55-91`<br>`ui_builder.gd:496-516`<br>`ui_view.gd:37-40` | Rust `format_eu4_text_with` 已接通 `InterfaceColors`，但 `ui_builder.gd:_to_bbcode` 又维护了一套 8 色硬编码解析器（未转义 `[`、不支持 `£adm£` 图标宏、未闭合标签）。Tooltip 仅靠 Godot 默认 `tooltip_text` 纯字符串，既无法展示修饰符来源拆解，也无法实现 CK3/Vic3 级“延时锁定 + 嵌套悬停”。 |

---

## 2. 目标分层架构与数据流

本架构采用 **“Paradox Jomini 数据上下文 + SolidJS 细粒度保留树更新”** 折中范式：

- **结构只建一次（Retained）**：`UiBuilder` 从引擎无关的 `UiNode` IR 一次性构建 Godot `Control` 树并建立 $O(1)$ 槽位索引；
- **状态按需投影（Subscription-Driven）**：仅对当前**可见/活跃**的面板与作用域计算并推送脏变更，未打开面板 0 FFI、0 投影开销；
- **更新精准到字段（Fine-Grained）**：Godot 侧 `UiDataContext` 按路径分发并做脏值短路，直接更新目标控件属性或经 `UiListController` 执行带 `key` 的局部 Diff；
- **交互收口到强类型命令（Typed Command Bus）**：声明式 Action 与薄 Binder 均通过统一 `CommandDispatcher` 下达 `augustus_core::Command`。

### 2.1 端到端分层架构图

```mermaid
flowchart TD
    subgraph Content["外部只读内容 & 原生模板"]
        EU4Files["EU4 .gui / .gfx / localisation / colors.txt\n(Base + DLC + Mod via ContentStack)"]
        NativeSpec["引擎原生声明式组件 UiSpec\n(Flex / Grid / ThemeToken)"]
        BindingSheets["外置绑定清单 & Mod Overlay Patches\n(UiBindingSheet / scripted_gui)"]
    end

    subgraph RustCore["Rust 模拟核心 · crates/augustus-core"]
        World["World + Simulation 单一真相源\n+ 轻量 DirtyDomain / dirty_entities / world_revision"]
        CommandBus["World::execute(Command, GameDate)\n-> Result<CommandOutcome, CommandError>"]
    end

    subgraph RustIR["Rust 通用 UI IR & 适配器层 · M1.5 augustus-eu4::interface -> M3 augustus-engine::ui"]
        Eu4Adapter["EU4 .gui/.gfx Adapter\n(像素坐标 / Sprite / if_resolution 归一化)"]
        NativeAdapter["Native UiSpec Adapter\n(Flex / Grid / ThemeToken)"]
        UiIR["通用 UiDocument / UiNode IR\n+ UiOverlayPatch 合并器"]
        RichCompiler["RichTextCompiler\n(§色码 / £图标£ / 概念链接 -> RichSegment)"]
    end

    subgraph RustBridge["Rust ↔ Godot 桥接与投影层 · crates/augustus-godot"]
        AssetBridge["AugustusAssetBridge\n(缓存原生 VarDictionary IR / Texture / Font / Loc)"]
        UiStateBridge["AugustusUiBridge (或 Session 扩展)\n活跃订阅表 + Slice 投影 + 指纹差分 + Revision 批次"]
        CmdBridge["统一 dispatch_command(type, payload)\n-> { ok, code, message, args, outcome }"]
        TooltipProvider["按需 Tooltip 查询\nget_tooltip(ref, scope) -> TooltipDocument"]
    end

    subgraph GodotRuntime["Godot 保留式声明式运行时 · godot/ui/runtime/"]
        UiRuntime["UiRuntime\n(窗口生命周期 / 响应式 fit_window / Overlay 槽)"]
        UiBuilder["UiBuilder\n(UiNode IR -> Retained Control 树 · Absolute+Flex+Grid)"]
        UiView["UiView\n(O(1) 槽位索引 / 别名 / 帧缓存 / 脏值短路 / 缺失容错)"]
        DataCtx["UiDataContext & UiBindingEngine\n(层级作用域 / 订阅管理 / 白名单格式化器)"]
        ListCtrl["UiListController / UiGridController / UiVirtualListController\n(稳定 key Diff + 对象池 + 虚拟滚动)"]
        RichRT["UiRichText & UiTooltipManager\n(内联图标 BBCode + 嵌套延时锁定 Tooltip 栈)"]
    end

    subgraph ThinLayer["薄业务 Binder · godot/scenes/game/binders/"]
        Binders["Topbar / Province / Economy / Diplomacy / Ledger\n(仅承接声明式 Spec + 复杂交互/弹窗/地图联动)"]
    end

    EU4Files --> Eu4Adapter
    NativeSpec --> NativeAdapter
    Eu4Adapter --> UiIR
    NativeAdapter --> UiIR
    BindingSheets --> UiIR
    UiIR --> AssetBridge
    RichCompiler --> AssetBridge
    RichCompiler --> TooltipProvider

    World -->|"只读投影 + DirtyDomain"| UiStateBridge
    World -->|"按需查询"| TooltipProvider
    CmdBridge --> CommandBus
    CommandBus -->|"更新 World + 递增 revision"| World

    AssetBridge -->|"原生 VarDictionary (零 JSON)"| UiBuilder
    UiBuilder --> UiRuntime
    UiRuntime --> UiView
    UiStateBridge -->|"每帧单次 poll_ui_patches(rev)"| DataCtx
    DataCtx --> UiView
    DataCtx --> ListCtrl
    ListCtrl --> UiView
    TooltipProvider -->|"悬停懒拉取"| RichRT
    UiView --> RichRT
    Binders -->|"注册 BindingSheet + 处理复杂交互"| DataCtx
    Binders -->|"派发 Action"| CmdBridge
    UiView -->|"声明式 Action"| CmdBridge
```

### 2.2 五层职责边界表

| 分层 | 所在位置（M1–M2 → M3） | 唯一职责 | 严格禁令 |
| --- | --- | --- | --- |
| **1. 模拟核心层** | `crates/augustus-core`（M3 拆分通用内核至 `augustus-engine`） | 纯规则状态机、确定性 Tick、`Command` 执行、维护纯领域 `DirtyDomain` 位掩码与 `world_revision` | 严禁出现控件名、Tooltip 展示文案、颜色值、BBCode、EU4 路径或 Godot 类型 |
| **2. UI IR 与适配器层** | M1.5 `crates/augustus-eu4/src/interface/` → M3 `crates/augustus-engine/src/ui/` | 定义引擎无关 `UiDocument`/`UiNode`/`UiOverlayPatch`/`RichSegment`；各游戏模块提供 Adapter 将外部模板（如 EU4 `.gui`）编译为统一 IR | 通用 IR 结构中严禁硬编码 EU4 文件名或玩法业务枚举 |
| **3. 跨语言桥接与状态投影层** | `crates/augustus-godot`（`asset_bridge.rs`, `session.rs`, 新增 `ui_bridge.rs`） | ① 缓存原生 `VarDictionary` IR、纹理、字体；② 维护活跃订阅表，仅对打开面板投影并输出增量批次；③ 按需构建 `TooltipDocument`；④ 统一 `dispatch_command` 路由与错误文案映射 | 严禁包含玩法公式；严禁在无订阅者时为隐藏面板构筑快照；严禁每次读取重新 JSON 序列化文档 |
| **4. Godot 保留式运行时** | `godot/ui/runtime/` | IR 建树、$O(1)$ 控件索引、缺失容错、层级 `UiDataContext`、受限白名单格式化、带 `key` 列表 Diff/池/虚拟滚动、内联图标富文本、嵌套锁定 Tooltip | 严禁引入自由表达式 `eval`；严禁出现 EU4 业务规则计算或直读 EU4 磁盘资产 |
| **5. 薄业务 Binder** | `godot/scenes/game/binders/` | 为具体窗口挂载模板、声明绑定清单、承接地图联动/弹窗确认/多步表单等 20% 复杂交互 | 严禁维护第二份可写业务状态；严禁深层节点路径查找；严禁手写全量 `queue_free()` 列表刷新；严禁多层透传命令信号 |

### 2.3 Rust ↔ Godot 跨语言协议对比与选型

| 方案 | 静态 UI IR 传输 | 动态业务状态传输 | 未打开面板开销 | FFI 调用频次/帧 | 结论 |
| --- | --- | --- | --- | --- | --- |
| **A. 全量 JSON 字符串（当前 IR 方案）** | 每次 `document_json()` + `JSON.parse_string()` | 若用于状态同样需序列化/解析 | 高 | $O(\text{面板数})$ | **淘汰**：双端分配与解析开销大 |
| **B. 粗粒度全量 `VarDictionary` 拉取（当前状态方案）** | 缓存原生 `VarDictionary` | 每次刷新拉完整国家/省份字典 | 若漏判可见性则浪费 | $6 \sim 30+$ 次/日 | **保留为冷启动/低频查询**（如选国预览、打开弹窗首帧） |
| **C. 活跃订阅 + Slice 增量批次（Typed `Variant`/`Packed*Array`）** | Rust 缓存原生 `VarDictionary`（首次编译后零 JSON） | 按 `(scope, slice)` 订阅，每帧单次 `poll_ui_patches(since_rev)` 仅返回变化切片的增量字段与虚拟列表窗口 | **严格 0 开销**（隐藏自动暂停订阅） | **恒定 $\le 1$ 次/帧** | **推荐主力方案**（M1.5 落地） |
| **D. 共享内存 / 裸指针环形缓冲区** | 二进制 FlatBuffer | 裸指针读写 | 0 | 1 次 | **不采纳**：破坏 GDExtension 安全边界，GDScript 侧解包复杂度远高于收益 |

### 2.4 声明式绑定 vs 薄 Binder 的清晰切分边界

| 归属 | 适用场景（约占比） | 具体示例 |
| --- | --- | --- |
| **声明式绑定（`UiBindingEngine` 自动接管）** | 约 **75%～80%** 的机械同步 | 文本与本地化插值、正负号/千分位/百分比格式化、阈值变色（国库赤字红字）、精灵切帧（`icon_gold` 1/2 帧）、进度条数值、显隐与禁用态、简单动态列表/网格/虚拟表项渲染、Tooltip 懒引用挂载、单步无确认按钮直接派发 `Command`（如开关要塞、借贷、升稳、开始造核） |
| **薄 Binder（GDScript 手写承接）** | 约 **20%～25%** 的状态编排交互 | 地图与 UI 双向联动（选省/选军/右键行军、相机居中）、二次确认弹窗流（宣战、解散军队、破产警告）、多步交互草稿（和谈割地勾选与实时 `quote_peace` 报价）、自定义入场/呼吸 Tween 动画与音效编排、无 EU4 资产时的最小回退壳 |

---

## 3. 引擎无关 `UiNode` IR 与 EU4 `.gui` / Mod 兼容契约

### 3.1 通用 `UiNode` IR 核心数据结构草案（Rust）

在 M1.5 期间可先落位于 `crates/augustus-eu4/src/interface/ir.rs`（与现有 `GuiNode` 平滑演进），并在 M3 整体零语义修改迁入 `crates/augustus-engine/src/ui/ir.rs`：

```rust
// 目标归属：M1.5 crates/augustus-eu4/src/interface/ir.rs -> M3 crates/augustus-engine/src/ui/ir.rs

#[derive(Debug, Clone, PartialEq)]
pub struct UiDocument {
    pub id: String,                         // 规范化逻辑路径，如 "interface/topbar.gui" 或 "native://economy"
    pub source_layer: String,               // 来源 ContentLayer id（"base" / mod_id / "native"）
    pub coordinate_space: UiCoordSpace,     // Baseline1080 | ViewportAnchored | FlowLayout
    pub roots: Vec<UiNode>,
    pub templates: BTreeMap<String, UiNode>,// 顶层可实例化列表/弹窗模板（解决 EU4 顶层模板查找问题）
    pub properties: Vec<UiField>,           // 保真保留文档级未知字段
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiCoordSpace {
    /// EU4 经典 1920x1080 基准坐标（支持 if_resolution 规则与 fit_window 缩放）
    Baseline1080,
    /// 按父容器锚点百分比定位（兼容非 baseline EU4 窗口）
    ViewportAnchored,
    /// 现代引擎原生流式布局（Flex / Grid）
    FlowLayout,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiNode {
    /// 逻辑稳定名（对应 EU4 `name`；缺失时允许 None，仅静态装饰）
    pub name: Option<String>,
    /// 外部适配层保留的原始类型键（诊断与 Mod 调试用，如 "guiButtonType"）
    pub source_type: Option<String>,
    pub kind: UiWidgetKind,
    pub layout: UiLayoutSpec,
    pub style: UiStyleSpec,
    pub interaction: UiInteractionSpec,
    /// 声明式数据绑定（EU4 .gui 解析初始为空，可由 BindingSheet 或原生 UiSpec 注入）
    pub bindings: Vec<UiBinding>,
    /// 声明式交互动作（点击/切换/滑条提交 -> Command 或局部事件）
    pub actions: Vec<UiActionBinding>,
    /// 具名扩展槽位（供 Mod Patch 或 scripted_gui 安全挂接子窗口）
    pub slots: Vec<String>,
    pub children: Vec<UiNode>,
    /// 完整保留未知属性（确保 EU4 .gui / Mod 私有字段零丢失）
    pub extensions: Vec<UiField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiWidgetKind {
    Window,
    Container,
    Text,
    Icon,
    Button,
    CheckBox,
    EditBox,
    Slider,          // M1 经济陆军维护费滑条、设置音量等急需原语
    ProgressBar,     // 建造/造核/围城/招募进度原语
    List,            // 对应 EU4 listboxType 及通用列表
    Grid,            // 对应 EU4 gridBoxType 及通用网格
    OverlappingBox,  // 对应 EU4 overlappingElementsBoxType
    Scrollbar,
    SlotAnchor,      // 纯挂载锚点，供 Mod/scripted_gui 注入
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiLayoutMode {
    Absolute(AbsoluteLayout),
    Flex(FlexLayout),
    Grid(GridLayout),
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiLayoutSpec {
    pub mode: UiLayoutMode,
    pub visible: bool,                           // 默认 true；对应 EU4 dontRender = yes -> false
    pub clipping: bool,
    pub responsive_rules: Vec<UiResponsiveRule>, // 承接 Konata 移植的 if_resolution 条件覆写
}

#[derive(Debug, Clone, PartialEq)]
pub struct AbsoluteLayout {
    pub anchor: UiOrientation,                   // 9 方向锚点
    pub position: Option<UiVec2>,
    pub show_position: Option<UiVec2>,
    pub hide_position: Option<UiVec2>,
    pub size: Option<UiVec2>,
    pub max_size: Option<UiVec2>,                // 对应 maxWidth / maxHeight
    pub fullscreen: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlexLayout {
    pub direction: FlexDirection,                // Row | Column
    pub gap: f32,
    pub padding: [f32; 4],                       // top, right, bottom, left
    pub align_items: FlexAlign,                  // Start | Center | End | Stretch
    pub justify: FlexJustify,                    // Start | Center | End | SpaceBetween
    pub grow: f32,
    pub min_size: Option<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridLayout {
    pub columns: u32,
    pub max_rows: Option<u32>,
    pub slot_size: Option<[f32; 2]>,
    pub h_gap: f32,
    pub v_gap: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiStyleSpec {
    pub sprite: Option<String>,                  // 合并 EU4 spriteType / quadTextureSprite
    pub frame: Option<u32>,
    pub scale: Option<f32>,
    pub rotation_deg: Option<f32>,
    pub font: Option<String>,
    pub text: Option<String>,                    // 本地化 key 或静态文本
    pub text_align: Option<TextAlign>,
    pub theme_token: Option<String>,             // 原生面板主题 Token（如 "panel.card", "text.muted"）
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiInteractionSpec {
    pub pass_through: Option<bool>,              // 对应 alwaysTransparent；None 时由运行时按表面规则推导
    pub shortcut: Option<String>,
    pub click_sound: Option<String>,
    pub tooltip_key: Option<String>,             // 静态本地化 Tooltip key
    pub tooltip_ref: Option<String>,             // 动态结构化 Tooltip ID（如 "finance.treasury"）
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiBinding {
    pub target: UiBindingTarget,                 // Text | Visible | Disabled | SpriteFrame | ColorToken | Progress | ContextScope | ListItems
    pub source_path: String,                     // 点分路径，如 "player.treasury"
    pub transform: Option<UiTransformSpec>,      // 受限白名单转换器（无 eval）
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiActionBinding {
    pub trigger: UiActionTrigger,                // Click | Toggle | SliderCommit | TextSubmit
    pub kind: UiActionKind,                      // Command { id, args_map } | LocalEvent(String) | OpenPanel(String)
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiOverlayPatch {
    pub patch_id: String,
    pub target_document: String,
    pub target_node_name: String,
    pub op: UiPatchOp,
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiPatchOp {
    AppendChild(UiNode),
    InsertBefore(UiNode),
    InsertAfter(UiNode),
    ReplaceNode(UiNode),
    SetVisible(bool),
    OverrideStyle(UiStyleSpec),
    AttachBindings(Vec<UiBinding>),
}
```

### 3.2 EU4 `.gui` 无损映射规则与现有代码衔接

EU4 Adapter（`crates/augustus-eu4/src/interface/eu4_adapter.rs`）作为消费 `GuiDocument` 的编译阶段，负责将 Clausewitz 语法无损降低为通用 `UiDocument`：

| EU4 `.gui` 语法要素 | 通用 `UiNode` 映射结果 | 无损保真与诊断要点 |
| --- | --- | --- |
| `windowType` / `eu3dialogtype` | `UiWidgetKind::Window` + `AbsoluteLayout` | 区分 `position` 与 `show_position`/`hide_position`（沿用 `gui.rs:145-157` 已验证规则）；`plain_windows` 与 `baseline_layout` 由 Adapter 依据文件特征写入 `coordinate_space`，**移除 `ui_runtime.gd:42` 硬编码 EU4 路径** |
| `containerWindowType` | `UiWidgetKind::Container` + `AbsoluteLayout` | 顶层无父容器的模板窗口同步索引到 `UiDocument.templates`（直接兼容 Konata `instance_template()`） |
| `iconType` | `UiWidgetKind::Icon` | 优先解析顶层 `frame`/`scale`，缺省回退 `properties`（修复 M0 `ui_builder.gd:133, 436` 缺陷） |
| `instantTextBoxType` / `textBoxType` | `UiWidgetKind::Text` | 映射 `font`, `format`, `maxWidth`/`maxHeight`；保留 `source_type` 区分是否可滚动 |
| `guiButtonType` / `checkboxType` | `UiWidgetKind::Button` / `CheckBox` | 合并 `spriteType`/`quadTextureSprite` 到 `style.sprite`，`buttonText`/`buttonFont` 归一到 `style.text`/`style.font`；`CheckBox` 在 `Baseline1080` 下沿用双帧精灵样式 |
| `listboxType` / `gridBoxType` / `overlappingElementsBoxType` | `UiWidgetKind::List` / `Grid` / `OverlappingBox` | 映射 `spacing`, `slotsize`, `max_slots_horizontal/vertical`, `format`（居中/左对齐） |
| `if_resolution` 块 | `UiLayoutSpec.responsive_rules` | 在 Rust 解析期直接结构化为 `{ min_width, max_width, min_height, max_height, offset_override, size_override }`，淘汰 GDScript 手工扫描 `properties` 数组 |
| 未知控件 / 未知属性 | `UiWidgetKind::Unknown(key)` / `node.extensions` | 不崩溃、不丢数据，记录到 `UiDiagnostics` |

### 3.3 外置绑定清单（Sidecar `UiBindingSheet`）与 Mod / `scripted_gui` 兼容契约

EU4 原版与 Mod 的 `.gui` 文件只描述视觉树而不含 Augustus 的响应式绑定表达式。为在不修改任何游戏原文件的前提下启用声明式绑定，引入两级叠加机制：

1. **外置绑定清单（`UiBindingSheet`）**：
   - 每个游戏窗口（如 `topbar`、`provinceview`、`countryeconomyview`）维护一份按**逻辑槽位 + 控件名别名表**声明的绑定清单（例如 `["text_gold", "treasury"] -> player.treasury`），在窗口挂载时由 `UiBindingEngine` 按名注入到对应 `UiNode`/控件。
   - **Mod 删除/改名/挪层级容错**：只要 Mod 保留了任一别名控件（哪怕挪到了不同父容器或改变了像素位置），绑定自动生效；若 Mod 彻底删除了该控件，`UiView` 静默跳过并去重写入 `UiDiagnostics`，绝不阻断其余控件绑定。
   - **Mod 新增静态控件**：纯视觉图标/边框由 `UiBuilder` 自动构建渲染，无需 Binder 感知。
2. **Mod Patch 与 `scripted_gui` 叠加（M3 完整启用，M1.5 保持接口兼容）**：
   - **静态覆写**：`ContentStack` 负责同名 `.gui`/`.gfx` 文件级覆盖与 `replace_path` 截断；新增的 `UiOverlayPatch` 允许非侵入式向目标窗口的具名 `SlotAnchor` 或指定 `target_node_name` 注入子控件，避免多个 Mod 覆盖同一个大 `.gui` 文件互相打架。
   - **动态 `scripted_gui` 挂载**：沿用并升级 M0 `ui_runtime.gd:74-81` 已预留的 `register_dynamic_overlay(host_window, overlay_id, scope_provider)`：当 `host_window` 打开或对应 `scope` 的 `revision` 递增时，运行时向 Rust `scripted_gui` 评估器查询该 overlay 的显隐与按钮 `ai_will_do`/`trigger` 启用态，按钮点击统一走 `Command::ExecuteScriptedGui { gui_id, button_name, scope }`。

---

## 4. 细粒度响应式 `DataContext` 与绑定协议

### 4.1 层级作用域模型（Jomini `datacontext` 范式）

受 Paradox Jomini `datacontext` 与 SolidJS 响应式作用域启发，Godot 运行时建立树状继承的 `UiDataContext`：

```text
RootContext (scope = "root")
 ├── clock.*                      # date, paused, speed, is_month_tick
 ├── session.*                    # player_tag, is_started
 ├── PlayerContext (scope = "country:<player_tag>")
 │    ├── finances.*              # treasury, monthly_tax, monthly_production, fort_maintenance, army_maintenance, loans_count, monthly_balance, treasury_negative
 │    ├── monarch_power.*         # adm, dip, mil, adm_gain, dip_gain, mil_gain, cap
 │    ├── stability.*             # value, cost_to_boost, can_boost
 │    └── manpower.*              # available, capacity, monthly_recovery
 └── SelectionContext (动态切换实体 ID，无需销毁重建 UI 树！)
      ├── ProvinceContext (scope = "province:<selected_province_id>")
      │    ├── core_info.*        # id, name, owner_tag, controller_tag, development, autonomy, is_core, coring_progress
      │    ├── economy.*          # monthly_tax, monthly_production, fort_level, fort_mothballed
      │    ├── construction.*     # active_project, options[]
      │    └── owner_country -> 引用 CountryContext(owner_tag)
      └── ListItemContext (scope = "item:<stable_key>", 挂在每个复用行控件上)
           └── item.*             # 当前行的切片字段，同时可向上访问父级 player.* / province.*
```

**关键收益**：切换选中省份时，只需要调用 `province_ctx.rebind_entity("province", new_province_id)`，向 Rust 切换订阅句柄并应用一次差异补丁，整棵省份保留控件树零销毁、零重建，输入焦点与滚动位置自然保留。

### 4.2 跨 FFI 脏更新机制（Revision + 订阅注册 + 限流策略）

#### (1) Rust 核心层轻量脏追踪（零 UI 污染）

在 `crates/augustus-core/src/world.rs` 中，将现有的 `control_changed: bool`（`world.rs:85`）自然扩展为纯领域脏集（**`#[serde(skip)]`，绝不写入存档，不影响确定性**）：

```rust
// crates/augustus-core/src/dirty.rs（纯领域变更标记，零 UI 依赖）
bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct DirtyDomains: u32 {
        const CLOCK        = 1 << 0;
        const TREASURY     = 1 << 1; // 国库、收支、贷款
        const MONARCH_PWR  = 1 << 2; // 君主点数、稳定
        const MANPOWER     = 1 << 3; // 人力
        const PROVINCE_ECO = 1 << 4; // 发展度、自治、核心化、生产、要塞
        const CONSTRUCTION = 1 << 5; // 建造队列
        const MILITARY     = 1 << 6; // 军队、招募、行军、战斗
        const DIPLOMACY    = 1 << 7; // 战争、停战、同盟、关系
        const MODIFIERS    = 1 << 8; // 分层修正变化
        const MAP_CONTROL  = 1 << 9; // 替代原 control_changed
    }
}

#[derive(Debug, Default)]
pub struct WorldChangeLog {
    pub revision: u64,                  // 每次状态变更单调递增
    pub domains: DirtyDomains,
    pub countries: BTreeSet<String>,    // 发生变化的国家 tag（空集合+全局域时表示全体）
    pub provinces: BTreeSet<u32>,       // 发生变化的省份 id
    pub armies: BTreeSet<u32>,          // 发生变化的军队 id
    pub month_ticked: bool,             // 本批次是否跨越了月初结算
}
```

#### (2) Rust 桥接层活跃订阅表（未打开面板 0 FFI 开销）

在 `crates/augustus-godot/src/ui_bridge.rs` 中维护活跃订阅表：

- **注册/注销/休眠**：
  - `subscribe_slice(sub_id: String, scope: String, slice: String, query: Dictionary)`
  - `set_subscription_active(sub_id: String, active: bool)`（由 `UiRuntime` 监听 Godot `visibility_changed` 自动维护！）
  - `unsubscribe_slice(sub_id: String)`（控件 `tree_exited` 自动回收）
- **单次批次拉取**：`poll_ui_patches(since_revision: int) -> Dictionary`
  1. 若 `world.revision == since_revision` 且无待决切省/切页请求，直接返回空字典（**O(1) 零分配**）。
  2. 遍历 `active == true` 的订阅项，仅当订阅的 `DirtyDomains` 与实体 ID（如 `province:118` 或 `country:FRA`）命中本次 `WorldChangeLog` 时，才调用对应 Slice 投影函数。
  3. 对投影结果计算字段级哈希/比对上一版缓存（复刻 `army_marker_fp` 思路），**仅把真正变化的键值对写入返回补丁** `{ revision, patches: { sub_id: { changed_fields... } } }`。
- **高频推进限流（Throttling）策略**：
  - 每个订阅自带刷新优先级等级 `RefreshPolicy`：
    - `Immediate`（顶栏日期/国库/选中省份核心操作）：每次有变更且同帧合并后立即下发；
    - `Throttled(ms=150)`（军事总览、Outliner、军队进度条）：8× 倍速连续跨日时每 150ms 合并下发一次，暂停/单步时立刻刷新；
    - `MonthOrManual`（账本 Ledger 300+ 国家大表）：仅在月结（`month_ticked == true`）、用户点击排序/筛选、或游戏暂停时刷新，避免高速推进时反复全表重排。

### 4.3 刻意克制的声明式绑定语法边界

为防止 GDScript 侧演化出难以调试、存在安全与性能隐患的脚本引擎，绑定语法**严格遵循“路径 + 白名单纯转换器”原则**：

| 允许能力 | 语法示例 | 求值位置与复杂度 |
| --- | --- | --- |
| 点分路径取值 | `"player.finances.treasury"` / `"item.days_remaining"` | `UiDataContext` 查表，$O(\text{depth})$ |
| 白名单格式化器（枚举驱动） | `fmt: "signed_money"`、`fmt: "percent_1"`、`fmt: "ratio"`（参数 `["available", "capacity"]`） | 预注册纯函数表，零反射 |
| 本地化与安全模板 | `loc: "PROVINCE_TAX_FMT"`, `args: ["monthly_tax"]` | 复用 Rust `LocalisationCatalog` |
| 有限逻辑与阈值映射 | `not("can_build")`、`if_true("treasury_negative", "debt", "cream")`、`frame_if("treasury_negative", 2, 1)`、`eq("speed", 4)` | 固定 6 个内置谓词（`not`/`eq`/`ne`/`gt`/`lt`/`in`） |
| 懒 Tooltip 引用 | `tooltip_ref: { id: "finance.treasury", scope: "player" }` | 仅挂元数据，不悬停时 0 求值 |

**绝对红线（严禁引入）**：
- 严禁调用 Godot `Expression.execute()` 或任何运行时字符串 `eval`；
- 严禁在绑定表达式中嵌套循环、自由四则运算链或调用业务方法；复杂衍生指标（如“修正后的实际月税”“预计造核费用与耗时”）**一律在 Rust 模拟层或 ViewModel 投影层算好后作为只读字段暴露**。

### 4.4 交互事件统一收口到强类型 `Command` 派发

彻底终结 `province_info_panel.gd` → `game.gd` → `GameSession` 的多层信号透传：

```gdscript
# 统一命令派发契约（GameSession / UiCommandDispatcher）
# 返回强约定结构：{ "ok": bool, "code": String, "message": String, "outcome": Dictionary }
var res := GameSession.dispatch_command("start_construction", {
    "province": province_id,
    "building": building_id,
})
```

- **Rust 侧（`AugustusSession::dispatch_command(kind: GString, args: VarDictionary) -> VarDictionary`）**：
  1. 统一执行时钟步进对齐（替代目前 `game_session.gd` 里 11 个方法各自重复写 `_advance_clock()`）；
  2. 将 `(kind, args)` 反序列化/解析为强类型 `augustus_core::Command`；
  3. 调用 `world.execute(command, date)`；
  4. 成功时自动记录对应 `DirtyDomains` 并递增 `world_revision`，返回 `{ ok: true, code: "", message: "", outcome: ... }`；失败时返回 `{ ok: false, code: error.error_code(), message: error_text::command(&error), args: ... }`。
- **Godot 侧反馈通道（`UiFeedbackBus`）**：命令失败时按 `feedback_channel`（如 `"construction"` / `"economy"` / `"toast"`）自动路由到当前面板的错误提示槽或全局浮动提示，不再需要为每个命令在 `game.gd` 手写一个 `show_*_error()` 方法。

---

## 5. 带 `key` 的增量列表、对象池与虚拟滚动（`UiListController`）

针对当前 `ui_view.gd:92-135` 全量 `queue_free()` 与模板自毁缺陷，设计统一的列表控制体系 `godot/ui/runtime/ui_list_controller.gd`，以一套稳定 `key` Diff 内核覆盖大战略三类高频列表。

### 5.1 核心机制：稳定 `key` Diff + 独立模板槽 + 控件对象池

1. **修复模板自毁问题**：
   - `UiListController` 初始化时，先从 `UiRuntime.templates` 查找模板，若模板位于列表容器内部（兼容旧夹具），则**先 `remove_child(template)` 将其从显示树剥离并由 `UiListController` 私有持有**（不再随 `items` 一起被清空），彻底杜绝二次刷新丢失模板的 bug。
2. **对象池（`UiNodePool`）**：
   - 每个 `template_name` 维护一个回收栈（默认容量上限 `max_pool_size = 64`）。
   - 行移出时调用 `row_ctx.detach()`、`row.hide()`、`container.remove_child(row)` 并压入对象池；新 key 进入时优先 `pop_back()` 复用（**零 `duplicate()` 内存分配与字体主题重建**）。
   - 控件树销毁时（`NOTIFICATION_PREDELETE` / `tree_exited`）统一释放池内未挂载节点，杜绝 Orphan Node 泄漏。
3. **稳定 `key` Diff 算法（$O(M)$）**：
   - 输入 `items: Array`（每项含稳定唯一键 `key` 及可选 `_ver: int` 行指纹）。
   - Step 1：扫描 `active_rows: Dictionary[Variant, Control]`，将不在新集合中的 key 移出并回收到 `UiNodePool`。
   - Step 2：按新顺序遍历 `items`：
     - 若 `active_rows.has(key)`：复用节点；若 `_ver` 未变则跳过数据绑定（**0 节点属性写入**），若变化则仅更新该行绑定的 `UiDataContext`；
     - 否则从 `UiNodePool` 取出或克隆模板，绑定行级 `UiView` 与 `UiDataContext` 并 `add_child`。
   - Step 3：仅当节点当前索引 `row.get_index() != target_index` 时调用 `container.move_child(row, target_index)`，确保无序变时不触发 Godot 容器重排。

### 5.2 三类大战略高频列表统一抽象与接口草案

| 列表类别 | 典型大战略场景 | 规模 | 控制器子类 / 模式 | 渲染与数据策略 |
| --- | --- | --- | --- | --- |
| **1. 短/中动态列表** | 国家/省份修正图标、招募队列、贷款列表、外交关系叠盾（`OverlappingBox`）、顾问槽 | 1～80 项 | `UiListController` (`MODE_POOLED`) / `UiOverlappingController` | 全量挂载 + 稳定 `key` Diff + 对象池；`OverlappingBox` 自动根据容器宽度计算负间距重叠并维护悬停 `z_index` 抬升 |
| **2. 网格列表** | 建筑建造槽（`gridBoxType`）、部队编队格子、奇观/理念格 | 6～120 项 | `UiGridController` (`MODE_GRID`) | 复用同一 `key` Diff 与对象池内核；读取 `UiNode.layout.grid`（`columns`, `slot_size`, `h_gap`, `v_gap`）；支持固定槽位空态占位（如未解锁建筑槽） |
| **3. 超长可排序/筛选表格** | 账本 Ledger（300+ 国家 / 4,000+ 省份）、外交国家列表、Outliner | 100～5,000+ 项 | `UiVirtualListController` (`MODE_VIRTUAL`) | **Rust 侧排序与筛选 + 窗口切片分页**；Godot 侧仅保留 `visible_rows + 2 * overscan`（约 20～35 个物理行节点），通过 `TopSpacer`/`BottomSpacer` 驱动 `UiScrollbar`，滚动时仅重绑定滑入视口的 1～3 行 |

### 5.3 GDScript 统一 API 草案（兼容现有 `UiView` 平滑迁移）

```gdscript
# godot/ui/runtime/ui_list_controller.gd

class_name UiListController
extends RefCounted

enum Mode { POOLED, GRID, VIRTUAL }

# 1. 保留式池化列表（短/中列表，供 M1 立即可用）
func bind_items(
    items: Array,
    key_field: String = "id",
    row_binder: Callable = Callable(), # func(row_view: UiView, item: Dictionary, is_new: bool)
) -> void

# 2. 虚拟滚动大表（M1.5/M2 账本、外交列表）
# data_source 协议：total_count() -> int, fetch_range(start: int, count: int) -> Array[Dictionary]
func bind_virtual(
    total_count: int,
    row_height: float,
    range_fetcher: Callable, # func(start: int, count: int) -> Array
    row_binder: Callable,    # func(row_view: UiView, item: Dictionary, row_index: int)
    overscan: int = 3,
) -> void

# 3. UiView 便捷入口（替换/升级当前 ui_view.gd:92 的破坏式 bind_list）
# 保留旧签名兼容，内部自动委托给按控件名缓存的 UiListController
func bind_keyed_list(
    control_name: String,
    template_name: String,
    items: Array,
    key_field: String,
    row_binder: Callable,
) -> void
```

> **性能预期**：对于 4,000 个省份的账本表格，传统全量挂载需创建 `4,000 × 8 = 32,000` 个 Godot 控件节点；启用 `UiVirtualListController` 后物理节点数恒定为 `~28 × 8 ≈ 224` 个（**降低 99.3%**），且排序切换只做一次 Rust `Vec::sort_unstable_by`（< 0.4ms）并刷新可视区 28 行。

---

## 6. 大战略专属硬骨头专题设计

### 6.1 嵌套延时锁定 Tooltip（CK3 / Vic3 级体验）

大战略游戏（如 CK3/Vic3）最核心的交互辨识度之一，是“鼠标悬停查看修正拆解 → 短暂停留自动锁定 → 鼠标移入 Tooltip 内部再悬停红色/金色概念词展开第 2、第 3 层解释”。保留式控件树天然适合实现这一机制：

1. **架构分层**：
   - 全局单例 `UiTooltipManager` 挂载在独立的高优先级 `CanvasLayer`（如 `layer = 100`），维护 `stack: Array[TooltipInstance]`（默认最大嵌套深度 `MAX_DEPTH = 4` 防环）。
   - 业务控件**不持有 Tooltip 内容字符串**，仅通过 `UiView.set_tooltip_ref(name, tooltip_id, scope_args)` 挂载轻量引用；彻底消除当前 `topbar_binder.gd:79-83` 每日无条件拼装复杂多行 Tooltip 文本的浪费。
2. **结构化 `TooltipDocument`（由 Rust 按需懒构造）**：
   ```rust
   pub struct TooltipDocument {
       pub id: String,
       pub title: Vec<RichSegment>,
       pub subtitle: Option<Vec<RichSegment>>,
       pub blocks: Vec<TooltipBlock>, // Paragraph(RichSegments) | BreakdownTable(Vec<ModifierLine>) | Divider | ActionHint
       pub lockable: bool,            // 短提示不可锁，含公式拆解/概念链接的自动可锁
   }
   ```
   其中 `ModifierLine` 直接对接 M1 的分层 `Modifier` 聚合器来源追溯（`source_label`, `delta_text`, `polarity: Positive|Negative|Neutral`）。
3. **延时锁定状态机**：
   ```text
   IDLE
     ──(hover target >= 220ms)──▶ OPEN_UNLOCKED (按需请求 TooltipDocument，跟随/锚定并显示底部细进度条)
       ├──(离开 target)──▶ IDLE (立即关闭)
       ├──(停留 >= 600ms 或按下鼠标中键)──▶ LOCKED (边框高亮，进度条满格，允许光标移入 Tooltip 内部)
             ├──(光标悬停 Tooltip 内概念链接 [url=concept:...])──▶ 压栈打开第 k+1 层子 Tooltip
             └──(光标同时离开触发源与栈顶及以上所有 Tooltip 的扩展安全多边形 >= 180ms 或按 ESC)──▶ 逐层退栈关闭
   ```
4. **定位与保留态协作**：Tooltip 面板本身从 `UiTooltipManager` 内部对象池复用（避免频繁重建），自动检测视口四边翻转定位；处于 `LOCKED` 状态且世界日期推进时，若打开中的 Tooltip 注册了对应 `scope` 订阅，可实时刷新数字（例如悬停看国库月结时数字跳动），不会闪烁重弹。

### 6.2 富文本与内联图标（EU4 `§Y` / `£adm£` → 通用 `RichSegment` 管线）

彻底消除 Rust `localisation.rs:55-91` 与 Godot `ui_builder.gd:496-516` 双套色码解析的分裂：

1. **统一收归 Rust `RichTextCompiler`**：
   - **输入（EU4 Adapter）**：原始 EU4 本地化串或游戏文案，支持：
     - 颜色码 `§Y` / `§G` / `§R` / `§!`（优先查 `InterfaceColors` + `.gfx` 中 `textcolors`，自动追踪栈并在文末补齐闭合）；
     - 内联图标宏 `£adm£` / `£dip£` / `£mil£` / `£ducats£` / `£manpower£`（查 `GFX_text_<name>` 精灵表，自动携带 `sprite_name` 与 `frame`）；
     - 动态变量 `$VAL$` 与嵌套概念链接 `[concept|label]`（M1.5 预留，供 Tooltip 嵌套跳转）。
   - **中间表示（引擎无关）**：`Vec<RichSegment>`（`Plain(String)`、`PushColor(Rgb)`、`PopColor`、`InlineIcon { sprite, frame, height_px }`、`ConceptLink { target_id, label }`）。
   - **安全转义**：所有 `Plain` 文本在转为 Godot BBCode 前自动将 `[` 转义为 `[lb]`，杜绝玩家存档名/国家名含 `[` 破坏排版或注入 BBCode。
2. **Godot 侧渲染器（`godot/ui/runtime/ui_rich_text.gd`）**：
   - 对纯 `Plain` + 颜色段，直接输出标准 BBCode 写入 `RichTextLabel.text`；
   - 对含 `InlineIcon` 的富文本，使用 `RichTextLabel.clear()` + `push_color` / `append_text` / `add_image(cached_atlas_tex, 0, line_height)`（通过全局 `UiFontCache` 缓存 `AtlasTexture`，零重复分配）；
   - 对 `ConceptLink` 使用 `push_meta(concept_payload)` 并连接 `RichTextLabel.meta_hover_started` / `meta_hover_ended` 直接接入 `UiTooltipManager`。

### 6.3 非 Mod 原生面板的轻量组件式写法（同一 `UiNode` IR 上的“原生前端”）

对于不依赖 EU4 `.gui` 皮肤的引擎原生面板（如调试器、性能监视器、Mod 管理器、启动器配置页、M1 过渡功能卡片，以及未来非 EU4 独立游戏的全部 UI），提供一个极薄的声明式构造助手 `godot/ui/runtime/ui_spec.gd`（约 120 行），它直接产出与 Rust `UiNode` 100% 同构的 IR 字典，交由同一个 `UiBuilder` + `UiView` + `UiDataContext` + `UiListController` 构建与驱动：

```gdscript
# 示例：使用 UiSpec 声明一个原生经济/贷款卡片（编译为同一 UiNode IR，走 Flex 布局 + DataContext 细粒度更新）
static func build_economy_card_spec() -> Dictionary:
    return UiSpec.panel("economy_card", {"theme_token": "panel.card", "gap": 8, "padding": [12, 12, 12, 12]}, [
        UiSpec.row("header", {"justify": "space_between"}, [
            UiSpec.text("title", {"text": "经济概览", "theme_token": "text.heading"}),
            UiSpec.text("balance", {
                "bind_text": {"path": "player.finances.monthly_balance", "fmt": "signed_money"},
                "bind_color": {"if": "player.finances.balance_negative", "true": "debt", "false": "positive"},
                "tooltip_ref": {"id": "finance.balance_breakdown", "scope": "player"},
            }),
        ]),
        UiSpec.slider("army_maint_slider", {
            "min": 0.0, "max": 1.0, "step": 0.05,
            "bind_value": "player.finances.army_maintenance_ratio",
            "on_commit": {"command": "set_army_maintenance", "arg_key": "ratio"},
        }),
        UiSpec.list("loans_list", {
            "key_field": "loan_id",
            "bind_items": "player.finances.loans",
            "item_template": UiSpec.row("loan_row", {"justify": "space_between"}, [
                UiSpec.text("loan_amount", {"bind_text": {"path": "item.principal", "fmt": "money"}}),
                UiSpec.text("loan_due", {"bind_text": {"path": "item.due_date"}}),
                UiSpec.button("repay_btn", {
                    "text": "还款",
                    "bind_disabled": {"not": "item.can_repay"},
                    "on_click": {"command": "repay_loan", "args": {"loan_id": "@item.loan_id"}},
                }),
            ]),
        }),
    ])
```

**优势**：
1. 写感接近现代声明式组件，无手写 `VBoxContainer.new()` / `add_child()` / 信号清理样板；
2. 零第二套运行时：与 EU4 `.gui` 面板共享同一套 `UiBuilder`、`UiView`、`UiDataContext`、`UiListController`、`UiTooltipManager` 与测试夹具；
3. 同一套原生组件天然支持未来非 EU4 游戏模块在 M3 抽离 `augustus-engine` 后直接运行。

### 6.4 自动化测试与架构门禁升级

#### (1) Rust 纯无头单元测试（0 Godot 依赖，`cargo test --workspace --locked`）
- **IR 与适配器测试**：`GuiNode` → 通用 `UiNode` 无损映射测试（9 锚点、`if_resolution`、`frame`/`scale` 顶层字段、未知属性保真）；`UiOverlayPatch` 注入/替换/目标缺失容错测试。
- **富文本测试**：`RichTextCompiler` 覆盖嵌套 `§` 色码、未闭合标签自动闭合、`£adm£` 内联图标解析、含 `[` 文本 BBCode 转义。
- **脏追踪与订阅测试**：`DirtyDomains` 传播精准性测试；隐藏订阅 0 投影断言；相同字段指纹不重复下发补丁测试；虚拟列表排序/筛选/边界切片单测。

#### (2) `godot/tests/headless_smoke.gd` 增量护栏
- **模板保活与 Keyed Diff 断言**：对同一 `UiView` 连续调用 3 次 `bind_keyed_list`，断言：① 第 2/3 次模板仍有效（不退化为裸 `Button`）；② 未删除项的 Godot `Control` 实例引用恒等（`assert(row_before == row_after)`）；③ 删除项正确进入 `UiNodePool` 且退出树后无 Orphan Node。
- **作用域与脏值短路断言**：切换 `UiDataContext` 实体 ID 后目标文本精准刷新；重复推送相同值不触发重复主题覆盖分配。
- **Tooltip 状态机无头断言**：模拟悬停 → 锁定 → 打开第 2 层嵌套 → 退出关闭完整状态转换，断言无崩溃且栈清空。
- **Mod 残缺夹具覆盖**：每新增一个 M1/M2 薄 Binder，均纳入缺目录回退 + 缺任意 1 个命名控件的容错检查。

#### (3) `scripts/check_architecture.py` 分阶段新增规则
| 规则 | 启用阶段 | 检测逻辑与拦截目标 |
| --- | :---: | --- |
| **规则 7：Binder 禁止深层路径直取** | M1 立即 | 扫描 `godot/scenes/game/binders/**/*.gd`，禁止 `get_node(".../.../")` 或多级 `$A/B/C` 穿透访问 EU4 树（强制经 `UiView` 按名访问） |
| **规则 8：Binder 禁止手写列表全销毁** | M1 立即 | 扫描 `godot/scenes/game/binders/**/*.gd`，禁止循环内对子节点直接 `queue_free()`（强制走 `UiView.bind_keyed_list` / `UiListController`） |
| **规则 9：禁止重复色码解析器与 JSON UI 反序列化** | M1.5 迁移后 | 扫描 `godot/ui/runtime/` 与 `godot/scenes/`，禁止新增 `§` 字符手工解析分支；禁止 `UiRuntime` 调用 `JSON.parse_string` 加载 UI 文档 |
| **规则 10：`augustus-core` 零 UI/Tooltip 污染** | M1 持续强化 | 在现有 `check_core_purity` 基础上，确保 `DirtyDomains` 与 `Modifier` 来源仅使用结构化枚举/ID，禁止引入 `tooltip` / `bbcode` / `sprite` 字段 |

---

## 7. M1 → M1.5/M2 → M3 渐进演进路线图与《M1 UI/Binder 防返工铁律》

### 7.1 分阶段渐进演进路线图（严禁推倒 M0，严禁拖慢 M1）

| 阶段 | 定位与前置 | 本阶段**只做什么** | 本阶段**明确不做** | 量化验收与迁移成本 |
| --- | --- | --- | --- | --- |
| **M1**（当前：内政与经济闭环） | 基于已融合 Konata 的 M0 `main@61be348` | 1. **运行时微加固（< 1 天工作量）**：<br>   - `UiView` 增加 `name -> Control` $O(1)$ 索引缓存、`AtlasTexture` 帧缓存、`set_text` 脏值短路与别名便捷参数；<br>   - 修复 `UiView.bind_list` 模板自毁 bug，落地轻量 `bind_keyed_list`（稳定 key 复用 + 最小池）；<br>   - 全局共享 `UiFontCache`（挂在 `GameSession` 而非每次 `UiRuntime.open()` 新建）；<br>   - `GameSession` 提供统一 `dispatch_command(kind, args)` 薄收口。<br>2. 按《M1 防返工铁律》交付顶栏（君主点数/稳定）、省份（核心化/自治/要塞开关）、经济页垂直切片。 | 不大改 Rust `GuiNode` 结构体；不做完整 `UiDataContext` / `UiStateBridge` 订阅引擎；不做虚拟滚动；不做嵌套延时锁定 Tooltip；不重写已有稳定过渡面板。 | M1 全部 60+ 核心单测 + 20 年无头确定性通过；`headless_smoke` 新增 `bind_keyed_list` 模板保活断言通过；**零拖慢内政经济进度**。 |
| **M1.5**（响应式基础设施专项：2～3 个原子 WP） | M1 内政经济闭环验收后、M2 外交/账本启动前 | 1. **WP-UI-1（Rust 协议与 IR 升级）**：`AssetBridge` 缓存原生 `VarDictionary` 淘汰 JSON 往返；`augustus-core` 落 `DirtyDomains` + `world_revision`；`augustus-godot` 落 `UiStateBridge`（订阅注册 + 增量批次 + 限流）；落 `RichTextCompiler`。 <br>2. **WP-UI-2（Godot 响应式运行时）**：落 `UiDataContext` + `UiBindingEngine` + `UiListController`（含 `Grid` 与 `Virtual`）+ `UiRichText` + `UiTooltipManager`（嵌套延时锁定）+ `UiSpec` 原生构造器。<br>3. **WP-UI-3（既有切片零重写迁入）**：将 M1 的 `TopbarBinder`、`SpeedControlsBinder`、`ProvinceViewBinder`、`EconomyBinder` 切换到 `UiDataContext`（因遵守 M1 铁律，主要为删除 `_refresh` 样板代码）。 | 不抽离独立 `augustus-engine` crate；不实现 Clausewitz Trigger/Effect 虚拟机或完整 Mod 管理器。 | 8× 倍速运行下未打开面板 0 FFI 投影调用；4,000 行模拟账本虚拟滚动帧耗时 < 1ms；嵌套 3 层锁定 Tooltip 无头与实机通过；`check_architecture.py` 新增规则全绿。 |
| **M2**（外交 / 海陆军事 / 科技理念贸易 / 账本） | M1.5 合入 | 所有新增重型面板（外交视图、多方和谈、军事总览升级、科技/理念、贸易、账本 Ledger、Outliner）全部直接以 `UiDataContext` + `UiListController` + `UiTooltipManager` 落地，并逐步淘汰 M0 过渡期 `.tscn` 面板。 | 不做多人锁步 UI 同步；不做完整 `scripted_gui` 脚本求值。 | 15～30 面板并存场景下帧率稳定 60fps；全部新增面板通过缺控件 Mod 容错烟测。 |
| **M3**（引擎沉淀与完整 Mod 生态） | M2 完成 | 将 `UiDocument`/`UiNode`/`UiOverlayPatch`/`RichTextCompiler`/`UiState` 订阅骨架正式迁入独立 `crates/augustus-engine`；`augustus-eu4` 仅保留 `.gui`/`.gfx` Adapter；`scripted_gui` Trigger/Effect VM 接入 `register_dynamic_overlay` 与 `UiDataContext`；独立非 EU4 示例模块用 `UiSpec` 跑通完整对局 UI。 | 不承诺 100% 冷门 Paradox 私有脚本效果；不内置创意工坊客户端。 | `augustus-engine` 对 `augustus-eu4` 零依赖；3 类典型 EU4 Mod（纯 UI 改版 / 数据改动 / `replace_path` + `scripted_gui`）全部通过。 |

---

### 7.2 《M1 阶段 UI / Binder 编写防返工铁律》（可直接派发给 M1 Codex Worker）

> **致 M1 开发 Worker**：M1 阶段暂未引入完整 `UiDataContext` 引擎，但 M1.5 将无缝接管数据绑定与增量列表。**严格遵守以下 5 条铁律，即可保证你在 M1 写的内政与经济 UI 代码在 M1.5 只需“删胶水”，绝不推倒重写！**

#### 铁律 1：严禁缓存业务状态，刷新入口必须可见性短路，查询只走扁平只读快照
- **Do**：每个 Binder 的 `_refresh()` 首行强制写 `if not is_visible_in_tree(): return`；数据从单一只读字典快照读取（如 `get_country_economy_info(tag)`），字段保持扁平、稳定、原始类型优先（同时给数值与已格式化文本，或交给纯格式化函数）。
- **Don't**：严禁在 GDScript 成员里缓存可写国库/稳定度/贷款余额并自行扣减；严禁在隐藏页签或关闭弹窗里执行跨 FFI 查询。

#### 铁律 2：所有写操作走单一命令派发口，严禁多层 `signal` 透传链
- **Do**：M1 新增的全部玩家写操作（提升稳定度、开始/取消核心化、调整陆军维护费、开关要塞、借贷/还款等）统一通过 `GameSession.dispatch_command(cmd_name, payload)`（或指向它的单层薄方法）下发，并直接处理 `{ ok, code, message }` 返回值。
- **Don't**：严禁再像 M0 过渡面板 `province_info_panel.gd` 那样在 `子面板 -> 父面板 -> game.gd -> GameSession` 之间写 3～4 层纯转发 `signal`。

#### 铁律 3：所有动态列表必须带稳定 `key`，严禁手写 `for child: queue_free()` 全量重建
- **Do**：建筑槽、贷款列表、修正图标、造核/招募队列等任何动态集合，一律调用 `view.bind_keyed_list(list_name, template_name, items, "id", _bind_row)`（每条数据由 Rust 提供稳定唯一键如 `id` / `building_id` / `loan_id`）。
- **Don't**：严禁在 Binder 或面板里手写 `for child in container.get_children(): child.queue_free()` 后循环 `Button.new()`（这会破坏滚动位置/焦点，且违反 M1 架构门禁）。

#### 铁律 4：只按逻辑 `name` 经 `UiView` 访问控件，复杂 Tooltip 必须独立纯函数化
- **Do**：永远通过 `view.set_text` / `view.set_visible` / `view.set_disabled` / `view.set_sprite_frame` 操作命名控件（兼容多别名数组如 `["text_stability", "stability"]`），缺失控件必须静默降级；将复杂多行 Tooltip 文案封装成独立的纯函数（如 `static func _format_economy_tooltip(data: Dictionary) -> String`），便于 M1.5 直接迁入 Rust `TooltipDocument`。
- **Don't**：严禁 `get_node("Window/Panel/VBox/Label")` 依赖父子路径或手写像素坐标补丁；严禁把大段字符串拼接逻辑直接塞进 `_refresh()` 主流程。

#### 铁律 5：顶部集中声明“槽位映射表”，严禁新增色码解析与磁盘直读
- **Do**：在每个新建 Binder 文件顶部用常量字典/数组集中列出 `control_name -> snapshot_key` 及 `UNBOUND_SLOTS`（未实现槽位统一显示 `—` 并注明里程碑，绝不喂假 `"0"`），使 M1.5 迁移到声明式 `UiBindingSheet` 时能机械一对一转换；所有本地化与颜色走 `GameSession.assets`。
- **Don't**：严禁在 GDScript 中再写第二套 `§` 色码解析器；严禁使用 `FileAccess` 读取任何 EU4 目录文件；严禁为尚未实现模拟规则的面板提前创建空壳 `.gd`/`.tscn`。

---

## 8. 关键权衡、风险与已拍板架构决策

以下 **4 个架构权衡点** 已于 **2026-12-08 经项目负责人正式拍板锁定**（后续随 PR 同步写入 `docs/ARCHITECTURE.md`）：

| 决策项 | 拍板结论（2026-12-08 锁定） |
| :--- | :--- |
| **决策 1：通用 `UiNode` IR 物理位置** | **选项 A（已采纳）**：M1.5 先在 `crates/augustus-eu4/src/interface/ir.rs` 演进，M3 整体迁入 `crates/augustus-engine` |
| **决策 2：EU4 `.gui` 外置绑定清单载体** | **选项 A（已采纳）**：M1.5 放薄 Binder 顶部 GDScript 声明常量，M3 为第三方 Mod/`scripted_gui` 补外置 JSON 通道 |
| **决策 3：系统级原生弹窗与局内面板分工** | **选项 A（已采纳）**：务实双态共生——局内高频面板全走通用 IR/`UiSpec`，已稳定低频系统弹窗保留 `.tscn` 仅接入统一命令派发 |
| **决策 4：跨 FFI 响应式订阅粒度** | **选项 A（已采纳）**：Slice + Revision 批次 FFI（每帧 $\le 1$ 次）+ Godot 侧字段级短路分发 |

### 决策 1：通用 `UiNode` IR 的物理演进时机（先仓内演进 vs 提前独立拆仓）
- **背景**：当前仓库维持 4-crate 结构（`augustus-core`, `augustus-eu4`, `augustus-godot`, `augustus-cli`），现有 `GuiNode` 位于 `crates/augustus-eu4/src/interface/model.rs`。
- **选项 A（推荐）**：M1.5 在 `crates/augustus-eu4/src/interface/` 内演进出与 EU4 解耦的 `ir.rs`（`UiDocument` / `UiNode` / `UiOverlayPatch`），保持 4-crate 零新增编译单元；待 M3 正式抽离 `crates/augustus-engine` 时整体平移迁入 `augustus-engine::ui`。
  - *优点*：完全遵守 `docs/ARCHITECTURE.md` 1.2 节“边界先行、M3 抽仓”纪律，M1/M1.5 跨 crate PR 摩擦最小。
  - *缺点*：M1.5～M2 期间通用 UI IR 物理上暂存于 `augustus-eu4` 目录内，需靠 `check_architecture.py` 防止反渗 EU4 专属类型。
- **选项 B**：M1.5 即刻新建独立 `crates/augustus-ui-ir`，由 `augustus-eu4` 与 `augustus-godot` 共同依赖。
  - *优点*：物理隔离最彻底，编译期强制零 EU4 依赖。
  - *缺点*：提前打破 4-crate 约定，增加 Cargo workspace 维护与跨 crate 联调成本。

### 决策 2：EU4 `.gui` 面板的声明式绑定清单载体（GDScript 声明表 vs 外置 JSON/TOML DSL vs Rust 绑定表）
- **背景**：EU4 原版 `.gui` 文件只读且不含绑定表达式，必须通过外置绑定清单挂载到 `UiNode`。
- **选项 A（推荐）**：**M1.5 采用薄 Binder 顶部的 GDScript 声明式 Spec 常量**（如 `const BINDINGS := { "text_gold": { "path": "player.finances.treasury", "fmt": "money" } }`），M3 为第三方 Mod/`scripted_gui` 补齐外置 `.bindings.json` 加载通道。
  - *优点*：与薄 Binder 20% 复杂交互就近共处、Godot 编辑器即时报错与热重载友好、不会在 M1.5 凭空引入第三套需要手工保持同步的 JSON 文件。
  - *缺点*：绑定定义与 GDScript 绑定，跨前端（例如未来纯 Rust 渲染器）需额外导出。
- **选项 B**：从 M1.5 起所有面板绑定全部写成仓库内 `godot/ui/bindings/*.json` 文件由 Rust 解析合并进 `UiDocument`。
  - *优点*：数据与脚本彻底分离，可纯 Rust 校验所有绑定路径合法性。
  - *缺点*：每加一个按钮或格式化规则需跨 Rust/JSON/GDScript 三处跳转，M1.5～M2 迭代速度明显变慢。
- **选项 C**：全部绑定求值放进 Rust，Godot 退化为纯接收 `(control_id, prop, value)` 指令流的哑终端。
  - *优点*：逻辑高度集中在 Rust。
  - *缺点*：每次按钮悬停/动画/局部折叠交互都要绕一圈 FFI，失去 Godot 表现层灵活性。

### 决策 3：原生系统弹窗与非 EU4 面板的技术路线（务实双态共生 vs 全量 `UiSpec` 化）
- **背景**：仓库内已有稳定的 Godot 原生 `.tscn` 弹窗（`launcher.tscn`, `save_dialog.tscn`, `settings_dialog.tscn`, `eu4_directory_dialog.tscn`），同时 M1/M2 将新增经济页、账本、调试器等游戏内重型面板。
- **选项 A（推荐）**：**务实双态共生**——游戏内全部高频业务面板（EU4 `.gui` 皮肤面板、原生数据扩展页、调试器、Mod 管理器及未来非 EU4 玩法界面）统一走 `UiNode` IR / `UiSpec` + `UiDataContext` + `UiListController`；已稳定且极低频的系统外壳弹窗（启动器目录框、保存文件选择框、基础设置窗）保留 `.tscn` 仅接入统一 `CommandDispatcher`，不做无收益重写。
  - *优点*：把工程精力 100% 集中在会膨胀的 15～30 个大战略局内面板，M1/M1.5 零无效返工。
  - *缺点*：系统弹窗与局内面板在布局写法上短期并存两种形态。
- **选项 B**：强制所有 `.tscn`（含启动器与设置页）统一重写为 `UiSpec` 代码声明式。
  - *优点*：技术形态绝对单一。
  - *缺点*：投入大但玩家体验与架构收益极低，且放弃了 Godot 编辑器对简单弹窗的所见即所得优势。

### 决策 4：跨 FFI 响应式订阅粒度（“Slice + Revision 批次 FFI + Godot 字段级分发” vs “控件字段级 FFI 订阅”）
- **背景**：大战略单屏同时打开顶栏 + 省份 + 经济/外交 + Outliner 时，在屏绑定控件可达 150～300 个。
- **选项 A（推荐）**：**两级混合架构**——Rust ↔ Godot 跨 FFI 按**领域切片（Slice）+ 实体键**订阅（如 `player.finances`, `province:118.economy`, `ledger.countries@0..30`），每帧最多 1 次 `poll_ui_patches(since_rev)` 拉回变化切片中的脏字段集合；进入 Godot 后由 `UiDataContext` 做**字段级路由与值短路**精准更新对应 `Control`。
  - *优点*：FFI 调用恒定 $\le 1$ 次/帧，订阅表条目数极小（典型同时活跃 3～8 个 Slice），易于实现批量节流与虚拟滚动分页，且仍享受字段级保留树更新性能。
  - *缺点*：同一 Slice 内某个极少变化字段若未在 Rust 侧做字段级指纹缓存，可能随高频字段一起传输（可通过 Slice 合理拆分 + 轻指纹轻松规避）。
- **选项 B**：每个控件的每个绑定路径都向 Rust 注册独立 FFI 订阅句柄，Rust 按单字段 ID 推送。
  - *优点*：理论上跨 FFI 传输字节数最小。
  - *缺点*：单屏需维护数百个跨 FFI 订阅生命周期，打开/关闭窗口时注册与注销风暴反而大于直接按 Slice 投影。

---

### 主要技术风险与缓解预案

| 风险 | 触发场景 | 缓解措施 |
| --- | --- | --- |
| **M1 改造与已合入的 Konata 模板行为冲突** | `main@61be348` 已将 Konata `445397d` 的 `responsive_layout`、`fit_window`、`instance_template` 移植到 `ui_runtime.gd` / `ui_builder.gd` / `ui_view.gd` | M1 的 `UiView` 索引与 `bind_keyed_list` 改造基于该融合基线落地，并与 `instance_template` 复用同一套顶层模板查找顺序 |
| **Tooltip 嵌套环路或遮挡屏幕** | 概念 A 引用概念 B、概念 B 又引用概念 A，或在屏幕右下角展开 | `UiTooltipManager` 强制限制最大栈深（4 层）+ 禁止同一 `tooltip_id` 在当前栈中重复入栈 + 四象限自动翻转定位 |
| **对象池残留脏状态** | 复用行控件时残留上一次的 `modulate` / `disabled` / 悬停样式 / 信号连接 | `UiListController` 回收时统一调用 `UiView.reset_pooled_row()` 复位样式与状态；事件回调绑定在行代理函数上读取行级 `current_key`，绝不在每次刷新中重复 `connect()` 闭包 |
| **虚拟滚动变高行跳动** | 账本或 Outliner 中出现折行导致高度不统一 | 账本/外交列表明确约定固定行高（`fixed_row_height`）；Outliner 采用分组折叠头 + 固定子行高，避免动态高度测算抖动 |
