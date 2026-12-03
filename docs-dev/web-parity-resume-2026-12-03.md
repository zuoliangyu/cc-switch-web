# 第四轮上游跟进：2026-12-03 晚暂停时的状态（接着做时先读这份）

台账：[web-parity-post-abf50589-2026-11.md](web-parity-post-abf50589-2026-11.md)（第 3 节批次状态、第 4 节决策记录、第 6 节执行记录）。本文件只记暂停现场，接着做完后可以删掉。替换了 12-03 凌晨那份。

## main

- 全部本地，没有推送、没有打 tag、没有升版本。12-03 白天到晚上合入（按顺序）：
  - `17d241e49` 补记 D3 复核数字
  - `32cde0d05` D4（agy 不冒充官方客户端）、`719ac38cb` R3（结构重构）、`0f4c13d2c` I1（WorkBuddy，Schema 24）+ `9be454d6c` I1 合入修正
  - `9e12cce6a` R4（转发 / ProxyConfig / 余额套餐收口）、`6efa77c13` D5（Copilot v1 迁移、Grok 绑 xAI、自动查询额度开关）、`2d1e77dbb` 台账
  - `f9e64697d` C6（文件锁与 panic 回滚、Grok 写库路径换登录）、`ccb85c0e2` 台账
  - `268fd69e3` C7（编辑弹窗、官方卡配置额度入口统一）、`b126d8a74` A5（连接池、ActiveConnectionGuard、三个旧转发缺口）
  - `1983e153e` J（CodeBuddy，Schema 25）+ `c8f131887` J 合入修正（两条用例），之后一个台账提交（C7 / A5 / J 记录、第 3 / 4 节）
- 全量复核：到 `b126d8a74`（C7 + A5）为止通过（`cargo test --lib` 4626 / 0 失败 / 13 忽略，vitest 311 个文件 / 3486 个用例）。J 合入后 `cargo test` 4690 / 0 / 13 通过、vitest 2 条失败，已修（`c8f131887`），**修正后的全量复核被叫停没跑完**。续做第一步：在 main 上补跑 `CARGO_JOBS=8 bash $TEMP/ccscripts/verify.sh --frontend`，通过后在台账第 6 节最后一段补数字。
- 已知不稳定用例：`tests/components/UnifiedSkillsPanel.test.tsx` 的「filters to Skills with updates from the status filter and updates them after confirming」单独跑约一半卡到 5 秒超时（放宽超时约 1 秒通过，不是负载问题），根因未查，交 J2。复核时若只挂这一条，单独重跑这个文件确认。
- 台账（468 项）：已迁移 315、部分迁移 15、已有 11、不适用 101、**待迁移 26**。
- Schema：main 上 `SCHEMA_VERSION` = 25（I1 = 24 WorkBuddy、J = 25 CodeBuddy）；K（ZCode）用 26，E 批（GitLab 等）接 27。

## 停下的三个分身（被叫停，都没提交，工作区里是半成品）

| 代号 | worktree / 分支 / 起点 | 范围 | 停在哪 |
| --- | --- | --- | --- |
| K | `.claude/worktrees/agent-a112d195bdb49fe40`，分支 `batch-K`，起点 `1983e153e` | ZCode 8 项：`d26be6ec`（主体）、`0185d0f8`、`cc212734`、`04140e06`、`dc427aff`、`18b2bfae`、`61fcc543`、`0747c615`，外加台账里写着 ZCode 部分随 K 的连带行（如 D3 的 `f4aac4c5`）；Schema 25 → 26 | 14 个文件改动（+445 / −29）加 12 个新文件；刚在改 `services/provider/mod.rs`；没编译验证过；执行记录没写 |
| C8 | `.claude/worktrees/agent-a1c3a21ca70b5cb70`，分支 `batch-C8`，起点 `1983e153e` | `fca6b1bb` + `52497306`（DAO 可读 / 不可读分流，从 `%TEMP%\ccparity\c6\fca6b1bb-dao-wip.diff` 起步）+ 用户定的「没绑号官方卡默认不查官方额度」（改 `ProviderCard.tsx` 的 `officialSubscriptionEnabled` 与 `UsageScriptModal.tsx` 初始开关，在 `3b8e5f3f` 行末追加「C8：…」） | 38 个文件改动（+1000 / −277）；正在逐个改非测试的 `get_all_providers` 调用方；没编译验证过；执行记录没写。**不能留半截**：只换 DAO 不改调用方会让坏行把列表变成报错，做不完就整项撤回 |
| A6 | `.claude/worktrees/agent-a85ef71ba51f6afc4`，分支 `batch-A6`，起点 `b126d8a74` | `6da092fa` + `c18f4b0a`（Copilot Fusion Auto）、`4e10bd85`（主库 WAL + `read_cache`，要一并处理备份 / WebDAV），外加用户定的「代理总请求数 / 失败数按客户端请求计」（上游基线前 `f2ae9823c` 与 `c26e6ec3c` 的计数部分，不在第 5 节，做法写进记录） | 20 个文件改动（+2006 / −150）加 2 个新文件；在改 `response_processor` 里的旧函数名调用；没编译验证过；执行记录没写 |

接手办法：新开分身在同一个 worktree、同一个分支里接着做，告诉它「上一个分身做到一半被叫停，先 `git status` / `git diff HEAD` 看已有改动，逐项对照上游与派活范围核对，把剩下的做完、跑快检查、写执行记录、提交一次」。原派活说明在 12-03 会话记录（`92705663-…jsonl`）的 Agent 调用里，上表写了范围。**不要用 `git stash`**。

