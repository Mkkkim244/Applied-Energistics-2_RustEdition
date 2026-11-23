# 应用能源 2（Applied Energistics 2）1:1 贴图还原与玩法对等验收矩阵

本文档定义《应用能源 2（AE2）》Horizon `9f42064`（Minecraft `26.3`）Rust 重构工程的 **像素级美术还原标准**、**全量内容资产清单** 与 **玩法测试验收矩阵**，作为 `xtask/src/upstream_sync.rs`、`tools/verify_upstream_art.py` 与 `e2e/` 套件的唯一真值基准。

---

## 一、 上游固定提交基线与许可合规声明

| 来源分支 | 固定 Git Commit SHA | 目标版本 | 拉取子路径与用途 |
| :--- | :--- | :---: | :--- |
| **`main`（主干核心）** | `e7103ceccb3bcc75e9af6ad66fa83d683f811c4c` | **MC `26.3`**<br/>(`NeoForge 26.3.0.100`) | `src/main/resources`、`src/generated/resources`、`guidebook/` —— 全量 `615` 张原版贴图、`41` 份 `.mcmeta`、`54` 份 `screens/*.json`、`551` 模型、`364` 物品、`556` 配方、`101` 战利品表、`85` 标签、`19` 语言与 `295` 指南 |
| **`1.21.1`（兼容辅源）** | `67d2a9b081e1b464da8431fbfd48b11a7a36eb92` | MC `1.21.1` | 核对跨整合包配方/矿辞差异，确保与 1 号/2 号模组 `1.21.1` 风格数据包兼容 |
| **`rv6-1.12`（经典超集）** | `5554ba903e74c2980b2e395c78555b40fc379e80` | MC `1.12.2` | 仅按需提取 `pure_*_crystal` / `*_seed`、经典 `grindstone` 与 `security_station` / `biometric_card` 贴图与模型供可选经典开关使用 |

> [!NOTE]
> **上游署名为必留交付项**：交付包 `ae2.hmod` 与仓库根目录完整保留代码（LGPLv3）、API（MIT）、贴图与模型（**CC BY-NC-SA 3.0** — Ridanisaurus Rid, AlgorithmX2 et al）、翻译文案（**CC0 1.0**）及指南点击音效 `guide_click.ogg`（**CC BY 4.0** — EminYILDIRIM）声明。上游资源按需浅拉至 `.gitignore` 忽略的 `.cache/upstream/`，仅在本地构建包时打包。

---

## 二、 9 大类原版贴图、动画与渲染还原矩阵（`615` PNG + `41` `.mcmeta`）

### 2.1 全量纹理文件分布核验表（对照提交 `e7103cec`）

