# 第四轮上游跟进：2026-12-03 暂停时的状态（接着做时先读这份）

台账：[web-parity-post-abf50589-2026-11.md](web-parity-post-abf50589-2026-11.md)（第 3 节批次状态、第 4 节决策记录、第 6 节执行记录）。本文件只记暂停现场，接着做完后可以删掉。替换了 12-02 那份。

## main

- 最后的提交见 `git log`，全部本地，没有推送、没有打 tag、没有升版本。12-02 白天到 12-03 凌晨合入：
  - `ca25df456` agy 文件锁 / Skill 用例 root 下跳过（Docker 检查暴露）、`d00f68de9` 台账记录
  - `cc543be1b` 批次 S2 + C3、`3f37eac04` 最低 Rust 版本 1.88 → 1.96、`16c72b0d5` 批次 G2
  - `9ca3f6839` A4、`95f6318ea` B3、`548a851c3` C4、`30bef7ae2` C5、`2f8dedda9` E3、`08f56ccff` 台账（第四波记录）
  - `e7220db45` H1、`c63ad6aa4` README 三语补插件页说明、`d7775ff02` D3，之后一个台账提交（H1、D3 记录与批次状态）
- 全量复核：到 H1（`e7220db45`）为止都通过（`cargo test --lib` 4476 / 0 失败 / 13 忽略，vitest 300 个文件 / 3295 个用例）。**D3（`d7775ff02`）的复核没跑完**：`cargo check` 三项已过，`cargo test` 进行中被叫停。续做第一步：在 main 上补跑 `bash $TEMP/ccscripts/verify.sh --frontend`。
- 台账（468 项）：已迁移约 273、部分迁移约 13、已有约 11、不适用 100、**待迁移约 67**。
- 临时分支 `wave4-base`（main + G2 的临时起点，已无用）可以删。

## 停下的三个分身（被叫停，都没提交，工作区里是半成品）

| 代号 | worktree / 分支 / 起点 | 范围 | 停在哪 |
| --- | --- | --- | --- |
| I1 | `.claude/worktrees/agent-a112d195bdb49fe40`，分支 `batch-I1`，起点 `30bef7ae2` | 新应用 WorkBuddy，I 批 10 项：`d0da1349`（主体）、`4587b5c0`、`f2420dc8`、`61bd4d42`、`acdab9c9`、`29aed904`、`035bd9f1`、`63798b89`、`4666b8f1`、`8cd8a9ae`；外加之前批次留给 WorkBuddy 的连带部分（`23b937b2` 用量扫描、`3b7a7ed9` import、`5ed28195` 会话拒删等） | 75 个文件改动（+1057 / −71）加 21 个新文件（`workbuddy_config.rs`、`commands/workbuddy_account.rs`、`services/workbuddy_account/`、`mcp/workbuddy.rs`、`session_usage_workbuddy.rs`、`session_manager/providers/workbuddy.rs`、前端账号行 / 额度页脚等）；`SCHEMA_VERSION` 已改 23 → 24；刚在接会话与杂项，没编译验证过；执行记录没写 |
| R3 | `.claude/worktrees/agent-a85ef71ba51f6afc4`，分支 `batch-R3`，起点 `e7220db45` | R 批非纯测试的 16 项：`1af6aaa6`、`3cf78371`、`5a629f3e`、`f9b40c01`、`0a9e1575`、`7a5e7135`、`5fd63379`、`4ff7c003`、`58eec601`、`8f465ebd`、`30c4bbb1`、`3493be84`、`09678477`、`2a750c3f`（PluginsPage 部分已随 H1）、`0a8feb79`、`ea420cc0`；`f9b40c01` 之后补齐 `933cba13`、`3b08b116` 两个部分迁移项 | 23 个文件（+26 / −1751）加新文件 `src/utils/codexConfigUtils.ts`：已删了一批 locale key（三语各约 116 行）、若干死导出 / lint allow、`usage/logger.rs`；**正在做 `ea420cc0` 的整段搬移**（`providerConfigUtils.ts` 第 431 行起剪到 `codexConfigUtils.ts`，调用点的 import 可能还没改完），没编译验证过；执行记录没写 |
| D4 | `.claude/worktrees/agent-a1c3a21ca70b5cb70`，分支 `batch-D4`，起点 `2365a7bcc`（D3 的提交，main 上是 `d7775ff02`） | agy 不冒充官方客户端 4 项（用户点名要迁）：`9f387c2e`（添加账号在服务端开终端跑 `agy /login`、额度读 `agy -p /usage`）、`12602ddf`、`b825b1b9`、`a34b8b71` | 刚开始，6 个后端文件（+714 / −230）：`agy_account/identity.rs`（新）、`agy_account/mod.rs`、`keychain.rs`、`tests.rs`、`services/code_assist_plan.rs`（新）、`subscription_agy.rs`；命令层、授权中心登录流程、前端都还没动；执行记录没写 |

