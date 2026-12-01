# 第四轮上游跟进：2026-12-02 暂停时的状态（接着做时先读这份）

台账：[web-parity-post-abf50589-2026-11.md](web-parity-post-abf50589-2026-11.md)。本文件只记暂停时的现场，接着做完后可以删掉。替换了 12-01 那份。

## main

- 已提交到 `7f07b3afc`（全部本地，没有推送）。12-01 深夜到 12-02 合入并逐批复核：S1 `117e13726`、C2 `80ea545a9`、G1 `62aca092f`、F1 `1071a5edc`，台账提交 `f0be7ffa6` / `40f248a0b` / `ef0863db1` / `7f07b3afc`。四批执行记录都已贴进第 6 节，第 3 节状态已更新，F 批完成。
- 最后一次本机复核（F1 合入后）：`cargo test --locked --lib` 4213 通过、0 失败、13 忽略；`pnpm test:unit` 283 个文件、3080 个用例全过。
- **工作区里有两处未提交的修正**（Docker Linux 严格检查暴露的，修完还没在 Docker 里验证通过）：
  1. `backend/src/session_manager/providers/agy.rs` + `backend/Cargo.toml`：F1 迁来的上游代码用了 Rust 1.89 才稳定的 `File::try_lock` / `File::lock`（还用 `#[allow(clippy::incompatible_msrv)]` 压掉了提示），MSRV 1.88 编不过。改为手写的非阻塞独占锁 `try_lock_file`（Unix `libc::flock`，Windows `LockFileEx`），删掉两处 allow；windows-sys 加 `Win32_System_IO` 特性（`Cargo.lock` 不变）。本机 Windows：`cargo check --locked --lib --tests` 无警告，`agy_delete` 两条用例通过。第二次 Docker 检查里 Linux 与 windows-gnu 的 `cargo check --all-targets` 都已通过。
  2. `backend/src/services/skill/tests.rs`：E1 加的 `migrate_storage_reports_skills_an_app_could_not_relink`（Unix 专有）靠目录 0555 造重链失败，Docker 里以 root 运行不受权限限制而失败。改为设只读后先试写一次，写得进去就跳过。**还没在 Docker 里跑过**（第三次 Docker 检查被叫停）。
- 接着做：先跑 `pnpm verify:docker -- verify`（日志写 `/tmp/ccparity/verify/docker-verify.log`），通过后把这两处修正提交为一个提交（如「修正 Linux 严格检查：agy 删除改用 MSRV 1.88 可编的文件锁，Skill 重链失败用例在 root 下跳过」），并在台账第 6 节追加一段「2026-12-02 Docker Linux 严格检查」记录（两次失败的原因、修法、最终数字）。

## 停下的两个分身（被叫停，都没提交，工作区里是半成品）

都从 `62aca092f`（G1 合入后的 main）开的新分支，复用旧 worktree（没新建）：

| 代号 | worktree / 分支 | 范围 | 停在哪 |
| --- | --- | --- | --- |
| S2 + C3 | `E:/zuolan_lib/AI_Hub/cc-switch-web/.claude/worktrees/agent-a85ef71ba51f6afc4`，分支 `batch-S2-C3` | S2（用户 12-02 同意，不对应上游）：删 `primePartner`；删不带邀请参数的注册 / 登录页 `apiKeyUrl`（alltokens.cc / alltokens.si / relaxycode / tokenfactory / aicodewith 等，退回 `websiteUrl`）；火山方舟活动页去掉 `ac=`；Kimi / Mcode / Copilot 表单无 `apiKeyUrl` 时退回 `websiteUrl`；给「非接管切换时保留官方登录」（`preserve_codex_official_auth_on_switch`）补设置页界面，并把 `c8903de7` 的提示改回上游原意。C3：`cf319bcf`、`eb8c190a`、`85eddc46`、`373c223f`、`9f6bd577`、`698b1b7f`、`646b3d57`、`9964217e`、`add1c5ab`、`7c0858df` | 约 52 个文件改动（+1237 / −213，含 4 个新文件）；分身报告 C3 各项已做完，刚开始跑全套验证；S2 各项是否齐全未知，要逐项核对；执行记录 `records/S2-C3.md` 还没写 |
| G2 | `E:/zuolan_lib/AI_Hub/cc-switch-web/.claude/worktrees/agent-af39560b49f4c426a`，分支 `batch-G2` | G 批剩余 12 项：`f670f995`、`2cbfa8c3`、`65cd7ac8`、`5d6ed73b`、`18a72b84`、`3feb336f`、`721ca8e0`、`3b7a7ed9`、`3cf5865c`、`d07f86ef`、`d7b12c67`、`51657ffa` | 约 46 个文件改动（+1197 / −212，含 8 个新文件：`ip_diagnostics.rs`、`IpDiagnostics.tsx`、`overlay-animation-guard.ts`、`backgroundTaskNotice.ts` 及用例）；停在写测试与 `useStreamCheck` 提示；执行记录 `records/G2.md` 还没写 |

