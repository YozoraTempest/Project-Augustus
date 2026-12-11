# Project Augustus 分阶段路线图（Roadmap M0–M3）

> **文档状态**：正式基线（同步至 `main@f091753` · M0–M2 与单轨 UI/FX 底座已合入，进入 M3）
> **配合规范**：架构约束与门禁见 [ARCHITECTURE.md](./ARCHITECTURE.md)；已实现玩法口径见 [GAMEPLAY_RULES.md](./GAMEPLAY_RULES.md)。

---

## 路线图总览

```mermaid
flowchart LR
    M0["M0 止血与基线 (已合入)\n清 128 空壳 · 三桥接类\nSaveCodec · CI 护栏"]
    M1["M1 内政与经济 (已合入)\nModifier 骨架 · 三点/稳定/造核\n生产/要塞/贷款 · 和平 AI"]
    M2["M2 大战略纵深与单轨底座 (已合入)\nA.多边外交 · B.立体陆海军事\nC.科技/理念/宗教/文化/贸易 · 单轨 UI/FX"]
    M3["M3 引擎抽离与 Mod 生态 (进行中)\n独立 augustus-engine · .mod/ZIP 内容栈\nLua defines · scripted_gui · 多书签 · 脏区渲染"]

    M0 --> M1 --> M2 --> M3
```

---

## 1. 已合入阶段总览（M0–M2，截至 `main@f091753`）

### M0：架构止血与工程基线（已合入）
- 彻底清理 128 个静态 `.gui` 空壳与孤儿场景，恢复 1444.11.11 完整可玩闭环，并将 `country_select.gd` 瘦身至 450 行以内。
- 将桥接层拆分为 `AugustusSession` / `AugustusMapRenderer` / `AugustusAssetBridge`；建立 `ContentStack`、统一 `Command`/`CommandError`、`SaveCodec` 清洁 schema 及双平台 CI 架构守卫。

### M1：内政与经济闭环（已合入）
- 落地分层 `Modifier` 聚合与来源追溯、ADM/DIP/MIL 君主点数、稳定度（`−3..=+3`）、过扩与造核、省份自治度、商品生产收入、要塞封存维护、陆军维护滑条、贷款/利息/破产及和平期 AI。
- 彻底淘汰 `mock.rs` 假 `"0"`，以薄 Binder 接通顶栏、时钟、省份与经济面板。

### M2：核心大战略纵深与单轨 UI/FX 底座（已全部合入）

| 子阶段 / 专项 | 已合入主干的核心能力 | 已知边界（详细数值见 [GAMEPLAY_RULES.md](./GAMEPLAY_RULES.md)） |
| --- | --- | --- |
| **M2-A 多边外交与战争** | 方向性好感、外交官与冷却、盟约、通行权、属国、CB、多方战争与领导权、独立媾和、AE 与包围网；外交页、宣战/盟友预览、战争总览与指定战争和谈 UI；和平外交 AI 与战时 AI | 不将已挂载控件等同于覆盖原版全部外交条款与特殊事件 |
| **M2-B 立体陆战与海陆联动** | 将领招募与委任、地形与渡河惩罚、炮兵后排作战与围城加成、6 条规则要塞 ZOC、4 类舰船造舰与水手池、海战与海峡封锁、运兵与登陆、海陆联动远征 AI；相关 Godot 面板与地图兵牌/海峡线 | 不覆盖原版全部海陆国策、随机脱离、海军学说、战利船、沿海经济封锁或自动运输 |
| **M2-C 科技、理念、宗教文化与贸易** | 三系科技升级与解锁、陆军型号选择与战斗中延迟换装、理念组与国家理念（5 字段白名单）、宗教统一度与传教、文化税收三档与转文化、贸易节点拓扑/收税/引导与商人 AI；`SaveCodec` 演进至 v4（含 `v1..v4` 迁移） | 科技不计思潮/邻国/理念折扣；理念不含政策/弃组/动态触发；传教费用为线性近似；文化未接文化联盟/晋升；贸易不含轻舰/贸易公司/迁港/旅程时间；顶栏威望与部分省面板字段暂未交付 |
| **模拟框架与无头验证** | 30 节点编译期日结计划、常驻 Rayon 池（含大批寻路自适应分包）、核心锁步（`PROTOCOL_VERSION=5`）、`augustus-cli`（`headless-sim` / `augustus-lockstep` TCP 双端 / `mcp` 13 工具） | 锁步 CLI 用于确定性验证，不含 Godot 联机大厅 |
| **UI 单轨与 FX/L10n 收口（#70/#71）** | 收口至 `poll_simulation()`/`world_committed` + `UiRefreshController` + 有界读模型 + `UiTooltipManager`（淘汰早期双轨订阅与旧桥接层）；会话共享 `ContentView`/`Arc<ContentStack>` 落实 `replace_paths`；13 个 `.gdshader` 发射器集中于 `augustus-godot/src/fx/` 并由 `fx_shader.gd` 统一编译；玩家文案唯一英文/原版回退口径 | 模型/DLC ZIP 读取（3 份地图脚本）暂保留于 `FROZEN_MODEL_ACCESS`，待 M3-A 迁回 Rust；未接原版 `.gui` 约 96 份见 [GUI与渲染现状及余项.md](./GUI与渲染现状及余项.md) |