| # | 资源目录（`assets/ae2/textures/...`） | PNG 数量 | 核心视觉资产与还原技术路径 |
| :---: | :--- | :---: | :--- |
| **1** | `block/`（含根目录静态与动画块） | `128` | ME 控制器（在线/启动/冲突 3 态 + 列/角连接贴图）、4 阶赛特斯母岩与 4 阶石英簇、压印器、充能器、生长加速器、震动室、聚合器、接口、样板供应器、分子装配室、量子环/连接室、能量单元/致密能量单元、气象石/陨石砖、荧光石英灯 |
| **2** | `block/chest/`、`block/drive/`、`block/crafting/`、`block/generics/`、`block/glass/`、`block/spatial_pylon/`、`block/debug/` | `79` | • `chest/`(`13`)：陨石箱与 ME 箱子箱盖/面动态槽指示灯<br/>• `drive/`(`5`)：10 槽驱动器面板 + 按元件空/绿/橙/红状态绘制独立 LED<br/>• `crafting/`(`23`)：1k–256k 合成存储器/加速器/监视器 CTM 连体边框<br/>• `glass/`(`20`)：石英玻璃 16 向 CTM 连接边框<br/>• `spatial_pylon/`(`9`)：空间塔沿轴向端面/中段 CTM 与脉冲发光<br/>• `generics/`(`5`) + `debug/`(`4`) |
| **3** | `part/`（非线缆部件表面/底座/屏幕贴图） | `65` | 30 类非线缆总线部件（石英纤维、开关总线、线缆锚、明/半暗/暗照明面板、输入/输出/存储总线、存储/能量发信器、成型/破坏面板、标准/合成/样板编码/样板管理终端、存储/转换监视器、接口/样板供应器面板、能源接收器面板、6 种 P2P 隧道贴图） |
| **4** | `part/cable/**`（17 色线缆家族与通道光带） | `167` | `glass`(`17`)、`core/glass`(`17`)、`covered`(`17`)、`core/covered`(`17`)、`smart`(`27`)、`dense_covered`(`17`)、`dense_smart`(`28`)、`core/dense_smart`(`17`) —— 使用下节 `AEColor` 精确三阶 RGB 矩阵着色，智能/致密智能线缆按已占频道数点亮全亮通道灯 |
| **5** | `item/`（含 `item/debug/` 与 `item/unused/`） | `130` | 赛特斯/福鲁伊克斯/下界石英工具、无线/便携终端、1k–256k 元件外壳与成品、压印模板、样板（空白/合成/处理/锻造/切石）、9 种升级卡、17×2 染色/发光染色球、物质炮、熵变操纵器、调色器、充能手杖、陨石罗盘、指南 |
| **6** | `guis/`（原版 256×256 GUI 背景底图与图标图集） | `38` | 终端、合成终端、样板编码/管理、驱动器、压印器、接口、样板供应器、总线、发信器、元件工作台、空间 IO 端口、量子桥、网络工具/状态、石英切割刀、震动室、聚合器等全部屏幕底图与按钮图标图集 `states.png` |
| **7** | `gui/sprites/` & `gui/sprites/guide/` | `11` | `button.png` / `button_disabled.png` / `button_highlighted.png` / `vertical_buttons_bg.png`（带 `.png.mcmeta` 九宫格伸缩切片）及指南导航精灵图 |
| **8** | `entity/`（村民职业皮肤） | `2` | `villager/profession/fluix_researcher.png` 与 `zombie_villager/profession/fluix_researcher.png` |
| **9** | `particle/`、`patchouli/`、`white.png` + `main/resources/logo.png` | `5` | 充能/能量粒子帧动画 `energy.png`（带 `.mcmeta`）、纯白遮罩 `white.png` 与包徽标 |
| **总计** | **`assets/ae2/textures/**`（打包进 `.hmod`）** | **`615`** | 另加仓库顶层 `logo.png` 与 `client/web/{favicon,logo}.png` 共 `618` 张仓库内 PNG |

### 2.2 `41` 份 `.png.mcmeta` 帧动画与九宫格精灵图全清单

打包校验器要求 `41/41` 逐字节留存，由 Horizon 内容引擎或 `ae2_native` UI 渲染器直接消费：
- **动画方块（`24` 份）**：`controller_lights`、`controller_column_lights`、`crg`、`crg_emissive`、`fluix_block` / `_center` / `_empty` / `_h` / `_v`、`growth_accelerator_side_on` / `_top_on`、`molecular_assembler_lights`、`mysterious_cube_{bottom,core,side,top}`、`quantum_ring_light` / `_corner`、`spatial_anchor_{front,side,top}_on`、`vibration_chamber_{back,front,top}_on`。
- **动画物品/部件/粒子（`13` 份）**：`annihilation_core`、`formation_core`、`certus_quartz_crystal_charged`、`charged_staff`、`fluix_crystal`、`fluix_dust`、`fluix_pearl`、`paint_ball_shimmer`、`quantum_entangled_singularity`、`singularity`、`part/annihilation_plane_on`、`part/formation_plane_on`、`particle/energy`。
- **GUI 九宫格精灵图（`4` 份）**：`gui/sprites/{button, button_disabled, button_highlighted, vertical_buttons_bg}.png.mcmeta`。

### 2.3 `AEColor` 17 色线缆与发光体精确 RGB 矩阵（源自 `AEColor.java`）

`cable_render.rs` 与 `item_tint` 严格锁定上游三阶着色值（`blackVariant` / `mediumVariant` / `whiteVariant` + 文本对比色），保证智能线缆与端子面板色泽与原版 100% 一致：