接手办法：新开分身在同一个 worktree、同一个分支里接着做，告诉它「上一个分身做到一半被叫停，先 `git status` / `git diff HEAD` 看已有改动，逐项对照上游与派活范围核对，把剩下的做完、跑快检查、写执行记录、提交一次」。原派活说明在 12-02 会话记录（`84b4c78e-…jsonl`）的 Agent 调用里，上表写了范围。**不要用 `git stash`**。

空闲可复用的 worktree：`.claude/worktrees/agent-af39560b49f4c426a`（分支 `batch-G2`，已合入，干净）。

## 还没派的

- J（CodeBuddy，5 项）、K（ZCode，8 项）：等 I1 合入（新应用底层与 schema 版本号）后再派，schema 版本号在 I1 的 24 之后接着编。D3 的 `f4aac4c5` ZCode 部分随 K。
- R 批纯测试整理 6 项（`22015c9d`、`b4b1fb46`、`bb36087f`、`4ad2c4b1`、`148ca40a`、`f7e71011`）：最后做，不做就标不适用。
- 推迟下来要各自单独成批的大块：
  - A：`6da092fa` + `c18f4b0a`（Copilot Fusion Auto，约 4400 行，前端在 C 批表单区）、`4e10bd85`（WAL + read_cache，要连带改备份 / WebDAV）、`83a3161f`（Claude 原生转发连接池，约 1800 行）、`fcff029c`（转发去多余拷贝）。
  - C：`761b4c02`（文件锁与 panic 回滚，28 个文件）、`fca6b1bb` + `52497306`（57 个文件，含 `proxy/provider_router.rs`）、`d0e47b2d` + `49e82664`（供应商编辑弹窗结构）。
  - D：`77592e14` + `3b8e5f3f`（Grok 官方卡绑定授权中心 xAI 账号，约 2800 行；完成后补 `b4647848` 余项）、`9d464634`（自动查询额度开关，36 个文件）、`9431a6bc`（Copilot v1 迁移）。
  - E：`dbc7eb71`（GitLab）、`8cb33413`（Gitea / Forgejo）、`ef9467ad`（私有仓库按主机令牌，含 schema 迁移）、`df5069cf`（发现优化），一环扣一环，约 5400 行；令牌存储照第 4 节取舍。
- 不在台账里、用户同意本轮末尾做的：
  - `connection_guard`：Web 缺上游 `ActiveConnectionGuard`（上游 `206125b4e`），`active_connections` 从未增减，约 30 个调用点。
  - 样式类名清理：Web 组件里还有几十处没定义的上游 v8 样式类（如 `AgyOAuthSection.tsx` 的 `text-fg-2`、`text-caption`），统一换成 Web 已有的类。
- 整轮迁完后：在本地跑 CI 时一起跑 `pnpm verify:docker -- verify`（迁移期间不跑；那时提醒用户打开 Docker）。`#[cfg(unix)]` 用例、`9f1c1bb5` 的 Docker 网络场景都留到这一步实测。

## 流程与工具（12-02 定下或改过的，详见台账第 4 节）

- **开工先启动提速脚本**：`powershell -NoProfile -ExecutionPolicy Bypass -File $TEMP/ccscripts/boost-dev-procs.ps1`（后台运行）。Windows 会把后台命令行进程压到低频（普通优先级下单核慢 10–20 倍），不开时前端全量从 76 秒变 600 秒并大量超时、cargo 编译也慢很多。迁移结束停掉。
- **同时最多 3 个分身**，每批 15–20 项；分身只跑快检查（`cargo check`、相关模块的 `cargo test` 过滤、相关 vitest 文件、类型检查、格式检查），在自己分支上提交；派活说明 `$TEMP/ccparity/batch-brief.md` + `parallel-addendum.md`（验证一节已改为快检查，MSRV 已改为 1.96）。执行记录写 `$TEMP/ccparity/records/<代号>.md`。
- **协调者合并**：`git cherry-pick <分支提交>` 到 main；台账冲突用 `E:/path/python/python.exe -X utf8 -I $TEMP/ccscripts/ledger_merge.py docs-dev/web-parity-post-abf50589-2026-11.md` 按行解（用户允许），再跑 `ledger_check.py`（`bad rows: 0`）并核对行顺序与 `$TEMP/ccparity/commits.tsv` 一致；代码冲突手工合。合入后在 main 上跑 `CARGO_JOBS=6 bash $TEMP/ccscripts/verify.sh --frontend` 全量复核（复核期间不要再往 main 合东西，会改动正在编译的文件）。
- **执行记录**：分身写好的记录原样追加到台账第 6 节末尾（命令行追加，用户允许），再补协调者合并说明，更新第 3 节批次状态。
- **Docker** 迁移期间不跑；用户跑测试时会退出 Docker（WSL 虚拟机无上限会吃掉约 9 GB）。
- **MSRV 1.96**：上游 1.89+ 的 API 可以直接用。
- **磁盘**：cargo build-dir 在 `E:/path/rust/cargo-builds`，每个 worktree 一份，复用现有 4 个 worktree，不新建。
- 旧的已合入 worktree（`agent-a0329233bbdc71f4b` 等 10 个）仍没删，删前先 `cmd /c rmdir /s /q <worktree>\node_modules` 只删联接。
- 推送、打 tag、升版本都要先问用户。
