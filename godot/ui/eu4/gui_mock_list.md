# EU4 UI binder status

对局界面由 `godot/ui/runtime/` 负责加载 EU4 .gui 声明，并由三个薄 Binder 按控件名称绑定真实会话数据。

- 顶栏的国库、人力与财政提示读取 AugustusSession 的国家状态。
- 时钟 Binder 读取当前日期、暂停状态与游戏速度，并在控件缺失时使用最小原生状态条。
- 尚未接入模拟核心的指标显示 —，悬停提示标明对应的 M1/M2 接入阶段。
- 省份主视图只绑定省份信息，建造、招募、军队编组、宣战与和谈继续由 province_info_panel 提供完整入口。
