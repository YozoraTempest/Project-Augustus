# Project Augustus 架构规范（Architecture Specification）

> **文档状态**：正式基线（v1.0）
> **适用范围**：`crates/augustus-core`、`crates/augustus-eu4`、`crates/augustus-godot`、`apps/augustus-cli`、`godot/`
> **前置依据**：基于 `develop@1577c8b` 源码审计与 5 项已锁定战略决策制定。所有后续 PR 必须遵守本规范中的分层边界与架构铁律。

---

## 1. 北极星定位与演进原则

### 1.1 长期定位
**Project Augustus（奥古斯都）是一个通用大战略游戏引擎；Europa Universalis IV（EU4）是其首个官方内容/规则模块（插件），且引擎必须兼容 EU4 第三方 Mod（含数据覆盖、`.gui`/`.gfx` 布局修改及未来 `scripted_gui`）。**

引擎不内置、不分发任何受版权保护的 EU4 资产；所有外部资产仅从玩家本地安装目录或 Mod 目录只读加载。

### 1.2 “EU4-first，边界先行，成熟后沉淀回引擎”演进原则
现阶段不做空中楼阁式的提前过度抽象，一切功能围绕 EU4 真实玩法做深落地，但从 **M0** 起严格贯彻两项纪律：
1. **边界清晰先行**：在现有仓库布局下，严格区分“**引擎通用原语**”与“**EU4 模块专属实现**”。严禁把 EU4 精灵名、`.gui` 文件名、私有脚本语法或中文展示文案反向渗入核心模拟层。
2. **成熟后再物理抽仓**：M0–M2 保持当前 4-crate 结构以减少跨 crate 重构摩擦；每个阶段将验证成熟的共性原语标注并收口到清晰模块中，待 M3 生态化阶段再正式抽出独立 `crates/augustus-engine` 底座 crate。

### 1.3 五项已锁定架构决策映射
| 决策项 | 工程约束 |
| --- | --- |
| 1. 引擎与 EU4 定位 | `augustus-core` 保持内容无关；EU4 数据/规则/UI 适配收归 `augustus-eu4`；M3 抽离 `augustus-engine` |
| 2. UI 技术路线 | 采用“**引擎通用声明式 UI 运行时 + EU4 `.gui`/`.gfx` 适配器**”；清理 128 个静态空壳，抽回 `country_select.gd` 硬编码补丁，业务侧只写按 `name` 绑定的薄 Binder，垂直切片推进且永不拆断对局可玩性 |
| 3. M1 主攻方向 | M0 止血重构后，M1 优先打通**内政与经济闭环**（君主点数、稳定、核心化、生产与贷款、和平期 AI） |
| 4. M0–M1 范围红线 | M0–M1 搭好 `ContentStack` 叠加接口与插件边界；暂缓多书签（非 1444）与完整 Mod/Trigger-Effect 脚本虚拟机（排入 M3） |
| 5. 存档策略 | M0 重置一次干净的 `SaveCodec` v1 Schema，卸掉 v1–v10 历史迁移包袱并收归 `augustus-core`，供 Godot 与 CLI/MCP 共用 |

### 1.4 仓库协作与发布流程（GitHub Flow）

仓库统一采用 **GitHub Flow**，`main` 是唯一受保护的主干。日常开发从 `main` 创建特性分支，并通过以 `main` 为目标的 Pull Request 合入。`Check (ubuntu-latest)` 与 `Check (windows-latest)` 均通过后方可合入。合并后 GitHub 自动删除特性分支，版本发布使用 `v*` Tag。

---

## 2. 目标分层架构与 Crate 依赖边界

### 2.1 分层架构图

