## 变更概述

<!-- 解决什么问题？改完后有什么变化？ -->

## 改动范围与关键实现

- 涉及模块、文件与关键实现：
- 不在本 PR 范围内：

## 分层与规则规范核对

<!-- 对照 docs/ARCHITECTURE.md、docs/基本编码规范.md 和 docs/本地化规范.md，说明不适用项。 -->

- [ ] `augustus-engine` 和 `augustus-core` 未引入 EU4、Godot、UI 成员或非注释中文。规则从加载的声明读取。
- [ ] 用 `BTreeMap` 等保证遍历顺序，金额和小数使用定点 `Money` / `Decimal`，随机数走 `RandomStream`，避免浮点漂移。
- [ ] 已说明存档兼容性、`SaveCodec` 迁移需求与 `debug_tainted` 传播方式。
- [ ] 已核对 `DirtyDomains` 位域与同步范围，按联机席位裁剪迷雾视野和总账，隐私检查 `leaks == 0`。
- [ ] 玩家文案优先使用原版英文词条，缺失时回退到项目英文 `.po` / `.yml`，未硬编码中文。

存档、同步与隐私影响：

## 测试用例说明（必填）

代码改动建议配套符合 `docs/测试规范.md` 的高价值契约测试，优先扩充现有场景。纯具体 EU4 面板布局、纯文档或工程配置改动可说明不适用理由。

以下单选，恢复测试也须逐条填表。禁止笼统写“补充单测”“覆盖逻辑”。

- [ ] 新增或改写了自动化测试（须逐条填下表）
- [ ] 本次无需新增测试（原因：...）

| 测试名称与位置 | 明确用途（验证哪条对外契约 / 防什么真实回归） | 正反对照设计 | 故障注入红灯验证 |
| --- | --- | --- | --- |
| | | | |

## 本地验证结果

<!-- 勾选已通过的命令，未运行或失败请说明原因。 -->

- [ ] `python scripts/check_architecture.py`
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo build --workspace --locked`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`
- [ ] `cargo run --locked -p augustus-sample-module --bin augustus-sample`
- [ ] `python scripts/godot_ci_check.py --godot "<GODOT_4_7_2_EXECUTABLE>"`
- [ ] `python scripts/verify_real_eu4.py --mode quick --game-dir "<EU4_DIR>" --godot "<GODOT_4_7_2_EXECUTABLE>"`
- [ ] `git diff --check`
