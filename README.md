# Applied Energistics 2 — Horizon Rust Edition (`mk-ae2`)

> 基于 **[Horizon](https://github.com/horizon-rust/horizon) Nightly `9f42064`**（Minecraft `26.3` 纯 Rust 引擎，`NATIVE_HOOKS_API = 415`，Content API `0.2`）与独立 0 号防腐底座 **`mk-acl`（`^0.1`）** 全新重构的 **《应用能源 2（Applied Energistics 2）》** 1:1 玩法与原版贴图复刻工程。

---

## 核心定位与设计目标

- **1:1 玩法与原版像素美术完全还原（Zero Compromise Parity）**：
  - 主干锁定上游 **[`AppliedEnergistics/Applied-Energistics-2`](https://github.com/AppliedEnergistics/Applied-Energistics-2)** 原生 Minecraft `26.3` 提交 **`e7103ceccb3bcc75e9af6ad66fa83d683f811c4c`**，同步兼容 `1.21.1`（`67d2a9b0`）整合包标签/配方与 `rv6-1.12`（`5554ba90`）可选经典超集（水中纯化种子、石英磨粉机与手摇曲柄、经典安全终端与生物识别卡权限）；
  - 默认构建模式 **`upstream-sync`** 从固定提交按需浅拉上游完整资源，逐字节保留 **`615` 张 `assets/ae2/textures/**` 原版贴图（含 `41` 份 `.png.mcmeta` 帧动画/九宫格 Sprite）、`551` 份模型与 `364` 份 26.3 物品描述符、`54` 份 `screens/*.json` UI 样式表、`556` 份配方、`295` 份 `GuideME` 指南页面与 3D 装配体**，并由 `tools/verify_upstream_art.py` 执行全量 SHA-256 校验；另提供纯离线零网络 **`--mode cleanroom`** 程序化合成管线供 CI 校验；
  - 严格保留上游全部开源与美术署名许可：代码（LGPLv3）、API（MIT）、贴图与模型（**CC BY-NC-SA 3.0** — Ridanisaurus Rid & AlgorithmX2 et al）、文本翻译（**CC0 1.0**）、指南点击音效 `guide_click.ogg`（**CC BY 4.0** — EminYILDIRIM）。
- **零注入（Zero `[[injection]]`）接入 `mk-acl` 全整合包生态底座**：
  - 作为继 1 号仓《星辉魔法（[`AstralSorcery-NeoForge-RustEdition`](https://github.com/Mkkkim244/AstralSorcery-NeoForge-RustEdition)）》与 2 号仓《植物魔法（[`Botania-RustEdition`](https://github.com/Mkkkim244/Botania-RustEdition)）》之后的 **3 号主力工业模组**，与兄弟模组平级依赖独立 0 号仓 **`Mkkkim244/mk-acl`（`tag = "v0.1.1"`）**，业务原生包 `ae2.hnmod` 保持 **100% 纯 Catalog Hooks（零 `[[injection]]`）**；
  - 彻底打通 `mk_acl::resource`（`Item`/`Fluid`/`Energy`/`Arcane` `u128` 统一存储与 `1 AE = 2 FE` 转换）、`mk_acl::automation`（`IndexedStoragePort` 对接植物魔法枢机网络、`PatternCraftable` 零掉落封包发包直连五大魔法祭坛）、`mk_acl::accessories`（无线终端与便携元件穿戴槽位，无 `Curios` 依赖）、`mk_acl::knowledge`（脱离外部 `GuideME` 模组运行交互式 ME 指南）与 `mk_acl::tick_guard`（安全兼容星辉时之座与加速火把）。
- **高性能纯 Rust ME 网络内核**：
  - **线缆总线（`ae2:cable_bus`）零注入多子部件架构**：1,024 态紧凑碰撞与光照表 + 亚体素射线点击拆解 + `Hooks::block_entity_submit` 17 色线缆/通道灯/存储面板物品数量/全方块外观伪装板（`Facade`）动态合批绘制；
  - **确定性频道求解与休眠调度**：基于 Tarjan 桥边判定的增量网络分裂/合并 + 分层 BFS/最大流频道分配（支持 `default` / `x2` / `x4` / `infinite` 四档热配置） + 最小堆休眠调度器 `SleepableTickQueue`，1,000 节点网络频道求解 `< 50 µs`；
  - **无损 `u128` 虚拟存储与递归自动合成树**：精确 `AEKey` + `KeyCounter` 事务回滚、Storage Bus 防递归令牌、不可变库存快照 DAG 自动合成求解器与多 CPU 协处理器并发调度。

---

## 文档导航

| 文档 | 核心内容 |
| :--- | :--- |
| **[详细工程规划（PROJECT.md）](./PROJECT.md)** | 4 层拓扑、领域扁平打包不变量、文件所有权矩阵、36 项 Feature 清单、M1–M7 里程碑与性能硬性指标 |
| **[完整执行方案（docs/IMPLEMENTATION_PLAN.md）](./docs/IMPLEMENTATION_PLAN.md)** | `mk_*` 命名规范、系统架构图、双模 `.hmod` 资产管线、`mk_acl` 七大总线深层映射、Horizon `9f42064` API 落地映射与 Phase 0–8 路线图 |
| **[架构对比与痛点破局（docs/ARCHITECTURE_ANALYSIS.md）](./docs/ARCHITECTURE_ANALYSIS.md)** | 与《星辉魔法》《植物魔法》的范式对比、`mk-acl` 契约衔接与 `v0.1.2` 非破坏微扩展建议、热配置规范、6 大 AE2 核心痛点 Rust 解法与 `addon_spi` 轻量附属扩展接口 |
| **[1:1 贴图与玩法对等清单（docs/TEXTURE_AND_GAMEPLAY_PARITY_MATRIX.md）](./docs/TEXTURE_AND_GAMEPLAY_PARITY_MATRIX.md)** | 上游固定提交核验矩阵、9 大类 `615` 张原版贴图/`41` 份动画/`54` 套 `screens/*.json` 还原规范、`102` 方块/`35` 线缆部件/`364` 物品/`556` 配方/`32` `testplots` 对照验收表 |

---

## 规划仓库目录结构

```text
Applied-Energistics-2_RustEdition/
├── Cargo.toml                                  # Workspace 根配置（纯领域 crates + xtask，零引擎源码依赖）
├── .cargo/config.toml                          # 注册 cargo xtask 别名与可选本地 ../mk-acl [patch]
├── rust-toolchain.toml                         # 对齐 Horizon 9f42064 (Rust Edition 2024)
├── README.md                                   # 仓库总览、文档导航与构建运行入口
├── PROJECT.md                                  # 工程架构、文件所有权矩阵、Feature 列表与 M1–M7 验收门
├── docs/
│   ├── IMPLEMENTATION_PLAN.md                  # 顶层架构、双模资产管线、API 映射与 Phase 0–8 路线图
│   ├── ARCHITECTURE_ANALYSIS.md                # 跨模组范式对比、核心算法破局、热配置与 addon_spi 设计
│   └── TEXTURE_AND_GAMEPLAY_PARITY_MATRIX.md   # 615 张贴图、54 屏幕、556 配方、32 TestPlots 1:1 核验矩阵
├── tools/
│   └── verify_upstream_art.py                  # 比对构建产物 .hmod 与上游固定提交 SHA-256 贴图/配方/模型一致
├── xtask/                                      # 双模资产管线、GuideME 脱钩编译与 .hmod/.hnmod 打包校验 CLI
│   └── src/
│       ├── upstream_sync.rs                    # 默认模式：浅拉 e7103cec(+rv6) 到 .cache/ 并校验升级为 26.3 产物
│       ├── cleanroom_gen.rs                    # 离线兜底：纯 Rust 程序化 AE2 贴图/动画/模型/配方生成
│       ├── guideme_compiler.rs                 # 将 guidebook/*.md & .snbt 编译为 mk_acl::knowledge JSON & 3D 场景
│       ├── screen_pack.rs                      # 校验并打包 54 份 assets/ae2/screens/*.json 与 sprite UV 表
│       ├── horizon_schema.rs                   # Horizon Content API 0.2 严格模式构造器 (deny_unknown_fields)
│       └── package.rs                          # 打包 ae2.hmod / ae2.hnmod（执行扁平 domain 阶段性重写）与校验
├── crates/                                     # 【纯 Rust 领域层】零 horizon-client 依赖，<1s cargo test
│   ├── mk-acl-contract/                        # 对齐 Mkkkim244/mk-acl ^0.1.1 的离线测试桩
│   └── mk-ae2-domain/                          # AE2 核心状态机（严格保持 src/*.rs 扁平单目录）
│       ├── src/                                # grid_graph, channels, energy_grid, storage_cells, buses_planes,
│       │                                       # autocrafting_dag, crafting_cpu, pattern_encoder, spatial_io,
│       │                                       # machines_world, p2p_qnb, tools_wireless, classic_superset,
│       │                                       # addon_spi, world_state, native_bridge, contracts, lib
│       └── tests/                              # 领域核心与性能预算基准测试
├── mods/                                       # 【Horizon 模组产物源目录】
│   └── ae2_native/                             # ae2.hnmod：零 [[injection]] 原生适配包
│       ├── horizon-mixin.toml                  # [mod] id = "ae2", dependencies: mk_acl = "^0.1"
│       └── api/                                # Cargo.toml + data/shaders/*.wgsl + src/ (Hooks/RenderHooks)
└── e2e/                                        # 【独立测试工作区】5 层黑盒/白盒对抗套件（复刻 32 组上游 testplots）
```

---

## 规划构建、校验与运行流程

> 待 Phase 0–8 实施落地后，在仓库根目录执行以下命令完成纯领域测试、原版贴图 SHA-256 核验与 Horizon 打包测试。

```bash
# 1. 运行纯 Rust 领域单测与 Release 性能基准（1000 节点频道求解 < 50 μs，50 层合成树 < 200 μs）
cargo test --workspace --locked
cargo test --release --workspace -- --nocapture

# 2. 默认模式：稀疏拉取上游固定提交 e7103cec 构造 1:1 原版美术 ae2.hmod 与 ae2.hnmod
cargo xtask build-all --out target/horizon-mod
cargo xtask check --out target/horizon-mod
python tools/verify_upstream_art.py target/horizon-mod/ae2.hmod

# 3. 离线 CI 兜底模式（零外部网络）
cargo xtask build-all --mode cleanroom --out target/horizon-cleanroom

# 4. 独立 5 层 E2E（含 32 组上游 AE2 testplots 复刻）与 Horizon 9f42064 原生编译校验
cargo test --offline --manifest-path e2e/Cargo.toml
cargo xtask test-native --horizon .cache/horizon --out target/horizon-mod
```

在 Horizon `nightly-2026-11-13-9f42064` 实例中同装 `mk_acl`（0 号底座）与 `ae2`（3 号业务模组）：

```powershell
$version = 'nightly-2026-11-13-9f42064'
$packs = (Resolve-Path 'target/horizon-mod').Path
$instanceName = 'AE2-RustEdition'
horizon-launcher instance create $instanceName | Out-Host
$instance = (horizon-launcher instance list --json | ConvertFrom-Json) | Where-Object name -eq $instanceName
$gameDir = $instance.home
Copy-Item "$packs/ae2.hmod" (New-Item -ItemType Directory -Force -Path (Join-Path $gameDir 'horizon-mods')).FullName
Copy-Item "$packs/ae2.hnmod" (New-Item -ItemType Directory -Force -Path (Join-Path $gameDir 'horizon-native-mods')).FullName
@('mod.mk_acl:true', 'mod.ae2:true') | Set-Content -Encoding ascii (Join-Path $gameDir 'horizon-mods.txt')
horizon-launcher native-build --instance $instanceName --version $version --profile dev --trust-native-code | Out-Host
horizon-launcher play --instance $instanceName
```