```mermaid
flowchart TD
    subgraph External["外部只读内容（不入库）"]
        BaseDir["EU4 安装目录 (Base Layer)"]
        ModDirs["DLC / 第三方 Mod 目录 (M3 启用叠加)"]
    end

    subgraph ModuleLayer["游戏内容与适配层 · crates/augustus-eu4"]
        ContentStack["ContentStack 内容叠加栈\n(M0 单层实现 / 预留 Mod 与 replace_path)"]
        WorldLoader["OpeningWorld 与规则加载\n(地图/历史/建筑/兵种/书签/DLC)"]
        LocAndAssets["统一资产与本地化\n(唯一 Localisation / DDS / FNT 解码)"]
        Eu4UiAdapter["EU4 .gui / .gfx 适配器\n(编译为通用声明式 UI IR)"]
    end

    subgraph CoreLayer["大战略模拟核心 · crates/augustus-core"]
        World["World 单一真相源\n(纯规则实体，零 UI 与展示文案)"]
        CommandBus["统一 Command / CommandError\n(玩家与 AI 同源执行入口)"]
        SimKernel["Simulation 确定性内核\n(GameClock / Decimal / RNG / Modifier)"]
        SaveCodec["SaveCodec 清洁 v1 Schema\n(版本封装与原子读写)"]
    end

    subgraph BridgeLayer["薄 GDExtension 桥接层 · crates/augustus-godot"]
        Session["AugustusSession\n(会话状态 / 命令分发 / 强约定快照 / 存读档)"]
        MapRenderer["AugustusMapRenderer\n(地图纹理 / 政治归属刷新 / 军队差分)"]
        AssetBridge["AugustusAssetBridge\n(单例缓存：UI IR / 精灵 / 纹理 / 字体 / 本地化)"]
    end

    subgraph FrontendLayer["Godot 表现层 · godot/"]
        UiRuntime["通用声明式 UI 运行时\n(godot/ui/runtime: 控件语义/布局/容错/scripted_gui 钩子)"]
        ThinBinders["薄业务 Binder\n(MainMenu / Lobby / Topbar / ProvinceView / 对局弹窗)"]
        MapView["2D/3D 地图视图与军队渲染\n(godot/scenes/map)"]
    end

    subgraph ToolingLayer["无头工具与调试 · apps/augustus-cli"]
        CliTool["augustus-cli\n(map / ui / headless-sim / mcp)"]
    end

    BaseDir --> ContentStack
    ModDirs -.-> ContentStack
    ContentStack --> WorldLoader & LocAndAssets & Eu4UiAdapter
    WorldLoader --> World
    CoreLayer --> Session & CliTool
    WorldLoader --> MapRenderer
    LocAndAssets & Eu4UiAdapter --> AssetBridge
    Session --> ThinBinders & MapView
    MapRenderer --> MapView
    AssetBridge --> UiRuntime
    UiRuntime --> ThinBinders
```

### 2.2 Crate 职责与依赖禁令（M0–M2）

| 层 / 目录 | 唯一职责 | 允许直接依赖 | 严禁出现的内容 |
| --- | --- | --- | --- |
| `crates/augustus-core` | 纯规则状态机、确定性 Tick、统一 `Command`/结构化错误、存档编解码 `SaveCodec`、通用 `Modifier` 骨架 | 纯 Rust 基础库（`serde`, `rust_decimal`, `pathfinding`, `thiserror`） | 任何 EU4 文件路径、精灵图标名、UI 占位符、中文展示文案、Godot 类型、`jomini` |
| `crates/augustus-eu4` | `ContentStack` 虚拟文件系统、EU4 地图/历史/规则/书签/DLC 加载、唯一本地化解析、统一 DDS/FNT 解码、EU4 `.gui`/`.gfx` 到通用 UI IR 适配器 | `augustus-core`, `jomini`, `csv`, `image` | Godot 绑定类型、硬编码假业务 `"0"`（`mock.rs`） |
| `crates/augustus-godot` | 仅做 Rust ↔ Godot 类型转换与资源句柄缓存；拆分暴露 `AugustusSession`、`AugustusMapRenderer`、`AugustusAssetBridge` | `augustus-core`, `augustus-eu4`, `godot` | 游戏规则运算、存档版本迁移逻辑、重复的 DDS/文本解析器 |
| `apps/augustus-cli` | 地图/UI 离线检查、无头推演与存档验证、AI 调试用 `mcp` stdio 服务 | `augustus-core`, `augustus-eu4` | 依赖 Godot 运行时 |
| `godot/` | 通用声明式 UI 运行时、按 `name` 绑定的薄业务 Binder、2D/3D 地图 Shader 与输入路由 | GDExtension 暴露的 3 个桥接类 | 用 `FileAccess` 直接解析 EU4 `.txt`/`.dlc`/`.dds`/`.fnt`、复制游戏规则校验、为未实现机制预生成空壳 `.gui` 脚本 |

