# Project Augustus

Project Augustus 是基于 **Rust + Godot 4** 构建的开源通用大战略游戏引擎，《欧陆风云 IV》（EU4）是其首个官方内容与规则模块。

引擎不内置也不分发任何受版权保护的 EU4 游戏资源；游戏本体、DLC 与 Mod 文件均从玩家本机安装目录只读加载。

## 核心特性

- **通用引擎与 EU4 模块解耦**：纯 Rust 虚拟文件系统支持基础游戏、DLC 与 `.mod` 拓扑叠加，兼容原版编码与 UTF-8 汉化 Mod，同时通过独立示例模块验证引擎与具体规则解耦。
- **确定性大战略模拟内核**：覆盖多书签历史开局、内政经济与威望正统、阶级/王领/特权与议程、普通议会、天朝、政府改革动态闭环（五类政体与层级/旧制映射、改革履历与精确月度进度、脚本/命令/事件、和平 AI 与联机隐私）、政府机制资源与交互（30 个机制、37 个资源、67 个交互声明解析，真实支持 6 个交互与 18 个资源；月结/冻结/端点/继位重置、脚本读写、动态修正、命令/事件/查询/MCP 与联机隐私；其余按支持性缺口阻断，详见下表；AI 暂未主动使用，原版机制 UI 暂缓，原版数值未逐项实机校准）、信仰资源首期（8 个国教支持虔诚/业力/和谐/热忱四类余额与月结、贸易/稳定热忱焦点、脚本读写与改教生命周期、查询/MCP 与联机隐私；8/28 宗教可操作，战争/外交焦点及 8 类候补目录阻断或延后，数值模型未与原版实机校准）、国家政策首期（解析 `common/policies` 203 条唯一政策声明，按 ADM/DIP/MIL 67/71/65 分类；首批 8 条跨三系原型政策可操作，具备双理念门、槽位/免费容量、总限 5 条、月费与 10 年锁期，支持 `SetPolicy` 启停/首期扣费/月结续费/余额不足早停/失格与容量清理，真实税收/生产/贸易/商品产出/战斗收益，脚本 `has_active_policy` 三值触发与预检，查询/MCP 及联机私有行；仅 8/203 可操作，其余按条件组/缺键/消费域阻断，数值模型未与原版实机校准，AI 主动选策与原版政策 UI 暂缓）、多边外交、联盟战争与外交吞并、立体陆战与海陆联动、轻舰护航贸易、科技/理念/宗教/文化晋升与降级、叛军与分离主义、思潮与种田、任务树、殖民体系与殖民领动态国家（本地化国名、配色、半拼旗、关税与独立倾向）、殖民领独立战争与 EU4 原版殖民领事件链、时代与专制主义、灾难、神圣罗马帝国与教廷（含动态宗教改革欲望）及 Clausewitz 脚本执行，支持跨版本存档迁移（`v1..v18` 链式迁移）与多年离线确定性对拍。
- **服务端权威多人联机与独立专用服**：基于纯标准库 TCP 增量同步与同步 TLS 公网中继（`relay://` 明文 / `relays://` 加密、6 位房间码）实现房间托管与瘦客户端驱动，支持慢客合批不拖全房、断线热重连、多席战争迷雾防开图、竞技总账、旁观切国、掉线 AI 接管与干净存档开房。
- **原版 UI 驱动与视听表现**：单轨声明式运行时直接读取原版 `.gui`/`.gfx` 与着色器效果，支持动态覆盖、Macrobuilder 与总账面板、政府改革窗（直绑 `countryreformview.gui`，含顶栏进度与政府页政体图标，缺资产时提供备用界面）、3D 兵模与舰船动画、舰队面板与海战兵牌、地图四类根图标与财政通胀折线、条件加权动态音乐及交互音效。政府机制的原版机制条与交互模板 UI、信仰资源的原版宗教面板机制条/焦点交互模板与桥接面板 UI 暂缓，当前仅提供数据、查询与 MCP 操作；宗教页既有的背景、主副教名称/图标、宗教统一度与传教操作保持可用。国家政策的原版政策子窗/选择窗与选择 checkbox 暂缓恢复（决议页政策子窗保持裁剪），普通议会已接入 `interface/parliament.gui`；当前政策仅提供数据、查询、调试与 MCP 操作。
- **无头工具链与自动化验证**：提供离线推演 CLI、无头专用服探针与 MCP 调试接口，配套轻量化双平台公共 CI 门禁与本机只读 EU4 实资产护栏。

