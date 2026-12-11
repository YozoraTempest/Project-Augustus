# M2C-01 科技研究

- EU4 1.37.5 的三条科技表提供历史年份、思潮预期、理念槽和已有消费方的修正。报价使用 `PS_ADVANCE_TECH`、`TECH_AHEAD_OF_TIME` 和 `TECH_TIME_COST`，分列基础价、超前代价和按当前等级历史年份增加的时代代价。思潮、邻国折扣和理念折扣不计价。[原版科技费用规则](https://eu4cn.win/?p=46#%E8%8A%B1%E8%B4%B9)
- `World::quote_technology` 用于玩家和和平 AI。`AdvanceTechnology` 只接受下一级，重报价之后才扣点，回执返回系别、等级和实付。按当前等级计算 Technology 来源，不叠加开局副本。存档保留 v4，规则由加载内容提供。
- ADM 解锁已支持建筑和理念槽资格。DIP 使用现有的舰型和造舰报价，受理的订单和已建舰船不换型。MIL 复用 `OpeningMilitary::resolve` 的科技和兵种组规则，刷新国别军事参数并填补首次解锁的兵种槽。既有兵种选择、受理中的招募和在役团模型不更换。

## 复查

- Windows 用本机原版运行 `cargo test --release --locked -p augustus-eu4 --test technology`，设置 `AUGUSTUS_EU4_DIR`。两项通过，覆盖三系购买、陈旧报价、跳级、缺点、建筑、炮兵、舰型、理念槽、原订单和 v4 恢复，以及英格兰 AI 自行购买。锁步用例 `technology_purchase_replays_once_from_v4_content` 比较主机和副本的回执与存档，包含同帧重复下单到最高等级只扣一次点数。
- Godot 4.7.2 设置 `AUGUSTUS_TEST_EU4_DIR` 后运行 `res://tests/m2c_technology_smoke.gd` 通过。通过国家标签打开原版科技页，把测试模板的研究按钮移动 18 px 并去掉可选文字，用鼠标操作三系并检查回执、点数和存读档。本机原版全量 `headless_smoke` 复现历史调试 1 项和外交 8 项失败，与科技专项结果分开记录。

## C02 交接

由 `CountryMilitary::unit` 、`quote_recruitment` 和 `AdvanceTechnology` 测试不可造炮→购买 MIL 7→造炮→围城。C01 只刷新科技数值和首次解锁，不接主动换装。C02 可在同一内容规则上加入候选和显式选择，并为换装时的旧团、进行中战斗和已受理订单定义实效。C03 读取 `World::idea_group_slots`。