### 2.3 引擎底座沉淀清单（未来 `crates/augustus-engine` 候选边界）

为防止提前抽仓导致过度设计，同时避免引擎逻辑与 EU4 逻辑粘连，所有新增代码必须按以下归属表落位：

| 类别 | 引擎通用原语（M3 沉淀进 `augustus-engine`） | EU4 模块专属（永久保留在 `augustus-eu4`） |
| --- | --- | --- |
| 内容与 Mod | `ContentStack`、`ContentLayer`、`ReplacePath`、虚拟路径安全校验、`GameContentModule` 插件 trait | EU4 目录结构校验、`default.map`/`definition.csv`/Clausewitz 历史回放、`defines.lua`、`bookmarks/*.txt`、`dlc/*.dlc` |
| 模拟内核 | `GameClock`、`GameDate`、`GameSpeed`、`Simulation`、`RandomStream`、定点 `Money`、`Command`/`Event` 总线、分层 `Modifier` 聚合器、`SaveEnvelope`/`SaveCodec` | EU4 1.37.5 陆战/围城/补给公式参数、科技组/兵种表、建筑/奇观/国家理念映射、1444 开局装配 |
| UI 与资产 | 通用声明式 UI IR（`UiDocument`/`UiNode`/`UiWidgetKind`）、Godot `UiRuntime` & `UiBinder`、`scripted_gui` 挂载契约、DDS/BMFont 通用解码器 | Clausewitz `.gui`/`.gfx` 语法适配器、`interface/colors.txt`、EU4 `§` 色码格式化、`localisation/*_l_*.yml` 解析 |
| 地图渲染 | 省份 ID 图/归属图/政治图/边框图管线、脏区刷新接口、军队标记差分缓存 | EU4 `terrain.bmp` 调色板映射、`colormap_summer.dds`、`atlas0.dds` 采样约定 |

---

## 3. 核心边界与接口草案

> 以下接口草案基于仓库真实代码路径设计，作为 M0–M1 落地的直接蓝图（具体字段名允许在实现 PR 中按 Rust 惯例微调，但分层契约与职责不可违背）。

### 3.1 `ContentStack` 内容叠加栈与模块边界（`crates/augustus-eu4/src/content.rs`）

**现状问题**：当前存在两套分裂实现——`crates/augustus-eu4/src/content.rs` 中私有的单目录 `ContentRoot`，以及 `crates/augustus-eu4/src/interface/model.rs` 中仅有结构定义但未驱动读取的 `ContentStack`。此外，`godot/scenes/launcher/eu4_install.gd` 在 GDScript 侧硬编码复制了目录合法性清单。

**目标设计**：废除 `ContentRoot` 与 `interface/model.rs` 中的孤立副本，在 `crates/augustus-eu4/src/content.rs` 统一提供面向 `world`、`map`、`interface`、`assets` 全部模块的 `ContentStack`：

```rust
// crates/augustus-eu4/src/content.rs

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerKind {
    Base,
    Dlc,
    Mod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentLayer {
    pub id: String,
    pub kind: LayerKind,
    pub root: PathBuf,
    /// M0 固定为空；M3 加载 Mod .mod 描述文件时填入，覆盖低优先级层同路径目录。
    pub replace_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct ContentStack {
    /// 按优先级从低到高排列：Base -> Dlc -> Mod（同路径后层覆盖前层）。
    layers: Vec<ContentLayer>,
}

pub struct ContentFile {
    pub virtual_path: PathBuf,
    pub source_path: PathBuf,
    pub layer_id: String,
    pub bytes: Vec<u8>,
}

impl ContentStack {
    /// M0 默认入口：单目录 Base 层。
    pub fn single_base(root: impl Into<PathBuf>) -> Self;
    /// M3 扩展入口：按依赖拓扑叠加 Base + DLC + Mod。
    pub fn from_layers(layers: Vec<ContentLayer>) -> Self;

    /// 安全解析相对虚拟路径（拒绝绝对路径与 `..`），按层逆序查找最高优先级文件。
    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error>;
    /// 列出目录（或递归子目录）下所有生效虚拟路径；遇到高层 `replace_path` 时截断低层目录。
    pub fn list_files(&self, relative: &str, ext: &str, recursive: bool) -> Result<Vec<PathBuf>, Error>;
    /// 校验基础内容根是否满足当前游戏模块加载契约（替代 eu4_install.gd 的硬编码清单）。
    pub fn validate_module_root(root: &Path) -> Result<InstallValidation, Error>;
}
```

