# 参与贡献 · Project Augustus

欢迎参与 Project Augustus 开发。本文档面向人类协作者与 AI 开发 Worker，约定仓库边界、分支流程、本地门禁与 UI/Binder 编写红线；完整设计请查阅 `docs/` 目录。

## 1. 仓库结构与核心文档

| 目录 | 职责边界 |
| --- | --- |
| `crates/augustus-engine` | 零 EU4/Godot 依赖的通用引擎原语：纯 Rust VFS、引擎无关 UI IR、基础时钟历法、通用脏位与并发计算原语。 |
| `crates/augustus-core` | 大战略模拟核心：单一真相源 `World`、确定性日结、统一命令与错误、政府改革与政府机制声明/运行态（私有资源台账、月结、交互事务、动态修正与支持性缺口）、信仰资源声明/运行态（四资源余额与焦点、月结、脚本与改教生命周期、严格校验）、国家政策声明类型与私有运行态（容量/免费池/月费、`SetPolicy`、月首续费与早停、真实收益、严格校验）、脚本核、多席视野与存档编解码。 |
| `crates/augustus-net` | 纯 `std::net`（零 `tokio`/`async-std`）服务端权威 TCP 传输层与同步 `rustls` 公网中继：二进制增量同步、慢客合批、断线热重连、按需查询 RPC 及直连/`relay://`/`relays://` 房间码配对与 TLS；含政策私有整行 `Record`、事件 60 与全政策 ID 字典。 |
| `crates/augustus-eu4` | EU4 游戏内容与适配层：Mod/Playset 拓扑加载、地图/历史/规则/书签/DLC、政府改革与政府机制声明装配（含支持性检查与生成修正键收口）、信仰资源声明装配（宗教组/宗教开关、热忱焦点、静态收入与被动段、数值参数、候补目录审计）、国家政策声明装配（`common/policies` 声明/覆盖/双门/支持性/槽位来源/事件引用与 `defines.lua` 六项参数）、历史初始修正与开局信仰事实回放、脚本编译、`defines.lua`、UI/FX 源解析与音视频/舰船资产适配（0 行 `.gdshader`）。 |
| `crates/augustus-godot` | 薄 GDExtension 桥接层：提供会话、地图与资产三大桥接实例，负责有界读模型（含政府改革总览/摘要）、`QueryCache`（含政府机制、信仰资源与政策查询失效域及过期/旧修订/异席/重置回复丢弃）、Mod/DLC 桥接、动态 `.gdshader` 发射与资源缓存。 |
| `apps/augustus-cli` | 无头 CLI 与调试工具（workspace 默认构建成员）：地图/UI 检查、脚本审计、多年无头推演与 MCP 调试服务（不依赖进程内 Godot 与 `augustus-net`；13 工具描述含政府机制、信仰资源与政策查询/合法动作/执行校验；同进程读档按会话内容栈重建不可变开局内容基准）。 |
| `apps/augustus-server` | 独立零 `tokio` / 零 `rmcp` 无头专用服务端：`serve` 房间托管（直连或 `--relay` 中继、定期干净 v15 自动存档）、`relay` 独立明文/TLS 中继与 `probe` 联机验收探针（V2 含政府机制、信仰资源与政策隐私，V3 含机制、信仰与政策带宽子项）。 |
| `examples/sample-module` | 最小非 EU4 示例模块（仅依赖 `augustus-engine`），用于验证引擎独立性、VFS 与存档往返。 |
| `tests/fixtures/` | 100% 原创共享测试夹具（位于 `godot/` 导入树之外，不含 EU4 版权资产）：纯模拟微世界 `mini_eu4/` 与离线原创正弦音频 `audio/`。 |
| `godot/` | Godot 表现层：单轨声明式 UI 运行时、按逻辑 `name` 绑定的薄 Binder、启动器 Mod 管理器、2D/3D 地图与局内调试壳。 |

核心模块速查（政府机制、信仰资源与国家政策相关）：