### 政府机制支持面速览

| 类别 | 解析数量 | 通过声明支持 | 阻断（按首个支持性缺口） |
| --- | ---: | ---: | --- |
| 资源 | 37 | 18（其中 `tribal_allegiance` 带未校准发展度缩放阻断，运行时仍按 `Unsupported` 拒绝结算） | 19：来源未接入 15、未支持键 3、未支持触发器 1 |
| 交互 | 67（64 个唯一动作 ID） | 6 | 61：来源未接入 30、未支持触发器 17、未支持费用 6、未支持键 4、未支持效果 2、空修正 2 |

> 支持面清单与 6 项可执行交互、月结/冻结/端点/继任重置、脚本读写、动态修正、交互事务、查询/MCP 操作与联机隐私口径见 [GAMEPLAY_RULES.md](docs/GAMEPLAY_RULES.md#17-国家机制政府能力资源与交互)；原版机制条与交互模板 UI 暂缓，当前仅提供数据、查询与 MCP 操作。

### 信仰资源支持面速览

| 类别 | 声明范围 | 首期支持与阻断 |
| --- | ---: | --- |
| 国教与资源 | 8 / 28 宗教 | 可操作：`sunni`/`shiite`/`ibadi`（虔诚）、`buddhism`/`vajrayana`/`mahayana`（业力）、`confucianism`（和谐）、`reformed`（热忱）；其余 20 个非资源宗教仅保持识别/阻断，不授予余额 |
| 热忱焦点 | 8 个 | `fervor_trade`/`fervor_stability` 及对应 `_buffed`（2 普通 + 2 增强）共 4 个可用（费用 8,000,000 micro）；`fervor_war`/`fervor_diplomacy` 及对应 `_buffed` 分别因缺 `morale_damage`/`spy_action_cost_modifier` 阻断付费（不扣费、不部分生效） |
| 候补目录 | 8 类 / 149 项 | `church_aspects` 56、`personal_deities` 13、`defender_of_faith` 5、`holy_orders` 28、`fetishist_cults` 30、`isolationism` 5、`religious_reforms` 3、`religious_conversions` 9，首期不接入 |
| 条件收入与被动 | 9 个收入来源 / 15 组被动 | 正负稳定、和平、破产、威望、宗教统一等条件收入与 `church_power`/`papal_influence`/`fervor`/`karma` 等被动组已支持；`defender_of_faith`/`devotion` 收入来源与高/低温和谐被动组延后；`±piety`/`defender_of_faith`/`devotion` 被动组部分支持 |
| 数值、AI 与 UI 边界 | — | 数值模型未与原版实机校准（`bounds_calibrated=false`），月结投影与实际收入存在 2,500 micro/月偏差，预测结果非权威；AI 有 6 条 `trade_income_percentage` 缺口且不主动选择焦点（接管时沿用既有焦点，仍受月结续费、条件失效停用与余额不足全停约束）；原版宗教面板机制条、焦点交互模板、桥接读模型与 GDScript 面板暂缓 |

> 四资源数值、热忱焦点报价与生命周期、脚本与改教规则、支持面限制、查询/MCP 与联机隐私口径见 [GAMEPLAY_RULES.md](docs/GAMEPLAY_RULES.md#18-信仰与国家资源)；8/28 宗教可操作、8 类候补目录 149 项延后，未与原版实机逐项数值校准，不宣称与原版数值等价。

### 国家政策支持面速览

| 类别 | 声明范围 | 首期支持与阻断 |
| --- | ---: | --- |
| 政策声明与分类 | 203 条（ADM 67 / DIP 71 / MIL 65） | 8 条首批原型可操作（ADM：`the_royal_commission_act`、`the_dissolution_act`、`the_statute_of_monopolies`；DIP：`cloth_quality_edict`、`production_quota_act`；MIL：`horse_artillery`、`modern_firearm_techniques`、`weapon_quality_standards`）；其余 195 条按条件组缺失（96）、未映射修正键（59）与超出首批（40）阻断并保留具名诊断；双理念门 `has_idea_group`/`full_idea_group` 共 406 对引用；真实内容有 3 条声明缺 `effect`/`removed_effect` 钩子、5 处 `has_active_policy` 引用均指向 `mandatory_service` 并保持阻断 |
| 容量、费用与锁期 | 6 项 `defines.lua` 参数 | `BASE_POSSIBLE_POLICIES=3`、`BASE_FREE_POLICIES=1`、`FREE_POLICIES_PER_CATEGORY=1`、`MAX_ACTIVE_POLICIES=5`、`POLICY_COST=1`（每月每项付费政策 1 点对应系君主点数）、`MINIMUM_POLICY_TIME=10` 年（最早撤销日 = 启用日 + 10 年）；槽位与免费来源含理念组/国家理念、政府改革、事件修正等 8 个键 |
| 启停与月结 | `SetPolicy` | 报价含完整预期快照；启用立即扣除新增加的当月费用（占用免费池时为 0），取消不退款；每月 1 日在 `105 TimedModifiers` 清理到期修正后按三系余额分账续费：先保留免费前缀，再按启用时间顺序支付付费项，余额不足时停止较晚付费项并发出 `PolicyChanged`（`insufficient`），取消/失格/容量缩减分别以 `manual`/`ineligible`/`capacity_lost` 记录；事件 60 仅发给本国与聚焦旁观者，不含账本 |
| 真实收益 | 8 条原型 / 10 个消费键 | 顾问费用与年腐败、税收与月结自治、生产与贸易效率、商品产出与贸易货值、炮兵/步兵/纪律均接入既有消费与缓存（项目默认数值模型下的真实内容样本，非原版逐项等价） |
| 脚本与查询 | — | `has_active_policy` 三值触发器（未激活 False，未知/不支持/错作用域 Unknown 且 `NOT` 不反转），事件/决议/选项/`after`/挂起与延时预检整笔回滚；`Policies` 只读查询（仅本国、聚焦观察只读）、`legal_actions`/`set_policy` MCP 操作（仍 13 工具、无任意写余额）、`modifiers` 对非本人视角屏蔽 `Policy` 私有来源、`CountryOwnPatch` bit 6 私有整行与 `QueryCache` 政策失效域 |
| 边界 | — | 仅 8/203 可操作，其余政策阻断；数值模型未与原版实机校准（容量/费用/月结为首期项目默认，未逐项对拍）；AI 不主动启用或取消政策（53 条 AI 权重缺口仅报告）；原版政策 UI 暂缓，仅 Rust 查询/调试/MCP；贸易节点政策、殖民地指令、殖民政策尚未实装或按设计排除 |

> 政策声明支持面、容量/免费池/总限/月费/10 年锁期、真实收益样本、脚本三值语义与预检、查询/MCP 与联机隐私口径见 [GAMEPLAY_RULES.md](docs/GAMEPLAY_RULES.md#19-国家政策)。

### 如何使用普通议会

单机可尝试在启用相应 DLC 的 1444 年开局选择苏格兰。先看小地图旁是否出现议会入口。资格随日期、改革和实际加载的内容变化，英格兰的特殊议会暂不支持。阶级会议和国家政策另有各自的规则。

1. 在本国控制、与首都同洲的自有核心省份确认授席。也可以等月初自动补足首席。需要更多席位时，在开始辩论前授予。
2. 从小地图旁打开议会，待候选出现后选择议题，查看收益和最早表决日。
3. 逐席查看反对者的要求，核对实际扣费再确认。跨日后重新打开报价。多席即使全票支持也要等结案，只有单席议会通过让步争取到唯一一票时才会当日通过。

详见[议会规则与实例](docs/GAMEPLAY_RULES.md#20-普通议会)。**联机开房前请注意**，正式大厅会移除自动挂载的 DLC 规则层，单机可用的议会可能消失。联机要求内容匹配的干净 v18 存档，详见[存档与联机](docs/模拟与联机框架.md#普通议会的存档与联机)。

### 如何使用天朝

单机加载“天命”（Mandate of Heaven）规则后，可选 1444 年的大明开局。从小地图旁打开天朝窗口，查看帝位、天命月账与直属朝贡国。悬停顶栏贤能查看收支，在天朝窗口花贤能颁令，或到政府页花军事点数强化政府。一次只能施行一道诏令。改革需同时支付天命和稳定度。宫廷可聘用顾问，外交页可处理朝贡和符合条件的夺位战争。详见[天朝规则](docs/GAMEPLAY_RULES.md#21-天朝)。

正式大厅会过滤 DLC 规则，常规专服也没有显式启用天命的选项。旧档须先单机恢复并另存为 v18，依赖天命规则的存档仍可能因内容不匹配而无法开房。

## 快速开始

### 环境要求

- **Rust**：`1.97.1`（安装 `rustup` 后由 [`rust-toolchain.toml`](rust-toolchain.toml) 自动固定）
- **Python 3**：用于运行架构守卫与自动化校验脚本
- **Godot `4.7.2`**：用于客户端运行与 headless 导入校验
- **EU4 本机目录**（可选，仅运行实机游戏与本机实资产护栏时需要）：只读传入 EU4 `1.37.5` 安装目录

### 构建与运行客户端

```bash
# 1. 构建 Rust 工作区与 GDExtension 动态库
cargo build --release --locked --workspace

# 2. 刷新 Godot 扩展与类缓存（首次或切换分支后执行）
godot --headless --path godot --editor --import

# 3. 启动 Godot 客户端（可在启动器中选择目录，或直接传入 --game-dir）
godot --path godot -- --game-dir "<EU4_DIR>"
```

### 无头 CLI 与独立专用服务端

```bash
# 离线 CLI 与多年确定性推演
cargo run --locked -p augustus-cli -- --help
cargo run --release --locked -p augustus-cli -- headless-sim --game-dir "<EU4_DIR>" --years 20 --player FRA --save-at-year 10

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
| `headless-sim` / Godot | `--start-date` / `--bookmark` | 指定开局日期（如 `1618.5.23`）或书签名，二者互斥；省略时采用当前内容默认书签，`--load-save` 沿用存档日期。 |
| `headless-sim` / Godot | `--no-scripts` / `--mod` / `--overlays` | 关闭脚本事件决议、挂载 Mod 目录或加载外置 UI 覆盖补丁（`augustus-cli` 另含 `ui inspect`/`window` 与 13 项 MCP 工具）。 |
| [`augustus-server`](apps/augustus-server/src/main.rs) | `--bookmark` / `--save` | `--bookmark` 同时接受日期或书签名；省略时选用当前内容默认书签（仅空目录回退 `1444.11.11`），显式传日期则作手动开局。`--save` 仅接受干净 v18 存档且与 `--bookmark` 互斥。 |
| `augustus-server serve` | `--mods` / `--playset` / `--no-scripts` | 通过逗号分隔 Mod 或读取 Paradox Playset 配置内容栈；另支持 `--bind` 或互斥的 `--relay relay(s)://host:port`（可配 `--tls-ca`）、`--password`、`--admin-password`、`--max-humans`、`--observers`、`--limited-ledger`、`--auto-start-when-ready`、`--autosave-months`。 |
| `augustus-server relay` | `--bind` / `--tls-cert` / `--tls-key` | 在主机与客户端之间配对并透明转发 v4 字节流；默认仅监听 `127.0.0.1:17780`，对外监听须同时提供证书与私钥。另支持 `--max-rooms`、`--max-rooms-per-source`、`--max-peers-per-room`、`--pending-timeout`、`--idle-timeout`。 |

> **书签与联机安全提示**：书签按名称优先匹配，顶层脚本 ID 仅在目录内唯一时作别名（重复顶层键会被拒绝）。直连 TCP 与 `relay://` 中继为明文传输，仅适用于可信网络；公网联机请使用 `relays://` 同步 TLS 与可信中继（自签证书可通过 `--tls-ca` 指定 CA），并设置房间密码与管理员口令，仅向参与者分享 6 位房间码。Godot 客户端启动参数 `--host` / `--join` 支持直连地址与 `relay(s)://host:port[/CODE]` URI。

### 测试与验证

公共 CI 运行工作区契约测试与 5 项 Godot 无头校验；测试分层、共享夹具与治理规范详见 [CONTRIBUTING.md](CONTRIBUTING.md)，常用命令如下：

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
