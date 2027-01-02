# Project Augustus

Project Augustus 是基于 **Rust + Godot 4** 构建的开源通用大战略游戏引擎，《欧陆风云 IV》（EU4）是其首个官方内容与规则模块。

引擎不内置也不分发任何受版权保护的 EU4 游戏资源；游戏本体、DLC 与 Mod 文件均从玩家本机安装目录只读加载。

## 选择开局内容

EU4 1.37.5 的**零付费基础预设**包含三个扩展（Art of War、Common Sense、Rights of Man）和四个内容包（Star and Crescent、American Dream、Purple Phoenix、Women in History）。安装目录含 `builtin_dlc` 时，自动选择基础规则的新局会加载这七包。缺包时请检查安装目录。

无头新局可用 `headless-sim --pure-files` 只加载基础文件，也可用 `--overlays` 指定完整 DLC 清单。不同组合会改变可用的决议、事件和操作。多人开局以房间选择为准，读档沿用存档规则。

## 可以怎么玩

从历史书签选国，在地图上指挥部队，经营省份、贸易节点和属国。Godot 客户端读取原版界面，Rust 负责规则和日结。同一套规则也可用于无头推演、专用服以及 [MCP 工具](docs/ARCHITECTURE.md#36-调试与自动化)。

| 想尝试的玩法 | 从哪里开始 |
| --- | --- |
| 经营国家 | 在省份页迁都、查看贸易中心等级，比较自治领地与直属州，查看半核、全核和维护费。政府页可扩行政、选改革，决议页可按三系启停国家政策。 |
| 发展贸易 | 将符合条件的省份交给贸易公司，挑选地区投资。派出商人后再选节点政策，有资格的国家还能借贸易传教或争当信仰守护者。 |
| 争夺霸权 | 选定宿敌、实施禁运、发动羞辱战争，积累力量投射。招募自带将领和后备人力的雇佣兵团，用舰队封锁敌港。 |
| 延续王朝 | 查看君主特质，安排王室联姻、宣称王位，处理继承战争和联统整合。通过建国决议更换国号后可继续控制新国家。 |
| 参与国际政治 | 外交页可建立间谍网、反间谍、支持叛军或争取宣战理由。列强可以承担债务、施加影响、要求解盟和干预战争。 |
| 改变政体 | 体验普通议会、天朝、神罗与教廷。后期可应对革命扩散和法国革命灾难，招募革命卫队，在和谈中决定革命的去向。 |
| 多人游戏 | 在大厅开房、直连或经中继加入。房主或独立专用服执行模拟，按席位同步可见情报，支持旁观、掉线接管和重连。 |

原版脚本的支持程度因内容而异。国家政策可以从界面启停，AI 尚不主动选策。政府页和宗教页提供通用交互面板，也可用 13 个 MCP 工具查询局势、执行命令和调试界面。详见[玩法规则](docs/GAMEPLAY_RULES.md)、[界面现状](docs/GUI与渲染现状及余项.md)和[后续规划](docs/ROADMAP.md)。

### 如何使用普通议会

单机可尝试在启用相应 DLC 的 1444 年开局选择苏格兰。先看小地图旁是否出现议会入口。资格随日期、改革和实际加载的内容变化，英格兰的特殊议会暂不支持。阶级会议和国家政策另有各自的规则。

1. 在本国控制、与首都同洲的自有核心省份确认授席。也可以等月初自动补足首席。需要更多席位时，在开始辩论前授予。
2. 从小地图旁打开议会，待候选出现后选择议题，查看收益和最早表决日。
3. 逐席查看反对者的要求，核对实际扣费再确认。跨日后重新打开报价。多席即使全票支持也要等结案，只有单席议会通过让步争取到唯一一票时才会当日通过。

详见[议会规则与实例](docs/GAMEPLAY_RULES.md#20-普通议会)。

### 如何使用天朝

单机加载“天命”（Mandate of Heaven）规则后，可选 1444 年的大明开局。从小地图旁打开天朝窗口，查看帝位、天命月账与直属朝贡国。悬停顶栏贤能查看收支，在天朝窗口花贤能颁令，或到政府页花军事点数强化政府。一次只能施行一道诏令。改革需同时支付天命和稳定度。宫廷可聘用顾问，外交页可处理朝贡和符合条件的夺位战争。详见[天朝规则](docs/GAMEPLAY_RULES.md#21-天朝)。

### 和朋友使用同一套规则

开房时在正式大厅选择规则 DLC，专用服可用 `serve --list-rules-dlc` 查询本机可选项，再用 `--rules-dlc` 逐个指定。天朝和议会等功能取决于实际启用的规则。加入者需有匹配的本地内容，房间不会传送游戏资产。

当前使用**存档 28、锁步协议 79、规则 78、随机算法 1、TCP v4**。单机和联机只读取 v28。联机还要求内容匹配、未经调试修改。旧版及未来版本存档均拒绝加载，不提供导入或转存。原文件保持不变。详见[联机与存档](docs/模拟与联机框架.md#普通议会的存档与联机)。

**已知限制**。1618 年 5 月 23 日开局存在[存档恢复问题](docs/模拟与联机框架.md#恢复世界)。当前版本在真实游戏内容下出现过断线后未能恢复可见世界的情况。专服隐私与带宽检查还未完整通过，详见[已知限制](docs/模拟与联机框架.md#联机已知限制)。

## 快速开始

### 环境要求

- **Rust**：`1.97.1`（安装 `rustup` 后由 [`rust-toolchain.toml`](rust-toolchain.toml) 自动固定）
- **Python 3**：用于运行架构守卫与自动化校验脚本
- **Godot `4.7.2`**：Windows x64 已随项目提供定制版，其他平台需自行安装。
- **EU4 本机目录**（可选，仅运行实机游戏与本机实资产护栏时需要）：只读传入 EU4 `1.37.5` 安装目录

### 构建与运行客户端

**Windows x64**：在项目根目录打开 PowerShell，逐行执行以下命令。安装前先退出项目里的 Godot，安装程序会替换项目内的同名旧版。遇到报错请先解决再继续。

```powershell
.\apps\godot-windows\install.cmd
cargo build --release --locked -p augustus-godot
$env:GODOT_EDITOR_CUSTOM_FEATURES = 'augustus_optimized'
$godot = '.\target\tools\godot\Godot_v4.7.2-stable_win64_console.exe'
New-Item -ItemType Directory -Force godot/.godot | Out-Null
Set-Content godot/.godot/extension_list.cfg 'res://augustus.gdextension' -Encoding ascii
& $godot --headless --path godot --editor --import
& $godot --render-thread separate --path godot
```

下次在同一个 PowerShell 窗口里只需执行最后一行。新窗口需要先重新设置上面的两个变量。引擎更新及验收见[独立渲染线程构建与验收](docs/独立渲染线程构建与验收.md)。

**其他平台或手动调试**：

```bash
# 1. 构建 Rust 工作区与 GDExtension 动态库
cargo build --locked --workspace

# 2. 刷新 Godot 扩展与类缓存（首次或切换分支后执行）
godot --headless --path godot --editor --import

# 3. 启动 Godot 客户端（可在启动器中选择目录，或直接传入 --game-dir）
godot --path godot -- --game-dir "<EU4_DIR>"
```

单机调试时可在启动命令末尾加 `-- --debug`，进局后按 F10，输入 `perf` 查看日结、年度用时和帧间隔。已有 `--` 时只需在后面加 `--debug`。见[性能面板与 CSV 导出](docs/性能面板.md)。

### 无头 CLI 与独立专用服务端

```bash
# 离线 CLI 与多年确定性推演
cargo run --locked -p augustus-cli -- --help
cargo run --release --locked -p augustus-cli -- headless-sim --game-dir "<EU4_DIR>" --years 20 --player FRA --save-at-year 10

# 统计原版脚本支持情况
cargo run --release --locked -p augustus-cli -- scripts-audit --game-dir "<EU4_DIR>" --top 20

# 启动独立无头专用服务端 / 运行内置联机验收探针
cargo run --release --locked -p augustus-server -- serve --game-dir "<EU4_DIR>" --bind 0.0.0.0:47845 --name "Augustus Dedicated"
cargo run --release --locked -p augustus-server -- probe --game-dir "<EU4_DIR>" --case all

# 启动公网中继（公网监听请同时配置 TLS 证书与私钥）与经中继开房的专用服
cargo run --release --locked -p augustus-server -- relay --bind 0.0.0.0:17780 --tls-cert relay-cert.pem --tls-key relay-key.pem
cargo run --release --locked -p augustus-server -- serve --game-dir "<EU4_DIR>" --relay relays://relay.example:17780 --tls-ca relay-ca.pem
```

常用启动与开局参数说明：

| 入口 | 关键参数 | 说明 |
| --- | --- | --- |
| `headless-sim` / Godot | `--start-date` / `--bookmark` | 指定开局日期（如 `1618.5.23`）或书签名，二者互斥；省略时采用当前内容默认书签，`--load-save` 仅接受 v28 JSON 并沿用存档日期。 |
| `headless-sim` / `observe` / `mcp`（无头）/ `augustus-server serve` | `--difficulty` / `--lucky-nations` / `--luck-seed` | [开局难度和幸运国家](docs/GAMEPLAY_RULES.md#开局难度和幸运国家)。默认普通且关闭幸运。例如 `--difficulty hard --lucky-nations random --luck-seed 42`。 |
| `headless-sim` | `--no-scripts` / `--mod` / `--overlays` | 关闭脚本、按顺序指定 .mod 描述符，或传入 DLC 与 Mod 内容层的 JSON 清单。 |
| [`augustus-server`](apps/augustus-server/src/main.rs) | `--bookmark` / `--save` | `--bookmark` 同时接受日期或书签名；省略时选用当前内容默认书签（仅空目录回退 `1444.11.11`），显式传日期则作手动开局。`--save` 仅接受干净 v28 存档且与 `--bookmark` 互斥。 |
| `augustus-server serve` | `--mods` / `--playset` / `--no-scripts` | 通过逗号分隔 Mod 或读取 Paradox Playset 配置内容栈；另支持 `--bind` 或互斥的 `--relay relay(s)://host:port`（可配 `--tls-ca`）、`--password`、`--admin-password`、`--max-humans`、`--observers`、`--limited-ledger`、`--auto-start-when-ready`、`--autosave-months`。 |
| `augustus-server relay` | `--bind` / `--tls-cert` / `--tls-key` | 在主机与客户端之间配对并透明转发 v4 字节流；默认仅监听 `127.0.0.1:17780`，对外监听须同时提供证书与私钥。另支持 `--max-rooms`、`--max-rooms-per-source`、`--max-peers-per-room`、`--pending-timeout`、`--idle-timeout`。 |

> **书签与联机安全提示**：书签按名称优先匹配，顶层脚本 ID 仅在目录内唯一时作别名（重复顶层键会被拒绝）。直连 TCP 与 `relay://` 中继为明文传输，仅适用于可信网络；公网联机请使用 `relays://` 同步 TLS 与可信中继（自签证书可通过 `--tls-ca` 指定 CA），并设置房间密码与管理员口令，仅向参与者分享 6 位房间码。Godot 客户端启动参数 `--host` / `--join` 支持直连地址与 `relay(s)://host:port[/CODE]` URI。

### 测试与验证

编辑器和无头导入使用调试动态库。先执行上面的构建命令。真实游戏目录只用于最后一项，改用 `--mode full` 可追加专用服检查与法国一年存读对比。

```bash
python scripts/check_architecture.py
cargo test --workspace --locked
python scripts/godot_ci_check.py --godot "<GODOT_4_7_2_EXECUTABLE>"
python scripts/verify_real_eu4.py --mode quick --game-dir "<EU4_DIR>" --godot "<GODOT_4_7_2_EXECUTABLE>"
```

## 仓库结构

| 目录 | 职责说明 |
| --- | --- |
| `crates/` | 核心 Rust 工作区：包含通用引擎原语 `augustus-engine`、大战略模拟核心 `augustus-core`、TCP 权威传输与公网中继层 `augustus-net`、EU4 内容适配层 `augustus-eu4` 与 GDExtension 桥接层 `augustus-godot`。 |
| `apps/` | 无头可运行程序：`augustus-cli`（离线推演、脚本审计、UI 检查与 MCP 调试服务）与 `augustus-server`（独立专用服务端、公网中继与联机验收探针）。 |
| `godot/` | Godot 4.7.2 前端项目：包含单轨声明式 UI 运行时、按逻辑名绑定的业务页面、2D/3D 地图视图与局内调试壳。 |
| `examples/` | 非 EU4 独立示例模块 `sample-module`，用于验证通用引擎的独立性与存档往返。 |
| `tests/fixtures/` | 100% 原创共享测试夹具（位于 `godot/` 导入树之外）：纯模拟微世界 `mini_eu4` 与离线原创正弦音频 `audio`。 |
| `scripts/` | 工程自动化脚本：13 类架构守卫 `check_architecture.py`、CI 无头 Godot 校验 `godot_ci_check.py` 与本机实资产护栏 `verify_real_eu4.py`。 |
| `docs/` | 架构规范、开发路线图、玩法数值口径、模拟与联机框架及 UI/渲染接入规范。 |

## 文档导航

### 贡献与规范

- [参与贡献指南（CONTRIBUTING.md）](CONTRIBUTING.md)
- [测试规范（docs/测试规范.md）](docs/测试规范.md)
- [基本编码规范（docs/基本编码规范.md）](docs/基本编码规范.md)
- [本地化规范（docs/本地化规范.md）](docs/本地化规范.md)

### 架构与路线

- [架构规范（docs/ARCHITECTURE.md）](docs/ARCHITECTURE.md)
- [开发路线图（docs/ROADMAP.md）](docs/ROADMAP.md)
- [模拟与联机框架（docs/模拟与联机框架.md）](docs/模拟与联机框架.md)
- [五速、开页与地图切换的优化和实测](docs/借鉴Project%20Alice的Godot与Rust架构方案.md)

### 玩法与界面细则

- [核心玩法与数值规则口径（docs/GAMEPLAY_RULES.md）](docs/GAMEPLAY_RULES.md)
- [GUI 与渲染现状及余项（docs/GUI与渲染现状及余项.md）](docs/GUI与渲染现状及余项.md)
- [GUI 自动布局与动态模板挂载方案（docs/GUI自动布局与动态模板挂载方案.md）](docs/GUI自动布局与动态模板挂载方案.md)
- [UI 及其他渲染效果接入规范（docs/UI及其他渲染效果接入规范.md）](docs/UI及其他渲染效果接入规范.md)
- [单文件渲染效果（docs/单文件渲染效果.md）](docs/单文件渲染效果.md)
- [省份窗口控件与数据（docs/省份窗口控件与数据.md）](docs/省份窗口控件与数据.md)

## 许可与声明

项目代码采用 [GNU GPLv3](LICENSE)（`GPL-3.0-only`）。EU4 游戏本体、DLC 与 Mod 文件由玩家本地只读提供，不随项目分发。

本项目与 Paradox Interactive 无隶属关系。
