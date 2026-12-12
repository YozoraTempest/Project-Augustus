# 参与贡献 · Project Augustus

欢迎参与 Project Augustus 开发。本文档面向人类协作者与 AI 开发 Worker，约定仓库边界、分支流程、本地门禁与 UI/Binder 编写红线；完整设计请查阅 `docs/` 目录。

## 1. 仓库结构与核心文档

| 目录 | 职责边界 |
| --- | --- |
| `crates/augustus-engine` | 零 EU4/Godot 依赖的通用引擎原语：纯 Rust 线程安全 ZIP VFS（`ContentStack` / `ContentLayer` / `ZipLayer`）、引擎无关 UI IR（`UiDocument` / `UiNode` / `UiOverlayPatch`）、基础时钟与历法、通用 `DirtyBits`、`SaveCodecError` 与 `ModuleDescriptor`。 |
| `crates/augustus-core` | 大战略模拟核心：单一真相源 `World`、32 节点日结计划、12 位域 `DirtyDomains`、统一 `Command`（62 变体）/ `CommandError`、脚本核（`TriBool` / `EffectStmt` / 独立 `RandomStream`）、`SaveCodec` v5、锁步核心（`PROTOCOL_VERSION=6` / `RULES_VERSION=4`）与 `debug::protocol`。 |
| `crates/augustus-eu4` | EU4 游戏内容与适配层：适配 `augustus-engine::vfs`、`.mod` 依赖解析与只读 `launcher-v2.sqlite` Playset、地图/历史/战争/规则/书签/DLC 加载、声明式 `defines.lua` 求值器与 Clausewitz 脚本编译器、`LocalisationCatalog`、DDS/FNT 解码、`.gui`/`.gfx`/FX 源解析与 `augustus/ui_overlays/*.json` 补丁加载（0 行 `.gdshader`）。 |
| `crates/augustus-godot` | 薄 GDExtension 桥接层：暴露 `AugustusSession`、`AugustusMapRenderer`、`AugustusAssetBridge`，负责有界读模型投影（含 `session/script_views.rs`）、Mod 栈与 DLC 兵模桥接（`mod_stack.rs` / `soldier_dlc.rs`）、`DIRTY_SCRIPT`、FX `.gdshader` 发射（`src/fx/`）与资源缓存。 |
| `apps/augustus-cli` | 无头 CLI 与调试工具（workspace 默认构建成员）：`map` / `ui`（`inspect` / `window`）/ `headless-sim`（支持 `--start-date` / `--bookmark` / `--no-scripts` / `--mod` / `--overlays`）、`augustus-lockstep` TCP 双端入口与 `mcp` 13 工具调试服务（不依赖进程内 Godot）。 |
| `examples/sample-module` | 最小非 EU4 示例模块（仅依赖 `augustus-engine`），用于验证引擎独立性、VFS 与存档往返。 |
| `godot/` | Godot 表现层：单轨声明式 UI 运行时（`godot/ui/runtime/`，含 `ui_scripted_overlay.gd`）、按逻辑 `name` 绑定的薄 Binder（`godot/scenes/game/binders/`，含 `eu4_decisions_view.gd` / `eu4_event_window.gd`）、启动器 Mod 管理器（`mod_manager_dialog.gd`）、2D/3D 地图与局内调试壳。 |

核心规范文档：

- [GUI 布局最高准则（AGENTS.md）](AGENTS.md)：原版 `.gui`/`.gfx` 布局读取、备用界面与控件跟随验证硬约束。
- [架构规范（docs/ARCHITECTURE.md）](docs/ARCHITECTURE.md)：分层边界、单轨 UI/FX/本地化架构、10 条核心铁律与 12 类自动门禁索引。
- [分阶段路线图（docs/ROADMAP.md）](docs/ROADMAP.md)：M0–M3 已合入能力总览。
- [核心玩法与数值规则口径（docs/GAMEPLAY_RULES.md）](docs/GAMEPLAY_RULES.md)：已合入玩法的数值公式与简化边界。

## 2. 本地开发环境与 EU4 资产边界

### 必需工具

- **Rust 工具链**：安装 `rustup` 后，[`rust-toolchain.toml`](rust-toolchain.toml) 会自动拉取固定版本（`1.97.1`，含 `clippy` 与 `rustfmt`）。
- **Python 3**：用于运行架构守卫脚本 `scripts/check_architecture.py`（建议开启 `PYTHONUTF8=1`）。
- **Godot `4.7.2`**：与 CI 一致，用于本地运行客户端及 headless 导入。

### EU4 资产版权红线

- EU4 游戏本体、DLC 与第三方 Mod 文件仅由开发者**本机只读提供**，不随项目分发。
- **严禁**将任何受版权保护的 EU4 原始文件（纹理、字体、地图、脚本、本地化、音频等）或提取产物提交入库。

## 3. GitHub Flow 分支与协作流程

仓库采用 **GitHub Flow**，`main` 是唯一受保护主干：

- `main` 禁止强推与删除，所有改动必须通过目标为 `main` 的 Pull Request 合入。
- 合并前双平台 CI 必检项 `Check (ubuntu-latest)` 与 `Check (windows-latest)` 必须全部通过。
- PR 合并后 GitHub 自动删除远端特性分支；版本发布由 `v*` Tag 触发。

```bash
git fetch origin --prune
git checkout -b feat/your-topic origin/main   # 或 fix/...、docs/...
# 小步开发、提交并运行本地门禁
git push -u origin feat/your-topic
# 在 GitHub 创建指向 main 的 PR，等待双平台 CI 全绿并评审后合入
```

## 4. 提交 PR 前的本地门禁清单

以下命令与 [`.github/workflows/ci.yml`](.github/workflows/ci.yml) 对齐，请在推送前按改动范围本地验证：

