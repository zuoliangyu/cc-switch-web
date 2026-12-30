# Web 跟进 cc-switch v4.0.51–v4.0.64 差异清单

> 状态：进行中（2026-12-27 建立台账；443 项：已迁移 350、待迁移 0、已有 6、不适用 87。建账时：待迁移 350、已有 6、不适用 87）。
> 上游：`upstream` = `git@github.com:farion1231/cc-switch.git`，只读（push URL 为 `DISABLED_READ_ONLY`）。
> 起点：`b0950d3d`（上一轮冻结目标）；目标：`a26b7be87`（v4.0.64 发行说明，2026-12-27）。
> 范围：443 个提交（无合并提交），1134 个文件变化（+156993/−29586）。Web 起点为 `e7634ccc2`（3.7.0）。
> 前一轮：[v4.0.45–v4.0.50 迁移台账](web-parity-post-5eeac32c-2026-12.md)。

说明：Web 仓库与上游无共同 Git 历史，上游 `src-tauri/src/` 对应 Web `backend/src/`。

## 1. 版本分布

| 版本 | 提交数 |
| --- | --- |
| v4.0.51 | 31 |
| v4.0.52 | 27 |
| v4.0.53 | 44 |
| v4.0.54 | 16 |
| v4.0.55 | 40 |
| v4.0.56 | 29 |
| v4.0.57 | 38 |
| v4.0.58 | 23 |
| v4.0.59 | 16 |
| v4.0.60 | 24 |
| v4.0.61 | 40 |
| v4.0.62 | 35 |
| v4.0.63 | 30 |
| v4.0.64 | 49 |
| 未发布 | 1 |

## 2. 建账统计

按第 5 节「批次」列（大类），`—` 为不适用：

| 大类 | 内容 | 待迁移 | 已有 | 不适用 |
| --- | --- | --- | --- | --- |
| A | 代理 / 协议转换 | 51 | 1 | 0 |
| B | 用量 / 价格 | 38 | 0 | 0 |
| C | 供应商 / 配置写入 / 预设 / 模型 | 91 | 1 | 0 |
| D | agy | 29 | 0 | 0 |
| E | Skills / MCP / 同步 / 数据库 / 安全 | 19 | 0 | 0 |
| F | 会话 | 9 | 0 | 0 |
| G | 应用页 / 终端 / 工具安装 / 设置 | 50 | 0 | 0 |
| H | 额度 / 授权中心 | 23 | 1 | 0 |
| I | 引导与功能开关 | 17 | 0 | 0 |
| J | Step Code 新应用 | 3 | 0 | 0 |
| K | 托盘 | 1 | 1 | 0 |
| R | 纯测试 / 重构清理 | 19 | 2 | 0 |
| — | 不适用 | 0 | 0 | 87 |
| 合计 | | 350 | 6 | 87 |

## 3. 执行子批次

350 项待迁移每项恰好属于一个子批次；执行后在第 5 节说明开头写子批次代号并改处置。

| 子批次 | 范围 | 项数 | 提交 | 波次 | 状态 |
| --- | --- | --- | --- | --- | --- |
| P1 | 优先修复：数据库重建、同名 Skill、设置写回旧供应商 | 3 | `1a3041341` `f34d55b77` `89b4612a5` | 1 | 已合入：3 项全部已迁移 |
| P2 | 优先修复：Codex 命名空间工具、上下文上限编辑 | 3 | `a2ab4f431` `d2d5744a7` `7f64fc268` | 1 | 已合入：3 项全部已迁移 |
| P3 | 优先修复：Codex 历史迁移、OpenClaw SQLite 会话 | 2 | `43c449152` `411687cdb` | 1 | 已合入：2 项全部已迁移 |
| A1 | 代理修正（v4.0.51–56） | 22 | `dfc189fd8` `27d17b8cc` `1983b46fa` `c98a9a690` `bba407d69` `a143c42ce` `7c69ecbf7` `80ffe91ae` `a0df1eabe` `3a2559217` `60b157544` `8850c6cdc` `34b2d9603` `e0ffd71b1` `49e07f608` `b9ed8c6d9` `24da83eca` `ab1ef8432` `9187b1522` `34cfb606e` `26ade86e8` `86f760a9a` | 2 | 已合入：22 项全部已迁移 |
| E1 | Skills / MCP / 数据库 | 17 | `17b30dcf4` `6738a51ed` `7946f7e8d` `32607bfbb` `792a5afbe` `c2825a3cb` `b82ef6082` `d1278dbf6` `5a6a69eab` `3332f2938` `105f98741` `91d3e9538` `dfb84fd59` `75272b3ff` `ee48eff08` `e752202c9` `7cb3ace1a` | 2 | 已合入：17 项全部已迁移 |
| G1 | 应用页小修、终端、设置、界面、会话页 | 29 | `d99f7413f` `92597fa66` `9e598900b` `84dfce7cf` `703d9d5b8` `a62f95d31` `993c1c85a` `c45520626` `03948786d` `782f2b87f` `7a58baecc` `a76caf818` `a28374475` `2a11f8b85` `253a49e7e` `b038bf805` `c340c40d1` `4af308d1f` `ea7bd2f57` `a66f88621` `c0ec2d700` `783cf7dce` `7f8215ee7` `deb12b5c6` `415551575` `07421e82a` `57eda6c55` `2f4ed00fa` `ac78878b1` | 2 | 已合入：29 项全部已迁移 |
| A2 | 逐供应商流式覆盖与代理修正（v4.0.57 起） | 19 | `6eac13f70` `a473a6aab` `17aca2bed` `334d06ff2` `eb04ad7d5` `b29d60af5` `aa8d9da17` `a6bae867c` `d4e8b7cf6` `8b57c574d` `6aa60364a` `56ac21cf1` `6c5f88a71` `da8ed8d18` `335270b15` `50ebdaba7` `4a56cace0` `6cf5cd01e` `d46474021` | 3 | 已合入：19 项全部已迁移 |
| D1 | agy 账号、额度、统一 Google 会话 | 16 | `d53cba106` `72dccf7e0` `54b514a78` `ac7425070` `878c21bde` `228deac67` `722ecd566` `28eff4570` `662e21c58` `88e801658` `21adc0b5c` `1442f297c` `869907db5` `464326c5d` `1fe1d88c2` `5e269389d` | 3 | 已合入：16 项全部已迁移 |
| C2 | 供应商表单、聚合档位、通用供应商 | 24 | `491dafd30` `fe15958fa` `4096ec373` `7b88b07cc` `85febea07` `344071905` `019dfc0e9` `6edfdddcd` `209cfa552` `98567666f` `40ada7228` `cf4696209` `c91b52a74` `c30eb4080` `ceca75fd4` `0cefa5d9d` `12c76c183` `bfaf7bf7f` `16169a18e` `1b6355fa8` `53b32e783` `cb338c4b2` `788c88aff` `4dc4bdc63` | 3 | 已合入：24 项全部已迁移 |
| U | 官方账号独立成卡 | 5 | `e34b91cfc` `1375752bf` `a04a8e2a9` `dbc626dd2` `bada57295` | 4 | 已合入：5 项全部已迁移 |
| A3 | Codex 的 Gemini Native 上游、压缩改道、中途改强度 | 14 | `2f4b9abbe` `1822a96fe` `19359f4c8` `199f85afe` `a91ff07b9` `6da6f679f` `7d5eaa6df` `b87db925a` `599ba7fbc` `a70e03dc9` `5b22d96b9` `88aab0f61` `faaabf99e` `866a655f7` | 3 | 已合入：14 项全部已迁移（记录用量强度的部分留给 B2，见第 6 节） |
| G2 | 应用页安装渠道 | 9 | `3db0531db` `4da6f08a5` `397b719c0` `2e51075bd` `94ce2d697` `90266a60a` `901a45bc8` `5f62d5ee4` `b19e77be5` | 4 | 已合入：9 项全部已迁移（WorkBuddy 按版本检测留给 W） |
| W | WorkBuddy 国际版 | 4 | `06984b527` `6b857c090` `8e137c6bc` `f6e583cc9` | 5 | 已合入：4 项全部已迁移（`8e137c6bc` 随第一波提前迁入） |
| B1 | 价格与计费档位 | 19 | `997108791` `fe60b3a3e` `a27869569` `2a95eae4e` `5c494729b` `2926565cf` `70b2b0b65` `8ffd326c0` `cef2d73a7` `60eb38811` `0b7e5cba5` `310b1c6ce` `db7e77036` `8a859cdef` `c38262344` `19b4ae51f` `212616944` `11ea746c7` `f49d5a221` | 4（原第 5 波，提前） | 已合入：19 项全部已迁移 |
| C3 | Codex / Grok / Claude 配置写入（前半） | 17 | `ff0d1c434` `f503a6e3d` `688d208d8` `0f72ad485` `5f077d8f8` `3a6a0ab6d` `4b5fb3e15` `c73c633b1` `18d908925` `80ea5b1ee` `33b4f35d3` `8a7606421` `e313900de` `eaecd437f` `1c79a9ec8` `05d978b50` `bc3d5340e` | 5 | 已合入：17 项全部已迁移 |
| B2 | 推理强度列与各应用用量导入 | 19 | `ae62da59a` `71f5c3565` `4439254ff` `eb3a2ffdd` `5c9b5ca1c` `11321e515` `1bedc2bb1` `4ca942101` `ae7cc91ee` `0629b22c8` `8ef5da9a4` `359f35d59` `029a67b85` `22b5befb9` `0301a64b8` `0b0626ee5` `a21d44c23` `e2c0c3c52` `b9c1f1279` | 5（原第 6 波，提前） | 已合入：19 项全部已迁移（`ae7cc91ee` 的 Step Code 部分留给 J） |
| H1 | 额度节奏、授权中心、Codex OAuth | 22 | `633c51163` `83b947a24` `71c8e1440` `0c1f4d334` `be22dca0b` `0aba09f44` `a155cc432` `f9cd0c736` `7761fd228` `c425ebb13` `f1b8f3f6a` `0e0f644f2` `84edb33c1` `78df45512` `9508d0294` `e8307e8a8` `72f99b742` `69d3fdb77` `02362c868` `679410883` `2db68c25c` `4502c0372` | 6 | 已合入：22 项全部已迁移 |
| G3 | 应用页后续：版本源、NVM、OpenCode Desktop 等 | 19 | `4b7132360` `23b86b1d6` `1e39b90f1` `71f10f083` `fc43d2b0d` `c034f2ec7` `45c2265a1` `abbe89552` `c8388dd25` `04d62a086` `45a084dd7` `7e27d5b68` `a8b346e2d` `061cb31c3` `49a032b06` `e8049ce95` `3b01b73f2` `f0da3f930` `3930b0d92` | 6 | 已合入：19 项全部已迁移（`e8049ce95`、`3930b0d92` 有部分不适用） |
| C3b | Codex / Claude 配置写入（后半）、深链 | 17 | `f22d739bc` `348e90d86` `1ec76c073` `e2bb4567a` `d2317442b` `ec229fe02` `574d5497e` `6c791142c` `2540a2e91` `35d57ce75` `bb5fa9b59` `ac35fdabc` `fa97fce7d` `8e730f4de` `f463a59e5` `c85273670` `cef52bfce` | 6 | 已合入：17 项全部已迁移 |
| C4 | 预设与 OpenKodo 用量 | 29 | `dd5fbbd9d` `5a402b226` `ea47bb832` `caf0508ca` `8a1297404` `ab1e2af67` `ff796d8a2` `20edb1bc8` `89102015a` `193ac16b4` `4af4b48d9` `a40a62c92` `b69c327f7` `9f8bed5d2` `2e40ec83d` `57faa2102` `b04fbe30b` `c3598f121` `c80de12e9` `a7ef6eedb` `4100eb334` `255625801` `5e9758126` `db9f65cce` `3f612792e` `1127f2e4a` `edb2bfd33` `a7dd9b940` `26adc9b8c` | 7 | 已合入：29 项全部已迁移 |
| D2 | agy 后续修正 | 10 | `4badb5c2e` `25fba4ff8` `55d00f76c` `82d89314f` `5a0af9f22` `e8b20d36e` `fc26151cb` `b4d66c4f1` `7b9dc3c5f` `6182d5519` | 7 | 已合入：10 项全部已迁移 |
| J | Step Code 新应用（按终态整体移植） | 3 | `26cc203eb` `819948434` `81da150fe`（另含 `ae7cc91ee` 的 Step Code 部分） | 8 | 已合入：3 项全部已迁移 |
| G4 | 一键重启桌面版（只限本机访问） | 1 | `d510f7652` | 8 | 已合入：1 项已迁移 |
| I | 应用 / 功能开关与引导（按 `3ee13f8ff` 终态一次迁） | 17 | `61868129c` `e09654c6c` `200e2d12e` `1e0b2aea6` `f512ded92` `ed9ba3326` `dbea42aa4` `704b6ef43` `6002ea0e3` `6e89f6310` `9e3c0cdf3` `13e4ac42e` `ed90c6391` `44e31ce24` `fc1db2db1` `0b3053eeb` `3ee13f8ff` | 9 | 已合入：17 项全部已迁移（`6002ea0e3` 只迁选择部分，不自动弹） |
| Z | 清理与测试 | 10 | `2cc9b262f` `1acd9133d` `c50eb5b97` `7e0c4ed70` `ad85d850c` `1c2b2c4e0` `1e523155c` `c940f09cb` `42f9e7cc3` `ccb3eba1c` | 10 | 已合入：10 项全部已迁移 |
| 合计 | | 350 | | | |

## 4. 决策记录

- 沿用前几轮：只维护 zh / en / ja；「打开目录」类功能改为显示 / 复制路径；预设组内 A–Z，不展示赞助标识，推广链接换官网地址；保留 Web 主题；上一轮第 4 节的其他取舍继续有效。
- 2026-12-27 用户定下：
  - 官方账号独立成卡、应用页安装渠道、Step Code、WorkBuddy 国际版四项都迁。
  - 一键重启桌面版（`d510f7652`）只在本机访问时提供：远程访问与 Docker 下隐藏按钮，后端也拒绝执行。
  - Codex Fast 与长上下文计价修正（`fe60b3a3e`）跟上游重算已保存的历史费用。
  - 引导增加应用 / 功能选择，但不对已看过引导的老用户再自动弹一次（`6002ea0e3` 的 `setupTourSeen` 触发部分不迁）。
- 2026-12-29 用户同意给 Web API 加来源检查（Web 自有，不来自上游，单独提交）。原来接口对任何网页开放，没设访问密钥时，用户打开的其他网页能读配置、触发安装卸载。规则在 `backend/src/web_origin.rs`：
  - 没设访问密钥时，拒绝其他网页发来的请求；`Host` 是普通公网域名时也拒绝（防止网页把自己的域名解析到本机）。`localhost`、IP、不带点的机器名、`.local` / `.lan` / `.internal` / `.home.arpa` 照常可用。
  - 用其他域名或反向代理访问时，设置访问密钥，或把网址写进 `CC_SWITCH_WEB_ALLOWED_ORIGINS`。发布说明要写这一条：这类部署升级后不设置会打不开，页面会说明要设什么。
  - 设了访问密钥就不检查来源；跨源读取（CORS）始终只对允许名单开放，前后端分开部署的也要写名单。静态页面不受限制，命令行工具不受影响。
  - 验证（Windows）：前端 381 个文件 4613 项、Rust 5532 项通过（0 失败，13 忽略），类型检查、rustfmt、prettier 通过。还没有启动真实服务在浏览器里试，收尾验收时一起做（本机地址、开发模式、反向代理三种）。
- 协调者按已有取舍定下的项（用户可推翻）：
  - `17b30dcf4`：迁移前备份失败时停止启动并写明原因；上游弹窗里的「不备份继续」改为需显式设置的环境变量。
  - `1127f2e4a`：Web 没有赞助标记，ZCode / CodeBuddy 从 WorkBuddy 的 Chat 预设全部派生。
  - `633c51163`：88API 余额查询跟上游，新增该预设时自动启用。
  - `d99f7413f`：侧栏跟上游，已安装的应用排前。
  - `7761fd228`：Web 托盘不画额度节奏，设置只留开 / 关。
  - `17aca2bed`：照迁，直连上游的 POST 送达后不再自动重发。
- Schema：Web 当前 29，只有 J 需要升版本；`ae62da59a`、`c38262344` 按上游幂等补列，不升版本号。

## 5. 提交矩阵

