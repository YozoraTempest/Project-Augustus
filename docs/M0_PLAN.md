# Project Augustus M0 执行计划与工作包拆解（M0 Execution Plan）

> **文档状态**：可直接派发执行（Codex Worker Ready）
> **配合规范**：架构设计见 [ARCHITECTURE.md](./ARCHITECTURE.md)；全局路线图见 [ROADMAP.md](./ROADMAP.md)。
> **M0 总原则**：**先止血恢复对局完整可玩性，再收口边界与运行时，最后用自动化护栏锁死防回归；任何一次合入均不允许破坏对局可玩闭环。**

---

## 1. 依赖 DAG 与并行派发波次

M0 拆分为 **7 个 PR 粒度的原子工作包（`WP-01` ～ `WP-07`）**。Wave 1 的 3 个工作包**改动文件集合 100% 互斥**，可直接同时派发给 3 个 Codex Worker 并行开发并独立通过 `cargo test --workspace --locked` 与 Godot headless 导入校验。

```mermaid
flowchart LR
    subgraph Wave1["Wave 1 · 完全并行（0 文件冲突）"]
        WP01["WP-01\n清理128空壳 + 立刻恢复对局可玩闭环\n(godot/ 止血)"]
        WP02["WP-02\nCore去UI化 + Command/错误码\n+ 清洁SaveCodec v1"]
        WP03["WP-03\nContentStack + EU4资产解码\n+ GUI IR语义补齐"]
    end

    subgraph Wave2["Wave 2 · 桥接合拢"]
        WP04["WP-04\n拆分AugustusMap三桥接类\n+ 缓存与统一本地化收口"]
    end

    subgraph Wave3["Wave 3 · 声明式UI运行时"]
        WP05["WP-05\n通用声明式UI运行时 + 薄Binder\n+ country_select瘦身"]
    end

    subgraph Wave4["Wave 4 · 垂直切片替换"]
        WP06["WP-06\n对局首批垂直切片薄Binder化\n(顶栏/时钟/省份面板)"]
    end

    subgraph Wave5["Wave 5 · 防回归出口门禁"]
        WP07["WP-07\n桥接测试 + Godot无头冒烟\n+ 架构守卫CI加固"]
    end

    WP01 --> WP04
    WP02 --> WP04
    WP03 --> WP04
    WP04 --> WP05
    WP05 --> WP06
    WP06 --> WP07
```

### 工作包一览表

| WP | 标题 | 前置依赖 | 可否并行 | 核心目标与验收 |
| --- | --- | --- | :---: | --- |
| **WP-01** | 清理 128 空壳并立刻恢复对局完整可玩闭环 | 无 | 与 WP-02、WP-03 并行 | 删除 9,509 行空壳脚本；`game.tscn`/`game.gd` 立刻恢复全套对局交互，零孤儿玩法脚本 |
| **WP-02** | `augustus-core` 去 UI 化、统一 `Command`/错误码与清洁 `SaveCodec` v1 | 无 | 与 WP-01、WP-03 并行 | 剥离 `Country` 展示字段与核心中文文案；建立 `World::execute(Command)`；`SaveCodec` v1 收归 core 并接入 CLI/MCP |
| **WP-03** | `augustus-eu4` 统一 `ContentStack`、资产解码与声明式 UI IR 补齐 | 无 | 与 WP-01、WP-02 并行 | 统一 `ContentStack`（含 `replace_path` 契约与单测）；补齐纯 Rust DDS/FNT/书签/DLC/目录校验；修复 `.gui` 大小写与控件语义 |
| **WP-04** | 拆分 `AugustusMap` 为三桥接类并收口缓存与统一本地化 | WP-01, WP-02, WP-03 | 串行合拢 | 拆分为 `AugustusSession` / `AugustusMapRenderer` / `AugustusAssetBridge`；根治 `UiSession` 泄漏与重复加载；合并两套本地化 |
| **WP-05** | 通用声明式 UI 运行时补齐、薄 Binder 协议与 `country_select.gd` 瘦身 | WP-04 | 串行 | 建立 `godot/ui/runtime/`（含缺失控件容错与 `scripted_gui` 钩子）；清理 GDScript DDS/FNT 解析；`country_select.gd` < 400 行 |
| **WP-06** | 对局首批垂直切片薄 Binder 替换（顶栏 / 时钟 / 省份主视图） | WP-05 | 串行 | 顶栏、时钟、省份主视图迁至薄 Binder，淘汰 `mock.rs` 假 `"0"`；其余弹窗/军团面板保持可玩，确保零回退 |
| **WP-07** | 防回归测试护栏（桥接测试 + Godot Headless 冒烟 + 架构守卫 + CI） | WP-06 | 串行出口 | 补齐桥接与存档测试、Godot headless 全流程冒烟脚本、静态越界守卫并接入 `.github/workflows/ci.yml` |

---

## 2. 对局完整可玩性保障方案（零回退矩阵）

`bcabb6b` 曾直接摘除对局手写面板，导致游戏退化为只读地图。M0 采用 **“先立刻全量恢复过渡可玩（WP-01） → 再按垂直切片逐个替换为通用 `.gui` 薄 Binder（WP-06 及 M1/M2）”** 的双保险策略，任何提交都不允许出现功能空窗。

