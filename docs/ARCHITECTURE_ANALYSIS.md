# 应用能源 2（Applied Energistics 2）Horizon Rust 重构：架构对比、核心痛点破局与 `mk-acl` 协同规范

本文档配套 [IMPLEMENTATION_PLAN.md](./IMPLEMENTATION_PLAN.md)，深入分析《应用能源 2（AE2）》作为全整合包 **3 号重构主力模组** 与 1 号《星辉魔法》、2 号《植物魔法》的范式差异、基于 **`mk-acl v0.1.1`**（及面向未来 `v0.1.2` 的零破坏微扩展）的契约设计、服务端热配置机制、六大硬核性能/架构痛点的 Rust 原生算法破局，以及面向《扩展应用能源》《MEGA 元件》《应用植物学》等轻量拓展包的 `addon_spi` 接口规范。

---

## 一、 一号（星辉）× 二号（植魔）× 三号（AE2）核心范式对比

| 对比维度 | 1 号：《星辉魔法》(`astralsorcery`) | 2 号：《植物魔法》(`botania`) | 3 号：**《应用能源 2》(`ae2`)** | 跨代架构演进决策 |
| :--- | :--- | :--- | :--- | :--- |
| **上游目标版本** | `1.21.1` v2.0.3 + `1.16-indev` 经典超集 | `neoforge-1.21.1/1.20.x` + `1.12.2` 被动花 + `GoG` | **原生 MC `26.3` (`e7103cec`)** + `1.21.1` 兼容 + `rv6-1.12` 可选经典 | 上游 `e7103cec` 已原生对齐 26.3；默认 `upstream-sync` 1:1 零降维还原 `615` 张原版贴图 |
| **动静分离比例** | ≈ 83% `.hmod` / 17% `.hnmod` | ≈ 86% `.hmod` / 14% `.hnmod` | **≈ 82% `.hmod` / 18% `.hnmod`**（`102` 方块、`364` 物品、`556` 配方、`54` 屏幕样式） | 算法密集型核心（频道路由、递归合成树、休眠调度）下沉纯 Rust `mk-ae2-domain` |
| **网络与能质图** | 有向无环星辉流图（`DimensionStarlightGraph`） | 三维 SoA/DDA 脉冲 + 16 色火花空间图 | **动态无向拓扑 + Tarjan 局部拆合 + 分层最大流频道分配 + 指数退避休眠队列** | 彻底消除大型基地每 Tick 全图 BFS 与冗余容器轮询卡顿 |
| **方块几何形态** | 标准模型方块 + 多方块坛 | 普通花/盆栽 + 水晶柱独立网格 | **单方块容器 `ae2:cable_bus` 内嵌核心线缆 + 6 向部件 + 6 伪装板 (`Facade`)** | 1,024 态碰撞光照表 + 亚体素射线拆装 + `block_entity_submit` 动态合批，**零 `[[injection]]`** |
| **存储与吞吐尺度** | 单槽物品与星能流 | 魔力池 `u128` + 枢机（`Corporea`）索引查询 | **十万级混合 `AEKey`（物品/流体/气体/奥术）+ `u128` 原生无损账本与事务回滚** | 直接对接 `mk_acl::resource` 与 `IndexedStoragePort`，做整合包唯一算力与存储核心 |
| **自动化角色** | 被动接收（`PatternCraftable` 从端） | 被动接收（五大祭坛）+ 枢机读写 | **全包主动发包大脑（`PatternProvider` + 递归 DAG 求解器 + 多 CPU 调度）** | 统合原版容器、`mk_acl::automation::PatternCraftable` 与 `IndexedStoragePort` |
| **UI 与文档前置** | 替代自研《星辉宝典》 | 替代 `Patchouli`《植物学辞典》+ `Curios` | **替代 `GuideME`（`295` 页/3D `.snbt`）+ 声明式 `54` 份 `screens/*.json` + `Curios`** | UI 由 `screens/*.json` 像素驱动；虚拟库存走 `IncrementalUpdateHelper` 增量包 |
| **空间与世界生成** | 地面神殿生成 | 野生花簇 + 空岛 preset | **确定性陨石坑（`CraterType`/`Fallout`）+ 空间塔 `2³–128³` 区域/实体传送仓** | 双后端 `SpatialPlotManager` 兼容官方 Horizon `415` 三主维与未来自定义空间维度 |

---

## 二、 `mk-acl` 零修改衔接与 `v0.1.2` 非破坏微扩展路线

根据工程红线，在 AE2 阶段**不直接改动只读的 `Mkkkim244/mk-acl` `v0.1.1` 源码**，优先通过 `mk-ae2-domain` 消费已发布的 `v0.1.1` 契约；同时记录以下 **3 项 100% 向后兼容的 `v0.1.2` 微扩展建议**供 0 号底座后续同步迭代：