**游戏模块插件边界（M0 轻量声明，M3 抽离至引擎）**：
- `crates/augustus-eu4` 暴露统一模块描述符 `ModuleDescriptor { id: "eu4", schema_namespace: "eu4", default_start_date: GameDate }` 与加载入口 `OpeningWorld::load_from_stack(&ContentStack)`。
- **跨语言越界彻底收口**：
  - 合并 `crates/augustus-eu4/src/world/localisation.rs` 与 `crates/augustus-eu4/src/interface/localisation.rs` 为单一 `LocalisationCatalog`（由 `ContentStack` 加载，支持按层覆盖与色码格式化）。
  - 在 `crates/augustus-eu4/src/assets/` 建立纯 Rust 资产解码器：统一支持 DXT1/DXT5 与未压缩 24/32-bit DDS（淘汰 `terrain_textures.rs` 与 `eu4_ui_assets.gd` 两套分裂解码器）、`.fnt` BMFont 元数据解析（淘汰 `eu4_bitmap_font.gd` 读盘解析），以及 `common/bookmarks/*.txt`、`dlc/*/*.dlc` 的 `jomini` 解析（淘汰 `country_select.gd:536-665` 的行拆分解析）。

### 3.2 `World` 单一真相源、统一 `Command`、结构化错误与清洁 `SaveCodec` v1（`crates/augustus-core`）

#### (1) 核心去 UI 化与单一真相源
- `augustus-core::World` + `Simulation` 是全部可变游戏状态的唯一真相源。
- 从 `crates/augustus-core/src/country.rs` 移除所有仅用于前端展示的字段：
  - `DiplomaticTie.icon: String`（EU4 精灵图标名）
  - 开局静态只读展示用的 `government`、`government_reforms`、`diplomacy`（在外交/政体进入模拟前，迁入 `augustus_eu4::world::OpeningWorld` 的 `CountryPresentation` 表中，避免污染核心实体与存档）。
- 待 M1/M2 外交、政体进入核心模拟时，再以强类型规则实体（非字符串图标名）进入 `World`。

#### (2) 统一 `Command` 与结构化错误码
当前 `World` 直接暴露 14 个 `&mut self` 写方法，且错误枚举（`ConstructionError`、`RecruitmentError`、`MovementError`、`ArmyOrganizationError`、`PeaceError`、`WarError`、`SaveError`）直接内嵌中文玩家文案，`province.rs`/`peace.rs`/`world/combat.rs` 也含中文拼接文本。

M0 收口为统一命令执行入口与结构化错误：

```rust
// crates/augustus-core/src/command.rs

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartConstruction { country: String, province: u32, building: String },
    StartRecruitment { country: String, province: u32, kind: UnitKind },
    CancelRecruitment { country: String, province: u32, order_id: u64 },
    MoveArmy { country: String, army_id: u32, destination: u32 },
    StopArmy { country: String, army_id: u32 },
    RetreatArmy { country: String, army_id: u32 },
    MergeArmies { country: String, target: u32, sources: Vec<u32> },
    SplitArmy { country: String, army_id: u32, count: usize },
    DisbandArmy { country: String, army_id: u32 },
    DeclareWar { attacker: String, defender: String },
    MakePeace { proposer: String, target: String, provinces: Vec<u32> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    Applied,
    ArmySplit { new_army_id: u32 },
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error(transparent)]
    Construction(#[from] ConstructionError),
    #[error(transparent)]
    Recruitment(#[from] RecruitmentError),
    #[error(transparent)]
    Movement(#[from] MovementError),
    #[error(transparent)]
    Organization(#[from] ArmyOrganizationError),
    #[error(transparent)]
    War(#[from] WarError),
    #[error(transparent)]
    Peace(#[from] PeaceError),
}

impl World {
    pub fn execute(&mut self, command: Command, date: GameDate) -> Result<CommandOutcome, CommandError>;
}
```