### M0 必保可玩操作清单与逐窗口迁移策略

| 对局核心功能 | 必备可操作能力 | WP-01（Day 1 立刻恢复） | WP-06（M0 垂直切片升级） | M1–M2 后续计划 |
| --- | --- | --- | --- | --- |
| **1. 日期 / 暂停 / 倍速** | 查看当前日期、暂停/继续（含空格快捷键）、1×/2×/4×/8× 倍速切换 | 挂回现有 `scenes/game/time_controls.tscn`（保留空格键拦截与时钟同步） | **替换为通用 `.gui` 薄 Binder**（挂载 EU4 `speed_controls` 窗口，支持空格/暂停/倍速按钮；缺失控件时自动回退显示状态条） | 保持薄 Binder |
| **2. 财政 / 人力** | 查看国库、月度税收、基础/超额军费、月度净收支、最近月结明细、可用/上限人力与月恢复 | 保留 `session_topbar.gd` 顶栏显示国库与人力，同时挂回 `scenes/game/finance_bar.tscn` 补齐月收支明细 | **替换为通用 `.gui` 薄 Binder**（升级 `topbar` 薄 Binder：国库+净收支悬停明细+人力+红绿帧，淘汰 `mock.rs` 假 `"0"`，移除过渡 `finance_bar`） | M1 接通君主点数/稳定度/贷款/生产与经济页 |
| **3. 省份详情 / 建造 / 招募** | 点击省份看归属/控制/发展度/要塞/占领/围城；建造建筑与查进度；招募步骑与按进度阶梯退款取消 | 挂回现有 `scenes/info/province_info_panel.tscn`（内嵌 `construction_panel`、`military_panel`、`army_organization_panel`） | **垂直切片化省份主视图**：以 `provinceview` 薄 Binder 呈现省份核心信息并无缝挂载建造/招募/编组操作区（若 EU4 切片控件未全覆盖操作按钮，内嵌薄动作区确保零功能缺失） | M1 接通核心化/自治度/要塞开关 |
| **4. 军队编组 / 行军 / 撤退 / 解散 / 总览** | 地图选军与右键寻路行军；停止行军、12 日后主动撤退、合军、拆团、解散确认；军事总览快速定位军队与招募 | 挂回 `scenes/military/military_overview.tscn`、`scenes/game/army_disband_dialog.gd` 及 `province_info_panel` 内编组面板 | **保留过渡期可玩面板**（统一经 `GameSession.session` 调度命令，不提前拆换） | M2-B 军事切片替换为 `.gui` 薄 Binder |
| **5. 宣战 / 和谈** | 对他国宣战确认（含停战期校验提示）；查看战争分数、勾选割让省份计分或白和平并签约 | 挂回 `scenes/game/declare_war_dialog.gd` 与 `scenes/game/peace_dialog.gd`（由省份/国家信息栏触发） | **保留过渡期可玩弹窗**（确保双边宣战与割地和谈 100% 可用） | M2-A 多边外交切片替换为 `.gui` 薄 Binder |
| **6. 存读档 / 设置 / 返回主菜单** | 局内保存存档、设置窗口、返回主菜单；主菜单读取存档进入对局 | 在对局 HUD 顶栏恢复 `保存游戏`、`设置`、`返回主菜单` 按钮及 `scenes/save/save_dialog.tscn` 接线 | 接入顶栏/菜单薄 Binder 触发按钮（保留 `save_dialog` 与 `settings_dialog` 可交互） | M1/M2 渐进换皮 |

---

## 3. 工作包详细规格（WP-01 ～ WP-07）

---

### WP-01：清理 128 个 UI 空壳并立刻恢复对局完整可玩闭环

- **目标**：第一时间止血——删除 128 个 0 业务接入的 EU4 `.gui` 空壳文件（9,509 行死代码）及孤儿原型，同时在 `godot/scenes/game/` 完整恢复 `bcabb6b` 之前已验证可玩的全部对局交互。
- **前置依赖**：无（Wave 1 并行启动）。
- **允许改动的文件范围**：
  - **删除**：
    - `godot/ui/eu4/interface/**`（75 个 `.gd` 及其 `.uid`）
    - `godot/ui/eu4/mounted/**`（38 个 `.gd` + 38 个 `.tscn` 及其 `.uid`）
    - `godot/ui/eu4/government_mechanics/**`（15 个 `.gd` 及其 `.uid`）
    - `godot/ui/eu4/eu4_ui_preview.gd`、`godot/ui/eu4/eu4_ui_preview.tscn`（及其 `.uid`）
    - `godot/scenes/new_game/new_game.gd`、`godot/scenes/new_game/new_game.tscn`（及其 `.uid`）
  - **修改**：
    - `godot/scenes/game/game.tscn`
    - `godot/scenes/game/game.gd`
    - `godot/scenes/game/session_topbar.gd`（仅调整与过渡 HUD 布局不重叠、不遮挡点击）