1. **当前 `v0.1.1` 直接复用（零修改可跑通 95%+ 跨模组需求）**：
   - `mk_acl::resource`：`ResourceKey::{Item, Fluid, Gas, Energy, Arcane}` 与 `Quantity(u128)` 账本、`EnergyUnit::convert`（`1 AE = 2 FE` 等价于 `1 EU = 4 FE = 2 AE`）可直接承载 AE2 全部资源类型与能源转换；
   - `mk_acl::automation`：`PatternCraftable` 与 `IndexedStoragePort` 签名无需改动即可实现 `PatternProvider` 对植魔/星辉祭坛零掉落发包及 `StorageBus` ↔ 枢机网络互通；
   - `mk_acl::accessories`：无线终端、无线合成终端与 1k–256k 便携元件直接接入 `AccessorySlot` 并支持热键唤出；
   - `mk_acl::knowledge` & `mk_acl::multiblock` & `mk_acl::tick_guard`：直接托管《AE2 指南》、CPU/量子环多方块脏区块校验与压印器/充能器安全加速。
2. **未来 `mk-acl v0.1.2` 建议微扩展（面向高阶兼容与附属生态）**：
   - **`ComponentResourceKey`（精确组件/耐久/附魔哈希）**：在 `ResourceKey::Item` 上附加可选规范化组件摘要（NBT/DataComponent 指纹），使 `IndexedStoragePort` 能原生区分损坏工具、附魔书、星辉水晶纯度与模糊卡（Fuzzy Card）百分比分组；
   - **`ExternalStorageAdapter` 全局注册表**：允许任意第三方模组方块实体（抽屉、精妙存储、Mekanism 储罐/化学品罐）在运行时向 `mk_acl` 注册轻量读写视图，AE2 `StorageBus` 无需硬编码模组 ID 即可统一挂载；
   - **`P2PTunnelPort`（跨模组能力直通通道）**：允许红石、流体、FE/EU 与光通量在 P2P 输入端→输出端跨维度透传并保留上游原始源引用。

---

## 三、 服务端热配置矩阵（`config/ae2-server.toml`）

对齐《植物魔法》三档 `passive_flora_mode` 的成功实践，AE2 同样提供对整合包极度友好的热重载配置，通过 `/reload` 即时生效且**绝不引起现有存档坏档或物品消失**：

```toml
[channels]
# 可选值: "default" (普通8/致密32/Ad-hoc 8) | "x2" (16/64) | "x4" (32/128) | "infinite" (无限频道)
channel_mode = "default"

[world.crystals]
# 可选值: "budding" (原生1.20+/26.3母岩) | "classic_seeds" (1.12水中纯化种子) | "hybrid" (融合超集默认)
crystal_growth_mode = "hybrid"

[classic_superset]
# 是否启用 1.12 经典石英磨粉机与手摇曲柄倍矿（保留方块注册防坏档）
enable_classic_grindstone = true
# 是否启用 1.12 经典安全终端与生物识别卡网络 ACL 权限校验
enable_classic_security_station = true

[power]
# 能源网格换算与消耗倍率（默认 1 AE = 2 FE）
ae_per_fe_numerator = 1
ae_per_fe_denominator = 2
power_usage_multiplier = 1.0

[spatial]
# 官方 415 三维度环境下隔离空间仓储库的受保护坐标带原点
vault_band_origin_x = 16000000
vault_band_origin_z = 16000000
```

| 配置项 | `default` / 现代严格 | 融合超集默认 | 怀旧 / 休闲模式 | 架构保障 |
| :--- | :--- | :--- | :--- | :--- |
| **`channel_mode`** | `default`（8 / 32 频道） | `default`（推荐，还原核心玩法） | `x2` / `x4` / `infinite` | 切换后仅向全图发送 `ChannelsChanged` 增量重算事件，智能线缆颜色光带实时同步更新 |
| **`crystal_growth_mode`** | `budding`（仅母岩自然/加速器生长） | `hybrid`（母岩 + 水中纯化种子并存） | `classic_seeds` | 不禁用任何物品/方块注册，仅控制世界内流体合成配方与生长加速器加速目标 |
| **`enable_classic_security_station`** | `false`（现代无安全终端限制） | `true`（仅放置安全终端后才激活权限拦截） | `true` | 未放置安全终端的网络零额外开销；放置后按生物识别卡控制无线/终端/建造/安全权限 |

---

## 四、 六大硬核技术痛点与 Rust 原生算法破局