- 所有核心错误枚举改为**纯结构化变体 + 稳定英文/代码 `error_code(&self) -> &'static str` + 参数载荷**（例如 `InsufficientTreasury { required: Money, available: Money }`），`Display` 仅输出技术诊断英文；面向玩家的中文/多语言文案统一由 `augustus-godot` 或 Godot 本地化层按 `error_code` + 参数渲染。
- `war AI`（`world/ai.rs`）、Godot 玩家输入与 `augustus-cli mcp` 全部经由 `World::execute` 下达状态变更，确保规则校验 100% 同源、未来联机/回放日志可直接录放 `Vec<(GameDate, Command)>`。

#### (3) 核心 `SaveCodec` 清洁 v1 Schema（`crates/augustus-core/src/save.rs`）
**现状问题**：`crates/augustus-godot/src/save.rs` 持有 `SAVE_VERSION = 10` 及 v1–v9 JSON 补丁迁移，导致 `augustus-cli` 无法读写存档；`SavedGame` 残留 `uses_unified_military` 历史兼容位。

**目标设计**：在 M0 执行一次性 Schema 重置，将封包、序列化与原子写盘收归 `augustus-core::save`：

```rust
// crates/augustus-core/src/save.rs

pub const SAVE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveEnvelope {
    pub schema_version: u32,          // 固定为 1，拒绝不匹配版本并给出结构化错误
    pub module_id: String,            // 例如 "eu4"
    pub content_root: String,         // M0 记录主目录；M3 扩展为 ContentStack 清单
    pub opening_date: GameDate,
    pub game: SavedGame,              // 删除 uses_unified_military 与 UI 展示字段
}

pub struct SaveCodec;

impl SaveCodec {
    pub fn encode_json(envelope: &SaveEnvelope) -> Result<Vec<u8>, SaveCodecError>;
    pub fn decode_json(bytes: &[u8]) -> Result<SaveEnvelope, SaveCodecError>;
    pub fn write_atomic(path: &Path, envelope: &SaveEnvelope) -> Result<(), SaveCodecError>;
    pub fn read_file(path: &Path) -> Result<SaveEnvelope, SaveCodecError>;
}
```

- `crates/augustus-godot/src/save.rs` 仅剩极薄的错误映射/调用，彻底删除 v1–v9 迁移分支。
- `apps/augustus-cli`（含 `mcp`）直接复用 `SaveCodec::read_file` / `write_atomic`，支持无头压力测试的存读档确定性校验。

### 3.3 `旧地图桥接对象` 拆分为三类 GDExtension 桥接组件（`crates/augustus-godot`）

**现状问题**：`crates/augustus-godot/src/map_session.rs` 的 `旧地图桥接对象` 独占 1,000 行、50 个 `#[func]`，身兼世界状态、时钟、10 张地图纹理、存档、UI 会话与本地化；`UiSession::documents` 无去重缓存持续泄漏内存；`main_menu.gd:107` 单独 `创建旧地图桥接对象` 导致全套 GFX/本地化二次全量加载。

**目标拆分**：由 `godot/autoload/game_session.gd` 分别持有三个职责单一的 `GodotClass` 实例（内部通过 `Arc<RwLock<...>>` 或句柄引用共享只读的 `OpeningWorld` / `ContentStack`，避免数据拷贝）：