- **严禁触碰的文件**：
  - `crates/**`、`apps/**`（本包零 Rust 改动）
  - **`godot/ui/eu4/shell/**`**（关键：`crates/augustus-eu4/tests/interface.rs:245` 依赖该目录作为测试夹具，严禁删除！）
  - `godot/ui/eu4/{eu4_ui_builder.gd,eu4_gui_file.gd,eu4_ui_assets.gd,eu4_bitmap_font.gd,eu4_type.gd}`
  - `godot/autoload/**`、`godot/scenes/country_select/**`、`godot/scenes/main_menu/**`、`godot/scenes/launcher/**`、`godot/scenes/map/**`
- **具体技术实现要点**：
  1. 彻底删除上述 128 个壳子脚本、38 个预览 `.tscn` 及对应 `.uid`，确认全仓无残余引用。
  2. 参照 `git show bcabb6b^:godot/scenes/game/game.tscn` 与 `bcabb6b^:godot/scenes/game/game.gd`，将以下全部已存在的玩法场景/脚本重新接入 `game.tscn` / `game.gd`：
     - `TimeControls`（`res://scenes/game/time_controls.tscn`）
     - `FinanceBar`（`res://scenes/game/finance_bar.tscn`）
     - `InfoPanel`（`res://scenes/info/province_info_panel.tscn`）
     - `MilitaryOverview`（`res://scenes/military/military_overview.tscn`）+ 切换按钮
     - `SaveDialog`（`res://scenes/save/save_dialog.tscn`）、`SettingsDialog`（`res://scenes/settings/settings_dialog.tscn`）、`DisbandArmyDialog`、`DeclareWarDialog`、`PeaceDialog`
     - `SaveGame` / `Settings` / `MainMenu` / `ResetView` 操作入口
  3. 保留 `_session_topbar`（`session_topbar.gd`）挂载在左上角，把过渡期 `TimeControls`、`FinanceBar` 与系统按钮排布在不与 `session_topbar` 视觉重叠的区域（如右上/顶栏右侧与底部状态栏），且确保地图点击不穿透遮挡。
  4. **禁止**恢复 `bcabb6b^` 中 `_paint_match_button` 每次临时 `preload("res://ui/eu4/eu4_ui_assets.gd").new()` 读盘贴图的旧写法，直接使用场景 `main_theme.tres` 即可。
- **验收标准**：
  1. `godot/ui/eu4/{interface,mounted,government_mechanics}`、`godot/ui/eu4/eu4_ui_preview.*`、`godot/scenes/new_game/` 全部不存在；`godot/ui/eu4/shell/` 完整保留。
  2. `cargo test --workspace --locked` 全绿（验证 `augustus-eu4` 的 `interface.rs` 夹具测试未受影响）。
  3. Godot headless 导入全绿：`godot --headless --path godot --editor --import` 退出码 0，无缺失资源/脚本报错。
  4. 实机/人工核验进入 1444 对局后，第 2 节所列 6 类对局操作（暂停/倍速、财政人力、建造、招募/取消、军队编组/行军/撤退/解散、宣战/和谈、存读档）全部可点且正常生效。

---

### WP-02：`augustus-core` 去 UI 化、统一 `Command`/错误码与清洁 `SaveCodec` v1

- **目标**：净化核心模拟层——移除 `Country` 展示字段与核心层硬编码中文文案，建立统一 `Command` + 结构化 `CommandError` 执行入口，并将存档编解码以清洁 v1 Schema 收归 `augustus-core`（供 Godot 与 CLI/MCP 共用）。
- **前置依赖**：无（Wave 1 并行启动）。
- **允许改动的文件范围**：
  - `crates/augustus-core/src/**`（新增 `command.rs`；修改 `lib.rs`, `country.rs`, `save.rs`, `world.rs`, `building.rs`, `military.rs`, `movement.rs`, `organization.rs`, `peace.rs`, `war.rs`, `province.rs`, `world/{combat.rs,reinforcement.rs,saved_state.rs,ai.rs}`）
  - `crates/augustus-eu4/src/world.rs`、`crates/augustus-eu4/src/world/{history.rs,diplomacy.rs}`（**仅限**将 `CountryPresentation` / `DiplomaticTie` 从 `augustus_core::Country` 移至 `OpeningWorld`）
  - `crates/augustus-godot/src/{save.rs,info.rs,map_session.rs}`（**仅限**适配 `Command`、`SaveCodec`、`CountryPresentation` 与错误码转中文文案，不拆 `AugustusMap` 类）
  - `apps/augustus-cli/src/{debug.rs,mcp.rs}`（接入 `World::execute(Command)` 与 `SaveCodec`）
- **严禁触碰的文件**：
  - `crates/augustus-eu4/src/{lib.rs,content.rs,interface/**}`、`crates/augustus-eu4/tests/**`
  - `crates/augustus-godot/src/{interface.rs,terrain_textures.rs}`
  - `apps/augustus-cli/src/ui.rs`
  - `godot/**`
