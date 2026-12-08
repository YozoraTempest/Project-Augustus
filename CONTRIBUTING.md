# 参与贡献 · Project Augustus

欢迎参与 Project Augustus 开发。本文档面向人类协作者与 AI 开发 Worker，约定仓库边界、分支流程、本地门禁与 M1 阶段防返工规范；更深入的设计背景请查阅 `docs/` 目录下的规范文档。

## 1. 仓库结构与核心文档

| 目录 | 职责边界 |
| --- | --- |
| `crates/augustus-core` | 引擎无关的大战略模拟核心：单一真相源 `World`、确定性时钟与 `RandomStream`、统一 `Command`/`CommandError`、`SaveCodec` 清洁 v1 存档。 |
| `crates/augustus-eu4` | EU4 游戏内容与适配层：`ContentStack` 内容叠加栈、地图/历史/规则/书签/DLC 加载、统一本地化与 DDS/FNT 解码、EU4 `.gui`/`.gfx` 适配器。 |
| `crates/augustus-godot` | 薄 GDExtension 桥接层：暴露 `AugustusSession`、`AugustusMapRenderer`、`AugustusAssetBridge`，仅负责类型转换、快照投影与资源缓存。 |
| `apps/augustus-cli` | 无头 CLI 与调试工具：离线地图/UI 检查、无头推演、存档验证与 `mcp` 调试服务（不依赖 Godot）。 |
| `godot/` | Godot 表现层：通用声明式 UI 运行时（`godot/ui/runtime/`）、按控件 `name` 绑定的薄业务 Binder、2D/3D 地图视图与无头冒烟测试。 |

核心规范文档：

- [架构规范（docs/ARCHITECTURE.md）](docs/ARCHITECTURE.md)：分层边界、Crate 依赖禁令、核心接口草案与 8 条架构铁律。
- [分阶段路线图（docs/ROADMAP.md）](docs/ROADMAP.md)：M0–M3 阶段目标、交付件、验收标准与 Non-Goals。
- [响应式声明式 UI RFC（docs/RFC_REACTIVE_UI.md）](docs/RFC_REACTIVE_UI.md)：通用 `UiNode` IR、增量列表、跨 FFI 响应式订阅与 M1 防返工铁律。

## 2. 本地开发环境与 EU4 资产边界

### 必需工具

- **Rust 工具链**：安装 `rustup` 后，仓库根目录的 [`rust-toolchain.toml`](rust-toolchain.toml) 会自动拉取固定版本（当前为 `1.97.1`，附带 `clippy` 与 `rustfmt` 组件）。
- **Python 3**：用于运行架构守卫脚本 `scripts/check_architecture.py`（建议开启 `PYTHONUTF8=1`）。
- **Godot `4.7.2`**：与 CI 一致，用于本地运行客户端及 headless 导入与冒烟测试。

### EU4 资产版权红线

- EU4 游戏本体、DLC 与第三方 Mod 文件仅由开发者**本机只读提供**，不随项目分发。
- **严禁**将任何受版权保护的 EU4 原始文件（纹理、字体、地图、脚本、本地化、音频等）或提取产物提交入库。

## 3. GitHub Flow 分支与协作流程

仓库采用 **GitHub Flow**，`main` 是唯一受保护主干：

- `main` 禁止强推与删除，所有改动必须通过目标为 `main` 的 Pull Request 合入。
- 合并前双平台 CI 必检项 `Check (ubuntu-latest)` 与 `Check (windows-latest)` 必须全部通过。
- PR 合并后，GitHub 自动删除远端特性分支。
- 版本发布由 `v*` Tag 触发。

### 日常开发步骤

```bash
git fetch origin --prune
git checkout -b feat/your-topic origin/main   # 或 fix/...、docs/...
# 小步开发、提交并运行本地门禁
git push -u origin feat/your-topic
# 在 GitHub 创建指向 main 的 PR，等待双平台 CI 全绿并完成评审后合入
```

### 早期 `develop` 协作者一次性切换命令

若本地仓库仍停留在旧的 `develop` 分支，执行一次以下三行命令切换到 `main`：

```bash
git fetch origin --prune
git branch -m develop main
git branch -u origin/main main
```

## 4. 提交 PR 前的本地门禁清单

以下命令与 [`.github/workflows/ci.yml`](.github/workflows/ci.yml) 保持 100% 对齐，请在推送前按改动范围本地验证：

```bash
# 1. 架构守卫
python scripts/check_architecture.py

# 2. Rust 格式、静态检查、构建与单测
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
cargo test --workspace --locked

# 3. Godot 4.7.2 headless 导入与冒烟测试（将 godot 替换为本机 4.7.2 控制台可执行文件）
# 注：预先登记 extension_list.cfg 以规避 Godot 4.7 冷启动 headless 导入退出崩溃（godotengine/godot#111645）
mkdir -p godot/.godot
printf '%s\n' 'res://augustus.gdextension' > godot/.godot/extension_list.cfg
godot --headless --path godot --editor --import
godot --headless --path godot --script res://tests/headless_smoke.gd
```