| GDExtension 类 | 源码模块 | 唯一职责 | 关键行为与修复 |
| --- | --- | --- | --- |
| **`AugustusSession`** | `session.rs` + `info.rs` + `construction.rs` + `military.rs` + `movement.rs` + `organization.rs` + `manpower.rs` + `military_overview.rs` | 游戏生命周期（`load_opening` / `start_game` / `save_game` / `load_saved_game`）、时钟推进（`advance_time` / `set_paused` / `set_speed`）、统一 `Command` 分发、只读强约定快照查询、目录校验（`validate_eu4_dir`） | 所有命令返回结构化结果 `{ ok: bool, code: String, args: Dictionary }`（或统一包装）；`advance_time` 返回 `{ advanced: bool, control_changed: bool, dirty_provinces: PackedInt64Array }` 驱动渲染刷新 |
| **`AugustusMapRenderer`** | `map_renderer.rs` + `terrain_textures.rs` | 从 `AugustusSession` 绑定地图数据，管理 10 张地图 `ImageTexture`、`country_render_ids`、政治/归属纹理更新、省份坐标/拾取查询、军队标记指纹差分（`changed_army_markers`） | 调用 `augustus_eu4::assets::decode_dds` 消除重复 DDS 解码器；M0 保持接口整洁并预留 `refresh_dirty_provinces(ids)`，M3 实现局部脏矩形上传替代全图 44 MB 重绘 |
| **`AugustusAssetBridge`** | `asset_bridge.rs`（重构原 `interface.rs`） | 按 `ContentStack` 键控的**全局缓存资产服务**：`.gui` 通用 UI IR 缓存、`.gfx` 精灵解析、已解码的 `ImageTexture` 缓存（DDS/TGA/PNG/BMP）、已构建的 BMFont 字体数据、颜色表、本地化查询、书签与 DLC 列表查询 | **根治泄漏与重复加载**：① `documents: HashMap<PathBuf, CachedUiDocument>` 按路径去重缓存，不再 `Vec::push`；② `textures: HashMap<PathBuf, Gd<ImageTexture>>` 共享纹理缓存，淘汰 `country_select.gd` 7 处临时 `ASSETS_SCRIPT.new()`；③ `main_menu.gd` 复用 `GameSession.assets`，彻底消除 `创建旧地图桥接对象` 二次全量加载；④ `.gui` IR 直接转原生 `VarDictionary` 并缓存，避免每次 JSON 序列化/反序列化 |

### 3.4 通用声明式 UI 运行时 + EU4 `.gui`/`.gfx` 适配器契约

这是落实决策 #2（兼容 EU4 Mod `.gui` 修改及未来 `scripted_gui`）的核心机制，分为四层解耦：

#### (1) 通用声明式 UI IR（引擎原语候选，`augustus-eu4/src/interface/model.rs` → 未来 `augustus-engine::ui`）
适配器将外部声明式 UI 文件编译为统一的控件树 IR。M0 必须补齐当前缺失的通用控件语义（修复 `GuiNodeKind::from_type_key` 大小写敏感导致的漏匹配）：

| 通用 `UiWidgetKind` | EU4 `.gui` 映射（大小写不敏感） | 必须具备的运行时语义 |
| --- | --- | --- |
| `Window` / `Container` | `windowType`, `eu3dialogtype`, `containerWindowType` | 锚点 `orientation`（9 方向）、`show_position`/`hide_position`、`fullscreen`、裁剪 `clipping`、透明穿透 `alwaysTransparent`、显隐 `dontRender` |
| `Icon` | `iconType` | 精灵帧号 `frame`（1-based 水平/网格切帧）、`scale`、`rotation`、动态换帧接口 |
| `Text` | `instantTextBoxType`, `textBoxType` | BMFont/TTF 字体、基线对齐、水平/垂直对齐 `format`、最大宽高 `maxWidth`/`maxHeight`、EU4 `§` 色码转 BBCode |
| `Button` | `guiButtonType` | 精灵状态切帧/底图、`buttonText`、`buttonFont`、`shortcut`、`tooltip`、`clicksound`、点击信号路由 |
| `CheckBox` | `checkboxType`（修复现归为 `unknown`） | 开关切换态（双帧切图）与 `toggled(bool)` 信号 |
| `EditBox` | `editBoxType` | 透明背景可编辑文本、BMFont 行高与基线对齐（收口 `country_select.gd:_seat_year` 补丁） |
| `ListBox` | `listboxType` | 滚动容器、行间距 `spacing`、内置或绑定 `Scrollbar`、支持按模板窗口名动态实例化列表项 |
| `GridBox` | `gridBoxType` | 行列槽位 `slotsize`、`max_slots_horizontal`/`max_slots_vertical`、动态项网格排布 |
| `OverlappingBox` | `overlappingElementsBoxType` / `OverlappingElementsBoxType`（修复大小写未命中） | 水平/居中自动重叠排布子元素（收口 `country_select.gd:_fill_start_tabs` 手工坐标重造） |
| `Scrollbar` | `scrollbarType`, `extendedScrollbarType` | 轨道/滑块/上下箭头精灵与步进绑定（收口 `country_select.gd` 逐像素 `draw_rect` 自绘滚动条） |