| 模块 | 职责 |
| --- | --- |
| `crates/augustus-core/src/government/mechanics.rs` | 机制声明类型（资源、交互、修正窗口、端点）、支持性缺口分类与纯读支持性检查；不保存国家运行态。 |
| `crates/augustus-core/src/world/mechanics.rs` | 私有台账 `GovernmentMechanicState`/`PowerBalance` 与严格校验、月结定点/余数/冻结/端点、脚本读写、交互报价与事务、动态修正窗口与继任重置。 |
| `crates/augustus-eu4/src/script/government_mechanics.rs` | `common/government_mechanics` 声明解析、生成修正键收口与装配诊断。 |
| `crates/augustus-core/src/religion/resources.rs` | 信仰资源声明类型（四资源开关、宗教组/特征、热忱焦点、数值参数、静态收入/被动段、支持性缺口、候补目录审计报告）与支持面聚合；不保存国家运行态。 |
| `crates/augustus-core/src/world/faith.rs` | 私有 `FaithResourceState`（修订号、可选余额、活跃焦点集合）与严格校验、月结与条件收入/年率前缀舍入、被动修正、焦点报价与提交、继任/改教/失地清理、开局历史回放。 |
| `crates/augustus-eu4/src/script/faith_resources.rs` | `common/religions`、`common/fervor`、`common/static_modifiers` 信仰段与 `defines.lua` 参数解析、脚本引用链接、支持性诊断与 8 类候补目录结构审计。 |
| `crates/augustus-core/src/policy.rs` | 政策声明类型（六项静态参数、支持性缺口与三个支持状态、类别）、纯三值双门求值、`PolicyState`/`ActivePolicy`/`PolicyExpectation`/`PolicyQuote`/`PolicyCapacity`/`PolicyBudget` 与稳定 `PolicyBlock` 错误码；不保存世界运行态。 |
| `crates/augustus-core/src/world/policies.rs` | 私有 `Country.policies` 的容量/免费池/总限与严格校验、`SetPolicy` 启停扣费与事件、`105 TimedModifiers` 月首续费/余额不足早停、失格/容量缩减/失地清理、八键真实修正收集与脏域标记。 |
| `crates/augustus-eu4/src/script/policies.rs` | `common/policies` 声明解析与同 ID 整份覆盖、`defines.lua` 六项参数读取、修正键映射/消费域判定、双理念门与事件引用审计、槽位来源目录审计、AI 权重缺口记录与理念组规则链接。 |
| `crates/augustus-core/src/query/{government,faith,policies}.rs`、`crates/augustus-core/src/query.rs` 与 `crates/augustus-godot/src/session/query_cache.rs` | `GovernmentMechanics`/`FaithResources`/`Policies` 只读查询与轻量摘要（仅当前玩家本国，观察焦点只读），以及 `QueryCache` 私有失效域与过期/旧修订/异席/切席/重置回复丢弃。 |
| `crates/augustus-core/src/debug/protocol/{command_args,legal,state_reports}.rs` 与 `apps/augustus-cli/src/mcp.rs` | 调试/MCP 的 `query_state`、`legal_actions`、`use_government_interaction`、`set_fervor_focus` 与 `set_policy` 参数校验与描述；`modifiers` 对非本人视角重投影私有来源（含 `Policy`）。 |
| `crates/augustus-core/src/world/sync.rs`、`crates/augustus-net/src/v4/{codec,coalesce,wire}.rs` | `CountryOwnPatch` bit 4/5/6 私有整行（政府机制、信仰资源、国家政策）、紧凑 `Record`、事件 58/59/60、字典宗教/焦点/政策名与合批/隐私/握手版本校验。 |
| `crates/augustus-core/src/world/combat.rs` 与 `apps/augustus-cli/src/debug.rs` | 存档旧士气上界（内容基础士气 ×10 余量、封顶 `UNSET_MORALE-1`，保留 `legacy_morale` 语义）与 CLI 同进程读档的不可变开局内容基准（每次重建真实内容约 1.7–1.8 秒）。 |

核心规范文档：

- [AI 协作与开发最高准则（AGENTS.md）](AGENTS.md)：协作与开发底线、测试硬约束与按任务文档路由。
- [测试规范（docs/测试规范.md）](docs/测试规范.md)：五层测试体系、准入矩阵、命名规范与防无效测试反模式。
- [架构规范（docs/ARCHITECTURE.md）](docs/ARCHITECTURE.md)：分层边界、单轨 UI/FX/本地化架构、10 条核心铁律与 13 类自动门禁索引。
- [开发路线图（docs/ROADMAP.md）](docs/ROADMAP.md)：演进与当前已合入能力总览。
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
- PR 合并前必须通过 `CI Gate`，由它统一汇总变更检测、快检和双平台检查结果。
- PR 合并后 GitHub 自动删除远端特性分支；版本发布由 `v*` Tag 触发。