- **具体技术实现要点**：
  1. **核心去 UI 化**：
     - 从 `crates/augustus-core/src/country.rs` 删除 `DiplomaticTie`（含 `icon: String`）、`Country.government`、`Country.government_reforms`、`Country.diplomacy`。
     - 在 `crates/augustus-eu4/src/world.rs` 新增只读展示表 `country_presentations: BTreeMap<String, CountryPresentation>`（由 `world/history.rs` 与 `world/diplomacy.rs` 填充），供 `crates/augustus-godot/src/info.rs` 的选国大厅查询使用。
  2. **统一 `Command` 与结构化错误码**：
     - 新增 `crates/augustus-core/src/command.rs`，定义 `Command`、`CommandOutcome`、`CommandError` 以及 `World::execute(&mut self, command: Command, date: GameDate) -> Result<CommandOutcome, CommandError>`；让 `world/ai.rs`、`map_session.rs`、`apps/augustus-cli/src/debug.rs` 统一经由 `World::execute` 执行状态变更。
     - 将 `building.rs`、`military.rs`、`movement.rs`、`organization.rs`、`peace.rs`、`war.rs`、`save.rs` 中的中文 `#[error("...")]` 全部改为英文技术诊断字符串，并为所有错误枚举提供稳定的 `error_code(&self) -> &'static str` 与结构化字段；清理 `province.rs:88-99`、`peace.rs:127-198`、`world/combat.rs:62-92`、`world/reinforcement.rs` 中的硬编码中文文案。
     - 在 `crates/augustus-godot` 新增薄错误格式化映射（将 `CommandError` / `SaveCodecError` 映射为玩家可读提示，保持现有 Godot 前端行为不中断）。
  3. **清洁 `SaveCodec` v1**：
     - 在 `crates/augustus-core/src/save.rs` 新增 `SAVE_SCHEMA_VERSION = 1`、`SaveEnvelope`（含 `schema_version`, `module_id`, `content_root`, `opening_date`, `game`）与 `SaveCodec`（`encode_json` / `decode_json` / `write_atomic` / `read_file`，复用 `tempfile` 原子替换逻辑）。
     - 删除 `SavedGame.uses_unified_military` 与所有 `#[serde(default)]` 旧档兼容补丁；彻底删除 `crates/augustus-godot/src/save.rs` 中 v1–v9 JSON 迁移代码（薄委托至 `augustus_core::SaveCodec`）。
     - 在 `apps/augustus-cli/src/mcp.rs` 或 `debug.rs` 增加使用 `SaveCodec` 的存读档支持与单测。
- **验收标准**：
  1. `cargo fmt --all -- --check`、`cargo clippy --workspace --locked -- -D warnings`、`cargo test --workspace --locked` 全绿。
  2. 检查 `crates/augustus-core/src/`：除代码注释外，所有 `#[error(...)]` 与字符串字面量中 **0 处** 中文玩家文案；`Country` 结构体 **0 处** UI/图标字段；`SavedGame` 无 `uses_unified_military`。
  3. 新增单元测试：
     - `World::execute` 覆盖全部 11 类 `Command` 正向与结构化错误码断言；
     - `SaveCodec` v1 序列化/原子写盘/读盘往返一致，拒绝非 v1 版本号并返回 `UnsupportedSchemaVersion { found, expected }`。

---

### WP-03：`augustus-eu4` 统一 `ContentStack`、资产解码与声明式 UI IR 补齐

- **目标**：搭好 `ContentStack` 内容叠加接口与模块边界，收口 DDS/BMFont/书签/DLC/目录校验解析到纯 Rust，修复 `.gui` IR 控件解析缺口，消除 `mock.rs` 假 `"0"` 业务耦合。
- **前置依赖**：无（Wave 1 并行启动）。
- **允许改动的文件范围**：
  - `crates/augustus-eu4/src/lib.rs`（导出 `pub mod content;` 与 `pub mod assets;`）
  - `crates/augustus-eu4/src/content.rs`
  - `crates/augustus-eu4/src/assets/**`（新建：`mod.rs`, `dds.rs`, `fnt.rs`, `bookmarks.rs`, `dlc.rs`, `install.rs`）
  - `crates/augustus-eu4/src/interface/**`（`model.rs`, `gui.rs`, `assets.rs`, `localisation.rs`, `mock.rs`, `report.rs`, `mod.rs`）
  - `crates/augustus-eu4/tests/**`
  - `apps/augustus-cli/src/ui.rs`
- **严禁触碰的文件**：
  - `crates/augustus-core/**`
  - `crates/augustus-eu4/src/world.rs`、`crates/augustus-eu4/src/world/**`（保持现有 `ContentRoot` 兼容别名，待 WP-04 切换 `OpeningWorld`）
  - `crates/augustus-godot/**`、`apps/augustus-cli/src/{debug.rs,mcp.rs}`
  - `godot/**`