```bash
# 1. 架构守卫（12 类自动化检查）
python scripts/check_architecture.py

# 2. Rust 格式、静态检查和构建（注意 default-members 仅含 augustus-cli，全量需加 --workspace）
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked

# 3. Godot 4.7.2 headless 导入（预先登记 extension_list.cfg 以规避冷启动退出崩溃 godotengine/godot#111645）
mkdir -p godot/.godot
printf '%s\n' 'res://augustus.gdextension' > godot/.godot/extension_list.cfg
godot --headless --path godot --editor --import
```

> **本地启动前刷新导入缓存**：切分支、`git pull` 或合入包含新增 GDScript `class_name` 的改动后，在启动 Godot 实机前需先执行上述 headless 导入刷新 `godot/.godot/global_script_class_cache.cfg`，避免脚本解析失败或黑屏。

CI 通过仅代表构建、静态检查（架构、格式、Clippy）及 Godot 导入通过，不代表行为经过自动化测试验证。**新增、恢复或实质改写任何独立测试行为，都必须由维护者逐条批准。** 纯文档改动至少执行 `python scripts/check_architecture.py` 与 `git diff --check`。

## 5. 架构红线（CI 自动拦截与评审硬约束）

完整 10 条架构铁律与 12 类自动化门禁见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#4-不可突破的架构铁律与自动化门禁索引)。其中以下红线由 [`scripts/check_architecture.py`](scripts/check_architecture.py) 在 CI 中自动拦截：

- **`augustus-engine` 与 `sample-module` 纯净性**：严禁依赖 `augustus-core` / `augustus-eu4` / `augustus-godot` / `godot` / `jomini`，严禁出现 EU4 资源路径、`.gui`/`.gfx`/`.dds`/`.tga`/`.fnt` 扩展名、`GuiDocument`/`EU4_*`、`§` 色码，以及非 `src/ui` 路径的 UI 成员名或非注释 CJK。
- **`augustus-core` 零 UI / EU4 / Godot 污染**：禁止引入面向玩家的中文文案、UI 成员（`tooltip`/`bbcode`/`sprite`/`texture_path`）、EU4 图标/结构字段（`country.rs` 中的 `DiplomaticTie`、`government_reforms`、`icon: String`）或历史兼容位（`save.rs` 中的 `uses_unified_military`）；错误统一使用结构化 `CommandError`。
- **禁止 GDScript 直读 EU4 资产**。仅 `LOCAL_FILE_ACCESS` 登记的 6 个作用域可使用 `FileAccess`。`godot/` 禁用 `ZIPReader`，`augustus-godot` 禁用 `ZipReader`，归档读取统一交给 `augustus-engine::vfs`。
- **`augustus-eu4` 着色器纯净性**：`crates/augustus-eu4/src/` 严禁出现 `.gdshader`/`.gdshaderinc` 或 Godot 着色器语法（`shader_type`、`render_mode`、`uniform sampler2D` 等）；动态 `.gdshader` 发射集中于 `crates/augustus-godot/src/fx/`。
- **禁止恢复退役文件、符号或孤儿脚本**：严禁恢复 [`scripts/check_architecture.py`](scripts/check_architecture.py) `FORBIDDEN_PATHS`（21 条已退役路径）或 `RETIRED_SYMBOLS`（23 个符号与 4 个退役 UID，扫描范围含 `examples/`）；严禁在 `godot/scenes/` 新增未被场景/脚本引用的孤儿玩法脚本。
- **`country_select.gd` 行数红线**：`godot/scenes/country_select/country_select.gd` 不得超过 **450 行**（当前 417 行）。

## 6. UI / Binder 单轨编写铁律

所有游戏内页面统一基于 **Rust 有界读模型 + `poll_simulation()` / `world_committed` + `UiRefreshController` + `UiView` + `UiTooltipManager`** 编写：

1. **单轨刷新与可见性休眠**：禁止在 Binder 缓存可写业务状态或裸连 `world_committed`；一律向 `GameSession.ui_refresh`（`UiRefreshController`）注册逻辑锚点、变更过滤回调与刷新函数，并使用 `AugustusSession.DIRTY_*` 原生常量（严禁手写 `1 << N` 位掩码）。
2. **统一命令派发**：写操作统一走 `GameSession.dispatch_command` 异步下发并消费结构化回执，严禁多层 `signal` 纯透传链。
3. **带稳定 `key` 的增量列表**：动态列表必须使用 `UiView.bind_keyed_list` / `UiListController` 复用控件池，严禁在 `for` 循环体内调用 `.queue_free()` 全量重建。
4. **按逻辑 `name` 容错访问 + 统一 Tooltip**：仅经 `UiView` 按逻辑 `name`（含别名数组）操作控件并静默容忍缺失，严禁写含 `/` 的 `get_node` / `$` 深路径；Tooltip 统一接入 `UiTooltipManager`（`get_tooltip`），复杂文案独立纯函数化。
5. **顶部集中槽位映射 + 唯一本地化与色码链路**：在 Binder 顶部集中声明槽位映射与未实现占位（禁止喂假 `"0"`）；玩家文案一律走 EU4 原版英文词条或项目英文 `.po`/`.yml` 回退，富文本统一由 Rust `compile_rich_text` / `localise_rich_text` + `UiRichText` 解析一次（严禁 GDScript 手工解析 `§` 色码）。

## 7. PR 规范与许可

- **原子化 PR**：一个 PR 只做边界清晰的一件事，不混入无关重构。
- **清晰的 PR 说明**：说明变更背景、改动范围、边界影响与本地验证命令及结果。
- **开源许可**：采用 `GPL-3.0-only`（见 [`LICENSE`](LICENSE)），提交 PR 即确认不包含任何受版权保护的第三方游戏资产。
