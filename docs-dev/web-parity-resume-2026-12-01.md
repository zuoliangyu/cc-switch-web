# 第四轮上游跟进：2026-12-01 暂停时的状态（接着做时先读这份）

台账：[web-parity-post-abf50589-2026-11.md](web-parity-post-abf50589-2026-11.md)。本文件只记暂停时的现场，接着做完后可以删掉。

## main

- 停在本文件所在的提交（前一个是 `876fb8c35`），全部是本地提交，没有推送。
- 2026-12-01 合入并逐批复核过：A2、B2、D2、补迁 A-650（上游 `650905af` + `4151bc33` 余项）、A3、E1、C1；另有压流时长与上游对齐（`3df36e8d0`）、`.dockerignore` 排除 `.claude` / `.codegraph`（`23e10cd5d`）。台账第 6 节都有执行记录，第 3 节状态已更新。
- 最后一次复核（C1 合入后，`cfb4eac18`）：`cargo test --locked --lib` 4142 项通过、0 失败、11 项忽略，编译检查无警告；`pnpm typecheck` 通过，Vitest 280 个文件、3037 个用例全部通过。
- Docker Linux 严格检查（`pnpm verify:docker -- verify`）最后一次在 `158f94326` 通过；之后合入的 A3、E1、C1 还没在 Linux 上跑过。
- 处置统计（第 5 节，468 行）：R 已迁移 42 / 部分 5 / 待迁移 22；A 36 / 待 15；B 24 / 部分 1 / 待 17；C 15 / 待 40；D 19 / 待 17；E 11 / 待 19；F、G、H、I、J、K 基本未开始。

## 停下的四个分身（都因 API 限流 429 中断，都没提交，工作区里是半成品）

worktree 都在 `E:/zuolan_lib/AI_Hub/cc-switch-web/.claude/worktrees/` 下，起点都是 `876fb8c35`。原派活说明在上一次会话记录（`033521dd-…jsonl`）的 Agent 调用里，下表写了范围。

