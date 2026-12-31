# EU4 静态声明审计

在仓库根用 Git Bash 运行。普通 CI 随工作区测试执行原创场景，无需安装 EU4。

```bash
cargo test --locked -p augustus-eu4 --test static_coverage
cargo clippy --locked -p augustus-eu4 --test static_coverage --example static_coverage -- -D warnings
out=$(mktemp -d)
cargo run --locked -p augustus-eu4 --example static_coverage -- tests/fixtures/mini_eu4 "$out/mini.json"
cargo run --locked -p augustus-eu4 --example static_coverage -- "$EU4_GAME_DIR" "$out/game.json"
python scripts/compare_eu4_static.py "$out/game.json" "$OLD_AUDIT/items.csv" "$out/diff.csv"
```

设 `EU4_GAME_DIR` 为安装目录，`OLD_AUDIT` 为含 items.csv 的历史报告目录。最后一步单独运行，加载器和导出均不读取历史表。输出文件须为新文件。报告含本机路径和脚本原值，仅留本机。

导出调用 `RulesPreset::for_installation` 和 `assemble_rules`。有内置 DLC 目录时默认选七包。在输出文件名后可追加 `--pure` 清空 DLC，再以多个 `--dlc=归档相对路径` 指定内容。额外参数为按低到高排列的本地 `.mod` 描述文件，按项目现有依赖与替换规则挂载。例如以下命令使用纯本体加两层 Mod。

```bash
cargo run --locked -p augustus-eu4 --example static_coverage -- "$EU4_GAME_DIR" "$out/layered.json" --pure "$LOW_MOD" "$HIGH_MOD"
```

## 从声明追到结算

建议先看每个字段的 `trace`。例如占领段月荒废可能同时显示旧版“此来源未接入”和新表“装配一致”。旧列只描述普通登记及其既有专用分支，月荒废由独立的土地规则读取。开局没有占领省时只核对每月点数，不能据此判断是否发生过结算。

|字段|读法|
|---|---|
|`last_layer_block`|同名段按层、路径、段序取最后一段的结构结果。路径被同名文件遮盖或被目录替换的文件已经不可见。|
|`order`、`selection`|对应读取器的选择。Path 按虚拟路径，Layer 先按层再按路径。Key 跨段继承，Block 用末段替换，First 取首项，Last 取末项，All 保留多项。战斗的 FirstValid 取首个可解析数值。|
|`provider`、`scope`、`unit`、`actual`、`assembly`|从本次世界的对应规则字段、类型化表或来源索引读取。数值按声明单位对齐，表项保留类型化平值或千分率。明确的零和缺字段不同。相等只说明该读取方式与规则值一致，缺省同值、别名、截位及重复同值仍需独立反例。|
|`consumer`、`blocker`|可定位的专用读取点及当前限制。即使找到读取点，也要看支持状态、开关和资格。普通汇总明细没有独立终点时该列留空。|
|`eligibility`、`observation`、`sample`|资格与观测分开。无样本表示本次查询没有找到匹配对象或明细，未检查表示没有相应查询。明细可为零，正式报价不代表已付款，资源月度预览还可能冻结或触顶。|
|`timed`、`timed_blocker`|当前脚本实例按国家、省份分别给出一个样本的到期日与同作用域、同来源、同值的明细数。跨目录同名时不归因。到期或移除后重新读当前世界，不继承旧记录。动态强挂不证明自然触发。|
|`reason`|目前能判定的边界。值不一致需要先排查精度、读取顺序与支持条件。未知、未检查、未支持和缺陷分开处理。|

`counts` 同时给出原始字段数 `fields` 和按原始块名与键去重的 `pairs`。可见、结构末段、旧登记胜出、各读取器保留、装配一致、阻断、已定位且未阻断的读取点、有样本及未知分别统计，可能重叠。离线对照表保留前八列，追加旧表和本次旧口径有效标志及各维度，允许读旧 JSON。没有历史有效列时留空。命令行追加 `--timings` 可在标准错误查看挂载、扫描、开局、读取和写出耗时。

