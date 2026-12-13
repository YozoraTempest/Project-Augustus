# 奥古斯都计划 · Project Augustus

Project Augustus 是使用 **Rust + Godot 4** 构建的通用大战略游戏引擎，《欧陆风云 IV》（EU4）是其首个官方内容与规则模块。

当前主干（`main` · **M4-C + M4-D 收口基线**）已合入 **M0–M4-D 全阶段**：涵盖独立 [`augustus-engine`](crates/augustus-engine/Cargo.toml) 抽离（VFS、UI IR、时间、`DirtyBits`、`RandomStream`、泛型 `ModifierAccumulator` 与 `compute` 并行批处理）、共享纯 `std::net` 零 `tokio` 锁步传输层 [`augustus-net`](crates/augustus-net/Cargo.toml)（TCP v3 协议 / 房主封帧 / 32 字节重连令牌 / 256 KiB 分块检查点恢复）、`.mod` 拓扑排序（UTF-8 优先 + Windows-1252 回退）与启动器 Mod 管理器、声明式 `defines.lua` 求值器、Clausewitz 脚本层（参数化宏展开 / 扩展作用域 / 定点变量 / 决议 / 事件 / 动态帧 `scripted_gui` 覆盖）、多书签历史回放（含默认 1444.11.11 原版 974 国 / 4,941 省开局）、内政经济与威望正统闭环、71 键统一 `ModifierKey` 解析、多边外交与联盟战争、立体陆战与要塞 ZOC、海战与运兵远征、科技/理念/宗教/文化/贸易、**M4-B 大战略耐玩度四件套**（叛军与分离主义、思潮/种田与思潮地图模式、任务树 1,422 分支 / 4,813 任务、母国直属殖民闭环）、**M4-C N 人直连锁步与 Godot 多人联机大厅**（`Local`/`NetHost`/`NetClient` 三态运行时、直连开房/加入、多人选国与干净 v7 存档开房、局内聊天与掉线 AI 接管、14 域 OOS 失步定位弹窗）、**M4-D 高频 QoL 与视听补强**（Macrobuilder 8 生产内政页 + 外交 4 子类与地图点击联动、Ledger 五大章节 7 页总账与 20 行虚拟滚动池、原版 3D 舰船模型与航行/海战动画、`songs.txt` 战时/殖民加权选曲与高频音效、全场景 GUI 红线清零）、单轨 UI 运行时、FX 着色器桥接、地图 256 宽 LUT 局部脏刷新、36 节点确定性日结 DAG、16 域 `DirtyDomains`、`SaveCodec` v7（`v1..v7` 迁移）、无头 CLI/MCP（13 工具，含 `scripts-audit` FRA 开局审计：事件 6,366 / 决议 516 / 任务分支 1,422 / 任务 4,813）与锁步验证（`PROTOCOL_VERSION=7` / `RULES_VERSION=6` / `RANDOM_VERSION=1` / `TCP_PROTOCOL_VERSION=3`）。1444→1454 十年默认脚本四件套确定性实测：第 5 年 v7 存读档续算与直跑终档 `10,141,088` 字节、14 域指纹 100% 逐字节一致。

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

无头 CLI 与调试入口：

```bash
cargo run --locked -p augustus-cli -- --help
cargo run --release --locked -p augustus-cli -- headless-sim --game-dir "<EU4_DIR>" --years 20 --player FRA --save-at-year 10
```

`headless-sim` 和 Godot 用户参数可用 `--start-date 1618.5.23` 或 `--bookmark USA_NAME` 选择开局，并支持 `--no-scripts` 关闭脚本事件/决议、通过 `--mod`（可重复）与 `--overlays`（JSON 列表）挂载内容覆盖；`ui inspect` / `ui window` 可用于离线 UI 检查。无头锁步客户端 [`augustus-lockstep`](apps/augustus-cli/src/bin/augustus-lockstep.rs) 支持 `host`（`--listen` / `--seats` / `--observers` / `--days` / `--realtime` / `--password` 等）与 `join`（`--address` / `--spectator` / `--disconnect-after` / `--realtime` / `--password` 等），可与 Godot 多人联机大厅双向互通（直连 TCP v3 未加密，仅适用于可信局域网，建议使用独立房间密码）。MCP（13 个工具，含 `ui_inspect` / `ui_action`）的无头 `session_start` 使用 `start_date` 或 `bookmark`。书签按脚本 ID 或名称匹配，日期与书签互斥。省略时采用当前内容的默认书签，`headless-sim --load-save` 则沿用存档的开局日期。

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