> **测试与验证注记**：PR #65 已清理早期独立回归测试集；`augustus-cli headless-sim` 仍用于离线 20/30 年逐字节确定性核验，GUI 布局改动以「修改测试声明检查控件与点击区域跟随」结合同场景回归矩阵验收。

---

## 2. M3：引擎抽离、完整 Mod 生态与性能演进（当前主攻）

### 2.1 目标与核心交付件

1. **M3-A · 正式抽离 `crates/augustus-engine` 与纯 Rust ZIP 内容栈**：
   - 将已验证的通用原语（`ContentStack`、确定性 `Simulation`/`GameClock`/`RandomStream`、`Command`/`EventSink`、`Modifier`、`SaveCodec`、通用声明式 UI IR、`GameContentModule` 插件 trait、通用地图管线）迁入独立 `crates/augustus-engine`，使 `augustus-eu4` 成为标准可插拔模块，并补最小非 EU4 示例模块验证引擎独立性。
   - 在 `ContentStack` 中引入纯 Rust 线程安全 ZIP 归档层与 `ResolvedAsset`，将 `FROZEN_MODEL_ACCESS` 冻结的 3 份模型/DLC ZIP 脚本连同 `SoldierAssets` 一次性迁回 Rust 并移除冻结白名单。
2. **完整多层 `ContentStack` 与 EU4 Mod 加载**：
   - 解析 `.mod` / `descriptor.mod` 元数据、Mod 依赖顺序、文件覆盖与 `replace_path` 截断；在启动器提供 Mod 勾选与排序，跑通 UI 改版、数据改动与全改地图 Mod。
3. **受限脚本层与 `scripted_gui` 挂载**：
   - 替换当前简单键值提取，实现沙盒化 Lua `defines` 求值器；落地最小 Clausewitz Trigger / Effect 编译器与解释器，支撑**决议（Decisions）、基础事件（Events）与 `scripted_gui`**（接入 `UiRuntime.register_dynamic_overlay` 与外置绑定加载）。
4. **多书签历史回放**：
   - 解除 `1444.11.11` 固定开局限制，按所选书签或自定义日期动态回放省份、国家、外交与战争历史。
5. **地图渲染热路径局部更新**：
   - 落地 `AugustusMapRenderer::refresh_dirty_provinces(ids)` 局部脏矩形更新，替换当前割地/占领触发的全图 5632×2048（44 MB）整张重传。

### 2.2 M3 量化验收标准

- **引擎独立性**：`crates/augustus-engine` 对 `augustus-eu4` 零依赖，独立最小非 EU4 示例模块跑通无头推演与存档往返。
- **Mod 兼容基线**：通过 3 类典型 EU4 Mod 测试夹具——① 纯 UI `.gui`/`.gfx` 改版 Mod、② 数据与 `defines.lua` 改动 Mod、③ 含 `replace_path` 与基础 `scripted_gui` 的综合 Mod。
- **多书签与性能**：至少 3 个原版书签（含 1444 与中后期书签）正常开局并推进 1 年无错；单省份占领变更触发的政治/归属纹理局部更新耗时 **< 2 ms**。

### 2.3 明确不做（Non-Goals）

- 不承诺 100% 兼容 Paradox 全部冷门隐藏脚本效果（按主流 Mod 实际使用频次迭代白名单）。
- 不内置 Mod 编辑器或 Steam Workshop 客户端。