| 提交 | 版本 | 标题 | 批次 | 说明 | 处置 |
| --- | --- | --- | --- | --- | --- |
| `091f425b2` | v4.0.51 | perf(ci): speed up macOS backend checks via split lib/integration tests and incremental codegen (#10338) | — | 只改上游 `.github/workflows/ci.yml` 与它的契约用例 `ciWorkflow.test.ts`；Web 不跟上游 CI，也没有这条用例 | 不适用 |
| `e79658f92` | v4.0.51 | fix(i18n): refine Korean UI and tray translations (#10325) | — | 只改韩语界面文案和 `tray.rs` 里的韩语文字；Web 只有 zh / en / ja | 不适用 |
| `d99f7413f` | v4.0.51 | feat(settings): 优化应用配置侧边浮动快速跳转并统一三端应用排序 (#10347) | G | 新增 `useAppDisplayOrder`（已安装的排前、未安装的排后，结果缓存在 localStorage），侧栏与设置「应用配置」共用；应用配置页加浮动快速跳转栏 `AppConfigSideNav`。Web 只有应用页分已装 / 未装，`WebSidebar.tsx`、`AppConfigSection.tsx`、`SettingsPage.tsx` 没有；去掉 `isTauri` 判断，安装状态走 Web 自己的接口。侧栏顺序会变，规模中 | 已迁移 |
| `13131e285` | v4.0.51 | refactor(proxy): decouple failover route writeback from AppHandle (#10018) | A | 上游让故障转移写回在没有 Tauri `AppHandle` 时也能取到 `AppState`。Web 的 `backend/src/proxy/failover_switch.rs` 本来就只持有 `Database`、经 `events::emit` 通知前端，不依赖 AppHandle，目的已达到 | 已有 |
| `1bedc2bb1` | v4.0.51 | feat(usage): 模型 / 供应商统计表支持点击表头排序 (#10383) | B | 模型与供应商统计表每列可点表头排序（默认请求数降序，「—」始终排最后，换排序回第一页，不记忆）。纯前端：新增 `src/components/usage/statsSort.ts`，改 `statsColumns.tsx`、`ModelStatsTable.tsx`、`ProviderStatsTable.tsx`；Web 三个文件同源、无排序。规模中 | 已迁移 |
| `e2c0c3c52` | v4.0.51 | fix(agy): recover historical token usage from native database (#8914) | D | 旧会话记录里没有 token 数的回复改从原生数据库补回，同步游标升到 v6 以重扫历史。Web `backend/src/services/session_usage_agy.rs:92` 仍是 `v5`，`exported` 也没排除无计数的行；连同 `native_models.rs` 迁移。规模小到中，升级后首次同步会重扫 agy 历史 | 已迁移 |
| `9e598900b` | v4.0.51 | fix(terminal): preserve shell aliases when opening a provider terminal (#9015) | G | 按用户配置文件选 bash 启动参数，环境变量改用赋值前缀，使别名和函数能展开。Web 没有 `terminal_launch.rs`：`commands/misc.rs` 的 `env_launch_command` 与启动脚本直接用 bash 跑程序，不经用户 shell，别名本来就不生效；要先补「在用户 shell 里执行」这一层再套补丁。规模中，只对 macOS / Linux 桌面有意义 | 已迁移 |
| `633c51163` | v4.0.51 | feat(usage): built-in 88API balance query, enabled when the provider is added (#8773) | H | 用供应商自己的 Key 查 88API 余额（`/api/usage/token/`，认 88api.ai / 88api.net 的 HTTPS 地址），新增该预设时自动启用余额模板。改 `backend/src/services/balance.rs`、`src/config/balanceProviders.ts`、`useProviderActions.ts` 与对照夹具 `backendConstants.json`；Web 都有同源文件、无 88API。自动启用只给这一家，是否保留可由用户定。规模中 | 已迁移 |
| `64237c52e` | v4.0.51 | fix(prompts): open prompt file folder instead of app config folder (#10376) | — | 把「打开文件夹」改为打开提示词文件所在目录。Web 提示词页没有打开目录的入口（`src/components/prompts`、`promptsApi` 均无），沿用「打开目录类功能改为显示 / 复制路径」的取舍，没有可修的对应代码 | 不适用 |
| `d53cba106` | v4.0.51 | fix(agy): show stored last_quota snapshot for current account in Auth Center (#10316) | D | 授权中心里当前登录的 agy 账号也先显示上次保存的额度，刷新失败时保留旧值并提示。Web `AccountQuota.tsx` 的 `CurrentAgyAccountQuota` 只用实时查询结果，快照只给非当前账号；改 `AccountQuota.tsx`、`src/lib/query/subscription.ts` 与三语文案。后续 `88e801658`、`21adc0b5c` 又改同处，按终态迁。规模中 | 已迁移 |
| `72dccf7e0` | v4.0.51 | fix(agy): preserve manual notes in Antigravity official card subtitle (#10404) | D | agy 官方卡副标题保留用户写的备注。Web `ProviderCardAccountLines.tsx` 的 `AgyOfficialSubtitle` 没有 `manualNote` 参数，查到账号后备注被盖掉；`ProviderCard.tsx:276` 已算出 `manualNote`，传进去即可。规模小；副标题随后被 `e34b91cfc` 改写 | 已迁移 |
| `54b514a78` | v4.0.51 | fix(agy): keep aggregation models when the default provider's list fails | D | 聚合模式取默认那家的模型列表时先解压再解析，`/v1beta/models` 不可用再试 `/v1/models`，10 秒内都不行就只返回成员的模型。Web `proxy/handlers.rs` 的 `agy_upstream_model_list_with` 直接解析原始字节、丢掉 `content-encoding`，问题相同。规模中 | 已迁移 |
| `6eac13f70` | v4.0.51 | feat(claude-desktop): add User-Agent and request overrides to the provider form | C | Claude Desktop 表单加「高级选项」（自定义 User-Agent、请求头与请求体覆盖），拉模型列表时也带上；官方卡与 Copilot 卡不显示。Web `ClaudeDesktopProviderForm.tsx` 没有这几个字段，可复用 Claude 表单的组件；后端只加用例。`a473a6aab` 依赖这一节。规模小到中 | 已迁移 |
| `ac7425070` | v4.0.51 | fix(agy): check the gateway before switching accounts for a terminal | D | 官方卡开终端时先检查第三方网关、通过后才切 agy 全局登录。Web `commands/misc.rs` 的 `open_provider_terminal_internal` 先调 `switch_to_bound_account`，网关检查在后面的 `terminal_launch` 里，拒绝时登录已被切走，问题相同。规模小 | 已迁移 |
| `878c21bde` | v4.0.51 | feat(agy): ship Gemini 4 models and thinking levels with nine more presets | D | 再给 9 家中转的 agy 预设补 Gemini 4 模型表（七牛 Hydrogen / Carbon / Argon，其余 8 家 Hydrogen / Neon / Carbon）。改 `src/config/geminiProviderPresets.ts` 约 21 行；设计文档与手册不迁。DMXAPI 等后续有增删，合并时看终态。规模小 | 已迁移 |
| `dfc189fd8` | v4.0.51 | fix(proxy): keep Codex command session snapshots out of the system prompt | A | Codex 的 `<command_sessions>` 快照留在原位置（接在上一条工具结果后，或作为用户文本），不再挪进系统提示导致上游缓存失效。Web `transform_codex_chat.rs`、`transform_codex_anthropic.rs` 没有这个判断；两文件同源，可套补丁。规模中 | 已迁移 |
| `27d17b8cc` | v4.0.51 | fix(codex): keep quota protection engaged after a threshold is reached | A | 额度保护到阈值后不再提前放行：查询失败保留旧读数并 5 分钟后重试，响应头读数在窗口内只升不降，单个模型的限额单独存。改 `proxy/codex_quota_protection.rs`（改动约 430 行）、`forwarder.rs` 与三语说明；Web 同源。上游注明没用真实到限账号试过。规模中 | 已迁移 |
| `228deac67` | v4.0.51 | feat(agy): discover Orca's per-chat Antigravity sessions | D | 会话列表与用量扫描加上 Orca 每个对话的私有目录（`agy-sessions/<hash>` 或 `~/.gemini/sessions/<hash>`），只读、无恢复命令，排在 CLI 目录之前。改 `session_manager/providers/agy.rs`、`session_usage_agy.rs`、`src/components/sessions/utils.ts`；Web 无此目录。范围后段 `1fe1d88c2` 再补 Linux 与 WSL。规模中 | 已迁移 |
| `722ecd566` | v4.0.51 | fix(agy): send Google's Gemini API key only as x-goog-api-key | D | 直连 Google 官方地址的 genai 卡把 `gateway.apiKey` 写空、Key 只放 `x-goog-api-key`，否则 agy 会多发 Bearer 而 401；读回时从请求头取 Key。改 `live/project/agy.rs`、`agy_config.rs`；Web 投影仍两处都写。规模小，`28eff4570` 复用这里的判断 | 已迁移 |
| `b5d9c48b7` | v4.0.51 | fix(linux): don't hide the tray icon right before exiting | — | 只改桌面端重启前隐藏托盘图标的 Linux 分支；Web 的托盘只在 Windows / macOS 编译，Linux 包没有托盘 | 不适用 |
| `84dfce7cf` | v4.0.51 | fix(apps): keep app names readable in narrow windows | G | 应用页「重试」改成带提示的图标按钮，版本列按内容定宽、最多 168px。Web `AppsPage.tsx:205` 仍是固定 168px，1309 行的重试仍是文字按钮，问题相同。规模小 | 已迁移 |
| `703d9d5b8` | v4.0.51 | fix(apps): say "Not detected" for Antigravity Desktop and explain its switch | G | Antigravity 桌面端没找到时改说「未检测到」，帮助里说明侧栏开关与上面的 CLI 行共用。Web `AppsPage.tsx` 的 `agyDesktopSubRow` 仍用 `common.notInstalled`；改这一处与三语 `agyDesktopHelp`。规模小 | 已迁移 |
| `8a4fb544a` | v4.0.51 | fix(windows): lower the minimum window height to fit scaled screens | — | 只改桌面窗口最小高度（`window_fit.rs`、`tauri.windows.conf.json`）；Web 在浏览器里运行，没有窗口尺寸设置 | 不适用 |
| `28eff4570` | v4.0.51 | fix(agy): send only x-goog-api-key to Google in routing mode | D | 路由模式下发往 Google 官方地址（或没填地址）的 genai 请求只带 `x-goog-api-key`。Web `proxy/providers/agy.rs` 的 `get_auth_headers` 总是先发 Bearer，问题相同；连带 `auth.rs`、`claude.rs` 的鉴权策略分支。依赖 `722ecd566` 的地址判断；Web 适配器接口不返回 `Result`，需手工合。规模小 | 已迁移 |
| `a62f95d31` | v4.0.51 | fix(wsl): run tool CLIs with wsl.exe --exec | G | 经 WSL 跑工具命令改用 `--exec`，避免发行版默认 shell 先展开脚本里的变量，导致插件页误报「未安装」；另把 `MINIMAX_DATA_DIR` 转成 Linux 路径。Web 对应 `commands/tool_management.rs:1567`（仍是 `--`）和同文件的路径变量清单；CI 部分不迁。Web 的 OpenCode 模型列表直接跑本机命令，不经这里。规模小 | 已迁移 |
| `ff0d1c434` | v4.0.51 | feat(codex): let each model choose its tool mode | C | Codex 模型列表每行加 `toolMode`（`direct` / `code_mode_only`），只对原生 Responses 写入目录并留 `cc_switch_tool_mode` 标记，聚合按实际生效的模式分组。改 `codex_config.rs`、`CodexFormFields.tsx`、`ProviderForm.tsx`、`useCodexConfigState.ts`、`types.ts` 与三语文案；Web 已有同类的 Fast / Lite 可照做。说明文字以 `f503a6e3d` 为准。规模中 | 已迁移 |
| `993c1c85a` | v4.0.51 | feat(terminal): add OxideTerm on macOS | G | macOS 首选终端加 OxideTerm（应用包内 CLI 的 `terminal --cwd … -- <程序>`，丢弃标准输出以免卡住）。Web 没有 `session_manager/terminal`，开终端与恢复会话都走 `commands/misc.rs` 的 `launch_macos_command_terminal`；另改 `settings.rs` 注释、`TerminalSettings.tsx` 与三语文案。上游注明没在真机试过。规模小 | 已迁移 |
| `5e269389d` | v4.0.51 | fix(providers): hide universal providers when adding an Antigravity provider | C | 添加 Antigravity 供应商时不再显示统一供应商，改成只列 Claude Code / Codex / Gemini 三个支持的应用。Web `AddProviderDialog.tsx:119` 的排除名单同样漏了 agy，问题相同。规模小 | 已迁移 |
| `f503a6e3d` | v4.0.51 | fix(codex): shorten the tool mode help text | C | 缩短 `ff0d1c434` 的工具模式说明；随它一起按终态文案迁 `CodexFormFields.tsx` 与 zh / en / ja。规模小 | 已迁移 |
| `dca8e63bf` | v4.0.51 | docs(manual): cover v4.0.51 changes | — | 只改上游用户手册 | 不适用 |
| `4427ea04b` | v4.0.51 | chore(release): v4.0.51 | — | 上游版本号与 CHANGELOG | 不适用 |
| `53d25c999` | v4.0.52 | docs(release): add v4.0.51 release notes | — | 上游发行说明与 whats-new | 不适用 |
| `42429ffb1` | v4.0.52 | test(agy): wait for the complete pid in the ACP login mocks | R | 用例等 PID 写完整再读。Web 在 3.7.0 前已自行修过：`backend/src/services/agy_account/tests.rs:1961` 的 `wait_pid` 等到能解析出数字为止 | 已有 |
| `83e241cc5` | v4.0.52 | test(commands): read an uncached app in the startup contention test | — | 只改上游 `commands/startup_tests.rs` 的启动争用用例；Web 没有这个文件，也没有对应的 Tauri 命令启动用例 | 不适用 |
| `4dc4bdc63` | v4.0.52 | test(codebuddy): wait for the account name to reach the name field | R | 用例等名称框同步后再断言。Web `tests/components/CodebuddyProviderForm.test.tsx:487` 仍是立即断言，可直接套用。规模小；该段用例随后被 `e34b91cfc` 重写，若一起迁以其终态为准 | 已迁移 |
| `c2825a3cb` | v4.0.52 | fix(skills): Windows 下 Antigravity 技能同步强制使用真实目录复制 (#10422) | E | Windows 上 agy 会跳过目录联接 / 符号链接，改为复制真实目录，启动后在后台把存量链接换成真实目录；归属检查忽略 Python 字节码缓存。改 `services/skill.rs`、`skill/sync.rs`、`skill/update.rs`、`skill/tests.rs`；Web 启动钩子改挂到服务启动处。只在 Windows 服务端生效。规模中 | 已迁移 |
| `83b947a24` | v4.0.52 | feat(quota): 为授权中心、展开额度条与托盘面板添加时间进度基准线（闸刀） (#10388) | H | 额度条加时间进度线与用量节奏徽标，后端按档位给周期长度（`provider.rs` 的 `PaceWindow`、`subscription*.rs`、`coding_plan.rs`、`balance.rs`）。Web 有 `QuotaLines.tsx`、`quotaRules.ts`，无 `quotaPace` / `QuotaMeter`；托盘面板与 `tray.rs` 的面板数据不适用。徽标样式、开关和修正以范围后段 `7761fd228`、`f1b8f3f6a`、`78df45512` 等终态为准。规模大 | 已迁移 |
| `1983b46fa` | v4.0.52 | fix(codex): allow official models as aggregation sub-agents (#8776) | A | Codex 聚合的默认那家是官方时，可选它自己的模型当子代理；默认换成第三方后不让同名模型顶替。改 `mode/controller.rs`、`mode/stack.rs`、`codex_direct.rs` 与 `ModeDialog.tsx`、`StackSubagentFields.tsx`、`SwitchModePanel.tsx`；Web 的 `ModeDialog.tsx` 仍过滤掉默认那家。Web 没有 `StackSettingsSheet` 的同名用例。规模中 | 已迁移 |
| `20e027f00` | v4.0.52 | fix(terminal): restore Ghostty session resume via --input=raw: (#5572) | — | 上游恢复会话时把 `-e <shell> -l -c <命令>` 传给 Ghostty，命令会被拆错，改用 `--input=raw:`。Web 没有这条路径：`misc.rs` 的 `launch_macos_open_app` 先写脚本文件，再传 `-e bash <脚本>`，不含整段命令。没在 macOS 真机核实 Web 的写法在 Ghostty 下是否正常 | 不适用 |
| `dd5fbbd9d` | v4.0.52 | chore(presets): point AICodeMirror at its root host with a backup endpoint | C | AICodeMirror 改用根域名（Codex / Grok Build / OpenCode 用 `/v1`），并加备用地址。Web 各预设仍是 `/api/claudecode`、`/api/codex/backend-api/codex`、`/api/gemini` 旧路径；路径改动在此、域名以 `5a402b226` 为准，两项一起按终态迁，涉及 9 个预设文件与 Pi 用例。规模小 | 已迁移 |
| `71c8e1440` | v4.0.52 | fix(gemini): explain the Gemini CLI shutdown instead of reporting an expired login | H | Gemini CLI 对个人账号停服时说明原因，不再报登录过期；官方预设提示 OAuth 只适用于 Code Assist 标准 / 企业版。改 `services/subscription.rs`、`SubscriptionQuotaFooter.tsx`、`GeminiFormFields.tsx`、预设与三语文案；Web 原生托盘也适用：`backend/src/tray/quota.rs` 的 `QuotaFailure` 与 `model.rs` 三语文字各加一项。规模中 | 已迁移 |
| `c45520626` | v4.0.52 | fix(apps): say "Not detected" for desktop apps that aren't installed | G | Claude Desktop、ZCode、WorkBuddy 没装时显示「未检测到」，装了没配置才显示「未接入」。Web `AppsPage.tsx` 的 `renderRow` 三处都只看是否已接入，可直接改；与 `06984b527` 的 WorkBuddy 行同处，先后注意。规模小 | 已迁移 |
| `03948786d` | v4.0.52 | fix(plugins): give Codex plugin listing the network time budget | G | Codex 插件列表的超时从 90 秒改为 300 秒，避免冷拉目录时反复超时。Web `services/plugin_manager/mod.rs:937` 对各应用统一用 `LIST_TIMEOUT`（90 秒），按应用选 `NETWORK_TIMEOUT` 即可。规模小 | 已迁移 |
| `f463a59e5` | v4.0.52 | feat(deeplink): accept fableModel for Claude and Claude Desktop links | C | 深链支持 `fableModel`，写入 Claude / Claude Desktop 的 Fable 档，确认框显示。Web 深链在前端：改 `src/lib/deeplink/{types,parser,importer}.ts` 与 `DeepLinkImportDialog.tsx`、三语文案，把上游 `deeplink/provider.rs` 的逻辑和用例改写过来；`deplink.html`、手册与站点指南不迁。规模小 | 已迁移 |
| `0c1f4d334` | v4.0.52 | fix(quota): show an empty Command Code balance as used up | H | Command Code 三类余额都为 0 且没有消费时按已用完（100）显示，不再显示剩余 100%。Web `services/coding_plan.rs:1007` 同样在总额为 0 时回落到 0，可直接套用并带用例。规模小 | 已迁移 |
| `c98a9a690` | v4.0.52 | fix(copilot): send MAI Code models to Responses for Claude requests | A | Copilot 的 `mai-` 模型若声明支持 `/responses`，Claude 请求就走 Responses，走 Chat 会 400。Web `proxy/forwarder/copilot.rs` 的 `copilot_api_format_for_model` 只收厂商和端点，要多传模型 id。规模小 | 已迁移 |
| `bba407d69` | v4.0.52 | fix(proxy): recognise Bedrock's "invalid encrypted reasoning" rejection | A | 不透明状态整流器认出 Bedrock（经 LiteLLM）的 `invalid encrypted reasoning` 报错，去掉别家的推理条目后重试一次。Web `proxy/opaque_state_rectifier.rs` 同源且没有这句，可直接套用。规模小 | 已迁移 |
| `688d208d8` | v4.0.52 | fix(codex): drop a catalog row's image-input flag when its model changes | C | Codex 模型行换了模型 ID 时清掉旧模型的 `inputModalities`，免得新模型被标成不支持图片。只改 `CodexFormFields.tsx`；Web 会保留旧值（没有看到换模型时清除的代码）。上游用例文件 `CodexFormFields.catalogReorder.test.tsx` Web 没有，用例要另放。规模小 | 已迁移 |
| `aa7a42f5a` | v4.0.52 | fix(agy): stop deleting an aggregated card from deadlocking on its own lock | — | 上游删除 agy 卡时先拿切换锁，再调用会拿同一把锁的 `set_stack_member` 而死锁。Web `ProviderService::delete` 走 agy 时不拿这把锁，也不调用 `set_stack_member`（全仓只有用例和模式接口调用），没有这个死锁。相关差异：Web 删除后不把该卡移出聚合名单 | 不适用 |
| `6b857c090` | v4.0.52 | fix(workbuddy): switch accounts in the auth dir WorkBuddy 5.13 moved to | H | WorkBuddy 5.13 把登录文件迁到 `~/.workbuddy/auth`，切号要写新目录；旧版仍用原目录，每次调用时判断。Web `services/workbuddy_account/mod.rs` 只认 `CodeBuddyExtension/Data/Public/auth`，在新版上切号会显示成功但不生效。`06984b527` 随后把路径按版本重写，建议一起按终态迁。规模小到中 | 已迁移 |
| `997108791` | v4.0.52 | fix(usage): price Claude logs against dotted models.dev pricing rows | B | 价格表里带点的 `claude-*` 行也能匹配日志里的短横线写法（只在其他匹配都失败后用），并补 Claude Mythos 5.2 价格。改 `services/usage_stats.rs`、`database/schema.rs` 的价格种子与用例；Web 无 5.2 行也无反向别名。只加种子数据，不改 schema 版本。规模小到中 | 已迁移 |
| `58c12c046` | v4.0.52 | docs(i18n): word the cross-provider sub-agent warning as a condition | — | 只改 de / ko / tr / ru 文案和日语手册；zh / en / ja 界面文案在 `1983b46fa` 里 | 不适用 |
| `06984b527` | v4.0.52 | feat(workbuddy): support WorkBuddy AI alongside the China edition and fix Windows detection (#10154) | C | WorkBuddy 分国际版（WorkBuddy AI，`~/.workbuddy-ai`）与国内版，账号、额度、模型、MCP、Skills、MEMORY.md 跟随所选版本，会话与用量两边都读；另修 Windows 非默认目录探测。Web 只支持国内版；做法可参照已迁的 Qoder 版本选择。设置加 `workbuddyEdition`、`workbuddyAiConfigDir`，不改数据库；原生托盘的卡片列表也要按版本。上游 62 个文件 +5460，规模大，风险高 | 已迁移 |
| `92597fa66` | v4.0.52 | fix(usage): align app filter chips with useAppDisplayOrder (#10439) | B | 用量页的应用筛选按 `useAppDisplayOrder` 排（已装在前）。Web `UsageDashboard.tsx:576` 已按 `appOrder` 排，只差已装优先；依赖 `d99f7413f`。规模小 | 已迁移 |
| `5419039d4` | v4.0.52 | fix(a11y): name the Base64 inputs in the deeplink generator (#10443) | — | 只改仓库根目录的链接生成器 `deplink.html`；Web 没有这个页面 | 不适用 |
| `be22dca0b` | v4.0.52 | fix(claude): show the Max 20x plan as Ultra and Max 5x as Max (#10435) | H | Claude 套餐改名：Max 20x 显示为 Ultra，Max 5x 显示为 Max。Web `src/lib/claudePlan.ts` 与三语 `max5x` / `max20x` 仍是旧名，可直接套用并改用例。规模小 | 已迁移 |
| `a143c42ce` | v4.0.52 | fix(codex): flatten namespace tools for OpenCode-routed Muse models (#10432) | A | 经 opencode.ai 的 `muse-*` 模型也展平 / 还原 namespace 工具，并把 xAI 专用清洗拆成单独判断，免得误伤。改 `forwarder/request_body.rs`、`handlers.rs`、`providers/{codex,mod,transform_codex_responses_xai_sanitize}.rs`；Web 仍用同一个判断兼管两件事（`handlers.rs:1477` 的 `xai_native`）。规模中 | 已迁移 |
| `54ed5c287` | v4.0.52 | chore(release): v4.0.52 | — | 上游版本号与 CHANGELOG | 不适用 |
| `74136b06f` | v4.0.53 | docs(release): add v4.0.52 release notes | — | 上游发行说明与 whats-new | 不适用 |
| `9c1d7091e` | v4.0.53 | feat(bundle): maintain Windows installer metadata for MSI packages (#8114) | — | 只改 Tauri 的 MSI 打包元数据与 WiX 模板；Web 不出 MSI 安装包 | 不适用 |
| `7c69ecbf7` | v4.0.53 | fix(proxy): include content in streaming message start (#7396) | A | Chat 转 Anthropic 流的 `message_start` 补 `content` 等必有字段。Web `proxy/providers/streaming.rs:428` 的消息体没有 `content`，可直接套用。规模小 | 已迁移 |
| `c91b52a74` | v4.0.53 | fix(opencode): fall back to model IDs for blank display names (#7543) | C | 写 OpenCode 配置时把空白的模型显示名换成模型 ID，其余内容不动。只改 `backend/src/opencode_config.rs`（多半是用例）；Web 该文件没有空白名处理。规模小 | 已迁移 |
| `c30eb4080` | v4.0.53 | fix(providers): block hidden list search shortcut behind panels (#7720) | C | 全屏面板盖住供应商列表时，Cmd / Ctrl+F 不再触发列表搜索。Web `ProviderList.tsx:357` 有同样的全局监听、没有这个判断；改 `FullScreenPanel.tsx`、`ProviderList.tsx`、`src/utils/domUtils.ts`。规模小 | 已迁移 |
| `32607bfbb` | v4.0.53 | feat: set .cc-switch permission to 0700 (#10116) | E | Unix 上把默认数据目录设为 0700，符号链接与别的用户的目录不动。Web 数据目录是 `~/.cc-switch-web`，要改在 `config.rs` 的 `get_default_app_config_dir()` 上、由服务启动时调用，不能去改桌面版的 `~/.cc-switch`；数据库文件已是 0600。Docker 挂载目录属主不同时会跳过，需确认。规模小 | 已迁移 |
| `ea47bb832` | v4.0.53 | feat(workbuddy): add AICodeMirror and AWS Bedrock chat presets | C | WorkBuddy 加 AICodeMirror（`gpt-6.2-sol`）与 AWS Bedrock（`openai.gpt-oss-120b`）两个预设。只改 `src/config/workbuddyChatPresets.ts`；Web 没有这两项，按组内 A–Z 放，AICodeMirror 地址以 `5a402b226` 为准。规模小 | 已迁移 |
| `8d4d9bb88` | v4.0.53 | ci: register config.rs in macos_full | — | 只改上游 CI 路径过滤 | 不适用 |
| `e34b91cfc` | v4.0.53 | feat(providers): show each official account as an individual card (#10007) | C | 授权中心每个官方账号自动生成一张供应商卡（Claude、Codex、Grok Build、agy、Copilot、WorkBuddy、CodeBuddy），本机没有该账号时隐藏；加删账号只在授权中心，已绑定的卡不能删或改绑。Web 仍在表单里选账号，也没有官方种子表（`OFFICIAL_SEEDS`），要先补；只加卡片行，不改 schema。原生托盘的隐藏规则也适用。终态含 `1375752bf` 与后段 `a04a8e2a9`、`dbc626dd2`、`bada57295`。上游 85 个文件，规模大，风险最高，建议请用户定 | 已迁移 |
| `deb12b5c6` | v4.0.53 | feat(sessions): add a chapters-only view to the session outline (#9837) | F | 会话目录加「只看章节」开关，切换后保持当前轮可见。改 `SessionOutline.tsx`、`reader/i18n.ts`、三语文案与 `SessionReader.test.tsx`；Web 同源，章节数据已有、没有开关。规模小 | 已迁移 |
| `662e21c58` | v4.0.53 | fix(agy): prevent rapid account switches from recording stale quota (#10405) | D | 快速切换 agy 账号时，旧查询结果不再记到新账号上。大改 `commands/agy_account.rs`（约 1000 行，含大量用例）与 `services/agy_account/mod.rs`；Web 同源但去掉了 Tauri，需手工合。`88e801658` 与后段 `e8b20d36e` 继续改同处，建议依次迁。规模大 | 已迁移 |
| `80ffe91ae` | v4.0.53 | fix(proxy): add required Responses SSE fields for Grok Build on Chat/Anthropic upstreams (#7908) | A | 由 Chat / Anthropic 转出的 Responses 流补 `sequence_number`、字符串错误码与 `input_tokens_details`，否则 Grok Build 解析失败。Web 的 `codex_responses_sse.rs`、`streaming_codex_{chat,anthropic}.rs`、`transform_codex_anthropic.rs` 都没有生成 `sequence_number`；同源可套补丁。规模中 | 已迁移 |
| `1f287a669` | v4.0.53 | ci: allow pull_request_target for the two PR triage workflows (#10463) | — | 只改上游 GitHub 工作流策略 | 不适用 |
| `5a402b226` | v4.0.53 | chore(presets): move five sponsors to their new domains | C | APINebula、PackyCode、9527CODE、AICodeMirror、RunAPI 换新域名，旧地址留作备用。改 10 个预设文件（含 `workbuddyChatPresets.ts`）与相关用例；README 赞助行、邀请链接不迁，`websiteUrl` 只写官网。与 `dd5fbbd9d` 一起按终态做，已有卡片不动。规模小到中 | 已迁移 |
| `dfb84fd59` | v4.0.53 | fix(codex): keep system-managed node_repl and computer-use out of MCP sync (#10261) | E | Codex 自己管理的 `node_repl`、`computer-use` 不再被导入成用户 MCP，写配置时也不删。改 `codex_config.rs`、`live/project/codex.rs`、`mcp/codex.rs`；Web 后端没有这两个名字的处理。规模中 | 已迁移 |
| `75272b3ff` | v4.0.53 | feat(mcp): surface unmanaged local servers before import (#8567) | E | MCP 页提示各应用里还没纳入管理的 MCP，可勾选导入或忽略。后端 `services/mcp.rs` 加只返回名字的扫描、导入接口加可选 id 清单，`mcp/*.rs` 各加读取；前端新增 `McpDiscoveryImportDialog.tsx`，改 `UnifiedMcpPanel.tsx`、`useMcp.ts`。Web 目前只有整批导入；要加 HTTP 路由、运行时客户端与 MSW，上游集成用例要改写。规模大 | 已迁移 |
| `f6e583cc9` | v4.0.53 | test(mcp): pin the WorkBuddy edition in the discovery fixture | R | `75272b3ff` 的发现用例里固定 WorkBuddy 版本，不受界面语言影响。Web 没有 `tests/integration`，随 `75272b3ff` 改写用例时，若 `06984b527` 已迁就带上这一行设置。规模小 | 已迁移 |
| `fe60b3a3e` | v4.0.53 | fix(usage): price GPT-6.3 Astra, Codex Fast and long-context requests (#10490) | B | 补 GPT-6.3 Astra 价格；Codex Fast 按 2 倍、超过 272K 输入按长上下文价计费，已存的 Codex 会话行在下次同步时重算一次。新增 `proxy/usage/codex_pricing.rs`、`session_usage_codex/reprice.rs`，改 `handlers.rs`、`response_processor.rs`、`usage_stats.rs`、`session_usage_codex.rs`。只用已有的 `parser_state` 列，不改 schema，但会改动历史费用；后段 `c38262344`、`f49d5a221` 继续改。规模大 | 已迁移 |
| `8e137c6bc` | v4.0.53 | fix(quota): pass live now to WorkBuddy and CodeBuddy credit expiry views (#10499) | H | WorkBuddy / CodeBuddy 积分到期信息随时间刷新，过期的及时消失。Web `WorkBuddyQuotaFooter.tsx`、`CodebuddyAccountQuotaFooter.tsx` 没用 `useNow`，`workbuddyQuota.ts` 默认取调用时的时间；另改 `QuotaLines.tsx`、`quotaRules.ts`、`AccountQuota.tsx`。与 `83b947a24` 同改额度组件，接在其后。规模中 | 已迁移 |
| `a27869569` | v4.0.53 | fix(pricing): sort model names case-insensitively (#10479) | B | 价格表按显示名排序时忽略大小写。Web `backend/src/commands/usage.rs:185` 仍是 `ORDER BY display_name`，可直接套用并带用例。规模小 | 已迁移 |
| `a0df1eabe` | v4.0.53 | fix(proxy): retry Claude adaptive-thinking rejections (#10460) | A | 认出「必须用自适应思考、可省略 thinking」的报错，去掉 `thinking: disabled` 后重试一次。Web `proxy/thinking_budget_rectifier.rs:131` 的匹配没有这种措辞。与 `3a2559217` 改同一函数，一起迁。规模小 | 已迁移 |
| `782f2b87f` | v4.0.53 | fix(a11y): improve keyboard navigation and screen-reader names for controls (#10469) | G | 各页图标按钮、下拉框补可读名称，新增 `IconButton`，`SelectTrigger` 类型要求必须有名称。Web `BackupListSection.tsx`、`openclaw` 面板等没有 `aria-label`；类型收紧后 Web 专有页面的 `SelectTrigger` 也要一并补。涉及约 20 个组件与三语文案，规模中 | 已迁移 |
| `3a2559217` | v4.0.53 | fix(proxy): rectify thinking:disabled rejection for OpenRouter providers (#10446) | A | OpenRouter 拒绝 `thinking: disabled`（`Reasoning is mandatory…`）时也去掉后重试，签名整流范围不变。Web `forwarder.rs:2447` 的 `uses_anthropic_rectifiers` 不含 OpenRouter，匹配规则也没有这句。与 `a0df1eabe` 一起迁。规模小 | 已迁移 |
| `3db0531db` | v4.0.53 | fix(windows): upgrade Scoop-installed CLIs with scoop update (#10452) | G | Scoop 装的命令行工具改用 `scoop update <应用>` 升级，认不出时保持「非托管」，不再另装一份 npm 版。Web `tool_lifecycle_command.rs` 只在探测里认 Scoop，升级没有这一支；同源可套补丁。全局安装的 `-g` 在范围后段 `a8b346e2d`。只在 Windows 服务端生效。规模中 | 已迁移 |
| `0aba09f44` | v4.0.53 | feat(claude): show the plan name Claude Code caches for the default login (#10450) | H | 没绑账号的 Claude 官方卡优先显示 `.claude.json` 缓存的套餐名，并核对与凭据是同一个登录。改 `services/claude_account/{identity,mod,snapshot}`、`services/subscription.rs`、`src/lib/claudePlan.ts`、`ProviderCard.tsx`；Web 没有读这个字段。接在 `be22dca0b` 之后。规模中 | 已迁移 |
| `452b3bdc3` | v4.0.53 | fix(linux): align X11 tray resizing and startup geometry (#10311) | — | 只改 Linux 桌面窗口与托盘面板的尺寸处理；Web 没有这两样 | 不适用 |
| `0f72ad485` | v4.0.53 | fix(grok): keep user config.toml on official switch and add the official config editor (#7817) | C | Grok 官方卡编辑页加 config.toml 编辑器，走现有的编辑器保存流程，官方内容只校验语法；后端只加防回归用例。Web `GrokBuildProviderForm.tsx:508` 对官方卡隐藏编辑区，`grok_editor.rs` 已有；上游 `mode_tests.rs`、集成用例改写到 `controller_tests.rs` 等处。`e34b91cfc` 也改这个表单。规模中 | 已迁移 |
| `86f760a9a` | v4.0.53 | test(proxy): lock safeguards passthrough for Claude native proxy path (#7821) | R | 只加用例：Claude 原生路径原样转发 `safeguards` 与 `safeguard_results`（流式、非流式各一条）。加到 Web `backend/src/proxy/server.rs`，供应商与代理配置的构造要按 Web 接口改。规模小 | 已迁移 |
| `60b157544` | v4.0.53 | fix(codex): stamp commentary/final_answer on Chat→Responses messages (#6718) | A | Chat 转 Responses 时给消息标 `commentary` / `final_answer`，让 Codex 区分进度说明与最终回答。改 `codex_responses_sse.rs`、`streaming_codex_chat.rs`、`transform_codex_chat.rs`；Web 转换代码里没有写 `phase`（只在 `handlers.rs` 的用例数据里出现）。与 `80ffe91ae` 同改流式文件，按顺序迁。规模中 | 已迁移 |
| `a473a6aab` | v4.0.53 | feat(proxy): add per-provider upstream streaming override | A | 每家供应商可选「强制流式 / 强制非流式」，只改发往上游的请求，再把响应还原成客户端要的形式。新增 `proxy/upstream_stream_mode.rs`（约 990 行）与用例、`UpstreamStreamModeField.tsx`，`provider.rs` 的 meta 加 `upstreamStreamMode`，四个表单加选项；Web 没有。Claude Desktop 部分依赖 `6eac13f70`。规模大，涉及转发主路径 | 已迁移 |
| `5f077d8f8` | v4.0.53 | fix(codex): drop outdated "sessions are now read-only" copy | C | Codex 0.168 起会话按自己记录的供应商继续，改掉「会话变只读」的切换提示、统一历史开关的确认框与设置说明。Web `src/utils/codexHistorySplitHint.ts` 与三语 `codexHistorySplit` 仍是旧说法。规模小 | 已迁移 |
| `3a6a0ab6d` | v4.0.53 | fix(codex): keep user-chosen model_provider ids instead of forcing custom | C | 用户自己写的 `model_provider` id 照原样保留，切走时也留着它的表；CC Switch 创建的卡仍写 `custom`，只清理自己拥有的 id。改 `live/project/codex.rs`、`codex_direct.rs`、`codex_editor.rs`、`codex_terminal.rs`；Web 的 `ROUTE_ID` 仍一律是 `custom`。动 Codex 配置写入核心，要带齐用例。规模中，风险较高 | 已迁移 |
| `4b5fb3e15` | v4.0.53 | fix(codex): track upstream 0.177 provider ids, OAuth version and resume behavior | C | ChatGPT OAuth 请求的客户端版本升到 0.177.3（否则用不了 `gpt-6.3-astra`），`gcp` 列入内置供应商，改会话菜单说明。Web `codex_oauth_auth.rs:75` 仍是 0.169.0，`live/project/codex.rs` 与 `codexConfigUtils.ts` 的保留名单没有 `gcp`；另改 `backendConstants.json` 与三语文案。接在 `3a6a0ab6d` 之后。规模小 | 已迁移 |
| `1375752bf` | v4.0.53 | fix(providers): move the current card off a hidden official account card | C | 当前卡绑的账号本机已没有而被隐藏时，把直连指针移到原生登录的官方卡，不动客户端文件；账号列表读不出来时不当成全部删除。是 `e34b91cfc` 的补丁，Web 不迁 `e34b91cfc` 就没有这个问题，迁则直接按此终态做。规模小 | 已迁移 |
| `8850c6cdc` | v4.0.53 | fix(proxy): fill Grok Build's missing arguments and sequence numbers | A | 第三方 Responses 上游漏发 `arguments`、`sequence_number` 时给 Grok Build 补上，流式响应没有 Content-Type 时按 SSE 处理。改 `handlers.rs`、`transform_native_responses.rs`、`transform_codex_responses_xai_sanitize.rs`；Web 只补了 annotations。与 `a143c42ce` 同改清洗文件。规模中 | 已迁移 |
| `2a95eae4e` | v4.0.53 | feat(pricing): seed Qwen4 35B-A3B pricing | B | 价格种子加 `qwen4-35b-a3b`。只改 `backend/src/database/schema.rs` 的种子数据，不改 schema 版本；Web 没有这一行。规模小 | 已迁移 |
| `7a58baecc` | v4.0.53 | chore(codebuddy): rename the app to CodeBuddy CLI | G | 应用名改为 CodeBuddy CLI（侧栏、应用页、工具列表、后端报错），账号与官方登录预设仍叫 CodeBuddy，用量里的存储值不变。改 `appConfig.tsx`、`useToolManagement.ts`、`AppGlyph.tsx`、`app_config.rs`、`commands/misc.rs`、`tool_lifecycle_command.rs`、`session_usage.rs` 与用例；Web 原生托盘的名称写在 `tray/model.rs:355`，连同 `model_tests.rs` 一起改；三语 README 若改要同步。规模小 | 已迁移 |
| `c73c633b1` | v4.0.53 | fix(codex): fall back to the ChatGPT desktop's bundled CLI on Linux | C | Linux 上没装独立 Codex 时，退回 ChatGPT 桌面版自带的 `/usr/lib/chatgpt/resources/codex`，插件页和官方模型目录可用。改 `backend/src/codex_config.rs` 的桌面 CLI 候选；Web 没有这条路径。规模小 | 已迁移 |
| `a76caf818` | v4.0.53 | fix(apps): use native separators in home-relative tool search paths | G | 工具搜索路径逐段拼接，Windows 应用页不再显示正反斜杠混用的路径。Web `commands/tool_discovery.rs:554` 仍是 `home.join(".local/bin")` 这类写法，可套补丁。规模小 | 已迁移 |
| `34b2d9603` | v4.0.53 | fix(proxy): replace compaction when official names a rejected cmp_ item | A | 官方报错里点名 `cmp_` 条目时，重试也把压缩条目换成文本。Web `opaque_state_rectifier.rs:106` 对官方只看报错里有没有 `compaction` 一词，问题相同；与 `bba407d69` 同文件。规模小 | 已迁移 |
| `ee48eff08` | v4.0.53 | fix(opencode): read and write MCP servers under v2 mcp.servers | E | OpenCode v2 把 MCP 放在 `mcp.servers` 下，读两种布局、按文件现有布局写，跳过 `timeout` 等保留键。Web `opencode_config.rs` 的 `get_mcp_servers` 只认平铺写法，会把 `servers` 当成一个 MCP。只改这一个文件。规模中 | 已迁移 |
| `fbfddb8cb` | v4.0.53 | fix(coding-plan): query the Volcengine plan that matches the card's base URL | — | 只改火山方舟套餐按地址选查询接口。Web 的 `coding_plan.rs` 没有火山方舟套餐查询（`frontend_parity_tests.rs:10` 注明不收），没有对应代码；若以后补这家套餐，直接按此终态做 | 不适用 |
| `415551575` | v4.0.53 | fix(sessions): show a loading state instead of empty counts on first load | F | 会话列表首次加载时，筛选按钮与下拉里显示加载图标，不再显示「无会话」和 0。Web `SessionManagerPage.tsx` 的计数同样在加载时显示 `noSessionsLabel`，只有列表区看 `isLoading`。规模小 | 已迁移 |
| `cc75459ec` | v4.0.53 | chore(release): v4.0.53 | — | 上游版本号与 CHANGELOG | 不适用 |
| `8f0a0e4d0` | v4.0.54 | docs(release): add v4.0.53 release notes | — | 上游发行说明与 whats-new | 不适用 |
| `e0ffd71b1` | v4.0.54 | fix(proxy): scan only direct input items for input-declared tools (#7563) | A | 收集请求里声明的工具时只看 `input` 的直接条目，不再递归进嵌套内容。Web `transform_codex_chat.rs:1956` 的 `collect_input_declared_tools` 仍递归，可直接套用。规模小 | 已迁移 |
| `7946f7e8d` | v4.0.54 | perf(backend): reclaim idle SQLite/FTS5/cache memory and bound Codex replay cache (#9919) | E | 后台同步后释放 SQLite 页缓存，索引空闲时关闭 FTS5 写连接，Codex 重放缓存设上限。改 `database/{mod,backup}.rs`、`session_manager/search.rs`、`session_usage_codex.rs`；Web 都没有。进入「轻量模式」时清缓存的部分（`lightweight.rs`）不适用，`agy.rs` 的清缓存函数只由它调用，可不迁。长期运行的服务受益。规模中 | 已迁移 |
| `a28374475` | v4.0.54 | fix(windows): ignore Tern-managed OMP installations (#10037) | G | Windows 上探测 Oh My Pi 时忽略 Tern 自带的那份。改 `backend/src/commands/tool_discovery.rs` 与用例；Web 没有 Tern 判断，同源可套用。只在 Windows 服务端生效。规模小 | 已迁移 |
| `49e07f608` | v4.0.54 | fix(claude): strip full endpoint suffix from base URL to avoid double-path 404 (#6292) | A | 地址误填成完整端点（`/v1/chat/completions`、`/v1/messages` 等）时先去掉后缀再拼路径。Web `proxy/providers/claude.rs` 的 `build_url` 只去重 `/v1/v1`，可直接套用并带用例。规模小 | 已迁移 |
| `b9ed8c6d9` | v4.0.54 | fix(proxy): keep GPT-6.3-Astra system prompt cacheable (#10517) | A | `gpt-6.3-astra` 与 GPT-6.2 一样把系统提示放在 `input[0]` 并带稳定的 `prompt_cache_key`。Web `transform_responses.rs:2085` 只列了 `gpt-6.2-sol` / `gpt-6.2-astra`。规模小 | 已迁移 |
| `24da83eca` | v4.0.54 | fix(proxy): preserve plaintext reasoning for DeepSeek in Messages <-> Responses bridge (#8140) | A | DeepSeek 的 Responses 返回明文推理时保留下来并能回放，避免后续请求 400。Web `reasoning_bridge.rs` 的 `reasoning_summary_text` 只读 `summary`；连同 `streaming_responses.rs` 迁移。规模小到中 | 已迁移 |
| `88e801658` | v4.0.54 | perf(agy): optimize Antigravity quota query latency and caching (#10318) | D | agy 额度查询提速：复用近期结果、清理子进程、先给快照再刷新。改 `commands/agy_account.rs`、`commands/subscription.rs`、`subscription_agy.rs` 与前端 `subscription.ts`、`useManagedAuth.ts` 等。Web 没有 `useUsageCacheBridge` 和 `UsageCache`，那部分要改用服务端事件或不迁；`backend/src/tray/usage.rs` 有自己的 agy 节流，需核对。接在 `662e21c58` 之后。规模大 | 已迁移 |
| `21adc0b5c` | v4.0.54 | fix(agy): explain why quota refresh returns the snapshot while a gateway is in use | D | 网关在用时手动刷新 agy 额度，提示要切回官方卡才能刷新，提示停留 5 秒。改 `AgyAccountQuotaFooter.tsx`、`AccountQuota.tsx` 与三语文案；Web 已有 `gatewayInUse` 字段、没有这个提示。依赖 `d53cba106`、`88e801658` 的终态。规模小 | 已迁移 |
| `a04a8e2a9` | v4.0.54 | fix(agy): keep a native-login official card so a gateway card can't strand the user | D | 列表里有第三方卡、却没有看得见的官方卡时，自动补一张不绑账号的本机登录卡（`agy-official`），切过去就能关掉网关；网关开着导致登录拿不到链接时，报错指向官方卡。Web 没有 `official_account_cards.rs` / `official_cards_sync.rs`，依赖 `e34b91cfc`（官方账号逐张成卡）与 `1375752bf`；登录报错部分改 `services/agy_account/acp_login.rs`，可单独做。中 | 已迁移 |
| `18d908925` | v4.0.54 | fix(codex): judge login staleness by the access token's exp, not only last_refresh | C | 先看 access_token 的 JWT `exp` 判断登录是否过期，读不到才退回 `last_refresh` 超过 8 天。Web `backend/src/services/subscription.rs:562` 仍只看 8 天；另改 `codex_official_models.rs:509` 文案与 zh / en / ja 的 `loginStale`。会连带影响额度查询的过期判断。小 | 已迁移 |
| `80ea5b1ee` | v4.0.54 | fix(codex): stop passing model_supports_reasoning_summaries to the terminal via -c | C | Codex 0.177 起 `-c` 不认这个键，会直接退出。Web `backend/src/services/provider/codex_terminal.rs:403` 仍对 live 里的残留键输出覆盖值；卡片自带该键的那条路径也要一起跳过。补上游用例。小 | 已迁移 |
| `33b4f35d3` | v4.0.54 | fix(codex): reuse the account's cached official list when the login is stale | C | 登录过期但身份完整时，`OfficialLogin::of` 返回带过期标记的登录，复用同一身份、同一版本的官方列表缓存，不联网也不后台刷新。Web `codex_official_models.rs:86` 仍直接返回 `LoginStale`；用例放 `backend/src/mode/controller_tests.rs`。接在 `18d908925` 之后。小到中 | 已迁移 |
| `5a6a69eab` | v4.0.54 | fix(skills): show the in-repo path for same-named skills from one repository | E | 同一仓库里多个 Skill 同名时，仓库列表的行补显示仓库内相对路径；重名集合按全部仓库行计算，不随搜索变化。Web `src/components/skills/SkillsPage.tsx` 没有这段判断，行结构与上游相近，手工加即可。小 | 已迁移 |
| `07421e82a` | v4.0.54 | feat(sessions): open the Sessions page on all apps from the sidebar | F | 从侧栏进会话页默认看全部应用，只有应用页菜单里的「查看会话」才带应用筛选；没有会话的应用回落到「全部」而不是 Claude。Web `src/App.tsx:1038` 仍把 `activeApp` 作为 key 与 `appId` 传入，`:1412` 是菜单入口，`SessionManagerPage.tsx:177` 回落到 claude。小 | 已迁移 |
| `3dee8ef96` | v4.0.54 | chore(release): v4.0.54 | — | 上游版本号与 CHANGELOG | 不适用 |
| `89ba96039` | v4.0.55 | docs(release): add v4.0.54 release notes | — | 上游发行说明与 whats-new | 不适用 |
| `06f197cf6` | v4.0.55 | fix(deeplink): accept a config payload in ZCode provider links | C | 上游后端漏了 zcode 分支，带 `config` 的 ZCode 链接被拒。Web 的深链解析在前端，`src/lib/deeplink/parser.ts` 的 `mergeProviderConfig` 已含 zcode，`mergeAdditiveConfig` 也读 `options.baseURL` / `options.apiKey`，行为已一致；可顺手补一条用例 | 已有 |
| `f89bd58e6` | v4.0.55 | docs(deeplink): cover every provider app in the link generator and guides | — | 只改上游仓库根目录的链接生成页 `deplink.html`、站点接入指南和用户手册；Web 仓库没有这些文件 | 不适用 |
| `caf0508ca` | v4.0.55 | feat(minimax): split official presets into Token Plan and payg (#10547) | C | MiniMax 官方预设（国内 / 国际）拆成 Token Plan 与按量付费：Token Plan 加 DeepSeek-Flash 并用作小模型档，按量只留 M4 与 M3.1-Flash。Web 各预设仍只有「MiniMax」「MiniMax en」；改 claude、claudeDesktop、codex、hermes、openclaw、opencode、pi、zcode 预设与 `piModelCatalog.ts`、`presetFamilies.ts`，按 Web 分组与 A–Z 排。中 | 已迁移 |
| `ff3d1ff9b` | v4.0.55 | fix(i18n): translate remaining English strings in Turkish locale (#10549) | — | 只改土耳其语文案，Web 只有 zh / en / ja | 不适用 |
| `4ca942101` | v4.0.55 | fix(agy): skip forked parent steps exported in transcripts (#10537) | B | 分叉会话的 transcript 带着父会话的步骤，会重复计用量；上游从原生库认出外来步骤，删掉已导入的行并在 `session_usage_dedup` 留墓碑，游标升到 v7。Web `session_usage_agy.rs:91` 还是 v5，`native_models.rs` 没有这段；依赖 `e2c0c3c52`（原生库补用量），后续 `b87db925a` 又改同文件。不改 schema，会触发一次重扫。中 | 已迁移 |
| `8a7606421` | v4.0.55 | fix(codex): keep declared audio input in the model catalog | C | 模型行声明了 `audio` 时写进 Codex 目录的 `input_modalities`，没声明不推断；models.dev 填充也带上 audio。Web `codex_config.rs:1711` 的 `codex_catalog_input_modalities` 只出 text / image，`modelMetadataFill.ts` 只取图文。小 | 已迁移 |
| `14bb71e43` | v4.0.55 | docs(readme): list all 19 apps and refresh the feature table | — | 上游 README | 不适用 |
| `99ac0b5bf` | v4.0.55 | docs(guides): point Codex settings at App config and widen aggregation apps | — | 上游指南文档，Web 没有对应文件 | 不适用 |
| `913099eda` | v4.0.55 | docs(manual): update getting started for 19 apps, tray panel and new settings | — | 上游用户手册 | 不适用 |
| `ac5669815` | v4.0.55 | docs(manual): cover Claude Desktop modes, Antigravity and new apps in providers | — | 上游用户手册 | 不适用 |
| `ebcc4ec32` | v4.0.55 | docs(manual): extend MCP, prompts, skills and sessions to all apps; add plugins page | — | 上游用户手册 | 不适用 |
| `34a2c7312` | v4.0.55 | docs(manual): add Claude Desktop routing and aggregation to local routing chapter | — | 上游用户手册 | 不适用 |
| `f398fbbee` | v4.0.55 | docs(manual): document config files of the nine newer apps in FAQ | — | 上游用户手册 | 不适用 |
| `8a1297404` | v4.0.55 | feat(presets): declare audio input for MiMo v2.6 on native Responses presets | C | Xiaomi MiMo 与 MiMo Token Plan（国内）的 Codex 预设给 mimo-v2.6-pro / flash / pro-ultraspeed 声明 `audio`。Web `src/config/codexProviderPresets.ts:3178–3252` 有同样的模型行、没有 audio；要先迁 `8a7606421`，否则目录会丢掉这个声明。小 | 已迁移 |
| `2a11f8b85` | v4.0.55 | fix(settings): serialize auto-saves and accumulate latest state (#10526) | G | 自动保存改为排队执行，并在最新状态上累加，避免连续改几项时后一次用旧值盖掉前一次；技能存储位置迁移后保留新位置。Web `src/hooks/useSettings.ts:144` 的 `autoSaveSettings` 仍直接用当前闭包里的 settings 合并整份提交，要连同 Web 自己的目录字段处理手工改；技能存储弹窗对应 `SkillsStorageDialog.tsx`。中 | 已迁移 |
| `253a49e7e` | v4.0.55 | fix(windows): escape apostrophes in the PowerShell launch path (#10520) | G | 用户目录带撇号时 PowerShell 启动命令断在引号上。Web 同样的写法在 `backend/src/commands/misc.rs:1536` 与 `:1773`（`& '{}'`），两处把单引号写成两个；只影响 Windows 上运行的服务端。小 | 已迁移 |
| `ae7cc91ee` | v4.0.55 | fix(usage): read Pi AssistantMessage durationMs for session latency (#10541) | B | Pi 1.10 起在消息上写 `durationMs`，优先用它算耗时，并校验非正值与越界。Web `backend/src/services/session_usage_pi.rs:977` 只认 Oh My Pi 的 `duration`，可基本直接套用。小（Step Code 部分留给 J） | 已迁移 |
| `a155cc432` | v4.0.55 | fix(quota): recompute expiry lines and tier breakdown hints (#10508) | H | 额度的到期行、分档明细提示改为随当前时间重算，不再停在查询那一刻；涉及 `QuotaLines` / `QuotaBreakdown` / `quotaRules` / `workbuddyQuota` / `AccountQuota` 与 CodeBuddy 页脚。Web 有同名文件，但没有节奏标记（`quotaPace.ts`），依赖 `83b947a24` 与 `8e137c6bc`；明细里的 pace 字段随它们一起。中到大（大半是用例） | 已迁移 |
| `77e94a2dd` | v4.0.55 | docs(guides): update Codex official login guide for routing mode and new screenshots | — | 上游指南文档与截图 | 不适用 |
| `3f1e6f309` | v4.0.55 | docs(guides): describe unified Codex history with current resume behavior | — | 上游指南文档 | 不适用 |
| `869907db5` | v4.0.55 | fix(agy): support Unified Google Session login and keychain switching (#10556) | D | 新版 agy 改用统一 Google 会话：应用内登录增加对应模式、识别多套餐选择提示，钥匙串读写新槽位并维护标志位。Web `agy_account/{acp_login,keychain,mod}.rs`、`commands/auth.rs`、`subscription_agy.rs` 都没有 unified 处理；后续 `5a0af9f22`、`e8b20d36e`、`6182d5519` 再改同一处，看终态。涉及登录凭据，需真机验证。大 | 已迁移 |
| `b038bf805` | v4.0.55 | fix(clipboard): route remaining clipboard writes through native helper (#10561) | G | 原生剪贴板部分不适用，但 Web 的 `copyText`（`src/lib/clipboard.ts`）在非 HTTPS 访问时会退回 execCommand，直接调 `navigator.clipboard` 的地方会失败：改 `useToolManagement.ts:1004`、`SessionManagerPage.tsx:450`、`:492`；Web 自有的 `AboutSection`、`RoutingSection`、`workspace/*` 同类写法可一并换。`promptUtils.tsx` Web 没有。小 | 已迁移 |
| `decad5a33` | v4.0.55 | fix(links): open remaining external links through settingsApi.openExternal (#10576) | — | 桌面 WebView 里 `target="_blank"` 不走系统浏览器才需要改；Web 就在浏览器里，`XaiOAuthSection`、`ApiKeySection`、`UsageDisplaySection` 的 `target="_blank"` 本来就能打开新标签页，改成脚本打开反而失去中键与右键菜单 | 不适用 |
| `ab1ef8432` | v4.0.55 | fix(proxy): carry Codex audio attachments through the Chat conversion | A | Codex 发的音频是 `input_audio` 块加 `audio_url` data URL，转 Chat 时被丢掉；上游改成裸 base64 加按 MIME 推出的 format，用户内容与工具输出共用。Web `backend/src/proxy/tool_media.rs:150`、`:421` 仍只认嵌套的 `input_audio` 对象，`transform_codex_chat.rs` 同源，可基本套用。小 | 已迁移 |
| `ab1e2af67` | v4.0.55 | feat(presets): declare audio input for MiMo V2.6 Pro on OpenCode Go | C | OpenCode Go 的 Codex 预设给 mimo-v2.6-pro 声明 `audio`（Web `src/config/codexProviderPresets.ts:4456` 起）。依赖 `8a7606421` 与 `ab1ef8432`，否则目录或转换会丢掉音频。小 | 已迁移 |
| `464326c5d` | v4.0.55 | refactor(agy): gate test-only ACP login helpers behind cfg(test) | R | `RunningAcpLogin::start` 与 `start_login_acp` 改为只在测试编译。Web `commands/auth.rs:303` 现在仍在正式路径上调用 `start_login_acp`，要等 `869907db5` 换成带模式的入口之后才能加；`4da6f08a5` 又把 `start` 收窄为仅 Unix 测试，按终态写。小 | 已迁移 |
| `c340c40d1` | v4.0.55 | fix(clipboard): route inactive-field and switch-error copies through the helper | G | 切换失败提示里的「复制」改用 `copyText`：Web `src/lib/query/mutations.ts:493` 仍直接调 `navigator.clipboard`，非 HTTPS 时点了没反应。`InactiveFieldsPanel` Web 没有（编辑弹窗只列字段名、不能点复制），那部分不适用。随 `b038bf805` 一起做。小 | 已迁移 |
| `26f884d58` | v4.0.55 | docs(partners): refresh SudoCode sponsor copy | — | README 赞助行与应用内推广文案，Web 不展示 | 不适用 |
| `e313900de` | v4.0.55 | fix(codex): re-audit the web_search reject list for Chinese vendors | C | 按厂商文档重核不支持托管 `web_search` 的名单：加 teleai.com.cn、ollama.com，去掉 MiniMax 与智谱 / z.ai 的域名和 minimax、glm 模型前缀。Web `backend/src/codex_config.rs:78–117` 仍是旧名单；直连写配置与路由剥离工具两条路径共用，用例一起改。小 | 已迁移 |
| `ccccbbddf` | v4.0.55 | fix(deeplink): keep the window visible on cold start with silent startup | — | 桌面窗口静默启动与深链冷启动的显示问题，Web 没有窗口 | 不适用 |
| `ff796d8a2` | v4.0.55 | fix(openclaw): route the Qianwen Token Plan preset through the OpenAI-compatible layer | C | 千问 Token Plan 的 OpenClaw 预设改走 `/compatible-mode/v1` + `openai-completions`，两个 qwen3.8 模型声明思考档位。Web `src/config/openclawProviderPresets.ts:3719` 仍是会 404 的 `/apps/anthropic`，`:3769` 附近的旧注释一起改。已有卡片不变。小 | 已迁移 |
| `4af308d1f` | v4.0.55 | fix(apps): stop counting a leftover data dir as an installed Claude Desktop on Windows | G | Windows 改查系统卸载列表与 MSIX 包目录，不再把卸载后残留的数据目录当成已安装。Web `backend/src/claude_desktop_config.rs:1550` 的 `detect_installed` 仍按数据目录判断；可复用 `desktop_app::is_installed`，包名提成常量。只影响 Windows 服务端。小 | 已迁移 |
| `4502c0372` | v4.0.55 | fix(tray): show Codex OAuth quota for cards outside the Codex app | K | 适用于 Web 原生菜单托盘：其他应用里的 Codex OAuth 卡要按绑定的（没绑则默认的）ChatGPT 账号取额度。Web `backend/src/tray/usage.rs:179` 只在 Codex 应用下映射 `ManagedCodex`；`collect.rs:269` 已有账号解析可复用，一个账号都没有时返回空。用例放 `tray/usage_tests.rs`。小 | 已迁移 |
| `eaecd437f` | v4.0.55 | fix(codex): read the Linux desktop CLI version when picking the official model list version | C | Linux 上只装 ChatGPT 桌面版时，跑一次自带 CLI 的 `--version` 参与选版本，免得少拿新模型。Web `codex_config.rs:2107` 只有 macOS 与 Windows，后端里也没有 `/usr/lib/chatgpt/resources/codex` 这个候选，依赖 `c73c633b1`。Docker 部署下无效果。小 | 已迁移 |
| `1a3041341` | v4.0.55 | fix(db): fill NULLs with column defaults when rebuilding proxy_config (#10558) | E | 旧库某列为 NULL 时，重建 `proxy_config` 会失败并让整次迁移回滚、程序起不来；拷贝时除主键外都套 `COALESCE(列, 默认值)`。Web `backend/src/database/schema.rs` 的 `rebuild_proxy_config_with_app` 是同样的原样拷贝，v28 → v29 也走它。不升 schema 版本，可直接套用，建议优先。小 | 已迁移 |
| `7cb3ace1a` | v4.0.55 | fix(plugins): stop reporting non-marketplace Antigravity plugins as up to date | E | 从 GitHub 地址、本地目录装的 agy 插件查不了新版本，改报 `PLUGIN_UPDATE_UNSUPPORTED_SOURCE` 并提示从原来源更新。Web `services/plugin_manager/agy.rs:416` 仍返回 `changed: false`；另改 `plugin_manager/mod.rs`、`src/lib/api/plugins.ts`、`PluginsPage.tsx:403` 与三语文案。小 | 已迁移 |
| `491dafd30` | v4.0.55 | fix(opencode): accept V1 declarations pasted into the JSON editor | C | 往 OpenCode JSON 编辑框粘贴完整 V1 声明时，按将要保存的 JSON 校验，并把内容同步回结构化字段；npm 下拉忽略空值。Web `ProviderForm.tsx:1543` 仍看结构化状态里的旧模型列表，`useOpencodeFormState.ts` 没有反向同步。与 `019dfc0e9` 改同一段保存校验，先迁本项。中 | 已迁移 |
| `5c494729b` | v4.0.55 | fix(usage): price preset model IDs that miss the pricing table | B | 补 `deepseek-v4.1-flash-1017` 价格行；Fireworks 的 `glm-5p3` 这类写法换成点号再查；`minimax/m3.1-flash` 拼回厂商前缀，后两种只做精确匹配。改 Web `database/schema.rs` 种子与 `services/usage_stats.rs` 的候选生成（`:2597`、`:2689` 附近）。只加种子行，不升 schema。小 | 已迁移 |
| `da9dc3a5e` | v4.0.55 | chore(release): v4.0.55 | — | 上游版本号与 CHANGELOG | 不适用 |
| `82082b4c3` | v4.0.56 | docs(release): add v4.0.55 release notes | — | 上游发行说明与 whats-new | 不适用 |
| `f9cd0c736` | v4.0.56 | feat(auth): allow hiding and reordering Auth Center service sections (#10543) | H | 授权中心各服务分区可隐藏、拖动排序，设置加 `hiddenAuthSections` / `authSectionOrder`。Web 改 `backend/src/settings.rs`、`src/components/settings/AuthCenterPanel.tsx`、`src/types.ts`，新增 `AuthSectionsControl.tsx`、`authSectionOrder.ts`。Web 侧栏没有重新登录提醒点，`useSidebarStatus` 部分不适用；后续 `61868129c`、`26cc203eb` 再改分区清单。中 | 已迁移 |
| `4da6f08a5` | v4.0.56 | feat(apps): choose installers and manage CLI copies by channel (#9781) | G | 应用页大改：按渠道列安装命令（`appInstallers.json`、`InstallCommandsDialog`）、识别各处 CLI 副本并可指定首选、按副本升级 / 卸载、Qoder 与 WorkBuddy 按版本检测，新增 7 个命令（Web 要各加 HTTP 路由）与 `preferredCliPaths` / `disabledCliPaths` 设置。Web `tool_*.rs` 与上游改前接近，但前端应用页是自己的布局，且命令在服务端执行。约 1.7 万行；WorkBuddy 部分依赖 `06984b527`。以 `2e51075bd`、`94ce2d697`、`901a45bc8` 之后的终态为准。特大，建议单独成批，范围请用户定 | 已迁移 |
| `fe15958fa` | v4.0.56 | fix(providers): align provider forms on fees, model fetch and save checks | C | agy 与 Claude Desktop 表单补费用倍率（Web 两处都没有）；OpenCode / MiniMax Code / DeepSeek Harness 按所选协议用 x-api-key 或 x-goog-api-key 拉模型；Claude Desktop 拉到空列表改普通提示并带完整 URL 开关；Gemini / agy 的 settings.json 不合法时拦下保存；Pi 系「启用」图标。改 `ProviderForm.tsx`、`AgyGatewayFields.tsx`、`ClaudeDesktopProviderForm.tsx`、`OpenCodeFormFields.tsx`、`presentation.ts`。中 | 已迁移 |
| `e8fe1baf2` | v4.0.56 | chore(i18n): drop the unused provider.enable string | R | 删掉没人用的 `provider.enable` 文案；Web 的 zh / en / ja 里 `provider` 下已没有这个键（按钮用的是 `providerCard.action.enable`） | 已有 |
| `4096ec373` | v4.0.56 | fix(providers): unify context window and max output inputs across apps | C | 新增共用的 `TokenLimitInput`（只收正整数，认 128k / 1.5M），12 个表单换用并合并文案。Web 没有这个组件，各表单各写各的；改 Agy、Codex、Copilot、Grok、Hermes、Kimi、OpenClaw、OpenCode、Pi、Qoder、ZCode 表单与三语文案。表单系列（到 `6edfdddcd`）的第一项，后续按终态一起迁更省。中到大 | 已迁移 |
| `7b88b07cc` | v4.0.56 | fix(providers): block saving broken Codex TOML and translate OpenClaw input types | C | 保存 Codex 卡时再校验一次 config.toml，不合法就拦下（编辑框的检查有防抖）；OpenClaw 输入类型显示译文。Web `ProviderForm.tsx:825` 只有防抖校验，`OpenClawFormFields.tsx:445` 直接显示 text / image 原值。拦截方式被 `019dfc0e9` 改写，以其终态为准。小 | 已迁移 |
| `85febea07` | v4.0.56 | fix(providers): say what blocks saving instead of greying out the button | C | 新增 `useFormIssues`、`useSoftSaveConfirm`、`FieldError`、`formIssues.ts` 等共用件；Kimi、Qoder、MiniMax Code、DeepSeek Harness、Copilot、WorkBuddy、CodeBuddy 表单的保存按钮常可点，点了标红所有问题字段并定位第一个。Web 都没有这些共用件，表单文件同名但类名、布局不同，需手工迁。依赖 `4096ec373`。大 | 已迁移 |
| `344071905` | v4.0.56 | fix(providers): list every problem at once in the Grok, Desktop, Pi and Oh My Pi forms | C | Grok、Claude Desktop、Pi、Oh My Pi 表单换到同一套问题清单；另修 Grok 的 config.toml 解析不了时改上方字段会丢掉用户其他设置、已用 env_key 时还要求填 Key，Oh My Pi 补地址与 Key 必填。Web `PiProviderForm.tsx` 拆法与上游不同（另有 `PiModelsEditor.tsx`），对话框也没有「表单就绪」状态，那部分略过。依赖 `85febea07`。大 | 已迁移 |
| `019dfc0e9` | v4.0.56 | fix(providers): list every problem at once in the shared provider form | C | 共用表单（Claude、Codex、Gemini、agy、OpenCode、OpenClaw、Hermes、ZCode）换到问题清单，能保存但多半用不了的合并成一个「仍然保存」确认；修 OpenCode / ZCode 改模型 ID 撞名会盖掉另一个模型、Codex auth JSON 不合法时编辑被悄悄丢掉。重写 Web `ProviderForm.tsx`（3287 行，含自有的聚合布局）的保存校验。依赖 `85febea07`、`491dafd30`。大，风险较高 | 已迁移 |
| `6edfdddcd` | v4.0.56 | fix(providers): keep an unusable model ID on screen instead of reverting it | C | 模型 ID 改成空或重复时保留输入、标红并拦保存，不再悄悄还原；回车只提交改名；翻译 Codex / Gemini 的 JSON 报错。Web 的 `ModelIdInput` 还在 `OpenCodeFormFields.tsx:63` 与 `ZCodeFormFields.tsx:36` 各写一份。表单系列的最后一项，接 `019dfc0e9`，连同 `4096ec373` 起整组按本提交终态迁。中 | 已迁移 |
| `cef52bfce` | v4.0.56 | fix(zcode): keep the card name when importing providers at startup | C | 导入 ZCode 供应商时，只有用户在 ZCode 里改过显示名才更新卡片名，否则保留 CC Switch 里的名字。Web `backend/src/services/provider/live.rs:1725` 的 `import_zcode_providers_from_live` 仍会用显示名或标识盖掉卡片名，可直接套用。小 | 已迁移 |
| `1c79a9ec8` | v4.0.56 | fix(codex): keep Persistent Mode when a model row sets reasoning levels | C | 模型行自选思考档位会把官方目录里的 `persistent` 一档一起盖掉，Codex 的持续模式就没了；命中官方条目且是原生 Responses 时补回，反向还原时跳过。Web `codex_config.rs` 没有 persistent 处理，同源可手工合。小 | 已迁移 |
| `397b719c0` | v4.0.56 | fix(i18n): localize installation channel labels and clarify link destinations (#10595) | G | 安装命令弹窗的渠道名本地化，并区分下载页、发布页、文档链接。Web 还没有 `InstallCommandsDialog.tsx` / `installCommands.ts`，随 `4da6f08a5` 按终态一起迁，只要 zh / en / ja。小 | 已迁移 |
| `57eda6c55` | v4.0.56 | fix(sessions): make the session source locations dialog scrollable (#10601) | F | 「会话记录在哪里」弹窗来源多了以后超出高度，关闭按钮跑到卡片外；改为标题与按钮固定、列表滚动，名称列加宽。Web `src/components/sessions/SessionDialogs.tsx:195` 起是同样的不滚动列表。小 | 已迁移 |
| `2f4ed00fa` | v4.0.56 | feat(sessions): make Markdown copy and export follow the current view | F | 复制 / 导出 Markdown 跟随当前视图（全部、对话、改动），视图为空时禁用。Web `SessionReader.tsx` 已有同样的筛选（`filter === "changes"`），`exportMarkdown.ts` 仍总是写全部步骤，三个文件同源可基本套用，手册部分不适用。小 | 已迁移 |
| `19d8b21d2` | v4.0.56 | chore(presets): remove RightCode sponsorship, keep its presets | — | 只去掉 README 赞助行、赞助标记与推广文案，预设保留；Web 本来就不带这些标记 | 不适用 |
| `2e51075bd` | v4.0.56 | fix(apps): upgrade and uninstall the selected CLI copy with its own package manager (#10591) | G | 接 `4da6f08a5`：主行的版本、更新提示、Node 要求与升级按钮跟着选中的副本；pnpm / Bun / Yarn / Vite+ 装的用各自的包管理器升级和卸载，认 pnpm 9–12 目录；Windows 静默安装改进、卸载报错本地化、弹窗滚动修正（`ui/dialog.tsx`、`errorUtils.ts`）。Web 改 `tool_*.rs`、`tool_management.rs` 与应用页。依赖 `4da6f08a5`。大 | 已迁移 |
| `9187b1522` | v4.0.56 | fix(proxy): report 2xx failure envelopes as upstream errors, not transform errors (#7787) | A | 上游在 HTTP 200 里报失败时，改回 502 并带上原始错误类型与文案，不再报 422 格式转换错误；密文被拒仍先按 400 整流重试。Web `backend/src/proxy/forwarder/response_check.rs:45–102` 仍返回 `TransformError`，同源可套用，用例在 `forwarder/tests.rs`。后续 `334d06ff2`、`4a56cace0` 改同一文件。小到中 | 已迁移 |
| `ceca75fd4` | v4.0.56 | feat(provider): allow Pi and OMP provider key renaming after removal from live config (#7172) | C | Pi / Oh My Pi 的卡从客户端配置移除后允许改标识，一个事务里换掉供应商行、端点与健康记录，不碰 live。Web `services/provider/pi.rs:115` 直接拒绝改名，没有 `pi_family.rs`；要加 DAO 方法、改 `pi.rs` / `omp.rs`、`EditProviderDialog.tsx`、`PiProviderForm.tsx`。不改 schema。中 | 已迁移 |
| `34cfb606e` | v4.0.56 | fix(proxy): make empty Codex model catalog outcomes observable (#7811) | A | 模型目录为空时记日志说明原因（文件不存在、不是合法 JSON、没配置），响应不变。Web `backend/src/proxy/handlers.rs:2746–2764` 仍静默返回空表或只记 debug，照改即可。小 | 已迁移 |
| `d5330db33` | v4.0.56 | docs(deeplink): explain required provider fields (#8133) | — | 上游用户手册 | 不适用 |
| `20edb1bc8` | v4.0.56 | fix(pi): configure LongCat binary thinking (#7201) | C | LongCat 只能开关思考：Pi 里只给 off / high 两档、不再发 reasoning_effort，上下文改 1048576。改 Web `piModelCatalog.ts:219`、`piProviderPresets.ts:1579`、`piThinkingProfiles.ts`。后续 `9f8bed5d2` 把默认模型换成 LongCat-2.5，一起看终态。小 | 已迁移 |
| `2cc9b262f` | v4.0.56 | chore(tsconfig): drop baseUrl so the config survives TypeScript 7 (#7193) | R | 去掉 `baseUrl`，`@/*` 写成 `./src/*`。Web `tsconfig.json:17` 仍有 `baseUrl`，当前用 TypeScript 5.9，不改也不影响，两行即可跟上。小 | 已迁移 |
| `788c88aff` | v4.0.56 | test(qoder): reduce provider form query overhead (#10609) | R | 纯测试提速：Qoder 表单用例按 role 查找并复用结果。Web 有同名的 `tests/components/QoderProviderForm.test.tsx`，但 `85febea07` 会先改这份用例，随表单系列一起带上即可。小 | 已迁移 |
| `26ade86e8` | v4.0.56 | fix(proxy): keep Codex tool results next to their calls when a user message lands between | A | Codex 可能在工具调用与结果之间插入用户消息，转 Chat 后顺序不合法，DeepSeek 之类严格上游会一直报 400；转换前把这类消息挪到该批结果之后，没有这种情况的历史逐字节不变。改 Web `backend/src/proxy/providers/transform_codex_chat.rs` 与用例，同源可基本套用。小到中 | 已迁移 |
| `05d978b50` | v4.0.56 | fix(codex): re-check the restart notice when the window regains focus | C | 「Codex 还在用旧配置」提示在切回一直可见的窗口时要重查。Web 没有 `useProxyStack`，同一份数据来自 `src/hooks/useAppMode.ts` 的模式查询（30 秒 `staleTime`、没有监听回焦），改为对 codex 用 `subscribeWindowFocus` 主动重取；用例写到 Web 的模式面板测试里。小 | 已迁移 |
| `bc3d5340e` | v4.0.56 | fix(codex): refresh the model catalog after Codex is upgraded | C | 启动后与在应用页升级 Codex 后重读 Codex 自带的官方模型列表，有变化就重写目录；直连只写目录文件、不动用户选的模型。Web `codex_config.rs:2839` 读到一次就一直缓存；要改 `codex_official_models.rs`、`codex_direct.rs`、`mode/controller.rs`，升级钩子接到 `commands/tool_management.rs`。Web 的控制器函数名与上游不同，手工迁。中 | 已迁移 |
| `2123c4388` | v4.0.56 | chore(release): v4.0.56 | — | 上游版本号与 CHANGELOG | 不适用 |
| `9b6e62e8c` | v4.0.57 | docs(release): add v4.0.56 release notes | — | 上游发行说明、手册与 whats-new | 不适用 |
| `b19e77be5` | v4.0.57 | test(apps): make the install command tests independent of machine speed | R | 只改 `AppsPage.manualCommands.test.tsx`：拆开三合一用例、等弹窗关闭后再重开。Web 现在没有这份用例，随 `4da6f08a5` 迁安装命令弹窗时直接用终态。小 | 已迁移 |
| `2926565cf` | v4.0.57 | fix(pricing): correct Qwen and StepFun prices and seed four models | B | 补 mistral-large-4、deepseek-v4.1-flash-1214、minimax-m4-highspeed、step-5 四行价格，改正几款 Qwen 与 StepFun 的价格；修正只动仍等于旧内置价的行。Web `database/schema.rs:2976`、`:2999`、`:2542` 仍是旧价，照上游改种子与修正表。不升 schema 版本。中 | 已迁移 |
| `70b2b0b65` | v4.0.57 | fix(pricing): keep industry editions out of the models.dev auto-sync quota | B | 自动同步每个系列取最新 6 个模型，`-healthcare` / `-legal` 行业版占掉名额，挑选时跳过，手动勾选仍可同步。Web `src/lib/modelsDevPricing.ts` 没有这条过滤，可直接套用；先于 `8ffd326c0` 迁。小 | 已迁移 |
| `209cfa552` | v4.0.57 | refactor(claude): remove the Tool Search toggle from the provider form | C | Claude Code 2.1.304 起第三方地址也默认开工具搜索，删掉表单开关，已有的值保留，仍可在 JSON 里写 `false`。Web `CommonConfigEditor.tsx:100`、`:182` 仍有开关，另改 `live/floor.rs` 与 Claude 预设注释、三语文案；手册不适用。与 `98567666f` 一起迁。小 | 已迁移 |
| `98567666f` | v4.0.57 | fix(claude): keep Tool Search off in Aggregation mode when a provider disables it | C | 聚合模式下任何一家写了 `ENABLE_TOOL_SEARCH=false` 就整体关掉，都没写时只跟默认那家。Web `backend/src/mode/controller.rs:912` 仍把它放在「每家都开才开」的名单里，会丢掉明确的 false，照改并补用例（`controller_tests.rs`）。小 | 已迁移 |
| `40ada7228` | v4.0.57 | refactor(claude): remove the Artifact toggle and date the auto mode one | C | Claude Code 已修好 Artifact 的 400，删掉表单开关，已有的值保留；auto mode 开关说明补上 2027-02-16 后失效。Web `CommonConfigEditor.tsx:105`、`:197` 仍有 Artifact 开关，另改 `claudeEditorOverlay.ts` 注释、`live/floor.rs` 注释与三语文案。与 `209cfa552` 同改一处。小 | 已迁移 |
| `89102015a` | v4.0.57 | feat(presets): add ModelGo as a full sponsor | C | 预设适用：给 Claude、Claude Desktop、Codex、CodeBuddy、Grok、Hermes、OpenClaw、OpenCode、Pi、ZCode 加 ModelGo（没有 Haiku，指到 Sonnet）与图标。README、横幅、赞助标记、推广文案不适用；链接换官网、按 A–Z 排。Web 现在没有 ModelGo。中 | 已迁移 |
| `193ac16b4` | v4.0.57 | feat(presets): add ModelGo for Antigravity over Chat Completions | C | agy 加 ModelGo 预设，预设可声明 `apiFormat: "openai_chat"`，选中后网关切到 OpenAI 协议；Gemini CLI 不列这类预设。改 Web `geminiProviderPresets.ts`（现无 `apiFormat` 字段）、`agyPresetModels.ts`、`ProviderForm.tsx:926`；赞助标记与推广链接去掉。依赖 `89102015a` 的图标；上游注明没用真 Key 验证多轮工具调用。小 | 已迁移 |
| `56723a5f6` | v4.0.57 | chore(presets): shorten the ModelGo promo line in all locales | — | 只改推广文案 | 不适用 |
| `1442f297c` | v4.0.57 | fix(agy): block browser sign-in and fail fast when a quota query needs login (#10246) | D | 后台查额度时登录过期，agy 会弹浏览器并干等 30 秒；改为拦掉浏览器、逐行读输出，看到 Google 授权链接就结束进程并报登录过期，已读到的额度照常返回。Web `subscription_agy.rs` 仍一次读完输出；`acp_login.rs:405` 的浏览器拦截模块已有，可复用。接在 `88e801658`、`869907db5` 之后。中 | 已迁移 |
| `17aca2bed` | v4.0.57 | fix(proxy): prevent transparent POST replay after upstream delivery (#10642) | A | 直连上游时，请求已发出但响应丢失，不再悄悄重发 POST（避免重复扣费），只有 GET 等安全方法才重试；一个字节都没写出去的仍可重试。Web `backend/src/proxy/hyper_client.rs:529` 与上游改前一致，可直接套用。改变直连的重试行为，断开的复用连接可能更常见到 502，由故障转移或客户端重试接手。小 | 已迁移 |
| `334d06ff2` | v4.0.57 | fix(proxy): bound the wait for upstream error bodies (#10641) | A | 读上游错误响应体最多等 10 秒，超时按状态码报错、不带正文，免得故障转移被卡住。Web `response_check.rs:564` 在没有截止时间时会一直等，可直接套用。与 `9187b1522` 改同一文件。小 | 已迁移 |
| `792a5afbe` | v4.0.57 | fix(settings): show sync warnings after database restore (#10643) | E | 恢复数据库备份后，同步到客户端配置的警告要显示出来。Web `commands/import_export.rs:46` 的 `restore_db_backup_internal` 只返回文件名，而且恢复后没有跑 `run_post_import_sync`（导入 SQL 有），要先补上这一步，再改 `web_server.rs:4355` 的返回值、`settings.ts:457`、`BackupListSection.tsx`、MSW。提示换行依赖 `ea7bd2f57`。小到中 | 已迁移 |
| `8ffd326c0` | v4.0.57 | feat(usage): 支持 modelinfo.dev 模型目录与定价数据源切换 (#10623) | B | 价格与模型参数可在 models.dev / modelinfo.dev 之间切换：后端新增拉取命令，同步结果改成只在来源没变时写入；前端改同步面板、选择弹窗、价格编辑、表单填充。Web 改 `services/model_pricing.rs`、`commands/usage.rs`、`web_server.rs`（新路由，去掉批量写价接口）、`src/lib/modelMetadata.ts`、`modelsDevAutoSync.ts`、`modelsDevPricing.ts` 等。配置存本地价格文件，不改 schema。连同 `cef2d73a7` 按终态迁。大 | 已迁移 |
| `94ce2d697` | v4.0.57 | fix(apps): 完善全应用安装来源识别分类与自定义 prefix 锚定升级 (#10630) | G | 细分各应用的安装来源，支持自定义 npm prefix 原位升级，认 Copilot 官方 MSI 与原生渠道，MSI 与没列出的渠道不给自动升级。改 Web `tool_discovery.rs`、`tool_lifecycle_command.rs`、`tool_uninstall.rs`、`tool_version.rs` 与应用页。依赖 `4da6f08a5`、`2e51075bd`；其中「不在目录里就不查更新」被 `901a45bc8` 改回，以后者为准。大 | 已迁移 |
| `eb04ad7d5` | v4.0.57 | fix(proxy): reject malformed JSON request bodies with 400 instead of 500 (#10661) | A | 请求体不是合法 JSON 时回 400（原来 500，客户端会反复重试）；请求体、响应体过大的日志状态与实际响应对齐，并逐个列出错误类型。Web `handlers.rs:275`、`:1235`、`:1374` 等仍用 `Internal`，`error_mapper.rs` 有兜底的 500 分支。小 | 已迁移 |
| `15eeacc03` | v4.0.57 | docs: fix stale pre-submit checks, Node version and Codex key location (#10662) | — | 上游 CONTRIBUTING、手册与 Tauri 入口注释，Web 没有这些文件 | 不适用 |
| `815d27005` | v4.0.57 | fix(universal): keep a duplicated provider when only its sync fails (#10664) | — | 修的是统一供应商的「复制」；Web 的 `UniversalProviderPanel.tsx` / `UniversalProviderCard.tsx` 没有复制功能。「已保存但同步失败」的分步处理与文案由 `0cefa5d9d` 那项带入 | 不适用 |
| `b29d60af5` | v4.0.57 | fix(proxy): keep Codex time reminders out of the system prompt (#10650) | A | 持续模式下 Codex 每次都附一条只含时间提醒的 developer 消息，转 Chat / Anthropic 时被提到系统提示里，前缀每次都变、缓存失效；改为留在原位。Web `transform_codex_chat.rs` 与 `transform_codex_anthropic.rs` 都没有这类处理，依赖 `dfc189fd8`（命令会话快照），两项一起迁；与 `26ade86e8` 同改 Chat 转换。中 | 已迁移 |
| `90266a60a` | v4.0.57 | feat(apps): detect DeepSeek Harness Desktop and protect its bundled CLI (#10598) | G | 应用页在 DeepSeek Harness 下显示桌面版的版本与位置，认出它自带的 `dsh`，不给 npm 升级 / 卸载；agy 与 dsh 共用一套桌面检测。Web `desktop_app.rs` 只有 127 行，agy 检测还在 `agy_config.rs:163`；另改 `dsh_config.rs`、`tool_discovery.rs`、应用页，加 HTTP 路由。界面部分依赖 `4da6f08a5`；后续 `c8388dd25`、`04d62a086` 同法加 OpenCode。只在服务端那台机器上有意义。中到大 | 已迁移 |
| `4af4b48d9` | v4.0.57 | feat(presets): add OpenKodo | C | 给 Claude、Claude Desktop、Codex、OpenCode、OpenClaw、Hermes、Pi、ZCode、CodeBuddy 加 OpenKodo 预设（Claude 各档都指到 DeepSeek V4.1 Flash）与图标。Web 没有这一家；按 A–Z 排，链接用官网。小到中 | 已迁移 |
| `a40a62c92` | v4.0.57 | feat(usage): show OpenKodo plan usage | B | 用供应商自己的 Key 查 OpenKodo 的 5 小时、7 天、每月用量百分比，只有余额没有套餐时给出说明。改 Web `services/coding_plan.rs`（`detect_provider` 等）、`src/config/codingPlanProviders.ts`、`frontend_parity_tests.rs` 与 `tests/config/backendConstants.json`。随 `4af4b48d9` 迁。小到中 | 已迁移 |
| `cef2d73a7` | v4.0.57 | fix(pricing): keep exclusions and cache prices across catalog sources | B | 接 `8ffd326c0`：排除自动同步的模型按归一化 ID 比对，切换来源不会又盖掉手改的价格；modelinfo.dev 的空缓存价当作未公布而不是免费；同步配置不过期；帮助里注明数据来源（CC BY 4.0，文案要保留）。依赖 `8ffd326c0`，两项合并迁。中 | 已迁移 |
| `0cefa5d9d` | v4.0.57 | fix(universal): keep saved edits visible when only the sync fails | C | 统一供应商「保存并同步」拆成两步：保存失败才报错，只是同步失败时给警告并照常刷新列表，避免再次编辑时拿旧值盖回去。Web `src/components/universal/UniversalProviderPanel.tsx:56`、`:90` 两处仍是一个 try 包住，新建后自动同步那处一并改；三语加警告文案（上游在 `815d27005` 引入）。小 | 已迁移 |
| `901a45bc8` | v4.0.57 | fix(apps): restore updates for installs the catalog does not list | G | 修 `94ce2d697` 带来的回退：能不能升级改看 `resolve_update_command` 有没有对应命令，不再看安装目录；Hermes、agy、OpenClaw、Grok 自带更新器的可原位升级，解析 mise shim，识别 Hermes 启动脚本与 `~/.openclaw` 里的 npm。改 Web `tool_*.rs` 与应用页。依赖 `4da6f08a5` → `2e51075bd` → `94ce2d697`，整组以本提交终态为准。中 | 已迁移 |
| `ea7bd2f57` | v4.0.57 | fix(ui): keep line breaks in toasts | G | 提示里用换行分开的内容（安全备份 ID、同步警告、导出路径）被挤成一行，内容容器加 `whitespace-pre-line`。Web `src/components/ui/sonner.tsx` 的 `toastOptions` 里没有这一项。一行改动，先于 `792a5afbe`。小 | 已迁移 |
| `bd448f2ff` | v4.0.57 | chore(presets): remove DMXAPI sponsorship, keep its presets | — | 只去掉 README 赞助行、赞助标记与推广文案，预设保留；Web 本来就不带这些标记 | 不适用 |
| `5f62d5ee4` | v4.0.57 | fix(apps): show new versions for Homebrew OpenClaw | G | OpenClaw 用日期版本号，Homebrew 查新版时会把主版本像年份的丢掉；只对 `openclaw-cli` 放行。Web `tool_version.rs` 现在没有按 Homebrew 查最新版的代码，随 `4da6f08a5` 一组带入时加上。小 | 已迁移 |
| `7761fd228` | v4.0.57 | feat(quota): add setting to toggle quota pace indicators (#10677) | H | 设置里选择额度节奏标记在哪显示（全部、仅托盘、仅主界面、关）。Web 还没有节奏标记，依赖 `83b947a24`；改 `settings.rs`（`quotaPaceDisplay`）、`GeneralSection.tsx`、`QuotaLines.tsx`、`QuotaBreakdown.tsx`、`AccountQuota.tsx`。Web 托盘是原生菜单、不画节奏，托盘面板部分不适用，选项可只留开 / 关。后续 `f1b8f3f6a`、`78df45512` 改标记样式。小到中 | 已迁移 |
| `aa8d9da17` | v4.0.57 | fix(proxy): accept loose streaming usage fields (#10673) | A | 流式 Chat 的 usage 里 token 数是 null、字符串或小数时照样解析，不再丢掉整块；末尾没有数值的块不覆盖前面的有效用量。Web `backend/src/proxy/providers/streaming.rs:65` 的 `Usage` 仍是严格 u32，可基本直接套用。小到中 | 已迁移 |
| `b69c327f7` | v4.0.57 | feat(presets): move Kimi presets to K3.1 Pro as K3 and K2 retire | C | Kimi 预设换到 K3.1 Pro：Codex 的 Kimi For Coding 用 k3.1-pro 替掉 k3 / k3-256k，开放平台默认 kimi-k3.1-pro；其他应用的开放平台预设去掉 K2.7 Code 与 K2.6；MiniMax Code 预设保留 K3。Web `codexProviderPresets.ts:285`、`:384` 与 hermes / openclaw / opencode / pi / mcode 预设仍是旧模型，Claude 预设已是 K3.1 Pro。后续 `db9f65cce` 改上下文。中 | 已迁移 |
| `c425ebb13` | v4.0.57 | fix(i18n): match quota pace help text to the badge labels | H | 额度节奏设置的帮助文案改成与标记一致的叫法。只有 en / ja 适用（ko 不适用），随 `7761fd228` 直接写终态；标记名后来被 `f1b8f3f6a` 再改，以其为准。小 | 已迁移 |
| `f22d739bc` | v4.0.57 | fix(claude): retry removing blanked env keys when settings.json is busy | C | 切换后留下的空环境变量 10 秒后删除，Windows 上文件被占用会失败；改为隔 2、10、60、300 秒再试，期间又写过配置就让开。Web `backend/src/services/provider/claude_direct.rs:351` 的 `schedule` 只删一次，结构与上游一致，可基本直接套用。小 | 已迁移 |
| `a66f88621` | v4.0.57 | fix(ui): let dropdown menus scroll when they outgrow the window | G | 下拉菜单超过窗口高度时可滚动，否则 Skills 页的仓库筛选点不到靠下的项。Web `src/components/ui/dropdown-menu.tsx:149` 仍是 `overflow-hidden`、没有高度上限；已有 `tests/components/DropdownMenu.test.tsx` 可加用例。小 | 已迁移 |
| `c0ec2d700` | v4.0.57 | fix(prompts): keep the copy dialog's buttons reachable in short windows | G | 复制提示词、删除会话两个弹窗让列表自己滚动，标题与按钮固定。Web `DialogContent` 同样只限 `max-h-[90vh]`，`PromptCopyDialog.tsx`（Web 自有写法，不能套补丁）和 `SessionDialogs.tsx` 的应用列表都没有滚动，矮窗口下按钮会被挤出去；两处手工改类名并补用例。规模小 | 已迁移 |
| `a6bae867c` | v4.0.57 | fix(codex): ignore a null error field in Chat Completions streams | A | Codex 走 Chat 上游时，`"error": null` 不再当成失败，只认非 null 的 error 或 SSE `event: error`。Web `backend/src/proxy/providers/streaming_codex_chat.rs` 仍是上游改前的判断，补丁基本可直接套用，带用例。规模小 | 已迁移 |
| `ebed31f23` | v4.0.57 | chore(release): v4.0.57 | — | 上游版本号与 CHANGELOG | 不适用 |
| `3580f33c0` | v4.0.58 | docs(release): add v4.0.57 release notes | — | 上游发行说明、手册与 whats-new | 不适用 |
| `c85273670` | v4.0.58 | fix(omp): accept omp's fresh-install empty flow providers header (#10699) | C | 全新安装的 omp 写出 `providers: {}`，启用第一家供应商时报「cannot safely edit」；改为按空的 providers 头处理。Web `backend/src/omp_config.rs` 同源且仍是改前写法，可直接套用并带用例。规模小 | 已迁移 |
| `348e90d86` | v4.0.58 | fix(toml): preserve valid TOML strings with adjacent smart quotes (#10636) | C | `normalizeTomlText()` 对本来就合法的 TOML 原样返回，`scanTomlQuotes()` 不再把以弯引号开头的单行字符串误认成三引号，避免 MCP / Codex 配置丢参数。Web `src/utils/textNormalization.ts` 与上游改前逐行一致，连同用例可直接套用。规模小 | 已迁移 |
| `217361c76` | v4.0.58 | docs(contributing): distinguish local Rust tests from CI nextest runs (#10639) | — | 只改上游 CONTRIBUTING 里的 CI 测试说明 | 不适用 |
| `74b260e0e` | v4.0.58 | fix(settings): dismiss SQL export quietly on cancellation (#10640) | — | 取消系统保存对话框时不再报错。Web `src/hooks/useImportExport.ts` 的导出是浏览器下载（`downloadConfigExport` + `<a download>`），没有保存对话框和「取消」分支 | 不适用 |
| `1ec76c073` | v4.0.58 | fix(codex): keep a dismissed stale-model notice dismissed across app switches (#10679) | C | 关掉的「Codex 还在用旧模型列表」提示记在组件外，按 `staleRevision` 判断，revision 加入目录 / 登录换代的开始时间。改 `mode/controller.rs`、`mode/stack.rs`、`services/provider/codex_client_catalog.rs`、`SwitchModePanel.tsx`，新增 `codexStaleDismiss.ts`；Web 后端与上游改前一致。注意前两段 `05d978b50` 也改这条提示。规模中 | 已迁移 |
| `4b7132360` | v4.0.58 | fix(apps): hedge multi-source version checks and surface Windows curl and CLIXML install errors (#10695) | G | 版本检查官方源先跑 2 秒再并发备用源、总上限 15 秒；Windows 静默安装经临时 `CURL_HOME` 给 curl 加 `ssl-revoke-best-effort`，CLIXML 清理保留块外的纯文本报错。Web 在 `commands/tool_version.rs` 与 `tool_management.rs`（对应上游 misc.rs），没有这些官方源查询和 CLIXML 清理；依赖前两段 `4da6f08a5`、`2e51075bd`，与 `23b86b1d6`、`1e39b90f1` 合并按终态迁。规模大 | 已迁移 |
| `2f4b9abbe` | v4.0.58 | feat(codex): support Gemini Native (generateContent) upstream protocol (#10368) | A | Codex / Grok Build 新增 Gemini Native 上游（路由与聚合），新文件 `streaming_codex_gemini.rs`、`transform_codex_gemini.rs`，改 `handlers.rs`、`codex_config.rs`、`forwarder/`、表单与类型。Web 没有这条路径；深链规则在 `src/lib/deeplink/linkRules.ts`，托盘 `tray/collect.rs` 的 `provider_needs_routing` 也要认。后续 `19359f4c8`、第 4 段 `199f85afe`、`a91ff07b9` 按终态。约 3500 行，规模大 | 已迁移 |
| `ae62da59a` | v4.0.58 | feat(usage): show per-request reasoning effort (#8220) | B | 路由请求与 Codex / Claude / Grok / Kimi / OpenCode / Pi 会话导入记录思考强度，请求日志与详情显示，保留的会话行回填一次。数据库加 `proxy_request_logs.reasoning_effort`、`session_log_sync.reasoning_effort_synced`，上游不升 Schema 版本、打开库时幂等补列。Web 无此字段；列显示以 `71f5c3565` 为终态，第 4 段 `4439254ff`、`eb3a2ffdd` 接着补 agy / DSH。规模大 | 已迁移 |
| `23b86b1d6` | v4.0.58 | fix(apps): prefer the primary source for OpenCode npm and Hermes version checks and find Windows curlrc like curl (#10713) | G | OpenCode npm 结果在 15 秒内回来就一律采用，避免 GitHub 领先 npm 时升级报 ETARGET；Hermes 查 GitHub 给满 15 秒；Windows 按 curl 的顺序找用户 curlrc。Web 目标 `commands/tool_version.rs`、`tool_management.rs`；是 `4b7132360` 的后续，合并迁移。规模中 | 已迁移 |
| `1e39b90f1` | v4.0.58 | fix(apps): prefetch the fallback version source after 2s and read Scoop curl.shim like curl (#10721) | G | 备用版本源改为 2 秒后就预取，主源在上限内返回仍优先；Scoop `curl.shim` 去 BOM 读取，真实目录优先于 shim 目录找 curlrc。`4b7132360`、`23b86b1d6` 这组以本提交为终态；Web 改 `tool_version.rs`、`tool_lifecycle_command.rs`、`tool_management.rs`。规模小（随组迁） | 已迁移 |
| `0629b22c8` | v4.0.58 | fix(usage): structure and tighten speed and first-token help tooltips (#10728) | B | 速度、首字四张帮助卡改成一行定义加「路由」「≈ 估算」两行，新增 `MetricHelpBody.tsx`，改 `RequestLogTable.tsx`、`statsColumns.tsx` 与 zh / en / ja 文案。Web 两文件仍是旧的整段文案，手工套用（ko / tr / ru / de / zh-TW 不迁）。规模小 | 已迁移 |
| `e2bb4567a` | v4.0.58 | fix(codex): sync DeepSeek catalog with official Codex setup v1.7.0 (#10687) | C | DeepSeek 的 Codex 目录模板跟官方脚本 v1.7.0：`code_mode_only`、GPT-6 指令、`minimal_client_version` 0.164.0、打开工具搜索。Web `backend/src/resources/codex_deepseek_catalog_template.json`、`codex_config.rs` 及用例与上游改前一致，可直接套用。规模小 | 已迁移 |
| `b82ef6082` | v4.0.58 | fix(skills): copy skills into Antigravity on every platform | E | agy 1.5.29 起读不了链接进来的 Skill，各平台改为复制真实目录，启动时把旧链接修成副本。Web `services/skill/sync.rs` 对 agy 仍按同步方式建链接，也没有启动修复；依赖前两段 `c2825a3cb`，终态以第 4 段 `d1278dbf6` 为准（显式选「仅符号链接」时照建链接）。启动修复挂到 Web 服务启动流程。规模中 | 已迁移 |
| `1822a96fe` | v4.0.58 | fix(proxy): send non-string tool enums to Gemini as parametersJsonSchema | A | 工具参数里有整数 / 布尔 enum 时改用 `parametersJsonSchema` 发给 Gemini Native，避免每轮 400；只含字符串的 enum 输出不变。Web `backend/src/proxy/providers/gemini_schema.rs` 仍是改前判断，可直接套用并带用例。规模小 | 已迁移 |
| `71f10f083` | v4.0.58 | fix(apps): count an NVM for Windows 2.x proxy as the install it forwards to | G | NVM for Windows 2.x 的 `proxy.exe` 副本映射到真实安装，应用页不再重复列出。Web `commands/tool_discovery.rs` 已有 mise shim 的同类处理，但没有 NVM 代理；终态以第 4 段 `49a032b06`（读 NVM 注册表里的当前版本）为准，两项合并迁。只影响 Windows 服务端。规模中 | 已迁移 |
| `c38262344` | v4.0.58 | feat(usage): mark Codex Fast and long-context pricing in request logs | B | 记录 Codex Fast / 长上下文加价并在日志与详情标注，数据库加可空列 `proxy_request_logs.pricing_tier`（不升 Schema 版本）；Fast 倍率移进 `log_with_calculation`。Web 没有 `codex_pricing.rs`、`reprice.rs`，必须先迁前两段 `fe60b3a3e`；前端图标以 `19b4ae51f` 为终态。规模中 | 已迁移 |
| `f1b8f3f6a` | v4.0.58 | feat(quota): clearer pace badges and aligned card quota rows | H | 节奏徽标改为文字或「约多久后用完」，未开始的窗口算宽裕，卡片额度按表格列对齐。Web 有 `QuotaLines.tsx`、`quotaRules.ts`，但没有 `quotaPace.ts` / `QuotaMeter.tsx` / `QuotaPaceBadge.tsx`；依赖前两段 `83b947a24`、`7761fd228`，终态含 `78df45512`。托盘 WebView 面板部分不适用。规模中 | 已迁移 |
| `60eb38811` | v4.0.58 | fix(pricing): price Mistral Small 4 and LongCat at their official rates | B | 补 `mistral-small-2603`、`longcat-2.5`、`longcat-2.0` 价格，把 `mistral-small-4` 从 0.10/0.30 更正为 0.15/0.60，并加旧值修复。Web `backend/src/database/schema.rs` 仍是旧价、没有 LongCat 行，按价格种子直接补。规模小 | 已迁移 |
| `9f8bed5d2` | v4.0.58 | feat(presets): default LongCat presets to LongCat-2.5 | C | 各应用 LongCat 预设默认改 `LongCat-2.5`，补图片输入、262144 输出上限与 OpenClaw 价格。Web 各 `*ProviderPresets.ts`、`piModelCatalog.ts` 仍是 LongCat-2.0，可基本套用；前两段 `20edb1bc8` 改过 LongCat 的 Pi 思考配置，排在其后。规模小 | 已迁移 |
| `d4e8b7cf6` | v4.0.58 | fix(copilot): stop downgrading Claude Code's model validation probe | A | `/model` 切换时发的 "Hi" 校验请求不再当预热请求降级到已下线的 gpt-5-mini，只有 "." 启动探针仍降级。Web `backend/src/proxy/copilot_optimizer.rs` 与上游改前一致，可直接套用并改用例。规模小 | 已迁移 |
| `fc43d2b0d` | v4.0.58 | fix(apps): let npm prerelease copies update to a pinned prerelease | G | npm 装的预发布版（如只发 rc 的 DeepSeek Harness）目标也是预发布且命令固定到该版本时可一键升级，按钮文案改「手动更新」。Web 没有 `installation_update_is_manual` 和逐份升级计划，依赖前两段 `4da6f08a5`；改 `tool_lifecycle_command.rs`、`tool_version.rs`、`tool_management.rs`、`useToolManagement.ts`、`AppsPage.tsx`。规模中 | 已迁移 |
| `06c96cf02` | v4.0.58 | chore(release): v4.0.58 | — | 上游版本号与 CHANGELOG | 不适用 |
| `9c4ed616e` | v4.0.59 | docs(release): add v4.0.58 release notes | — | 上游发行说明与 whats-new | 不适用 |
| `0b7e5cba5` | v4.0.59 | feat(pricing): seed Gemini Helium (#10737) | B | 加 Gemini Helium 价格（1.50 / 7.50 / 0.075），agy 的 `gemini-helium-tiered-<档位>` 回落到基础价并归到同一模型统计。Web `database/schema.rs` 无此行，`services/usage_stats.rs` 只认 `gemini-4-hydrogen-tiered`，可直接套用带用例。规模小 | 已迁移 |
| `2e40ec83d` | v4.0.59 | feat(presets): restore 1M context windows, refresh defaults and add GPT-6.3 Astra (#9215) | C | Kimi / 豆包 / Gemini Native / StepFun 等预设恢复 1M 窗口，默认模型刷新，加 `gpt-6.3-astra`；`proxy/providers/transform.rs` 的 max 档名单同步。Web 预设文件仍是改前值；GLM / StepFun 默认模型以 `57faa2102` 为终态，两项合并迁；`gpt-6.3-astra` 价格在前两段 `fe60b3a3e`。规模中 | 已迁移 |
| `57faa2102` | v4.0.59 | feat(presets): add GLM-5.4, Step 5, and Qwen4 Max (#10749) | C | 智谱默认 GLM-5.4、StepFun 默认 step-5、Token Plan 预设加 Qwen4 Max；`backend/src/proxy/providers/codex.rs` 让 step-5 的思考强度原样下发。Web 仍是 step-5-preview，也没有 GLM-5.4 / Qwen4 Max；与 `2e40ec83d` 合并迁，预设按 Web 的组内 A–Z 排。规模中 | 已迁移 |
| `e44e00220` | v4.0.59 | fix(updater): support Linux RPM 6 in-app updates without repeated password prompt (#10755) | — | 桌面应用内的 RPM 更新器；Web 没有应用内更新安装 | 不适用 |
| `8b57c574d` | v4.0.59 | fix(codex): pass through upstream compaction items in native compaction (#10747) | A | 原生 Responses 上游已返回带加密内容的压缩项时原样转发，不再报空摘要或多加一项；`input` 内声明的工具也算有工具，空工具列表不发 `tool_choice`。Web `proxy/providers/codex_compaction.rs` 同源，可基本套用；在 `56ac21cf1` 之前迁。规模小 | 已迁移 |
| `783cf7dce` | v4.0.59 | fix(terminal): find Linux terminals in PATH without the external which (#10736) | G | 直接扫描 PATH 找终端，不再依赖外部 `which`（精简 Arch 等没有）。Web 对应 `backend/src/commands/misc.rs` 的 `which_command`，仍调用 `which`；上游在 `terminal_launch.rs`，需手工改并带用例。规模小 | 已迁移 |
| `7f8215ee7` | v4.0.59 | fix(apps): quote POSIX tool paths unless they only use safe characters (#10735) | G | 升级命令里的安装路径含括号、引号、`$` 等字符时也加引号，常见路径形式不变。Web `backend/src/commands/tool_lifecycle_command.rs` 的 `quote_path_if_spaced` 仍只看空格，可直接套用带用例。规模小 | 已迁移 |
| `ac78878b1` | v4.0.59 | fix(sessions): hide DeepSeek Harness subagent sessions from the list | F | 会话头有 `origin: "subagent"` 或 `delegationDepth` 大于 0 的不列出，用量导入照常统计。Web `backend/src/session_manager/providers/dsh.rs` 没有这个判断，可直接套用并带用例。规模小 | 已迁移 |
| `b04fbe30b` | v4.0.59 | feat(presets): add OpenDesign | C | 新增 OpenDesign 多模型订阅预设（Claude Code、Claude Desktop、Codex、OpenCode、OpenClaw、Hermes、Pi、ZCode、CodeBuddy）、搜索别名与图标。Web 没有；新增项按组内 A–Z 插入，图标进 `src/icons/extracted/`。规模中 | 已迁移 |
| `c3598f121` | v4.0.59 | feat(presets): add Vercel Token Pass | C | Vercel AI Gateway 加 Token Pass 月订阅版本，`presetFamilies.ts` 加 `vercel` 分组与 `tokenPass` 套餐，zh / en / ja 文案。Web 只有按量付费的 Vercel 预设，分组机制同源，照迁。规模中 | 已迁移 |
| `19b4ae51f` | v4.0.59 | feat(usage): show long-context pricing as an icon in request logs | B | 长上下文标签改成成本后的小图标，成本悬停逐行列出加价，新增 `PricingMark.tsx`。是 `c38262344` 前端的终态，直接按本提交写 `RequestLogTable.tsx`、`RequestDetailPanel.tsx`。规模小 | 已迁移 |
| `212616944` | v4.0.59 | feat(usage): price DeepSeek requests by peak and off-peak hours | B | DeepSeek 按请求开始时刻分峰谷计价，新增 `proxy/usage/peak_pricing.rs`、供应商 `meta.peakPricing` 开关与 `PeakPricingField.tsx`，路由与各会话导入都接入；档位写进 `pricing_tier`，Schema 不变，历史不重算。依赖 `c38262344`，默认名单以 `11ea746c7` 为终态；节假日表要每年更新。约 1500 行，规模大 | 已迁移 |
| `96a8a8b61` | v4.0.59 | fix(codebuddy): explain a missing CLI in the sign-in terminal | H | 上游在终端里提示没装 CodeBuddy CLI。Web `backend/src/commands/codebuddy_account.rs` 找不到 CLI 时不开终端，直接返回本地化错误，写明要在服务端机器上安装，效果已覆盖。差异：终端 PATH 比服务进程多时 Web 会误报，且没提「只装 IDE 不够」，可顺手补一句 | 已有 |
| `11ea746c7` | v4.0.59 | feat(usage): turn on DeepSeek peak pricing for more providers | B | 百炼、MiniMax、ClinePass、Ollama Cloud、Command Code、OpenCode Go 默认打开峰谷计价，识别供应商时忽略 MCP 地址；前后端名单经 `tests/config/backendConstants.json` 核对。Web 没有峰谷计价，和 `212616944` 合并按本提交终态迁；`5e9758126` 换过 OpenCode Go 地址，要一起核对。规模中 | 已迁移 |
| `63debd534` | v4.0.59 | chore(release): v4.0.59 | — | 上游版本号与 CHANGELOG | 不适用 |
| `f9b7253b1` | v4.0.60 | docs(release): add v4.0.59 release notes | — | 上游发行说明、手册与 whats-new | 不适用 |
| `4badb5c2e` | v4.0.60 | fix(agy): list every stack member's models behind OpenAI gateways (#10760) | D | 默认供应商走 OpenAI 协议又没填模型时，模型列表也带上其他聚合成员；旧会话钉着不可路由的成员时给明确报错。Web `proxy/handlers.rs` 的 `agy_upstream_model_list_with` 仍是更早写法，要先迁前两段 `54b514a78`；另改 `live/project/agy.rs`、`mode/stack.rs`。上游集成用例 Web 没有对应文件，需改写。规模中 | 已迁移 |
| `3930b0d92` | v4.0.60 | test: isolate launcher and loopback checks from machine defaults (#10764) | R | 主要是测试隔离：`proxy/error.rs` 的连接拒绝用例改用 `get_for_url`，`services/coding_plan.rs` 的 ZenMux 查询改 `get_for_url(base_url)`（回环地址直连，算小的生产改动）并去掉 6 处 `ensure_no_proxy_for_loopback`。Web 两文件同源可套用；终端 rc 用例 Web 没有，不迁。规模小 | 已迁移 |
| `8cb37ad54` | v4.0.60 | fix(update): disable the update button during auto download (#10769) | — | 桌面应用内自动下载更新时禁用按钮；Web「关于」页只打开发布页，没有应用内下载 | 不适用 |
| `c80de12e9` | v4.0.60 | feat(presets): add Anthropic API and Gemini API presets (#10854) | C | 新增 Anthropic API（x-api-key）与 Gemini API 预设，`claudeEditorOverlay.ts` 对 `https://api.anthropic.com` 不写关闭 auto mode 服务端检查的变量。Web 预设与 overlay 同源且都没有；插入位置按组内 A–Z，搜索别名同步。Gemini Helium 价格随 `0b7e5cba5`。规模小 | 已迁移 |
| `6aa60364a` | v4.0.60 | perf(proxy): compress large requests to the ChatGPT backend | A | 发往 `chatgpt.com/backend-api/codex/responses` 且 64 KiB 以上的请求体用 zstd 压缩，被裸 400 拒绝时不压缩重发一次并让该会话此后不压。Web 没有 `forwarder/request_compression.rs`，但 `zstd` 依赖已有，改 `forwarder.rs`、`forwarder/send.rs`。要确认与 Web 的出站重试互不影响。规模中 | 已迁移 |
| `a7ef6eedb` | v4.0.60 | chore(presets): replace the retired Gemini 4 Argon | C | Gemini 4 Argon 已停用，7 个 Gemini 预设默认改 `gemini-4-carbon`，agy 模型列表去掉 Argon，Hermes / OpenClaw 的 OpenRouter、Vercel 条目换 Carbon。Web 三个预设文件与改前基本一致，可套用；agy 列表受前两段 `878c21bde` 影响，排在其后。元数据与价格保留。规模小 | 已迁移 |
| `d2d5744a7` | v4.0.60 | fix(codex): read top-level integers written with TOML digit separators (#10839) | C | 顶层整数认 `1_000_000`、`+900_000` 写法，1M 开关不再追加重复键弄坏 config.toml。Web `src/utils/codexConfigUtils.ts` 与改前一致；和 `7f64fc268` 改同一组函数，合并按后者终态迁，用例文件 Web 需新建。规模小 | 已迁移 |
| `e752202c9` | v4.0.60 | fix(mcp): convert toolCallTimeoutMs to Codex's native timeout in seconds (#10855) | E | 写 Codex MCP 时把 `toolCallTimeoutMs` 换成 `tool_timeout_sec`（秒，保留小数），已有原生值优先，共用配置与其他应用不变。Web `backend/src/mcp/codex.rs` 没有这一转换，可直接套用带用例。规模小 | 已迁移 |
| `e3685f655` | v4.0.60 | chore(github): list all supported apps in the issue templates (#10862) | — | 只改上游 Issue 模板；Web 仓库没有 `.github/ISSUE_TEMPLATE` | 不适用 |
| `56ac21cf1` | v4.0.60 | fix(proxy): drop tool_choice from Codex requests without tools | A | 发往第三方原生 Responses、没有可调用工具且 `tool_choice` 为 auto 时去掉 `tool_choice` 与 `parallel_tool_calls`，严格上游不再让压缩失败。Web `proxy/forwarder.rs`、`codex_compaction.rs` 只有带 `compaction_trigger` 的重试；依赖 `8b57c574d` 的 `request_has_tools`。规模小 | 已迁移 |
| `7f64fc268` | v4.0.60 | fix(codex): leave instruction examples alone when editing context limits | C | 顶层整数读写跳过多行字符串，`developer_instructions` 里的示例不再被改写或删除；另认负数、十六 / 八 / 二进制整数。Web `src/utils/codexConfigUtils.ts` 有同样问题（会改坏用户文本）；作为 `d2d5744a7` 的终态一起迁。规模小 | 已迁移 |
| `d510f7652` | v4.0.60 | feat(desktop): offer one-click restart for Codex, Claude Desktop and Antigravity (#10569) | G | 改写配置后提供「重启应用」：检测桌面端进程、先请求退出、超时才结束，增删改接口改返回是否写了客户端配置。Web 有 `desktop_app.rs` 但没有 `services/desktop_app/`，进程只在服务端机器上，需新 HTTP 路由，远程与 Docker 要隐藏按钮；`tauri` 打开方式要改写。远程重启他人桌面程序要不要做需用户定。约 5000 行，规模大 | 已迁移 |
| `25fba4ff8` | v4.0.60 | docs(agy): explain per-card permissions when opening a terminal from an API key card (#10758) | D | 手册与 agy 设计文档不适用；适用部分是打开终端弹窗给 agy Key 卡单独说明「权限规则单独保存，可能还需确认」。Web `OpenTerminalDialog.tsx` 现在用通用 `isolationBody`，加 `isolationBodyAgy` 分支与 zh / en / ja 文案、用例。规模小 | 已迁移 |
| `55d00f76c` | v4.0.60 | fix(agy): ignore stale model lookups and validate gateway address and model IDs (#10766) | D | 地址、协议、Key 改过后丢弃迟到的模型列表；OpenAI 协议必须填地址；第一个有 ID 的行为默认；重复模型 ID 保存时指出。Web `AgyGatewayFields.tsx` 与改前基本一致，`ProviderForm.tsx`、`GeminiFormFields.tsx` 的字段级报错依赖前两段 `85febea07`、`019dfc0e9`。规模中 | 已迁移 |
| `411687cdb` | v4.0.60 | fix(openclaw): read live sessions from the per-agent SQLite store (#10866) | F | 新版 OpenClaw 会话在每个 agent 的 SQLite 里，按活动记录索引读取、解 zstd 事件、可搜索与展开，冷存储给提示，库内会话不许删。Web `session_manager/providers/openclaw.rs` 只读 JSONL，会话页会是空的；同改 `content.rs`、`mod.rs`、`search_revision.rs`、`pi_blocks.rs` 与前端 `utils.ts`、文案。`zstd` 已有。规模大 | 已迁移 |
| `82d89314f` | v4.0.60 | fix(usage): stop official Antigravity cards from polling after saving usage settings (#10873) | D | agy 官方卡用量弹窗默认间隔显示 0（每次查询都要冷启 agy），保存时把空值、小数、负数、超限的间隔与超时归整。Web `src/components/UsageScriptModal.tsx` 默认全是 5，弹窗结构与上游不同，需手工迁；其他应用保持 5。规模小 | 已迁移 |
| `c034f2ec7` | v4.0.60 | fix(tools): check the Node version for npm and pnpm installs on every platform (#10734) | G | 升级前的 Node 版本检查按包归属认 npm / pnpm 安装（Windows shim、pnpm 包装脚本以前都漏掉），逐份升级也查，Volta / bun 仍跳过。Web `commands/tool_node_requirement.rs` 只看路径含 node_modules；上游改在前两段 `4da6f08a5` 的逐份管理之上，需在其后迁。规模中 | 已迁移 |
| `1acd9133d` | v4.0.60 | docs: refresh outdated comments, docs and interface text (#10878) | R | README、指南、手册、标签配置、Flatpak、S3 与托盘面板注释不适用。适用：`ProviderList.tsx` 里 agy 只有直连的分支在 Web 也已走不到（agy 支持模式，`App.tsx` 先进 `SwitchModePanel`），可删；授权中心说明漏了 Claude / Kimi / agy 等账号切换，改 zh / en / ja；顺带更正过时注释，`main.tsx` 监听 Web 没有。规模小 | 已迁移 |
| `45c2265a1` | v4.0.60 | fix(ui): align the upgrade confirmation dialog with the design system | G | 升级确认弹窗改中性边框卡，只有认不出默认安装的才用警示色，长命令换行显示、补左右内边距。Web `ToolUpgradeConfirmDialog.tsx`、`ToolInstallRow.tsx` 是同一布局，命令仍截断，手工套用并换成 Web 主题类名；在前两段 `4da6f08a5` 改完应用页后做。规模小 | 已迁移 |
| `abbe89552` | v4.0.60 | fix(apps): show how many collapsed installs can be updated | G | 应用页「另有 N 处安装」折叠行写明其中几处可更新，口径与「全部更新」一致。Web `AppsPage.tsx` 有 `otherInstalls` 折叠行但没有逐份可更新的统计，依赖前两段 `4da6f08a5`；zh / en / ja 文案与用例。规模小 | 已迁移 |
| `96105c6c9` | v4.0.60 | fix(sessions): allow blob images in the packaged app CSP | — | 修 Tauri 打包配置 CSP 的 `img-src` 缺 `blob:`。Web 后端与页面都没有设 CSP，会话图片的 `blob:` 地址不受影响（`customIcon.ts` 仅一句注释） | 不适用 |
| `4100eb334` | v4.0.60 | chore(presets): move APIKEY.FUN to its new API endpoints | C | APIKEY.FUN 默认地址改 `https://ai.api.tm`，部分应用只留 `https://slb.api.tm` 作备选，去掉旧 API 域名，官网不变。Web 10 个预设文件仍是旧地址，逐处替换；注册链接按 Web 惯例保持官网、不带邀请参数。规模小 | 已迁移 |
| `699864b88` | v4.0.60 | chore(release): v4.0.60 | — | 上游版本号与 CHANGELOG | 不适用 |
| `4e9fb3075` | v4.0.61 | docs(release): add v4.0.60 release notes | — | 上游发行说明、手册与 whats-new | 不适用 |
| `bada57295` | v4.0.61 | fix(agy): keep the in-use official card in sync with the signed-in account (#10901) | D | 直连且没开网关时，启动、刷新列表、导入 / 添加账号、切号与终端切号后，把当前卡指到登录账号对应的官方卡。Web 没有 `official_account_cards.rs`、`official_cards_sync.rs`，依赖前两段 `e34b91cfc`、`a04a8e2a9`；另改 `commands/auth.rs`、`provider.rs`、`misc.rs` 终端启动，Web 也没有 `last_known_status`。规模中 | 已迁移 |
| `dbc626dd2` | v4.0.61 | fix(agy): sync official card, clear gateway, and block proxy modes on account switch (#10872) | D | 授权中心切 agy 账号时同时启用对应官方卡、关掉残留第三方网关；路由 / 聚合模式下直接报错且登录不动。Web `agy_direct.rs` 的 `switch_account` 仍会只换登录却报成功，值得先修；没有对应卡时用 `native_login_card`，依赖前两段 `e34b91cfc`、`a04a8e2a9`。规模中 | 已迁移 |
| `6c5f88a71` | v4.0.61 | fix(proxy): unify SOCKS5 remote DNS handling for global and test clients (#10617) | A | `socks5://` 内部按 `socks5h://` 处理，由代理解析域名；连接测试改走同一构造函数，出错显示原因而不是空提示。Web `proxy/http_client.rs`、`commands/global_proxy.rs`、`useGlobalProxy.ts`、`globalProxy.ts` 同源，仍是改前写法；对现有 SOCKS5 用户是行为变化（DNS 改在代理端），写进发布说明。规模小 | 已迁移 |
| `53b32e783` | v4.0.61 | feat(claude): bind aggregation model tiers independently (#8323) | C | Claude 聚合模式可给 Haiku / Sonnet / Opus / Fable 各绑一个已发布模型，绑定存在本机模式状态 `StackState.role_bindings`（不进数据库），模型下架时回退并标不可用。Web 有同源 `mode/{state,stack,controller}.rs`、`live/project/claude.rs`，缺 `ClaudeStackSettingsSheet.tsx`，新增 HTTP 路由与前端 api；与 `cb338c4b2` 合并按终态。规模大 | 已迁移 |
| `3332f2938` | v4.0.61 | fix(skills): let users clear records of manually deleted Skills | E | 主副本已被手工删掉的 Skill 单独标出，可只移除记录与失效链接，应用目录里的真实目录保留。Web `services/skill.rs` 已有 `PiSkillDeployment` 检查但没有 `list_missing` / `remove_missing`；加两条 HTTP 路由、`useSkills.ts`、`UnifiedSkillsPanel.tsx`、MSW 与 zh / en / ja 文案。规模中 | 已迁移 |
| `310b1c6ce` | v4.0.61 | feat(pricing): seed Claude Opus 5.6, Sonnet 5.6 and Mistral 5 | B | 补 Claude Opus 5.6 / Sonnet 5.6（同 5.5 价）与 Mistral 5 Flash / Nano（各两个 ID）价格。Web `backend/src/database/schema.rs` 没有这些行，直接加种子与用例。规模小 | 已迁移 |
| `da8ed8d18` | v4.0.61 | fix(proxy): keep adaptive thinking on for Claude Opus 5.6 and Sonnet 5.6 | A | 两个 5.6 模型不接受 `thinking: disabled`，加入始终思考名单：effort 为 none 时用 adaptive + low，工具历史没有签名思考也保留 adaptive。Web `proxy/thinking_optimizer.rs`、`transform_codex_anthropic.rs` 名单仍只到 5.5，可直接套用。规模小 | 已迁移 |
| `1b6355fa8` | v4.0.61 | fix(models): read every page when fetching a provider's model list | C | 拉取模型列表时按 `has_more` / `last_id` 翻页（最多再翻 20 页、15 秒），后续页失败保留已取到的。Web `backend/src/services/model_fetch.rs` 只读第一页，会漏模型；同源，可基本套用带用例。规模中 | 已迁移 |
| `71f5c3565` | v4.0.61 | feat(usage): show reasoning effort as a request log column | B | 请求日志在「模型」后加默认显示的「思考强度」列，可在列菜单关掉。Web `requestLogColumns.ts`、`RequestLogTable.tsx` 的列机制与上游相同；是 `ae62da59a` 前端的终态，一起迁。手册不适用。规模小 | 已迁移 |
| `0e0f644f2` | v4.0.61 | feat(quota): use real billing periods for MiMo and Volcengine pace | H | MiMo Token Plan 与火山 Agent Plan 月窗口按接口给的起止时间算节奏，缺开始时间时照旧。Web `services/coding_plan.rs` 没有 `PaceWindow` / `billing_window`，要先迁前两段 `83b947a24`；另注意 `fbfddb8cb` 也改火山查询。规模小 | 已迁移 |
| `cb338c4b2` | v4.0.61 | feat(claude): show the model each aggregation tier uses | C | 没绑定的 Haiku / Sonnet / Fable 跟随默认供应商自己的模型映射，设置里显示各档实际模型、按供应商分组、可全部重置；上下文窗口计算带上不在列表里的档位模型。`53b32e783` 的终态，Web 改 `mode/stack.rs`、`mode/controller.rs`、`live/project/claude.rs` 与设置面板。升级后聚合用户的后台模型会变。规模中 | 已迁移 |
| `c8388dd25` | v4.0.61 | fix(apps): detect OpenCode Desktop on Windows and protect its bundled CLI (#10678) | G | Windows 只装 OpenCode Desktop 时按默认目录与卸载注册表识别，自带 CLI 由桌面端管理：不查更新、不升级、不卸载，优先独立 CLI。Web `tool_discovery.rs` 只认旧版 `opencode-cli.exe` 布局；依赖前两段 `90266a60a`（桌面端自带 CLI 保护），另改 `desktop_app.rs`、`tool_uninstall.rs`、`tool_version.rs`。规模中 | 已迁移 |
| `04d62a086` | v4.0.61 | feat(apps): detect OpenCode Desktop and show it on the Apps page (#10845) | G | macOS / Windows / Linux 识别 OpenCode Desktop，应用页显示桌面端子行，只装桌面端也算已安装，自带 CLI 受保护。Web `opencode_config.rs` 没有桌面端探测，`is_desktop_app_installed` 只支持 WorkBuddy / ZCode；依赖 `c8388dd25` 与前两段 `90266a60a`、`d99f7413f`。只反映服务端机器，Docker 下为未安装。规模大 | 已迁移 |
| `335270b15` | v4.0.61 | fix(proxy): keep plaintext reasoning content when encrypted_content is present (#10933) | A | Claude Code 走 Responses 时，推理项同时有加密内容与明文就保留明文；OpenAI 因此拒绝时去掉推理项重试一次。Web `proxy/providers/reasoning_bridge.rs`、`opaque_state_rectifier.rs` 同源但前者有差异，与前两段 `24da83eca`（DeepSeek 明文推理）改同一处，排在其后手工合。规模小 | 已迁移 |
| `45a084dd7` | v4.0.61 | fix(apps): check that the Codex platform package is published before npm upgrades (#10931) | G | npm 升级 Codex 前先查当前平台包是否已发布，明确缺失才拦下，网络错误放行，避免升级后 Codex 启动不了。Web 改 `tool_node_requirement.rs`、`tool_lifecycle_command.rs`、`useToolManagement.ts` 与 zh / en / ja 文案；依赖前两段 `4da6f08a5` 的安装渠道识别。规模中 | 已迁移 |
| `7e27d5b68` | v4.0.61 | fix(agy): download Windows upgrades directly to avoid the 10-minute limit (#10924) | G | Windows 脚本安装的 agy 升级改由后端按官方清单下载、断点续传、校验 SHA-512 后换名替换，失败还原；报错只留进度输出的最后状态。Web `tool_lifecycle_command.rs` 仍用 `agy update`；依赖 `4b7132360` 的 curl 处理，只影响 Windows 服务端。涉及替换可执行文件，要实机验证。规模中 | 已迁移 |
| `8ef5da9a4` | v4.0.61 | fix(usage): count MiniMax Code advisor tokens (#10914) | B | 从消息行导入 MiniMax Code 的 `advisor` / `advisor_review` 用量，作为「MiniMax Code (Advisor)」来源，扣掉缓存、跳过已入用量表的调用，只读 2 分钟前的行。Web `session_usage_mcode.rs` 没有这段，`usage_stats.rs` 加来源名；同源可基本套用。规模中 | 已迁移 |
| `84edb33c1` | v4.0.61 | fix(copilot): show the used count in quota hover details when displaying usage (#10911) | H | 额度显示设为「已用」时，Copilot 行的悬停说明也写已用次数。Web `src/components/CopilotQuotaFooter.tsx` 与改前一致，悬停仍写剩余；改组件、zh / en / ja 文案与 `tests/lib/copilotQuota.test.tsx`。规模小 | 已迁移 |
| `5a0af9f22` | v4.0.61 | fix(agy): skip quota queries when the CLI is too old for the unified Google session (#10908) | D | 统一 Google 会话生效但 CLI 早于 1.5.28 时不查额度、提示升级，避免把上一个账号的额度记到当前账号；探测失败单独报。Web 的 `keychain.rs`、`acp_login.rs` 还没有统一会话支持，必须先迁前两段 `869907db5`；再改 `subscription_agy.rs`、`commands/agy_account.rs`。规模中 | 已迁移 |
| `78df45512` | v4.0.61 | fix(quota): correct pace indicators for used-up tiers and warning bars (#10910) | H | 用完的档不再显示节奏徽标、标记与阴影，橙色警示条保留红色「过快」段，不足 1 分钟时显示文字。作为节奏显示的终态，与前两段 `83b947a24` 和 `f1b8f3f6a` 合并迁（Web 还没有 `quotaPace.ts` 等三个文件）；托盘面板用例不适用。规模小 | 已迁移 |
| `50ebdaba7` | v4.0.61 | fix(gemini): verify text before positional shadow replay (#10906) | A | 按位置回放思考签名前先比对可见文本，不一致时保留客户端自己的内容，避免旁路回复顶替历史。Web `proxy/providers/transform_gemini.rs` 有同源的 shadow 回放且没有这一检查，补丁可直接套用带用例。规模小 | 已迁移 |
| `e8b20d36e` | v4.0.61 | fix(agy): cancel in-flight quota queries before keychain mutations (#10913) | D | 切号或开始新登录前先停掉正在跑的额度查询、等进程退出，改完钥匙串才放行新查询；被停的查询保留上次额度且不报错。Web `services/subscription_agy.rs` 与上游差异较大，依赖前两段 `662e21c58`、`88e801658`、`869907db5` 与 `5a0af9f22`。涉及并发与凭据写回，风险较高。规模中 | 已迁移 |
| `2f12cc64c` | v4.0.61 | fix(macos): show the tray panel and native menu over full-screen apps (#10905) | — | macOS 托盘面板与主窗口焦点；原生菜单部分是在有主窗口、常规激活策略时临时切成 Accessory。Web 托盘没有窗口，启动时就固定 `ActivationPolicy::Accessory`（`backend/src/tray/mod.rs`），不需要这段（未在 macOS 真机验证全屏场景） | 不适用 |
| `fc26151cb` | v4.0.61 | fix(agy): reuse the version segment in the provider address when routing (#10895) | D | agy 路由时地址已带版本段（如智谱 Coding Plan 的 `/v4`）就不再补 `/v1`，修 404。Web `backend/src/proxy/providers/agy.rs` 与上游改前一致，可直接套用带用例。规模小 | 已迁移 |
| `359f35d59` | v4.0.61 | fix(usage): shorten the session scan description in usage settings (#10893) | B | 用量设置的「自动扫描会话日志」卡片只留一行状态，扫描周期与支持的应用移进帮助提示，汇率说明分两行。Web `UsageSettingsSheet.tsx`、`UsageDisplaySection.tsx` 仍是长文案，手工套用；应用清单按 Web 实际支持写，只改 zh / en / ja。规模小 | 已迁移 |
| `105f98741` | v4.0.61 | fix(skills): show up to 200 skills.sh search results and remove the broken Load More (#10888) | E | 搜索接口不认 `offset`，改为一次取最多 200 条并去掉「加载更多」，回车可重试，刷新失败有提示，新搜索回到顶部。Web `SkillsPage.tsx`、`useSkills.ts`、`skills_sh.rs` 与 `/api/skills/skillssh/search` 仍带 offset，前后端一起改，可基本套用。规模中 | 已迁移 |
| `255625801` | v4.0.61 | fix(presets): fetch Tencent Token Plan models from the new endpoint (#10869) | C | 腾讯 Token Plan（国内个人版）模型列表移到 `tokenhub.tencentmaas.com`，预设改地址，`model-fetch.ts` 把该套餐新旧地址都映射过去，已存的卡不用改。Web `claudeProviderPresets.ts` 仍用旧 `api.lkeap.cloud.tencent.com` 地址，可直接套用带用例。规模小 | 已迁移 |
| `b9c1f1279` | v4.0.61 | fix(agy): ignore model changes mentioned in prompts when importing usage (#10763) | D | 只从顶层设置变更块读模型切换，提示词里引用的「Model Selection」不算，避免用量记到错误模型；已导入的不改。Web `backend/src/session_manager/providers/agy.rs` 与改前一致，可直接套用；前两段 `4ca942101`、`e2c0c3c52` 也改 agy 用量。规模小 | 已迁移 |
| `9508d0294` | v4.0.61 | fix(quota): show key limits for OpenRouter keys that cannot read account credits (#10632) | H | `/credits` 返回 403 时改读 `/key`，显示「Key 剩余」或「已用」，不冒充账户余额，千位以上金额缩写。Web `services/balance.rs` 只查 `/credits`；改 `provider.rs`（`remainingKind`）、`commands/provider.rs`、`UsageFooter.tsx`、`quotaRules.ts`，原生托盘适用，改 `backend/src/tray/quota.rs` 与文案。规模中 | 已迁移 |
| `a8b346e2d` | v4.0.61 | fix(windows): update globally installed Scoop CLIs with -g (#10565) | G | `scoop install -g` 装的 CLI 用 `scoop update -g` 升级，没有管理员权限时不执行并给出命令，应用名先做字符校验。Web 只识别 scoop 来源、没有 `scoop_update_command`，要先迁前两段 `3db0531db`；改 `tool_lifecycle_command.rs`、`tool_management.rs`。只影响 Windows 服务端。规模中 | 已迁移 |
| `061cb31c3` | v4.0.61 | fix(dsh): allow install scripts of native dependencies in npm commands (#10717) | G | DSH 的 npm 安装 / 升级命令加 `--allow-scripts`（四个原生依赖包），npm 12 下不再装完卡住。Web 改 `commands/tool_management.rs` 的 dsh 参数和 `useToolManagement.ts` 两段安装命令；上游的 `appInstallers.json` 来自前两段 `4da6f08a5`，迁后改那份。规模小 | 已迁移 |
| `d2317442b` | v4.0.61 | fix(codex): keep GPT sessions usable after leaving aggregation mode | C | 默认供应商是第三方时，聚合目录 `code_mode_only` 行改用官方 `comp_hash`，切回直连后不再拿 `ccs-` 模型压缩而 404；官方默认时不变。Web `codex_config.rs` 的 `join_stack_history` 是同源旧写法，手工套用；升级后旧聚合会话会压缩一次。第 4 段 `5b22d96b9`、`88aab0f61` 是配套的路由侧修复。规模小 | 已迁移 |
| `cf4696209` | v4.0.61 | chore(ui): refresh the example models in model inputs | C | 模型输入框示例换成 `deepseek-flash`、`claude-sonnet-5-5`、`gpt-6.2-sol`，Claude Desktop 的 Haiku 不再单列示例。Web 各供应商表单、`PricingEditModal.tsx` 与 zh / en / ja 文案仍是旧示例，手工改并更新按占位符查找的用例。规模小 | 已迁移 |
| `12c76c183` | v4.0.61 | fix(universal): stop writing empty model names to client configs | C | 统一供应商清空模型时按未设置处理，不再把空字符串写进客户端配置；各档回落到主模型再到默认值，默认值刷新到 Claude 5.5 / gpt-6.2-sol / Gemini 4 Hydrogen。Web `backend/src/provider.rs` 仍用 claude-sonnet-4、gpt-4o、gemini-2.5-pro 默认；改它与 `UniversalProviderFormModal.tsx`，已存的下次同步时更正。规模小 | 已迁移 |
| `bfaf7bf7f` | v4.0.61 | fix(universal): show the real Codex base URL in the preview | C | 预览的 Codex 地址按同步时的规则补 `/v1`（只对裸域名补），不再显示不会写入的地址。Web `src/components/universal/UniversalProviderFormModal.tsx` 第 155 行附近仍一律补 `/v1`；只改预览，可直接套用带用例。规模小 | 已迁移 |
| `a2ab4f431` | v4.0.61 | fix(proxy): keep Codex custom tools declared inside a namespace | A | Codex 0.147 起把工具都包在 `functions` 命名空间，转换器会丢掉 `exec`、`apply_patch` 等 custom 工具；改为转发并把调用还原成 `custom_tool_call`。Web `transform_codex_chat.rs`、`transform_codex_anthropic.rs` 同源仍只读 function 工具，影响新版 Codex 可用性，建议优先；Gemini 转换器随 `2f4b9abbe`。规模中 | 已迁移 |
| `43276c48a` | v4.0.61 | fix(macos): give the tray panel keyboard focus on a second display | — | 只改 macOS 托盘 WebView 面板的键盘焦点；Web 只有原生菜单 | 不适用 |
| `029a67b85` | v4.0.61 | fix(usage): keep importing after the system clock was set ahead | B | OpenCode / ZCode 数据库只在修改时间没变时跳过，不再因时钟曾调快、游标落在未来而永久停止导入。Web `session_usage_opencode.rs`、`session_usage_zcode.rs` 仍是 `file_modified <= last_modified` 跳过，可直接套用带用例。规模小 | 已迁移 |
| `f77a1f2ca` | v4.0.61 | chore(release): v4.0.61 | — | 上游版本号与 CHANGELOG | 不适用 |
| `2773c2fee` | v4.0.62 | docs(release): add v4.0.61 release notes | — | 上游发行说明、手册与 whats-new | 不适用 |
| `5e9758126` | v4.0.62 | fix(presets): switch OpenCode presets to the new endpoints (#10583) | C | OpenCode Go / Zen 预设改 `/inference/...` 地址，Claude Code 预设改用 `ANTHROPIC_AUTH_TOKEN`，Go 额度查询用 `/inference/go/v1/usage`；旧卡不动。Web 已能识别 `/inference/go`，但预设与 `services/coding_plan.rs` 的用量地址仍是 `/zen`；同步 `codingPlanProviders.ts`、`modelMetadata.ts` 与 `backendConstants.json`。规模小 | 已迁移 |
| `b87db925a` | v4.0.62 | fix(agy): retain Gemini stream errors and reconcile missing usage (#10961) | D | agy 流式请求一律留日志，SSE 里的错误记成「HTTP 200 / SSE 429」，缺用量显示未知并由会话导入补齐，发给客户端的内容不变。Web 改 `response_processor.rs`、`handler_config.rs`、`usage/logger.rs`、`session_usage_agy.rs` 与日志前端；写入 `reasoning_effort`，依赖 `ae62da59a`，终态以第 4 段 `6da6f679f`、`7d5eaa6df` 为准。规模中 | 已迁移 |
| `ec229fe02` | v4.0.62 | fix(codex): preserve the official mirror WebSocket preference (#8459) | C | 官方卡上显式写的 `supports_websockets` 保存、切换、进出路由后都保留，默认仍为 true，删字段即恢复默认，本地路由照旧关闭。Web `live/project/codex.rs`、`codex_direct.rs`、`codex_editor.rs`、`codexConfigUtils.ts` 同源；前两段 `3a6a0ab6d`、`4b5fb3e15` 改过同一套供应商 ID 写入，排在其后。规模中 | 已迁移 |
| `19359f4c8` | v4.0.62 | fix(codex): enable on-demand tool search for Gemini Native and guard 512 limit (#10955) | A | 只迁目录部分：Gemini Native 行标记支持工具搜索，MCP / 插件工具按需加载（`backend/src/codex_config.rs` 与用例）。本地拒绝超过 512 个工具声明的检查已被第 4 段 `199f85afe` 删除，不迁。依赖 `2f4b9abbe`。规模小 | 已迁移 |
| `22b5befb9` | v4.0.62 | fix(usage): import time to first token from Oh My Pi sessions (#10989) | B | Oh My Pi 会话的 `ttft`（毫秒）取整后写进首字时间，只收 (0, 总时长] 内的值，只影响新导入的行。Web `services/session_usage_omp.rs`、`session_usage_pi.rs` 仍一律写空，需迁。`ae62da59a`（思考强度）也大改 `session_usage_pi.rs`，排在它之后。规模小 | 已迁移 |
| `b4d66c4f1` | v4.0.62 | fix(agy): tell users to install the CLI when quota lookup can't find agy | D | 后端把「找不到 agy 命令行」单独标出，授权中心改提示去应用页安装，原文案只留给登录状态变化。Web 改 `services/subscription.rs`、`subscription_agy.rs`、`settings/auth/AccountQuota.tsx`、`types/subscription.ts` 与 zh / en / ja，Web 现无此标记。规模小 | 已迁移 |
| `4439254ff` | v4.0.62 | feat(usage): show reasoning effort for Antigravity requests | B | 读请求日志时从 agy 模型名推出思考强度（`@<level>` 对所有模型有效，`-<level>` 后缀只认 gemini / claude / gpt），已记录的值优先。Web 改 `services/usage_stats.rs`；Web 还没有 `reasoning_effort` 列，依赖 `ae62da59a`。手册部分不适用。规模小 | 已迁移 |
| `c50eb5b97` | v4.0.62 | build: shrink bundled icons and drop unused dependency code | R | 只迁图标瘦身：Web 的 `src/icons/extracted/zcode.png`（216 KB）、qiniu、dmxapi、hermes 仍是旧图，claudeapi / claudecn / eflowcode / huoshan / relaxcode 在 `src/assets/icons/`，路径不同。arboard Web 没用；brotli 升 8 是为和 tauri-utils 合并，不适用。规模小 | 已迁移 |
| `ee9d9ae1d` | v4.0.62 | ci: run Windows clippy in parallel with the tests on PRs | — | 只改上游 `ci.yml` 与对应用例；Web 用自己的 `web-ci.yml` / `web-package.yml` | 不适用 |
| `0c4214c34` | v4.0.62 | ci: stop using incremental compilation for macOS tests | — | 只改上游 `ci.yml` 与对应用例，Web 不跟上游 CI | 不适用 |
| `4869fcb7a` | v4.0.62 | build: optimize ring in dev and test builds | — | 给上游 `[profile.dev.package]` 加 ring。Web `backend/Cargo.toml` 没有这张表，沿用前几轮「构建 profile 另定」的判断。可选优化：Web 的 `services/sync_crypto.rs` 同样用 PBKDF2，想加快用例可单独加两行 | 不适用 |
| `1d13c7b08` | v4.0.62 | docs: bring the manual, guides and READMEs in line with v4.0.61 | — | 上游 README、手册、指南与 `deplink.html` 的文字修订，无代码 | 不适用 |
| `7e0c4ed70` | v4.0.62 | chore(i18n): drop 665 strings nothing uses | R | 按键名比对，上游删的 665 条里 Web zh 还有 503 条，其中 393 条在 Web 源码里搜不到完整键名（未排除运行时拼接）。Web 页面结构不同，不能照删，要按 Web 实际引用逐条核对后清 zh / en / ja，放在本轮最后做。规模中 | 已迁移 |
| `ad85d850c` | v4.0.62 | refactor: remove Rust code that nothing calls | R | 按 Web 实际调用挑着删：`clear_desktop_user_scope`、`workbuddy_running` 在 Web 没搜到调用方可删；`get_model_vendor`、WorkBuddy 的 `live_state` / `prepare_new_login` Web 仍在用，要保留；`ConfigService` Web 没有。其余逐个查引用。规模小 | 已迁移 |
| `d9c61bc0a` | v4.0.62 | chore: turn off the unused Tauri asset protocol | — | 只改 Tauri 的 asset 协议开关与依赖，Web 没有 Tauri | 不适用 |
| `1c2b2c4e0` | v4.0.62 | test: fix three intermittently failing tests | R | 纯用例稳定性：`tool_lifecycle_command.rs` 的 npm 前缀用例改用打桩的 PATH 查找，应用页渠道用例拆分。Web 没有 `AppsPage.channels.test.tsx` 与 `appsPageTestHelpers.tsx`，随渠道功能 `4da6f08a5` 一起直接迁终态。规模小 | 已迁移 |
| `db7e77036` | v4.0.62 | feat(pricing): seed Kimi K3.2 Flash | B | 内置定价加 `kimi-k3.2-flash` 与 `k3.2-flash`（输入 0.30 / 输出 1.20 / 缓存读 0.006 / 缓存写 0.30，缓存写价上游注明暂取自 OpenCode Go）。Web `database/schema.rs` 没有这两行，直接补。规模小 | 已迁移 |
| `5b22d96b9` | v4.0.62 | fix(proxy): reroute a failed model-switch compaction to the new model | A | 聚合模式下 Codex 换模型时，先用旧模型压缩失败就按会话 id 从 Codex 状态库查出新选模型，把同一请求改发一次。Web 需新增 `proxy/codex_preturn_reroute.rs`，改 `codex_state_db.rs`、`proxy/handlers.rs`（约 500 行）、`proxy/mod.rs`。终态含 `88aab0f61`，两项一起做。规模大 | 已迁移 |
| `199f85afe` | v4.0.62 | fix(codex): stop rejecting Gemini Native requests over 512 function declarations | A | 去掉 `19359f4c8` 加的「超过 512 个函数声明本地拒绝」。Web 还没有 `transform_codex_gemini.rs`（由 `2f4b9abbe` 引入），随那组迁移时直接按本提交终态，不要先加上限再删。规模小 | 已迁移 |
| `a91ff07b9` | v4.0.62 | fix(proxy): normalize the AI Studio /v1beta/openai/v1 base for Gemini Native | A | Gemini Native 遇到 AI Studio 的 `/v1beta/openai/v1` 地址时整段去掉，避免拼出 404 路径。Web `proxy/gemini_url.rs` 只处理了 `/v1beta/openai` 及其端点，缺这一种，可直接迁；Codex 卡用到它依赖 `2f4b9abbe`。规模小 | 已迁移 |
| `43c449152` | v4.0.62 | fix(codex): keep turns written while the history migration runs | F | 统一 / 还原会话历史时改为在原文件内覆写供应商 id（短的用空白补齐），不再整份替换，避免正开着的 Codex 会话后续内容丢失。Web `codex_history_migration.rs`、`codex_rollout_file.rs` 仍是整份替换，有丢数据风险，建议优先。规模中 | 已迁移 |
| `eb3a2ffdd` | v4.0.62 | feat(usage): record thinking effort for DeepSeek Harness | B | 从 DSH 日志的 `request/header` 读思考强度，随字节游标保存，并对旧行回填一次（只补强度，不插新行）。Web 改 `services/session_usage_dsh.rs`、`session_usage.rs`；依赖 `ae62da59a` 的 `reasoning_effort` 列。手册不适用。规模中 | 已迁移 |
| `16169a18e` | v4.0.62 | fix(universal): restore the add button on the manage page | C | Web `UniversalProviderPanel.tsx` 同样有问题：空列表提示点下方「添加统一供应商」，页面上却没有这个按钮。补回按钮，并修保存成功但同步失败时误报保存失败、保存后清掉编辑状态两处。规模小 | 已迁移 |
| `ff11a5966` | v4.0.62 | feat(tray): show quota on Kimi official cards in the provider list | — | 额度只显示在上游托盘 WebView 面板的供应商展开列表里，菜单里的 Kimi 行仍只显示已添加几家。Web 托盘是原生菜单、没有面板，也没有 `usage_cache.rs`；若日后想在子菜单逐家显示额度再另议 | 不适用 |
| `6da6f679f` | v4.0.62 | fix(proxy): log Gemini CLI stream errors and read an unterminated last event | A | 所有 Gemini 协议的流都按流内错误记失败（已有用量的 Gemini CLI 行仍算成功），并读出结尾缺空行的最后一个事件。Web 改 `proxy/handler_config.rs`、`handlers.rs`、`response_processor.rs`；依赖 `b87db925a`。规模中 | 已迁移 |
| `574d5497e` | v4.0.62 | fix(codex): keep the model picked in Codex when saving the current official card | C | 保存当前在用的 Codex 官方卡时，保留用户在 Codex 里用 /model 选的模型与思考强度，编辑器也显示出来。Web 改 `live/project/codex.rs`、`codex_direct.rs`、`codex_editor.rs`、`editor_toml.rs`、`provider/mod.rs`，排在同文件的 `ec229fe02`、`3a6a0ab6d` 之后。规模中 | 已迁移 |
| `6c791142c` | v4.0.62 | fix(codex): keep the reasoning effort picked in Codex when saving a third-party card | C | 把 `574d5497e` 的保留规则扩到第三方卡，但只保留思考强度，模型名仍以卡片为准。Web 改同一组 `live/project/codex.rs`、`codex_direct.rs`、`codex_editor.rs`，与前一项合并迁终态。规模小 | 已迁移 |
| `7d5eaa6df` | v4.0.62 | fix(proxy): log Gemini streams that stop after thoughts as failed | A | Gemini 流只有思考内容就由上游正常关闭、没有 finishReason / 用量 / 错误时记 502；有正文、工具调用、客户端取消等都不变。Web 改 `handlers.rs`、`response_processor.rs`、`usage/logger.rs`；依赖 `b87db925a`、`6da6f679f`。规模中 | 已迁移 |
| `49a032b06` | v4.0.62 | fix(apps): find the install behind an NVM for Windows 2.x proxy from its active version | G | 从注册表读 NVM for Windows 2.x 的当前版本与安装目录，找出代理程序背后的真实安装。Web 改 `commands/tool_discovery.rs`、`tool_version.rs`；Web 还没有 NVM 2.x 代理映射，依赖 `71f10f083`，并与 `94ce2d697` 的来源识别衔接。只对 Windows 服务端有效。规模中 | 已迁移 |
| `2540a2e91` | v4.0.62 | fix(claude): publish Opus / Sonnet 5.6 catalog ids in route mode | C | 小版本模型表加 Opus 5.6 / Sonnet 5.6，Claude Desktop 档位与 Claude Code 路由模式写出 5-6 的 id。Web `claude_desktop_config.rs`、`live/project/claude.rs` 只到 5.5。上游注明 Claude Code 2.1.353 及更早不认这些 id，会退回 32K 输出上限。规模小 | 已迁移 |
| `0301a64b8` | v4.0.62 | fix(usage): exclude the first-token wait from Claude Code and Codex speed estimates | B | 会话导入的 Claude Code / Codex 请求估速时扣掉首字等待；同一行统计里两种算法不混用，其他来源不变。Web 改 `services/usage_stats.rs`、`usage/format.ts`、`RequestLogTable.tsx`、`statsColumns.tsx`、`types/usage.ts` 与三语文案，前后端口径要一起改。规模中 | 已迁移 |
| `e8307e8a8` | v4.0.62 | refactor(qoder): use the shared account group in the Authorization Center | H | Qoder 账号区改用共用的 `ManagedAccountsGroup`：操作收进菜单、去掉刷新按钮改 30 秒自动刷新、失败用 toast。Web 的 `QoderAccountLogin.tsx` 仍是上游旧写法，可基本照搬，类名换 Web 主题；连带 `QoderAuthSection.tsx`、`AuthCenterPanel.tsx`、三语文案与用例。规模中 | 已迁移 |
| `f49d5a221` | v4.0.62 | fix(usage): label and price Codex Ultrafast requests | B | 速度档由布尔改成标准 / Fast / Ultrafast，按模型与日期 3 倍或 6 倍计价，日志加双闪电标记。Web 没有 `usage/codex_pricing.rs`、`reprice.rs`、`PricingMark.tsx` 和 `pricing_tier` 列，依赖 `fe60b3a3e`、`c38262344`、`19b4ae51f`，合并迁终态。手册不适用。规模中 | 已迁移 |
| `e68a2ba32` | v4.0.62 | chore(release): v4.0.62 | — | 上游版本号与 CHANGELOG | 不适用 |
| `bca0bb639` | v4.0.63 | docs(release): add v4.0.62 release notes | — | 上游发行说明、手册与 `src/whats-new/4.0.62.json`；Web 没有更新摘要弹窗 | 不适用 |
| `1e523155c` | v4.0.63 | fix(ci): compile a Unix-only test helper only on Unix | R | 把 `vite_global_manifest_at` 的编译条件限定为 Unix 测试，修 `ad85d850c` 造成的 Windows 死代码报错。Web 还没有这个函数（由 `4da6f08a5` 引入），迁渠道功能时直接写成终态，避免 Windows 编译警告。规模小 | 已迁移 |
| `8a859cdef` | v4.0.63 | feat(pricing): seed Muse, Hy4 and Doubao Seed 2.2 Turbo | B | 内置定价加 Muse Wonder 1.0、Muse Spark 1.3、Hy4、Hy4 Flash、Doubao Seed 2.2 Turbo。Web `database/schema.rs` 目前只有 `hy4-preview` 与 Doubao 2.0 / 2.1；上游注明 `hy4` 必须单独成行，否则会按 Flash 价计。直接补。规模小 | 已迁移 |
| `d2534f9c4` | v4.0.63 | fix(windows): exit the process when Windows ends the session | K | 上游修 tao 0.34 在 Windows 关机 / 注销时崩溃或残留。Web 托盘锁定 tao 0.38.0，其源码收到 `WM_ENDSESSION` 已直接退出进程，问题不存在。另有差异：那条路径不经过 Web 的优雅关闭，关机时不会撤回已接管的客户端，要不要补另议 | 已有 |
| `db9f65cce` | v4.0.63 | fix(presets): raise Kimi For Coding to its 1M context window | C | Kimi For Coding 预设上下文改 1M：Claude Code 各档加 `[1m]` 与两个环境变量，OpenClaw 改 1048576，Pi / WorkBuddy 覆盖窗口（其他应用由 Pi 派生）。Web 四个预设文件仍是旧值，连同快照与预设用例一起改；已保存的卡不动。规模小 | 已迁移 |
| `142779f02` | v4.0.63 | chore(presets): remove GrooRoute Pro sponsorship, keep its presets | — | 只删赞助标记、推广文案、README 行与横幅，预设本身保留。Web 预设里本来就没有 `isPartner` / 推广标记 | 不适用 |
| `3f612792e` | v4.0.63 | feat(presets): add DeepRouter as a basic sponsor | C | 迁预设与图标：Claude Code、Claude Desktop、Codex、Gemini、Grok Build、OpenCode、OpenClaw、Hermes、Pi、WorkBuddy、ZCode、CodeBuddy 共 12 处。Web 没有这家；去掉 `isPartner` 与推广文案，密钥链接的 `?from=ccswitch` 去掉，按组内 A–Z 放。规模中 | 已迁移 |
| `ad2d7333d` | v4.0.63 | docs: fix broken relative Releases links in README (#10934) | — | 上游 README 链接 | 不适用 |
| `02b98caf1` | v4.0.63 | chore(presets): clear leftover CCSub sponsor marks | — | 只删 CCSub 的赞助标记与无引用的横幅图；Web 预设没有这些标记 | 不适用 |
| `1127f2e4a` | v4.0.63 | feat(presets): offer every sponsor in ZCode and CodeBuddy | C | 上游从 WorkBuddy 的 Chat 预设派生 ZCode / CodeBuddy 列表，但按 `isPartner` 只取赞助商。Web 没有这个标记，需先定范围（全部派生，或按名称清单取）。改 `workbuddyProviderPresets.ts`、`zcodeProviderPresets.ts`、`codebuddyProviderPresets.ts`、`workbuddyChatPresets.ts`、`ProviderForm.tsx`（`nameKey`）；赞助覆盖用例改写。规模中 | 已迁移 |
| `35d57ce75` | v4.0.63 | fix(codex): report edits to generated official routing fields (#10953) | C | 官方 Codex 卡编辑器里由 CC Switch 生成的路由字段被改动时，拒绝保存并列出字段，编辑器上方加提示。Web `codex_editor.rs` 没有这项检查，会静默丢掉改动；连带 `CodexConfigEditor.tsx`、`ProviderForm.tsx`、三语文案。排在 `574d5497e`、`6c791142c` 之后。规模中 | 已迁移 |
| `faaabf99e` | v4.0.63 | fix(codex): sync last configuration_update effort into top-level reasoning before stripping (#11006) | A | 会话中途改思考强度时，发给第三方 Responses 上游前先把最后一条 `configuration_update` 的强度抄到顶层再删该项。Web `proxy/providers/codex.rs` 现在只删不抄，仍按旧强度跑。终态以 `866a655f7` 为准，合并迁。规模小 | 已迁移 |
| `7b9dc3c5f` | v4.0.63 | fix(agy): recover interrupted switches before saving and roll back failed saves (#10762) | D | agy 保存前先补完中断的切换；路由卡先校验再写全局设置；首个文件替换前出错就撤销操作并回滚行；进路由时拿到切换锁后再读目标卡。Web 改 `mode/controller.rs`、`mode/operation.rs`、`agy_direct.rs`；写入引擎是各应用共用的，回归面大。规模中 | 已迁移 |
| `89b4612a5` | v4.0.63 | fix(settings): keep the current provider when saving settings (#10761) | G | 设置整份保存与失败回滚时，在写锁内保留各应用最新的当前供应商。Web 的 `merge_settings_for_save` 没有保留这些字段，页面开着时用托盘或另一个浏览器切换后再改设置，会写回旧供应商。改 `settings.rs`、`commands/settings.rs`；Web 没有 Hermes 的这个字段。建议优先。规模小 | 已迁移 |
| `866a655f7` | v4.0.63 | fix(codex): honor mid-session effort changes in converted requests and usage | A | 把 `faaabf99e` 的取值逻辑抽成共用，转 Chat / Anthropic / Gemini 前以及记用量时都用最新强度。Web 改 `providers/codex.rs`、`transform_codex_anthropic.rs`、`transform_codex_chat.rs`；`transform_codex_gemini.rs` 依赖 `2f4b9abbe`，`usage/reasoning.rs` 依赖 `ae62da59a`（用量记录这一小块随 B2 迁）。规模中 | 已迁移 |
| `bb5fa9b59` | v4.0.63 | fix(codex): parse value-taking global server flags (#10588) | C | 识别正在运行的 Codex app-server 时，跳过所有带值的全局参数并在 `--` 处停止，避免漏认进程。Web `services/provider/codex_client_catalog.rs` 只认 `-c` / `--config`，可直接迁。规模小 | 已迁移 |
| `1fe1d88c2` | v4.0.63 | feat(agy): discover Orca session slots on Linux and configured WSL homes (#10592) | F | 扫描 Linux 的 `~/.orca/agy-sessions`，以及 agy 目录指向 WSL 时该家目录下的 Orca 会话，均只读。Web `session_manager/providers/agy.rs` 还没有任何 Orca 支持，依赖 `228deac67`，两项合并迁。对 Linux / Docker 服务端有实际意义。规模小 | 已迁移 |
| `d46474021` | v4.0.63 | fix(proxy): drop converted reasoning ids before native Responses upstreams (#10615) | A | 发给第三方原生 Responses 上游前，去掉转换时自造的 `rs_resp_…` 推理项 id（只针对没有加密内容的项），避免整条请求被 400。Web 改 `proxy/forwarder.rs`、`providers/codex_compaction.rs`；后者另有 `8b57c574d`、`56ac21cf1` 在前。规模小 | 已迁移 |
| `e8049ce95` | v4.0.63 | fix(windows): escape RedirectionGuard after in-app updates so CLIs are detected (#10620) | G | 应用内更新后的重启脱离（`windows_launch_guard.rs`）不适用，Web 没有内置更新器。适用部分：环境变量从注册表兜底读取、PATH 段规范化去重、解析重解析点、补 nvm-windows v2 目录、版本探测失败记日志。改 `commands/tool_discovery.rs` 与 `misc.rs`，与 `49a032b06` 一起做。规模中 | 已迁移 |
| `72f99b742` | v4.0.63 | fix(codebuddy): clear stale site caches when switching accounts (#10654) | H | 切换 CodeBuddy 账号后删掉它 local_storage 里的环境 / 产品 / ab_test 缓存，避免国内与国际账号互切后仍连旧站点；提示改为先退出 CodeBuddy。Web 改 `services/codebuddy_account/mod.rs`、`commands/auth.rs`、`lib/query/codebuddy.ts` 与三语文案，Web 没有这段清理。规模中 | 已迁移 |
| `3b01b73f2` | v4.0.63 | fix(apps): distinguish tool discovery failures from missing installs (#10466) | G | 工具自己的安装目录读不了时显示错误和重试，不再当作未安装；共享目录读不了就跳过；批量冲突诊断失败时逐个重试。Web 改 `tool_discovery.rs` 等 6 个后端文件、`AppsPage.tsx`、`useToolManagement.ts`；`useAppDisplayOrder.ts` 来自 `d99f7413f`。建议放在 `4da6f08a5` 一组之后。规模大 | 已迁移 |
| `91d3e9538` | v4.0.63 | fix(skills): check selected skills and skip unchanged repos (#10973) | E | 只检查选中的 Skills，仓库提交没变就不下载，已下载的压缩包 30 分钟内复用。Web 需新增 `services/skill/update_fetch.rs`，改 `skill/update.rs`、`commands/skill.rs` 及 HTTP 参数、`UnifiedSkillsPanel.tsx`、`useSkills.ts`、`lib/api/skills.ts`。Web 支持 GitLab / Gitea 仓库，取提交号要一并核对。规模中 | 已迁移 |
| `599ba7fbc` | v4.0.63 | test(codex): cover 3-turn Gemini Native tool search and invocation (#11008) | R | 纯用例：在 `proxy/server.rs` 里用模拟上游覆盖 Gemini Native 工具搜索的三轮调用。Web 没有对应功能，依赖 `2f4b9abbe`、`19359f4c8`，随它们一起带入，终态含 `a70e03dc9`。规模小 | 已迁移 |
| `5c9b5ca1c` | v4.0.63 | fix(usage): show Codex persistent mode in request logs | B | 读请求日志时把 Codex 行里的强度 `disabled` 显示为 persistent，只改显示不改库。Web 改 `services/usage_stats.rs`，依赖 `ae62da59a` 的 `reasoning_effort` 列。规模小 | 已迁移 |
| `69d3fdb77` | v4.0.63 | fix(codex): say which login expired on cards that follow Codex's login | H | 没绑定账号的 Codex 官方卡登录过期时，写明是 Codex 自己的登录过期，悬停说明怎么续。Web 改 `SubscriptionQuotaFooter.tsx`、`quota/quotaRules.ts` 与三语文案；同文件另有 `83b947a24`、`71c8e1440`、`a155cc432` 在前。规模小 | 已迁移 |
| `88aab0f61` | v4.0.63 | fix(proxy): reroute aggregated-model compactions after leaving stack mode | A | 退出聚合回到普通路由后，旧会话用聚合模型名压缩被拒时，也改发给当前选中的模型；已经发到上游的不再改发。Web 改 `mode/stack.rs`、`proxy/handlers.rs`，与 `5b22d96b9` 合并迁终态。规模小 | 已迁移 |
| `0b0626ee5` | v4.0.63 | fix(usage): recover the model for MiniMax Code desktop usage | B | 桌面版 MiniMax Code 的用量没有模型名，改从对应消息的遥测字段补出模型并计价，旧的明细行回填一次。Web 改 `services/session_usage_mcode.rs`、`usage_stats.rs`；同文件另有 `212616944`、`8ef5da9a4` 在前。规模中 | 已迁移 |
| `f0da3f930` | v4.0.63 | fix(apps): count a .cmd forwarder as the install it runs | G | 只做转发的 `.cmd` 归到它指向的可执行文件，不再报成第二份安装。Web 改 `commands/tool_discovery.rs`，没有这个识别；与 `71f10f083`、`49a032b06` 同一段去重逻辑，按顺序迁。只对 Windows 服务端有效。规模小 | 已迁移 |
| `edb2bfd33` | v4.0.63 | feat(presets): add LAYSO AI as a full sponsor | C | 迁预设与图标：Claude Code、Claude Desktop、Codex、Gemini、Grok Build、OpenCode、OpenClaw、Hermes、Pi 共 9 个文件，其余应用派生。Web 没有这家；去掉赞助标记、推广文案、README 与横幅，密钥链接去掉 `?aff=ccswitch`。上游注明没用真实密钥测过。规模中 | 已迁移 |
| `2c8741340` | v4.0.63 | chore(release): v4.0.63 | — | 上游版本号与 CHANGELOG | 不适用 |
| `8bd49eb59` | v4.0.64 | docs(release): add v4.0.63 release notes | — | 上游发行说明、手册与 `src/whats-new/4.0.63.json` | 不适用 |
| `6738a51ed` | v4.0.64 | fix(database): 分批回收 SQLite 空闲页，避免启动时长时间阻塞供应商列表 (#11040) | E | 空闲页按每批 512 页回收，批次之间放开数据库连接，让列表读写能插进来。Web `database/mod.rs` 的 `incremental_vacuum_on_conn` 仍一次收完，`backup.rs` 的定期维护调用它，期间会占住连接。改这两个文件与 `tests.rs`；`7946f7e8d` 也改 `backup.rs`。规模小 | 已迁移 |
| `26cc203eb` | v4.0.64 | feat(stepcode): add Step Code CLI support (#10279) | J | 第 20 个应用，166 个文件约 1 万行：供应商、MCP、Skills、提示词、会话、用量、深链、托盘、安装升级、Step Plan 账号与额度。Web 完全没有，需整体移植并加 HTTP 路由、运行时客户端、原生托盘；深链走 `src/lib/deeplink/`。MCP / Skills 加 `enabled_stepcode` 列（上游 31→32，Web 从 29 起按合入顺序编号）。依赖 `e34b91cfc`、`4da6f08a5`、`f9cd0c736`，终态含 `819948434`。README 不适用。规模大 | 已迁移 |
| `ac35fdabc` | v4.0.64 | feat(codex): add a 500K context window preset (#11054) | C | Codex 表单在 1M 旁加 500K 勾选（窗口 500000、自动压缩 450000），两者互斥；取消勾选时一并撤掉未提交的压缩上限。Web `CodexConfigSections.tsx` 只有 1M；同文件另有 `019dfc0e9` 在前。加三语文案与用例。规模小 | 已迁移 |
| `61868129c` | v4.0.64 | feat(apps): let users disable apps they don't use | I | 应用页开关由「侧栏隐藏」变成「停用」：`managedApps` 白名单，停用后后端不读写该应用文件、不导入用量。Web 需新增 `scope.rs` 与 `set_app_managed` 接口，改 MCP / Skills / 提示词 / 会话 / 用量 / 供应商、`web_server.rs` 启动导入、`tray/collect.rs`、`App.tsx`、`AppsPage.tsx`、`WebSidebar.tsx`。整组的基础，终态到 `3ee13f8ff`。规模大 | 已迁移 |
| `e09654c6c` | v4.0.64 | feat(features): let users turn off features they don't use | I | 设置 → 通用加「功能」开关（`disabledFeatures`），关掉后入口消失、后端不为它读写文件。Web 新增 `config/features.ts`、`FeatureToggles.tsx`，扩 `scope.rs` 与 `commands/settings.rs`，改 MCP / Skills / 提示词 / 会话 / 用量 / 项目切换；侧栏是 `WebSidebar.tsx`，深链门控放前端与接口两侧。托盘面板不适用。依赖 `61868129c`。规模大 | 已迁移 |
| `200e2d12e` | v4.0.64 | feat(onboarding): let new users choose apps and features before import | I | 全新安装先选应用与功能，选完才做启动导入（`complete_initial_setup`）。Web 启动导入写在 `web_server.rs`（6 个累加式应用），需抽成可推迟的函数，等待状态放服务进程里，并考虑多个浏览器同时打开。界面被 `ed9ba3326`、`9e3c0cdf3` 重写，只迁终态。规模中 | 已迁移 |
| `1e0b2aea6` | v4.0.64 | fix(apps): don't read client files when listing a disabled app | I | 列出已停用应用的供应商时只返回库里的行，不读客户端文件、不导入。Web 改 `services/provider/mod.rs` 的 `list` / `current`；Web 的累加式列表可能走自己的接口，也要一并挡住。并入 `61868129c` 一次做。规模小 | 已迁移 |
| `f512ded92` | v4.0.64 | fix(prompts): keep hand edits when an app is enabled again | I | 重新启用应用时以磁盘上的提示词文件为准，读回启用中的那条；只有文件不存在时才从库里写。Web `services/prompt.rs` 没有 `resume_for_app`，需新增；`26cc203eb` 也重构了同文件，排在它之后更省事。并入本组。规模小 | 已迁移 |
| `ed9ba3326` | v4.0.64 | feat(onboarding): choose apps and features inside the existing tour steps | I | 把选择放进原有的「应用」「功能」两步，侧栏实时预览，按步骤 id 而不是序号定位。中间形态，保存时机后来被 `9e3c0cdf3` 改掉，只按终态迁 `OnboardingTour.tsx`、`FirstRunNoticeDialog.tsx`、`InitialSetupChoices.tsx`；预览接到 `WebSidebar.tsx`。规模中 | 已迁移 |
| `dbea42aa4` | v4.0.64 | fix(onboarding): stop the tour card from jittering between steps | I | 去掉教程卡片的位置过渡，绘制前先量目标，切页时最多隐藏 400 毫秒。Web `OnboardingTour.tsx` 是同源写法，有同样的抖动，可直接迁，也可脱离本组单独做。规模小 | 已迁移 |
| `704b6ef43` | v4.0.64 | feat(features): let users hide the auth center | I | 功能开关加「授权中心」，只隐藏侧栏入口，后端不门控；页面仍可从表单打开，有账号要重新登录时入口会回来。Web 的页面名是 `accounts`（锚点 `nav-auth`），映射要改；动 `scope.rs`、`features.ts`、`WebSidebar.tsx`、`App.tsx`。依赖 `e09654c6c`。规模小 | 已迁移 |
| `6002ea0e3` | v4.0.64 | feat(onboarding): let existing users choose apps and features in the tour | I | 新增 `setupTourSeen`，让所有老用户升级后再看一次教程并可选择；老用户按差异逐项调用 `set_app_managed` / `set_feature_enabled`。Web 新增 `lib/initialSetup.ts` 与设置字段；更新摘要、新布局弹窗不适用。要不要让 Web 老用户再弹一次需用户定。规模中 | 已迁移 |
| `6e89f6310` | v4.0.64 | feat(features): let users turn off routing and aggregation | I | 路由、聚合也可关：先改开关再让在用的应用退回直连，退不出就恢复；聚合依赖路由。Web 改 `mode/controller.rs`、`commands/proxy.rs`、`scope.rs`、`SwitchModePanel.tsx`、`ModeDialog.tsx`、`lib/query/proxy.ts`、设置里的路由分组与原生托盘菜单。涉及客户端接管，要重点回归。规模大 | 已迁移 |
| `9e3c0cdf3` | v4.0.64 | feat(onboarding): save the tour's choices once, on the last step | I | 教程保存时机的终态：全部选择在最后一步一次保存，路由 / 聚合移到连接模式那步，失败留在原步可重试，保存成功才记为看过。Web 直接按这一版写教程三件套与 `initialSetup.ts`，不必重做中间形态。规模中 | 已迁移 |
| `13e4ac42e` | v4.0.64 | style(onboarding): label found apps "Installed" and align the labels right | I | 教程里探测到的应用标「已安装」并右对齐。只改 `InitialSetupChoices.tsx` 与三语文案，并入教程终态。规模小 | 已迁移 |
| `ed90c6391` | v4.0.64 | refactor(features): describe turning routing off without naming apps | I | 关闭路由的说明改成固定一句，不再列出正在用的应用，去掉 `6e89f6310` 为此加的查询；关闭后的提示仍列出要重启的应用。按终态迁 `FeatureToggles.tsx`、`InitialSetupChoices.tsx` 与三语文案。规模小 | 已迁移 |
| `44e31ce24` | v4.0.64 | fix(onboarding): return to the providers page when the tour opens | I | 自动打开教程时也先回供应商页。Web `FirstRunNoticeDialog.tsx` 目前只在手动重看时才切回，注释写明首启不切；本组会让老用户再看一次，需改成终态，并与托盘带 `?section=` 打开页面的情况协调。规模小 | 已迁移 |
| `fc1db2db1` | v4.0.64 | fix(apps): keep an app's own setup when it is enabled later | I | 启用应用或重开 MCP 时，先认领应用里已有的同名 MCP 再同步，免得被删；没有当前供应商就导入现有配置。改 `services/mcp.rs`、`provider/live.rs`、`commands/settings.rs`。另有独立小修：Codex MCP 遇到未知类型应继续读后面的，Web `mcp/codex.rs:128` 仍直接返回，可先单独迁。规模中 | 已迁移 |
| `b12abb081` | v4.0.64 | build: optimize the main crate for size and strip unused plugin commands | — | 主 crate 改 `opt-level = "z"` 与 Tauri 插件命令裁剪。后者 Web 没有；前者属构建 profile，沿用前几轮另定的判断。可选：Web 目前是 `"s"`，照做可减小体积，但代理转换会略慢，上游也只测过 macOS | 不适用 |
| `605d1fcbe` | v4.0.64 | ci: skip the redundant python3 install and stop running WSL2 checks for lib.rs-only PRs | — | 只改上游 `ci.yml` | 不适用 |
| `c940f09cb` | v4.0.64 | refactor(ui): drop the status heartbeat timer nothing displays | R | 删掉窗口聚焦时每 3 秒改一次根元素属性的定时器。Web `lib/windowActivity.ts`、`index.css` 还有；唯一使用 `.status-heartbeat` 的 `ProxyToggle.tsx` 只剩用例引用，页面没用到，可一并清掉。聚焦监听保留。规模小 | 已迁移 |
| `42f9e7cc3` | v4.0.64 | refactor(ui): remove props, helpers and styles nothing uses | R | 删预设选择器不再读的分类标签、只有用例调用的搜索排序函数、无用样式与动画。Web 的 10 个表单、`ProviderPresetSelector.tsx`、`presetGroups.ts`、`index.css` 大多还是同样代码，按 Web 引用核对后删；`tailwind.config` 单独比对。规模小 | 已迁移 |
| `ccb3eba1c` | v4.0.64 | refactor: remove leftover backend code and unused permissions | R | Web 只剩 `backend/Cargo.toml` 里没人用的 `test-hooks` 特性可删；`proxy-flags-changed` 事件、`DeviceFlowNotStarted`、WorkBuddy 版本解析函数 Web 都没有，Tauri 权限不适用。规模小 | 已迁移 |
| `2f72d496b` | v4.0.64 | chore(icons): remove mobile, store and old tray icons | — | 只删上游 `src-tauri/icons` 下的移动端与商店图标，Web 没有这些文件 | 不适用 |
| `d1278dbf6` | v4.0.64 | fix(skills): link skills into Antigravity when symlink-only is selected | E | agy 默认仍复制 Skills，用户明确选「只用软链接」时才建链接，启动修复也不动。Web 还没有对 agy 强制复制的逻辑（`c2825a3cb`、`b82ef6082`），自动模式下会给 agy 建软链接，三项合并按终态迁 `skill/sync.rs`。手册不适用。规模小 | 已迁移 |
| `a70e03dc9` | v4.0.64 | test(codex): assert streamed tool_search_call output_item.done event (#11032) | R | 纯用例，给 `599ba7fbc` 补流式事件只完成一次的断言。随 Gemini Native 工具搜索一组带入。规模小 | 已迁移 |
| `11321e515` | v4.0.64 | fix(zcode): sync reasoning effort from usage variants (#11033) | B | 从 ZCode 的 `model_usage.variant` 读思考强度，新行直接写、旧明细行回填一次，只有回填有变化时也刷新用量页。Web 改 `services/session_usage_zcode.rs`，依赖 `ae62da59a`，同文件另有 `029a67b85` 在前。规模中 | 已迁移 |
| `a21d44c23` | v4.0.64 | fix(usage): import Grok Build 2.0 agent-host session usage (#10971) | B | 导入 Grok Build 2.0 的 `~/.grok/agent-host{,-daemon}/sessions/*/usage.json`，并避免导入、分叉、恢复或已汇总的轮次重复计数。Web `session_usage_grokbuild.rs`、`dao/usage_rollup.rs` 没有，2.0 用户的用量一直是 0。约 2000 行，重复计数是主要风险；排在 `ae62da59a` 之后。规模大 | 已迁移 |
| `fa97fce7d` | v4.0.64 | feat(deeplink): support importing Codex modelCatalog from provider links (#10990) | C | Codex 供应商链接可带 `modelCatalog.models`，校验后在确认框列出并随卡保存，默认强度取该模型自己的。Web 深链在前端：改 `src/lib/deeplink/{parser,importer,tomlLink}.ts` 与 `components/deeplink/DeepLinkImportDialog.tsx`（`importer.ts:361` 仍写死 high），用例改写。指南与手册不适用。规模中 | 已迁移 |
| `02362c868` | v4.0.64 | feat(codex-oauth): persist access tokens and serialize token refreshes (#10410) | H | ChatGPT 账号的 access token 存到本机、重启后复用，刷新逐个进行，收到 401 只刷新重试一次，并接纳 Codex 已刷新的令牌。Web 改 `codex_oauth_auth.rs`（约 700 行）、`commands/codex_oauth.rs`、`forwarder.rs`、`managed_auth.rs`、`subscription.rs`、`codex_oauth_models.rs`；令牌不得进同步内容与日志。规模大 | 已迁移 |
| `4a56cace0` | v4.0.64 | fix(proxy): make Responses priming timeout absolute (#10670) | A | 故障转移时等首个输出改用一个总截止时间，网关只发生命周期事件也会按时切换；超时设 0 仍表示不限。Web `proxy/forwarder/response_check.rs` 仍是每块重置，可直接迁。规模小 | 已迁移 |
| `ff162c8c5` | v4.0.64 | fix(release): keep signing secrets out of shell source and logs (#8134) | — | 上游发布流程的签名密钥处理，Web 发布流程没有 Tauri / Apple 签名步骤 | 不适用 |
| `8e58c0257` | v4.0.64 | ci: pin remaining third-party actions and default the CI token to read-only (#10660) | — | 只改上游工作流。Web 自己的工作流要不要固定 Action 提交、默认只读令牌可另行检查 | 不适用 |
| `17b30dcf4` | v4.0.64 | fix(database): fail closed when a pre-migration backup cannot be created (#8859) | E | 任何表结构写入前先备份，备份失败就停止升级；没有版本号的旧库也备份，过新的库先拒绝。Web `database/mod.rs` 现在先 `create_tables` 再备份，失败只记警告。上游的重试 / 不备份继续弹窗 Web 没有，需另定出口（如启动参数或环境变量）。Step Code 等要升 Schema，建议先迁本项。规模中 | 已迁移 |
| `a7dd9b940` | v4.0.64 | fix(workbuddy): remove the Command Code preset | C | Command Code 要求带会话 id，WorkBuddy 发不了，去掉该预设，已加的卡保留。Web `src/config/workbuddyChatPresets.ts` 仍有这一项，删掉并核对预设数量类用例。上游注明没有真实套餐密钥复现 400。规模小 | 已迁移 |
| `6cf5cd01e` | v4.0.64 | fix(proxy): send Command Code a session id when the client has none | A | 发往 commandcode.ai 且没有可识别的会话 id 时，补 `commandcode-session-id`，取值方式同 OpenCode，用户自设的优先。Web 改 `proxy/forwarder.rs`、`forwarder/opencode.rs`，结构与上游基本一致。规模小 | 已迁移 |
| `679410883` | v4.0.64 | fix(codex-oauth): keep managed accounts on their own workspace | H | 刷新返回的是另一个工作区时拒收，账号保留原工作区；Codex 正用同一登录访问别的工作区时，既不刷新也不写回。Web 改 `codex_config.rs`、`codex_oauth_auth.rs`、`provider/mod.rs`；建立在 `02362c868` 之上，两项一起迁。规模中 | 已迁移 |
| `6182d5519` | v4.0.64 | fix(agy): show why agy refused an in-app sign-in | D | agy 登录进程出错退出时，取最后一行 `Error:` 脱敏后显示，账号需要验证时单独提示。Web 改 `agy_account/acp_login.rs`、`useManagedAuth.ts`、`lib/api/auth.ts` 与三语文案；同文件前面还有 `869907db5`、`464326c5d`、`5a0af9f22` 等改动。脱敏规则要原样保留。规模中 | 已迁移 |
| `26adc9b8c` | v4.0.64 | feat(dsh): add the Command Code provider preset | C | 给 DeepSeek Harness 加 Command Code 预设，并放行 `promptCacheKeyMode` 兼容项（DSH 靠它发会话 id）。Web 改 `src/config/dshProviderPresets.ts` 与用例，没有这一项。规模小 | 已迁移 |
| `8e730f4de` | v4.0.64 | fix(codex): detect the Codex daemon inside WSL so it can be restarted | C | Windows 上 Codex 目录在 WSL 时，改用发行版里的 `ps` 核对守护进程，重启按钮才会出现。Web 改 `codex_client_catalog.rs`；Web 没有 `commands/tool_process.rs`，执行 WSL 命令的部分要接到现有工具命令代码里。只对 Windows 服务端有效，排在 `bb5fa9b59` 之后。规模中 | 已迁移 |
| `2db68c25c` | v4.0.64 | fix(codex): show the reset time of a started window that reads 0% used | H | Codex 额度窗口显示已用 0% 但实际已开始时，用 `reset_after_seconds` 判断并保留重置时间。Web `services/subscription.rs` 没有读这个字段，直接迁，托盘额度文字也会随之正确。规模小 | 已迁移 |
| `213427cc5` | v4.0.64 | fix(updater): remove leftover update installers from the Windows temp folder | — | 清理 Tauri 更新器留在临时目录的安装包；Web 没有内置更新器，也不发 MSI | 不适用 |
| `f34d55b77` | v4.0.64 | fix(skills): keep an app's own skill of the same name | E | 同步或卸载时只删 CC Switch 自己放的链接或内容一致的副本。Web `skill/sync.rs:442` 仍会直接删掉未勾选应用里的同名目录，`uninstall` 也对所有应用执行删除；九个 Pi 类应用已有归属检查，Codex / Claude 等没有。会删用户自己的 Skill，建议最先迁，不依赖停用功能。规模小 | 已迁移 |
| `0b3053eeb` | v4.0.64 | fix(profiles): leave turned-off features out of project snapshots | I | 切换项目保存快照时，跳过已关闭的功能，保留该项目原有的 MCP / Skills / 提示词选择。Web 改 `services/profile.rs`，依赖 `e09654c6c`，并入本组。规模小 | 已迁移 |
| `3ee13f8ff` | v4.0.64 | fix(onboarding): keep apps in use checked when they are not detected | I | 教程默认勾选也包含在路由中、有当前供应商或添加过供应商的应用（`get_apps_in_use`）。对 Web 尤其重要：Docker 里探测不到客户端，缺了它老用户一路点下去会停用在用的应用。改 `commands/settings.rs`、`InitialSetupChoices.tsx`、`lib/api/settings.ts`，必须与 `6002ea0e3` 同批。规模小 | 已迁移 |
| `819948434` | v4.0.64 | feat(apps): add Step Code download links and restore its install button (#11051) | J | 没装 Step Code 时恢复安装按钮（命令名 `step` 可能属于 Smallstep，后端报为不受管），并加桌面版下载与源码安装链接。Web 改 `AppsPage.tsx`；`InstallCommandsDialog.tsx`、`installCommands.ts` 来自 `4da6f08a5`。随 `26cc203eb` 迁终态。规模小 | 已迁移 |
| `81da150fe` | v4.0.64 | test(apps): pin the platform in the Step Code install test | J | 纯用例，固定 Step Code 安装用例的平台，随 `819948434` 带入 `tests/components/AppsPage.test.tsx`。规模小 | 已迁移 |
| `4190e2475` | v4.0.64 | chore(release): v4.0.64 | — | 上游版本号与 CHANGELOG | 不适用 |
| `a26b7be87` | 未发布 | docs(release): add v4.0.64 release notes | — | 上游发行说明与手册，在 v4.0.64 版本提交之后 | 不适用 |

## 6. 执行记录

### 2026-12-27 建立台账

- 443 个提交按时间分四段，由 4 个分身并行只读分类，汇总成第 5 节；机械核对过哈希顺序、列数、替换字符，350 项待迁移与第 3 节子批次一一对应。
- 分类只读代码，大提交主要看提交说明、文件清单和部分差异；规模与「可直接套用」是估计，迁移时以实际代码为准。

### 2026-12-28 第一波（P1、P2、P3，另提前迁入 `8e137c6bc`）

- 三个分身各在独立 worktree 完成，协调者审过改动后合到本地分支 `sync/upstream-4.0.64`，三批无冲突。
- P1：`f34d55b77` 的上游用例依赖「停用应用」，改写成 2 个 Web 用例。协调者另把 `set_current_provider` 改为经 `mutate_settings` 在写锁内读改写（同上游终态），`update_settings` 随之只剩用例使用，加 `#[cfg(test)]`。
- P2：`a2ab4f431` 去掉 Gemini Native 分支，随 `2f4b9abbe` 再迁。
- P3：走现有 HTTP 路由，补了 OpenClaw 会话的端到端用例；未迁 Web 没有的 `sessionFixtures.test.ts`。
- `8e137c6bc`：全量测试时 `workbuddyQuota.test.ts` 有 1 条失败，原因是用例里的到期日期已过、代码取的是真实当前时间，与本波改动无关；迁入该提交后通过。
- 验证（Windows）：前端 346 个文件 4021 项通过；Rust 4938 项通过、13 项忽略；`cargo check`（lib / tests / bins）零警告；类型检查、rustfmt、prettier 通过。
- 未做：Linux 检查（仅 Unix 的只读文件用例没跑）、浏览器验收、真实 Codex / OpenClaw 数据；只读打开 WAL 模式的 OpenClaw 库时，SQLite 可能生成 `-shm` / `-wal` 文件。

### 2026-12-29 第二波（A1、E1、G1）

- 三个分身各在独立 worktree 完成，合到 `sync/upstream-4.0.64` 时只有 `src/components/ui/sonner.tsx` 一处冲突（E1、G1 都让提示保留换行，留一份）。E1、G1 的分身中途因接口限流停止，由协调者审完全部改动并收尾。
- A1（22 项）：
  - `27d17b8cc` 的上游指南与 `1983b46fa` 的手册在 Web 没有对应文件，未迁；`fe60b3a3e` 的 `service_tier` 留给 B1。
- E1（17 项）：
  - `17b30dcf4`：升级前备份失败就停止启动；确认不要备份时设 `CC_SWITCH_WEB_UPGRADE_WITHOUT_BACKUP=1`。
  - MCP 导入改为先扫描、再按选中的 id 导入（`GET /api/mcp/servers/unmanaged`）；原来的整应用导入函数只剩用例使用，加 `#[cfg(test)]`。
  - 库里读不出的同名行，从 Qoder 导入时只记警告并跳过，不算失败（同 `75272b3ff` 终态）。
  - 新增 `POST /api/skills/updates`、`/api/skills/missing`、`/api/skills/missing/remove`；恢复备份的返回值改为 `{backupId, warning}`。
- G1（29 项）：
  - 开机自启设置失败时只提示一次、其余设置照常保存。
  - 上游用例按 Web 改写：设置页滚动容器用 `settings-scroll`，版本查询用 `getManagedToolVersions`，Skill 卸载参数为 `{id, skillKey}`。
- 另修第一波留下的 3 处前端格式问题。
- 验证（Windows）：前端 357 个文件 4096 项通过；Rust 5063 项通过、13 项忽略；`cargo check`（lib / tests / bins）零警告；类型检查、rustfmt、prettier 通过；三语文案各 4812 个 key 一致。
- 未做：Linux 检查（仅 Unix 的用例没跑，含数据目录 0700、WSL / 用户 shell 开终端）、浏览器验收、真实上游；`86f760a9a`、`34cfb606e` 与前端新用例没有做「修复前失败」对照。
- 待查：`active_connection_guard_follows_the_response_and_failures_replay_only_for_failover` 在 A1 的 worktree 里偶发失败过一次，合并后全量没再出现，原因未查明。

### 2026-12-29 第三波 A2（逐供应商流式覆盖与代理修正，19 项）

- `upstream_stream_mode.rs` 与上游终态一致；Claude Desktop 的「高级选项」独立成 `ClaudeDesktopAdvancedOptions.tsx`。
- `6c5f88a71`：Web 多出的「供应商单独代理」也改为由代理解析域名，与全局代理、「测试连接」一致。
- `eb04ad7d5`：`error_mapper.rs` 补齐缺的几类状态码，日志里的状态码与返回给客户端的一致，不再有兜底分支。
- `56ac21cf1`：Web 没有上游的 `codex_stack` 测试模块，用例只覆盖普通转发的两个端点，没有覆盖聚合转发。
- 发布说明要写：
  - `socks5://` 等同 `socks5h://`，目标域名交给代理解析；依赖本机 DNS 或 hosts 的用户会受影响。
  - POST 送达上游后断开，直接报错或换下一家，不再向同一家重发。
  - 请求体 JSON 格式错误返回 400（原 500）；请求日志里转换错误记 422、配置或请求错误记 400、认证错误记 401。
  - 新增「上游流式」设置；Claude Desktop 表单新增 User-Agent 与请求覆写。
  - 发往 ChatGPT 官方对话端点、64 KiB 以上的请求体用 zstd 压缩，被拒时改发原文。
- 验证（Windows）：前端 359 个文件 4110 项通过；Rust 5130 项通过、13 项忽略；`cargo check`（lib / tests / bins）零警告；类型检查、rustfmt、prettier 通过。
- 9 项修正确认过用例在修复前会失败（`17aca2bed`、`334d06ff2`、`b29d60af5`、`a6bae867c`、`56ac21cf1`、`6c5f88a71`、`335270b15`、`50ebdaba7`、`d46474021`），其余没有做这项对照。
- 未做：zstd 压缩、Command Code 与 SOCKS5 只有本机模拟用例，没有连真实上游。
- 第二波记的偶发失败用例：修复前后分别连跑 300 次、100 次都没有复现，原因仍未查明。

### 2026-12-29 第三波 C2（供应商表单、聚合档位、通用供应商，24 项）

- 表单系列（`4096ec373` 到 `6edfdddcd`）按终态一次迁：公共校验在 `forms/helpers/formIssues.ts`、`forms/hooks/useFormIssues.ts`，Pi 的模型校验在 `helpers/piModelIssues.ts`。
- 聚合档位：新路由 `PUT /api/proxy/apps/:app/aggregation-roles`，设置面板 `mode/ClaudeStackSettingsSheet.tsx`。
- Pi / Oh My Pi 改标识：`services/provider/pi_family.rs` 与 DAO `replace_provider_id`。
- 与 A2 合并：Claude Desktop 的费用倍率并入 `ClaudeDesktopAdvancedOptions.tsx`，请求覆盖的格式错误改由问题列表拦下（标红并展开，不再弹提示）；换预设时费用倍率保留，同上游。
- 与上游不同：
  - CodeBuddy / WorkBuddy 官方卡没选账号时报「请选择账号」；Copilot CLI 的卡仍显示费用倍率。
  - 模型翻页的日志只记到主机名，不带路径和参数。
  - 聚合设置保存失败时直接显示后端错误，没有上游的「部分写入」区分。
  - 通用供应商没有「复制」，相关用例不迁。
- 没有动的两处：通用供应商预设的旧默认型号留给 C4 的 `2e40ec83d`；`AddProviderDialog` 添加通用供应商时只保存、不同步，维持原样。
- 发布说明要写：
  - 表单的保存按钮不再置灰，点了一次标出所有问题；不可用的模型 ID 留在框里并标红。
  - 去掉 Claude 表单的 Tool Search 与 Artifact 开关，已存的值保留；聚合里任一成员停用 Tool Search 时整体关闭。
  - 聚合设置可分别绑定 Haiku / Sonnet / Opus / Fable；没绑定的档位改按默认供应商自己的映射，后台任务使用的模型可能因此变化。
  - Pi / Oh My Pi 的卡从客户端移除后可改标识；拉取模型列表时读完所有分页；OpenCode 空显示名写成模型 ID。
  - 全屏面板打开时列表搜索快捷键不触发；通用供应商页补回「添加」按钮，同步失败单独提示。
- 验证（Windows）：前端 363 个文件 4212 项通过；Rust 5159 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。
- 未做：没有在浏览器里看界面。

### 2026-12-29 第三波 D1（agy 账号、额度、统一 Google 会话，16 项）

- 与上游不同：
  - 能不能切换账号看 `manager.switchable()`；上游的 `UsageCache` 与 Tauri 事件不迁。
  - 七牛预设的模型按 `a7ef6eedb` 的终态写，不带已停用的 Argon。
- 留给后面：查询与切号互斥（`e8b20d36e`）、登录失败详情（`6182d5519`）、CLI 太旧时不查额度（`5a0af9f22`）属 D2；`a04a8e2a9` 属 U。
- 顺带修好一条时过时不过的用例 `frontend_save_keeps_latest_current_provider_of_every_app`：
  - 原因：设置是全进程共用的，`proxy/server.rs` 里 8 条会转发请求的用例没有隔离，取当前供应商时把别的用例写的设置清掉了。只影响用例，不影响正式运行。
  - 处理：这 8 条加 `#[serial_test::serial]` 与 `TestHome`。以后会转发请求的用例都要这样写。
  - 复测：两组放在一起跑，修复前 40 次全部失败，修复后 40 次全部通过。
- 发布说明要写：
  - 支持新版 agy（1.5.28 起）的统一 Google 会话登录；有多个订阅计划的账号提示到终端登录。
  - 额度缓存 5 分钟，手动刷新强制重查；第三方网关在用时说明为什么只能显示上次的额度；登录过期很快提示，不再弹浏览器。
  - 第三方网关在用时开官方卡的终端，不再先把登录换掉。
  - 聚合里默认那家取不到模型列表时，仍显示其他成员的模型。
  - 会话列表能看到 Orca 的 Antigravity 会话。
  - Google 官方地址的 Key 只放 `x-goog-api-key`；通用供应商入口只在 Claude / Codex / Gemini 显示。
- 需要真机验证：
  1. agy 1.5.28 及以上：添加账号、粘贴授权码，服务端不弹浏览器。
  2. 只支持 `acp --login` 的旧版、只能终端登录的更旧版各加一次账号。
  3. 有多个订阅计划的账号很快提示改用终端。
  4. 统一会话之间、统一会话与旧版之间来回切换，每次运行 agy 确认；检查 `~/.gemini/antigravity-unified-session` 与钥匙串条目 `gemini:antigravity`、`gemini:antigravity-unified`。
  5. 切换后重开 Antigravity 桌面端，账号一致。
  6. 添加中途取消，原来的登录还在。
  7. 登录过期时查额度很快提示，不弹浏览器。
  8. 快速切号并刷新额度，不串账号。
  9. 没有 agy 的 Docker、没有 D-Bus 的 Linux 打开授权中心和额度，不报 500。
- 验证（Windows）：前端 363 个文件 4267 项通过；Rust 5187 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。
- 未做：只在 Unix 上编译的代码没有编译过，留给 Docker 检查；没有在浏览器里看界面；没有用真实账号试过。

### 2026-12-29 第三波 A3（Codex 的 Gemini Native 上游、压缩改道、中途改强度，14 项）

- 新文件：`proxy/codex_preturn_reroute.rs`、`proxy/providers/transform_codex_gemini.rs`、`proxy/providers/streaming_codex_gemini.rs`。
- 与上游不同：
  - Codex 的状态库只读打开，不会改到 Codex 自己的文件。
  - Codex 表单没有 Anthropic 选项，只加 Gemini Native。
  - 供应商 Key 也认 `GEMINI_API_KEY`。
- 顺带修好：取模型途中换了地址或协议，「获取模型」按钮一直停在加载中。
- 留给 B2（依赖 `ae62da59a` 的推理强度列）：
  - `usage/logger.rs` 的 agy 诊断更新，`handlers.rs` 两处 `log_usage`，`response_processor.rs` 的 `create_usage_collector` 与 `log_usage_internal`，都要带上 `reasoning_effort`。
  - `usage/reasoning.rs` 读 `codex_configuration_update_effort`（要从 `providers/mod.rs` 导出），以及用例 `codex_mid_session_updates_override_the_starting_effort`。
- 已知限制：`services/stream_check.rs` 对 Codex 一律发 Responses 请求，Gemini Native 供应商的连通检测可能不准；上游也是这样。
- 发布说明要写：
  - Codex / Grok Build 的上游格式可选「Gemini Native（转换）」，需要走路由；导入链接也接受 `gemini_native`。支持按需加载工具。
  - 整数、布尔的 enum 参数不再被 Gemini 拒绝；会话中途换推理档位能对第三方上游生效。
  - 聚合里换模型后，旧模型压缩失败时改用新选的模型；聚合已关时报错会说明怎么恢复。
  - Gemini / Antigravity 流里的错误记为失败；只有思考就断开的回答记 502；Antigravity 的流没收到用量也留一行记录，会话导入后补齐。
- 验证（Windows）：前端 364 个文件 4278 项通过；Rust 5228 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。
- 未做：没有在浏览器里看界面；没有连真实的 Gemini 上游。

### 2026-12-29 第四波 B1（价格与计费档位，19 项）

- 新文件：`proxy/usage/codex_pricing.rs`、`proxy/usage/peak_pricing.rs`、`services/session_usage_codex/reprice.rs`；前端 `PricingMark.tsx`、`PeakPricingField.tsx`、`lib/modelInfoDev.ts`。
- Schema 不升版本：`proxy_request_logs.pricing_tier` 是可空列，每次打开库时幂等补上。
- 历史费用只在两种情况下变：
  - Codex 会话导入的 GPT-6 请求，用了 Fast / Ultrafast 或输入超过 272,000 的，下次同步时重算一次。要求原始会话文件和明细行都在、倍率是 1、金额是 0 或等于按当前价格表算出的旧估价。
  - 原来查不到价格、费用为 0 的行，补上价格后回填。
- 历史费用不变的：经路由记录的请求、改过倍率或金额的行、价格表改价之前算的行、30 天前已汇总的用量、过去的 DeepSeek 请求。
- 与上游不同：
  - 从数据源导入价格的入口只在「新增定价」页，没有列表页那个按钮。
  - 选 modelinfo.dev 时，CC BY 4.0 说明直接显示在同步面板上。
- 接口变化：新增 `GET /api/usage/modelinfo-dev`；删除 `PUT /api/usage/model-pricing/batch`；`POST /api/usage/models-dev-sync/result` 改为带数据源和价格一起提交。
- 留给 B2：`reasoning_effort` 相关列；`usage_stats.rs` 的日志查询现在是 28 列，新列接在后面。
- 每年要更新：`peak_pricing.rs` 的节假日表（现在列到 2027 年）。没列的年份只看星期几。
- 发布说明要写：
  - Codex 的 Fast、Ultrafast、长上下文按实际档位计价，请求日志和详情有标记；上面第一类历史费用会重算，通常变高。
  - 供应商高级选项新增「DeepSeek 峰谷计价」，没动过时按地址决定是否打开，只影响之后的请求。
  - 定价数据源可选 models.dev 或 modelinfo.dev；没公布的缓存价保留原值，不再写成 0。
  - 更正 Qwen、StepFun、Mistral Small 4 的内置价，手动改过的价格不动；补 Claude 5.6、GPT-6.3 Astra、Gemini Helium、Kimi K3.2 Flash 等模型的价格。
- 验证（Windows）：前端 367 个文件 4346 项通过；Rust 5269 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。
- 5 处确认过用例在去掉实现后会失败：补列、重算的金额条件、写价时核对数据源、切换数据源后丢弃旧参数、保留另一数据源的勾选。
- 未做：没有在浏览器里看界面；没有用真实的历史用量库试过重算；没有连真实的 modelinfo.dev。

### 2026-12-29 第四波 G2（应用页安装渠道，9 项）

- 前后端必须一起发布：渠道目录 `src/config/appInstallers.json` 由前端显示，后端编译时也读同一份。
- 命令只由后端生成：前端只传渠道名、计划或确认码；后端重新扫描、重新生成，整份一致才执行。
- 新增接口：
  - `POST /api/tools/installation-reports`、`installation-updates`、`install-managers`
  - `GET /api/tools/host-platform`
  - `GET` / `PUT /api/tools/preferred-installation`
  - `GET /api/dsh/desktop-status`、`GET /api/claude-desktop/official-installation`
- 与上游不同：
  - 按服务端的系统显示安装命令（`host-platform`），不看浏览器所在的系统。
  - `Info.plist` 自己解析，没有加 `plist` 依赖。
  - 升级确认码在执行前先校验。
  - 整份保存设置时不接受 CLI 首选 / 停用，只能走专用接口，那里会核对路径确实是扫描到的安装。
  - Unix 下命令里的路径，凡含 shell 特殊字符的都加引号，不只是含空格的。
- 留给后面：WorkBuddy 按版本检测和 5 条用例给 W；应用页的后续修正给 G3。
- 已知限制（与上游一致）：npm 装的命令行跑不起来时，包版本号可能不显示。
- 待用户决定：没设 `CC_SWITCH_WEB_ACCESS_KEY` 时，接口不校验来源，跨域也全部放行（`web_server.rs` 的 `CorsLayer::permissive()`）。用户打开的其他网页可能调用本机接口，包括安装、升级、卸载。这个问题在本批之前就有。
- 需要真机验证：macOS 的桌面版检测与签名核对、登录 shell 的 PATH、Homebrew 归属判断，WSL 与 Unix 的升级、卸载。
- 发布说明要写：
  - 点「安装」先选渠道，选了才执行。
  - 装了多处时可以逐处查看、升级、卸载、修复，并选 CC Switch 用哪一处，或停用某一处。
  - 只能手动更新的显示「更新说明」；可以按名称排序。
  - Scoop 装的用 `scoop update` 升级；能识别更多安装来源和自定义 npm prefix。
  - 显示 DeepSeek Harness 桌面版；服务端是 macOS 时显示官方 Claude Desktop 的版本和位置；Homebrew 装的 OpenClaw 能显示新版本。
  - 「检查更新」一并刷新桌面应用；WorkBuddy 只有配置、没装应用时也有安装入口。
- 验证（Windows）：前端 374 个文件 4499 项通过；Rust 5353 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。
- 未做：没有真的安装、升级或卸载过任何工具；Linux / macOS 只做过类型检查，没有运行；没有在浏览器里看界面；`/api/dsh/desktop-status` 与 `/api/claude-desktop/official-installation` 没有单独的访问密钥用例。

### 2026-12-29 第四波 U（官方账号独立成卡，5 项）

- 新文件：`services/provider/official_account_cards.rs`、`commands/official_cards_sync.rs`、`database/dao/providers_seed.rs`；前端 `shared/OfficialAccountManaged.tsx`、`shared/ManagedBoundAccountLine.tsx`。Schema 不升版本。
- 会动老用户的数据（启动后或打开供应商页时）：
  - 给没有卡的已存账号各加一张卡，ID 由账号算出，云同步后不重复。
  - 当前卡绑的账号已不在本机时，当前供应商改指向「本机登录」卡，没有就新建。
  - Antigravity 只有第三方卡时补一张 `agy-official`；没有当前卡、或当前卡绑的是别的账号时，改指向正在登录的账号那张。路由模式、第三方卡在用、用户选了本机登录卡时不动。
  - 已有卡的名称、备注、绑定和配置都不改，也不写客户端登录文件。
- 与上游不同：
  - 账号表读不完整时只补认得出的卡，不隐藏卡，也不动当前供应商。
  - 有未完成的写入时，刷新列表不动当前供应商。
  - 正在用的卡不隐藏；当前卡读不出来时也不替换。
  - 已有卡没排过序时，新卡也不写排序号，排在它们后面。
  - 自动建的卡不算用户供应商，不会挡住「导入现有配置」。
- 顺带修好：路由模式下保存或删除绑了账号的 Codex 卡会 panic（`block_on` 嵌套）。
- 已知限制（与上游一致）：「导入现有配置」只在列表为空时显示，自动建卡后新用户可能看不到它。
- 发布说明要写：
  - Claude、Codex、Grok Build、Antigravity、Copilot、WorkBuddy、CodeBuddy 在授权中心的每个账号自动有一张卡；添加官方账号改为去授权中心登录。
  - 官方卡绑定后不能改绑，换账号就切换到另一张卡。升级前没绑账号的 Grok Build、Antigravity、Copilot、WorkBuddy、CodeBuddy 旧卡可以绑一次。
  - 绑了账号的卡要到授权中心删账号，卡会一起删掉；登出会保留卡，但账号不在本机时隐藏，正在用的除外。
  - 在授权中心切换 Antigravity 账号会同时切到它的卡并退掉第三方网关；路由、聚合模式下要先退出。
- 需要真机验证：Windows / macOS 上 Antigravity 当前卡能否对上钥匙串里的登录；删除正在用的账号后客户端登录是否正确切回；云同步到另一台电脑后的隐藏与出现；托盘和多个标签页是否都刷新；用真实旧数据库升级一次，对比前后的卡和当前供应商。
- 验证（Windows）：前端 376 个文件 4526 项通过；Rust 5377 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。
- 合并检查时发现 G2 带来的一条用例时过时不过（`pnpm_only_claude_upgrades_via_pnpm_not_claude_update_or_npm`）：查 pnpm 版本的子进程以主目录为工作目录，别的用例换掉主目录时它起不来。已改为独占主目录；同样的并行条件下，修前 40 次败 12 次，修后 40 次全过。
- 未做：没有用真实账号、钥匙串和客户端登录试过；只在 Unix 上运行的用例只编译过；没有在浏览器里看界面。

### 2026-12-29 第五波 C3（Codex / Grok / Claude 配置写入前半，17 项）

- Schema 不升版本，没有新增接口。
- 与上游不同：
  - 启动时的 Codex 历史迁移和 live 配置归一，只搬 CC Switch 自己用过的 id；Web 原来会把任意 id 搬到 `custom`。
  - 自有 id 名单比上游多 `a6api`、`ddshub`、`e-flowcode`、`lionccapi`、`newapi`、`x_code`（Web 旧版预设用过）。
  - Codex 自带的官方模型列表在启动后和应用页升级 Codex 成功后重读，安装后不重读（上游安装后也重读）。旧版接管还没转成新模式时不动目录。
  - 读 Linux 桌面版自带 CLI 的版本时加了超时。
  - `0f72ad485`：Web 的 Grok 官方卡本来就有 config.toml 编辑器，只改注释并补 5 条用例。
- 需留意（与上游一致，按代码推断，没有专门用例）：
  - 用户自己起的 `model_provider` 切走后，那张表连同里面的 Key 仍留在 `config.toml`。
  - 卡里是用户自己的 id、而旧版一直写成 `custom` 的，升级后下次直连写入会换回用户的 id；这期间记在 `custom` 下的会话不会跟着走。
- 发布说明要写：
  - 自己起的 `model_provider` 名称和表原样保留，不再改成 `custom`。
  - Codex 每个模型可以选工具模式；声明了音频输入的模型会写进目录；自选思考档位后仍保留持续模式。
  - MiniMax、智谱不再关闭联网搜索；TeleAI、Ollama Cloud 改为关闭。
  - 登录是否过期先看令牌的到期时间；过期时沿用同一账号已缓存的官方模型列表。
  - 升级 Codex 后，第三方卡的 GPT 模型目录自动更新；重启 Codex 后切回页面，「仍在用旧配置」的提示会消失。
  - 从终端打开 Codex 0.177 不再因 `model_supports_reasoning_summaries` 直接退出。
  - Linux 上只装 ChatGPT 桌面版时，用它自带的 Codex CLI。
- 验证（Windows）：前端 376 个文件 4539 项通过；Rust 5401 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。后端 5 处、前端 1 处改回旧行为时，对应用例如期失败。
- 未做：Linux 桌面版 CLI 的代码没有在 Linux 上运行；升级成功后触发重读的那一步没有真的升级过；`e313900de` 的转发器端到端用例没迁；没有用真实 Codex 和账号试过；没有在浏览器里看界面。

### 2026-12-29 第五波 B2（推理强度列与各应用用量导入，19 项）

- `ae7cc91ee` 只迁了 Pi / Oh My Pi 部分，Step Code 部分留给 J。
- 数据库：`proxy_request_logs.reasoning_effort` 与 `session_log_sync.reasoning_effort_synced` 两列，每次打开库时幂等补上，Schema 仍是 29；导入旧备份也会补列。
- 会动老用户的数据（升级后第一次同步时）：
  - 给还在明细里的会话请求补一次思考强度，只填空值，不改代理记下的行；已汇总删除的补不了。
  - Antigravity 的历史会话重扫一次：补回 2026-10-10 前没有计数的步骤，用量会增加；删掉分叉会话重复计的明细，已进日表的重复不修正。
- 与上游不同：
  - 路由模式下，Antigravity 的代理记录和会话导入共用同一个请求 ID。汇总删除明细时，代理记的行也留去重记录，否则重扫会再计一次（上游没有处理）。
  - OpenCode 只有会话级游标时也能触发强度补录；Web 在有未完成的消息时不写文件级游标。
  - Antigravity 的诊断更新没带强度时，不清掉已有的值。
  - 供应商统计默认仍按名称 A–Z，点表头后才按所点的列排。
- 发布说明要写：
  - 请求日志和详情显示思考强度，「—」表示来源没有记录。
  - 供应商和模型统计可以点表头排序；速度、首字的说明分「路由」和「估算」两种口径。
  - Claude Code、Codex 的估算速度会扣掉首字等待，数值会变高。
  - Grok Build 2.0 的用量开始计入，导入和分叉的会话不重复计。
  - MiniMax Code 计入顾问用量，来源名为「MiniMax Code (Advisor)」；桌面版显示为 unknown 的模型会补上并补算费用。
  - Antigravity 提问里提到换模型，不再当成真的切换。
  - 系统时间曾被调快时，OpenCode 和 ZCode 能恢复同步。
- 验证（Windows）：前端 380 个文件 4579 项通过；Rust 5484 项通过、13 项忽略；类型检查、rustfmt、prettier 通过。去掉 Codex 强度补录、Antigravity 分叉识别、Grok 分叉与导入截止、MiniMax 顾问去重后，共 12 条用例如期失败。
- 未做：上游 `ProviderStatsTable` 的「removes cross-app rows after repeated switches」用例没迁；没有用各应用的真实会话数据和真实旧数据库试过；没有在浏览器里看界面。

### 2026-12-29 第五波 W（WorkBuddy 国际版，3 项；`8e137c6bc` 早已迁入）

- 设置新增 `workbuddyEdition`、`workbuddyAiConfigDir`，Schema 不升版本。新增接口 `GET /api/workbuddy/official-installation`；WorkBuddy 相关接口可带版本参数，不带就是当前选中的。
- 启动时会给没选过版本的机器固定一次版本：
  - 账号表里有国内版账号，或 `~/.workbuddy` 里有东西，就固定为国内版（上游两版都装时按界面语言选，英文老用户会被切走）。
  - 以前把数据目录指到 `.workbuddy-ai` 的归国际版，设置值移到 `workbuddyAiConfigDir`，读写的还是同一个目录。
- 与上游不同：
  - 保存设置时没带版本（升级前打开的标签页）就沿用已存的版本，所以选过之后不能再恢复成「按语言」。
  - 全量同步只刷新当前版本 `models.json` 里已有的卡，不会把另一版的卡和 Key 写过来。
  - 另一版的账号卡留在列表里并注明属于哪一版，不隐藏，也不当成账号已删除。
- 需留意（与上游一致）：两版共用供应商卡，删除一张卡会同时清掉两版 `models.json` 里的条目和 Key。
- 发布说明要写：
  - 可以选 WorkBuddy 国内版或国际版（WorkBuddy AI），国际版有自己的数据目录设置；已在用的升级后仍是国内版。
  - 换版本后，MCP、Skills 和提示词写进新版本的目录，原版本的文件保留；目标目录里手写的提示词先存进库再写。
  - 授权中心、额度和切号按版本区分，会话和用量两版都会扫描；安装弹窗只给所选版本的官网链接。
  - WorkBuddy 5.13 起登录文件换了位置，切换账号能正确生效。
- 需要真机验证：真实 WorkBuddy 两个版本的登录与切号；macOS 的应用识别与签名核对；Linux 的安装位置（按惯例推断）。
- 验证（Windows）：前端 381 个文件 4611 项通过；Rust 5525 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。撤掉老用户固定版本、保存时沿用版本、全量同步只看当前版本、「另一版的卡」判断后，共 6 条用例如期失败。
- 合并时顺手修了一条时过时不过的用例（`home_search_paths_use_native_separators`）：它前后几次读主目录，并行的用例换掉主目录时会对不上，已改为独占主目录。
- 未做：上游编辑表单账号区的用例没迁（Web 没有那个组件）；只在 macOS / Linux 编译的代码没有运行；没有在浏览器里看界面。

### 2026-12-29 第六波 C3b（Codex / Claude 配置写入后半、深链，17 项）

- 17 项都已迁移；`ec229fe02`、`574d5497e`、`6c791142c`、`35d57ce75` 按终态一起迁。Schema 不变，没有新接口；Codex 编辑器预览接口开始使用请求里的供应商 id。
- 与上游不同：
  - 新增官方卡：Web 的草稿在浏览器里已去掉生成的路由字段，照搬上游会误拒保存，另加 `base_for_new_official` 处理。
  - 深链的模型目录校验在前端（`src/lib/deeplink/codexCatalogLink.ts`），确认框和保存用同一个函数；`fableModel` 带控制字符时直接拒绝。
  - 确认框原来直接显示 config.toml 原文，现在先遮住密钥（Codex 与 Grok Build 都生效），解析不了的不显示原文。
  - 官方卡提示也对早期绑定账号、没有 `official` 分类的官方卡显示。
- 发布说明要写：
  - 保存正在用的 Codex 卡不再清掉在 Codex 里选的设置：官方卡保留模型和思考强度，第三方卡只保留思考强度。
  - 改动官方卡里自动生成的路由字段时，保存会被拒绝并列出字段（以前提示成功但丢掉改动）；官方卡可以关闭 WebSocket。
  - 升级后，在聚合模式里用过的 GPT 会话会压缩一次。
  - 路由模式使用 Opus / Sonnet 5.6 的 id；Claude Code 2.1.353 及更早不认识，会退回 32K 输出上限，建议先升级。
  - Codex 表单新增 500K 上下文窗口；导入链接支持 `fableModel` 和 Codex 模型列表。
  - Codex 装在 WSL 里时，Windows 服务端能找到它的守护进程并提供重启按钮。
  - ZCode 卡片名重启后不再被改回；omp 新安装后可以直接启用第一个供应商。
- 验证（Windows）：前端 382 个文件 4649 项通过；Rust 5554 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。撤掉后端 4 处、前端 2 处保护后，分别有 9 条、19 条用例如期失败。
- 未做：上游的真实 WSL2 用例没迁（改为校验调用参数），真实 WSL 里的查找和重启没试过；只在 Unix 编译的用例没有运行；没有在浏览器里看界面。

### 2026-12-29 第六波 H1（额度节奏、授权中心、Codex OAuth，22 项）

- 22 项都已迁移；额度节奏 6 项、Codex OAuth 的 `02362c868` 与 `679410883` 按终态一起迁。设置新增额度节奏开关、`hiddenAuthSections`、`authSectionOrder`，Schema 不变。
- 与上游不同：
  - 智谱按 `unit` 命名（`65d692999`）不在本批；`unit` 与推断的窗口不一致时不显示节奏。
  - 查额度遇到 401 用返回值带出，再刷新重试，不走 `Err`。
  - 查 Codex 额度原来误把本地账号 ID 当工作区 ID 发，已改成工作区 ID（与上游一致）。
  - 桌面侧栏、托盘 WebView 面板、火山 AFP、ZenMux 和用户手册的部分不迁；上游 `services/provider/mod.rs` 的用例改动没迁。
  - 余额查询对本机地址直连，用例不再改进程的 `NO_PROXY`。
- 发布说明要写：
  - 额度条显示用量节奏（设置里可关），有效期显示倒计时；Claude 套餐名 Max 20x 显示为 Ultra。
  - 授权中心的分组可以隐藏、拖动排序；Qoder 改用统一的账号组件。
  - 新增 88API 预设与余额查询、OpenRouter 单个 Key 的额度、Gemini CLI 停服提示。
  - Codex OAuth 的 access_token 存进本机 `codex_oauth_auth.json`，重启后不必马上刷新；旧文件可用，退回旧版不丢账号。
  - Codex OAuth 遇到 401 会刷新并重试一次；刚获取不到 1 小时的令牌被拒时不再刷新；Codex 正用同一登录访问别的工作区时，不刷新也不写回。
  - CodeBuddy 切号会清掉旧站点的缓存，跨站切换前要先退出 CodeBuddy。
  - 托盘里其他应用的 Codex OAuth 卡显示所绑账号的额度；Command Code 三类余额都为 0 时显示已用完。
- 验证（Windows）：前端 387 个文件 4748 项通过；Rust 5603 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。改坏转发层 401 重试、换工作区时拒收、刷新逐个进行、CodeBuddy 清缓存范围、托盘按账号取额度后，共 6 条用例如期失败。
- 未做：没有用真实账号和真实上游试过；只在 macOS / Linux 编译的代码没有运行；没有在浏览器里看界面。

### 2026-12-29 第六波 G3（应用页后续，19 项）

- 19 项都有结论：17 项完整迁移；`e8049ce95` 只迁目录联接解析（重启脱离是桌面更新器的，Web 没有），`3930b0d92` 不含 ZenMux 和终端启动用例。版本源、NVM 各按终态一起迁。
- 新增接口 `GET /api/opencode/desktop-status`；安装清单每个工具多一个可选的 `error`。没有新设置，Schema 不变。
- 与上游不同：
  - 新逻辑拆成独立模块：`tool_agy_update.rs`、`tool_curl_home.rs`、`tool_scoop.rs`、`tool_windows_path.rs`。
  - Antigravity CLI 升级只接受 `https://` 下载地址；只有服务器明确不能续传才从头下；还原失败时写出旧文件的位置。
  - 检测失败的提示写「重启 CC Switch 服务」。
  - 额度查询对本机地址直连，用例不再改进程的 `NO_PROXY`。
  - `c8388dd25` 附带的 Skills Clippy 修正没迁。
- 需留意（与上游一致）：Scoop 全局目录只写在它自己的 `config.json`（`GLOBAL_PATH`）里时认不出来。
- 发布说明要写：
  - 查最新版本时，主来源慢会自动用备用来源；Windows 安装失败的信息更清楚。
  - 认出 NVM for Windows 2.x 和只做转发的 `.cmd`，同一处安装不再重复列出。
  - 安装目录读不了时显示「检测失败」并可重试，不再当成未安装；诊断失败会写明是哪个工具。
  - npm 装的预发布版可以直接升到指定的预发布版；npm / pnpm 升级前检查 Node 版本；Codex 的平台包还没发布时不升级。
  - Scoop 全局安装的工具用 `-g` 升级，没有管理员权限时不执行并给出命令。
  - 安装 DeepSeek Harness 时允许原生依赖的安装脚本，npm 12 下不再装完卡住。
  - 应用页显示 OpenCode Desktop；它自带的命令行由桌面应用更新，不能在这里升级或卸载。
  - Windows 上升级 Antigravity CLI 不再受 10 分钟限制，可以续传，校验通过才替换旧文件。
  - 折叠的安装写明其中几处可升级；升级确认框更宽，长命令完整显示；「更新说明」改名「手动更新」。
- 验证（Windows）：前端 387 个文件 4768 项通过；Rust 5664 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。撤掉 6 处修复（检测失败判断、探测中不算没装、Scoop 的 `-g`、Codex 平台包检查、OpenCode 自带命令行保护、Antigravity 替换失败还原）后，共 11 条用例如期失败。
- 未做：macOS / Linux 专用代码没有编译和运行，发布前要补；没有真的安装、升级或卸载过工具；没有在浏览器里看界面。

### 2026-12-29 第七波 C4（预设与 OpenKodo 用量，29 项）

- 29 项都已迁移。没有新接口、新设置，Schema 不变。已保存的卡不改写。
- 与上游不同：
  - 不带赞助标识、推广文案和邀请参数。LAYSO AI、ModelGo、DeepRouter 和 ZCode 的 OpenModel 上游只有邀请链接，所以没写获取 Key 的链接。
  - `1127f2e4a`：ZCode 和 CodeBuddy 从 WorkBuddy 的 Chat 预设全部派生（上游只派生赞助商）；同一家同一套餐只是名字不同的不重复。没核对过上限的模型不写上限。
  - OpenKodo 用量查询对本机地址直连，用例不改 `NO_PROXY`。
- 协调者定下、用户可推翻：
  - Ollama、LM Studio、vLLM、llama.cpp 和 Cloudflare AI Gateway 留在 ZCode / CodeBuddy 列表里（后者要自己填账号 ID）。
  - CodeBuddy 有 58 家默认模型都是 `gpt-6.2-sol`，模型名就是卡的标识，同时只能加一张，再加会报已存在；换默认模型会和其他应用不一致，先保持现状。
  - ZCode 的 MiniMax、OpenAI、xAI 预设按自定义接口写入，与上游一致。
- 发布说明要写：
  - 新增预设：LAYSO AI、ModelGo、DeepRouter、OpenDesign、OpenKodo、Vercel Token Pass、MiniMax 按量付费（国内 / 国际）、Anthropic API、Gemini API；各应用支持的范围不同。ZCode 和 CodeBuddy 的预设增加到 150 条左右。
  - 多家服务商换了新地址，默认型号更新（Kimi K3.1 Pro、GLM-5.4、Gemini 4、Qwen4 Max 等），支持 1M 窗口的按 1M 写。只影响以后新增的卡。
  - OpenKodo 可查 5 小时、每周、每月已用的百分比，不显示金额。
  - OpenCode Go 的用量地址、腾讯 Token Plan 的模型列表地址、step-5 的思考强度，对已保存的卡也生效。
  - Gemini CLI 不再列出它用不了的 Chat 格式预设；直连 `api.anthropic.com` 的新卡不再关掉 auto mode 的服务端检查。
- 验证（Windows）：前端 390 个文件 4885 项通过；Rust 5667 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。撤掉腾讯地址映射、`api.anthropic.com` 例外、Gemini CLI 隐藏 Chat 预设、ZCode 去重 4 处后，共 8 条用例如期失败。
- 未做：没有用真实密钥或真实接口试过；没有在浏览器里看界面。

### 2026-12-29 第七波 D2（Antigravity 后续修正，10 项）

- 10 项都已迁移。没有新接口、新设置，Schema 不变。上游用户手册的改动没迁。
- 与上游不同：
  - `7b9dc3c5f`：「首个文件发布前出错就撤销」只对 Antigravity 生效，上游对所有应用生效。写入引擎各应用共用，要放开就另行单独做、单独测。
  - `e8b20d36e`：切号前等额度查询停下来，最多等 10 秒；停不下来就报错，不改钥匙串。
  - `82d89314f`：存过别的用量模板的官方卡仍显示「关」（上游显示「开」）；旧配置缺间隔时按 0 保存（上游按 5）。
  - `6182d5519`：文案写明要在运行 CC Switch 的机器上操作。
- 发布说明要写：
  - 官方 Antigravity 卡没配置过用量时，弹窗默认打开额度查询，但不定时查（间隔 0）。
  - 切换账号前先停下正在跑的额度查询，停不下来就报错不切。统一 Google 会话而 `agy` 太旧时不查额度，提示升级；找不到 `agy` 时提示去「应用」页安装。
  - 登录失败会显示去掉敏感内容后的原因；Google 要求先验证账号时单独提示怎么做。
  - 保存 Antigravity 卡前先补完上次没写完的操作；保存失败会恢复原来的内容，恢复也失败时明确报错。
  - 地址末尾已带版本段（如智谱的 `/v4`）时不再多拼 `/v1`。
  - 聚合模式会列出默认供应商和所有成员的模型；旧会话指定的模型对应的成员已不可用时明确报错。
  - 网关表单：换了地址、Key 或协议后，晚到的模型列表不再覆盖新的；OpenAI 协议必须填地址；重复的模型 ID 会报错。
  - 打开终端的弹窗说明每张卡单独保存权限规则。
- 验证（Windows）：前端 391 个文件 4910 项通过；Rust 5696 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。撤掉切号前先停查询、统一会话版本检查、保存前先补完、首个文件发布前出错撤销 4 处后，共 9 条用例如期失败。
- 未做：只在 macOS / Linux 编译的用例没有跑；没有用真实的 `agy`、钥匙串和 Google 登录试过；没有在浏览器里看界面。

### 2026-12-29 第八波 J（Step Code 新应用，3 项）

- 3 项都已迁移，按上游终态整体移植，另含 `ae7cc91ee` 里 Step Code 会话用量的部分。没有带入 `managedApps`、功能开关和一键重启桌面版。
- 数据库升到 v30：`mcp_servers`、`skills` 各加 `enabled_stepcode`，默认 0。上游 v30、v31 的库没有这一列，迁入时靠「按列兜底补齐」加上；上游 v32 已打开的开关保留。
- 新接口都在访问密钥和来源检查的保护范围内：`/api/stepcode/state`、`/api/stepcode/default-model`、`/api/providers/stepcode/editor/save`、`/api/auth/stepcode/{live,quota,import-current,switch-provider}`。账号表 `stepcode_accounts.json` 只存本机，不进云同步、导出和备份。
- 与上游不同：
  - 登录轮询间隔用服务端给的值，上游固定 1.5 秒。每次轮询都会请求 StepFun。
  - 编辑供应商时以打开编辑器那一刻的配置为比对基准，期间文件被别处改过就拒绝覆盖。
  - 文案里的「本机」写明是运行 CC Switch 的服务端机器。
  - 没迁 `piDefaultProviderWarning`（Web 没有这个提示）、用例 `step_skips_node_requirement_gate` 和 `step_wsl_override_resolves_distro_and_reports_unmanaged_update`。
- 合并时与 C4 的 OpenKodo 在 4 个文件里各加了相邻的行，两边都保留；前端识别 Step Plan 地址改为要求 `/step_plan` 是完整的一段，与后端一致，两侧共用的样本加了 `/step_planner`。
- 发布说明要写：
  - 新增应用 Step Code：供应商、MCP、Skills、提示词、会话、用量、Step Plan 官方账号与额度、导入链接，以及安装、升级、卸载。
  - `step` 也是 Smallstep CLI 的命令名：认不出是 Step Code 的不升级、不卸载，没装时仍给安装按钮。
  - 切换 Step Plan 账号会同时改 Step Code 的登录、默认供应商和默认模型，任一步失败都恢复原样；当前登录还没收录时拒绝切换。
  - 其他应用填了 StepFun Step Plan 地址的卡，也能查套餐额度。
- 审查时发现的旧缺口（不是本批引入）：「复制提示词到其他应用」的目标是写死的 9 个应用，后来新增的应用都不在里面；上游按可见应用列出。并入 Z 处理。
- 验证（Windows）：前端 393 个文件 4944 项通过；Rust 5758 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。同时撤掉兜底补列、外部修改时拒绝覆盖、Smallstep 判断、切换账号回滚、保留别家凭据、不覆盖用户同名 Skill 6 处后，共 9 条用例如期失败。
- 未做：没有用真实的 Step Code、StepFun 账号试过登录、切号、额度和安装升级；只在 macOS / Linux 编译的用例没有跑；没有在浏览器里看界面。

### 2026-12-30 第八波 G4（一键重启桌面版，1 项）

- `d510f7652` 已迁移。新接口：`GET /api/desktop-app/:app/status`、`POST /api/desktop-app/:app/restart`。Schema 不变。
- 只给在运行服务端的这台电脑上打开的网页用（用户决定）：对端是回环地址、访问地址是 `localhost` 或回环 IP、没有转发头、不在容器里、`Origin` / `Referer` 也是本机地址，全部满足才算。其余情况状态接口答「不支持」，前端不显示按钮；重启接口拒绝执行。
- 与上游不同：
  - 要不要提示重启，看保存前后客户端配置文件的内容有没有变；上游编辑了在用的卡就提示，改名、改备注也会。
  - 没有桌面会话时（Windows 服务、root 运行、Linux 没有图形会话）按不支持处理。Windows 只处理同一登录会话的进程，macOS 只处理当前用户的。
  - 同一应用并发重启合并成一次；浏览器断开后仍会做完。macOS 的等待时间从发出退出请求算起。
  - 打开桌面版前清掉服务端自己的环境变量（`CC_SWITCH_*`、代理、cargo / Rust 等）。
  - Linux 的 AppImage：进程的程序在 `APPDIR` 挂载目录里才算桌面版。上游只看继承来的 `APPIMAGE` 变量，会把从桌面版里打开的终端、编辑器一起结束。
  - 「重启前确认」开关只在支持时显示；采用模型目录后的提示也带重启按钮。没带上游用例 `macos_codex_bundle_requires_codex_resources_for_chatgpt_app` 和 `showScopedSuccess`。
- 原有差异，没有改：删除供应商时不先移出聚合名单；增删聚合成员没有成功提示。
- 发布说明要写：
  - 切换供应商、换模式或保存后，Codex、Claude Desktop、Antigravity 的配置变了时，成功提示里可以直接「重启应用」。要在运行 CC Switch 的电脑上用 `localhost` 或 `127.0.0.1` 打开网页才有。
  - 应用正在运行时先确认，可选「不再提示」；设置里能改回来，只对当前浏览器生效。Codex 的过期提示新增「重启 Codex 桌面版」。
  - 接口变化：新增、修改、删除供应商的返回值由 `true` 改为 `{"clientConfigChanged": true/false}`。
  - 已知限制：经 SSH 端口转发访问时分辨不出来，按钮照常显示，重启的是服务端那台电脑上的应用。
- 事故与处理：本批一个用例没有隔离 `LOCALAPPDATA`，在开发机上把测试地址和假密钥写进了真实的 Claude Desktop 配置（`Claude-3p\configLibrary`），文件随后已恢复。现在：
  - `TestHome`、`TempUserHome` 和模式控制器的 `Fixture` 把 `LOCALAPPDATA`、`APPDATA`、`XDG_CONFIG_HOME` 一起指到临时目录。
  - 用例经 `config::stage_write` 写文件时，目标在真实用户目录里就直接失败、不写。直接调 `std::fs` 的管不到。
  - 本次全量另把进程的 `LOCALAPPDATA`、`APPDATA` 指到临时目录；跑前跑后对比真实配置文件的修改时间，没有变化。
- 验证（Windows）：前端 398 个文件 4997 项通过；Rust 5805 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。合并前改坏后端 5 处、前端 2 处，分别有 9 项、4 项用例如期失败。Linux / macOS 交叉 `cargo check` 在合并前通过，之后改的 AppImage 判断和测试隔离没有再跑。
- 未做：没有真的重启过桌面版；AppImage 判断没有在 Linux 上跑过；只在 macOS / Linux 编译的用例没有跑；没有在浏览器里看界面。

### 2026-12-30 第八波 I（应用 / 功能开关与引导，17 项）

- 17 个提交按 `3ee13f8ff` 的终态一次迁入。`6002ea0e3` 只迁教程里的选择：老用户不自动弹（用户决定），不带更新摘要和新布局弹窗。Schema 不变。
- 新接口：`PUT /api/settings/apps/:app/managed`、`GET /api/settings/apps-in-use`、`PUT /api/settings/features/:feature`、`POST /api/settings/initial-setup`。设置多了 `managedApps`、`disabledFeatures`、`initialSetup`，只属本机，不随 WebDAV 同步。
- 与上游不同：
  - 停用的应用，各自的专用接口返回 409；修改、删除供应商和套用项目快照也拒绝。
  - 自动弹教程只看后端的 `initialSetup`。几个页面同时选时，先提交的算数，后提交的提示已经选过。
  - 全新安装没人打开页面时：满 10 分钟，或有脚本直接写接口，就按全部启用继续并补做导入。之后打开页面仍弹教程。
  - 重新启用应用时导入它已有的供应商，不自动导入应用里独有的 MCP 和提示词。
  - 应用开关、功能开关和初次选择放在独立任务里做完，浏览器中途断开也不会停在一半。
  - 切页时教程卡片最多等 600 毫秒（上游 400）：Web 旧页面先淡出 200 毫秒。
- 合并时修的问题：迁移 Skills 存储位置时，停用的应用没有重链，Kimi、MiniMax Code、Step Code 等覆盖前要核对归属的应用会报「拒绝覆盖」，链接都断在旧目录。现在先把指向旧位置的链接改指新位置；停用的应用只改已有的链接，不补新的。以复制方式部署的副本不受影响。
- 有意不限制：只读写自己数据库的接口、Skills 的卸载与清理、CodeBuddy 登出标记清理、重启桌面版。
- 发布说明要写：
  - 「应用」页的开关由「在侧栏显示」改为「启用」。停用后 CC Switch 不读写它的配置、不导入它的用量，已有数据和配置文件原样保留；重新启用时以磁盘上的文件为准。侧栏里最后一个应用不能停用。
  - 设置 → 通用可以关掉 MCP、Skills、提示词、插件、会话、授权中心、用量统计、路由、聚合。关路由或聚合、停用在路由里的应用时，先退回直连；退不出来就报错，开关不变。
  - 全新安装先选应用和功能，再导入已有配置。无界面部署等 10 分钟后按全部启用继续。
  - 老用户默认全部启用，不自动弹教程，可以从「重看教程」进入。以前从侧栏隐藏的应用仍只是隐藏。
  - 从桌面版迁移时会带上停用名单。
- 验证（Windows）：前端 400 个文件 5072 项通过；Rust 5859 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过。对照：后端改坏 4 处（停用后仍能切换、重新启用覆盖手改的提示词、退不出路由不恢复开关、搬家不重链），4 条用例如期失败；前端改坏 4 处，12 条如期失败；都已还原。跑前跑后对比真实配置文件的修改时间，没有变化。
- 用例改动：`a_disabled_app_is_left_alone_and_comes_back_as_it_was` 原来断言切走时把手改的 `model` 收回卡片。Web 的 Claude 直连切换本来就不回填，改为断言手改的 `theme` 留在文件里。
- 未做：没有在浏览器里走过教程；没有在 Docker 里试过全新安装；Linux / macOS 没有编译和运行。

### 2026-12-30 第八波 Z（清理与测试，10 项）

- 10 项按 Web 实际调用挑着迁，Schema 和接口不变。
  - `c50eb5b97`：换上游的小图标，`relaxcode.png` 由 1.2 MB 降到 29 KB，另有 8 张变小。
  - `7e0c4ed70`：三语各删 414 个没用到的键（5020 → 4606）。只删上游删过、Web 源码和用例里都找不到的；`claudeConfig.configLabel`、`claudeConfig.fullSettingsHint` 可能由变量拼出来，保留。
  - `ad85d850c`、`42f9e7cc3`、`c940f09cb`、`ccb3eba1c`：删没有调用的后端函数、表单参数、样式、动画、`ProxyToggle` 组件和状态心跳定时器。Web 还在用的保留。
  - `1acd9133d`：过时注释按现状改。`2cc9b262f`：`tsconfig.json` 去掉 `baseUrl`。
  - `1c2b2c4e0`：npm 前缀用例不再依赖本机装没装 npm。`1e523155c` 随应用页安装渠道已带入。
- 顺带修 Web 自有的缺口：「复制提示词到其他应用」原来写死 9 个应用，现在列出所有启用且没隐藏的应用（Claude Desktop 与 Claude Code 共用文件，不单独列）。
- 验证（Windows）：前端 399 个文件 5068 项通过；Rust 5859 项通过、0 失败、13 忽略；类型检查、rustfmt、prettier 通过；真实配置文件的修改时间没有变化。
- 至此 443 项中的 350 项待迁移全部迁完。

### 2026-12-30 Docker 检查（Linux，严格模式）

- 通过：`pnpm check`；`vite build` 零警告；vitest 399 个文件 5068 项；`cargo check --all-targets`（Linux 原生与 Windows 交叉）零警告；`cargo test` 5845 项通过、0 失败、13 忽略。
- 用的是 `scripts/docker/verify.Dockerfile` 的副本，检查项相同，只限制了并发（cargo 4 个任务、Rust 用例 8 线程、vitest 4 个 worker），因为本机内存不够。
- 检查中修的三处：
  - 首屏主文件超过 500 kB，打包有警告：接口调用代码单独成 `api-client` 分块，路由设置面板按需加载，587 kB 降到 486 kB。
  - `tool_management.rs` 引入的 `merge_path_segments_win` 只有 Windows 用得到，Linux 上报未使用：改为只在 Windows 引入。
  - `cache_cleanup_failure_reports_error_and_retry_on_same_account_recovers` 靠去掉目录写权限制造删除失败，容器里是 root，拦不住：改用同名目录占位。只改用例，产品代码不变。
- 这三处改动之后没有再跑 Windows 后端全量；Windows 部分由交叉检查覆盖编译。
- 未做：macOS 编译与运行、真实账号与真实桌面版验证。

### 2026-12-30 浏览器验收

- 用正式 Dockerfile 构建镜像，在不挂载宿主目录的临时容器里走了一遍，用完已删。
- 来源检查：
  - 本机地址、命令行请求正常；其他网页的请求和指向本机的陌生域名返回 403。
  - 开发模式（前后端不同端口、写了允许名单）页面正常打开。
  - 模拟反向代理：没设置时页面说明要设什么；写了允许名单返回 200；设了访问密钥但没带密钥返回 401。
- 全新安装：弹出教程；取消 Gemini CLI 和插件后走完，选择存对，侧栏隐藏，切换 Gemini 供应商返回 409，没有生成 `.gemini` 目录。
- 导入 Claude 配置、开始路由、打开路由设置面板正常；关掉路由功能后退回直连，地址和密钥恢复原值，`theme` 保留。
- 容器里重启桌面版：状态答「不支持」，重启接口返回 403。
- 修一处：网址没放行时，页面除了说明还会弹「检查更新失败」「同步模型定价失败」两条提示，现在不弹，并补了用例。修改在镜像构建之后，只跑了用例，没有再在浏览器里看。
- 留意：全新安装且没存过界面语言时，WorkBuddy、Qoder 的默认版本按服务进程的区域环境变量定，中文界面也可能默认国际版，可在「应用」页切换。这是 3.5.0 起 Qoder 的做法，3.8.0 没有改；3.8.0 之后改为提交初次选择时一起存下页面的界面语言，默认版本跟着它走（老用户不变）。
- 没验：真实安装升级、授权中心登录、本机的「重启应用」按钮、英文和日文界面、手机宽度。