占领月荒废按省主、控制者是否存在且不同取样，围城沿用省份的围城状态。贸易中心、投资、巨型工程只取满足当前来源条件并可成功报价的对象。属国用结算的条件求值器统计合格关系。天朝修正核对实际来源索引，信仰与政体资源按具体段、资源和分量检查月度来源，保留抑制与支持诊断。战斗的开关和系数来自当前操练或卫队规则，未执行战斗。

## 读取分类和同配置复查

`reader` 仍按有 `consumer` 且无 `blocker` 统计。它只表示代码中有可走的路径。`requires` 说明路径条件，`eligibility` 和 `observation` 记录当前查询。无资格、显式零、被覆盖、无可归因明细分别保留。输出不执行命令、换席、抽选或月结，`settlement` 保持“未执行”。例如港口许可还需国家资格及空余名额，派系当前份额也不能证明本月某一系数改变了归一后的份额。

`reader_origin` 标记本次读取的来源类别。`gameplay_reader` 统计接入公式的入口，`recognized_reader` 统计工具补识别的入口，`state_reader` 统计通过当前资源明细发现的额外路径。它们是当前报告的计数。要计算相对旧版的增加量，用上面的离线脚本对照含“七包读”的表，按原始段、键去重，只在相同配置下归因。若输入是其他 DLC 组合或 Mod，额外入口还可能来自内容变化。旧 JSON 缺少分类时保留“未分类”。单组多个来源的变化留待逐项复核。

三种气候取在建殖民地的年度人口明细，分离主义和驻军读取省动乱明细，黄金时代热情取有资格国家的当前上限。没有目标时保留安装值。热情上限按点对照，样本单位为毫点。商人受谤取未到期国家实例，强势贸易公司取每个合格区域。主动正增益、超额治理惩罚、月增冻结和触顶各自保留限制。多个同源分量不归给单一声明。

## 宗主、属国与殖民奖励

扫描类型声明时按层、路径处理继承。`copy_from` 同时替换两侧，`modifier_subject = clear` 和 `modifier_overlord = clear` 只清对应侧。普通扣减 `subject_nation` 单独核对。每个命名段按层取末段，段内按映射后的键取末个有效值。工具独立保留引用名，逐类型核对 `economy_rules.subject_benefits` 的 `subject`、`overlord`。即使运行时误删某一侧，也能从声明定位缺项。

以直属属国为入口，调用 `subject_benefit_active` 判断每一侧的当前资格。殖民门槛也取该侧触发条件。国家明细和终点查询使用实际接收方。`relation` 是一条合格关系，`sample` 还要求匹配来源。`eligible_count` 统计关系数，同种类多笔明细保留歧义。陆海军上限、商人和人力容量可见 `sample.result`，维护或税收预算标作预览。总量含其他来源。

只有某类型的整对表都不存在时，宗主才可能回落到 `subject_types.modifier_overlord` 或按虚拟路径装配的 `colony_rules.large_colonial_modifiers`。此时用实际汇总明细核对，旧表拍平后不能还原触发器。若一个字段有多条读取路径，除主路径外检查 `trace.subject`、`trace.overlord`、`trace.overlord_fallback` 和 `trace.subject_missing`。各路径独立标明作用域。汇总计数按字段主路径计算，避免多计。

## 结算边界

- `aggregate` 标记是否取得来源明细。`consumption` 区分终点已查询、预览、未消费、明确未支持、受限和待查。读取点只到汇总时，消费仍可待查。开局只读，`settlement` 恒为未执行。实际余额与订单使用下面的测试单独核对。
- 海军传统私掠效率经 `aggregate_reader` 进入国家汇总。私掠分账须另核对规则启用、任务、节点权重、分配与当月账单。旧护教段不能代替分级规则。信仰收入按宗教、资源、段名匹配月度明细，预览与跨月余额分别取数。
- `accounts` 按当日、机制和资源统计机制合格国家数、实际存行数和可查询余额数。默认余额可以省略存行，支持被阻断时也可能已有机制资格。单国样本另列日期、余额、冻结状态和是否存行。主动正增系数不计作月增，抑制和触顶分别看来源及整月账。月初先更新的政治状态可能改变随后实收。