- **具体技术实现要点**：
  1. **统一 `ContentStack`（`crates/augustus-eu4/src/content.rs`）**：
     - 实现 `LayerKind`（`Base`/`Dlc`/`Mod`）、`ContentLayer`（含 `replace_paths: Vec<PathBuf>`）、`ContentStack`（`single_base`、`from_layers`、`read`、`list_files`、`resolve_existing_texture`）。
     - 保留 `pub(crate) type ContentRoot` 薄包装或适配器，保证 `world/**` 在 WP-03 期间零改动即可编译；删除 `interface/model.rs` 中重复定义的 `ContentStack`/`ContentMount` 结构体，统一从 `crate::content` 导出。
     - 编写完整的多层覆盖与 `replace_path` 单元测试（在临时目录构造 Base + Mod 两层验证覆盖与目录截断）。
  2. **纯 Rust 资产与元数据解析器（`crates/augustus-eu4/src/assets/`）**：
     - `dds.rs`：统一解码 **DXT1、DXT5 以及未压缩 24-bit BGR / 32-bit BGRA DDS** 输出 `DecodedImage { width, height, rgba8: Vec<u8> }`（同时吸收 `terrain_textures.rs` 与 `eu4_ui_assets.gd` 的能力，并加单测）。
     - `fnt.rs`：解析 BMFont `.fnt` 文件（`face_size`, `line_height`, `base`, `glyphs` 列表），淘汰 `eu4_bitmap_font.gd` 的磁盘读取与解析。
     - `bookmarks.rs` / `dlc.rs`：使用 `jomini` 解析 `common/bookmarks/*.txt` 与 `dlc/*/*.dlc`，淘汰 `country_select.gd:536-665` 的行拆分解析。
     - `install.rs`：实现 `validate_eu4_install(root: &Path) -> InstallValidation`（单一真相源替代 `eu4_install.gd:9-59` 的硬编码清单）。
  3. **声明式 UI IR 语义补齐（`crates/augustus-eu4/src/interface/`）**：
     - 修复 `GuiNodeKind::from_type_key` 为**全大小写不敏感匹配**，补齐以下通用控件种类：`CheckBox`（`checkboxtype`）、`Scrollbar`（`scrollbartype` / `extendedscrollbartype`）、`OverlappingElementsBox`（修复 `OverlappingElementsBoxType` 漏匹配），并保留 `clipping`、`frame`、`shortcut`、`scale`、`slotsize` 等标准字段或结构化属性。
     - 改造 `interface/mock.rs`：移除面向业务的硬编码 `"0"` 占位值，替换为只读元数据 `UnboundSlot { control_name, feature_milestone }`（保留 `gui_placeholders` 兼容函数返回空表或由 WP-06 彻底删除，避免编译断裂）。
     - 增强 `interface/localisation.rs` 的 `LocalisationCatalog`：支持按 `ContentStack` 加载并同时支持“原始本地化文本查询”与“带 EU4 `§` 色码格式化查询”（为 WP-04 合并 `world/localisation.rs` 做好准备）。
- **验收标准**：
  1. `cargo fmt --all -- --check`、`cargo clippy --workspace --locked -- -D warnings`、`cargo test --workspace --locked` 全绿。
  2. 新增单测覆盖：
     - `ContentStack` 单层读取、跨层覆盖、`replace_path` 截断与路径穿越防御（`../` 拒绝）；
     - `assets::dds` 覆盖 DXT1、DXT5、24-bit 与 32-bit 未压缩 DDS；
     - `assets::{fnt,bookmarks,dlc,install}` 各至少 2 个正反例测试；
     - `interface/gui.rs` 正确识别 `OverlappingElementsBoxType`、`checkboxType`、`scrollbarType`、`extendedScrollbarType`。

---

### WP-04：拆分 `AugustusMap` 为三桥接类并收口缓存与统一本地化

- **目标**：彻底拆除 1,000 行、50 个 `#[func]` 的 `AugustusMap` God Object，拆分为 `AugustusSession` + `AugustusMapRenderer` + `AugustusAssetBridge`；根治 `UiSession` 内存泄漏与 `main_menu.gd` 二次加载；完成 `OpeningWorld` 切换到 `ContentStack` 与统一本地化。
- **前置依赖**：`WP-01`、`WP-02`、`WP-03` 全部合入。
- **允许改动的文件范围**：
  - `crates/augustus-eu4/src/world.rs`、`crates/augustus-eu4/src/world/**`（将 `OpeningWorld` 切换为 `ContentStack::single_base` + 统一 `LocalisationCatalog`，删除重复的 `crates/augustus-eu4/src/world/localisation.rs`）
  - `crates/augustus-godot/src/**`（删除 `map_session.rs` 与旧 `interface.rs`，拆分为 `session.rs`、`map_renderer.rs`、`asset_bridge.rs`；改造 `terrain_textures.rs` 复用 `augustus_eu4::assets::dds`；更新 `lib.rs` 及各快照模块）
  - `godot/autoload/game_session.gd`（分别持有 `session: AugustusSession`、`renderer: AugustusMapRenderer`、`assets: AugustusAssetBridge`）
  - `godot/scenes/launcher/{eu4_install.gd,opening_load.gd,launcher.gd}`（`eu4_install.is_loadable` 委托至 Rust `AugustusSession.validate_eu4_dir`）
  - `godot/scenes/main_menu/main_menu.gd`（删除 `AugustusMap.new()`，统一复用 `GameSession.assets`）
  - `godot/scenes/map/{province_map_view.gd,globe_map_view.gd,army_markers.gd}`（切换到 `GameSession.renderer` / `GameSession.session`）
  - `godot/scenes/game/{game.gd,session_topbar.gd,finance_bar.gd,peace_dialog.gd,declare_war_dialog.gd,army_disband_dialog.gd}`、`godot/scenes/info/**`、`godot/scenes/military/**`、`godot/scenes/country_select/country_select.gd`、`godot/ui/eu4/{eu4_gui_file.gd,eu4_ui_assets.gd}`（**仅限**将 `AugustusMap` 类型注解与调用点机械切换为 `session` / `renderer` / `assets`，不在本包重构 UI 运行时或瘦身 `country_select.gd`）
