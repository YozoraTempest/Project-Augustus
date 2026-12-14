# 奥古斯都计划 · Project Augustus

Project Augustus 是使用 **Rust + Godot 4** 构建的通用大战略游戏引擎，《欧陆风云 IV》（EU4）是其首个官方内容与规则模块。

当前主干（`main` · **M4 + 路线 A 服务端权威联机收口基线**）已合入 **M0–M4-D 全阶段**与**路线 A 服务端权威联机重构（PR #122–#127）**：涵盖独立 [`augustus-engine`](crates/augustus-engine/Cargo.toml) 抽离（VFS、UI IR、时间、`DirtyBits`、`RandomStream`、泛型 `ModifierAccumulator` 与 `compute` 并行批处理）、纯 `std::net` 零 `tokio` 权威传输层 [`augustus-net`](crates/augustus-net/Cargo.toml)（TCP v4 服务端权威 + 二进制增量状态同步 / 慢客 `DeltaCoalescer` 合批不拖全房 / 32 字节令牌 Hot Resync）、独立无头专用服务端 [`augustus-server`](apps/augustus-server/Cargo.toml)（零 `tokio` / 零 `rmcp`，支持 `serve` 托管与 `probe` 自动化验收）、`.mod` 拓扑排序与 `Utf8OrWindows1252` 统一解码（兼容原版 Windows-1252 与汉化 Mod UTF-8）、声明式 `defines.lua` 求值器、Clausewitz 脚本层（参数化宏展开 / 扩展作用域 / 定点变量 / 决议 / 事件 / 动态帧 `scripted_gui` 覆盖）、多书签历史回放（含默认 1444.11.11 原版 974 国 / 4,941 省开局）、内政经济与威望正统闭环、71 键统一 `ModifierKey` 解析、多边外交与联盟战争、立体陆战与要塞 ZOC、海战与运兵远征、科技/理念/宗教/文化/贸易、**M4-B 大战略耐玩度四件套**（叛军与分离主义、思潮/种田与思潮地图模式、任务树 1,422 分支 / 4,813 任务、母国直属殖民闭环）、**路线 A 服务端权威多人联机与 Godot 联机大厅**（`Local`/`NetHost`/`NetClient` 三态驱动、`MultiSeatFog` 多席迷雾防开图、按需 Query RPC + 非阻塞 `QueryCache`、`LimitedLedger` 竞技总账、旁观者上帝视野与切国、干净 v7 存档开房、局内聊天与掉线 AI 接管）、**M4-D 高频 QoL 与视听补强**（Macrobuilder 8 生产内政页 + 外交 4 子类与地图点击联动、Ledger 五大章节 7 页总账与 20 行虚拟滚动池、原版 3D 舰船模型与航行/海战动画、`songs.txt` 战时/殖民加权选曲与高频音效、全场景 GUI 红线清零）、单轨 UI 运行时、FX 着色器桥接、地图 256 宽 LUT 局部脏刷新、36 节点确定性日结 DAG、16 域 `DirtyDomains`、`SaveCodec` v7（`v1..v7` 迁移）、无头 CLI/MCP（[`augustus-cli`](apps/augustus-cli/Cargo.toml)，13 工具，含 `scripts-audit` FRA 开局审计：事件 6,366 / 决议 516 / 任务分支 1,422 / 任务 4,813）与离线确定性校验（`PROTOCOL_VERSION=7` / `RULES_VERSION=6` / `RANDOM_VERSION=1` / `TCP_PROTOCOL_VERSION_V4=4`）。1444→1454 十年默认脚本四件套确定性实测：第 5 年 v7 存读档续算与直跑终档 `10,141,088` 字节、14 域指纹 100% 逐字节一致。

## 构建与运行

安装 Rust（`rustup`，仓库通过 [`rust-toolchain.toml`](rust-toolchain.toml) 固定 `1.97.1`）、Python 3 与 Godot `4.7.2` 后，在仓库根目录执行：

```bash
# 1. 构建 Rust 工作区与 GDExtension 动态库
cargo build --release --locked --workspace

# 2. 刷新 Godot 扩展与类缓存（首次或切分支后执行）
godot --headless --path godot --editor --import

# 3. 运行 Godot 客户端（在启动器中选择 EU4 目录，或通过 --game-dir 指定）
godot --path godot -- --game-dir "<EU4_DIR>"
```

无头 CLI、专用服务器与调试入口：