离线脚本支持历史的“主状态／工具有效”和“五轮／五轮旧口径”列。缺少块行号时仍核对文件与字段行。原始 CSV 列序保留，新增信息追加在末尾。

## 国家状态、地方条件和通胀

`trace.consumer` 表示能定位的读取点，可能只是国家或地方汇总函数。若能定位更具体的下游，另列 `target`。样本从当前国家、省份或账本读取，`precision` 说明对应单位的处理方式。三个常见的判断边界如下。

- **国家状态**。稳定度、正负稳定度、破产、威望、过扩按层整段替换，正统性仍按路径读取。正负稳定度与基础段可能同时向同一键提供相同的来源枚举，此时只报告归因有歧义。威望和传统的普通千分率向零截断，腐败的千分率就近取整。阶层样本的 `bonus_milli` 来自当前阶层实际明细，表示该键汇总千分率乘 100 后的毫点，不能把它按每条来源再加一次。继承人同时显示当前宣称和个人未满一点的余量。固定热忱收入只在信仰月度分解中核对。
- **地方条件**。同组、异组与共和国减免分别取样，水手要求港口。文化与容忍的动乱走专用明细；负容忍税收和商品产量按当前省主读取。合并明细如有多个无法区分的同值来源，不会选取其中一项代替整段。
- **通胀**。顾问和建筑每点费率乘通胀后就近取整，中点取偶。州维护使用精确倍率，按当前账期显示应付额和余量。殖民属国付费升级先截成千分率再把价格截至毫点。旗舰、付费切换与雇佣兵维护不从普通造船、付费升级和雇佣签约推断。过扩与通胀分别列新签约的来源；已付和退款需查在途订单。

## 当前状态与静态声明

- 异端和异教容量按省份现任所有者、国教、省份宗教及两者宗教组匹配。`before_penalty` 为省级原始合计，`capacity` 为国家容量，`result` 直接读取 `province_tolerance`，保留处罚影响。结果低于容量时无法说明上限已触发。
- 和平段按整段覆盖。升降自治分别对照经济表，动乱使用有效冷却期内的 `province_unrest_breakdown`。若两种动作的数值相同，只记录无法归因。陆海军传统列出当前合计和可用的上期账户，上期衰减率可能受当时其他修正影响。
- 雇佣维护区分首都可得的新报价、首个在役合同的签约月价和全军预算。职业度修正按照实际启用区间读取，低段签约和后备、高段围城分别核对。难度、幸运和 AI 身份先核对 `campaign_rules.modifiers` 的同段同键安装值，再以当前席位的同名 `Campaign` 明细取样。未分配控制时只有配置与装配信息。工具不会替观察对象分配席位、重抽幸运或推进日期。
- 派系影响力和特殊配额系数从 `political_rates` 读取。当前份额来自 `government_factions`。特殊陆海配额列容量、队列、在役和空闲，未证明具体港口或兵源可用。当前总量不能反推出单条系数的净贡献。

## 政体资源

`counts.power_defined` 是可由本次政府目录消解的键，`power_assembled` 还须在本段最终声明中找到资源、分量和值。子集 `country_power` 取自已装配的国家段。其 `_blocked`、`_suppressed`、`_available` 分别表示资源支持受阻、支持但全局月增关闭、支持且未受该开关抑制。普通 `blocked` 保留原口径，包含抑制。未阻断仍要检查具体国家的机制资格与基数。俄国现代化在已核实通胀来源时可预览。通胀为零时可以有规则而没有该项样本，来源未核实时仍需查看具体阻断。

国家段使用当前资源索引与国家实时比例，乘后舍入至微点。传统的月度预览读取当前传统，月结使用同日衰减前余额并向零截至毫点。海军传统的私掠效率明细不能证明私掠收入。`kind` 为 `monthly` 时，`sample.source` 是本来源分量，`projected_delta` 是整个账户预计变动，冻结或触顶都可能使它为零。`kind` 为 `gain` 时，`gain_total` 是主动正增的合计系数，不计入月增。冻结和触顶只描述样本账户。

若要核对跨月实收，可用有 Domination 的本地安装运行下列测试。测试使用独立国家和当前安装目录的实际机制，每次只撤下一个自动来源，再比较下月余额及微点余量。开局导出本身不会推进日期。