| 代号 | worktree | 范围 | 停在哪 |
| --- | --- | --- | --- |
| S1 删除赞助 | `agent-a85ef71ba51f6afc4` | 用户定的：预设删 `isPartner`；`partnerPromotionKey` 只留 Gemini 的 `"google-official"` / `"packycode"`（后端 `gemini_auth.rs`、`agy_direct.rs` 与前端 `GeminiFormFields` 靠它识别，不能删）；删三语 `providerForm.partnerPromotion`；邀请 / 推广链接换官网（去 `aff`、`ref`、`invitecode`、`code`、`promo`、`utm*`、`channel`、`ch`、`source`、`from` 参数，`apiKeyUrl` 只剩注册 / 登录页就删掉退回 `websiteUrl`，`websiteUrl` 是注册页就换首页） | 42 个文件改动（删约 1780 行）；`isPartner` 与推广参数在 `src` 里已清空；停在改剩下的测试（opencode、teamorouter、tokenplus）。生成补丁的脚本在 `%TEMP%\ccsponsor\` |
| C2 Codex / Claude 配置写入（14 项） | `agent-af39560b49f4c426a` | `f6423b5d`、`f1d438e0`、`a559a0e1`、`625dff3f`、`851dac1b`、`a18d91c5`、`048466e9`、`60bb09b6`、`66817dc2`、`c8903de7`、`cf341a8a`、`9bc68243`、`058aa18c`、`5909b050` | 31 个文件改动；执行记录 `%TEMP%\ccparity\records\C2.md` 已写（已迁移 11，其余见记录）；台账 14 行已改；停在前端检查 |
| G1 应用页 / 工具 / 环境变量 / 终端（16 项） | `agent-a112d195bdb49fe40` | `6463262c`、`ce967158`、`d66a9a65`、`49e5d9a0`、`4a1da640`、`5adff00c`、`2ccbfe2b`、`d910a92d`、`37ebb8aa`、`21d083ce`、`3c49b5cd`、`889e3f94`、`6489c5d8`、`01441512`、`078ea4a8`、`c0f640cf` | 24 个文件改动；工作区里还有 5 个 `git apply --reject` 留下的 `.rej`（`commands/` 下 misc、tool_discovery/tests、tool_lifecycle_command、tool_uninstall、tool_version）要逐个核对是否已手工合入；停在 `d910a92d` 的升级用例 |
| F1 会话管理（15 项） | `agent-a1c3a21ca70b5cb70` | `c1bf062d`、`3795de7e`、`5ed28195`、`fe6acd37`、`c29332ef`、`2e2f3bbf`、`b13ee269`、`52f78ba1`、`3a7495bf`、`908a83ed`、`78d2daf7`、`92f61db1`、`3da2c3ca`、`2372b113`、`4c9e5c3b` | 只改了 4 个文件（`session_manager` 搜索与页面、台账），刚开始；停在写 `sessionsApi` 取消搜索的用例 |

接着做的办法：新开分身在同一个 worktree 里接手，告诉它「上一个分身做到一半被限流中断，先 `git status` / `git diff` 看已有改动，逐项对照上游核对，把剩下的做完」。开工时 `git stash push -u -m <代号>-wip` → `git merge --ff-only <当时的 main>` → `git stash pop`。S1 和 C2 快做完了，可以先接这两个。

**这次四个分身同时跑触发了限流，接着做时最多同时开 2 个。**

## 已合入、可以删的 worktree

`agent-a0329233bbdc71f4b`（E1）、`agent-a121423db0ac88428`、`agent-a361f60cfa48da301`、`agent-a3b92e1639712982f`、`agent-a51738f4a625d3fed`（D2）、`agent-a8c08db3d7ff48e36`（A3）、`agent-a92880c5d079055d1`（B2）、`agent-ab7113ef83a070ee6`（A-650）、`agent-aba0a2724a934a27c`（A2）、`agent-af6b94e77d890ab7d`（C1）。先删其中指向主仓库 `node_modules` 的链接，再 `git worktree remove`。

## 流程与工具

- 分身说明：`%TEMP%\ccparity\batch-brief.md`（通用规则，含已定取舍；12-01 加了删除赞助 / 邀请链接换官网）+ `parallel-addendum.md`（并行规则；12-01 加了台账 6 列要求）。
- 复核：`bash $TEMP/ccscripts/verify.sh [--frontend]`（已去掉 PATH 里的 `~/.bun/bin` 与 Codex 桌面版 bin，否则各有一条环境性失败）；内存紧时 `CARGO_JOBS=6`。
- 台账：`python -X utf8 -I $TEMP/ccscripts/ledger_check.py <台账>` 必须 `bad rows: 0`；统计：先 `grep -E '^\| \`[0-9a-f]{8}\`' <台账> > rows.md` 再 `stat.py rows.md`。
- 合并：main 上 `git cherry-pick <分身提交>`；台账第 5 节常在相邻行冲突，按行取各自批次的版本（不要整块取一边），解决后核对各批的行都在、列数正确。执行记录贴进第 6 节后与原文件逐字比对。

## 待办与遗留

- 合完 S1 / C2 / G1 / F1 后跑一次 Docker Linux 严格检查。
- E1 修了 Web 自 `9b5091003`（2026-09-24）起的回归：在 Web 里「更新」仓库 Skill 会清空它的文件。这期间更新过的 Skill 需要重新安装。
- 推迟项：`933cba13` 的推理档位合并等 `f9b40c01`；D 批 `9431a6bc`、`37e3eabf`、`e809b9fd`；E 批 `df5069cf` 等 GitLab / Gitea / 私有令牌；迁 `fe99cae4` 时给两个透传流函数一起补 `connection_guard`。
- 发版前要在 Docker Linux 里跑 `pnpm verify:docker -- verify`；纯测试整理（R 批）放到最后。