> **本地启动前刷新导入缓存**：切分支、`git pull` 或合入包含新增 GDScript `class_name`（如 `UiFlagCache`、`CountrySelectPresentation`）的改动后，在本地启动 Godot 实机前需先在仓库根目录执行无头导入以刷新 `godot/.godot/global_script_class_cache.cfg`，避免选国等场景脚本解析失败或黑屏：
>
> - 通用：`godot --headless --path godot --editor --import`
> - Windows（仓库同级 `tool` 目录）：`..\tool\Godot_v4.7.2-stable_win64_console.exe --headless --path godot --editor --import`

纯文档改动至少执行 `python scripts/check_architecture.py` 与 `git diff --check`。

## 5. 架构红线（CI 自动拦截与评审硬约束）

除下述硬规则外，完整 8 条架构铁律见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#4-不可突破的架构铁律与-code-review-checklist)。其中以下项目会由 [`scripts/check_architecture.py`](scripts/check_architecture.py) 在 CI 中自动拦截或由评审直接打回：

- **`augustus-core` 零 UI / EU4 / Godot 污染**：禁止引入面向玩家的中文文案、EU4 路径/图标字段（如 `country.rs` 中的 `DiplomaticTie`、`government_reforms`、`icon: String`）或历史兼容位（`save.rs` 中的 `uses_unified_military`）；错误统一用结构化 `CommandError`。
- **禁止 GDScript 直读 EU4 资产**：除白名单 `godot/autoload/game_session.gd` 与 `godot/scenes/launcher/eu4_install.gd` 外，`godot/` 下禁止用 `FileAccess` 直接读取 `.dds`/`.fnt`/`.dlc`/`.yml`/`default.map`/`bookmarks`/`.txt` 等 EU4 资产，统一经 `AugustusAssetBridge`（底层走 `ContentStack`）获取。
- **禁止恢复退役文件、符号或铺设空壳面板**：严禁恢复已退役实现（如 `eu4_gui_file.gd`、`eu4_ui_builder.gd`、`crates/augustus-eu4/src/interface/mock.rs`、`crates/augustus-eu4/src/world/localisation.rs`、`crates/augustus-godot/src/map_session.rs`）或已退役符号（`AugustusMap`、`gui_placeholders`）；严禁重新引入已清理目录（`godot/ui/eu4/{interface,mounted,government_mechanics}`、`godot/ui/eu4/eu4_ui_preview.*`、`godot/scenes/new_game`）及未被场景引用的孤儿玩法脚本。
- **`country_select.gd` 行数红线**：`godot/scenes/country_select/country_select.gd` 不得超过 **450 行**，通用布局与控件语义必须沉淀到 `godot/ui/runtime/`。
- **垂直切片与 `SaveCodec` 确定性**：新增面板必须对应真实核心状态与命令，严禁拆断现有对局可玩闭环；新增核心模拟状态必须同步纳入 `SavedGame` 与 `SaveCodec` 往返测试，并保持 `BTreeMap`、定点 `Decimal` 与确定性 `RandomStream` 约束。

## 6. M1 阶段 UI / Binder 编写 5 条防返工铁律

为保证 M1 内政经济 UI 在 M1.5 切入响应式运行时只需删胶水、不推倒重写，编写 Binder 须遵守以下 5 条铁律（完整细则见 [RFC §7.2](docs/RFC_REACTIVE_UI.md#72-m1-阶段-ui--binder-编写防返工铁律可直接派发给-m1-codex-worker)）：

1. **无本地可写状态 + 可见性短路**：严禁在 Binder 缓存可写业务状态；`_refresh()` 首行必须 `if not is_visible_in_tree(): return`，仅消费扁平只读快照。
2. **统一命令派发**：写操作统一走 `GameSession.dispatch_command`，严禁编写多层 `signal` 纯透传链。
3. **带稳定 `key` 的增量列表**：动态列表必须带稳定 `key` 调用 `view.bind_keyed_list`，严禁手写 `for child: queue_free()` 全量重建。
4. **按逻辑 `name` 容错访问 + 纯函数 Tooltip**：仅经 `UiView` 按逻辑 `name`（含别名数组）操作控件并静默容忍缺失；复杂 Tooltip 抽为独立纯函数。
5. **顶部集中槽位映射 + 零重复解析**：在 Binder 顶部集中声明槽位映射与 `UNBOUND_SLOTS`（未实现项显式占位，禁止喂假 `"0"`）；严禁新增 GDScript `§` 色码解析器或 EU4 磁盘直读。

## 7. PR 规范与许可

- **原子化 PR**：一个 PR 只做一件边界清晰的事项，避免把无关重构与功能改动混在一起。
- **清晰的 PR 说明**：说明变更背景、改动范围、架构/边界影响与本地自测结果（附运行的检查命令与结果）。
- **开源许可**：本项目采用 `GPL-3.0-only`（见 [`LICENSE`](LICENSE)）。提交 Pull Request 即表示你同意以相同许可发布你的贡献，并确认不包含任何第三方受版权保护的游戏资产。