```bash
# 离线 CLI 与多年确定性推演（已移除旧 augustus-lockstep）
cargo run --locked -p augustus-cli -- --help
cargo run --release --locked -p augustus-cli -- headless-sim --game-dir "<EU4_DIR>" --years 20 --player FRA --save-at-year 10

# 独立零 tokio 专用服务端（TCP v4 服务端权威）与内置探针验收
cargo run --release --locked -p augustus-server -- serve --game-dir "<EU4_DIR>" --bind 0.0.0.0:47845 --name "Augustus Dedicated"
cargo run --release --locked -p augustus-server -- probe --game-dir "<EU4_DIR>" --case all

# 公共 CI 轻量化四层测试与本机 EU4 实资产护栏（详情见 CONTRIBUTING.md）
python scripts/check_architecture.py
cargo test --workspace --locked
python scripts/godot_ci_check.py --godot "<GODOT_4_7_2_EXECUTABLE>"
python scripts/verify_real_eu4.py --mode quick --game-dir "<EU4_DIR>" --godot "<GODOT_4_7_2_EXECUTABLE>"
```

`headless-sim` 和 Godot 用户参数可用 `--start-date 1618.5.23` 或 `--bookmark USA_NAME` 选择开局（日期与书签互斥），并支持 `--no-scripts` 关闭脚本事件/决议、通过 `--mod`（可重复）与 `--overlays`（JSON 列表）挂载内容覆盖；`ui inspect` / `ui window` 可用于离线 UI 检查。独立专用服务端 [`augustus-server`](apps/augustus-server/src/main.rs) 通过 `--bookmark`（同时接受日期或书签名；省略时选用当前内容目录的默认书签，仅空目录回退 `1444.11.11`，显式传入日期如 `--bookmark 1444.11.11` 则作为手动日期开局）、`--save`（仅接受干净 v7 存档，与 `--bookmark` 互斥）、`--mods`/`--mod`（逗号分隔）、`--playset` 与 `--no-scripts` 配置开局内容，支持 `serve`（`--bind` / `--password` / `--admin-password` / `--max-humans` / `--observers` / `--limited-ledger` / `--auto-start-when-ready` / `--autosave-months` 等）与 `probe`（V1–V3 / V5 流控、防开图隐私、带宽与断线重连验收），可与 Godot 多人联机大厅互通（直连 TCP v4 为明文传输，仅适用于可信网络，建议使用房间密码与管理员口令）。MCP（13 个工具，含 `ui_inspect` / `ui_action`）的无头 `session_start` 使用 `start_date` 或 `bookmark`。书签按名称优先匹配，顶层脚本 ID 仅在目录内唯一时作别名（重复顶层键会被拒绝），省略时选用当前内容的默认书签，`headless-sim --load-save` 则沿用存档的开局日期。

## 许可与声明

项目代码采用 [GNU GPLv3](LICENSE)（`GPL-3.0-only`）。EU4 游戏本体、DLC 与 Mod 文件由玩家本地只读提供，不随项目分发。

本项目与 Paradox Interactive 无隶属关系。

## 核心文档导航

- [GUI 布局最高准则（AGENTS.md）](AGENTS.md)
- [参与贡献指南（CONTRIBUTING.md）](CONTRIBUTING.md)
- [架构规范（docs/ARCHITECTURE.md）](docs/ARCHITECTURE.md)
- [分阶段路线图（docs/ROADMAP.md）](docs/ROADMAP.md)
- [核心玩法与数值规则口径（docs/GAMEPLAY_RULES.md）](docs/GAMEPLAY_RULES.md)
- [模拟与联机框架（docs/模拟与联机框架.md）](docs/模拟与联机框架.md)
- [GUI 与渲染现状及余项（docs/GUI与渲染现状及余项.md）](docs/GUI与渲染现状及余项.md)
- [GUI 自动布局与动态模板挂载方案（docs/GUI自动布局与动态模板挂载方案.md）](docs/GUI自动布局与动态模板挂载方案.md)
- [UI 及其他渲染效果接入规范（docs/UI及其他渲染效果接入规范.md）](docs/UI及其他渲染效果接入规范.md)
- [单文件渲染效果（docs/单文件渲染效果.md）](docs/单文件渲染效果.md)
- [基本编码规范（docs/基本编码规范.md）](docs/基本编码规范.md)
- [本地化规范（docs/本地化规范.md）](docs/本地化规范.md)
- [省份窗口控件与数据（docs/省份窗口控件与数据.md）](docs/省份窗口控件与数据.md)