接手办法：新开分身在同一个 worktree、同一个分支里接着做，告诉它「上一个分身做到一半被叫停，先 `git status` / `git diff HEAD` 看已有改动，逐项对照上游与派活范围核对，把剩下的做完、跑全套验证、写执行记录、提交一次」。原派活说明在 12-02 会话记录的 Agent 调用里，上表写了范围。两个分身都已被告知 MSRV 1.88（见下）。**不要用 `git stash`**。

## 流程与工具（这次新增或改过的）

- **最多同时 2 个分身**；新批次复用这 4 个 worktree（`agent-a85ef71ba51f6afc4`、`agent-af39560b49f4c426a`、`agent-a112d195bdb49fe40`（G1，已合入）、`agent-a1c3a21ca70b5cb70`（F1，已合入）），干净时 `git switch -c batch-<代号> <main 提交>` 开新分支，不新建 worktree。
- **git stash 栈所有 worktree 共享**，派活一律写明禁用 stash；快进与工作区重叠时退回快进到不重叠的提交，冲突由协调者合并时解决。
- **MSRV 1.88**：本机工具链更新，编得过不代表 1.88 编得过；上游常用 1.89+ 的 API（如 `File::lock` / `try_lock`）。`batch-brief.md` 验证一节已加这条，复用 `agy.rs::try_lock_file`。本机复核发现不了，每波合完要跑 Docker 严格检查。
- **磁盘**：`~/.cargo/config.toml` 设了 `build-dir = "E:/path/rust/cargo-builds/{workspace-path-hash}"`，每个 worktree 各占一份编译中间产物（曾把 E 盘挤到只剩 17G，用户自己清过，12-02 剩 176G）。少建 worktree。
- 旧的已合入 worktree（`agent-a0329233bbdc71f4b`、`a121423db0ac88428`、`a361f60cfa48da301`、`a3b92e1639712982f`、`a51738f4a625d3fed`、`a8c08db3d7ff48e36`、`a92880c5d079055d1`、`ab7113ef83a070ee6`、`aba0a2724a934a27c`、`af6b94e77d890ab7d`）还没删：它们的 `node_modules` 是真目录，里面每个包是指向主仓库 `node_modules\.pnpm` 的联接，`git worktree remove` 可能顺着联接删到主仓库依赖；要删先用 `cmd /c rmdir /s /q <worktree>\node_modules`（只删联接不进去），再 `git worktree remove`。
- 复核：`bash $TEMP/ccscripts/verify.sh [--frontend]`（vitest 数字那行已修好）；台账合并后 `ledger_check` 必须 `bad rows: 0`，再核对行数 468、顺序与 `commits.tsv` 一致。

## 用户 12-02 定下的

- S2 那几项全部按协调者推荐做（见上表）。
- C2 推迟的 `9bc68243`（Claude 热切换空值墓碑，1000+ 行）单独成批（暂定 C4）。

## 剩余

台账待迁移 161 项（S2+C3、G2 合入后约 139 项）：R 22（纯测试整理放最后）、A 15、B 17、C 27（含 `9bc68243`）、D 17、E 19、G 12、H 9、I 10、J 5、K 8。按每批 13–16 项约 10 批。推迟项：`933cba13` 等 `f9b40c01`；D 批 `9431a6bc`、`37e3eabf`、`e809b9fd`；E 批 `df5069cf` 等 GitLab / Gitea / 私有令牌；`a09a99d7`（F1 跟进，属 B 批）；迁 `fe99cae4` 时给两个透传流函数补 `connection_guard`。推送、打 tag、升版本都要先问用户。