| `AEColor` | 注册前缀 | `blackVariant` (`TINT_DARK`) | `mediumVariant` (`TINT_MEDIUM`) | `whiteVariant` (`TINT_BRIGHT`) | 对比字色 |
| :--- | :--- | :---: | :---: | :---: | :---: |
| `WHITE` | `white` | `0xB4B4B4` | `0xE0E0E0` | `0xF9F9F9` | `0x000000` |
| `LIGHT_GRAY` | `light_gray` | `0x7E7E7E` | `0xA09FA0` | `0xC4C4C4` | `0x000000` |
| `GRAY` | `gray` | `0x4F4F4F` | `0x6C6B6C` | `0x949294` | `0x000000` |
| `BLACK` | `black` | `0x131313` | `0x272727` | `0x3B3B3B` | `0xFFFFFF` |
| `LIME` | `lime` | `0x4EC04E` | `0x70E259` | `0xB3F86D` | `0x000000` |
| `YELLOW` | `yellow` | `0xFFCF40` | `0xFFE359` | `0xF4FF80` | `0x000000` |
| `ORANGE` | `orange` | `0xD9782F` | `0xECA23C` | `0xF2BA49` | `0x000000` |
| `BROWN` | `brown` | `0x6E4A12` | `0x7E5C16` | `0x8E6E1A` | `0x000000` |
| `RED` | `red` | `0xAA212B` | `0xD73E42` | `0xF07665` | `0x000000` |
| `PINK` | `pink` | `0xD86EAA` | `0xFF99BB` | `0xFBCAD5` | `0x000000` |
| `MAGENTA` | `magenta` | `0xC15189` | `0xD5719C` | `0xE69EBF` | `0x000000` |
| `PURPLE` | `purple` | `0x6E5CB8` | `0x915DCD` | `0xB06FDD` | `0x000000` |
| `BLUE` | `blue` | `0x337FF0` | `0x3894FF` | `0x40C1FF` | `0x000000` |
| `LIGHT_BLUE` | `light_blue` | `0x69B9FF` | `0x70D2FF` | `0x80F7FF` | `0x000000` |
| `CYAN` | `cyan` | `0x22B0AE` | `0x2FCCB7` | `0x65E8C9` | `0x000000` |
| `GREEN` | `green` | `0x079B6B` | `0x17B86D` | `0x32D850` | `0x000000` |
| `TRANSPARENT` | `fluix` | `0x5A479E` | `0x915DCD` | `0xE2A3E3` | `0x000000` |

### 2.4 动态方块模型、CTM、WGSL 着色器与 `54` 份 `screens/*.json` 对齐项

- **CTM 连接纹理方块**：`controller`（离线/在线/冲突 3 态 + 柱体连体）、`crafting_unit` / `crafting_accelerator` / `crafting_storage_{1k..256k}` / `crafting_monitor`（成方连体金属边与监视器面板显示）、`quartz_glass` & `quartz_vibrant_glass`（全包玻璃连体去框）、`spatial_pylon`（X/Y/Z 轴向三段连接）、`fluix_block`（脉动能量连接）。
- **BlockEntity 实时动画与 WGSL**：`drive`（10 个独立元件槽状态灯：空=熄灭 / 有空闲=绿 / 满种类=橙 / 全满=红 / 离线=黑）、`me_chest`（顶面/侧面指示灯 + 内部槽位渲染）、`inscriber`（上下压头合拢动画 + 物品渲染）、`charger`（悬浮旋转物品 + 能量弧）、`crank`（转动角速度插值）、`sky_stone_chest`（开箱盖翻折）、`sky_stone_tank`（透明内液柱高度）、`quantum_link`（WGSL 中心紫光能量球体渲染）、`paint`（17 色墙面涂鸦贴片）。
- **动态物品模型属性（`Hooks::item_model_property`）**：`meteorite_compass`（指向最近未开采陨石 32 帧偏角）、`energy_cell` / `dense_energy_cell`（电量充盈度渐变）、`*_cell_*`（LED 状态指示：空/有数据/种类满/容量满）、`color_applicator`（当前选中染料染色尖端）、`facade`（在物品栏与手持态嵌套绘制目标方块模型）。
- **`54` 份 `assets/ae2/screens/*.json` 样式全集**：覆盖 `common/{common, palette, player_inventory, toolbox, terminal_toolbox}`、`terminals/{base_terminal, terminal, crafting_terminal, pattern_encoding_terminal, pattern_access_terminal, portable_item_cell, portable_fluid_cell, wireless_terminal, terminal_settings}`、`terminals/encoding/{crafting, processing, smithing_table, stonecutting}` 及全部机器界面（`annihilation_plane`, `cell_workbench`, `condenser`, `craft_amount`, `craft_confirm`, `craft_error`, `crafting_cpu`, `crafting_status`, `drive`, `energy_level_emitter`, `export_bus`, `formation_plane`, `import_bus`, `inscriber`, `interface`, `io_bus`, `io_port`, `key_type_selection`, `level_emitter`, `me_chest`, `molecular_assembler`, `network_status`, `network_tool`, `pattern_provider`, `priority`, `qnb`, `quartz_knife`, `schema`, `set_processing_pattern_amount`, `set_stock_amount`, `sky_chest`, `spatial_anchor`, `spatial_io_port`, `storage_bus`, `vibration_chamber`, `wireless_access_point`）。

---

## 三、 玩法与内容全量对等清单

### 3.1 内容注册规模全覆盖（对齐 `AEBlocks.java` / `AEParts.java` / `AEItems.java`）