- **严禁触碰的文件**：
  - `crates/augustus-core/**`
  - `crates/augustus-eu4/src/interface/**`
  - `godot/ui/eu4/shell/**`
- **具体技术实现要点**：
  1. **合并本地化**：删除 `crates/augustus-eu4/src/world/localisation.rs`，`OpeningWorld` 复用 `LocalisationCatalog`，整个仓库只保留唯一一套 EU4 `.yml` 解析器。
  2. **三类 GDExtension 拆分**：
     - `AugustusSession`：持有 `Arc<RwLock<SessionInner>>`（或清晰所有权句柄），暴露开局载入、开局选国、时钟推进（返回 `{ advanced, control_changed }`）、统一命令下发、只读快照查询、存读档与 `validate_eu4_dir`。
     - `AugustusMapRenderer`：绑定 `AugustusSession` 获取地图与世界只读引用，持有 10 张地图纹理、`country_render_ids`、政治/归属图刷新、省份拾取、`changed_army_markers`，并预留 `refresh_dirty_provinces(ids: PackedInt64Array)` 入口；`terrain_textures.rs` 删去手写 DXT 解码器，直接调用 `augustus_eu4::assets::decode_dds`。
     - `AugustusAssetBridge`：按根目录/`ContentStack` 键控，内部使用 `HashMap<PathBuf, CachedDocument>` 缓存 `.gui` IR（直接转 `VarDictionary` 或缓存序列化结果，消除重复读盘与 `Vec::push` 泄漏）、`HashMap<PathBuf, Gd<ImageTexture>>` 缓存所有已解码纹理（含未压缩与 DXT DDS、TGA、PNG、BMP），并暴露 `get_bookmarks()`、`get_dlcs()`、`load_bitmap_font_data(sprite_name)`、`resolve_sprite(name)`、`localise(key)`、`resolve_color(name)`。
  3. **消除重复加载**：`GameSession` 在应用级懒初始化唯一的 `assets: AugustusAssetBridge`，`main_menu.gd`、`country_select.gd`、`session_topbar.gd` 共享同一缓存实例。
- **验收标准**：
  1. `cargo fmt --all -- --check`、`cargo clippy --workspace --locked -- -D warnings`、`cargo test --workspace --locked` 全绿。
  2. `crates/augustus-eu4/src/world/localisation.rs` 与 `crates/augustus-godot/src/map_session.rs` 已删除；全仓 0 处引用 `AugustusMap`。
  3. Rust 单元测试验证：`AssetBridge` 对同一 `.gui` 路径重复请求 20 次仅解析 1 次，文档缓存长度恒为 1。
  4. Godot headless 导入全绿；启动器 → 主菜单 → 选国 → 进入对局 → 全部对局操作正常无回归。

---

### WP-05：通用声明式 UI 运行时补齐、薄 Binder 协议与 `country_select.gd` 瘦身

- **目标**：落地决策 #2 的引擎通用声明式 UI 运行时与松耦合薄 Binder 协议，彻底移除 GDScript 侧 DDS/`.fnt`/书签/DLC 磁盘解析，将 `country_select.gd` 的 1,509 行硬编码补丁抽回引擎并瘦身至 **< 400 行**。
- **前置依赖**：`WP-04` 已合入。
- **允许改动的文件范围**：
  - `godot/ui/runtime/**`（新建：`ui_runtime.gd`, `ui_view.gd`, `ui_builder.gd`, `ui_scrollbar.gd`, `ui_font_cache.gd`, `ui_diagnostics.gd`）
  - `godot/ui/eu4/{eu4_ui_builder.gd,eu4_gui_file.gd,eu4_ui_assets.gd,eu4_bitmap_font.gd,eu4_type.gd}`（重构迁移至 `godot/ui/runtime/` 后移除旧冗余文件）
  - `godot/scenes/country_select/country_select.gd`、`godot/scenes/country_select/country_select.tscn`
  - `godot/scenes/main_menu/main_menu.gd`（切换至新 `UiRuntime` + `UiView` 薄 Binder）
  - `godot/scenes/game/session_topbar.gd`（仅保持兼容新 `UiRuntime`，完整替换留给 WP-06）
- **严禁触碰的文件**：
  - `crates/**`、`apps/**`
  - `godot/ui/eu4/shell/**`
  - `godot/scenes/game/{game.gd,game.tscn,time_controls.*,finance_bar.*,declare_war_dialog.gd,peace_dialog.gd,army_disband_dialog.gd}`、`godot/scenes/info/**`、`godot/scenes/military/**`
