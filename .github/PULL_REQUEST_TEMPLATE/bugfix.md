## 问题与稳定复现步骤

- 环境与前置条件：
- 复现步骤：
- 实际结果与预期结果：

## 根因定位

<!-- 指明模块、文件和触发缺陷的机制。 -->

## 修复方案与改动边界

- 如何修复、哪些行为保持不变：
- 原版 `.gui` 层级、槽位或显示条件是否冲突（有冲突须先获维护者确认）：
- 存档兼容、确定性和联机隐私影响：

## 回归测试用例说明（必填）

代码改动建议配套符合 `docs/测试规范.md` 的高价值契约测试，优先扩充现有场景。纯具体 EU4 面板布局、纯文档或工程配置改动可说明不适用理由。

请在末列记录故障注入或还原旧 Bug 时的失败信息。纯表现问题如不增测，须说明原因并附改动前后的实机截图。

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