| 领域 | 数量 | 关键覆盖清单（与上游 `ae2:*` ID 1:1 对齐） |
| :--- | :---: | :--- |
| **方块（`AEBlocks`）** | `102` | `flawless/flawed/chipped/damaged_budding_quartz`、`small/medium/large_quartz_bud`、`quartz_cluster`、`matrix_frame`、6 款 `certus_quartz` 装饰块 + `quartz_glass` + `quartz_vibrant_glass` + `quartz_fixture`、`fluix_block`、4 款 `sky_stone` 装饰块 + 各阶 Stairs/Slab/Wall、2 款 `sky_stone_chest`、`sky_stone_tank`、`mysterious_cube`、`not_so_mysterious_cube`、`inscriber`、`wireless_access_point`、`charger`、`tiny_tnt`、`quantum_ring`、`quantum_link`、`spatial_pylon`、`spatial_io_port`、`spatial_anchor`、`controller`、`drive`、`me_chest`、`interface`、`cell_workbench`、`io_port`、`condenser`、`energy_acceptor`、`crystal_resonance_generator`、`vibration_chamber`、`growth_accelerator`、`energy_cell`、`dense_energy_cell`、`creative_energy_cell`、8 款 `crafting_*` 方块、`pattern_provider`、`molecular_assembler`、`light_detector`、`paint`、`cable_bus`、`crank`、4 款 `debug_*` 方块 |
| **线缆总线部件（`AEParts`）** | `35` 类<br/>（`115` 物品） | 5 色系×17 `AEColor`（`glass_cable`, `covered_cable`, `smart_cable`, `covered_dense_cable`, `smart_dense_cable` 共 85 项） + `quartz_fiber`、`toggle_bus`、`inverted_toggle_bus`、`cable_anchor`、`monitor`/`semi_dark_monitor`/`dark_monitor`、`storage_bus`、`import_bus`、`export_bus`、`level_emitter`、`energy_level_emitter`、`annihilation_plane`、`formation_plane`、`pattern_encoding_terminal`、`crafting_terminal`、`terminal`、`storage_monitor`、`conversion_monitor`、`pattern_provider`、`interface`、`pattern_access_terminal`、`energy_acceptor`、`{me,redstone,item,fluid,fe,light}_p2p_tunnel` |
| **独立物品（`AEItems`）** | `249` 独立<br/>（共 `364` 描述符） | Certus/Nether Quartz 斧/锄/铲/镐/剑/扳手/切割刀；Fluix 锻造模板+五件套；`entropy_manipulator`、`wireless_terminal`、`wireless_crafting_terminal`、`charged_staff`、`color_applicator`、`matter_cannon`；`portable_{item,fluid}_cell_{1k..256k}`；`network_tool`、`memory_card`、`facade`、`blank_pattern`、`{crafting,processing,smithing_table,stonecutting}_pattern`；17×2 `paint_ball`/`lumen_paint_ball`；`meteorite_compass`；原料（Certus/Charged/Dust, Silicon, Matter Ball, Fluix Crystal/Dust/Pearl, 5 压印模板/4 电路板/3 处理器, 9 升级卡, 3 空间组件, 5 存储组件, 2 元件外壳, Wireless Receiver/Booster, Formation/Annihilation Core, Sky/Ender Dust, 奇点/量子缠绕奇点）；`creative_cell`、`view_cell`、`{item,fluid}_cell_{1k..256k}`、`spatial_storage_cell_{2,16,128}`、`guide`、4 调试工具、`wrapped_generic_stack` |
| **配方矩阵（`recipe/`）** | `556` | 原版合成/烧炼/高炉/锻造/切石 + `ae2:inscriber` + `ae2:charger` + `ae2:entropy`（`heat`/`cool`）+ `ae2:transform`（水/岩浆/爆炸）+ `ae2:matter_cannon` 弹药权重 + 特殊规则（`facade` 任意方框合成、元件升级拆解、合成单元升级） |
| **实体 / 伤害 / 村民 / 指南** | 全覆盖 | `ae2:tiny_tnt_primed`、`ae2:matter_cannon` 伤害类型、`ae2:fluix_researcher` 5 级交易表（`charger` POI）、`295` 份 `GuideME` Markdown & `.snbt` 3D 场景 |

### 3.2 上游 `32` 组 `appeng.server.testplots` → Rust `e2e/` 1:1 映射表

本工程将上游 `src/main/java/appeng/server/testplots/*.java` 全部玩法回归场景 1:1 映射为 `e2e/tests/` 独立自动化验收套件：