```bash
git fetch origin --prune
git checkout -b feat/your-topic origin/main   # 或 fix/...、docs/...
# 小步开发、提交并运行本地门禁
git push -u origin feat/your-topic
# 在 GitHub 创建指向 main 的 PR，通过 CI Gate 和评审后合入
```

## 4. 提交 PR 前的本地门禁与四层测试基线

### 4.1 公共 CI 门禁（与 `.github/workflows/ci.yml` 对齐）

PR 创建、更新、重新打开及合入 `main` 时，`Detect Changes` 先识别改动范围。涉及代码时，`Lint & Guard` 快检与 `Check (ubuntu-latest)`、`Check (windows-latest)` 并行执行，三项全部通过后 `CI Gate` 才会通过。纯文档改动自动跳过快检和双平台构建与测试。

```bash
# 1. Lint & Guard：架构守卫与格式检查
python scripts/check_architecture.py
cargo fmt --all -- --check

# 2. 双平台 Check：Rust 工作区构建、Clippy 与公开契约测试（注意 default-members 仅含 augustus-cli，全量需加 --workspace）
cargo build --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p augustus-sample-module --bin augustus-sample

# 3. Godot 4.7.2 无头五项校验（需先完成上面 cargo build，隔离临时用户目录，180s 超时）
python scripts/godot_ci_check.py --godot "<GODOT_4_7_2_EXECUTABLE>"
```

说明：
- **`cargo test --workspace --locked`（400 项公开契约测试通过，另有 11 项需本机 EU4 运行时的用例默认忽略，共 411 项）**：`augustus-engine` 10 项（VFS 5、时间 3、存档 2，含封套原子写与受支持版本迁移机制）+ `augustus-eu4` 76 项通过（书签解析 3、音乐目录 2、改革窗 GUI 适配 2、脚本与规则解析 64（含政策声明/双门/覆盖/支持面/槽位来源/事件引用/语义指纹，以及信仰声明/装配/支持性/触发器与效果/事件审计）、固定收入修正键解析 3（含政策 8 个槽位/免费键）、开局历史与存档迁移 4；另有 11 项本机 EU4 实机用例默认忽略）+ `augustus-core` 215 项（库内 10：政策声明与修正消费 5、信仰资源种类/支持性 2、脚本缓存失效 2（含政策修订失效）、机制台账严格性 1；集成测试 205：时代与灾难 5、殖民领独立战争与外交吞并 7、阶级贸易文化 4、政府改革 47、信仰资源 37、国家政策 31、神罗教廷与宗教改革 7、存档迁移/版本拒收/非法状态拒收 35、脚本 32，覆盖 `v1..v15` 迁移链、14→15 政策迁移与严格校验）+ `augustus-godot` 7 项（`QueryCache` 私有失效域与过期/旧修订/旧 tick/旧 epoch 回复丢弃 6，含政策查询失效域；错误文案渲染 1）+ `mini_eu4` CLI 33 项（加载与单字段覆盖、跨月续跑对拍、双开局确定性、`legal_actions` 招兵对拍、政府月度进度/总览/报价/AI/机制、信仰与政策查询/报价/合法动作/执行解码/私有来源重投影/坏静态配置阻断、同进程动态殖民领后 reload 与政府/机制/信仰/政策四条真实 MCP 进程闭环）+ `augustus-net` 30 项（中继传输 1：明文与 TLS 多客端命令及断线恢复；慢客合批、换席 Resume 与政府机制/信仰/政策整行覆盖 11；codec/事件/版本握手 18，含机制/信仰/政策 `Record` 边界、own bit 4/5/6、事件 58/59/60、字典全信仰/政策名与旧协议组合拒绝）+ `mini_eu4` 进程内房间权限/双席位视野与隐私 29 项（含 `LimitedLedger`、动态殖民领、吞并进度遮挡、政府公开/私有字段与履历隐私、政府机制/信仰/政策查询与基线/增量隐私、事件 58/59/60 作用域、观察焦点只读、受限 modifiers 私有来源重投影与旧协议版本握手拒绝）。

  当前版本常量为存档 v15（`SAVE_SCHEMA_VERSION = 15`、`POLICY_SCHEMA_VERSION = 15`）、锁步协议 15、规则 14、TCP 协议 4 与 RNG 1。`v1..v14` 旧档经 `14→15` 迁移为每国补入规范空政策状态（`revision = 0`、`active = {}`）并标记 `legacy_policies`；旧档 JSON 若在迁移前已带 `policies` 字段（含 `null`）则解码阶段直接拒绝，旧档须完成读档恢复与重新捕获后方可再编码。旧档不重放开局历史，读档后政策行保持空壳；既有的 11→12 政府重建、12→13 机制空台账与 13→14 规范空信仰状态语义保持不变。v15 新档严格校验活跃政策属于已知且可执行声明、国家可游玩、双理念门当前确定通过、启用日不晚于存档日、每系槽位与总上限不超限、修订号与启用日合法，非法状态返回 `save.invalid_policies` 并整体拒绝载入（`save.invalid_government`/`save.invalid_mechanics`/`save.invalid_faith` 继续分别负责政府、机制与信仰状态）。读档校验同时接受实时可保留的旧士气（以当前上限与内容基础士气 ×10 余量、封顶 `UNSET_MORALE-1` 的较大者为界，保留 `legacy_morale` 的旧档钳制语义，仍拒绝坏类型、负值与超界值）。