```bash
cargo test --locked -p augustus-eu4 --test static_coverage -- --ignored --nocapture real_country_power_rows
```

## 旧版字段与样本

- `selection` 和 `date` 限定内容与时点。文件可解析但开局被拒绝时，导出仍记录声明和 `opening_error`，命令返回失败。挂载失败或语法破损会直接中止。
- `blocks` 只列 VFS 可见文件中的顶层对象，保留空段。按层、虚拟路径、块行与块序号、字段行与字段序号定位。行和序号从 1 开始。嵌套值的 `raw` 为 null，不当作标量。无声明与显式 0 分开。
- `binding` 直接取自生产 `resolve_binding`。占领、围城、荒废、繁荣、同文化组、非接纳文化、共和国减免以及正负容忍段查询 Province，其余查询 Country。省级段和厌战段保留未接入字段的作用域，其余未登记时作用域留空，领域可能另有入口。`ordinary` 来自普通解析器，flat 是平值，permille 是换算后的千分数，null 表示普通读取未得到值。专用 `unit` 单列。
- 生成资源键用最终政体目录消解。查看 `mechanic_id`、`power_id` 和 `binding` 区分具体机制、资源及 Monthly/Gain。前者的 `amount_micro` 是每月微点，后者是相对增益的百万分数。`effective` 表示声明在覆盖后保留，`power_supported` 和 `first_block` 表示资源支持判断。实际入账还取决于本国当日改革、可用条件、冻结、全局月增开关和边界。省级文化段或尚未装配的段不会自动产生国家收入。
- `subject_nation` 的固定年税、陆军和海军上限按层取末段。`matching_entries_0_1_many` 逐类型记录开局国家中匹配来源与数值的明细为零条、一条及多条的国家数。宗主和属国可能同时具有同值的 `SubjectStatus`，多条时需核对具体来源。`sample` 显示一个匹配国家的月税预算或最终上限，月账需推进到月初另查。
- `override` 只解释已跟踪的读取器。LayerKey 按层逐键扩展，LayerBlockFirst 和 LayerBlockLast 按层取末段中的首项或末个有效项，PathBlockLast 按路径取末段末个有效项，PathBlockAll 保留路径末段内全部有效项。末段缺键也会清除前段。字段以生产规范键及归属区分别名。`effective` 仅标识上述规则的胜出者。未核清的领域不猜测优先级。
- `status` 默认只到定义可见。专用数量核对实际规则值及普通表排他性。国家年税、普通基础与和平还要求合格国家的 `country_modifier_breakdown` 中对应作用域、来源、值恰好一次。观察见 `observed`、`sample`、`consumer`。占领地方税要求交战双方的有效城市，记录省份、所有者、控制者、地方明细匹配数与省年税。单个开局最多标为已装配，未能挑出合格对象时不升级。属国年税和两项军限按当前关系与可求值的条件取样，未支持的触发条件仍须单独核查。稳定度与威望等的来源明细见 `trace`。
- 占领、围城、荒废和繁荣四块的 `trade_goods_size_modifier` 各自按 LayerBlockLast 装配。无合格省份时只核对声明千分数。存在样本时记录地方贡献、年产量、年贸易价值和生产收入。荒废样本记录缩放后的实际贡献，公式及边界另由贸易与月结测试验证。
- `inflation` 下三类陆军招募费、四类造船费、`colony_cost_modifier`、`fort_maintenance_modifier`、`embracement_cost` 和 `mercenary_cost` 从同一个生效段分别读取，单位均为每点通胀的费用千分率。无通胀时只核对系数，有通胀时按键核对乘后截位的通胀明细。`consumer` 指向对应报价，实际付款由订单、接纳命令和月账测试验证。殖民费用优先采样正在殖民的国家并显示月费。月费为零可能是没有在建殖民地或折扣抵消。
- `war_exhaustion.global_unrest` 按每点厌战的动乱平值导出。无厌战开局只能核对系数。有厌战时核对国家明细中按当前毫点缩放的贡献，系数为零时应无该来源条目。同块的 `global_trade_goods_size_modifier`、`manpower_recovery_speed`、`sailors_recovery_speed`、`global_regiment_recruit_speed`、`global_ship_recruit_speed`、`core_creation` 和 `siege_ability` 按每点厌战的千分率导出，有样本时比对即时来源合计。满池的人力实际可恢复量为零。
- `occupied`、`under_siege`、`devastation` 中的 `local_institution_spread` 各按末段覆盖。报告列出接收省、所有者、来源贡献与地方合计，月增及传满日期由传播用例核对。
- `devastation` 的地方开发费、补给上限、友敌地方移速按满值千分数登记，样本对照当前荒废比例。`prosperity` 按省主和地区检查满繁荣，地方开发费以千分数表示，月自治以每月固定点数表示。移速样本仅表示该省的候选系数，实际行军还取决于进入方和控制方的关系。
- `occupied` 和 `devastation` 各自的 `local_manpower_modifier`、`local_sailors_modifier` 按末段覆盖。报告区分合格城市与港口，列出地方贡献、省主容量和水手余额。没有合格省份时只核对系数，月度实收由跨月用例另验。
- 历史序号为旧表去掉表头后从 1 开始的数据行号。按原始块键关联，再区分本体文件及行号一致、同名其他声明、新增和缺失。重复声明可对应同一历史序号。位置相同也不保证数值相同。旧主状态只作对照，#312 已修国家年税，#311 涉及的 61 个脚本组合仍需分别复测。

