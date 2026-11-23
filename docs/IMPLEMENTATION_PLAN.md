# 应用能源 2（Applied Energistics 2）Horizon Rust 重构与 `mk_acl` 防腐桥接执行方案

> **目标引擎基线**：`horizon-rust/horizon` Nightly [`9f42064`](https://github.com/horizon-rust/horizon/commit/9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0)（Minecraft `26.3` 纯 Rust 重写版，`NATIVE_HOOKS_API = 415`，Content API `0.2`，Mixins `e59da9094f0c2fdda6c627fe9eff22dec6a906f0`）  
> **专属基础设施前缀**：**`mk_*`** —— 对接独立 0 号防腐底座仓库 **`Mkkkim244/mk-acl`（`tag = "v0.1.1"`）**（统一产出全整合包唯一 `mk_acl.hnmod` + `mk_acl.hmod`），与 1 号模组《星辉魔法》、2 号模组《植物魔法》平级声明 `mk_acl = "^0.1"`，业务层严格保持 **零 `[[injection]]`**。  
> **目标模组基线**：[`AppliedEnergistics/Applied-Energistics-2`](https://github.com/AppliedEnergistics/Applied-Energistics-2) **1:1 玩法与原版贴图完全还原 + 经典可控超集**：  
> - **主干基线（原生 MC `26.3`）**：固定提交 `e7103ceccb3bcc75e9af6ad66fa83d683f811c4c`（`neoforge_version=26.3.0.100`，`guideme_version=26.3.7-alpha`），完整包含 `102` 方块、`35` 类线缆总线部件（`115` 部件物品）、`364` 物品描述符、`556` 配方、`615` 张 `assets/ae2/textures/**` 贴图、`41` 份 `.png.mcmeta` 动画、`54` 份 `screens/*.json` 界面布局与 `295` 份 `GuideME` 指南资源；  
> - **跨版本兼容基线**：同步兼容 `1.21.1`（`67d2a9b081e1b464da8431fbfd48b11a7a36eb92`）整合包配方/标签语法，并通过服务端热配置可选开启 `rv6-1.12`（`5554ba903e74c2980b2e395c78555b40fc379e80`）经典玩法（水中纯化种子生长、石英磨粉机与手摇曲柄倍矿、经典安全终端与生物识别卡网络权限）。  
> **贴图与资产策略**：默认启用 **`upstream-sync`** 固定提交浅拉构建模式，逐字节保留上游 1:1 像素美术、动画、模型、UI 贴图与指南图文，并由 `tools/verify_upstream_art.py` 执行 SHA-256 核验；同时内置纯离线 **`cleanroom`** 程序化合成模式保障无网 CI 一键编译校验。

---

## 一、 专属命名规范与双道防线顶层架构

### 1.1 `mk_*` 专属前缀与原版命名空间兼容准则

> [!IMPORTANT]
> **Horizon `9f42064` 注册表底层约束与 3 号模组生态协同准则**：
> 根据 Horizon `docs/mods.md`（Content API `0.2`）源码规范，`data/<id>/horizon/{block,item,fluid,mob_effect,entity_type,menu,creative_tab}/*.json` 注册出的内容强制以清单主 `id` 作为命名空间。`ae2` 作为全整合包的物流、存储与自动合成中枢，必须完整保留 **`ae2:*`** 游戏内注册名，同时对下彻底隔离 Horizon、对上开放 `addon_spi` 给轻量拓展包：

| 层级 | Horizon Mod ID | 产物文件 | Rust Cargo 包名 | 职责说明 |
| :--- | :--- | :--- | :--- | :--- |
| **0 号独立防腐底座仓** | **`mk_acl`** | `mk_acl.hnmod`<br/>`mk_acl.hmod` | `mk-acl-domain`<br/>`mk-acl-api` | 全整合包唯一底层契约与引擎隔离层（`Mkkkim244/mk-acl` `v0.1.1`） |
| **1 号兄弟模组（魔法 A）** | **`astralsorcery`** | `astralsorcery.hmod`<br/>`astralsorcery.hnmod` | `mk-astralsorcery-domain`<br/>`mk-astralsorcery-api` | 《星辉魔法》本体；通过 `mk_acl::automation` 与 `tick_guard` 对接 AE2 样板自动发包与时间加速 |
| **2 号兄弟模组（魔法 B）** | **`botania`** / `garden_of_glass` | `botania.hmod`<br/>`botania.hnmod` | `mk-botania-domain`<br/>`mk-botania-api` | 《植物魔法》本体；通过 `IndexedStoragePort` 与 `PatternCraftable` 实现枢机↔ME 互通及五大祭坛发包 |
| **3 号 AE2 本体（本仓）** | **`ae2`** | `ae2.hmod`<br/>`ae2.hnmod` | `mk-ae2-domain`<br/>`mk-ae2-api` | **《应用能源 2》本体**：保留 `ae2:*` ID，承载 ME 网络、频道、`u128` 存储、DAG 自动合成、P2P、空间 IO、指南与 54 块原版屏幕 |
| **后续 AE2 轻量拓展群** | **`expatternprovider`** / **`megacells`** / **`appbot`** / **`appflux`** | `*.hmod` + 薄 `*.hnmod` | `mk-ae2-ext-*` | 复用本仓 `mk-ae2-domain::addon_spi` 的存储单元、网络部件与合成树扩展口，极简实现多倍样板与魔力/FE 存储元件 |
| **全包联动/矿辞层** | **`mk_unify`** / **`mk_bridge_*`** | `mk_unify.*` / `mk_bridge_*.hnmod` | `mk-unify-*` / `mk-bridge-*` | 统一 `#c:*` 矿辞、`PackagedAuto` 封包发包直连及跨模组能源/流体/奥术频道转换 |

### 1.2 系统分层全景图

```mermaid
flowchart TB
    subgraph L1["第一道防线：1:1 原版美术优先的双模资产管线 -> 静态 ae2.hmod (占比 ≈ 82%)"]
        UpSync["模式 A (默认 1:1 复刻)：upstream-sync 固定提交拉取管线\n• git sparse-checkout 浅拉 e7103cec (26.3) + 5554ba90 (rv6)\n• 逐字节保留 615 PNG + 41 mcmeta + 551 模型 + 364 物品 + 54 screens JSON\n• GuideME 编译器将 295 份 guidebook 转为 mk_acl::knowledge & 3D 场景"]
        CleanGen["模式 B (离线 CI 兜底)：cleanroom 程序化生成器\n• 算法合成赛特斯/福鲁伊克斯/陨石/17色线缆/LED 像素贴图\n• 完整生成 26.3 方块/物品/配方/陨石结构 .nbt/双语 JSON"]
        HMod["ae2.hmod (api = '0.2', side = 'both')\n102 方块 + 364 物品 + 556 配方 + 54 屏幕样式 + 295 指南页 + 615 原版贴图"]
        UpSync --> HMod
        CleanGen --> HMod
    end

    subgraph L2["第二道防线 A：独立 0 号仓对横生态契约总线 (mk_acl.hnmod ^0.1)"]
        ResBus["mk_acl::resource 泛化资源与能源总线\nAEKey ↔ ResourceKey(u128) | 1 AE = 2 FE ↔ EU/OP | Arcane(Mana/Starlight)"]
        AutoPort["mk_acl::automation 自动化与分布式存储端口\nPatternProvider → PatternCraftable (星辉/植魔祭坛零掉落)\nStorageBus ↔ IndexedStoragePort (双向读写植魔枢机/深层抽屉)"]
        Acc["mk_acl::accessories 通用饰品与终端槽位\n承载 无线终端 / 无线合成终端 / 便携元件 (替代 Curios)"]
        MB["mk_acl::multiblock 脏区块增量多方块引擎\n校验 合成CPU立方体 / 量子环8格框 / 空间IO塔群"]
        TickGuard["mk_acl::tick_guard 时间膨胀安全守卫\n压印器/充能器/生长加速器走 VirtualScale | 空间IO/ME网走 Immune"]
        TomeUI["mk_acl::knowledge 通用典籍与 3D 画布\n彻底替代 GuideME 运行《AE2 指南》与 Host::draw_scene 多方块演示"]
    end

    subgraph L3["第二道防线 B：对下引擎隔离层 (mk_acl::engine_shim)"]
        TypedAPI["100% 纯 Catalog Hooks\nhorizon_client::mod_api::{Hooks, RenderHooks, Host, AttachmentType}\n捆绑 ae2_native WGSL 着色器 (api/data/shaders/*.wgsl)"]
        IsoMixins["独立仓 mk_acl 内部隔离注入 (锁定 9f42064)\nae2.hnmod 本体严格保持零 [[injection]]"]
    end

    subgraph AE2["业务层：AE2 纯 Rust 领域核与薄宿主适配 (ae2.hnmod, 占比 ≈ 18%)"]
        Domain["mk-ae2-domain (扁平 src/*.rs · 零 horizon-client 依赖 · <1s cargo test)\nGridGraph | 频道流分配 | u128 存储账本 | 递归合成树 | CableBus | 空间IO | addon_spi"]
        Adapter["mk-ae2-api (ae2_native/api)\ndependencies: mk_acl = '^0.1' · Sub-Voxel Raycast · 54 screens JSON 渲染器"]
        Domain --> Adapter
    end

    SiblingMods["兄弟与后续生态模组 (同装零冲突)\n星辉魔法 | 植物魔法 | 通用机械 | IC2 | 封包合成 | ExtendedAE | MEGACells"]

    HMod -. "运行时数据表 & /reload 热重载" .-> Adapter
    Adapter --> L2
    SiblingMods --> L2
    L2 --> L3
    L3 --> Engine["Horizon Nightly 9f42064 (MC 26.3 Pure Rust Engine)"]
```

---

## 二、 第一道防线：1:1 原版贴图与双模 `.hmod` 自动化管线

针对用户**“要求还原其玩法和贴图”**的核心要求，本工程将 **`upstream-sync` 设为默认构建模式**，同时保留 `cleanroom` 作为离线 CI 兜底：

### 2.1 模式 A：`upstream-sync` 固定提交原版资产管线（默认 · 1:1 原版贴图与数值）

运行 `cargo xtask build-all`（默认模式）时，`xtask` 自动在 `.gitignore` 忽略的 `.cache/upstream/ae2/` 中通过 `git sparse-checkout` 按需浅拉固定提交，零人工搬运即可产出原汁原味的 `ae2.hmod`：
1. **双源固定提交精确拉取**：
   - **主干提交 `e7103ceccb3bcc75e9af6ad66fa83d683f811c4c`（MC `26.3`）**：检出 `src/main/resources`、`src/generated/resources` 与 `guidebook/`（完整获取原版 `26.3` 贴图、`.mcmeta`、方框/物品模型、`items/*.json`、`screens/*.json`、`recipe/`、`loot_table/`、`tags/`、`worldgen/`、`villager_trade/`、`lang/`、`guide_click.ogg` 与 `guidebook/`）；
   - **经典兼容提交 `5554ba903e74c2980b2e395c78555b40fc379e80`（`rv6-1.12`）**：仅按需检出 `26.3` 已移除的经典子集贴图/模型（`pure_certus_quartz_crystal`、`pure_nether_quartz_crystal`、`pure_fluix_crystal` 及其种子、`grindstone`、`security_station`、`biometric_card`），在经典开关启用时保持原版像素风格。
2. **原生 `26.3` 零失真校验与 Horizon Content API `0.2` 补全**：
   - 由于上游提交 `e7103cec` 已原生靶向 MC `26.3`，`615` 张 PNG 贴图、`41` 份 `.png.mcmeta`、全部 `364` 份 `assets/ae2/items/*.json` 与 `101` 份战利品表**无需破坏性降维**，直接逐字节写入 `ae2.hmod`；
   - `horizon_schema.rs` 负责为全量 `102` 方块、`364` 物品（含 `115` 线缆部件）、`1` 实体（`ae2:tiny_tnt_primed`）、`1` 村民（`ae2:fluix_researcher`）、`~30` 菜单（`data/ae2/horizon/menu/*.json`）、`2` 创造栏（`main` 与 `facades`）及 `ae2:cable_bus` 1,024 态碰撞/光照声明生成严格的 Horizon `0.2` 注册表文件；
   - 将上游 `guidebook/`（`295` 份 Markdown 与 `.snbt` 3D 装配体）经 `guideme_compiler.rs` 编译为 `mk_acl::knowledge` 书本索引与 `data/ae2/structure/*.nbt`；将 `54` 份 `assets/ae2/screens/*.json` 样式表打包并校验全部 Sprite 引用存在；
   - 运行 `python tools/verify_upstream_art.py target/horizon-mod/ae2.hmod` 逐文件比对打包产物与上游 Git Blob 的 SHA-256 哈希，确保 `0` 丢失、`0` 篡改、`0` 悬空模型引用。
3. **上游许可完整留存**：在 `ae2.hmod` 与仓库根目录完整保留 `LICENSE`（LGPLv3 / MIT）、`NOTICE.md` 与贴图（CC BY-NC-SA 3.0 — Ridanisaurus Rid, AlgorithmX2 et al）、文案（CC0 1.0）及指南点击音效（CC BY 4.0 — EminYILDIRIM）署名说明。

### 2.2 模式 B：`cleanroom` 纯离线程序化合成模式（`--mode cleanroom` · CI 友好）

当 CI Runner 处于完全断网环境时，执行 `cargo xtask build-all --mode cleanroom`：
- 利用 `AEColor` 17 色暗/中/亮 RGB 色轮参数化合成透明玻璃/包层/智能/致密线缆贴图与通道指示灯；算法生成赛特斯石英晶体簇、陨石黑曜石、金属机器外壳与 41 份动画帧；
- 通过 ASCII 三维矩阵编码陨石坑、合成 CPU 立方体、量子环、5×5 空间塔样板结构 `.nbt`；
- 生成完整洁净室配方、双语键与界面样式，同样 100% 通过 `cargo horizon-mod check` 校验。

### 2.3 动静分离规模汇总（≈ 82% 静态 `.hmod` vs ≈ 18% 原生 `.hnmod`）

| 内容域 | 归属包 | 实测上游规模 | Horizon `9f42064` 承载机制 |
| :--- | :---: | :---: | :--- |
| ME 核心方块、4 阶母岩与石英簇、驱动器、压印器、量子环、空间塔、装饰块、4 调试块与 `cable_bus` | `.hmod` | `102` 方块 | `data/ae2/horizon/block/*.json`（含 `state_light`、16 盒 `shapes` 与 `ENTITYBLOCK_ANIMATED`） |
| 17 色×5 系线缆与 30 类 功能/面板/P2P 部件、存储元件、压印模板、工具武器、升级卡、伪装板、指南 | `.hmod` | `364` 物品描述符 | `data/ae2/horizon/item/*.json` + `assets/ae2/items/*.json`（含 `condition` / `range_dispatch`） |
| 实体 `ae2:tiny_tnt_primed`、伤害 `ae2:matter_cannon`、村民 `ae2:fluix_researcher`（5 级交易）、`~30` 菜单与 `2` 创造栏 | `.hmod` | `~35` 项注册 | `data/ae2/horizon/{entity_type,menu,creative_tab}/*.json` + `villager_trade/` |
| 原版配方 + 压印器/充能器/熵变/流体嬗变/物质炮配方 + 特殊动态合成（伪装板/升级/卸载） | `.hmod` | `556` 份 | `data/ae2/recipe/*.json`（`Host::recipes_of_type` 读取，支持 `/reload`） |
| 战利品表、Tags（含 P2P 调谐、可生长方块、空间黑名单、`curios:curio` 兼容）、陨石世界生成与空间群系 | `.hmod` | `190+` 份 | `loot_table/**` + `tags/**` + `worldgen/**` + `dimension_type/spatial_storage.json` |
| 原版贴图、`mcmeta` 帧动画/九宫格 Sprite、方块/物品 JSON 模型、54 份 `screens/*.json`、`19` 国语言、音效与 `295` 指南 | `.hmod` | `1,600+` 份 | `assets/ae2/**`（`verify_upstream_art.py` SHA-256 逐字节护航） |
| 增量 ME 图、频道求解器、`u128` 账本、递归 DAG 自动合成树、P2P/量子桥、空间搬迁、54 屏逻辑与 WGSL 着色器 | `.hnmod` | 核心状态机 | `mk-ae2-domain` + `mk-ae2-api`（依赖独立底座 `mk_acl = "^0.1"`，零 `[[injection]]`） |

---

## 三、 第二道防线：`mk_acl` 防腐契约总线与跨模组深度互通

`ae2.hnmod` 严格对等依赖 `Mkkkim244/mk-acl`（`^0.1` / `v0.1.1`），实现《应用能源 2》在整合包中作为“跨模组物流与算力总枢纽”的七大协议对接：

| `mk_acl` 总线模块 | 核心契约接口 | 在《应用能源 2》中的核心职责 | 面向《星辉魔法》《植物魔法》及 40+ 模组群的跨模组联动 |
| :--- | :--- | :--- | :--- |
| **`mk_acl::resource`**<br/>泛化资源与能源总线 | `ResourceKey` + `Quantity(u128)`<br/>`EnergyUnit::{Fe, Eu, Op, Joule}`<br/>`ArcaneChannel` + `InventoryArcaneWallet` | • AE2 `AEKey`（`Item`/`Fluid`/`Energy`/`Arcane`）直接双向映射 `ResourceKey`，存储上限天然支持 `u128` 防溢出<br/>• `EnergyAcceptor` / `CrystalResonanceGenerator` / `VibrationChamber` 原生按 **`1 AE = 2 FE`** 与全包能源互通 | • **IC2 / Mekanism / Botania 魔力转换器**：直接通过 `EnergyAcceptor` 或 FE P2P 通道为 ME 网络供能并内建电压防爆校验<br/>• **未来 `Applied Botanics` / `Applied Mekanistics` 轻量包**：零改动通过 `ArcaneChannel::Mana` / `ResourceKey::Gas` 将魔力/星能/气体存入 ME 驱动器 |
| **`mk_acl::automation`**<br/>封包与索引存储端口 | `PatternCraftable` Trait<br/>`IndexedStoragePort` (`v0.1.1`) | • **`PatternProvider` 原生识别实现 `PatternCraftable` 的外部机器**（发包注入 `PatternBatch` 并轮询取回成品与催化剂）<br/>• **`StorageBus` 与 `ME 网络接口` 直接实现/消费 `IndexedStoragePort`** | • **全整合包自动化闭环**：AE2 样板供应器贴近《植物魔法》**符文祭坛/花药台/泰拉板/精灵门**或《星辉魔法》**四五阶祭坛/灌注器**，自动发包且零掉落返还催化剂符文；ME 存储总线与植物魔法**枢机网络（Corporea）**双向透明读写物品与标签 |
| **`mk_acl::accessories`**<br/>通用饰品与无线槽位 | `AccessorySlot` + `AttachmentType` 同步存档 | • **彻底替代 `Curios` 依赖**：直接支持上游 `data/curios/tags/item/curio.json` 声明的全部 `12` 种物品（无线终端、无线合成终端、1k–256k 便携物品/流体元件）佩戴与快捷键唤出 | • **多模组饰品共存**：与星辉披风/护符、植物魔法戒指/腰带/神遗物、神秘护目镜共用统一饰品面板，死后按 `copy_on_death` 保留 |
| **`mk_acl::multiblock`**<br/>增量多方块引擎 | `(chunk_x, chunk_z)` 脏区块摊还 `O(1)` 校验 + `.nbt` 蓝图 | • 校验 **合成 CPU 长方体多方块**（含存储单元/并行处理器/合成监视器组合规则）与 **8 格量子环（Quantum Ring）+ 量子连接室** 结构完整性 | • 与星辉祭坛、植魔泰拉板/精灵门共享同一套区块变更事件订阅，无方块变动时消耗 `< 1 µs` |
| **`mk_acl::tick_guard`**<br/>时间膨胀安全守卫 | `TickPolicy::{VirtualScale, StepBounded, Immune}` | • `Inscriber` / `Charger` / `GrowthAccelerator` / `VibrationChamber` 声明 `VirtualScale` $O(1)$ 倍率推进；`Import`/`Export`/`IO Port` 声明 `StepBounded` 吞吐封顶；**`GridGraph`、`EnergyGrid`、`CraftingCPU` 与 `SpatialIOPort` 声明 `Immune`** | • 兼容星辉魔法**时之座（Horologium）**与 256× **加速火把（Torcherino）** 加速压印和催熟赛特斯母岩，同时绝对防止时停/加速引起的 ME 网络刷物品、频道抖动或空间塔撕裂存档 |
| **`mk_acl::knowledge`**<br/>通用典籍与 3D 画布 | `KnowledgeBook` + `KnowledgePage` + `Host::draw_scene` | • **彻底替代外部 `GuideME` 模组**：将上游 `295` 份 `guidebook/` 页面与 `.snbt` 3D 装配体编译至 `mk_acl::knowledge` 运行，保留 `ae2:guide` 书与 `guide_click.ogg` | • 与《星辉宝典》《植物学辞典》共享同一套 3D 场景预览内核（`<GameScene>` 对应 `draw_scene`）与配方跳转联动 |
| **`mk_acl::materials`**<br/>材料词典与生态钩子 | `#c:*` 统一矿辞注册表 | • 统一绑定 `c:gems/certus_quartz`、`c:gems/fluix`、`c:silicon`、`c:dusts/*`、`c:tools/wrench`、`ae2:growth_acceleratable` | • 与 `mk_unify`、矿石兰（Orechid 产出赛特斯矿/处理兼容性）及全包石英配方共享标准标签 |

---

## 四、 仓库目录结构规划

```text
Applied-Energistics-2_RustEdition/
├── Cargo.toml                                  # Workspace 根配置（纯领域 crates + xtask + 可选 ../mk-acl [patch]）
├── .cargo/config.toml                          # 注册 cargo xtask 别名
├── rust-toolchain.toml                         # 对齐 Horizon 9f42064 (Rust Edition 2024)
├── .gitignore                                  # 忽略 .cache/ (上游浅拉)、target/、*.hmod/*.hnmod
├── README.md                                   # 仓库定位、目录、构建与 Horizon 启动流程
├── PROJECT.md                                  # 工程架构、文件所有权矩阵、36 项 Feature 与 M1–M7 验收标准
├── docs/
│   ├── IMPLEMENTATION_PLAN.md                  # 本执行方案文档
│   ├── ARCHITECTURE_ANALYSIS.md                # 1/2/3 号模组范式对比、核心算法、热配置与 addon_spi 设计
│   └── TEXTURE_AND_GAMEPLAY_PARITY_MATRIX.md   # 615 贴图 / 41 动画 / 54 屏幕 / 102 方块 / 556 配方 / 32 TestPlots 对照表
├── tools/
│   └── verify_upstream_art.py                  # 全量核验 .hmod 中 PNG/mcmeta/screen/model/recipe/GuideME SHA-256
├── xtask/                                      # 双模资产管线、GuideME 脱钩编译与打包校验 CLI
│   └── src/
│       ├── main.rs                             # build-all / build-hmod / build-hnmod / check / test-native
│       ├── horizon_schema.rs                   # Horizon Content API 0.2 严格序列化（deny_unknown_fields）
│       ├── upstream_sync.rs                    # 默认模式：git sparse-checkout e7103cec(+rv6) 与全量资产转换校验
│       ├── cleanroom_gen.rs                    # 离线兜底：纯 Rust 像素贴图合成器、ASCII .nbt 与完整配方生成
│       ├── guideme_compiler.rs                 # guidebook/*.md & .snbt -> mk_acl::knowledge JSON & 3D .nbt
│       ├── screen_pack.rs                      # 解析校验 54 份 screens/*.json 并验证 38 guis + 11 sprites 引用
│       └── package.rs                          # 扁平重写 domain/*.rs 到 ae2.hnmod + 打包校验 ae2.hmod / ae2.hnmod
├── crates/                                     # 【纯 Rust 领域层】零 horizon-client 依赖，秒级 cargo test
│   ├── mk-acl-contract/                        # 对齐 Mkkkim244/mk-acl v0.1.1 的纯 Rust 契约桩（离线自包含）
│   └── mk-ae2-domain/                          # AE2 核心状态机（严格保持 src/*.rs 扁平单目录，line 9 锚定 acl）
│       ├── Cargo.toml
│       ├── src/
│       │   ├── lib.rs                          # 第 9 行锁定 pub use mk_acl_domain as acl;
│       │   ├── contracts.rs                    # AEColor 17色 RGB 表、Facing、Ae2WorldQuery、MockAe2World、Ae2Effect
│       │   ├── grid_graph.rs                   # 增量连通图、Tarjan 桥边局部拆网/合网、节点生命周期
│       │   ├── channels.rs                     # 8ch Ad-hoc + 32ch Multi-Controller 分层 BFS/最大流路由器
│       │   ├── energy_grid.rs                  # 1 AE = 2 FE 账本、EnergyCell/Acceptor/CRG/VibrationChamber 状态机
│       │   ├── sleep_scheduler.rs              # 最小堆 SleepableTickQueue 与 TickRateModulation
│       │   ├── storage_cells.rs                # AEKey(u128)、KeyCounter 事务回滚、1k-256k 元件、Drive、Chest、Workbench、IO Port、Condenser
│       │   ├── buses_planes.rs                 # Import/Export/StorageBus(IndexedStoragePort)、Emitter、破坏/成型面板
│       │   ├── p2p_qnb.rs                      # 6 种 P2P 隧道 + MemoryCard 配置序列化 + 量子网络桥跨维配对
│       │   ├── pattern_encoder.rs              # 合成/处理/锻造/切石 4 类样板编码与 Pattern Access/Encoding 逻辑
│       │   ├── autocrafting_dag.rs             # 不可变快照递归 DAG 求解器（循环检测/替代物/部分库存/字节估算）
│       │   ├── crafting_cpu.rs                 # CPU 多方块校验、ExecutingJob 调度、PatternProvider(PatternCraftable) 与分子装配室
│       │   ├── machines_world.rs               # 压印器、充能器、生长加速器、4 阶母岩、流体嬗变、熵变、物质炮、陨石与开关村民交易
│       │   ├── spatial_io.rs                   # 2³–128³ 空间塔效率计算、双后端空间仓库状态机、空间锚区块票证
│       │   ├── tools_wireless.rs               # 无线终端/合成终端距离指数能耗、熵变/物质炮/调色器/充能手杖/扳手/切割刀
│       │   ├── classic_superset.rs             # 可热开关 1.12 经典玩法：水中纯化种子、石英磨粉机+曲柄、安全终端+生物识别卡
│       │   ├── addon_spi.rs                    # 面向 ExtendedAE / MEGACells / AppliedBotanics 的公开扩展 Trait
│       │   ├── world_state.rs                  # 按 DimensionId 分区的 Ae2UniverseState、NBT/JSON 编解码与热重载
│       │   └── native_bridge.rs                # CableBusState 亚体素结构、54 屏 ViewModel 与增量包编解码
│       └── tests/                              # 领域核心单元测试与 Release 性能预算基准
├── mods/                                       # 【Horizon 模组产物源目录】
│   └── ae2_native/                             # ae2.hnmod：AE2 原生适配层
│       ├── horizon-mixin.toml                  # [mod] id = "ae2", [dependencies] mk_acl = "^0.1" (零 [[injection]]!)
│       └── api/
│           ├── Cargo.toml                      # toml = "1", serde = "1", serde_json = "1"
│           ├── data/shaders/*.wgsl             # wgpu 30.0.1 控制器光效/量子球/空间塔闪烁/面板高亮 着色器
│           └── src/
│               ├── lib.rs                      # 注册 Hooks / RenderHooks / TickGuard / ReloadListeners
│               ├── grid_runtime.rs             # 世界/区块/邻接事件驱动 GridGraph 增量更新与休眠时钟推进
│               ├── cable_raycast.rs            # ae2:cable_bus 核心/6 线臂/6 部件/6 伪装板精确亚体素射线拆解与右键
│               ├── cable_render.rs             # standalone_models + block_entity_submit 17 色线缆/通道点/伪装板/监视器渲染
│               ├── ctm_and_blocks.rs           # 控制器/合成单元/玻璃/空间塔 CTM 连接纹理与压印器/充能器/驱动器 LED 动画
│               ├── screen_renderer.rs          # 54 份 screens/*.json 声明式 UI 解析器 + 虚拟 u128 终端屏幕交互
│               ├── guideme_ui.rs               # 基于 mk_acl::knowledge 的《AE2 指南》UI + Host::draw_scene 3D 预览
│               ├── spatial_ops.rs              # 空间 IO 区域/方块实体/实体原子传送执行器
│               ├── meteorite_gen.rs            # 确定性陨石坑生成、战利品箱填充与陨石罗盘指针角度计算
│               ├── villager_fluix.rs           # 苍穹工程师（Fluix Researcher）村民 AI 目标与 5 级交易挂载
│               └── acl_interop.rs              # StorageBus↔IndexedStoragePort、PatternProvider↔PatternCraftable、Curio 槽桥接
└── e2e/                                        # 【独立测试工作区】5 层黑盒 + 白盒对抗套件（复刻 32 组上游 testplots）
```

---

## 五、 AE2 八大子系统与 Horizon `9f42064` API 落地映射精要

1. **线缆总线（`ae2:cable_bus`）零注入多子部件与 CTM 渲染**：
   - **碰撞与光照分离**：`.hmod` 将 `ae2:cable_bus` 声明为 `"occludes": false`、`"render_shape": "ENTITYBLOCK_ANIMATED"`，通过 `6` 向连接布尔值（`north..down`）× `solid_facade` × `waterlogged` × `4` 档离散 `light_tier`（`0/5/11/15`）构建 **1,024 态方块属性表**（远低于 Horizon `2^20` 状态上限），由 `state_light` 与 `shapes`/`collision_shapes` 承接原版碰撞箱与方块光传播，零字节注入游戏渲染或物理循环；
   - **亚体素交互与渲染**：`cable_raycast.rs` 在 `block_use` 与 `destroy_block` 中按射线与 19 个候选 AABB（中心核 + 6 臂 + 6 部件 + 6 伪装板）精确求交，支持单手拆特定面板/伪装板与扳手旋转；`cable_render.rs` 在 `Hooks::standalone_models` 注册全部部件模型，在 `Hooks::block_entity_submit` 按 `AEColor` 上色绘制并设置 `draw.light = 0x00F0_00F0` 全亮智能线缆通道灯；**伪装板（`Facade`）与存储/合成监视器**通过 `host.world_quad` 绘制实时物品图标与 `u128` 数量标签，且自动兼容 `Host::draw_scene` 指南 3D 预览。
2. **增量 ME 网络图、频道分配与休眠 Tick 调度器**：
   - `GridGraph` 在方块放置/破坏/开关总线切换时仅在局部执行 Tarjan 桥边检测以决定是否拆分或合并网络（避免全图重扫）；
   - 频道求解器依据 `channel_mode`（`default`：控制器每面 `32` 频道 / 无控制器 Ad-hoc `8` 频道；`x2` / `x4`；`infinite`）先为致密线缆建立最短路径主干、再以最大流分配普通线缆与 P2P 隧道，并同步写入每个缆段的 `used_channels` 供智能线缆渲染 8/32 条高亮光带；
   - `SleepableTickQueue` 复刻 AE2 `IGridTickable` 休眠机制：闲置接口/输入总线自动指数退避至长睡眠周期，收到容器变更事件即唤醒，大幅降低大型基地 MSPT。
3. **`u128` `AEKey` 存储体系、存储单元与 `mk_acl` 存储总线桥**：
   - 将原版 `AEKey` 映射到基于 `mk_acl::resource::ResourceKey` 的无损 `u128` 存储账本（支持物品、流体及扩展奥术/气体类型，并兼容 NBT/耐久模糊匹配）；
   - 完整实现 `1k`–`256k` 物品/流体存储元件、便携元件、创造元件、视图元件、`9` 种升级卡（含等量分配卡、溢出销毁卡、模糊卡、反相卡、合成卡）、驱动器（10 槽 LED 色彩状态）、ME 箱子、元件工作台、IO 端口与物质聚合器（256 废料→物质球 / 256,000→奇点）；
   - `StorageBus` 对下支持原版容器、方块流体能力与 **`mk_acl::automation::IndexedStoragePort`**（无损双向读写《植物魔法》枢机网络），并携带防无限递归访问栈令牌。
4. **递归 DAG 自动合成求解器、CPU 多方块与 `PatternCraftable` 发包**：
   - 完整支持 **工作台样板、处理样板、锻造台样板、切石机样板** 四种编码格式及样板编码/管理终端；
   - 合成 CPU 通过 `mk_acl::multiblock` 校验长方体无空洞多方块并汇总存储字节与并行协程数；**不可变库存快照递归 DAG 求解器**支持多级子合成、替代物开关（`substitute`）、部分库存回退、循环依赖检测与详细字节树生成，对应上游 `CraftAmount` → `CraftConfirm` → `CraftingCPU` 三联界面；
   - `PatternProvider` 除支持原生容器/流体推送、阻塞模式（Blocking Mode）及三种锁定合成模式（`until_primary` / `until_all` / `redstone`）外，原生识别 **`mk_acl::automation::PatternCraftable`**，可直接将样板批次无掉落发往《星辉魔法》《植物魔法》祭坛并收回返回催化剂。
5. **经典/现代加工机器、母岩生长与世界内嬗变**：
   - 压印器（5 向特定输入槽自动化与模板保护）、充能器（含手摇曲柄直接驱动兼容）、生长加速器、4 阶赛特斯母岩（无瑕→有瑕→开裂→受损自然降级与矿镐精密采集）、流体/爆炸世界内嬗变（`ae2:transform`）、熵变操纵器（`ae2:entropy` 冻水/熔沙成玻璃）及物质炮（`ae2:matter_cannon` 弹药权重与专属伤害类型）全量数据驱动并接入 `Host::recipes_of_type` 与 `/reload`。
6. **双后端空间 IO（`2³` / `16³` / `128³`）与量子网络桥**：
   - 空间塔群校验包围盒并按效率曲线扣减海量 AE 能量；
   - 由于 Horizon `9f42064` 官方 `415` `known_level` 仅内置三主维，设计**双后端 `SpatialPlotManager`**：默认后端在受 `Host::may_build` 与 `TickPolicy::Immune` 严格保护的隔离基岩矩阵坐标带分配唯一 `plot_id` 库区并执行**区域方块 + `ModBlockEntity` 附件 + 玩家/生物瞬移原子置换**，在官方未打补丁的 `415` 上实现 100% 空间储存与跨区域传送；同时预留维度路由接口以在自定义维度就绪时无缝挂载 `ae2:spatial_storage` 独立维度；
   - 量子网络桥（8 块量子环 + 1 量子连接室 + 量子缠绕奇点）通过 `ChunkTicketOps`（空间锚共用）保持跨维度持久连接与持续功耗税。
7. **陨石世界生成、罗盘寻迹与苍穹工程师村民**：
   - 静包 `.hmod` 携带符合 Horizon `horizon:enhanced_terrain_adaptation` 规范的陨石坑结构与战利品表；`meteorite_gen.rs` 在确定性网格坐标点精准复刻 `CraterType`（普通/熔岩/水/雪坑）、`Fallout` 地表侵染与内部神秘立方体（`Mysterious Cube`）+ 压印模板战利品箱；`MeteoriteCompass` 通过 `Hooks::item_model_property` 实时指向最近未开采的陨石中心；
   - `ae2:fluix_researcher`（苍穹工程师）基于 Horizon `wandering_trader` 模板 + `register_goals` 挂载 5 级原版交易与 `ae2:charger` 工作站 POI。
8. **54 份 `screens/*.json` 声明式 UI、《AE2 指南》与 WGSL 原生着色器**：
   - 针对普通容器 `ContainerData` 仅支持 16 位整数的限制，虚拟终端通过 `net_send_to_player` / `net_send_to_server` 传输 `u128` 数量与 `AEKey` 增量列表（`IncrementalUpdateHelper`），由 `screen_renderer.rs` 逐像素按上游 `54` 份 `assets/ae2/screens/*.json` 坐标、调色板 `palette.json` 与 `38` 张 `guis/*.png` + `11` 张九宫格精灵图渲染（含 Ctrl/Shift/中键自动合成下单与搜索排序）；
   - `guideme_ui.rs` 驱动基于 `mk_acl::knowledge` 的《AE2 指南》；`api/data/shaders/*.wgsl` 以 `wgpu 30.0.1` 绘制 ME 控制器三色脉动发光、量子连接球体扭曲、空间塔光纹与面板全亮。

---

## 六、 分阶段里程碑路线图（Phase 0 → Phase 8）

| 阶段 | 里程碑 | 核心交付内容 | 验收标准（DoD） |
| :---: | :--- | :--- | :--- |
| **Phase 0** | **Workspace、契约桩与双模 `xtask` 管线** | 初始化 Workspace、`mk-acl-contract`、`xtask`（`upstream-sync` `e7103cec` + `rv6` 与 `cleanroom` 双模）及 `tools/verify_upstream_art.py` | • `cargo xtask build-all` 一键产出 `ae2.hmod`，通过 `cargo horizon-mod check`<br/>• `verify_upstream_art.py` 校验 `615` PNG / `41` mcmeta / `54` screens / `556` 配方 **100% SHA-256 一致** |
| **Phase 1** | **增量 ME 图、4 档频道路由与能源核心** | `GridGraph`（Tarjan 局部拆合）、Ad-hoc 8ch & Multi-Controller 32ch 最大流路由（`default`/`x2`/`x4`/`infinite`）、`EnergyGrid`（`1 AE = 2 FE`）、`SleepableTickQueue` 与能源块 | • `1,000` 节点网络频道求解 **< 50 µs**<br/>• 石英纤维纯传能不传频道、致密线缆分流与控制器冲突规则全绿 |
| **Phase 2** | **线缆总线域模型与 `u128` 存储元件生态** | `CableBusState`（6 向部件+伪装板）、`AEKey`/`KeyCounter`、1k–256k 物品/流体/便携/创造/视图元件、Drive/ME 箱/元件工作台/IO 端口/聚合器与 9 升级卡 | • `10,000` 键值查询 **< 5 µs**<br/>• 回滚零刷物、分区/反相/等量分配/溢出销毁卡契约单测 100% 通过 |
| **Phase 3** | **总线、成型/破坏面板、P2P 隧道与量子桥** | Import/Export/StorageBus（`IndexedStoragePort` + 防递归）、高低电量/存储发信器、破坏/成型面板、6 种 P2P 隧道、内存卡与量子网络桥 | • 跨维度 QNB 传输与 6 种 P2P（含 FE/Fluid/Item/Light/Redstone/ME）零丢失通过<br/>• 模拟连接植物魔法 `IndexedStoragePort` 枢机测试全绿 |
| **Phase 4** | **样板编码、递归 DAG 自动合成与 CPU 多方块** | 4 类样板编码、CPU 立方体验证、不可变快照递归 DAG 求解器、多 CPU 并行调度、分子装配室、样板供应器（含 `PatternCraftable` 发包） | • `50` 层深度合成树推演 **< 200 µs**<br/>• 阻塞/锁定/循环依赖/多并发及发包星辉植魔祭坛测试桩全绿 |
| **Phase 5** | **加工机器、双后端空间 IO、陨石、工具与经典超集** | 压印器、充能器、生长加速器、4 阶母岩、嬗变/熵变/物质炮、双后端 `2³–128³` 空间 IO、空间锚、陨石生成、全部工具/无线终端与 `rv6-1.12` 三项热开关 | • 空间区域与实体原子置换无丢块/无坏附件<br/>• 经典纯化种子、磨粉机与安全终端开关热切换单测全绿 |
| **Phase 6** | **Horizon `9f42064` 原生钩子与线缆/CTM/WGSL 渲染** | `ae2_native` 零 `[[injection]]` 实现全量 `Hooks` + `RenderHooks`、`cable_raycast`、`cable_render`（17 色/伪装板/监视器）、CTM、村民 POI 与 WGSL `.wgsl` 着色器 | • `cargo xtask test-native --horizon .cache/horizon` 通过<br/>• 客户端线缆拆装、控制器 RGB 光纹、驱动器 LED 与量子环实机画面对齐 |
| **Phase 7** | **54 份 `screens/*.json` 终端与《AE2 指南》UI** | `screen_renderer.rs` 像素级还原终端/自动合成确认/CPU 监控/网络工具等 54 界面；`guideme_compiler` + `guideme_ui` 接通 295 份指南与 3D 装配预览 | • `u128` 虚拟终端增量同步在单人/专服无闪烁<br/>• 《AE2 指南》文字、配方跳转与 3D 多方块切片预览可完整操作 |
| **Phase 8** | **32 组上游 `testplots`、跨模组联机与艺术终检** | `e2e/` 5 层套件（全覆盖 `32` 组 `appeng.server.testplots` + Tier 5 白盒对抗测试）、同装 `mk_acl`+`astralsorcery`+`botania` 联调、LAN/专服重启一致性与双客户端截图比对 | • `e2e/` 100% 通过，`verify_upstream_art.py` `615/615` 零差异<br/>• `horizon-server` 重启后所有存储元件、合成任务、P2P 配对与空间区 100% 持久一致 |