- **`scripts/godot_ci_check.py`**（严判退出码、180s 超时、错误/泄漏日志及唯一完成标记，预先写入 `extension_list.cfg` 规避冷启动退出崩溃 `godotengine/godot#111645`）顺序执行 5 项校验：
  1. `import`（headless 导入刷新）
  2. `load check`（加载全部受版控生产 `.gd` 与 5 个核心 `.tscn`）
  3. `audio check`（使用 `tests/fixtures/audio/` 16 KiB 原创 `.ogg` 与 `AudioEffectCapture` 校验能量/静音/回退）
  4. `session check`（基于 `tests/fixtures/mini_eu4/` 校验单进程开局、决议、存读档回退闭环）
  5. `ui mechanics check`（校验 `interface/matchmaking.gui` `Baseline1080`+`origo`+缩放+`Viewport.push_input`、原创 TGA `normal` 纹理热区、`bitmapfont` 非白默认色传播与撤销、动态模板挂载与换槽、顶层窗口就地停靠与静态控件搬移拦截）

> **本地启动前刷新导入缓存**：切分支、`git pull` 或合入包含新增 GDScript `class_name` 的改动后，在启动 Godot 实机前需先执行 `godot --headless --path godot --editor --import`（或跑一遍 `godot_ci_check.py`）刷新 `godot/.godot/global_script_class_cache.cfg`，避免脚本解析失败或黑屏。

### 4.2 原创共享测试夹具与本机 EU4 实资产护栏

- **原创共享夹具（位于 `godot/` 导入树之外，100% 原创无 EU4 版权资产）**：
  - `tests/fixtures/mini_eu4/`（~38 KB）：2 国 `FRA`/`ENG`、6 陆地省带左右环接与双方腹地盲区、2 书签，仅纯模拟数据（不塞假菜单 `.gui`）。
  - `tests/fixtures/audio/`（~16 KiB）：3 段 FFmpeg 离线原创 1.2s 单声道正弦 `.ogg`（CI 无需 FFmpeg）。
