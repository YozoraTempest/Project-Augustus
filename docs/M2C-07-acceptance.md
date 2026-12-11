# M2 联合验收

本次验收覆盖已进入主干的 M2-A 外交与草稿分支中的 M2-B/C。交付范围见 B03–08 与 C01–06 的说明。存档仍写 v4，CLI 和锁步仍沿用原有协议，不把锁步工具当作玩家多人功能。

## 复查命令

本地原版为 Steam EU4 1.37.5，以下用 `EU4_DIR` 指向安装目录。测试的内容、玩家、输入和目标日期一致。

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python -m doctest scripts/check_architecture.py
python scripts/check_architecture.py
AUGUSTUS_EU4_DIR="$EU4_DIR" cargo test --release --locked -p augustus-eu4 --test technology --test naval --test court -- --nocapture
AUGUSTUS_EU4_DIR="$EU4_DIR" cargo test --release --locked -p augustus-cli --test lockstep_tcp -- --ignored --nocapture
AUGUSTUS_EU4_DIR="$EU4_DIR" cargo test --release --locked -p augustus-cli --test m2a_thirty_year_determinism vanilla_thirty_year_determinism -- --nocapture
```

- 旧存档用 `historical_save_versions_resume_the_same_war_without_creating_fleets` 在相同内容上恢复 v1–v4，确认战争、时钟倍率及不会补出旧档不存在的舰队，并续算 45 天比较编码。
- `v4_resumes_active_merchant_missionary_and_culture_conversion_together` 从同一保存点恢复真实引导分配、在途传教与在途转文化。验证读取时、翌日、贸易首次月结及两项转换结束后的序列化状态，核对当月贸易实际入账。
- 继续运行既有锁步用例，包含串行主机和工作池副本的在途远征重放。科技、兵种、理念、转换与商人分别有命令、内容和 AI 定向覆盖。EU4 定向测试沿用法国玩家和普通 AI 的低军事科技→研究→造炮→围城路径，海军测试核对原版港口与海上通行。
- 原版长跑由 FRA 开始，无追加玩家命令，从 1444.11.11 走到 1474.11.11。1459.11.11 写档重开，在 1459.11.12 和 1474.11.11 比较两支轨迹的编码字节。自然事件次数只观察，包围网行为由定向局面验证。

Godot 使用 4.7.2 与当前分支的 `cargo build --release --locked -p augustus-godot` 扩展。隔离项目的编辑器运行从 `target/debug/augustus_godot.dll` 载入同一次 Release 构建产物。设置 `AUGUSTUS_TEST_EU4_DIR` 为原版目录，使用独立 `APPDATA`，先运行 `--headless --path godot --editor --import`，再分别运行 `--headless --path godot --script res://tests/<入口>.gd`。全量是 `headless_smoke`，其中调试、M1.5、外交及要塞也有内嵌入口。独立运行外交原脚本的 `run(tree)`，并运行 `m2b_general_smoke`、`m2b_artillery_smoke`、`m2b_naval_headless`、`m2c_technology_smoke`、`m2c_unit_selection_smoke`、`m2c_ideas_smoke`、`m2c_religion_headless`、`m2c_culture_headless` 与 `m2c_trade_headless`。专项用鼠标操作原版声明控件，包括修改声明后验证位置和点击区域的用例。

## 原版长跑与贸易耗时

- 原版读入 974 国、4,941 省。连续与恢复在两个比较日期的存档均逐字节相同，最终 9,764,011 字节。自然出现 151 场战争、233 次联盟活动、170 次参战活动、1 次独立媾和、0 次包围网活动。这些次数不决定通过。
- C06 对照为同机连续两次 Release 运行，不含内容加载，包含读档、两支后半程轨迹和比较。现有实现 325.2 秒，海军采购按月共用一次贸易收入试实现 323.6 秒。试实现与现有实现的 1459.11.11 保存点用 `cmp` 直接比较相同，两轮各自的续算比较均通过，最终大小和自然计数相同。
- `budget_before_reinforcement` 用于单国或单军的预测，不是长跑中批量调用的补员结算。月初全体预算已有共享的贸易输入。找到的重复调用在海军 AI 采购预算，但这次对照差异约 0.5%，未证实实质退化，未保留试实现，也未加缓存。

## 范围

- M2-B 是现有规则下的将领、陆战和要塞、炮兵、舰船海战、船运及 AI 远征，不把原版所有海陆国策、特例与图形表现列为完成。
- 科技不计思潮传播、邻国和理念折扣。理念只支持有消费方的白名单，不含政策、弃组或历史赠送进度。传教费用是确定性的线性近似。文化只接已支持的地方税收和转换，不含文化晋升或文化联盟。
- 贸易是节点上的月度收入，和生产分别入账。每个成员省使用相同权重，主节点跟随政治首都，不可单独迁港，无轻舰保护、贸易公司、旅程时间和上游权重模拟。这些是范围差异，不是未跑完的验收。
