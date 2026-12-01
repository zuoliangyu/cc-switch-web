# 第四轮上游跟进：2026-11-30 暂停时的状态（明天接着做用）

台账：[web-parity-post-abf50589-2026-11.md](web-parity-post-abf50589-2026-11.md)。本文件只记暂停时的现场，接着做完后可以删掉。

## main

- 停在 `612cde0fe`，全部是本地提交，没有推送。
- 已合入：台账、R1、R2a、R2c、R2a-2、R2d、R2e、R2e-2、R2b-1、R2b-2、B1、A1、D1。
- 最后一次复核（A1 + D1 合入后）：后端 `cargo test --locked --lib` 3981 项通过、0 失败，编译检查无警告；前端 Vitest 被暂停时的停止操作中断（日志最后是「Worker exited unexpectedly」，没有结果汇总行），**明天第一件事是重跑前端复核**：`bash $TEMP/ccscripts/verify.sh --frontend`。
- 台账第 6 节还没贴 A1、D1 的执行记录：在 `%TEMP%\ccparity\records\A1.md`、`D1.md`，复核通过后用编辑工具贴进第 6 节末尾，并更新第 3 节 A、D 行的状态。

## 2026-12-01 进展

- 前端复核已重跑：`pnpm typecheck` 通过，Vitest 275 个文件、2959 个用例全部通过。
- A1、D1 执行记录已贴进台账第 6 节，第 3 节 A、D 行已更新（`0983e07d3`）。
- 已派新分身接手 B2 / A2 / D2 半成品：各自 stash → 快进到 `0983e07d3` → stash pop，再逐项核对、做完、在 worktree 分支提交；执行记录写 `%TEMP%\ccparity\records\{B2,A2,D2}.md`。三批原派活说明可从上一次会话记录（`9cab19db-…jsonl`）里的 Agent 调用找到。

## 停下的三个并行批次（都没提交，工作区里是半成品）

worktree 都在主仓库下的 `.claude/worktrees/` 里（下表原先写成 `~/.claude-23dbb85f/worktrees/`，有误）。

| 批次 | worktree | 起点 | 做到哪 |
| --- | --- | --- | --- |
| B2 用量 / 价格（13 项） | `.claude/worktrees/agent-a92880c5d079055d1` | `6d1acbb44` | 17 个文件有改动，正在给 `log_usage_internal` 的测试调用补 `Decimal::ONE`（`b044f4b0` 参考成本倍率） |
| A2 代理（13 项） | `.claude/worktrees/agent-aba0a2724a934a27c` | `ec62ea333` | 14 个文件有改动，正在做 `f7002d1e` + `aa11bfc2` |
| D2 账号（11 项） | `.claude/worktrees/agent-a51738f4a625d3fed` | `ec62ea333` | 17 个文件有改动，正在给 `windows-sys` 加 Windows 凭据特性（`a6f0101b`） |

这三个分身的上下文已随会话结束，接着做有两种办法：

- **新开分身接手半成品**：在同一个 worktree 里告诉它「上一个分身做到一半被停下，先 `git status` / `git diff` 看已有改动，再按台账逐项核对，把剩下的做完」。省时间，但要先核对半成品。
- **丢掉半成品重做**：`git -C <worktree> checkout -- . && git -C <worktree> clean -fd`（只清这个 worktree），再按原范围派新分身。稳妥，但前面的时间白费。

已合入的三个 worktree（`agent-a121423db0ac88428`、`agent-a361f60cfa48da301`、`agent-a3b92e1639712982f`）可以删掉：先删其中指向主仓库 `node_modules` 的链接，再 `git worktree remove`。

## 接着做的流程

- 分身说明：`%TEMP%\ccparity\batch-brief.md`（通用规则）+ `parallel-addendum.md`（并行规则，开工前快进到给定 main 哈希）。
- 复核脚本：`%TEMP%\ccscripts\verify.sh`（失败或警告即停）；台账列数检查：`%TEMP%\ccscripts\ledger_check.py`；处置统计：`%TEMP%\ccscripts\stat.py`。
- 合并：在 main 上 `git cherry-pick <分身提交>`，台账冲突多半是相邻行，用编辑工具保留两边各自的那一行，再跑 `ledger_check.py` 确认 468 行都是 6 列。
- 编译并发：三个分身各 `-j 4`，主仓库复核 `-j 12`（内存吃紧时用 `CARGO_JOBS=6`）。

## 待查与遗留

- 全量并行跑后端测试时偶发失败过：`codex_paused_official_login_writes_a_login_free_custom_table`（单独跑都通过，怀疑某些用例改了进程级全局状态）。
- 旧缺口：上游 `650905af`（2026-07，Responses 2xx 失败信封与流首预检）Web 没迁过，`4151bc33` 因此只迁了一部分。
- 发版前要在 Docker Linux 里跑一次检查（`pnpm verify:docker -- verify`），本轮有不少只在 Linux / macOS 编译的代码在 Windows 本机编不到。
- 纯测试整理（R 批约 15 项）放到最后，不做就标不适用。