- **具体技术实现要点**：
  1. **通用声明式 UI 运行时（`godot/ui/runtime/`）**：
     - `ui_builder.gd`：完整支持全部通用控件类型——`window`、`container_window`、`icon`、`instant_text_box`/`text_box`、`button`、`checkbox`、`edit_box`（含透明背景 + BMFont 基线居中/顶对齐）、`list_box`（含自定义模板实例化 + 绑定 `ui_scrollbar.gd`）、`grid_box`、`overlapping_elements_box`（支持水平/居中自动重叠排布）。
     - 统一命中穿透规则：无底图全屏/透明容器自动 `MOUSE_FILTER_IGNORE`，实体面板/按钮/列表 `MOUSE_FILTER_STOP`（无需业务层手写 `_block_lobby_clicks` 与 `"top"` 特判）。
     - 全部纹理与字体只经 `GameSession.assets`（`AugustusAssetBridge`）获取，彻底删除 `eu4_ui_assets.gd` 的 GDScript DDS 像素循环与 `eu4_bitmap_font.gd` 的 `.fnt` 磁盘读取。
  2. **薄 Binder 协议（`ui_view.gd`）与缺失控件容错**：
     - 提供 `set_text`、`set_visible`、`set_disabled`、`set_sprite_frame`、`bind_button`、`bind_checkbox`、`bind_list`、`bind_overlapping` 等按 `name` 查找的 API。
     - 任何命名控件不存在时**静默降级并记录到去重 `ui_diagnostics.gd`**，绝不抛空指针异常。
     - 预留 `UiRuntime.register_dynamic_overlay(host_window: String, overlay_id: String, scope_provider: Callable)` 钩子接口供 M3 `scripted_gui` 挂载。
  3. **`country_select.gd` 彻底瘦身（1,509 行 → < 400 行）**：
     - 删除磁盘扫描解析 `bookmarks/*.txt` 与 `dlc/*/*.dlc` 的代码，改为调用 `GameSession.assets.get_bookmarks()` 与 `GameSession.assets.get_dlcs()`。
     - 删除 7 处临时 `ASSETS_SCRIPT.new()`、删除手造 `OverlappingElementsBoxType`、删除逐像素 `draw_rect` 的 `BookmarkScrollbar`/`DiplomacyBar`、删除 `_seat_year` 字体读盘补丁与 `_block_lobby_clicks` 的 `"top"` 黑海特判——全部交由 `UiRuntime` 通用语义接管。
     - 仅保留选国业务状态绑定（选中大国展示、书签列表、理念悬停提示、点击 Play 进入对局）。
- **验收标准**：
  1. `godot/scenes/country_select/country_select.gd` 行数 **< 400 行**。
  2. `godot/` 下搜索 `FileAccess`：仅允许出现在设置存储、存读档路径检查与 `game_session.gd` 的 `--debug-dir` 截图协议中，**0 处**读取 EU4 `.txt`/`.dlc`/`.dds`/`.fnt`/`.yml`。
  3. Godot headless 导入全绿；主菜单与选国大厅完整可交互（选国、看外交与国家理念提示、书签/DLC 显示、地图不遮挡黑海北岸点击、点击 Play 正常进入对局），连续切换 20 个国家无内存泄漏或卡顿。

---

### WP-06：对局首批垂直切片薄 Binder 替换（顶栏 / 时钟 / 省份主视图）

- **目标**：在不损失任何一条对局可玩功能的前提下，用 `UiRuntime` + 薄 Binder 替换首批对局核心切片（顶栏、时钟控制、省份主视图），并彻底淘汰 `mock.rs` 假 `"0"` 占位表。
- **前置依赖**：`WP-05` 已合入。
- **允许改动的文件范围**：
  - `crates/augustus-eu4/src/interface/mock.rs`、`crates/augustus-eu4/src/interface/mod.rs`、`crates/augustus-godot/src/asset_bridge.rs`（移除 `mock.rs` 假 `"0"` 导出）
  - `godot/ui/eu4/gui_mock_list.md`（更新或删除过时的假 `"0"` 映射说明）
  - `godot/scenes/game/binders/**`（新建薄 Binder：`topbar_binder.gd`, `speed_controls_binder.gd`, `province_view_binder.gd`）
  - `godot/scenes/game/{game.gd,game.tscn}`（接入 3 个薄 Binder，移除已被替代的过渡 `session_topbar.gd` / `finance_bar.*` / `time_controls.*`）
  - `godot/scenes/info/province_info_panel.{gd,tscn}`（与 `province_view_binder.gd` 协同：保留并无缝复用 `construction_panel`、`military_panel`、`army_organization_panel` 完整操作能力）
- **严禁触碰的文件**：
  - `crates/augustus-core/**`
  - `godot/scenes/game/{declare_war_dialog.gd,peace_dialog.gd,army_disband_dialog.gd}`、`godot/scenes/military/**`、`godot/scenes/save/**`、`godot/scenes/settings/**`（这些过渡期可玩面板保持完整可用，严禁拆除）
  - `godot/ui/eu4/shell/**`