### 痛点 1：`ae2:cable_bus` 单格 13 合 1 部件、伪装板与亚体素拆装（零 `[[injection]]`）
- **原版复杂度**：AE2 一格空间内可同时容纳 1 条核心线缆 + 6 个方向的子部件（面板/总线/P2P/发信器/锚）+ 6 块外观与碰撞均伪装为任意实心方块的 `Facade`。Horizon `9f42064` 不允许业务模组使用 `[[injection]]` 修改块碰撞与渲染管线。
- **Rust 原生破局**：
  1. **1,024 态碰撞光照分离表**：将 `ae2:cable_bus` 的 `shapes` 与 `collision_shapes` 通过 `north/south/east/west/up/down` 6 向连接布尔属性 + `solid_facade: bool` + `waterlogged: bool` + 4 档 `light_tier`（`0/5/11/15`，支持荧光面板与发光石伪装）编译为精确多盒体（`<= 16` 盒/状态），仅占 Horizon `2^20` 状态上限的 `0.097%`，由引擎原生处理实体碰撞、寻路与区块光源传播；
  2. **19 盒亚体素射线求交 (`cable_raycast.rs`)**：在 `block_use`、`destroy_block` 与石英扳手操作时，根据玩家视线 `eye_pos + look_dir * reach` 对中心线缆、6 个方向臂、6 个面部件、6 个伪装板依次做精确 Slab Ray-AABB 测试，命中伪装板则优先拆/改伪装板、命中某个面板则单独弹出该面板物品，完全保留同一方块内其余 12 个部件；
  3. **静态缓存合批 + 动态 Quad 渲染 (`cable_render.rs`)**：利用 `Hooks::standalone_models` 预注册部件几何模型，在 `block_entity_submit` 按 `AEColor` 17 色 RGB 矩阵上色绘制；对智能线缆通道灯设置全亮光照 `0x00F0_00F0`；对伪装板直接提取目标方块纹理 UV 调用 `host.world_quad` 绘制（同时自动支持 `GuideME` 的 `Host::draw_scene` 3D 预览！）。

### 痛点 2：大型 ME 网络拓扑变更卡顿与频道分配难题
- **原版痛点**：每拆一根线缆触发全图重建，或上千节点每 Tick 扫描路径导致服务端 TPS 暴跌。
- **Rust 原生破局**：
  1. **Tarjan 桥边局部拆合（`grid_graph.rs`）**：仅在方块/部件放置移除或 `ToggleBus` 红石切换时运行局部邻接更新。若移除边非割边（桥），网络根本无需分裂；仅当节点从图中彻底断开或合并两张独立网络时，按较小连通分量增量迁移成员节点索引；
  2. **分层 BFS + Max-Flow 频道路由（`channels.rs`）**：Controller 多方块校验后，按距离主控制器跳数（BFS 最短树）结合致密线缆（32 ch）优先于普通线缆（8 ch）的容量边，运行紧凑的残量网络分配频道路径；对 **1,000 节点含致密干线与 P2P 的压测基准要求 `< 50 µs/solve`**；
  3. **最小堆休眠调度器（`sleep_scheduler.rs`）**：复刻 AE2 `IGridTickable` 契约，以 `(next_wake_tick, node_id)` 小顶堆维护所有总线与机器。无输入输出变动时休眠间隔指数退避至 60+ ticks，收到 `neighbor_changed` 或库存事件立即唤醒，空载千节点网络几乎零开销。

### 痛点 3：混合 `u128` 存储账本、多源事务与 StorageBus 递归死循环
- **Rust 原生破局**：
  - `storage_cells.rs` 采用基于 `BTreeMap<AeKey, u128>` 的饱和算术账本 `KeyCounter`，所有跨元件/跨总线注入与提取强制经由 **`Actionable::{Simulate, Modulate}` 二阶段原子事务** 校验容量与过滤白/黑名单（含反相卡与模糊卡），从类型系统层面根绝溢出或只扣不给导致的刷物品 Bug；
  - `StorageBus` 面对“网络 A 的存储总线贴在网络 B 的 ME 接口”形成环形子网时，使用栈式 **`VisitedNetworkGuard`（线程局部/递归深度访问集合）** 拦截重复拓扑穿透，彻底杜绝栈溢出崩溃。

### 痛点 4：递归自动合成树（`CraftingCalculation`）卡死主线程与多 CPU 竞态
- **Rust 原生破局**：
  - 下单计算阶段（`autocrafting_dag.rs`）先对当前 ME 网络的 `KeyCounter` 与已注册样板建立 **只读不可变局部快照**，再以记忆化递归 DAG 展开所需原料（内置访问链 `visiting_set` 防无限循环配方、自动计算 `Substitute` 替代分支、部分现有库存抵扣以及精确字节占用量：`2 * item_count + crafting_ops * 8`）；支持在 `50` 层深树下 `< 200 µs` 完成推演；
  - 执行阶段（`crafting_cpu.rs`）将确认后的清单转为持久化的 `ExecutingJob` 状态机（`WaitingForIngredients` / `WaitingForOutput`），与 `PatternProvider` 解耦，哪怕服务器保存重启也能无缝继续等待外部处理机器返还成品。