## 验证边界

以下证据只适用于对应原创用例通过的版本。真实内容不会继承原创用例的等级。

|测试|证据与反例|
|---|---|
|capacity_bases_leave_independent_faith_and_peace_bonuses_intact|路径接通。RIV 基础 3、国教 2、和平 4，逐项改变，和平合计 9、战时 5，明细分别为 6、2。国教与和平抵消时保留两条来源。兼容表有值也不重入。议题只断言基础和独立加成，正式抽取由议会测试验证。|
|occupied_tax_uses_only_the_winning_province_block_during_war|同一控制关系先和平再交战，核对覆盖层、同路径、替换目录、非法与零值、地方明细、钳零、省年税和生产收入。军队攻陷、收复和跨月读档另见 opening_tax。|
|tradition_powers_follow_the_active_reform_and_current_country|LayerBlockAll 按层序再按路径选末段，保留其中全部有效声明，替换目录后重算来源。核对海陆传统独立贡献、资格撤销、冻结、改国号与实际月结。|
|layered_tax_tracks_one_winner_and_the_independent_global_source|行为验证到月预算报价。两层反转、同路径替换、同文件重段、目录替换，核对独立基础年税、国家年税、利率别名及未知键。月结和资格撤销另见 opening_tax。|
|inflation_uses_last_layer_block_without_replacing_other_infantry_discounts|同段步兵与殖民键共同生效，分层、缺省、零和独立折扣分别核对。|
|colony_ai_reserves_the_adjusted_price_before_dispatch|荒废恢复后的生产预算与实收一致。同一月结余下，费率变化决定是否向可达地点派人，在途不扣款。|
|colony_inflation_follows_last_visible_block_and_preserves_independent_rates|同路径、层序、整段替换、目录替换、非法与零值、独立折扣和零下限。|
|inflation_prices_active_colonies_once_and_survives_monthly_settlement|逐地超额、名额变化、召回、成城、放弃、当日预算、账本与月初结算。小数通胀下同时验证步兵实付、殖民月费、脚本年收入与荒废恢复前后的贸易和生产账期。对照天命和政体资源的期初读数、跨月余数、存读、失去资格及随机流。|
|exhaustion_tracks_current_owner_points_and_winning_block|改变层序、路径、末块和厌战值，比较国家、三个本国省份和外国省份的动乱以及声明导出。|
|exhaustion_is_live_for_commands_but_only_monthly_for_rebel_progress|同日脚本条件、转让后归属、读档和月初派系进度。|
|war_exhaustion_survives_seat_updates_and_identity_changes|无宣战理由时产生的厌战在席位与改国号后各贡献一次。|
|exhaustion_project_rates_are_independent_and_replace_the_whole_block|逐键比较末块、显式零、缺键、非法值和独立理念对报价与围城能力的影响。|
|exhaustion_locks_paid_land_and_sea_dates_across_month_end_and_restore|同一场景验证通胀改价和厌战改期、已付队列、撤销退款、席位可见性和读档后的实际交付。|
|real_exhaustion_project_times|本机七包开局检查四项厌战来源、步骑和四类舰船的工期。|
|coverage_distinguishes_zero_removal_and_invalid_capacity_from_double_counting|覆盖检查自身的反例。模拟 DLC 和 Mod 反向文件名，验证有键继承和整段清除、零、非法、明确未支持，用公开规则分别丢掉专用值和恢复普通表重复，检查两种诊断。|
|named_benefits_follow_both_sides_and_current_conditions|反向层序与路径、继承、清除、条件引用、关系撤销、城市数门槛及宗主表缺项，核对双方陆军上限。|
|privateering_aggregate_does_not_imply_a_payout|海军传统增减前后只查国家私掠效率，未启用任务时保留分账阻断。|
|heathen_capacity_tracks_the_current_owner_and_province_religion|异教容量为零和非零时，同时核对国家汇总与省份实际容忍。|
|cooldown_unrest_is_scoped_to_the_active_action_and_expires|自治升降和冷却截止日的动乱。|
|campaign_entries_follow_the_actual_roster_without_assigning_an_inactive_source|未分配控制、玩家与 AI 互换后的困难和幸运来源。|
|political_coefficients_keep_shares_separate_from_the_current_quota|传统衰减、派系月初份额与实时武士配额。|
|professionalism_requires_the_range_and_contract_cost_is_not_live_upkeep|未启用职业度、商定月价、在役预算和报价。|
|joint_real_subject_prices_and_wartime_income|七包法国两期账单，交叉对照派系效果与负容忍商品系数。|
|real_fervor_separates_peace_income_from_deferred_sources|七包开局先只改国教，再按有地国家国教重新初始化可用宗教。单独撤下和平收入，比较跨月热忱实收。|