- **受信任本机 EU4 实资产护栏（仅供本机运行，绝不进公共 CI）**：
  ```bash
  # 快速护栏（约 30–40s，高风险 PR 合入前推荐）：冷启动进 FRA HUD 恢复暂停后直退（防止单机退出崩溃与泄漏回归）+ 原版/Mod 书签与音频抽检
  python scripts/verify_real_eu4.py --mode quick --game-dir "<EU4_DIR>" --godot "<GODOT_4_7_2_EXECUTABLE>"

  # 完整护栏（约 15–20 分钟，发版前必跑）：额外执行 release augustus-server probe --case all（4 项 JSON 全绿、V2 隐私审计含动态国家/吞并、政府机制/信仰资源/国家政策隐私且 leaks == 0、V3 机制/信仰/政策带宽子项、V5 恢复判定；整套 probe 实测约 14 分钟，V3 耗时随机器负载波动，V1 慢客 60 秒截止与 3% 差异阈值未放宽，共享机高负载下可能逼近截止；护栏脚本的 probe 子进程 900 秒超时在实测中余量有限，应避免与长时推演并发运行）与 headless-sim 365 天存读档对拍
  python scripts/verify_real_eu4.py --mode full --game-dir "<EU4_DIR>" --godot "<GODOT_4_7_2_EXECUTABLE>"
  ```
  脚本只读传入游戏目录，隔离临时用户目录与 Godot 副本，支持 `--mods "目录一,目录二"` 与 `--skip-build`；缺少有效游戏目录时打印 `SKIPPED / NOT RUN` 并以退出码 `2` 退出。

### 4.3 测试治理纪律

完整规范、准入矩阵、命名规则与防无效测试反模式详见 [**测试规范（docs/测试规范.md）**](docs/测试规范.md)，提交前须遵守以下核心纪律：

- **随改动配契约测试**：修复 Bug、修改核心模拟、解析或协议边界、存档迁移、联机隐私或引擎通用机制（VFS、通用 UI 与音频运行时）时，建议随改动配套符合准入矩阵的高价值对外契约测试。优先扩充既有场景，必要时按目录与命名规范新增用例。纯具体 EU4 面板布局调整、纯文档或工程配置改动、没有新增可测契约的小修可在 PR 中说明理由，不必新增测试。禁止为凑数编写低价值用例。
- **逐条说明用途**：新增、恢复或改写的测试须在 PR 中逐条写明用途（验证哪条对外契约、防止什么真实回归）与故障注入红灯结果，由评审按《测试规范》第 9 章的 6 问把关。
- **接口即测试面与零生产污染**：只测对外公开契约与可观测状态，禁止穿透私有实现、在生产代码加测试跳过分支、引入 GUT/GdUnit4/`mockall` 或编写逐 EU4 面板坐标/文案回归。
- **纯文档改动**：即使 CI 自动跳过构建与测试，本地仍须执行 `python scripts/check_architecture.py` 与 `git diff --check`。`tests/` 下的 Markdown 文件仍触发完整 CI。

## 5. 架构红线（CI 自动拦截与评审硬约束）

完整 10 条架构铁律与 13 类自动化门禁见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#4-不可突破的架构铁律与自动化门禁索引)。其中以下红线由 [`scripts/check_architecture.py`](scripts/check_architecture.py) 在 CI 中自动拦截：

- **`augustus-engine` 与 `sample-module` 纯净性**：严禁依赖 `augustus-core` / `augustus-eu4` / `augustus-godot` / `godot` / `jomini`，严禁出现 EU4 资源路径、`.gui`/`.gfx`/`.dds`/`.tga`/`.fnt` 扩展名、`GuiDocument`/`EU4_*`、`§` 色码，以及非 `src/ui` 路径的 UI 成员名或非注释 CJK。
- **`augustus-core` 零 UI / EU4 / Godot 污染**：禁止引入面向玩家的中文文案、UI 成员（`tooltip`/`bbcode`/`sprite`/`texture_path`）、EU4 图标/结构字段（`country.rs` 中的 `DiplomaticTie`、`government_reforms`、`icon: String`）或历史兼容位（`save.rs` 中的 `uses_unified_military`）；错误统一使用结构化 `CommandError`。
- **禁止 GDScript 直读 EU4 资产**。仅 `LOCAL_FILE_ACCESS` 登记的 6 个作用域可使用 `FileAccess`。`godot/` 禁用 `ZIPReader`，`augustus-godot` 禁用 `ZipReader`，归档读取统一交给 `augustus-engine::vfs`。
- **`augustus-eu4` 着色器纯净性**：`crates/augustus-eu4/src/` 严禁出现 `.gdshader`/`.gdshaderinc` 或 Godot 着色器语法（`shader_type`、`render_mode`、`uniform sampler2D` 等）；动态 `.gdshader` 发射集中于 `crates/augustus-godot/src/fx/`。
- **禁止恢复退役文件、符号或孤儿脚本**：严禁恢复 [`scripts/check_architecture.py`](scripts/check_architecture.py) `FORBIDDEN_PATHS`（21 条已退役路径）或 `RETIRED_SYMBOLS`（23 个符号与 4 个退役 UID，扫描范围含 `examples/`）；严禁在 `godot/scenes/` 新增未被场景/脚本引用的孤儿玩法脚本。
- **场景节点树**：`godot/scenes/` 中的 `reparent()` 与 `remove_child()`（含隐式 `self` 调用）按文件、函数和方法冻结现有 9 个文件的 11 处调用，未登记或超出次数即拦截。动态内容使用 `mount_template` 或 `UiListController`。
- **`country_select.gd` 行数红线**：`godot/scenes/country_select/country_select.gd` 不得超过 **450 行**（当前 420 行）。