#### (2) Godot 声明式 UI 运行时（`godot/ui/runtime/`）
重构现有 `godot/ui/eu4/{eu4_ui_builder.gd,eu4_gui_file.gd,eu4_type.gd}` 为通用运行时：
- **`UiRuntime`**（窗口挂载器）：从 `AugustusAssetBridge` 获取缓存 IR，构建 Godot 控件树，自动处理：
  - 统一坐标系与分辨率锚定（收口 `baseline_layout` 分裂逻辑）；
  - 统一点击命中与穿透规则（全屏透明容器与无底图容器自动 `MOUSE_FILTER_IGNORE`，实体面板/按钮/列表自动 `MOUSE_FILTER_STOP` —— 收口 `country_select.gd:_block_lobby_clicks` 的 `top` 黑海穿透补丁）；
  - 统一精灵帧切换与字体基线应用（经 `AugustusAssetBridge` 获取缓存纹理与字体，零磁盘 IO）。
- **`UiView`**（窗口实例句柄）：对外提供唯一安全的控件访问接口。

#### (3) 松耦合薄 Binder 协议与缺失控件容错原则
业务脚本（如 `topbar_binder.gd`、`province_view_binder.gd`、`lobby_binder.gd`）**严禁**依赖控件树层级路径、像素坐标或具体控件类型假设，只能通过 `UiView` 的命名绑定 API 交互：

```gdscript
# 薄 Binder 契约示例（godot/ui/runtime/ui_view.gd）
view.set_text("text_gold", str(finances.treasury), color)          # 控件不存在时静默跳过并记入诊断
view.set_sprite_frame("icon_gold", 2 if finances.treasury_negative else 1)
view.set_visible("liberty_desire_topbar", false)
view.bind_button("play_button", _on_play_pressed)
view.bind_list("bookmarks_list", "bookmark_entry", bookmarks, _bind_bookmark_row)
view.bind_overlapping("dlc_icons", dlcs, _bind_dlc_icon)
```

**EU4 Mod 容错铁律（Missing-Control Resilience）**：
1. 任何 EU4 第三方 Mod 删除、重命名、移动层级或替换了某个命名控件时，`UiView` 必须**安全降级（no-op）并写入去重诊断日志**，严禁空指针崩溃或阻断其余控件绑定。
2. Mod 在 `.gui` 中**新增**的静态装饰控件由运行时自动渲染，Binder 无需感知。
3. **淘汰 `mock.rs` 假 `"0"`**：核心尚未实现的指标（如 M0 阶段的君主点数、稳定度、商人等）不再由 `crates/augustus-eu4/src/interface/mock.rs` 喂假 `"0"`；改为在 Binder 中显式声明未绑定槽位策略（隐藏或显示 `—` 占位符 + 悬停说明“未实现”），直到核心状态落地后再逐项接通。

#### (4) 未来 `scripted_gui` 挂载点预留
在 `UiRuntime` 上预留通用扩展槽位，M0 仅保留接口签名（零运行时开销），M3 接入最小 Trigger/Effect VM 后直接启用：
- `UiRuntime.register_dynamic_overlay(host_window: String, overlay_id: String, scope_provider: Callable)`
- 当目标窗口（如 `provinceview`、`topbar`、`countrydiplomacyview`）打开或 `world_changed` 触发时，运行时按 `scope`（`player` / `selected_province` / `selected_country`）评估挂接的扩展窗口显隐、文本与按钮 Effect 路由。

### 3.5 细粒度响应式声明式 UI 演进规范

2026-12-08 已拍板的演进规范见 [《细粒度响应式声明式 UI 架构 RFC》](./RFC_REACTIVE_UI.md)。M1 按薄 Binder 协议完成内政经济垂直切片，M1.5 落地响应式绑定和增量列表，M2 用重型局内面板验证，M3 将通用 UI 能力沉淀到引擎。