| 上游 TestPlot 文件 | 复刻验证的核心玩法场景 | 目标 Rust E2E 测试模块 |
| :--- | :--- | :--- |
| `ChannelTests.java`、`SubnetPlots.java` | 8 频道无控制器、多方块控制器 32 频道/面、超限冲突断电、石英纤维纯传能隔离、双开关总线 | `e2e/tests/t01_channels_subnets.rs` |
| `ExternalEnergyTestPlots.java`、`CrystalResonanceGeneratorTestPlots.java` | 能源接收器 `1 AE = 2 FE` 转换、共鸣发电机基础出力、震动室燃料燃烧曲线、致密能量单元 | `e2e/tests/t01_energy_grid.rs` |
| `IOPortTestPlots.java`、`InternalInventoryTransactionTestPlots.java` | IO 端口高速抽入/抽出存储元件、`u128` 事务模拟回滚、元件工作台分区、反相卡与等量分配 | `e2e/tests/t02_storage_cells.rs` |
| `InterfaceTestPlots.java`、`AnnihilationPlaneTests.java` | ME 接口存料补货与子网穿透、破坏面板附魔（时运/精准采集）挖矿及方块/流体黑名单过滤 | `e2e/tests/t02_buses_planes.rs` |
| `P2PTestPlots.java`、`ItemP2PTestPlots.java`、`MemoryCardTestPlots.java`、`QnbTestPlots.java` | 6 类 P2P（ME/红石/物品/流体/FE/光照）频段绑定、内存卡批量复制参数、跨维量子桥建联与断电中断 | `e2e/tests/t03_p2p_qnb.rs` |
| `AutoCraftingTestPlots.java`、`CraftingTerminalTestPlots.java`、`InvalidPatternTestPlot.java`、`PatternProviderPlots.java`、`PatternProviderLockModePlots.java` | 合成树递归算力、循环样板拦截、替代物匹配、阻塞模式、三种锁定合成模式（主产物/全产物/红石）、合成终端快捷补料、无效样板容错与多 CPU 并行 | `e2e/tests/t04_autocrafting_cpu.rs` |
| `InscriberTestPlots.java`、`SpatialTestPlots.java`、`TinyTntTestPlots.java`、`GuidebookPlot.java` | 压印器 5 向管道输入与成品输出、空间塔 `2³–128³` 区域/实体双向原子搬迁及黑名单拦截、微缩 TNT 低爆破、指南 3D 装配体校验 | `e2e/tests/t05_machines_spatial_guide.rs` |
| *（新增整合包跨界场景）* | `mk_acl` 实机联调：AE2 `StorageBus` ↔ 植物魔法 `Corporea`；AE2 `PatternProvider` ↔ 植魔/星辉祭坛 `PatternCraftable`；无线终端 `mk_acl::accessories` | `e2e/tests/t06_mk_acl_crossmod.rs` |

---

## 四、 自动化验证与双客户端像素验收规程

1. **包内资产逐字节 SHA-256 守门脚本（`tools/verify_upstream_art.py`）**：
   - 运行 `python tools/verify_upstream_art.py target/horizon-mod/ae2.hmod` 自动执行五重检查：
     1. 从 `.cache/upstream/ae2` 固定提交 `e7103cec`（及经典子集 `5554ba90`）提取全部原版 `assets/ae2/textures/**/*.png` 与 `*.png.mcmeta` SHA-256，校验 `ae2.hmod` 中 **`615/615` PNG 与 `41/41` `.mcmeta` 100% 逐字节一致**（`0` 缺失、`0` 篡改）；
     2. 校验 `assets/ae2/items/*.json`（`364` 份）→ `models/*.json`（`551` 份）→ `textures/*.png` 完整引用链闭环，确保无紫黑块；
     3. 校验 `54/54` 份 `assets/ae2/screens/*.json` 样式文件与引用的 `guis/*.png` / `gui/sprites/*.png` 坐标图集存在；
     4. 校验 `556/556` 配方与 `101/101` 战利品表符合 MC `26.3` 语法且所有输入输出物品/标签在包内或原版有定义；
     5. 校验编译后的《AE2 指南》所有 `<RecipeFor>` 与 `<GameScene>` 结构 `.nbt` 引用均可解析。
2. **双客户端像素画面对照验收**：
   - 在 NeoForge `26.3.0.100`（原版 Java AE2 `e7103cec`）与 Horizon `9f42064`（Rust 版 AE2）同在 **1280×720、GUI Scale 2、简体中文** 下，分别截取并逐像素比对 **ME 终端、合成终端、样板编码终端、合成确认界面、ME 控制器多方块、17 色智能/致密线缆+伪装板、ME 驱动器 10 槽 LED、压印器、量子环与《AE2 指南》3D 预览**，记录到 `docs/UPSTREAM_PARITY.md`。
