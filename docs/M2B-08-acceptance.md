# M2B-08 联合验收

## 如何复查

- `cargo test --workspace --locked` 运行 Core 公开命令、定向 AI、串并行和锁步测试。围城阶段、战斗布阵和交战边、航程、海战撤退、货载和远征各沿用已有定向局面。B08 增加两个用例：`historical_save_versions_resume_the_same_war_without_creating_fleets` 在同一场战争恢复 v1–v4 并续算 45 天，比较最终存档；`lockstep_replays_a_loaded_expedition_from_the_checkpoint` 从载运中的远征恢复副本，重放 65 帧，比较每帧结果及最终存档。主机使用串行计划，副本使用四工作线程计划。
- Godot 4.7.2，设置 `AUGUSTUS_TEST_EU4_DIR` 为本机 EU4 1.37.5 路径。构建扩展并导入工程后，分别执行 `Godot_v4.7.2-stable_win64_console.exe --headless --path godot --script res://tests/<script>.gd`，脚本为 `headless_smoke`、`m2b_general_smoke`、`m2b_artillery_smoke`、`m2b_naval_headless`。全量入口内含调试、外交与要塞通行用例。定向入口使用原版声明移动控件并操作变化后的点击区域，也覆盖移除可选控件；海军入口通过地图和面板装船、恢复航程并登陆。
- 设置 `AUGUSTUS_EU4_DIR` 为同一路径，执行 `cargo test --release --locked -p augustus-cli --test m2a_thirty_year_determinism vanilla_thirty_year_determinism -- --nocapture`。使用 FRA、相同内容和开局，不追加玩家命令。1444.11.11 开始，1459.11.11 存读档，分别在读档翌日及 1474.11.11 比较两支轨迹的存档字节。自然事件计数只观察，规则由定向局面验证。

SaveCodec 继续写 v4。旧版时钟倍率映射保持原样，旧 v4 缺少海军状态时不会生成舰队，缺少远征字段时不会根据既有货载推断任务。

## Windows 实测

- Rust workspace 测试、格式检查和 Clippy 通过。Godot 上述四个入口均通过，历史调试 1 项、外交 8 项失败未复现。海军定向入口的测试地图未提供地形纹理，另有地图模式按钮的 `idle_icon` / `active_icon` 元数据日志；同一代码已存在于 B06，未改动。
- 原版加载 974 国、4,941 省。B07 和 B06 均在读档翌日及 1474.11.11 通过各自的连续／恢复存档逐字节比较，最终存档均为 9,764,918 字节。第一次计时分别为 314.95 秒和 276.69 秒，含后半程两支轨迹及存读档、比较，不含内容加载；两轮进程部分重叠且伴有构建与 Godot 测试，不能用该差值归因。两轮都观察到 106 场战争、1 次独立媾和、0 次包围网活动；计数不参与通过判定。

## C01 科技接口

- 陆军招募通过 `World::quote_recruitment` 读取 `CountryMilitary::unit`。C01 提升 `Country.mil_tech` 时应同时刷新 `CountryMilitary` 等级、军事数值和解锁结果，复用 EU4 `OpeningMilitary::resolve` 对等级与兵种组的计算，并与 C02 分开处理玩家主动换装。只修改国家等级字段不会解锁炮兵报价。
- 海军的 `World::ship_model` / `quote_ship` 直接按 `Country.dip_tech` 和 `ShipDefinition.dip_tech` 选择已解锁船型。C01 更新等级后使招募及造船报价重新求值，现有建造订单与舰船仍保留原型号，不需要增加第二套解锁规则。