原版对照需要在相同版本、内容与资格下记录原版实机结果。该工具只运行项目引擎。

## 扩展读取器

先定位真实装配位置与使用该值的函数。普通登记继续走 `resolve_binding`，独立数值在 `scalars.rs` 读取最终规则并指定替换方式与单位，按键表或声明列表在 `tables.rs` 使用生产解析器和实际条目。不要把仅解析到的同名键当成来源。若新领域保留多个同名值，按生产规则区分它们，无法唯一归因时只报告列表。

在 `samples.rs` 匹配具体来源与作用域，在 `quotes.rs` 调用公开报价。新资源提供者应从安装后的目录或索引查询，按资源与增量类型分别匹配，保留资格、抑制、冻结与边界。不要复制玩法计算。在 `tests/static_coverage/readers.rs` 使用原创 Mod 对照错层、缺键、同名同值、资格撤销和修改后的规则，确认诊断会随输入变化。

## 地方、战争与政体来源

城市和核心共用 `economy_rules.local_yields`。按省主的州与核心等级选来源，税款另列收税方，年税和每月人力恢复来自现有查询。驻军按城市与基础人力分别查明细，建筑要塞和首都分别列出。封锁分港口覆盖率与全国受封锁比例，战争税预算和应付军点只在战时开征后给出。

`country_basis` 来自国家资源基数表，`unverified_sources` 和 `first_block` 分别表示未核实的静态段和资源的首个阻断。名额的 `comparison` 用脚本的微点精度比较接收方全国用量与容量，是否完成任务由执行结果判断。私掠的 `privateering` 单列首个符合条件的舰队、该国基数及节点预计分账，与当前派系账户分开，样本的国家可能不同。离线报告不代替席位查询或月账。

扩建的 `site` 单列省主、已建层、当前生效层、操作序号和升降级报价。降到零级仍有操作序号，不代表尚有修正或可退行政点。按扩建专用解析器读取每级效果，例如驻军增长为千分率，而城市和基础人力的同名字段为平值。报告优先取有生效层的城市，未扩建时保留报价与层数，不产生来源明细。端口、围城、项目和建筑另需符合各自条件，空结果不证明已经执行。

