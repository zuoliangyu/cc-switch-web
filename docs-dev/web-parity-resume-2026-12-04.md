# 第四轮上游跟进：2026-12-04 晚暂停时的状态（接着做时先读这份）

台账：[web-parity-post-abf50589-2026-11.md](web-parity-post-abf50589-2026-11.md)（第 3 节批次状态、第 4 节决策记录、第 6 节执行记录）。本文件只记暂停现场，接着做完后可以删掉。替换了 12-03 晚那份。

## main

- 全部本地，没有推送、没有打 tag、没有升版本。12-04 合入（按顺序）：
  - `b38d8ecfc` 补记 J 合入修正后的全量复核（通过）
  - `39fe90c80` C8（供应商 / MCP 坏行可读分流、没绑号官方卡默认不查额度）、`9cdbc326c` 台账（发版说明事项）、`0b705cff6` A6（Copilot Fusion Auto、代理计数按客户端请求计；WAL 推迟）、`87ed2cb3f` 台账
  - `9d3373ebf` K（ZCode，Schema 26，含合入修正）、`089f76ee4` ZCode 启动自动导入、`70798435f` 台账
  - `928969bcf` 六个累加式应用启动自动导入、`60b0be03b` D6（Grok 官方卡余项）、`b07b4e436` 台账（`f29d0804` 改判），之后一个台账提交（D6 记录与本文件）
- 全量复核：C8 + A6 合入后通过（`cargo test --lib` 4750 / 0 / 13，vitest 316 / 3535）；K 合入后通过（`9d3373ebf`：4800 / 0 / 13，vitest 318 / 3549）。**之后的 `089f76ee4`、`928969bcf`、`60b0be03b` 只跑了快检查，全量复核没跑**。续做第一步：在 main 上跑 `CARGO_JOBS=8 bash $TEMP/ccscripts/verify.sh --frontend`，通过后在台账第 6 节最后一段补数字。
- 已知不稳定用例：`tests/components/UnifiedSkillsPanel.test.tsx` 的「filters to Skills with updates from the status filter and updates them after confirming」偶发 5 秒超时，J2 在查（见下）。复核时若只挂这一条，单独重跑这个文件确认。
- 台账（468 项）：已迁移 327、部分迁移 12、已有 11、不适用 99、**待迁移 15**（E4 的 4 项、A7 的 `4e10bd85`、D7 的 `f29d0804`、R 收尾 9 项）。
- Schema：main 上 `SCHEMA_VERSION` = 26（K = ZCode）；E4 用 27。

## 停下的三个分身（被叫停，都没提交，工作区里是半成品）

| 代号 | worktree / 分支 / 起点 | 范围 | 停在哪 |
| --- | --- | --- | --- |
| J2 | `.claude/worktrees/agent-a1c3a21ca70b5cb70`，分支 `batch-J2`，起点 `87ed2cb3f` | CodeBuddy 深链（含 MCP 深链 `apps=codebuddy`）与上游几处前端用例（`e6fd4acc` 余项）；`AgyOAuthSection` 换通用键（`f2420dc8` 余项）；`UsageDashboard` 用例改回 WorkBuddy / CodeBuddy（`7fe93085`）；WorkBuddy / CodeBuddy 额度接 `quotaPolicy` 门控与全部刷新跳缓存（`9d464634` 余项）；J 的文件锁换 `sync_utils::lock_file_operation`；应用页 CodeBuddy 接入状态行；查 `UnifiedSkillsPanel` 不稳定用例 | 29 个文件改动（+657 / −48）；**快检查已过**（分身最后一句「前端检查通过，接着改台账行」），剩台账第 5 节行、执行记录 `records/J2.md`、提交。不稳定用例查到哪不清楚，接手时核对 |
| E4 | `.claude/worktrees/agent-a112d195bdb49fe40`，分支 `batch-E4`，起点 `70798435f` | GitLab `dbc7eb71`、Gitea / Forgejo `8cb33413`、私有仓库按主机令牌 `ef9467ad`、发现优化 `df5069cf`；Schema 26 → 27（`migrate_v26_to_v27`，`skill_repos.host` / `skills.repo_host`）；令牌存储照第 4 节 E3 取舍 | 13 个文件改动（+2067 / −150）加新文件 `services/skill_repo_tokens.rs`；后端为主，刚要改 schema；没编译验证过；前端没动；执行记录没写 |
| A7 | `.claude/worktrees/agent-a85ef71ba51f6afc4`，分支 `batch-A7`，起点 `60b0be03b` | `4e10bd85`：主库 WAL + `replace_from_staging` + 新 `database/read_cache.rs`（供应商、代理配置、设置、故障转移），接 handler_context / provider_router / usage logger，写操作失效缓存（含整库替换、ZCode 写路径、启动自动导入） | 14 个文件改动（+454 / −78）加新文件 `database/read_cache.rs`；在改 `handlers.rs` 与 `response_processor.rs` 的 `log_usage`；没编译验证过；执行记录没写。**不能留半截**：做不完就整项推迟、进度存 diff 到 `%TEMP%\ccparity\a7\` 再撤掉 |

接手办法：新开分身在同一个 worktree、同一个分支里接着做，告诉它「上一个分身做到一半被叫停，先 `git status` / `git diff HEAD` 看已有改动，逐项对照上游与派活范围核对，把剩下的做完、跑快检查、写执行记录、提交一次」。原派活说明在 12-04 会话记录（`92705663-…jsonl`）的 Agent 调用里，12-04 接手 K / C8 / A6 用的说明存在 `%TEMP%\ccparity\prompts1204\`（可用同一脚本再从会话记录提取 J2 / E4 / A7 的）。**不要用 `git stash`**。

合并注意：J2 起点早于 K、D6，深链（K 加了 zcode）、`UnifiedSkillsPanel` / `UsageScriptModal` 用例（K、D6 都改过）会冲突，两边都留；E4 与 A7 都改 `database/mod.rs`、`dao/skills.rs`，先合的那批之后另一批要手工合。

## 还没派的

- **D7**（`f29d0804`，用户 12-04 定下照上游迁）：`ProviderCard` 里各应用托管账号查询拆进 `ProviderCardAccountLines.tsx`、抽 `lib/query/managedAuth.ts`、`ManagedAccountSelect` 小改、`subscription.ts`，绑号 Grok 卡额度关着时登录状态每 15 秒重查；用例 `ProviderCard.cacheIsolation`、`grokAccount` / `xaiAccount` 增补。Web 已有的 `CodebuddyOfficialAccountLine.tsx` 等按上游并入。等 J2 合入后派（J2 也动 ProviderCard 周边）。
- **R 组收尾**：`1af6aaa6`（预设共享模型表，K 已合入、可以做了）、`5a629f3e`（MSW 未处理请求让测试失败：先由协调者在 main 上临时记录缺 handler 的请求跑一次全量统计，再定补 handler 还是推迟）、`30c4bbb1`（`createTestQueryClient`，39 处）与纯测试整理 6 项（`22015c9d`、`b4b1fb46`、`bb36087f`、`4ad2c4b1`、`148ca40a`、`f7e71011`）——有时间再做，不做就标不适用。
- **部分迁移的其余 9 项**（`7dec90e9`、`cfe78474`、`a9f9b80f`、`906189c3`、`bc824204`、`048466e9`、`eaa1fffa`、`3b7a7ed9`、`a02c3a16`）：大多是有意的 Web 差异或结构重构只迁行为，收尾时逐条复核说明是否仍成立。
- **样式类名清理**（不在台账，用户同意本轮末尾做）：Web 组件里几十处没定义的上游 v8 样式类（如 `text-fg-2`、`text-caption`），统一换成 Web 已有的类。
- **发版**：CHANGELOG「升级注意」要提「代理总请求数改按客户端请求计，数字会比以前少」（第 4 节 12-04）；也可提累加式应用启动时自动导入。
- 整轮迁完后：在本地跑 CI 时一起跑 `pnpm verify:docker -- verify`（迁移期间不跑；那时提醒用户打开 Docker）。`#[cfg(unix)]` 用例、`9f1c1bb5` 的 Docker 网络场景、E4 的 Linux 令牌文件、A7 的 WAL 在 Docker 数据卷下的表现都留到这一步实测。

