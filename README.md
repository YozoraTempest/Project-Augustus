# 奥古斯都计划 · Project Augustus

Project Augustus 是使用 **Rust + Godot 4** 构建的通用大战略游戏引擎，《欧陆风云 IV》（EU4）是其首个官方内容与规则模块。

当前主干已合入 **M0–M2 全量核心玩法与 UI/FX 单轨底座**（1444.11.11 原版 974 国 / 4,941 省开局、内政经济、多边外交与联盟战争、立体陆战与要塞 ZOC、海军海战与运兵远征、科技/理念/宗教/文化/贸易、单轨 UI 运行时、FX 着色器桥接、确定性 `SaveCodec` v4、无头 CLI/MCP 与锁步验证），正在推进 **M3（独立 `augustus-engine` 抽离、完整 Mod/脚本生态与局部脏区渲染）**。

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

`headless-sim` 和 Godot 用户参数可用 `--start-date 1618.5.23` 或 `--bookmark USA_NAME` 选择开局。锁步两端使用 `--date` 或 `--bookmark`，MCP 的无头 `session_start` 使用 `start_date` 或 `bookmark`。书签按脚本 ID 或名称匹配，日期与书签互斥。省略时采用当前内容的默认书签，`headless-sim --load-save` 则沿用存档的开局日期。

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