## 动态引用与分配置对照

末段上的 `script` 来自本次开局的脚本目录与有效属国定义。层序、同路径遮盖和目录替换先由内容栈处理。脚本目录登记只说明有这个名称，可能只含生成资源或历史链接。先排除 `collision`，再查 `unsupported`、`invalid` 和该键自己的 `trace`。跨目录同名不归因。普通的国家和省份限时明细仍看 `timed`，并非所有授予都走脚本树。

`references` 列出决议、事件、钩子、政府交互、资源端点、改革、天命易主、外交和条约的直接编译引用。会遍历条件和随机分支，不执行分支，不展开调度事件。切换作用域时保留未确定的对象。添加的 `days` 为空表示无固定期限，撤销另列。天命专用钩子和原钩子可能描述同一动作。政府交互的 `first_block` 来自目录，`eligible_count` 是当前有机制资格的国家数，`available_count` 是其中报价可用的国家数。样本的 `block` 是当日报价限制。交互可以执行也不保证具体分支或键可用。引用、报价和脚本登记都不单独增加读点。

- 资源预览和增益系数可同时带有可归因明细。主动正增系数单列 `gain_reader`，不计入月度预览。方向限制见 `direction`。属国年税的月预算为预览，陆海军上限为查询。
- 海军陆战队许可须有对应合同。名额比例为正时独立计算容量，只有许可时可出现零配额。单位和扩建关联报价看 `related_quote`，不能用报价存在推断这个字段参与定价。
- 革命目标的非正当要求只见汇总时保留 `aggregate_reader`。宣战稳定度与和谈的扣付边界见 `payment`。开局导出始终不执行支付。
- 本机测试 `real_focus_switch_removes_the_old_modifier_without_linking_unknown_keys` 使用真实政府交互和共享冷却到期日，直接按日期切换，不模拟中间年份。`real_revolution_aggregate_and_marine_permission_do_not_imply_payment_or_slots` 分开核对全包汇总与名额。

将同名 JSON 放在两个独立目录，每个文件对应一个内容配置。先导出再离线对照。旧报告无需重新生成。

```bash
python scripts/compare_eu4_static.py --matrix "$CURRENT" "$PREVIOUS" "$OUT/pairs.csv"
python scripts/compare_eu4_static.py --read-column 全包读 "$CURRENT/full.json" "$OLD_AUDIT/items.csv" "$OUT/full.csv"
```

`--matrix` 逐个读取当前目录里的 JSON，要求历史目录有同名文件，DLC 和 Mod 顺序相同。每配置按原始段名和键去重，各读取路径独立核对，保留结构末段与跨段继承的区别。路径数组依次为选择、装配、提供者、作用域、规则值、阻断、资格、观测、消费、下游、扣付边界、方向、限时实例、关联报价。开局失败与声明变化单列。历史 `reader_origin` 描述读取器分类，不能据此推断两次导出间新增了玩法。新增读点还须分别核实规则变化、实际操作与余额。单份历史 CSV 仍默认使用七包读列。

### 资格、报价和实账

- `registered_basis` 包含省份汇总到国家账户的基数。`country_power` 仍只标原国家登记。异组未接纳省份带来的资源变化计入省主，不能把本省水手明细再次加到国家账户。治理超限的主动增益和月增分开核对。
- 气候、冬季与季风按开局日期取样，未启用 Dharma 仍可能有季风声明。移动样本统一给出距离 30、速度 1 的单段估时。地方思潮和叛乱度按当前城市、州与传教任务取样。首都州费保留原倍率、月预算及余量。
- 共享思潮只查有效接收国的首都和当前传播对象。拒绝护教只查实际限时实例。天命易主的脚本钩子与战争入口是同一次授予。应在独立副本执行命令，比较截止日、双方账户与读档后的增量。
- 旗舰名额含在建订单。舰队俘获的外舰保留建造国。强攻、登陆的团属性见 `target`，不能由征募报价推断强攻伤亡或登陆工期。和谈与宣战的 `payment` 指出扣付主体。即使对当前战争取得报价，导出的 `settlement` 仍为未执行。