## 待用户拿主意的（暂无）

12-04 提出的问题用户都已答复，记在台账第 4 节「2026-12-04 用户定下」（发版说明提计数口径；六个累加式应用启动自动导入）与 `f29d0804` 行。

## 流程与工具（与 12-03 相同，详见台账第 4 节）

- **开工先启动提速脚本**：`powershell -NoProfile -ExecutionPolicy Bypass -File $TEMP/ccscripts/boost-dev-procs.ps1`（后台运行，迁移结束停掉；12-04 晚已停）。
- **同时最多 3 个分身**；分身只跑快检查，在自己分支上提交；派活说明 `$TEMP/ccparity/batch-brief.md` + `parallel-addendum.md`，执行记录写 `$TEMP/ccparity/records/<代号>.md`。worktree 里 `pnpm` 脚本可能跑不起来，用 `npx tsc --noEmit`；`npx vitest run` 要带 `--exclude '.claude/**'`。
- **协调者合并**：`git cherry-pick <分支提交>`；台账冲突用 `E:/path/python/python.exe -X utf8 -I $TEMP/ccscripts/ledger_merge.py docs-dev/web-parity-post-abf50589-2026-11.md` 按行解，再跑 `ledger_check.py`（`bad rows: 0`）；代码冲突手工合，合完先跑 `pnpm typecheck` 与 `cargo check`。分支起点早于别的批次时常见遗漏：新应用的穷尽 match（如 C8 的 `mcp_flag_column`）、被别的批次收窄可见性的 DAO 接口（如 `get_all_mcp_servers` 已只给测试用、导入改用 `get_mcp_server_rows` / `get_provider_ids`）、`appSpecs.ts` 新能力字段、授权中心卡片桩、Skills 导入载荷期望。
- **复核**：合入后在 main 上跑 `CARGO_JOBS=8 bash $TEMP/ccscripts/verify.sh --frontend`，复核期间不往 main 合东西。
- **执行记录**：原样追加到台账第 6 节末尾（命令行追加，用户允许），先把记录里字面写出的替换字符改成「U+FFFD」；协调者说明先用 Write 写进临时文件再 `cat` 追加——不要用 `printf` 写含反斜杠的路径。
- 分身工作期间安全审查器偶尔不可用；遇到时合入前核对分支提交的文件范围与汇报一致。
- **Docker** 迁移期间不跑；**MSRV 1.96**；cargo build-dir 在 `E:/path/rust/cargo-builds`，复用现有 worktree，不新建。
- 旧的已合入 worktree（`agent-a0329233bbdc71f4b` 等 10 个，以及空闲的 `agent-af39560b49f4c426a`）仍没删，删前先 `cmd /c rmdir /s /q <worktree>\node_modules` 只删联接。
- 推送、打 tag、升版本都要先问用户。