- **具体技术实现要点**：
  1. **顶栏薄 Binder（`topbar_binder.gd`）**：
     - 通过 `UiRuntime` 挂载 `interface/topbar.gui` 的 `topbar` 窗口。
     - 真实绑定 `text_gold`（含悬停显示月税/基础军费/超额军费/净收支/最近结算明细）、`icon_gold` 帧号、`text_manpower`（含悬停显示上限与月恢复）。
     - 彻底移除 `mock.rs` 假 `"0"`；M0 尚未实现的顶栏槽位（ADM/DIP/MIL/稳定/威望/商人等）通过 `UiView` 显式显示 `—` 并附加“M1/M2 待接入”悬停提示（或按布局规则隐藏互斥政体槽位），避免误导玩家。
  2. **时钟控制薄 Binder（`speed_controls_binder.gd`）**：
     - 挂载 EU4 顶栏右侧时钟/倍速控件（并保留空格暂停快捷键），缺失某控件时自动安全降级至最小状态条，保证日期/暂停/1×–8× 始终可操作。
  3. **省份主视图薄 Binder（`province_view_binder.gd`）**：
     - 挂载省份主信息切片（省份名、归属/控制者、发展度、地形/宗教/文化/商品、月税、要塞/占领/围城进度），并与建造/招募/编组/宣战/和谈入口无缝衔接，**确保 WP-01 恢复的所有交互按钮 100% 可达**。
  4. **Mod 容错验证**：验证删除任意一个非关键命名控件（如 `text_merchants` 或某装饰图标）时，三个 Binder 均无报错且核心功能正常运行。
- **验收标准**：
  1. `crates/augustus-eu4/src/interface/mock.rs` 已删除；全仓 0 处 `gui_placeholders` 假 `"0"` 调用。
  2. `cargo fmt/clippy/test` 全绿；Godot headless 导入全绿。
  3. 对局全套 6 类操作（日期/暂停/倍速、财政人力明细、建造、招募/取消、军队编组/行军/撤退/解散、宣战/和谈、存读档）完整通过，相比 WP-01 **零功能回退**。

---

### WP-07：防回归测试护栏（桥接集成测试 + Godot Headless 冒烟 + 架构守卫 + CI 加固）

- **目标**：把 M0 确立的全部架构铁律与可玩闭环固化为自动化 CI 门禁，杜绝未来再次发生类似 `bcabb6b`（拆光对局 UI 而 CI 全绿）或空壳代码蔓延的事故。
- **前置依赖**：`WP-06` 已合入（作为 M0 出口门禁）。
- **允许改动的文件范围**：
  - `crates/augustus-godot/src/**`（补充纯 Rust 可测单元/集成测试，覆盖 `AssetBridge` 缓存、结构化错误格式化、渲染差分逻辑）
  - `apps/augustus-cli/tests/**`（新增无头模拟 + `SaveCodec` v1 存读档确定性一致性集成测试）
  - `godot/tests/headless_smoke.gd`（新建 Godot headless 场景与薄 Binder 容错冒烟测试脚本）
  - `scripts/check_architecture.py`（新建零依赖 Python 架构守卫脚本）
  - `.github/workflows/ci.yml`（接入架构守卫脚本与 Godot headless 冒烟步骤）
- **严禁触碰的文件**：
  - `crates/augustus-core/src/**`（仅读不改业务逻辑）
  - `godot/scenes/**`（若冒烟发现缺陷应回到对应 WP 修复，不在本包绕过测试）
- **具体技术实现要点**：
  1. **架构守卫脚本（`scripts/check_architecture.py`）**：
     - 规则 1：禁止 `godot/ui/eu4/{interface,mounted,government_mechanics}` 等空壳目录死灰复燃；检查 `godot/scenes/` 下不存在未被任何 `.tscn`/`.gd` 引用的孤儿玩法面板脚本。
     - 规则 2：扫描 `godot/**/*.gd`，禁止对 `.dds` / `.fnt` / `bookmarks` / `.dlc` / `default.map` 使用 `FileAccess` 直接解析。
     - 规则 3：扫描 `crates/augustus-core/src/**/*.rs`，禁止出现非注释的中文 `#[error("...")]` 与已禁止的 UI 图标字段。
     - 规则 4：校验 `godot/scenes/country_select/country_select.gd` 行数上限阈值（如 ≤ 450 行）防止再次膨胀。
  2. **Godot Headless 冒烟测试（`godot/tests/headless_smoke.gd`）**：
     - 在无外部 EU4 安装目录的 CI 环境中，基于仓库内夹具 `godot/ui/eu4/shell/` 与各主场景（`launcher.tscn`、`main_menu.tscn`、`country_select.tscn`、`game.tscn`）：
       - 实例化检查所有场景无解析错误、关键交互子节点/Binder 存在；
       - 用缺失关键名称控件的残缺 `.gui` 夹具测试 `UiRuntime` + `UiView`，断言 **0 崩溃且诊断日志正确记录缺失控件名**。
  3. **CI 加固（`.github/workflows/ci.yml`）**：
     - 在 `ubuntu-latest` 与 `windows-latest` 双平台矩阵上追加：
       - `python scripts/check_architecture.py`
       - `"$GODOT_COMMAND" --headless --path godot --script res://tests/headless_smoke.gd`
- **验收标准**：
  1. `cargo build --workspace --locked`、`cargo fmt --all -- --check`、`cargo clippy --workspace --locked -- -D warnings`、`cargo test --workspace --locked` 全绿。
  2. `python scripts/check_architecture.py` 退出码 0；故意制造一条越界规则（如临时新增未引用空壳或 GDScript 读 `.dds`）时能准确拦截报错（验证后还原）。
  3. `godot --headless --path godot --script res://tests/headless_smoke.gd` 在双平台退出码 0。
  4. M0 全部量化验收标准（见 [ROADMAP.md](./ROADMAP.md) M0 节）100% 达成。