1. M1.5 在 `crates/augustus-eu4/src/interface/ir.rs` 演进**通用 `UiNode` IR**，M3 整体迁入 `crates/augustus-engine`。
2. **EU4 `.gui` 绑定**在 M1.5 集中放在薄 Binder 顶部的 GDScript 常量中，M3 为第三方 Mod 和 `scripted_gui` 增加外置 JSON 通道。
3. 所有**局内高频面板**统一走 `UiNode` IR / `UiSpec`，**稳定低频系统弹窗**保留 `.tscn` 并接入统一命令派发。
4. **跨 FFI 的响应式更新**按 Slice + Revision 批量传输，最多每帧拉取一次。Godot 侧按字段分发，值未变化时跳过控件更新。

**M1 防返工铁律索引**（详见 [RFC §7.2](./RFC_REACTIVE_UI.md#72-m1-阶段-ui--binder-编写防返工铁律可直接派发给-m1-codex-worker)）

1. Binder 不缓存可写业务状态，刷新先检查可见性，数据只读扁平快照。
2. 写操作走统一命令派发，避免多层信号透传。
3. 动态列表使用稳定 `key`，禁止全量销毁重建。
4. 控件访问只经 `UiView` 按逻辑 `name` 绑定，复杂 Tooltip 用独立纯函数格式化。
5. Binder 顶部集中声明槽位映射，不新增色码解析或直接读取 EU4 目录。

---

## 4. 不可突破的架构铁律与 Code Review Checklist

以下 **8 条架构铁律** 适用于所有后续 PR（含 Codex 自动生成代码）；违反任意一条即视为 **Request Changes**：

1. **单一真相源**：所有可变游戏状态只存在于 `augustus-core::World` 与 `Simulation`；前端、桥接层、CLI 均不得维护第二份可写业务状态。
2. **核心纯净性**：`crates/augustus-core` 严禁引入 EU4 路径、精灵名、UI 占位符、中文展示文本或图形库依赖；全部错误必须使用结构化错误码与参数载荷。
3. **单一内容与资产入口**：GDScript 严禁使用 `FileAccess` 直接解析 EU4 `.txt`/`.dlc`/`.dds`/`.fnt`/`.yml` 或复制安装校验规则；一切内容读取必经 `augustus-eu4::ContentStack` 与 `AugustusAssetBridge`。
4. **禁止 God Object 与缓存泄漏**：`AugustusSession` / `AugustusMapRenderer` / `AugustusAssetBridge` 三类职责严禁重新合并；所有 UI 文档、精灵纹理、字体与本地化必须按路径/键去重缓存，严禁在点击回调或场景切换中 `new()` 新会话重复加载全量资产。
5. **垂直切片优于横向铺壳**：严禁为尚未实现模拟规则的机制批量生成空壳 `.gui` 包装脚本或空 `.tscn` 场景；新面板必须对应真实核心状态与命令。
6. **对局可玩闭环零回退**：任何 UI 迁移或美化 PR 严禁拆除仍在使用的对局功能面板，必须在替换切片完整跑通并有自动化验证后才可移除对应过渡面板。
7. **松耦合容错绑定**：薄 Binder 只允许按控件 `name` 通过 `UiView` 绑定；任何控件缺失都必须优雅降级，不得导致脚本报错。
8. **存档与确定性闭环**：任何新增核心状态必须同步纳入 `SavedGame` 与 `SaveCodec` v1 往返测试，且保持 `BTreeMap` + 定点 `Decimal` + 确定性 `RandomStream` 约束。

### PR 自检 Checklist（Codex / Reviewer 共用）
- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --locked -- -D warnings`、`cargo test --workspace --locked` 全绿
- [ ] Godot headless 导入与冒烟测试脚本全绿（无解析错误、无孤儿玩法脚本、对局核心交互节点齐全）
- [ ] 本次改动未向 `crates/augustus-core` 新增任何中文面向玩家文案或 UI/图标字段
- [ ] 本次改动未在 `godot/` 中新增对 EU4 资产文件的直接 `FileAccess` 解析
- [ ] 若改动涉及 UI 窗口：缺失命名控件时不会空指针报错，且未新增无业务接入的空壳脚本
- [ ] 若改动涉及模拟状态：已补充核心单测与 `SaveCodec` 存读档确定性一致性测试