## 6. UI / Binder 单轨编写铁律

所有游戏内页面统一基于 **Rust 有界读模型 + `poll_simulation()` / `world_committed` + `UiRefreshController` + `UiView` + `UiTooltipManager`** 编写：

1. **单轨刷新与可见性休眠**：禁止在 Binder 缓存可写业务状态或裸连 `world_committed`；一律向 `GameSession.ui_refresh`（`UiRefreshController`）注册逻辑锚点、变更过滤回调与刷新函数，并使用 `AugustusSession.DIRTY_*` 原生常量（严禁手写 `1 << N` 位掩码）。
2. **统一命令派发**：写操作统一走 `GameSession.dispatch_command` 异步下发并消费结构化回执，严禁多层 `signal` 纯透传链。
3. **带稳定 `key` 的增量列表**：动态列表必须使用 `UiView.bind_keyed_list` / `UiListController` 复用控件池，严禁在 `for` 循环体内调用 `.queue_free()` 全量重建。
4. **按逻辑 `name` 容错访问 + 统一 Tooltip**：仅经 `UiView` 按逻辑 `name`（含别名数组）操作控件并静默容忍缺失，严禁写含 `/` 的 `get_node` / `$` 深路径；Tooltip 统一接入 `UiTooltipManager`（`get_tooltip`），复杂文案独立纯函数化。
5. **顶部集中槽位映射 + 唯一本地化与色码链路**：在 Binder 顶部集中声明槽位映射与未实现占位（禁止喂假 `"0"`）；玩家文案一律走 EU4 原版英文词条或项目英文 `.po`/`.yml` 回退，富文本统一由 Rust `compile_rich_text` / `localise_rich_text` + `UiRichText` 解析一次（严禁 GDScript 手工解析 `§` 色码）。
6. **原版布局与运行时限制**：`move_template` 仅允许移动已挂载的动态模板实例，`place_template` 仅允许动态模板实例或顶层根窗口在自身运行时内就地停靠。两者均拒绝搬移原版 `.gui` 静态子控件。需求与生效的原版 `.gui` 父子层级、显示条件或槽位归属冲突时，必须立即停工上报维护者确认，禁止私改父节点、隐藏无关控件借位或用外置补丁强加入口。

## 7. PR 规范与许可

- **原子化 PR**：一个 PR 只做边界清晰的一件事，不混入无关重构。
- **清晰的 PR 说明**：按改动类型选择 [.github/PULL_REQUEST_TEMPLATE/](.github/PULL_REQUEST_TEMPLATE/) 下的专项模板（核心玩法 `core_gameplay.md`、界面渲染 `ui_render.md`、缺陷修复 `bugfix.md`、文档配置 `docs_chore.md`），其他改动使用[默认模板](.github/PULL_REQUEST_TEMPLATE.md)。按所选模板填写范围与本地验证结果。新增、恢复或实质改写自动化测试时，逐条在表中说明用途、对外契约与故障注入红灯结果。可见 UI 改动须核对生效的原版 `.gui` / `.gfx` 层级、槽位与显示条件，并附改动前后的实机截图。
- **开源许可**：采用 `GPL-3.0-only`（见 [`LICENSE`](LICENSE)），提交 PR 即确认不包含任何受版权保护的第三方游戏资产。