### 痛点 5：官方 Horizon `415` 无动态新增维度接口下的 `Spatial IO` 1:1 复刻
- **痛点描述**：Horizon `9f42064` 原生接口 `known_level` 仅内置主世界/下界/末地三个维度，无法像 NeoForge 那样在官方未打补丁的客户端上动态生成 `ae2:spatial_storage` 第 4 维度。
- **Rust 原生破局（双后端 `SpatialPlotManager`）**：
  - **主后端（官方 `415` 开箱即用）**：在主世界或末地极远受保护的 `Matrix Frame` 围合区域（默认 `(16_000_000, y, 16_000_000)`，每个 `128³` 库区间距 `256` 格防越界，所有区段标记 `TickPolicy::Immune` 与领地写锁保护）自动分配唯一 `plot_id`，执行源区↔库区 **方块状态 + `ModBlockEntity` 附件数据 + 包围盒内活体/玩家/掉落物** 的原子双向置换；
  - **扩展后端（自定义维度就绪时自动切换）**：抽象 `SpatialStorageDimensionBackend` Trait，当检测到宿主存在 `ae2:spatial_storage` 维度时零修改切换至独立空间维，所有空间存储元件（`2³`/`16³`/`128³`）的 `plot_id` 与结构 NBT 完全通用。

### 痛点 6：脱离 `GuideME` 与重构 `54` 份 `screens/*.json` 虚拟终端界面
- **Rust 原生破局**：
  - 构建期由 `xtask/src/guideme_compiler.rs` 将上游 `295` 份 `guidebook/` Markdown（含自定义 `<ItemLink>`、`<RecipeFor>`、`<GameScene>` 标签）与 `.snbt` 3D 装配体直接转为 `mk_acl::knowledge` 原生 JSON 与 `.nbt` 结构文件，在运行期零外部模组依赖渲染图文与 3D 可旋转拆层建筑；
  - 客户端 `screen_renderer.rs` 内置轻量 **`screens/*.json` 布局引擎**，直接读取上游 `assets/ae2/screens/{common/palette.json, common/common.json, terminals/*.json, ...}` 中的坐标、颜色变量、Widget 对齐与精灵表 UV（配合 `38` 张 `guis/*.png` 与 `11` 张九宫格 `gui/sprites/*.png`），由 `IncrementalUpdateHelper` 通过 `net_send_to_player` 推送 `u128` 数量差量，完美还原 AE2 原版风格与操作手感。

---

## 五、 面向后续 AE2 轻量拓展包的公开领域 SPI（`addon_spi.rs`）

为保证本体仓库高内聚，同时赋能整合包中极高频出现的 AE2 附属模组，在 `mk-ae2-domain::addon_spi` 与 `ae2_native` API 中暴露六大声明式接口：

| 公开 SPI 接口 | 赋能的后续独立轻量拓展包 | 轻量拓展开发收益 |
| :--- | :--- | :--- |
| **`CustomAeKeyChannel`** | **《应用植物学（Applied Botanics）》**（`ArcaneChannel::Mana`）、**《应用机械（Applied Mekanistics）》**（`ResourceKey::Gas`）、**《应用能源：通量（AppliedFlux）》**（`FE`/`EU`） | 通过统一 `AEKey` 包装 `mk_acl::resource::ResourceKey`，自动接入 ME 驱动器存储、存储总线与自动合成处理样板 |
| **`CustomCellHandler`** | **《MEGA 元件（MEGA Cells）》**（`1M`–`256M` 元件 / 无限元件 / 压缩元件）、**《AE2 Things》**（无类型限制 DISK 磁盘） | 仅需几十行元数据定义容量/类型上限/待机能耗，即可复用 Drive/ME Chest/IO Port/元件工作台全套机制 |
| **`CustomPartBehavior`** | **无线频道连接器（AE2WTLib / ExtendedAE）**、自定义流体/化学/光源发信器 | 直接挂入 `ae2:cable_bus` 19 盒亚体素系统，零成本获得多色线缆吸附、亚体素拆装与频道路由 |
| **`ExtendedMachineDriver`** | **《扩展应用能源（ExtendedAE）》**（矩阵装配室/扩展压印器/扩展样板供应器/电路切片器） | 直接复用 `PatternCraftable` 并发多队列、多倍加速压印状态机与 `SleepableTickQueue` |
| **`WirelessTerminalExtension`** | **无线样板编码终端 / 无线样板管理终端 / 万能无线终端** | 复用 `mk_acl::accessories` 槽位绑定、无线增幅器距离指数功耗曲线与跨维度量子桥中继 |
| **`CraftingSolverHook`** | **并行计算核心 / 量子电脑多方块（AdvancedAE）** | 挂接 `CraftingCalculation` 与 `ExecutingJob`，以极少代码解锁超大并行协程数与分布式合成监控 |