## 还没派的

- **J2**（J 的余项 + 收尾）：CodeBuddy 深链（`linkRules` / `parser` / `importer`）与上游几处前端用例（`ProviderPresetSelector`、`UsageScriptModal`、`modelMetadataFill`、`providerPresentation`、`managedAccountUsage`、Skills）；`f2420dc8` 余项（`AgyOAuthSection` 换通用键 `authCenter.inUseBy` / `switchAppTo`、删三语旧键）；`7fe93085` 用例改回 WorkBuddy 写法；WorkBuddy / CodeBuddy 额度 hook 接 `quotaPolicy` 门控与「全部刷新」强制跳缓存（`9d464634` 余项，WorkBuddy 的 `markWorkBuddyQuotaForceRefresh`）；J 新加的文件锁换成 C6 的 `sync_utils::lock_file_operation`；应用页给 CodeBuddy 加接入状态行（用户定，照 WorkBuddy，后端 `/api/codebuddy/config-status` 已有）；查 `UnifiedSkillsPanel` 不稳定用例的根因。
- **E4**（GitLab `dbc7eb71`、Gitea / Forgejo `8cb33413`、私有仓库按主机令牌 `ef9467ad`、发现优化 `df5069cf`，约 5400 行，一环扣一环）：Schema 接在 K 之后（27），等 K 合入再派；令牌存储照第 4 节取舍。
- **R 组收尾**：`1af6aaa6`（预设共享模型表，等 K 合入，新应用预设都在了再做）、`5a629f3e`（MSW 未处理请求让测试失败：先由协调者在 main 上临时记录缺 handler 的请求跑一次全量统计，再定补 handler 还是推迟）、`30c4bbb1`（`createTestQueryClient`，39 处）与纯测试整理 6 项（`22015c9d`、`b4b1fb46`、`bb36087f`、`4ad2c4b1`、`148ca40a`、`f7e71011`）——有时间再做，不做就标不适用。
- **部分迁移里待补的**：`77592e14` / `3b8e5f3f`（Grok 官方卡：上游 4 条集成用例、`ProviderCard.grokAccount.test.tsx` 272 行等没收，`ClaudeOfficialSection` 改用共享 `ManagedAccountSelect` 的纯重构没做）。
- **样式类名清理**（不在台账，用户同意本轮末尾做）：Web 组件里几十处没定义的上游 v8 样式类（如 `AgyOAuthSection.tsx` 的 `text-fg-2`、`text-caption`），统一换成 Web 已有的类。
- 整轮迁完后：在本地跑 CI 时一起跑 `pnpm verify:docker -- verify`（迁移期间不跑；那时提醒用户打开 Docker）。`#[cfg(unix)]` 用例、`9f1c1bb5` 的 Docker 网络场景、A6 的 WAL 在 Docker 数据卷下的表现都留到这一步实测。

## 待用户拿主意的（暂无）

12-03 提出的问题用户都已答复，记在台账第 4 节「2026-12-03 用户定下」。

## 流程与工具（与 12-02 / 12-03 相同，详见台账第 4 节）

- **开工先启动提速脚本**：`powershell -NoProfile -ExecutionPolicy Bypass -File $TEMP/ccscripts/boost-dev-procs.ps1`（后台运行，迁移结束停掉；12-03 晚已停）。
- **同时最多 3 个分身**；分身只跑快检查，在自己分支上提交；派活说明 `$TEMP/ccparity/batch-brief.md` + `parallel-addendum.md`，执行记录写 `$TEMP/ccparity/records/<代号>.md`。worktree 里 `pnpm` 脚本可能跑不起来，用 `npx tsc --noEmit`；`npx vitest run` 要带 `--exclude '.claude/**'`（否则会跑进各 worktree 的旧用例）。
- **协调者合并**：`git cherry-pick <分支提交>`；台账冲突用 `E:/path/python/python.exe -X utf8 -I $TEMP/ccscripts/ledger_merge.py docs-dev/web-parity-post-abf50589-2026-11.md` 按行解，两边都改的行手工取舍（通常取后合入批次的完整说明），再跑 `ledger_check.py`（`bad rows: 0`）并核对行顺序与 `$TEMP/ccparity/commits.tsv` 一致；代码冲突手工合，合完先跑 `pnpm typecheck` 与 `cargo check`。新应用分支起点早于别的批次时，常见遗漏：`appSpecs.ts` 的新能力字段、授权中心卡片的 `helpSide`、渲染授权中心的旧用例里新卡片的桩、Skills 导入载荷期望。
- **复核**：合入后在 main 上跑 `CARGO_JOBS=8 bash $TEMP/ccscripts/verify.sh --frontend`，复核期间不往 main 合东西。
- **执行记录**：原样追加到台账第 6 节末尾（命令行追加，用户允许），先把记录里字面写出的替换字符改成「U+FFFD」；协调者说明先用 Write 写进临时文件再 `cat` 追加——**不要用 `printf` 写含反斜杠的路径**（12-03 `\f` 被当成换页符写坏过一次）。
- **Docker** 迁移期间不跑；**MSRV 1.96**；cargo build-dir 在 `E:/path/rust/cargo-builds`，复用现有 worktree，不新建。
- 旧的已合入 worktree（`agent-a0329233bbdc71f4b` 等 10 个，以及空闲的 `agent-af39560b49f4c426a`）仍没删，删前先 `cmd /c rmdir /s /q <worktree>\node_modules` 只删联接。
- 推送、打 tag、升版本都要先问用户。
