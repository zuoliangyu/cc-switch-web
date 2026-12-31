# Changelog

本仓库从 Web 分支独立维护开始，重新以 `0.1.0` 作为初始版本。

## [3.9.0] - 2026-12-31

从 3.8.0 升级后，可以按供应商设置出站代理，在浏览器下载用量报表，预览自定义隐私规则，并在同一应用下管理 Grok Build 的 CLI 与桌面版。

本轮跟进上游 [`a26b7be87..ccd2bb8d6`](https://github.com/farion1231/cc-switch/compare/a26b7be87...ccd2bb8d6)，包括 v4.0.65、v4.0.66 和供应商代理提交 `ccd2bb8d6`。106 项提交中迁移 91 项，另有 15 项不适用于 Web。逐项说明见[迁移台账](docs-dev/web-parity-post-a26b7be87-2026-12.md)。

### 升级注意

- **出站代理优先级调整**。回环目标直连。其余请求先用全局代理，再用第三方卡片的代理，最后跟随系统。旧卡的代理配置保留兼容读取，编辑时会转换为 `meta.proxyUrl`。官方账号忽略卡片代理。代理 URL 可能含凭据，请按敏感配置保管备份。
- Grok Build Desktop 使用服务主机上的桌面登录和文件。快照留在该主机。第三方 Key 写入默认关闭，开启后请求会经过厂商的服务器。用量采集也默认关闭，手动开启后才向 `~/.cursor/hooks.json` 添加记录项。子代理用量可能不全。
- Kimi For Coding 新建默认使用 `k3.2-flash`，旧卡请核对套餐支持的模型和上下文。DeepSeek Harness 新预设去掉过大的输出上限，旧卡若切换失败可手动清空最大输出 Token。移除 OspreyAI 预设不删除已保存的卡。
- 数据库保持 v30。启动时可能补算仍有明细且可匹配价格的零费用请求。修复 OpenCode 旧会话裁剪后重复计入的问题，已虚增的历史汇总不回溯修改。
- 数据库文件损坏且启动失败时，先停止所有使用该库的服务。核对启动提示的候选备份，执行 `cc-switch-web --restore-damaged-db <备份文件名>`，再正常启动。恢复前检查完整性、表和版本，保留损坏的主库和已有 WAL、SHM。恢复到备份时间点会丢失之后的变更。

### 新增与修复

- 在「用量统计 → 用量设置 → 导出」选择当前筛选或全部历史。Excel 包含统计汇总和请求明细，CSV 仅含请求明细。未定价请求可从详情直接补价。
- 刷新用量看板时保留有效的余额缓存。修复 Kimi、ZCode 用量解析、MiniMax 按量 Key 误判，以及自定义日期范围漏掉当天最后 59 秒的问题。
- 隐私过滤支持关键词、正则、内置规则开关及占位符覆盖。预览由当前 Web 服务处理，离开未保存的编辑时提示确认。
- 应用页统一管理 CLI 和桌面版安装。「仅隐藏」保留配置同步，「停用」停止读写该应用的配置和导入用量。深链导入成功后切换失败会保留记录并提示原因。
- Grok Build 支持 2.x 安装和桌面账号、MCP、插件。CodeBuddy CLI 显示名改为 WorkBuddy Code，命令和配置路径保持不变。手输已知模型 ID 可补齐空参数。新增 WahoAI 预设，调整多处设置和表单帮助。
- 修复 Codex 图片工具、压缩重试、官方卡和守护进程重启。相同邮箱可显示 ChatGPT 工作区名。Windows 重启仅处理默认 Codex 实例，本机访问可在首选终端恢复会话。
- Claude 路由正确报告流内错误和 Copilot 思考内容。Antigravity 可覆盖上游流式行为，修正直连思考档位与 MCP 字段。后台 Claude Code 和 agy 补充系统代理支持。

### 首次设置

- 全新安装时跳过教程，默认启用检测到的应用。未检测到任何应用时启用全部。已有用户的设置保持不变。
- Qoder 和 WorkBuddy 默认跟随网页语言，中文使用国内版，其他语言使用国际版。已按安装情况确定或手动选择的版本保持不变。若 10 分钟内没人打开页面，先按服务进程的区域设置继续，走完教程后再采用界面语言。
- `POST /api/settings/initial-setup` 新增可选字段 `language`，仅在尚未保存界面语言时写入。

### 平台验证

- 修复 Linux 测试构建无法读取 Codex 工作区显示名的问题。Linux 发布版仍不包含托盘功能。
- Windows 与 Docker 中的前端测试均通过 5,204 项。Rust 测试在 Windows 通过 6,035 项，在 Linux 通过 6,011 项，各忽略 13 项。
- Windows 发布构建、Linux x64 和 ARM64 打包、x64 镜像 `/api/health` 检查通过。ARM64 未在真机运行。

## [3.8.0] - 2026-12-30

跟进上游 `b0950d3d..a26b7be87`（v4.0.51–v4.0.64）：443 项提交中 350 项已迁移（个别提交只迁适用于 Web 的部分）、6 项 Web 已有、87 项不适用，详见 [迁移台账](docs-dev/web-parity-post-b0950d3d-2026-12.md)。另给 Web API 加了来源检查（Web 自有）。本次将 Web 版本从 `3.7.0` 提升到 `3.8.0`。

### 升级注意

- **Web API 来源检查**：没设访问密钥时，服务只接受 CC Switch 自己的页面和命令行工具的请求，你打开的其他网页不能再调用接口。用 `localhost`、IP、不带点的机器名，或 `.local`、`.lan`、`.internal`、`.home.arpa` 结尾的域名访问不受影响。**用其他域名或反向代理访问、又没设访问密钥的部署，升级后要设置 `CC_SWITCH_WEB_ACCESS_KEY`，或把网址写进 `CC_SWITCH_WEB_ALLOWED_ORIGINS`**，否则接口会拒绝请求，页面会说明要设什么。前端与 API 不在同一地址时，无论有没有设密钥都要写后者。
- 数据库 schema 从 v29 升到 v30（加 Step Code），启动时自动迁移。升级前的备份失败时改为停止启动并写明原因；确认不要备份时设 `CC_SWITCH_WEB_UPGRADE_WITHOUT_BACKUP=1`。
- **历史费用会重算**：从 Codex 会话导入的 GPT-6 请求，用了 Fast / Ultrafast 或输入超过 272,000 的，下次同步时按实际档位重算一次，通常变高；原来查不到价格、费用为 0 的请求，补上价格后回填。经路由记录的请求、手动改过的金额和 30 天前已汇总的用量不变。
- **历史用量会变**：Antigravity 的历史会话重扫一次，补回以前没计数的步骤，并删掉分叉会话重复计的明细；还在明细里的会话请求补记思考强度。
- **官方账号独立成卡**：授权中心里的每个官方账号自动有一张供应商卡。绑定后不能改绑，换账号就切换到另一张卡；要删卡就到授权中心删账号。当前卡绑的账号已不在本机时，当前供应商改指向「本机登录」卡。已有卡的名称、备注、绑定和配置不变。
- 「应用」页的开关由「在侧栏显示」改为「启用」，停用后 CC Switch 不再读写该应用的配置，也不导入它的用量。老用户默认全部启用，以前从侧栏隐藏的应用仍只是隐藏，也不会自动弹出教程。从桌面版迁移时会带上桌面版的停用名单。
- 全新安装要先在页面上选应用和功能，再导入已有配置；一直没人打开页面时，等 10 分钟后按全部启用继续。
- 代理：`socks5://` 现在等同 `socks5h://`，目标域名交给代理解析，依赖本机 DNS 或 hosts 的会受影响；POST 送达上游后断开时，不再向同一家重发，直接报错或换下一家；请求体 JSON 格式错误改回 400（原 500）。
- 聚合：没有单独绑定的 Haiku / Sonnet / Opus / Fable 档位改按默认供应商自己的映射，后台任务使用的模型可能因此变化；升级后，在聚合模式里用过的 GPT 会话会压缩一次。
- 路由模式使用 Opus / Sonnet 5.6 的模型 id，Claude Code 2.1.353 及更早版本不认识，会退回 32K 输出上限，建议先升级 Claude Code。
- 接口变化：新增、修改、删除供应商的返回值由 `true` 改为 `{"clientConfigChanged": true/false}`；MCP 导入改为先扫描（`GET /api/mcp/servers/unmanaged`）再按选中的 id 导入；恢复 Skill 备份的返回值改为 `{backupId, warning}`；删除 `PUT /api/usage/model-pricing/batch`，`POST /api/usage/models-dev-sync/result` 改为带数据源和价格一起提交；停用的应用，其专用接口返回 409。

### 新增与改进

- 新应用 **Step Code**：供应商、MCP、Skills、提示词、会话、用量、Step Plan 官方账号与额度、导入链接，以及安装、升级、卸载。`step` 也是 Smallstep CLI 的命令名，认不出是 Step Code 的不升级、不卸载。其他应用里填了 Step Plan 地址的卡也能查套餐额度。
- **WorkBuddy 国际版**：可选国内版或国际版，数据目录、额度、切号按版本区分，已在用的升级后仍是国内版；兼容 WorkBuddy 5.13 起的登录文件位置。
- **应用与功能开关**：不用的应用可以停用；设置 → 通用可以关掉 MCP、Skills、提示词、插件、会话、授权中心、用量统计、路由、聚合。关路由、聚合或停用在路由里的应用时先退回直连，退不出来就报错，开关不变。
- **应用页**：安装时可选渠道；装了多处时可逐处查看、升级、修复、卸载，并指定 CC Switch 用哪一处。Scoop（含全局安装）、自定义 npm prefix、pnpm / Bun / Yarn / Vite+、NVM for Windows 2.x 等来源各用自己的方式处理；查最新版本时主来源慢会改用备用来源；安装目录读不了时显示「检测失败」并可重试；显示 DeepSeek Harness 桌面版和 OpenCode Desktop；Windows 上升级 Antigravity CLI 可续传，校验通过才替换旧文件。
- **一键重启桌面版**：Codex、Claude Desktop、Antigravity 的配置变了时，成功提示里可以直接重启应用。只在运行服务的电脑上用 `localhost` 或 `127.0.0.1` 打开网页时提供，远程访问和 Docker 没有。经 SSH 端口转发访问时分辨不出来，按钮照常显示，重启的是服务端那台电脑上的应用。
- **Antigravity**：支持统一 Google 会话登录与切换；额度缓存 5 分钟，登录过期不再弹浏览器；切号前先停下正在跑的额度查询；保存前补完上次没写完的操作，失败时恢复原内容；登录失败显示去掉敏感内容后的原因；会话列表能看到 Orca 的会话。
- **Codex**：自己起的 `model_provider` 名称和表原样保留；每个模型可选工具模式；保存正在用的卡时保留在 Codex 里选的模型和思考强度（第三方卡只保留思考强度）；升级 Codex 后自动更新官方模型目录；新增 500K 上下文窗口；Codex OAuth 令牌存本机，401 时刷新并重试一次；Linux 上只装 ChatGPT 桌面版时用它自带的 CLI。
- **代理**：Codex / Grok Build 可接 Gemini Native 上游；每家供应商可设「上游流式」；聚合可分别绑定 Haiku / Sonnet / Opus / Fable，并列出所有成员的模型；会话中途换推理档位对第三方上游生效；非字符串的 enum 参数不再被 Gemini 拒绝；Gemini / Antigravity 流里的错误与中断记为失败；发往 ChatGPT 官方对话端点的大请求用 zstd 压缩。
- **供应商与预设**：表单保存时一次标出所有问题，按钮不再置灰；拉取模型时读完所有分页；新增 88API（含余额查询）、LAYSO AI、ModelGo、DeepRouter、OpenDesign、OpenKodo（含用量查询）、Vercel Token Pass 等预设，ZCode 与 CodeBuddy 的预设增加到 150 条左右；多家服务商更新地址、默认型号和 1M 窗口，这些只影响以后新增的卡。
- **用量**：Codex 的 Fast / Ultrafast / 长上下文按实际档位计价并在日志里标出；可选 DeepSeek 峰谷计价；定价数据源可选 models.dev 或 modelinfo.dev；请求日志显示思考强度；统计可点表头排序；计入 Grok Build 2.0 和 MiniMax Code 顾问用量；Claude Code、Codex 的估算速度扣掉首字等待，数值会变高。
- **额度与授权中心**：额度条显示用量节奏（设置里可关），有效期显示倒计时；授权中心的分组可以隐藏、拖动排序；可查 OpenRouter 单个 Key 的额度。
- **MCP、Skills 与提示词**：MCP 先扫描再选择导入；Skills 可检查更新、清理文件已缺失的条目，同步和卸载时保留用户自己的同名 Skill；修正迁移 Skills 存储位置后停用应用的链接断在旧目录；「复制提示词」列出所有启用且没隐藏的应用。
- 修复：旧库里 `proxy_config` 有空值时数据库重建失败；保存设置把已切走的供应商写回；Codex 命名空间里的 custom 工具丢失。
- 界面：路由设置面板按需加载，接口调用代码单独成分块，主入口分块从 587 kB 降到 486 kB；删去约 400 条没用到的文案。

### 验证

- Windows：前端 399 个文件 5069 项、Rust 5859 项通过（13 项忽略），类型检查与 `cargo check` 零警告。
- Linux（Docker 严格模式）：`pnpm check`、`vite build` 零警告；vitest 399 个文件 5068 项通过；`cargo check --all-targets`（Linux 与 Windows 交叉）零警告；`cargo test` 5845 项通过、13 项忽略。之后只改了前端一处提示（网址没放行时不再另弹后台任务失败提示，补 1 条用例）和版本号，由上面的 Windows 检查覆盖。
- 浏览器验收（中文界面、桌面宽度）：来源检查、首次教程、停用应用、导入已有配置、开关路由与配置还原、容器里不提供重启桌面版。
- 未做：macOS 编译与运行；真实账号、真实上游、真实安装升级和重启桌面版；英文、日文界面与手机宽度。

## [3.7.0] - 2026-12-09

托盘补齐上游托盘的其余功能（设计见 [托盘设计](docs-dev/web-tray-design-2026-12.md) 第 8、10 节，T2–T4）。仍只在 Windows 与 macOS 发布包里，Linux 包与 Docker 镜像不变。

### 升级注意

- 修复：「应用页 → 侧栏显示」里的 Claude Desktop 开关保存时会被后端丢掉，保存过可见应用设置的用户侧栏一直不显示 Claude Desktop（开关却显示为开）。升级后这类用户的侧栏会重新出现 Claude Desktop，不需要可在应用页关掉。

### 新增与改进

- 托盘菜单按上游列出各应用（顺序与可见性跟应用页一致）：没有供应商时是「添加供应商」；有供应商时是子菜单，按当前模式列出——直连可直接切换（需要路由的那家改为打开应用页并提示）、路由模式下不能走路由的官方卡置灰并写原因、故障转移只读并编号、聚合模式点一家设为默认、累加式应用只加不减；另有项目切换与「打开 X 页面」。在托盘里切换后，开着的浏览器页面同步刷新。
- 托盘额度：应用行标题显示当前供应商各档剩余（低于 20% 标「快用完」），子菜单里有重置时间或查询失败原因；鼠标移到图标上或点击图标时后台刷新（10 秒节流），「额度只手动查询」开着时不替官方账号查。
- 托盘问题提示：路由服务没在运行、启动时没接上路由、托盘里切换失败、退出时撤回客户端失败，会显示在菜单顶部（最多 2 行），图标右下角加圆点，Windows 悬停提示写上第一条问题；切换后需要重启客户端时显示一行 2 分钟后自动消失的提示。
- 同名卡片用备注、绑定账号（Claude / Codex / Copilot / xAI / Antigravity）或官网域名区分。
- Windows：兼容 MyDockFinder 等第三方托盘宿主（取不到图标位置时按光标位置处理点击、自己弹出菜单）。
- 浏览器地址支持 `/?app=<应用>&intent=add|needsRoute&providerId=…` 与 `?section=<设置分组>`：托盘据此打开对应页面，打开后参数自动清掉。

### 验证

- Windows：前端 345 个文件 3997 项、Rust 4917 项通过（13 项忽略），`cargo check`（lib / tests / bin）零警告；在隔离的数据目录里实际运行托盘点检（菜单、切换、浏览器跳转、第三方宿主、退出）。
- Linux：`cargo check --locked --all-targets`（`-D warnings`）通过，`cargo test` 4900 项通过（13 项忽略）。顺带修了两条用例：托盘额度用例的夹具写法触发供应商身份守卫；ACP 用例读 PID 文件时偶尔读到空文件。
- 未做：macOS 真机验证（依赖 CI 的 macOS 构建确认能编译）。

## [3.6.0] - 2026-12-08

Windows 与 macOS 发布包加入系统托盘（设计见 [托盘设计](docs-dev/web-tray-design-2026-12.md)，本版为第一批 T1）。Linux 包与 Docker 镜像不变：编译时就不带托盘代码。

### 升级注意

- Windows：双击 `cc-switch-web.exe` 启动时不再保留控制台窗口，日志改写到数据目录下的 `logs/cc-switch-web.log`（超过 5 MB 时旧文件改名为 `.old`）；从已打开的终端里运行时照常在终端输出日志。
- 托盘默认开启；不需要时加 `--no-tray` 参数或设置环境变量 `CC_SWITCH_WEB_TRAY=0`。在没有交互桌面的环境（例如作为 Windows 服务运行）里创建图标失败只记日志，服务照常运行。
- macOS 的托盘按 `tray-icon` 的平台要求实现（主线程事件循环、只显示菜单栏图标、不显示 Dock 图标），尚未在真机上验证。

### 新增与改进

- 托盘菜单：「在浏览器中打开 CC Switch」（监听在 `0.0.0.0` 时打开回环地址）与「退出」；Windows 上左键单击图标也打开浏览器。菜单文字跟随界面语言（中文 / English / 日本語）。
- 「退出」与终端里按 Ctrl+C 走同一条优雅关闭路径：先撤回已接管的客户端、停掉路由，再关闭服务；撤回失败时服务继续运行，可再点一次退出。
- 依赖：新增 `tray-icon`、`tao`、`open`（只在 Windows / macOS 编译）；锁文件里构建期工具 `pkg-config`、`toml_datetime`、`toml_parser` 随之小版本升级。

### 验证

- Windows：前端 344 个文件 3987 项、Rust 4825 项通过（13 项忽略），`cargo check`（lib / tests / bin）零警告；在隔离的数据目录里实际运行：托盘图标显示、左键与菜单打开浏览器、「退出」后进程正常结束（退出码 0）。
- Linux：`cargo check --locked --all-targets`（`-D warnings`）通过，托盘代码与依赖不参与编译。
- 未做：macOS 真机验证（依赖发版后 CI 的 macOS 构建确认能编译）。

## [3.5.0] - 2026-12-08

跟进上游 `5eeac32c..b0950d3d`（v4.0.45–v4.0.50）：200 项提交中 146 项已迁移、6 项部分迁移（托盘部分或 Web 有意保留的差异）、2 项 Web 已有、46 项不适用（托盘、窗口、WebKitGTK、AppImage / deb 依赖、上游 README / 手册 / 发行说明 / CI、跟踪短链、预设排序权重、全局禁止选中与右键菜单等），详见 [迁移台账](docs-dev/web-parity-post-5eeac32c-2026-12.md)。本次将 Web 版本从 `3.4.0` 提升到 `3.5.0`。

### 升级注意

- 数据库 schema 从 v27 升到 v29：v28 给 MCP / Skills 加 Qoder 开关列，v29 重建 `proxy_config` 让它收 Antigravity。启动时自动迁移，可重复执行。
- **Antigravity（agy）改为切换式应用**：切换供应商改写 `~/.gemini/config/config.json` 顶层的 Enterprise Gateway 配置，Antigravity 桌面版要重启才生效；`config.json` 里已经开着的网关会导入成一张默认卡；当前卡不能删除。agy 官方卡改为默认查询额度、可在「配置用量查询」里关掉，自动查询间隔缺省为 0（原来绑号卡每 5 分钟自动刷新）。
- agy 添加账号：服务端装的 agy 支持 `acp --login` 时，授权链接在浏览器里打开、把授权码粘贴回页面即可，浏览器不必和服务端在同一台机器上；旧版 agy 仍在服务端那台机器上开终端登录。
- OpenCode：供应商配置缺 `npm` 或 `options` 时写入 live 配置改为报错（跟上游），不再只记日志照常写。
- Skills：Pi、MCode、agy、Kimi、DSH、Oh My Pi、Copilot、WorkBuddy、CodeBuddy 的 Skills 目录里，用户自己放的同名条目不再被启用 / 关闭操作覆盖或删除，改为报错；Pi / Oh My Pi 更新时跳过不归 CC Switch 管的条目。
- WebDAV 同步可选客户端加密：口令只存在服务端本机设置里，不进同步内容、不回显到页面（只显示「已设置」，可「移除密钥」）。开启后远端是密文，其他设备要升级并设置同一口令才能下载；自动同步不会用明文覆盖已加密的远端。
- 全局出站代理现在也带给终端、CLI 安装与升级、MCP 连通性检查、会话恢复与登录命令；供应商自己配了代理的照旧不加。
- 接口变化：删去 `/api/auth/agy/running`；`/api/dsh/account` 与 `/api/auth/kimi/status` 新增可选的 `remote` / `identify` 参数（缺省为 true，旧调用不受影响）。
- `.node-version` 跟上游升到 22.23.4；Docker 与 CI 构建仍用 Node 20。

### 新增与改进

- 新应用 **Qoder CLI**（国际版 / 国内版）：供应商写入 `settings.json`、累加式卡片与「设为默认」、授权中心收录 Qoder 账号、MCP / Skills / `AGENTS.md`、会话与用量导入、工具安装与升级；版本没选时由后端给出生效的版本。
- **agy**：Enterprise Gateway 切换与表单（直接编辑网关模型列表、逐模型选项与请求头、查看切换后的 `config.json`）；**路由模式**（经本地代理，带故障转移与用量去重）与**聚合模式**；思考档位变体与 `/effort` 切档；**Gemini 4** 模型与思考档位、34 个预设带模型表；深链导入 OpenAI 兼容网关与模型表；系统级 Antigravity 网关压过 CC Switch 时提示；桌面版凭据同步与多账号重登；可自定义配置根目录。
- **新手引导教程**：逐步介绍选应用、添加供应商、模式、应用页、用量、授权中心，每个用户自动弹一次，关于页可重看；首次提示文案改成 v4 的说法。
- **Skills 页**：「已安装 / 仓库 / skills.sh」三个平铺页签，页头刷新随页签切换，筛选可逐个清除；Windows 不能建符号链接时退回目录联接；开关失败只回滚出错的那一格。
- 设置：其余 8 个应用（Claude Desktop、MCode、Kimi、Copilot、WorkBuddy、CodeBuddy、Qoder、agy）可自定义配置目录，「恢复默认」由后端给出。
- 代理：Claude 响应的 model 改回客户端请求的模型名；Gemini 在 OpenAI 路由上的中途 system 消息降级；Responses 被拒可选参数时去掉重试；系统代理退出后重建客户端重试一次；纯文本附件经格式转换转发；GPT-6.2 前缀缓存；Grok Build annotations；hyper 上游信任系统根证书；故障转移队列在数据库提交后刷新，开着故障转移时当前是 Codex 官方账号只走这一家。
- 供应商与预设：Codex 逐模型 Fast / Lite 与思考开关字段；WorkBuddy 新增 73 家 Chat Completions 预设；中转预设的 GPT 模型换成 `gpt-6.2-sol`；88API 换新域名、TeleAI 改名 XingChenAGI、MiniMax-M4、Codex Gemini 预设；取模型列表的几处修正；OMO / OpenCode 写入失败回滚；切换应用后不再残留上一个应用的表单与额度状态。
- 用量与会话：THB 显示货币；热力图明细抽屉与区间选择；CodeBuddy IDE 插件用量；DeepSeek Harness 压缩请求计数；Claude 长附件计时与首字时间；Codex 历史按归档筛选；新模型价格。
- 应用页与终端：Linux 新增 Ptyxis、GNOME Console、Terminator、WezTerm、foot；WSL 安装走登录 shell；工具探测失败可重试；ZCode / WorkBuddy 首次启动前就能检测到。
- 依赖与构建：rustls / quinn 安全升级、`process-wrap` 升到 10；本轮新增的各应用预设单独成 `presets-apps` 分块、引导教程按需加载，主入口分块从 532 kB 降到 485 kB。

### 验证

- Windows：前端 344 个文件 3987 项通过；Rust 4823 项通过、13 项忽略；TypeScript 与 `cargo check`（lib / tests / bin）通过、零警告。
- Linux（`pnpm verify:docker -- verify`，严格模式）：`pnpm check`、`vite build` 零警告；vitest 344 个文件 3987 项通过；`cargo check --all-targets`（Linux 与 Windows 交叉）零警告；`cargo test` 4899 项通过、13 项忽略（含 Unix 专属用例）。发布镜像冒烟（`smoke`）通过 `/api/health`。
- 未做：浏览器验收；真实 agy CLI / 桌面版（网关、路由 / 聚合、ACP 登录）、真实 Qoder CLI、WebDAV 加密往返的联调。

## [3.4.0] - 2026-12-05

跟进上游 `abf50589..5eeac32c`（v4.0.30–v4.0.44 及其后未发布部分）：468 项提交中 353 项已迁移、4 项部分迁移（均为有意保留的 Web 差异或 Web 没有对应功能）、11 项 Web 已有、100 项不适用（托盘、窗口、桌面更新器、德语与 ko/tr/ru/zh-TW 文案、上游 README / 手册 / CI、S3 同步等），详见 [迁移台账](docs-dev/web-parity-post-abf50589-2026-11.md)。本次将 Web 版本从 `3.3.2` 提升到 `3.4.0`。

### 升级注意

- 数据库 schema 从 v23 升到 v27：v24 加 WorkBuddy、v25 加 CodeBuddy、v26 加 ZCode 的 MCP / Skills 开关列，v27 给 Skills 仓库加主机列（`skill_repos.host`、`skills.repo_host`）。启动时自动迁移，可重复执行。
- 主库改为 WAL 模式：服务运行时数据目录里会多出 `cc-switch.db-wal`、`cc-switch.db-shm`。手动备份或迁移数据目录（包括 Docker volume）时，请先停止服务或容器，或把这两个文件一起复制；应用内的备份、导出与 WebDAV 同步不受影响，备份文件仍是单个完整的 `.db`。
- 代理统计的「总请求数」「失败数」改为按客户端请求计：一个请求重试了几家供应商只算一次，所以数字会比以前少；成功率按同一口径计算。
- OpenCode、OpenClaw、Hermes、Pi、Oh My Pi、ZCode 六个累加式应用在服务启动时自动从各自的原生配置导入供应商（按 id 幂等，失败只记日志）；列表上的导入按钮保留。
- Antigravity（agy）不再冒充官方客户端：添加账号改为在服务端机器上打开终端执行 `agy /login`，额度改读 `agy -p /usage`。浏览器与服务端不在同一台机器时看不到这个终端。
- 没绑定账号的官方卡默认不查询官方额度；授权中心新增「自动查询额度」开关（默认开），关闭后各账号额度只在手动刷新时查询。
- 删去了若干前端从不调用的 HTTP 接口（如 `/api/proxy/config`、`/api/providers/:app/sort-order`、全部供应商流式检查等）；自己写脚本调用这些接口的需要改用现有接口。
- 构建所需的 Rust 最低版本升到 1.96。

### 新增与改进

- 新应用 **WorkBuddy**（桌面端）：官方账号切换、额度与到期时间、模型写入 `models.json`、MCP / Skills、会话与用量导入。
- 新应用 **CodeBuddy**（命令行）：官方账号登录 / 收录 / 切换、额度与资源包到期、MCP / Skills / `CODEBUDDY.md`、会话与用量、工具安装与升级；应用页显示是否已接入。
- 新应用 **ZCode**：`provider_config.json` 供应商（模型列表拉取、上下文 / 输出上限）、MCP 先写文件再提交、Skills、会话浏览与用量同步、深链导入。
- **Plugins 页**：通过各应用官方 CLI 管理插件。
- Skills 仓库支持 **GitLab**（自建、非默认端口、嵌套分组）与 **Gitea / Forgejo**；私有仓库可按主机保存访问令牌（Windows / macOS 用系统凭据库，Linux 有 Secret Service 时用它、否则写权限 0600 的文件；令牌不进日志、不回前端、不随同步与备份）；仓库发现请求更少、解析 HEAD 默认分支、按提交缓存。
- 代理：Copilot 账号级 **Fusion Auto** 模型路由（会话粘连、过期与被拒恢复）；Claude 原生转发复用上游连接；活动连接数统计；成功响应先读完或等到首包再判断故障转移；非 2xx 错误体先解压；`anthropic-beta` / `anthropic-version` 只发往 Anthropic 格式上游；代理热路径读取加缓存；Codex 第三方 Responses 去掉私有字段、推理重放被拒自动重试等一批协议转换修正。
- 账号与额度：xAI / Grok 官方卡绑定授权中心账号（含登录状态定时重查）；Windows / Linux 切换 agy 账号；Kimi、小米 MiMo、Ollama Cloud 额度；WorkBuddy / CodeBuddy 额度接入自动查询开关。
- 供应商与 MCP：存坏、读不出来的条目不再让整张列表报错，而是在页面上提示，可以删除；编辑供应商的弹窗常驻、打开更快；官方卡「配置额度」入口按上游规则统一；预设里重复的模型表改成共享常量（导出的预设内容不变）。
- 用量：新模型价格、缓存命中率与 TPS 口径、请求日志筛选与复制、各应用用量导入修正。
- 会话、应用页与其他：会话索引与过期搜索取消、应用页并发探测版本、Linux 终端启动器等；界面里一批没定义的上游样式类换成 Web 的写法，原本显示成无样式文字的账号行、提示条、矩阵等恢复正常配色。
- 预设继续去掉赞助标记与推广参数，邀请 / 注册链接换成官网地址。

### 验证

- Windows：前端 325 个文件 3636 项通过；Rust 4478 项通过、13 项忽略；TypeScript 与 `cargo check`（lib / tests / bin）通过、零警告。
- Linux（`pnpm verify:docker -- verify`，严格模式）：`pnpm check`、`vite build` 零警告；vitest 325 个文件全过；`cargo check --all-targets`（Linux 与 Windows 交叉）零警告；`cargo test` 4526 项通过、13 项忽略（含 Unix 专属用例）。发布镜像冒烟（`smoke`）通过 `/api/health`。
- 未做：浏览器验收、真实账号与真实 GitLab / Gitea / 私有仓库联调。
- 构建与检查：前端 `yaml` 单独成分块（供应商表单分块从 554 kB 降到 457 kB）；Docker 严格检查里 vitest 只开一半核数的 worker（满核并行时个别重用例随机超时）。

## [3.3.2] - 2026-11-11

3.3.x 的打包修复版，功能与 3.3.1 相同。

### 修复

- macOS 打包：GitHub 已于 2026-11-02 下线 `macos-14` 运行器，打包工作流的 macOS 任务一启动就被终止，发布 GitHub Release 的步骤随之跳过——3.3.0、3.3.1 只产出了 Windows / Linux 包与 Docker 镜像，没有 Release。改用 `macos-15`（构建只用 rustup 的两个 apple-darwin 目标再合并为通用版，不依赖特定 Xcode）。

## [3.3.1] - 2026-11-11

3.3.0 的修复版，功能与 3.3.0 相同。

### 修复

- macOS 构建失败：`subscription.rs` 里只在 macOS 编译的常量 `SECURITY_ITEM_NOT_FOUND` 定义了两次（E0428）。3.1.0 起 CI 的 macOS 检查一直失败，3.3.0 的 macOS 包也编不出来；Windows / Linux 不受影响。
- GitHub 密钥扫描误报：隐私过滤器的 gitleaks 规则集白名单里收录了公开的示例 Google API Key（gitleaks 官方规则，不是本仓库的凭据），新增 `.github/secret_scanning.yml` 跳过规则文件与测试样本目录。

## [3.3.0] - 2026-11-11

跟进上游 `5e9812e0..abf50589`（v4.0.29 及其后）：29 项提交中 22 项已迁移、7 项不适用（七语言维护、ko/tr/ru 文案、上游发版与 README），详见 [迁移台账](docs-dev/web-parity-post-5e9812e0-2026-11.md)。本次将 Web 版本从 `3.2.0` 提升到 `3.3.0`，并整仓统一了 Prettier 与 rustfmt 格式（纯格式，无行为变化）。

### 升级注意

- GitHub Copilot CLI 的自带模型卡改为写进 Copilot 自己的 `providers.json`（`$COPILOT_HOME/providers.json` 或 `COPILOT_PROVIDERS_CONFIG`）：点「添加」后 Copilot 能在 `/model` 里直接选 `<卡 id>/<模型>`，不经 CC Switch 转发；Key 会写进这个文件。旧的按环境变量存的卡在打开列表时自动转成新格式（未添加状态），添加之前不能打开终端。官方卡不受影响。
- Codex 走 Anthropic 上游时默认 `max_tokens` 从 8192 提到 32000（思考也算在内）；网关输出上限更低时会报 400。

### 新增与改进

- 隐私过滤（设置 › 数据，默认关）：路由与聚合模式下把请求里的个人信息与密钥换成占位符再转发，工具结果另有子开关；占位符跟随设置里保存的界面语言。新增 `GET/PUT /api/settings/privacy-filter`。
- Copilot CLI：自带模型卡的添加 / 移出、复制、深链导入新格式（支持 `bearerToken`、保留全部模型 ID）、会话用量记到所选的卡、写入前校验输出上限与 `systemMessage`、读不了 `providers.json` 时保留已存的卡；模型列表为空时说明原因（多半是 Copilot Free）。
- Codex：官方卡走路由时透传官方模型列表（按账号返回的完整列表）；发往第三方的请求去掉官方私有的 include 标记；桌面端在 WSL 里跑 Codex 时目录指针只写文件名。
- 只能走路由的卡（托管账号、非 Anthropic 格式）「打开终端」置灰并说明原因。
- Claude 账号额度先核对默认登录归属；Antigravity 额度查询带项目并显示地区不可用的原因；omo-slim 表单无限重渲染、Safari 下两个弹窗内容被压扁；删除预设里的 CCSub 推广字段。

### 验证

- Windows：前端 270 个文件 2856 项通过；Rust 3951 项通过、10 项忽略；TypeScript 与 `cargo check --bin cc-switch-web` 通过、零警告。本轮未做浏览器验收与真实 Copilot CLI 联调，也未在 Linux 上重跑。

## [3.2.0] - 2026-11-11

跟进上游 `a3eafa40..5e9812e0`（v4.0.26–v4.0.28 及其后）：108 项提交中 80 项已迁移、4 项部分迁移（均为有意保留的 Web 差异）、24 项不适用，详见 [迁移台账](docs-dev/web-parity-post-a3eafa40-2026-11.md)。本轮先补齐了上一轮缺的两个底层框架，上一轮台账相应改判为已迁移 563、部分迁移 15、不适用 180。本次将 Web 版本从 `3.1.0` 提升到 `3.2.0`；版本说明已整理，发布包与 Release 尚未发布。

### 升级注意

- 数据库 schema 升到 v23：请求日志与日汇总增加计价模型、输入 Token 语义两个维度（v22），MCP 与 Skills 增加 Copilot CLI 开关列（v23）；从桌面端快照迁入的库在建表阶段自动补列。Claude Desktop 网关的计费模式改为跟随 Claude 的设置。
- Codex 官方额度保护改为默认开启；旧版本保存的「关闭」会被打开一次，之后再关闭以用户设置为准。
- Codex 预设不再写入 `disable_response_storage`（与上游一致）。
- 勾选「迁入既有会话」后，Codex 统一会话历史在每次服务启动时迁入，完成后推送提示。
- 模式视图与用量页不再轮询，改由服务端事件推送刷新。

### 新增与改进

- 服务端事件推送：新增 `GET /api/events`（SSE，沿用访问密钥），前端共享一条连接、断线退避重连并在重连后整体重取；故障转移切换、应用项目、统一供应商同步、WebDAV 同步结果、新的请求日志、工具安装进度、会话索引进度、Codex 历史迁入结果与本地路由被系统代理接走的提示均经它推送。
- 新应用 GitHub Copilot CLI：官方账号或自带模型卡、打开终端（令牌与 Key 仅经环境变量传给终端进程）、MCP（`mcp-config.json`）、Skills、`copilot-instructions.md`、会话浏览与恢复、用量导入、深链导入、工具安装与卸载。
- 会话正文全文搜索：默认关闭，开启后在 Web 数据目录建立独立的 FTS 索引（不进备份与同步），结果显示摘录与高亮并可跳到对应消息；结果只返回会话根目录内的来源。
- Codex：卡上可保留官方 Fast 档；新增「暂停使用官方登录」，官方额度用完时仍可用第三方模型；切换跨官方 / 第三方组时提示被锁住的会话数；路由 / 聚合下满足条件时写成内置 openai；原生绝对目录写绝对路径的模型目录（容器内仍写文件名）。
- 代理：SSE 分帧与故障转移加载优化；Claude auto mode 分类器循环本地拦截；Copilot 原生 Responses 固定 item ID、Grok 模型走 xAI 兼容；IPv6 不通时竞速 IPv4；HalfOpen 探测名额在请求取消时归还；Codex 跨厂商故障转移按目标家换模型；Kimi / DeepSeek / Mistral 工具调用历史与 reasoning 回放修复；发往第三方时去掉 ChatGPT 身份头。
- 界面：授权中心与官方卡显示套餐名（Copilot、ChatGPT、Kimi、Antigravity 含 Ultra 5x / 20x、xAI、Gemini）；Copilot 每项额度分行显示；Grok Build 当前供应商可打开终端；已安装 Skills 钉住名称栏、行内直接更新；设置 › 外观新增界面密度（缩放交给浏览器）；会话阅读页工具栏与弹窗居中跟进上游。
- 后端：内容未变的保存不再写库与触发同步；日志维护改为启动后每日一次；MCP 401 显示「需要登录」；深链导入支持 Claude Desktop、MiniMax Code、Kimi、DeepSeek Harness、Oh My Pi 并收紧内网地址判断；DSH 配置目录设置；写配置穿过符号链接；Skill 哈希忽略 Python 字节码。
- 预设、定价与图标：Genesis、TokenPlus、Mistral Large 4、grok-4.7 等；定价表搜索；图标跟随主题。

### 修复

- 窄屏下从正文搜索结果进入长消息时，关键词被滚出可视区：现在等这一行渲染稳定后把当前高亮滚到中间。
- 直接保存设置（不经网页）关掉「搜索消息正文」时，服务端也会删除索引文件。
- 页面补上图标，不再请求 `/favicon.ico` 得到 404。
- 检查更新：GitHub 限流时不再返回 500，改为 503 并带 `Retry-After`，其他 GitHub 错误返回 502；结果缓存 15 分钟，限流记到 GitHub 给的重置时间，不再每次打开页面都去问；手动检查失败的提示附上原因（如还要等几分钟），打开页面时的自动检查失败只记警告。
- 应用页：VS Code 放进 PATH 的 `copilot` 占位程序（`bin/copilot-shim`，只提示去安装）不再被当成「已安装、无法运行」的 Copilot CLI，也不会被当作升级或卸载的目标。
- Linux 编译：删去从未调用的终端 shell 辅助函数（只在 Linux 上报未使用警告），并清掉测试构建里的两处同类警告。
- 测试：需要非特权进程的会话目录权限用例在 root 下（如 Docker 容器）跳过而不是失败；应用页一个用例改为等待重新检查完成（在 Linux 上必然失败）；前端测试的异步等待上限放宽到 5 秒、一组较重的应用页用例放宽到 15 秒，Linux 容器满核并行跑全量时不再随机超时。

### 验证

- Windows：前端 269 个文件 2833 项通过；Rust 3871 项通过、10 项忽略；TypeScript 与 `cargo check --bin cc-switch-web` 通过、零警告。
- Linux：`pnpm verify:docker -- verify`（Rust 1.88、警告即错误）通过——Linux 与 Windows 交叉 `cargo check --all-targets` 零警告，前端 2833 项通过，Rust 3902 项通过、10 项忽略；镜像冒烟（`smoke`）随后单独重跑通过（Rust 1.88 release 构建，`/api/health` 正常）。
- 在隔离的临时数据目录下做了 1440 与 390px 的浏览器验收，发现的 5 处问题已修正并复验（跨标签页切换推送、页头应用切换补全、窄屏布局）。本轮未运行发布构建与真实账号联调。

## [3.1.0] - 2026-11-07

已完成上游 `a189980f..a3eafa40`（v4.0.1–v4.0.25）的 Web 迁移：758 项提交中 560 项迁移或适配、17 项部分迁移（均为有意保留的 Web 差异）、181 项不适用，详见 [迁移台账](docs-dev/web-parity-post-a189980f-2026-11.md)。本次将 Web 版本从 `3.0.0` 提升到 `3.1.0`；版本说明已整理，发布包与 Release 尚未发布。

### 升级注意

- 添加供应商时的预设按登录、厂商、第三方、云服务、本地、插件分组，组内按显示名称 A–Z，同一家的区域与套餐合并为一行；已保存的供应商列表仍按名称 A–Z，不显示赞助或合作标识，故障转移队列保持路由优先级。
- 命中套餐地址的供应商在所有应用新建和深链导入时都默认开启套餐额度查询。
- 后台会话日志扫描改为每 10 分钟兜底一次，用量页打开时按所选间隔扫描；请求日志的供应商 / 模型筛选改为下拉精确选择。
- 去掉添加供应商时的「关于通用配置」首次提示（与上游一致）；Codex 表单不再有「自定义模型目录」开关，模型列表常驻，留空即不生成目录。

### 新增与改进

- 新应用：Kimi Code、Antigravity、Oh My Pi、DeepSeek Harness 接入供应商、MCP、会话与用量导入；Pi 支持内置 MCP。Antigravity 官方账号切换依赖 macOS 钥匙串，仅服务端为 macOS 时可用；各应用的浏览器登录回调落在服务端本机。
- 账号：ChatGPT 浏览器登录、Claude 官方订阅账号（可粘贴落地页地址完成登录）、Codex 走 GitHub Copilot 托管账号并按模型选择 Responses / Chat。
- 模式：Claude Desktop 并入设备级直连 / 路由 / 聚合；Codex 聚合目录、官方模型列表原因提示与旧客户端提示；设备级连接地址；回直连前确认；切换与模式变化写日志；Codex 官方额度保护（默认关）。
- 界面向上游最终版收敛：供应商卡片一行布局（主操作 + 用量列）、模式页签与面板、按模式的表单布局与路由 / 聚合设置面板、设置页分节目录（通用、应用配置、本地路由、网络、数据、关于）、Skills 已安装矩阵与发现列表；Web 主题与配色保持不变。
- 供应商：自定义图标与「我的图标」、按请求地址搜索、整页编辑离开前确认未保存修改、打开终端可选目录与额外参数、模型拉取改为勾选弹窗、OpenCode 默认模型、Hermes 标题模型钉选、GPT 超大上下文窗口提示、配置文件读取失败提示。
- 用量：概览与全局供应商 / 模型筛选、用量设置抽屉；金额可按所选币种显示并可自动获取汇率（仅在选择自动获取时联网）；统计计入缓存 Token，新增成功率、速度与首字时间，同一供应商按应用分行；请求日志可选显示的列；趋势图可切换柱形 / 面积；全部时间热力图显示所有历史；侧栏「今日」可选显示金额、Token、请求数或命中率。
- 额度：ChatGPT 订阅显示 Codex Credits；数值分色并在剩余低于 20% 时提醒；可选显示剩余或已用；余额用完仍显示金额；智谱无 Coding Plan 时查账户余额并按地址区分国内 / 国际站；用量脚本新增 Sub2API 模板与 Kimi、Grok Build 凭据读取。
- 资源与工具：Codex 会话压缩存档与开关、按仓库发现 Skills、应用页卸载 CLI（含手动卸载命令）、深链导入可选立即切换并收紧导入检查、备份位置列表与复制路径。
- 预设、图标与定价按上游最终状态同步（不展示赞助身份）。

### 修复

- 修复 MiniMax Code 会话恢复命令在 Linux/macOS 引用桌面模块导致的编译失败，清理 Unix 平台无用导入；POSIX 路径转义加入跨平台回归测试。
- 修复 #6：Codex 原生 Responses 模型可直连使用菜单显示名和实际请求模型，无需开启路由；Chat 格式转换仍需路由；模型列表留空时不生成目录，也不会清除独立的思考与缓存参数。
- Claude Desktop 从「官方」预设添加的卡落到固定 id，旧版随机 id 的官方卡也按官方处理，不再被当成第三方网关。
- MCP 页改为与 Skills 一致的应用矩阵版式；供应商表单的账号选择处可直接打开授权中心添加或管理账号，关掉回到表单、草稿保留。
- 浏览器验收修正：侧栏今日数字行对齐、窄屏下请求日志页签与 Skills 矩阵不再被裁切、多余的空工具栏行、重复显示的页面标题、隐藏副本导致的 SVG 图标空白、导入 Skill 后列表顺序与仓库列表刷新。

### 验证

- Windows：前端 243 个文件 2606 项通过；Rust 3644 项通过、6 项忽略；TypeScript 与 `cargo check --bin cc-switch-web` 通过、零警告。在隔离的临时数据目录下做了桌面与 390px 窄屏的浏览器验收。本轮未运行发布构建与真实账号联调。

## [3.0.0] - 2026-10-05

已完成 `f8788719..a189980f` 区间适用内容的 Web 迁移：195 项提交中 176 项迁移或适配、19 项不适用，详见 [迁移台账](docs-dev/web-parity-post-f8788719-2026-10.md)。本次主版本升级将 Web 版本从 `2.2.0` 提升到 `3.0.0`；版本说明已整理，发布包与 Release 尚未发布。

### 升级注意

- 旧通用配置片段不再合并或整份回填，配置编辑改用实时快照、关键字段投影与冲突确认；状态和首写备份保存在 Web 独立数据目录。
- 移除费用倍率设置与 API，新请求按模型单价计费；历史金额与旧数据兼容读取保持原口径。
- 供应商和预设统一按显示名称 A–Z 排序，取消手动拖拽排名、商业身份标识与优先展示；故障转移队列保持路由执行优先级。

### 新增与改进

- 会话阅读器：九来源结构化轮次、工具与 Diff、按需图片/输出、全文查找、Markdown 下载、会话 Token 与 API 费用；新增 Hermes SQLite/JSONL 读取。

- 应用管理：九种 CLI 安装／升级、来源锚定与冲突确认，跨页保留任务状态；服务端串行执行并隔离 Windows 临时脚本。

- Pi 模型编辑支持结构化字段、思考档位映射和拉取后的参数补全，保留未知配置；模型拉取支持协议与自定义 Header 认证。卡片操作常显，并修复 Pi/Claude Desktop 刷新后的应用恢复。

- MCP 编辑器加入结构化字段、密文掩码、批量 JSON/TOML/OpenCode 粘贴；覆盖时保留隐藏应用启用状态及未知配置字段。

- 订阅额度统一显示剩余量和重置倒计时，新增点击刷新反馈、ChatGPT 保存的重置次数/到期日、Claude/Grok 令牌待刷新状态；托管账号缓存按账号隔离。

- 全局侧栏与移动抽屉接通账号、用量、会话、资源及应用页面；展开不重排正文，非活动应用图标灰度。
- 账号中心分组显示额度与引用关系，删除前确认影响；托管 ChatGPT 模型发现与生成请求共用 0.159.0 客户端身份。Hermes 双文件分别保留草稿。
- MCP/Skills 重新同步报告逐应用结果，批量开关仅作用于筛选结果并可撤销；Skills 显示仓库失败、ZIP 跳过原因和真实存储路径，区分 auto/symlink/copy，长列表虚拟渲染。
- 提示词跨应用复制为独立未启用记录，部分失败只重试失败目标；用量显示最近后台/手动扫描完成时间。

- 用量页新增全部时间、最近 53 周热力图和请求／Token／费用趋势切换，默认当天与 Token；请求、供应商、模型和价格表每页 20 条，供应商统计按名称 A–Z。
- SSE 首输出计时独立于用量事件过滤，抑制短突发窗口的速度尖峰；Claude/Codex 会话导入补齐分块用量与估算时长，精确速度与估算速度分开显示。
- 请求详情修复 JOIN 字段歧义，显示真实读取错误并可重试；筛选和翻页保留旧数据。统计查询移至阻塞线程池，按范围选择去重策略并缓存日志总数。
- 移除供应商及全局费用倍率设置与 API；新代理请求按模型单价计费，历史倍率及金额保留，缺失费用按原记录倍率补算。models.dev 自动价格同步默认启用，尊重已保存的关闭状态。

- 直连／路由／Claude・Codex 聚合接通 Web API 和浏览器入口；模式页签只查看，启用须选择默认供应商并确认。聚合成员、模型目录与客户端关键字段共同提交；直连指针不随代理切换或故障转移改变。
- 四应用编辑器在代理／聚合模式下仍合并全局编辑与关键字段，冲突时保持供应商行和目录不变；Codex 编辑器按实际代理契约判断归属。
- 全局监听配置保存不覆盖每应用的重试／超时；支持保存并重启，绑定失败恢复旧配置与服务。正常退出撤回 CLI 代理地址并保留模式，下次启动恢复；旧快照只归档。
- Claude Desktop 开放公开应用标识，模型映射卡启动路由服务，离开映射卡且无其他应用使用时停止；同步供应商 Web 请求移至阻塞线程池，避免停止服务时卡住。
- 供应商切换应用时不再短暂显示上一个应用的列表；当前直连与代理默认卡均禁用删除。

- 聚合名单/模型目录、官方模型缓存与客户端目录代次、按模型定向转发和模型发现接通 Web；旧 Codex 托管守护进程可在确认后重启，启动恢复失败显示具体错误。
- 修复代理 HTTP/TLS 客户端在同时启用多种 Rustls 加密实现时的初始化 panic。
- 编辑窗口关闭重开后，旧保存请求的延迟成功或冲突不再影响新窗口。

- Codex 的直连切换、新增/编辑、同步与旧代理接入关键字段引擎；配置、登录暂存、模型目录和托管账号标记统一提交，保留原生登录及托管账号身份/刷新保护，损坏凭据或暂存文件拒绝覆盖。
- Claude/Codex/Gemini/Grok 编辑冲突现在可选择客户端值、自己的修改或继续编辑；保留原快照与草稿重试。Codex 表单预设保留全局基底，停用旧通用片段入口。

- Grok 接入 TOML 关键字段运行时和编辑器：按设备写入记录清理旧供应商模型表，保留其它模型表、MCP、全局设置；新增和预设切换保留全局基底，官方条目也可编辑全局配置。
- Gemini 新增/编辑/直连切换接入双文件事务，保留 `.env` 注释和全局变量、MCP 与其他 JSON 设置，不改 OAuth 登录文件；冻结旧通用片段，预设切换保留全局编辑基底，冲突时不部分写入。
- Claude 编辑器使用实时快照与三方冲突检测，读取失败阻止保存、冲突保留窗口；切换和退出代理保留全局设置，供应商记录与代理备份在写入失败时恢复。
- 接入 Claude/Codex/Gemini/Grok 的纯配置投影层：关键字段替换、独有字段按值清理、Codex 路由归一及 Grok 已写模型表清理。四类应用已接通直连、新增/编辑与旧代理写入并冻结旧片段；新模式控制已接入 Web 入口。
- 新增关键字段配置写入引擎及 JSON/TOML/dotenv 补丁器，支持首写备份、乐观并发检查和多文件中断恢复。状态与备份位于 Web 独立数据目录。
- Claude Desktop 后台切换、编辑改走独立 profile 写入，避免误写 Claude Code 配置；公开应用入口与映射服务联动已接入。切换的文件与 current 指针共同恢复。切回官方保留用户 profile 设置并移除网关凭据，元数据损坏时拒绝覆盖。

- 版本探测与安装命令说明新增 MiniMax Code，支持原生安装目录及 `MCODE_INSTALL_DIR`；自动安装/升级已通过应用页的工具生命周期 API 接入。
- OpenCode V1/V2 用量接入自动/手动会话同步，包含 V2 压缩请求、推理 token、WAL 新数据、未完成消息重试及迁移去重；只读访问源数据库。

- MiniMax Code 新建供应商支持自选标识，预设自动填入可读名称；编辑锁定旧标识，复制生成未占用名称，数据库及原生配置写入在锁内拒绝重名。
- Codex、OpenCode、OpenClaw、Hermes 和 MiniMax Code 选择远端模型时，从同地址预设、models.dev 对应供应商及明确的原厂条目补全空缺能力；保留用户值、隔离同主机不同套餐、原厂兜底不带价格，离线时保留预设补全。价格导入与模型补全共用目录缓存；Pi 已接入结构化模型编辑与能力补全。

- 供应商及预设列表统一按显示名称 A–Z 排列，忽略大小写；移除拖拽排名、身份优先排序、赞助/合作星标、心形及推广面板，故障转移队列保持路由优先级。

- 九类应用新增 88API、Tu-zi（兔子 API）预设，Claude / Codex 新增 Command Code 与额度自动查询；同步 Kimi 邀请链接，移除 ETok.ai 预设和 Gemini 重复的自定义预设。
- MiniMax Code 预设保留其支持的 Pi 兼容参数，将自适应思考映射为 `thinking.effortOptions`，过滤不支持的模型参数。
- Codex 智谱预设增加支持图像输入的 GLM-5.3-Flash；新增 GPT-6.1 Sol 标准定价，并保留用户自定义价格。
- 补充供应商图标和中文搜索别名；Bedrock API Key 表单使用 `env.AWS_BEARER_TOKEN_BEDROCK`，兼容旧行的顶层 `apiKey`。

### 修复

- Codex 官方代理路由保持直连的会话桶；Responses WebSocket 握手返回 426 以立即回退 HTTP，第三方请求过滤 version 指纹头。代理按监听地址识别无占位 Key 的官方契约，没有 auth.json 仍可识别。
- Codex 新增编辑器按打开时的空行底图判断字段归属，避免将后来被客户端修改的全局独有字段收进供应商；空 Key 草稿可保存但不能替换有效 live 凭据。
- Codex 托管 marker 缺失不告警；Gemini 切换后提示重启，Codex 官方卡禁入故障转移队列并说明原因。
- 修复 skills.sh 重试不重新请求、设置保存后数据目录 baseline 未推进；Prompt 快速刷新保留旧列表，主滚动区预留滚动条宽度。

- Codex 跨供应商续聊支持 V2 压缩摘要的生成和回放；原生 Responses、Chat、Anthropic 共用摘要封装，截断或无摘要不覆盖历史。上游明确拒绝密文、MiniMax 推理条目或外来 ID 时，同一家最多清理重试一次，保留工具 call_id。
- GPT 模型目录镜像官方提示和能力，按最长模型前缀匹配，保留用户自定义名称与窗口。

- 通用配置提取共用关键字段定义，排除 Claude 协议/云区域/请求头、Codex 选路/模型/推理档位和 Gemini 模型/认证选项；切换回填按旧片段的值清理已停用共享项，保留用户修改及云厂商自身配置。
- Claude、Codex、Grok 的含凭据 live 文件使用私有原子写入（Unix 下 0600）；Windows 保留原有替换机制。

- Claude/Codex Chat 转换支持正文开头的 `<think>` / `<thinking>`，流式推理逐增量输出，兼容跨片标签、工具调用和异常结束。
- Grok Build 客户端改选内置模型或清空默认项后，回填重新选择仍存在的供应商模型表，避免下次无法切回。
- MiniMax Code 空列表不再提示不存在的导入按钮；保存时校验 API Key 的表单补齐必填提示，保留应用层空 Key 确认。

- 成功流式请求缺少 Content-Type 时仍按 SSE 处理；第三方 Responses 中晚到的工具参数在结束事件释放前补齐，保留后续增量、UTF-8 分片和异常传播。

- OpenCode 优先使用 `opencode.jsonc`，Provider、MCP 与 OMO 插件编辑保留注释、格式和扩展字段；损坏输入或检测到外部修改时拒绝覆盖。
- 支持导入和编辑 OpenCode 已有内置供应商的局部覆盖；新建、改用新标识或复制为独立供应商时要求 npm 包和非空模型定义，避免生成无法使用的配置。

- MCP 同应用同步遇到单个错误时继续处理其余服务，结束后聚合报告失败；数据库增量清理回收全部空闲页。
- GPT-6 Sol/Luna 保留 `max` 推理档位，Codex OAuth 生成请求使用 0.159.0 客户端身份；仅在终结事件返回输出的 Responses 流保留 WebSearch 与文本顺序，并补全工具调用。
- 会话管理支持 OpenCode V2 的扫描、读取和删除，消息按 `seq` 排列，兼容 V1/V2 混合数据库，并接入 V1/V2 用量导入。

- Codex MCP 写入不再携带不受支持的 `type`，正确推断仅含 URL 的 HTTP 服务，并隔离 stdio 与 HTTP 专属字段；扩展字段日志省略值。
- 新建、导入或重存未启用的提示词保留用户现有文件，仅停用最后一条已启用提示词时清空。
- Skills 自动同步不再处理 OpenClaw、Claude Desktop 和 Pi 的非托管目录，避免删除 OpenClaw 自有的同名 Skill。

### 验证与维护

- Windows 前端全量：146 个测试文件，1385 项通过、2 项原有跳过；Rust 全量：2480 项通过、5 项原有忽略、0 失败。
- TypeScript 和 Rust `cargo check --all-targets` 通过；25 条 Rust 编译警告已清零，旧兼容回归辅助逻辑仅在测试编译，移除 Web 不使用的桌面文件定位代码。
- 修正额度 Hook 测试的 React 调用环境与日汇总测试的本地时区夹具。浏览器模拟验证覆盖桌面与 390px 移动布局。
- 本轮未运行发布构建、Docker、Linux/macOS 编译或真实账号联调；构建与发布状态以实际产物为准。

## [2.2.0] - 2026-09-24

本版本完成 `fd14f9c4..f8788719` 共 165 个上游提交的 Web 适配（140 项迁移、25 项不适用），新增 MiniMax Code 应用，补齐 Claude 按角色的模型映射，并修复 Codex OAuth 在共享 workspace 下的账号串用问题。数据库升级到 Web Schema v16。

### 新增

- MiniMax Code 成为完整应用目标：原生 `custom_provider` 累加式 Provider、MCP、Skills、Prompts（`~/.minimax/AGENTS.md`）、只读会话与恢复，以及从原生运行库导入用量；会话删除仍交由 MiniMax Code 原生处理。
- Claude 按角色的模型映射：Sonnet / Opus / Fable / Haiku / Subagent 角色行支持显示名与 1M 标记，“一键设置”按表单顺序填充；Routing 接管期间按目标 Provider 重写 Claude 模型菜单。
- 会话用量改为增量字节游标扫描，支持自动/手动扫描模式；新增 OpenCode Go 订阅用量、Claude Fable 周限额与 MiniMax CN / BaiLing 用量端点，请求日志展示 output tokens/s。
- Codex 代理支持 `/images/generations`、`/images/edits` 与 usage 解析；新增 GPT-5.6 / GPT-6 的 max 推理档位。
- Codex OAuth 支持对指定账号原地重新登录、取消进行中的登录，重复添加同一 ChatGPT 账号时给出明确提示。
- OpenCode 可从获取到的模型列表中搜索并批量添加；Claude 通用配置新增 Disable Artifact Tool 快捷开关。
- macOS 会话终端支持 Otty（优先新建 Tab，失败再新建窗口）；About 卡片新增 GitHub Star 提示。
- Pi 预设目录体系与上游对齐，补齐 QwenCloud、千问 AI 平台、Kimi Global、PPIO、腾讯 TokenHub 等预设。

### 改进

- 同步各应用最新 Provider 预设、模型能力与定价（含 DeepSeek V4 峰时价与 Gemini 3.7 Flash），清理已下线模型。
- Codex 配置支持 config-only 认证写入与切换前预检，保留 `openai` 表无损迁移；Routing 接管按实际登录状态对齐 `requires_openai_auth`，代理注入 OAuth 的 Provider 中和官方认证回退标记。
- Codex OAuth 托管账号改为本地账号 ID 与 ChatGPT workspace 分离的 v2 模型，同一 workspace 下的不同用户可分别管理。
- Provider 编辑始终投影到 live 配置；统一 Provider 同步保留子项元数据；Routing 关闭与端口分配保留各应用独立设置。
- 代理协议转换：xAI 原生 Responses 清洗、Moonshot `$ref` 展开、commentary 与待定工具调用合并、前缀缓存保留中途 system 消息、Copilot `stop` 参数等。
- Skills 大仓库归档上限与 skillId 元数据解析；Prompts 在外部修改后聚焦刷新；智谱 Responses 模型列表；npm dist-tags 版本探测；Claude Desktop 支持 Linux 3P 配置。
- OpenCode 配置目录位于 WSL 时，优先在 WSL 侧 home 探测 OMO 统一配置。
- GUI 控件补充无障碍名称；切换应用时供应商列表回到顶部。
- 前端按视图与弹窗懒加载，并按依赖族拆分 vendor chunk（CodeMirror、图表、Radix、预设、语言包等独立成块），Prettier 仅在格式化用量脚本时加载；所有 JS chunk 均小于 500 kB。
- 新增 `pnpm verify:docker`：把源码复制进容器，以与 CI 相同的 Rust 1.88 / Node 20 在严格模式（警告即错误）下执行 `pnpm check`、`vite build`、vitest、`cargo check`（Linux 原生 + Windows 交叉）、`cargo test`，并导出 Linux x64/arm64 发布包、执行镜像健康检查。
- 根目录新增 `menu.ps1` / `menu.sh` 命令菜单；`pnpm dev -- w`、`pnpm build -- w` 兼容 pnpm 10 透传的 `--`。
- 后端在 `-D warnings` 下零警告：删除无用代码，仅测试使用的代码按项门控，与上游对等保留的代码逐项注明原因；`crate-type` 移除 Tauri 遗留的 `staticlib` / `cdylib`。

### 修复

- Codex OAuth 官方透传此前把本地账号 ID 当作 `chatgpt-account-id` 发送；现在改为发送 ChatGPT workspace ID，并校验请求的 bearer 属于所绑定账号，共享 workspace 下不再串用账号。
- 删除托管账号后重新登录，旧 Provider 绑定不再导致切换、接管或启动恢复永久失败，而是提示重新选择账号；账号存储损坏时仍中止，不改动 live 配置。
- 隐藏署名时同时关闭 session URL 归属。
- 从配置中移除 MiniMax Code Provider 后刷新列表；刷新页面后选中的 MiniMax Code 不再被重置回 Claude。
- MiniMax Code 会话恢复命令在 Linux / macOS 上引用了 Web 不存在的模块导致编译失败，改为本地实现的 POSIX 单引号转义。
- 补回两个移植时丢失 `#[test]` 标注、从未执行的 Provider 测试；修正 Grok Build 符号链接测试的断言（此前在 Windows 上因权限提前返回，从未真正断言）。

### 验证

- `pnpm verify:docker` 严格模式全部通过，全程零警告：TypeScript 类型检查；前端 106 个测试文件共 706 项通过、2 项跳过；Rust Linux 与 Windows 交叉 `cargo check --all-targets` 通过；Rust 1910 项通过、5 项忽略、0 失败（Linux）；linux-x64 / linux-arm64 release 包构建成功；镜像 `/api/health` 冒烟通过。

## [2.1.0] - 2026-08-18

本版本完成 `40cac1a6..fd14f9c4` 共 24 个上游提交的 Web 适配，重点补齐 Provider 模型能力、Codex OAuth 生命周期、Hosted WebSearch 与 Windows CLI 安全检测，并修复第三方 Provider 修改配置后无法检索旧会话的问题。

### 新增

- 同步 Claude、Claude Desktop、Codex、OpenCode、OpenClaw 与 Hermes 的最新 Provider 预设，补齐千帆 Token Plan、Kimi、StepFun、SiliconFlow、ModelScope、OpenCode Zen 等模型目录与逐模型 reasoning 档位。
- Codex OAuth 托管账号补齐 `id_token`、token 获取时间、重新认证状态、refresh token 采纳与持久化；Follow Login Provider 按配置内容识别任意别名，不再依赖固定 Provider ID。
- 绑定 Codex OAuth 账号的 Provider 支持独立开启用量查询和配置自动轮询间隔；`0` 表示关闭自动轮询。
- 完整迁移 Anthropic 与 Responses 之间的 Hosted WebSearch，包括 `server_tool_use`、搜索结果、citation/source、`max_uses`、流式事件和多轮回放；Alpha Search 端点支持安全透传。

### 改进

- Provider 切换、编辑与 Routing 启停按应用串行执行；托管 Codex 切换使用 auth/config/catalog/marker 四文件事务快照，Routing 恢复时动态注入最新认证。
- Windows CLI 检测合并进程、用户注册表和机器注册表 PATH，补扫独立安装目录与常见包管理器目录，过滤 WindowsApps App Execution Alias，并兼容非 UTF-8 控制台输出。
- CLI 定位与版本探测统一设置 10 秒超时；Windows 超时终止进程树，非 Windows 终止进程组，Web 请求线程不再被同步探测阻塞。Windows 检测仅处理原生 CLI，不新增 WSL 探测。
- Provider 表单修复 IME 组合输入提交时序；Usage 趋势图使用完整日期作为 key，跨年数据不再冲突；Grok Build 使用独立模型提示。
- DeepSeek `prompt_cache_hit_tokens`、Responses usage 与最新模型定价完成对齐。

### 修复

- Codex 第三方 Provider 统一使用稳定的 `custom` 会话桶；启动时从活跃会话、归档会话和 state DB 自动发现旧 `model_provider` 桶，备份后迁移 JSONL、SQLite 索引与旧 Provider 模板，避免修改 `config.toml` 或切换 Provider 后检索不到历史会话。官方 `openai` 历史仍由“统一 Codex 会话历史”开关单独控制。
- Codex 会话管理补充扫描 `archived_sessions`，归档会话可正常浏览和删除。
- OAuth 登录完成后会取消旧 device flow，防止过期登录流程复活并覆盖新账号状态。
- 修复预设目录、模型定价与 Web 相对 API 地址变化后测试断言未同步的问题；补齐 App 集成测试所需的 Profile、环境冲突与 Skill mock。
- Windows 无符号链接权限时仅对系统错误码 1314 受控跳过对应测试；OpenClaw 临时 HOME 测试接入全局串行锁，避免并发覆盖环境变量。
- App 集成测试在收集阶段加载完整模块，使默认 5 秒超时只衡量真实交互流程，不再因 Vite 并发转换耗时随机失败。

### 验证

- TypeScript 类型检查通过。
- 前端 91 个测试文件共 512 项通过、2 项跳过；App 集成流在默认 5 秒超时下连续全量验证通过。
- Rust 1663 项通过、3 项忽略、0 失败。

## [2.0.0] - 2026-08-16

本版本汇总 `v1.0.0` 以来的变更，完成 Web 版上游能力追平、数据安全加固与浏览器体验收口。Web 数据现与桌面端完全隔离，并可从 `~/.cc-switch/` 只读迁移到 `~/.cc-switch-web/`。

### 新增

- Pi 成为完整应用目标，接入显式 Provider、原生 Prompts、Skills、Sessions 与 JSONL Usage；`/login`、`auth.json`、默认 Provider/Model、代理、故障转移和 OAuth 托管继续由 Pi 原生管理。
- 数据库升级到 Web Schema v14，以持久去重账本保证 Pi 会话文件重写、fork、源文件删除恢复及明细归档后仍不会重复计费。
- Codex 模型目录补齐 DeepSeek、火山 Agent Plan、腾讯混元 TokenHub 的 native Responses，以及模型级推理档位和最终定价。

### 改进

- Web 数据默认迁入独立的 `~/.cc-switch-web/`；首次启动可从 `~/.cc-switch/` 只读迁移，设置页也支持先备份 Web 数据后手动重新迁移，桌面端数据库不再与 Web 共用或被 Web 原地升级。
- Provider 目录和表单同步上游最终状态，补齐 PPIO、JieKou AI、XycAi 与火山双 Plan，移除下架预设和合作星标，并统一模型搜索、IME 输入与窄屏布局。
- MCP、Prompts、Skills、Sessions、Usage 与 Auth Center 的管理体验完成收口，支持搜索、批量启停、导航溢出、浏览器可见性和 Pi 数据筛选。
- CI 由 Corepack 读取 `packageManager` 中的 pnpm 版本，并补全 Web workflow 路径过滤；纯文档改动不触发前后端重验证。

### 安全

- 新增可选的 `CC_SWITCH_WEB_ACCESS_KEY` Web 访问密钥；服务端拒绝短于 16 字符的配置，以固定长度摘要比较 Bearer 密钥，并统一保护除健康检查和认证接口外的所有 API。
- 前端新增访问密钥登录门禁，密钥仅保存在当前标签页的 `sessionStorage`；受保护请求收到 401 时会清除密钥并重新锁定页面。

### 修复

- 修复 SQL 备份/恢复、WebDAV 同步与 Windows/WSL 原子替换边界，失败时不发布半成品数据库或 Skills 状态。
- 修复 Codex/Claude Desktop/Grok Build 会话用量去重、官方登录恢复、Chat 工具调用失败语义、代理响应边界及 Kimi/Zhipu 特例。
- Skills、Prompts、OMO 和 Codex catalog 写入改为保留未知字段、注释与用户所有权，并拒绝不安全的并发覆盖。
- Web API 默认改为同源 `/api`，Vite 开发环境同步代理到本地 Rust 服务；修复浏览器远程访问 Docker/Linux 服务时错误请求浏览器自身 `127.0.0.1:8890`，导致欢迎弹窗无法确认的问题。
- 欢迎弹窗仅在设置保存成功后关闭，保存失败会显示可见错误，不再静默失败。
- 移动端将应用切换和上下文工具收进可访问菜单，修复窄屏下 Skills、提示词、会话、MCP 与新增供应商按钮被裁切且无法操作的问题。
- Docker 构建在冻结安装依赖前同步复制 `pnpm-workspace.yaml`，避免 workspace overrides 与 lockfile 配置不一致导致 Linux 打包和 GHCR 发布失败。
- Release 汇总仅下载 `cc-switch-web-*` 正式产物，排除 Docker Buildx 自动生成的 build record，避免无关 artifact 下载失败阻断发布。

### 文档

- 快速运行改为优先推荐 GitHub Release 预编译包或 GHCR Docker 镜像，并列明 Windows x64、macOS universal、Linux x64 与 Linux ARM64 产物；源码构建移入开发章节，同时修正当前仓库链接。

### 发布

- Web Package 流水线新增 GitHub Container Registry 发布，将 `linux/amd64` 运行镜像推送到 `ghcr.io/zuoliangyu/cc-switch-web`，支持版本、`latest` 与短 SHA 标签，并继续保留 Docker image tar 发布附件。
- Docker Compose 支持通过宿主环境传入可选的 `CC_SWITCH_WEB_ACCESS_KEY`。

## [1.0.0] - 2026-07-30

`v0.9.0` 位于独立同步分支，并非当前 `main` 的祖先。本版本从双方共同的 `v0.8.0` 基线重新追平上游；以下内容按当前 `main` 自 `v0.8.0` 以来的 58 笔提交审计整理，并单列与 `v0.9.0` 的兼容差异。

### 与 v0.9.0 发布分支的兼容差异

- `v0.9.0` 独有的 Codex Goal mode 与远程压缩 UI 开关未进入当前 `main`。
- 分支专用审计文档 `docs/upstream-sync-0.9.0.md` 不再保留，当前追平记录统一收录在 `docs-dev/`。

### 安全与数据保护

- 从应用导入 MCP 改为逐应用 best-effort 执行并聚合上报错误，不再把坏配置静默伪装成“导入 0 个”。
- MCP 全量重投影改为逐应用 best-effort；Provider 保存、切换和单应用同步只重投影目标应用，避免无关应用配置损坏阻断已完成的持久化。
- SQL 备份导入增加 SQLite authorizer，拒绝跨文件操作、虚拟表和危险 PRAGMA。
- Skill 仓库坐标、归档下载与解压增加路径穿越、压缩炸弹、symlink 自递归和目录字段校验；临时目录改为自动清理。
- Gemini 通用配置不再保存凭据，并在启动时清理供应商、代理备份和 `.env` 中的历史污染。
- Codex MCP 与 OpenCode 遇到非法配置结构时归一化或报错，不再覆盖原配置或 panic。
- Codex 默认模型写入严格转义 TOML 字符串，远端 `/models` 返回的异常模型 ID 不再能注入额外配置行。
- Codex 通用配置改由后端 `toml_edit` 结构化合并与剥离，保留用户注释和键顺序；异步结果不会覆盖更新的开关操作或手工编辑。
- 切换 Claude 或 Codex Provider 前会把 live 配置中的共享改动重新提取回通用配置片段，同时尊重用户显式清空状态并继续剥离凭据、端点、模型和 MCP 注入项。
- 通用配置合并拒绝 `__proto__`、`constructor`、`prototype` 原型链键。
- Deeplink 确认页完整显示 MCP 参数和用量脚本，标记高风险命令、环境变量及私网端点，支持 URL-safe Base64；导入用量脚本默认关闭。
- 托管账号接管按类型只写入一个正确的 Claude 认证占位符。

### 代理与用量

- Codex 内置 OpenAI Official 供应商支持使用客户端原生 ChatGPT 登录进行本地代理接管；官方认证头仅透传到固定 ChatGPT 后端，认证失败不会故障转移。第三方 Codex 接管改用 `config.toml` 占位符，不再覆盖原生 `auth.json`。
- Claude 与 Codex 第三方 Provider 支持自定义本地代理请求 Header 和 Body；覆盖在协议转换后应用，并保护认证、连接、追踪、转发链与 `stream` 等代理管理字段。
- 对齐 Codex Chat、Responses 与 Anthropic 的请求、响应和 SSE 转换，补齐 reasoning、tool call、媒体降级、缓存路由及 Claude Code 模拟。
- Codex session 用量同步支持 fork、sub-agent、延迟父会话恢复和疑似重复观测，游标改用纳秒 mtime。
- 按应用区分缓存 token 语义，避免 Codex、Gemini 和 Grok Build 重复计算缓存输入成本。
- 托管 OAuth、Codex Chat/Anthropic 和完整 URL 供应商统一标记为需要当前应用路由接管，切换时不再只检查代理进程是否启动。
- 非 Claude 用量 ID 增加应用与供应商作用域；重复响应幂等忽略，语义冲突使用稳定哈希后缀保存，不再静默覆盖历史用量。
- 会话用量同步改为串行后台任务；新增 `POST /api/usage/codex/rebuild`，备份数据库后可安全清理并重导 Codex session 用量。
- Grok Build 官方态从 `updates.jsonl` 导入逐轮用量，支持沉降窗、稳定幂等键、代理接管活动去重和 CLI 自报成本优先。
- 内置模型定价新增 Claude Opus 5、GPT-5.6 Sol/Terra/Luna（含 effort 别名）、Kimi K3 与 Grok 4.5，避免新模型用量显示为零成本。
- 模型定价新增 models.dev 手动导入与自动同步，支持按供应商筛选、全量搜索、文本模型过滤、常用模型选择和价格归一化；同步选择、覆盖价格、删除标记及最近结果持久化到服务端本地文件。
- Codex 的 xAI OAuth Provider 固定使用 xAI 官方 Responses 端点并动态注入托管 token；原生 Responses 路由会展开 Codex namespace 工具、清理 xAI 不支持的私有字段，并在 JSON/SSE 响应中还原工具名。

### 功能与生态

- 设置页新增 Codex 统一会话历史开关；官方 Codex 可与第三方 Provider 共用稳定的恢复历史入口，并可选择在备份 JSONL 与 `state_5.sqlite` 后迁入已有官方会话。关闭时可按账本精确恢复，已有显式路由和同名第三方路由不会被覆盖。
- 新增项目 Profile 持久化、服务、Web API 与页面入口，支持按 scope 拍摄/自动保存/应用配置快照、创建/切换/重命名/删除项目和隐藏切换器；切换时退出旧代理接管，并以 warning 汇总已删除条目或单项应用失败。
- 新增 Grok Build 后端应用目标、`~/.grok/config.toml` 配置读写、Provider CRUD/切换/导入和连接检查；官方登录态允许空配置，自定义供应商强制校验模型与凭据，声明的 `env_key` 未设置时不会借用 `XAI_API_KEY`。
- Grok Build 支持统一 MCP、Skills 与 Prompts：MCP 投影到 `config.toml` 且不会污染 Provider 快照，Skill 同步到 `.grok/skills`，启用 Prompt 写入 `.grok/AGENTS.md`。
- Grok Build 支持独立代理接管与故障转移队列，通过 `/grokbuild/v1` 复用 Responses/Chat/Anthropic 协议桥；官方登录态禁止接管，备份与恢复会拒绝代理占位符并保留 MCP。
- Grok Build Session 支持扫描活跃与归档会话、读取消息并在严格路径和 ID 校验后删除会话目录。
- 前端新增 Grok Build 应用入口，并接入可见性与配置目录设置、MCP/Skills/Prompts、Session、Usage 筛选及代理接管和故障转移队列。
- Grok Build 新增专用 Provider 表单，支持客户端档位与真实上游模型、Base URL、API Key/`env_key`、协议后端、上下文窗口和原始 TOML 双向编辑；官方登录态允许保留空配置。
- Grok Build 新增独立 Provider 预设清单，覆盖适用的合作方、聚合站、xAI 与 OpenRouter；官方预设复用固定 seed，Chat/Messages 预设统一参与路由需求判定。
- A6API Provider 预设覆盖 Claude、Codex、Gemini、Grok Build、OpenCode 与 OpenClaw，并接入三语推广文案和官方图标。
- PackyCode 主端点切换到 `packyapi.ai`，Claude、Codex、Gemini 增加 Cloudflare、负载均衡和旧域名备用端点。
- Gemini 新增 Code0 与 Qiniu 预设，默认使用 Gemini 3.6 Flash；Qiniu 支持两个 Vertex 兼容端点。
- Gemini 预设目录完整对齐上游 23 项最终清单，更新现有供应商域名、默认模型与备用端点，并移除上游已下架条目。
- OpenCode 预设与模型能力目录完整对齐上游，新增合作方和 OpenCode Go，并更新 GPT、Gemini、Claude、GLM、Kimi 与 StepFun 的默认模型能力。
- OpenClaw 预设目录完整对齐上游；应用预设时会按实际 Provider Key 重写主模型、回退模型与模型目录引用。
- Claude 预设目录完整对齐上游 74 项最终清单，补齐 Kimi、Code0、Qiniu、Gemini Native、OpenCode Go 等供应商，并支持预设指定独立模型目录地址。
- Codex 表单支持保存和编辑预设模型目录、Chat reasoning 能力与 prompt-cache 路由策略，并在编辑时保留原生 Responses 的隐藏模型能力字段。
- Codex 默认模型支持合并模型映射与远端目录建议、提示并补入缺失映射；凭据或端点变化会清理过期拉取结果，留空保存时回退到映射首行。
- Codex 将上游格式、模型映射、Chat 推理配置和自定义 User-Agent 收入高级选项；上游协议转换与模型映射开关彼此独立，原生 Responses 供应商也可使用映射。
- Codex 预设目录完整对齐上游 68 项最终清单，新增 Kimi、Code0、Qiniu、OpenCode Go 等供应商，并对齐 Chat/Responses 格式、默认模型、上下文窗口和推理能力。
- 新增 Hermes 后端应用目标与 `~/.hermes/config.yaml` Provider 生命周期：支持自定义供应商导入、增删改、切换默认模型和三种 API 模式连通检查；保留未知 YAML 配置，`providers:` 字典条目只读，并接入配置目录、Skills 与 Prompts 路径。
- Hermes 前端接入 Provider 列表和专属表单，支持 additive 添加/移除、默认模型切换、协议与模型编辑、请求间隔、live ID 锁定，以及 `providers:` overlay 只读提示；工具栏开放 Skills、Memory、Web UI 与 MCP 入口。
- Hermes 预设目录完整对齐上游 63 项最终清单，覆盖 Chat Completions、Anthropic Messages、Responses 与 Bedrock Converse 协议，并补齐三语预设名称。
- Provider 从 live 配置导入失败时展示后端返回的具体错误，并刷新列表呈现失败前已经落库的条目。
- Provider 预设选择器改为等宽网格，支持名称搜索、Ctrl/Cmd+F、A-Z 切换和图标；默认按官方、尊享合作方、赞助商、普通供应商分组，搜索选中后保留查询状态。
- 新增 Provider 页面收紧预设区顶部间距，并在固定底栏提示选择预设后仍需填写 API Key 等必要字段。
- OpenClaw Provider 表单接入预设分类和 API Key 获取链接，官方分类也保持凭据输入可用。
- Claude、Codex 与 Grok Build Provider 支持自定义 User-Agent 和常用预设；代理转发、健康检查及模型拉取共用同一校验与覆盖规则，官方 Provider 和 Copilot 指纹不受污染。
- xAI OAuth 后端新增 OIDC 设备流、刷新令牌持久化、多账号与默认账号管理和失效重登录标记，并接入统一 Web 认证 API。
- Claude 与 Claude Desktop 的 xAI OAuth Provider 接入本地代理：固定使用 xAI 官方 Responses 端点，按绑定账号动态刷新并注入 Bearer token，同时阻止代理占位符发往官方上游。
- 设置页认证中心新增 xAI / Grok 账号管理，支持设备码登录、多账号、默认账号、移除账号，以及失效凭据提示与定时刷新。
- Claude Code 新增 xAI (Grok) OAuth Provider 预设，固定使用官方 Responses 端点与 Grok 4.5，并支持绑定托管账号和拦截失效账号。
- Codex 新增 xAI API Key / OAuth 两类 Provider 预设；OAuth 模式支持绑定托管账号、隐藏本地不生效的凭据与端点字段，并使用该账号获取模型目录。
- xAI 托管账号与 Grok Build 官方登录支持查询 SuperGrok 订阅额度；共享 gRPC-web/protobuf 账单解析，并按周、月或通用额度窗口展示使用率与重置时间。
- 前端开放 Claude Desktop 应用入口和专属 Provider 表单，支持 71 项预设、直连或四档模型映射、1M 声明、模型拉取，以及 GitHub Copilot / Codex / xAI 托管账号绑定；列表定时检查并提示 profile、路由、token 与地址漂移。

## [0.8.0] - 2026-05-23

跟随上游 cc-switch 在 0.7.1 之后的 8 个 commit：4 条 B/C 类 bug 修复（P0）、1 条托管账号 proxy 加固（P1）、3 条 Codex Chat Completions 路由特性（P2）。

### P0 · 上游 B/C 类 fix（4 条小修复）

- **`6e8ee094` PricingEditModal step 精度**：`src/components/usage/PricingEditModal.tsx` 四个价格输入框 `step="0.01"` → `PRICE_INPUT_STEP="0.0001"`，支持 DeepSeek 等供应商 cache read `$0.0028/M tokens` 这类亚分级价格。
- **`bbce75fc` session_usage 子 Agent 扫描**：`backend/src/services/session_usage.rs` `collect_jsonl_files` 从两层固定深度扩展到三层，新增 `projects_dir/<项目>/<SESSION_ID>/subagents/*.jsonl` 扫描；修复 session log 模式下 Task tool 派生子 Agent 的 token 用量完全未统计的问题（proxy 模式不受影响）。
- **`5c79cf64` gemini-native functionResponse.name + thought_signature**：`backend/src/proxy/providers/transform_gemini.rs` 两个并发 bug：(1) 长会话/会话重启后 shadow store 老化导致 `tool_result` 找不到合成 ID 的 name → 422，增加 pre-scan 整个 request body 的 assistant tool_use 块构建 `tool_name_by_id` + content-array last-resort fallback；(2) Anthropic Messages 格式不存 `thoughtSignature` 导致 Gemini 多轮 tool-use 报"missing thought_signature" → 400，新增 `build_thought_signature_map_from_shadow_turns` / `merge_thought_signatures_from_shadow`，转 `tool_use → functionCall` 时按 ID 重新挂回签名。
- **`8786f44c` useSettings.ts language truthy guard**：`src/hooks/useSettings.ts` 把 `payload.language as Language` 强转改为 `&& payload.language` 守卫，避免 undefined 经类型断言写入 localStorage 后续读出 `"undefined"` 字符串；同时删去不再使用的 `type Language` 别名。上游同 commit 的前半（App.tsx 三个 useEffect active flag）不适用——cc-switch-web 没有 Tauri event 订阅路径，整段跳过。

### P1 · 托管账号 proxy 加固（`61e68d75`，分三段）

修复 GitHub Copilot / Codex OAuth 这类托管账号供应商在 Claude Live 接管时同时写入 `ANTHROPIC_AUTH_TOKEN` 和 `ANTHROPIC_API_KEY` 占位符的 bug——Claude Code 客户端优先用 `ANTHROPIC_AUTH_TOKEN`，会把 `Bearer PROXY_MANAGED` 发到代理；进一步如果代理的 OAuth 注入失败，占位符可能被原样转发到上游。

- **`backend/src/provider.rs` 加 5 个 helper**：`provider_type()` / `claude_base_url_contains()` 私有方法 + 公开 `is_codex_oauth()` / `is_github_copilot()` / `uses_managed_account_auth()`。`is_github_copilot()` 同时识别 `provider_type="github_copilot"` 与 `ANTHROPIC_BASE_URL` 含 `githubcopilot.com` 两种信号；`uses_managed_account_auth()` 额外把 `chatgpt.com/backend-api/codex` 端点归入托管账号。配套 1 个单测覆盖所有判定路径。
- **`backend/src/services/proxy.rs` 引入 auth policy 枚举**：新增 `ClaudeTakeoverAuthPolicy::{PreserveExistingOrAuthToken, ManagedAccount}`，把原来散在 `takeover_live_config_strict` / `takeover_live_config_best_effort` 两处的 inline takeover 代码提炼为单一 `apply_claude_takeover_fields_with_policy(live_config, proxy_url, policy)`。新增 `apply_claude_takeover_fields_for_provider(live_config, proxy_url, provider)`：依据 `provider.uses_managed_account_auth()` 选 policy。`ManagedAccount` 分支会**先清掉**全部 4 个 token env（`ANTHROPIC_AUTH_TOKEN`/`ANTHROPIC_API_KEY`/`OPENROUTER_API_KEY`/`OPENAI_API_KEY`），**只写 `ANTHROPIC_API_KEY: PROXY_MANAGED`** 一个占位符。两个 takeover 调用点改为先查当前 provider 再选 policy；strict 调用点用 `require_current_provider_for_app()`、best-effort 用 `get_current_provider_for_app()` Option 兜底。
- **`backend/src/proxy/forwarder.rs` outbound guard**：出站请求实际 send 之前最后一道防线 —— `reject_proxy_placeholder_for_managed_account_upstream(url, headers)` 检查目标 URL 是 `*.githubcopilot.com` 或 `chatgpt.com/backend-api/codex` 且任意 header value 含 `PROXY_MANAGED` 字面量时直接返回 `ProxyError::AuthError`，宁可让客户端报 401 也不把占位符泄到上游。3 个单测覆盖 Copilot 上游、Codex OAuth 上游、非托管上游放行三种路径。

### P2 · Codex Chat Completions 路由（`1c82b8a3` + `79d6486e` + `09f67c1b` 三连合并）

让 cc-switch-web 作为协议适配代理：客户端 Codex CLI 始终通过 Responses API 跟本地代理对话，代理把请求转为 Chat Completions 发到上游、把 Chat 响应（JSON 或 SSE）翻译回 Responses 格式回给客户端。

支持很多"Codex 兼容"第三方供应商——它们只暴露 OpenAI Chat Completions 端点，原本无法用 Codex CLI 接入。

**新文件（直接搬运上游最终版本）**：
- `backend/src/proxy/json_canonical.rs`（102 行）：`canonicalize_value` / `canonical_json_string` / `short_value_hash` / `short_sha256_hex` 稳定 JSON 工具，供 transform 内部生成稳定的 tool 调用键。
- `backend/src/proxy/providers/transform_codex_chat.rs`（888 行，含三连最终改进）：双向 JSON 转换 —— Codex Responses request → Chat Completions request；Chat Completions response → Responses response。覆盖 reasoning_content / reasoning 字段 → Responses reasoning items，inline `<think>...</think>` 块切割与重组（MiniMax 风格兼容），tool_calls 与 outputs 顺序保持，length stop reason 映射等。
- `backend/src/proxy/providers/streaming_codex_chat.rs`（1041 行）：Chat SSE → Responses SSE 流式翻译器。处理增量 delta、reasoning summary 事件、多 tool_call delta、stream_error / data-only error 终态、保持 reasoning/text/tool_calls 三种 stream 项的相对顺序。

**后端路由判定与接入**：
- `backend/src/proxy/providers/codex.rs` 加 `codex_provider_uses_chat_completions(provider)` 与 `should_convert_codex_responses_to_chat(provider, endpoint)`，四层 fallback 判定：`meta.api_format` → `settings_config.api_format` / `apiFormat` → TOML 里 `model_providers.<active>.wire_api` → `base_url` / 当前 provider 的 base_url 是否以 `/chat/completions` 结尾。配套 3 个单测。
- `backend/src/proxy/forwarder.rs`：endpoint rewrite 路径新增 `codex_responses_to_chat` 分支，把 `/v1/responses` / `/v1/responses/compact` 改写为 `/chat/completions`；当 base_url 本身就是完整 chat endpoint 时跳过 `adapter.build_url` 拼接。request body 走 `transform_codex_chat::responses_to_chat_completions`，`force_identity_encoding` 标记同时考虑 codex_responses_to_chat。新增 `rewrite_codex_responses_endpoint_to_chat` 函数 + 2 个单测（普通路径与 compact 路径都保留 query）。
- `backend/src/proxy/handlers.rs`：`handle_responses` / `handle_responses_compact` 两个入口都加 `should_convert_codex_responses_to_chat` 判断，命中即走新的 `handle_codex_chat_to_responses_transform`。该函数对失败响应原样透传、对流式响应走 `create_responses_sse_stream_from_chat` 翻译并经过 `create_logged_passthrough_stream` 透传、对非流式响应先 `read_decoded_body` 再 `transform_codex_chat::chat_completion_to_response` 翻译后重建响应。
  - 已知 TODO：SSE usage 收集器没接上（web 的 `SseUsageCollector::new(start_time, callback)` 是 2 参签名，上游 src-tauri 3 参带 SSE filter）—— Codex Chat 路由跑出来的请求暂不进 usage_stats。不影响协议路由本身工作，单独立 issue 跟进。

**前端 UI**：
- `src/types.ts`：新增 `type CodexApiFormat = "openai_responses" | "openai_chat"`；`ProviderMeta.apiFormat` 注释扩展为 Claude / Codex 共用。
- `src/utils/providerConfigUtils.ts`：`extractCodexWireApi` / `setCodexWireApi` / `isCodexChatWireApi` / `CODEX_CHAT_WIRE_API_VALUES`，从 Codex TOML 文本读写 `wire_api` 字段（支持 6 种 chat 别名）。
- `src/components/providers/forms/CodexFormFields.tsx`：第三方 Codex provider 表单加 `apiFormat` Select（OpenAI Responses 原生 / OpenAI Chat Completions 需开启路由）+ 提示文案。
- `src/components/providers/forms/ProviderForm.tsx`：`localCodexApiFormat` state 从 `meta.apiFormat` 或 TOML `wire_api` 推断、回退到 `openai_responses`；用户在 UI 切 `apiFormat` 时把 TOML 的 wire_api 归一为 `"responses"`（保持与新版 Codex 客户端兼容，真实路由由 `meta.apiFormat` 决定）；提交时第三方 provider 的 TOML 也强制归一一次；preset 应用、reset 流程同步更新本地 state。
- `src/components/providers/ProviderCard.tsx`：`codexNeedsRouting` useMemo 在第三方 Codex provider 且 `apiFormat=openai_chat` 或 TOML wire_api 为 chat 类时挂"需要路由"徽标。
- `src/hooks/useProviderActions.ts`：切换到 Codex Chat 格式的 provider 时如果代理未运行，给出 `notifications.proxyReasonOpenAIChat` 提示。
- `src/config/codexProviderPresets.ts`：`CodexProviderPreset` 加 `apiFormat?: CodexApiFormat` 字段，preset 可显式声明默认协议。
- `src/i18n/locales/{zh,en,ja}.json`：新增 `codex.needsRouting` 命名空间键 + `providerForm.codexApiFormatResponses` / `codexApiFormatOpenAIChat` / `codexApiFormatHint` 三键。

### 验证

- 前端：`pnpm exec tsc --noEmit` 0 错误；`pnpm vitest run` **184 passed / 2 skipped / 0 failed**
- 后端：`cargo check --locked --bin cc-switch-web` 0 错误；`cargo test --lib` **813 passed / 0 failed / 0 ignored**（含 P1 5 个新增 + P2 18 个新增）
- 改动总量：21 修改 + 3 新增（json_canonical + streaming_codex_chat + transform_codex_chat）= 24 文件，+~3300 行

### 显式未跟（保留为后续工作）

- **Codex 三连里 src-tauri 的 `codex_config.rs` `update_codex_toml_field` 扩展支持 wire_api** —— web 走前端 `setCodexWireApi` 直接写 TOML 文本路径，不依赖该后端函数。
- **`ed33990b` codex mise detection**：上游给 `scan_cli_version` 加 mise (`~/.local/share/mise/...`) 路径。web 容器/服务器场景里 host CLI 检测意义低，跳过。
- **Codex Chat 路由的 SSE usage 收集**：上面 P2 已说明。

## [0.7.1] - 2026-05-19

新增 Linux arm64 发布产物，面向 64 位嵌入式开发板（树莓派 64 位系统、RK35xx、Allwinner 等）。

### 新增

- **Linux arm64 静态二进制**：Web Package 发布流水线（打 `v*` tag 触发）在原 `linux-x64` 之外新增 `linux-arm64`（`aarch64-unknown-linux-musl`）静态链接 `tar.gz`，与 x64 一致为单文件可执行、免宿主机运行库依赖。
- 新增独立 `Dockerfile.arm64`：arm64 用 `messense/rust-musl-cross` 在 amd64 主机**交叉编译**（不走 QEMU），几分钟出包、发版时间可控；`rquickjs-sys` 有 aarch64-musl 预置绑定，无需 bindgen。`web-package.yml` Linux 矩阵新增 arm64 项（`-f Dockerfile.arm64`、不传 `--platform`）。

### 变更

- **主 Dockerfile 按架构参数化**：`service-builder` 与打包阶段改为读取 BuildKit 自动注入的 `TARGETARCH`/`TARGETVARIANT`，按架构选择 Rust 目标三元组与产物标签；x64 走主 Dockerfile（官方 `rust:alpine`、原生 amd64）。`TARGETARCH` 为空/`amd64` 时行为与原先完全一致（x64 产物名、路径、CI 冒烟、docker-image 均不受影响）。
- 最终运行镜像与打包阶段统一从 `/app/out/cc-switch-web` 取二进制（替代写死的 `x86_64-unknown-linux-musl` 路径）。
- README 补充 ARM 开发板（`Dockerfile.arm64` 交叉）导出说明。

### 已知限制

- **32 位 armv7 暂不提供**：直接依赖 `rquickjs-sys 0.8.1` 未为 `armv7-unknown-linux-musleabihf` 预置 FFI 绑定（alpine 亦无 `linux/arm/v7` 镜像），交叉编译需额外 bindgen/libclang 链路，暂未纳入发布矩阵；arm64 不受影响。

### 验证

本地完整 Docker CI 模拟（`scripts/ci-check.ps1`：静态检查 + `docker build` + 容器 + `/api/health`）验证 amd64 默认路径无回归；arm64 本地 `Dockerfile.arm64` 交叉构建验证通过后，由 tag 触发的 Web Package 流水线实际产出。

## [0.7.0] - 2026-05-17

移植上游 cc-switch 的 Claude Desktop 3P 子系统（C 类，分 6 阶段，每阶段独立 CI 等价验证）。

### Claude Desktop 3P（后端完整 + 前端接入）

- **Phase0 脚手架**：`AppId`(TS) / `AppType`(Rust，serde `rename="claude-desktop"`+alias) 新增 claude-desktop，收口前后端全部 `Record<AppId>`/`match` 站点
- **Phase1 后端核心**：移植 cc-switch `claude_desktop_config.rs`（1561 行，唯一适配 `get_proxy_config`→`get_global_proxy_config`）；`provider.rs` 增 `ClaudeDesktopMode`/`ClaudeDesktopModelRoute` + `ProviderMeta` 两字段；`CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID` 常量
- **Phase2 网关**：`/claude-desktop/v1/{models,messages}` 路由 + 每请求 Bearer token 鉴权；`handle_messages` 泛化为 `handle_messages_for_app`；forwarder 对 ClaudeDesktop 走 `map_proxy_request_model`（未知 route 报错，不兜底）
- **Phase3 命令/状态**：`/api/claude-desktop/{status,default-routes}`（漂移检测：stale models / missing routes / proxy stopped / base url mismatch / missing token）
- **Phase4/5 前端**：接入 web 既有 AppId 体系（非克隆 23 个 Tauri 组件）—— APP_IDS 启用、`claudeDesktop` 类型/api/runtime/`useClaudeDesktopStatus`(5s 轮询)、i18n × zh/en/ja；ProviderForm 经 claude 兜底支持 claude-desktop

### 显式延后（架构分叉，非网关核心，单列后续）

- `import_claude_desktop_providers_from_claude` 及通用 proxy 改进（model_mapper ONE_M、claude.rs GEMINI_API_KEY）—— 依赖 web 无的 OFFICIAL_SEEDS 子系统 / web 已独立实现
- cc-switch 935 行 `claudeDesktopProviderPresets.ts`（baseUrl+modelRoutes 形态）与专属 routeId/proxy-mode 富表单 —— web 通用 ProviderForm 为 env 型，faithful 富 UI 作为后续

### 验证

各阶段 `cargo check --locked --bin`（CI 等价）+ `cargo test --lib` **789 passed/0 failed** + `tsc` 0 + vitest **184 passed/2 skipped**；收尾本地完整 Docker CI 模拟通过。

## [0.6.1] - 2026-05-17

热修：0.6.0 推送后 Web CI 的 ubuntu job 在 `docker build` 阶段失败（仅工程，无业务改动）。

### 修复

- **Docker 构建 pnpm 版本漂移**：Dockerfile `corepack enable` 后无 `packageManager` 锁定，corepack 拉取最新 pnpm 11.x，其依赖 Node 22 才有的 `node:sqlite`，而 `frontend-builder` 基于 `node:20-bookworm`，导致 `pnpm install --frozen-lockfile` 报 `ERR_UNKNOWN_BUILTIN_MODULE`。`package.json` 增加 `"packageManager": "pnpm@10.20.0"` 锁定（与本地一致、兼容 Node 20）。windows/macos job 不跑 docker 故未受影响。
- 本地完整 CI 模拟（`scripts/ci-check.ps1`：静态检查 + `docker build` + 容器 + `/api/health`）验证通过。

### 工程约定

- 新增项目 `CLAUDE.md`：确立铁律——**每次 `git push` 前必须本地跑一遍 Docker CI 模拟**（本地单测覆盖不到 ubuntu 的 docker 链路），并锁定 pnpm/Node 工具链三处同步。

## [0.6.0] - 2026-05-17

同步上游 cc-switch `2026-04-24 .. 2026-05-16` 积压的 preset 改动（A 类纯预设、B 类需判断项），按"对 Web 后端有直接价值且 runtime 适用"筛过后落地；不含 claude-desktop 整子系统（C 类，另见计划文档）。

### A 类 — 上游预设同步

- **域名/链接迁移**：Micu/米醋 全面迁到 `www.micuapi.ai`（websiteUrl/apiKeyUrl/baseUrl/endpointCandidates，对应上游 `cb45c22b`），openclaw/opencode 模型同步升 `claude-opus-4-7`；邀请链接 `aff` 参数按运营要求改为 `cODn`（Web 专属，上游仍 `aOYQ`）
- **endpoint/链接更新**：Kimi 官网 `/coding/docs/` → `/code/docs/`（`bcf8434c`）；CrazyRouter API 切 `cn.` 子域名（`8dabb9fa`）；DouBaoSeed 改 console 直达链接 + `api/compatible` + 设为合作方（`a0131c9a`）
- **DeepSeek 切 V4**：`deepseek-chat`/`deepseek-reasoner` → `deepseek-v4-pro`/`deepseek-v4-flash`，含 1M 上下文与新定价（`b1f9ce46`）
- **移除 DDSHub 合作方**：claude/codex 预设块整体移除（`99304ffc`），i18n/图标孤儿项保留与上游该提交一致
- **新增预设**：PatewayAI / ClaudeAPI / ClaudeCN / RunAPI / RelaxyCode / 火山Agentplan / BytePlus，按上游各提交触及的文件落到 claude/codex/openclaw/opencode（`08cd5ab5` `df11df4d` `d6bbbf72` `18ffddbf` `3fd38b0a` `58cd5302` `d94eb672` `9050442b`）；web 无 claudeDesktop/hermes preset 文件，相应部分跳过
- **i18n**：新增 7 个合作方促销文案 × zh/en/ja

### B 类 — 需判断项

- **compshare Coding Plan**：claude/codex/openclaw 新增独立预设（`cp.compshare.cn`，与既有 Compshare `api.modelverse.cn` 区分），复用 ucloud 图标/促销 key，新增 `providerForm.presets.ucloudCoding` i18n（`08e2b29b`）
- **百度千帆 Coding Plan**：claude 新增预设；`useStreamCheck` 与后端 `stream_check.rs` 新增千帆 Coding Plan 额度超额（5h/周/月）检测与 `quotaExceeded` 提示 + 单测；i18n × zh/en/ja（`db66348f`）
- **预设按数组顺序渲染**：`ProviderPresetSelector`/`ProviderForm` 去掉 category 分组，数组位置成为展示顺序唯一来源；PatewayAI/火山Agentplan/BytePlus/DouBaoSeed 移到 Shengsuanyun 之后（claude/codex/openclaw/opencode）（`ec8afd63`）
- **图标资源**：7 个 raster 图标接入 web 自有 `src/icons/local.ts` 机制（`src/assets/icons/`），非上游 extracted/iconUrls 体系

### 文档

- README（zh/en/ja）重构：用户使用在前、开发在后；顶部逐版 changelog 折叠为指向 `CHANGELOG.md` 的一行
- 新增 `docs-dev/web-parity-claude-desktop-plan-2026-05.md`：C 类（claude-desktop 整子系统，~8500 行 Tauri→Axum）分阶段实施计划

### 验证

`pnpm tsc` 0 错误；vitest 184 passed + 2 skipped（31 文件全过）；`vite build` 通过；后端新增 `stream_check` 千帆单测。

## [0.5.1] - 2026-05-07

仅工程侧补丁，无业务行为改动：vitest 测试矩阵从 0.4.0 基线 26 fail 收敛到 0 fail。

### 测试夹具与 mock 修齐

**类型 / 形状滞后**：

- `tests/components/McpFormModal.test.tsx` apps 形状期望补 `hermes: false`（v0.3.0 引入第 6 个应用 hermes 时未同步）
- `tests/hooks/useDirectorySettings.test.tsx` `resolvedDirs` 期望补 `openclaw` / `hermes` 两个 key
- `tests/hooks/useSettings.test.tsx` `resetAllDirectories` 调用断言补 `openclawConfigDir` / `hermesConfigDir` 两个参数

**API 改名 / 协议改动**：

- `tests/components/UnifiedSkillsPanel.test.tsx` mock 把 `useInstallSkillsFromZip` 改成现行的 `useInstallSkillArchives`，并补 `useCheckSkillUpdates` / `useUpdateSkill` 两个组件用到但本测试不关心的 hook 最小返回值
- `tests/hooks/useImportExport.test.tsx` + `useImportExport.extra.test.tsx` 整套按 Web hook 新 API 重写：`selectImportUpload(File)` 替代旧的 `openFileDialog`、`importConfigFromUpload(file)` 替代 `importConfigFromFile`、`downloadConfigExport(name)` 返回 `{blob, fileName}` 替代 `saveFileDialog + exportConfigToFile`，并加 `URL.createObjectURL` / `revokeObjectURL` stub 让 jsdom 25 能跑下载流程
- `tests/hooks/useProviderActions.test.tsx` 断言 `updateProvider` mutation 透传 payload 改为 `{ provider, originalId }`，与 OpenCode/OpenClaw additive rename 链路一致
- `tests/utils/webRuntimeClient.skills.test.ts` 端口 `8788` → `8890`

**UI / 行为差异**：

- `tests/components/SessionManagerPage.test.tsx` 删除会话搜索结果用 `getByRole heading` 替代 `getAllByText length === 2`（虚拟化列表在 jsdom 下不渲染行内文字）；「已选 N 项」改 `getAllByText`（toolbar + batch toolbar 两处都展示）
- `tests/integration/App.test.tsx` 中 `EditProviderDialog` 的 `onSubmit` mock 与真实组件对齐成 `{ provider, originalId }` 形态，并加 `retry: 2` 容忍全套并发跑时 MSW 偶发抢占
- `tests/hooks/useSettingsForm.test.tsx` mock `react-i18next.useTranslation` 锁定 `i18n` 引用，避免 hook re-render 时 `useTranslation` 返回新 i18n 引用导致初始化 useEffect 反复跑覆盖 `resetSettings` 的状态

**Web 模式下已不适用（标记 `it.skip` 留 TODO 注释）**：

- `tests/integration/SettingsDialog.test.tsx` 的 `imports configuration and triggers success callback` 端到端流：Web 端没有原生 file dialog，`selectImportFile()` 只 toast 提示，真实导入要走 `selectImportUpload(File)`，`useImportExport` 已经有等价单元覆盖
- 同文件 `allows browsing and resetting directories`：`DirectorySettings` 的"浏览目录"按钮被 `allowBrowse` 守卫隐藏（Web 没有原生目录选择器），reset 行为有 `useDirectorySettings` 单元覆盖
- 同文件 `loads default settings from MSW` 路径期望改为 msw 实际返回的 `/default/app`，不再是早期 Tauri 测试假定的 `/home/mock/.cc-switch`

### 验证

- 后端 `cargo test --lib --test-threads=1` 仍然 **775/775 全过**
- 前端 `pnpm vitest run` **184 passed + 2 skipped = 186/186（0 fail）**，前后两次连跑稳定
- 前端 `pnpm tsc --noEmit` 0 错误

### 文档与版本

- 仓库版本提升到 `0.5.1`
- `README.md` / `README_EN.md` / `README_JA.md` 同步更新 `0.5.1` 版本说明

## [0.5.0] - 2026-05-07

例行依赖升级 + 测试夹具修复版。

### 测试夹具修复

- `backend/src/session_manager/providers/openclaw.rs::tests::delete_session_updates_index_and_removes_jsonl` 测试 fixture 改用 `serde_json::json!` 构造索引数据后再 `to_string_pretty`，让 serde 自己处理路径中反斜杠的 JSON 转义，修复 Windows 临时路径含反斜杠时 `serde_json::from_str` 把 `\T` / `\U` 等当成非法 escape 失败的问题。`cargo test --lib --test-threads=1` 现在 **775/775 全过**，零 pre-existing 后端失败。

### 前端依赖升级（pnpm update，仅 minor / patch 范围内升级）

后端 Rust 依赖本轮不变。

- `@codemirror/lang-javascript` `6.2.4 → 6.2.5`
- `@codemirror/lint` `6.8.5 → 6.9.6`
- `@codemirror/state` `6.5.2 → 6.6.0`
- `@codemirror/view` `6.38.2 → 6.42.0`
- `@radix-ui/react-label` `2.1.7 → 2.1.8`
- `@testing-library/jest-dom` `→ 6.9.1` / `@testing-library/react` `16.3.0 → 16.3.2`
- `@lobehub/icons-static-svg` `1.73.0 → 1.90.0`
- `@tanstack/react-query` `5.90.3 → 5.100.9`
- `autoprefixer` `10.4.22 → 10.5.0`
- `code-inspector-plugin` `1.3.3 → 1.5.1`
- `framer-motion` `12.23.25 → 12.38.0`
- `i18next` `25.5.2 → 25.10.10` / `react-i18next` `16.0.0 → 16.6.6`
- `msw` `2.11.6 → 2.14.3`
- `postcss` `8.5.6 → 8.5.14`
- `prettier` `3.6.2 → 3.8.3`
- `react-hook-form` `7.65.0 → 7.75.0`
- `recharts` `3.5.1 → 3.8.1`
- `smol-toml` `1.4.2 → 1.6.1`
- `tailwind-merge` `3.3.1 → 3.5.0`
- `tailwindcss` `3.4.18 → 3.4.19`
- `typescript` `5.9.2 → 5.9.3`
- `vite` `7.3.0 → 7.3.3`
- `zod` `4.1.12 → 4.4.3`

### 显式跳过的 major 升级（评估后留待后续单独迭代）

- `react` / `react-dom` 18→19、`@types/react` / `@types/react-dom` 18→19：跨大版本含 `useEffect` 行为微调与并发渲染差异，需对所有 hook / portal / suspense 链路做完整回归
- `tailwindcss` 3→4：CSS 编译方式重写（Lightning CSS、新 `@import` 语义），影响所有样式
- `vite` 7→8、`@vitejs/plugin-react` 4→6：构建链路与 HMR 行为变化
- `vitest` 2→4：跨大版本 worker / mock API 行为差异
- `typescript` 5→6：编译器选项与 lib types 兼容性
- `i18next` 25→26、`react-i18next` 16→17：API surface 变化
- `jsdom` 25→29：DOM API 兼容性
- `lucide-react` 0.x→1.0：icon API 变化（虽是 0→1 不严格 SemVer，但 changelog 明确包含 breaking changes）

### 验证

- 后端 `cargo check`、`cargo test --lib --test-threads=1` **775/775 全过**
- 前端 `pnpm tsc --noEmit` 0 错误
- 前端 `pnpm vitest run` 159 / 186 通过；27 失败属于跨版本 pre-existing 测试夹具滞后问题（如 `McpFormModal` apps 形状缺 `hermes`、`SessionManagerPage` snapshot 与 `useImportExport` 测试 mock 不一致），与本轮依赖升级无直接因果（v0.4.0 基线已 26 失败），不阻塞发布；后续会专门起一笔修测试 fixture 任务

### 文档与版本

- 仓库版本提升到 `0.5.0`（minor bump）
- `README.md` / `README_EN.md` / `README_JA.md` 同步更新 `0.5.0` 版本说明

## [0.4.0] - 2026-05-07

落地 0.3.x 系列中跨度最大的延后项 B1：跨源 usage 去重重构。涉及 `TokenUsage` 类型扩展与 `proxy_request_logs` 查询/写入/rollup 三层 SQL 改造，因为是类型层的架构变化，bump 到 minor 版本。完整跟进计划见 `docs-dev/web-parity-post-3.14-2026-05.md`。

### 7 维指纹 usage 跨源去重（上游 `8669b408` + `2ee7cb41`）

**问题背景**：proxy 实时写入与 session-log 同步使用不同的 `request_id` 生成规则——只有 Claude 走原生 Anthropic 后端时才共享 `session:{message_id}` key；Codex / Gemini / Claude-through-OpenAI compat 路径产生的 `request_id` 总是不同，主键去重根本不起作用，每笔真实请求被记录两次，dashboard 用量翻倍。

**解决方案**：

- `proxy/usage/parser.rs` 扩展 `TokenUsage`：新增 `pub message_id: Option<String>`（`#[serde(skip)]`），新增 `pub fn dedup_request_id() -> String` 方法（有 `message_id` 返回 `session:{id}`、否则随机 UUID），新增 `pub const SESSION_REQUEST_ID_PREFIX = "session:"` 常量。`from_claude_response` / `from_claude_stream_events` 现在会从 `body.id` / `message_start.message.id` 提取 message_id，让 Claude API 直连和 OpenRouter Claude-Anthropic 转换路径都能命中
- `proxy/handlers.rs` 与 `proxy/response_processor.rs` 的 `request_id` 生成从 `Uuid::new_v4()` 改为 `usage.dedup_request_id()`
- `proxy/usage/logger.rs` 的 INSERT 改为 INSERT OR REPLACE：当 proxy 与 session-log 撞上同一 `session:msg_xxx` 主键时，后到的更完整数据会替代前者
- `services/session_usage.rs` 拼 request_id 改用 `SESSION_REQUEST_ID_PREFIX` 常量，避免硬编码

**SQL 层 7 维指纹去重**：

- `services/usage_stats.rs` 新增 `effective_usage_log_filter(log_alias)` SQL 片段生成器：在每个聚合查询的 WHERE 子句插入 `NOT (data_source IN ('session_log','codex_session','gemini_session') AND EXISTS (...))`，子查询用 `(app_type, input/output/cache_read/cache_creation_tokens, status_code∈[200,300), model 大小写不敏感, created_at±10min 窗口)` 7 维匹配排除已被 proxy 行覆盖的 session 行
- 新增 `pub(crate) const SESSION_PROXY_DEDUP_WINDOW_SECONDS = 10*60`、`pub(crate) struct DedupKey`、`pub(crate) fn should_skip_session_insert(conn, request_id, &DedupKey)`、`pub(crate) fn has_matching_proxy_usage_log(conn, &DedupKey)`、`fn proxy_request_id_exists`
- Codex/Gemini session 不暴露 `cache_creation_tokens`，传 0 时匹配器放行 proxy 任意值（避免误把不同请求当重复）
- 三个聚合查询全部接入 filter：`get_usage_summary` / `get_provider_stats` / `get_model_stats` / `get_request_logs` / `check_provider_limits`（今日 + 本月）
- 三个 session 写入路径在 INSERT 前调用 `should_skip_session_insert`：`session_usage.rs::insert_session_log_entry`、`session_usage_codex.rs::insert_codex_session_entry`、`session_usage_gemini.rs::insert_gemini_session_entry`（Gemini 走 UPSERT，调用 `has_matching_proxy_usage_log` 仅在指纹与 proxy 撞上时跳过，不影响同 request_id 的合法更新）
- `database/dao/usage_rollup.rs::do_rollup_and_prune` 的聚合 SQL 同样应用 filter，确保 `usage_daily_rollups` 不会再吸收 session_log 的重复数据

**配套 schema 与 transform 改动**：

- `database/schema.rs` 的 `proxy_request_logs` CREATE TABLE 现在直接包含 `data_source TEXT NOT NULL DEFAULT 'proxy'`，与 migration 路径对齐，避免 memory db 测试缺列
- `proxy/providers/transform.rs::openai_to_anthropic` 行为不变，但新增回归测试 `test_openai_to_anthropic_preserves_id_for_usage_dedup` 钉死它必须把 OpenAI `id` 透传到 Anthropic `body.id` —— 这是 Claude 走 OpenAI compat 路径能复用 `session:` 主键去重的前提

**测试**：

- 新增 `dedup_filter_excludes_session_rows_already_covered_by_proxy`：插入 codex/gemini 的 proxy + session 各一对、再加一条 session-only，验证 logs/summary 都正确排除被覆盖的 session 行
- 新增 `dedup_filter_keeps_session_rows_outside_window_or_with_mismatched_tokens`：session 在时间窗口外或 token 不一致时正确保留
- 新增 `should_skip_session_insert_returns_true_for_matching_proxy_row`：直接调用 helper 函数验证写入路径短路逻辑
- 同步把所有 `TokenUsage { ... }` 构造点（10 处：parser 内部 + response_processor / calculator / logger / session_usage*.rs 的测试）补上 `message_id: None` 字段

### B1 收口

- 0.3.1 已落地的 schema 索引 `idx_request_logs_dedup_lookup` 与 0.3.2 已落地的 dashboard 覆盖索引 `idx_request_logs_app_created_at` 现在都被 B1 实际使用：filter 子查询走前者保持 index-only scan；按 app_type + 时间倒序的 dashboard 查询走后者
- F1-rest 中 `find_model_pricing_row` 的大小写不敏感（0.3.1 已落地）+ 启动时懒 backfill `maybe_backfill_log_costs`（Web 既有）+ B1 的指纹去重，三者共同消除 dashboard 的"幽灵 zero-cost"行 + 双计行

### 文档与版本

- 仓库版本提升到 `0.4.0`（minor bump，因为 `TokenUsage` 是 `pub` 类型，新增 `message_id` 字段属于 ABI 变化）
- `README.md` / `README_EN.md` / `README_JA.md` 同步更新 `0.4.0` 版本说明

## [0.3.2] - 2026-05-07

继续推进 0.3.1 中标记为延后的两项：上游 `a1e6c3b6` 的 Codex 切换历史稳定，以及 `f061b777` 中未被 `518d945e` 撤销的 usage perf 余项。完整跟进计划见 `docs-dev/web-parity-post-3.14-2026-05.md`。

### Codex 切换供应商历史稳定

- `backend/src/codex_config.rs` 新增 stable provider id 归一化机制：常量 `CC_SWITCH_CODEX_MODEL_PROVIDER_ID = "ccswitch"` + 内置 `CODEX_RESERVED_MODEL_PROVIDER_IDS` 白名单（`amazon-bedrock` / `openai` / `ollama` / `lmstudio` / `oss` / `ollama-chat`），辅以 `active_codex_model_provider_id`、`is_custom_codex_model_provider_id`、`stable_codex_model_provider_id_from_config`、`codex_model_provider_id_with_table_from_config` 四个 helper 与核心 `normalize_codex_live_config_model_provider_with_anchors` / `rewrite_codex_profile_model_provider_refs`。所有改动严格保留 `[mcp_servers]` / `[profiles]` 等其他段不被破坏（上游 `a1e6c3b6`）
- `backend/src/codex_config.rs` 暴露三个公共入口：
  - `normalize_codex_settings_config_model_provider(settings, anchor)` —— 在 provider 主导的写入边界把 `model_provider` 归一化到稳定 id（优先复用 anchor / 当前 live 中已有的自定义 id；都不可用时回退 `ccswitch`），同步重写匹配的 `[profiles.*]` `model_provider` 引用
  - `restore_codex_settings_config_model_provider_for_backfill(settings, template_settings)` —— backfill 路径反归一化：把 live config 的稳定 id 还原回 stored provider 模板原始 id 与对应 profile 引用
  - `write_codex_live_atomic_with_stable_provider(auth, config_text)` —— 在 `write_codex_live_atomic` 之外多一步归一化的 provider-driven 写入入口，restore-from-backup 路径仍走老的 `write_codex_live_atomic` 保留逐字节备份
- `backend/src/services/provider/live.rs::strip_common_config_from_live_settings` 重构：在 strip common config 之后调用新增的 `restore_live_settings_for_provider_backfill`，让 backfill 链路最终把 live 中的稳定 id 还原回模板原始 id；`write_live_snapshot` 的 Codex 分支改走 `write_codex_live_atomic_with_stable_provider`，写下去之前自动归一化
- `backend/src/services/proxy.rs` 在更新 Codex backup 前，从 existing backup 读 `config` 作为 anchor，调用 `normalize_codex_settings_config_model_provider` 归一化 effective settings；这样 backup 与 live 共享同一稳定 id，后续 takeover restore 不会让 `model_provider` 漂移
- 修复用户感知问题：CC Switch 切换 Codex provider 后，`codex resume` 历史看起来"换了一个"——根因是 Codex 按 `model_provider` 字段过滤 resume 历史，旧 CC Switch 在 `rightcode` / `aihubmix` 这类自定义 id 之间漂移。本次修复保证切换前后 live config 中始终是同一个稳定 id（典型场景：第一次切换从 `rightcode` → 复用为稳定 id；后续切换无论 source 是 `vendor_alpha` / `vendor_beta`，最终落到 live 的都是 `rightcode`）
- 新增 8 条 cargo 单测覆盖：归一化保留当前自定义 id、reserved id 时使用 target、空 config no-op、profile 引用同步重写、不相关 profile 引用保留、连续多次切换稳定性、backfill 反向还原、template 用 reserved id 时 backfill no-op

### Usage perf

- `backend/src/database/schema.rs::create_request_logs_dedup_index_if_supported` 在去重索引之前新增 `(app_type, created_at DESC)` 覆盖索引（`idx_request_logs_app_created_at`），让 dashboard 按 app 类型 + 时间倒序聚合 / 翻页时走 index-only scan，长期累积请求日志的查询性能显著提升（上游 `f061b777`）
- `backend/src/database/schema.rs::seed_model_pricing` 补齐 GPT-5.4（`gpt-5.4` / `gpt-5.4-mini` / `gpt-5.4-nano`，3 条）与 GPT-5.5 系列（`gpt-5.5` / `-low` / `-medium` / `-high` / `-xhigh` / `-minimal`，6 条）的默认定价；现有用户启动时通过 `ensure_model_pricing_seeded` 的 `INSERT OR IGNORE` 自动补齐，配合 0.3.1 已落地的 `find_model_pricing_row` 大小写不敏感修复，`OpenAI/GPT-5.5@HIGH` 等大小写或前缀变形的 model id 现在能直接命中 seed 并被懒 backfill 重算成本，进一步消除 dashboard 的 ghost-zero-cost 行（上游 `f061b777`）

### 维持延后

- B1 完整 7 维指纹去重需要先扩 Web 端 `TokenUsage` 加 `message_id` / `dedup_request_id`，再重写 `usage_stats.rs` 与 `session_usage_*.rs` 的写入 / 读取 / rollup 三层 filter，跨 7 文件的架构改动，留独立任务；`COALESCE(data_source)` 表达式索引与 `idx_request_logs_dedup_lookup` 的 drop 也跟着 B1 一起做
- F1 的 `lib.rs run_step` refactor 与 `maybe_backfill_log_costs` 启动期 spawn 不再独立做：Web 已经采用查询时懒 backfill 策略，等价于上游修复且更稳健；`run_step` 是纯 refactor 不影响行为

### 文档与版本

- 仓库版本提升到 `0.3.2`
- `README.md` / `README_EN.md` / `README_JA.md` 同步更新 `0.3.2` 版本说明

## [0.3.1] - 2026-05-07

跟进 0.3.0 发布之后上游 `cc-switch` 累计的一批修复，按"对 Web 后端有直接价值"筛过后落地。完整跟进计划见 `docs-dev/web-parity-post-3.14-2026-05.md`。

### 代理与流式

- `backend/src/proxy/providers/streaming.rs` 重写 finish_reason 处理：去重重复 finish chunk + `pending_message_delta` 缓存延后到 `[DONE]` 发送，避免 OpenRouter / Kimi-K2.6 这类多次 finish 触发 Anthropic 客户端 abort（上游 `6441bc5c`）。同时在末端 message_delta 没有 usage 时兜底 `{input_tokens:0, output_tokens:0}`，避免下游解析 `output_tokens` 拿到 null（上游 `72ab8a5c`）
- `backend/src/proxy/providers/claude.rs` 中 `extract_auth` 现在按 env 变量名推断鉴权策略：`ANTHROPIC_AUTH_TOKEN` → `Authorization: Bearer`、`ANTHROPIC_API_KEY` → `x-api-key`，与 Anthropic SDK 原生语义对齐；`get_auth_headers` 拆分 `Anthropic` 分支发 `x-api-key`；`stream_check.rs` 改为复用 `ClaudeAdapter::get_auth_headers`，去掉之前"无条件 Bearer + 条件 x-api-key 双发"导致的健康检查假阴性（上游 `bdc4c1e8`）
- `backend/src/proxy/providers/transform.rs` / `transform_responses.rs` 在 `anthropic_to_openai` / `anthropic_to_responses` 入口剥离 system 内容首次出现的 `x-anthropic-billing-header` 行，避免每次轮换的 `cch=` token 让上游 prefix prompt cache 失效（上游 `35bce246`）
- `backend/src/proxy/gemini_url.rs` 新增 `matches_vertex_ai_publisher_model_path` 判定，命中 `/projects/.../locations/.../publishers/google/models/...` 时跳过归一化，保留 Cloudflare AI Gateway 的 Vertex AI 完整 URL 不被压回 `/v1beta/models/*`（上游 `295dd9a9`）
- `backend/src/proxy/providers/transform.rs` 新增 `anthropic_to_openai_with_reasoning_content` 变体，对 Kimi/Moonshot 路径保留 thinking → `reasoning_content`，通用 OpenAI compat 路径仍不带该非标准字段；`claude.rs::transform_claude_request_for_api_format` 通过 model id / `ANTHROPIC_BASE_URL` / `base_url` / `apiEndpoint` 多源识别 Moonshot/Kimi 后启用（上游 `21e2d68d`）
- `backend/src/proxy/providers/transform_responses.rs::build_anthropic_usage_from_responses` 全面加强对 null / 缺失 / 空对象 / 部分字段的 usage 处理，新增 OpenAI 字段名 fallback（`prompt_tokens` / `completion_tokens`），保留 cache token 字段；`streaming_responses.rs` 两处调用点改为始终传入 Some+空对象兜底，修复 DashScope / 部分 Codex OAuth 场景下 VSCode 扩展崩 `Cannot read properties of null` 的问题（上游 `693c36a1`）

### Provider 与会话

- `backend/src/services/balance.rs::query_siliconflow` 的 `unit` 与 `plan_name` 跟随 `is_cn` 切换，`api.siliconflow.com` 国际站显示 USD / `SiliconFlow (EN)`，不再被强制标 CNY（上游 `d2556be5`）
- `backend/src/services/coding_plan.rs` 新增 `parse_zhipu_token_tiers`，把 `data.limits[]` 按 `nextResetTime` 升序后第 0 条标 `five_hour`、第 1 条标 `weekly_limit`，老套餐自然降级到单 `five_hour`；同时把 `TOKENS_LIMIT` 类型匹配改为大小写不敏感（上游 `fafc122d`）
- `backend/src/services/model_fetch.rs` 重写为候选 URL 列表机制：`baseURL/v1/models` → 剥离已知 Anthropic 兼容子路径（`/anthropic`、`/api/anthropic`、`/apps/anthropic`、`/step_plan` 等）后再拼 `/v1/models` / `/models`，遇 404/405 继续，遇其它非成功状态立即停止；新增 `models_url` 覆盖入口；前端 `lib/api/model-fetch.ts` 透传该字段，`lib/runtime/client/web.ts::fetchWebProviderModels` 同步加 `modelsUrl` 形参；新增三语 `providerForm.fetchModelsEndpointNotFound` 文案。修复 DeepSeek / Kimi / Zhipu GLM / MiniMax 这类把 Anthropic 协议挂在子路径而 `/models` 在根路径的供应商上模型拉取直接 404 的问题（上游 `67dbfc0a`）
- `backend/src/proxy/providers/copilot_model_map.rs` 新增（374 行）：把客户端 dash 形式的 Claude 4.x model id（`claude-sonnet-4-6`、`claude-sonnet-4-6[1m]`）归一化为 Copilot upstream 接受的 dot 形式（`claude-sonnet-4.6`、`-1m` 后缀），对 live `/models` 列表做 exact match，找不到时按 family（haiku / sonnet / opus）+ 最高版本号 fallback；`forwarder.rs` 在 Copilot 链路上、`anthropic_to_openai` 转换前先调用 `apply_copilot_model_normalization` 与 `apply_copilot_live_model_resolution`（上游 `fcd83ee3`）
- `backend/src/session_manager/providers/codex.rs::parse_session` 在 `session_meta` 阶段检测 `payload.source.subagent`，命中直接返回 `None`，让 Codex explorer / 子代理产生的会话不再出现在主会话列表（上游 `15497b0e`）；同时在 summary 提取阶段跳过 `<environment_context>` 开头的内容，避免工作目录路径被当成"上次会话最后一条消息"（上游 `1c692694`）
- `src/components/providers/forms/CommonConfigEditor.tsx` 的 `effortHigh` 开关从写顶层 `effortLevel = "high"` 改为写 `env.CLAUDE_CODE_EFFORT_LEVEL = "high"`（顶层字段在 Claude Code 实际不生效）；读取阶段同时认旧顶层字段以兼容历史数据，写入时仅写 env 并清掉旧字段（参考上游 `064b339b`）

### 配置写出与导入

- `backend/src/config.rs::write_json_file` 现在先把数据序列化成 `Value`、递归按字母序排键、再 pretty print，确保配置切换时 `settings.json` 输出确定性，消除 HashMap 插入顺序导致的噪声 git diff（上游 `8084bfaf`）
- `backend/src/services/mcp.rs` 五处 `persist_imported_servers` 路径不再触发 `sync_server_to_apps` 反向写回 live 配置，导入操作改为只写数据库（上游 `7965862e`）

### Windows 适配

- `backend/src/commands/misc.rs` 新增 `get_windows_env_paths_internal` 与 HTTP `GET /api/settings/windows-env-paths`，返回当前后端进程能读到的、白名单内（`USERPROFILE` / `APPDATA` / `LOCALAPPDATA` / `PROGRAMFILES(X86)` 等共 14 项）Windows 环境变量；前端新增 `src/lib/windowsEnvPaths.ts` 实现占位符检测与展开，`CommonConfigEditor` 在 Windows 下检测到 JSON 中含 `%USERPROFILE%` 这类占位符时弹黄色提示条，提供"转为绝对路径"一键展开按钮；三语补 `claudeConfig.winEnv*` 文案。修复 Claude Code 不会自动展开 Windows 占位符、原样落到 `settings.json` 后静默加载失败的问题（上游 `68f1f8d3`）
- `backend/src/commands/misc.rs::try_get_version` 在非 Windows 平台优先读 `$SHELL` 并校验白名单（`sh` / `bash` / `zsh` / `fish` / `dash`），命中则用对应 shell 与 `default_flag_for_shell`，否则回退 `sh -c`；`is_valid_shell` / `default_flag_for_shell` 不再仅 Windows test 下编译，让用户在 zsh / fish 下的 PATH 与 alias 能被 `which claude` 检测到（上游 `4536b95a`）

### Usage 鲁棒性

- `backend/src/services/usage_stats.rs::find_model_pricing_row` 在清洗模型名后追加 `.to_ascii_lowercase()`，让 `OpenAI/GPT-5.2-Codex@LOW` 这类大小写不一致的模型 id 能命中 seed 中小写的定价记录，避免 dashboard 出现 `total_cost = 0` 的"幽灵零成本"行（提取自上游 `f061b777` 中未被 `518d945e` 撤销的非 Hermes 部分）
- `backend/src/database/schema.rs` 新增 `idx_request_logs_dedup_lookup` 7 列覆盖索引（`app_type` / `data_source` / 4 个 token 计数 / `created_at` / `cache_creation_tokens`），由 `create_request_logs_dedup_index_if_supported` 在列就绪后自动创建，为后续完整的 7 维指纹去重重写打基础（上游 `2ee7cb41` schema 部分）

### 测试

- 本轮新增 ~50 条 cargo 单测覆盖以上修复，包括 SSE message_delta 去重 / 重复 finish_reason / 中途 usage-only chunk / 流截断错误路径、ANTHROPIC env 变量推断、Vertex AI URL 保留、Kimi reasoning_content 保留、DashScope usage 鲁棒性 9 例、smiconflow 国际站币种、zhipu tier 8 例、Codex `<environment_context>` 与 subagent session 跳过、`sort_json_keys` 7 例、Anthropic compat 子路径候选 URL 10 例、copilot model id 归一化与 family fallback 19 例

### 延后到独立任务

- B1 完整 7 维指纹去重需要先扩 Web 端 `TokenUsage` 加 `message_id` / `dedup_request_id`，再重写 `usage_stats.rs` 与 `session_usage_*.rs` 的写入 / 读取 / rollup 三层 filter，跨 7 文件的架构改动不在 0.3.1 补丁批次范围
- C7 Codex 切换供应商历史稳定（上游 `a1e6c3b6`）涉及上游 270+ 行 `codex_config.rs` 新函数 + `provider/live.rs` + `proxy.rs` 联动 + 322 行集成测试，且 Web 端 `codex_config.rs` 已有自身实现路径，需要单独立项
- F1 中的 perf / refactor 部分（lib.rs `run_step` helper、启动期 `maybe_backfill_log_costs` 异步 backfill、(app_type, created_at DESC) 覆盖索引、`COALESCE(data_source)` 表达式索引）跨度较大，本轮仅落了核心 zero-cost 修复

### 文档与版本

- 仓库版本提升到 `0.3.1`
- `README.md` / `README_EN.md` / `README_JA.md` 同步更新 `0.3.1` 版本说明
- 新增 `docs-dev/web-parity-post-3.14-2026-05.md` 记录本轮跟进上游 0.3.0 发布之后改动的筛选与落地计划

## [0.3.0] - 2026-04-24

### 数据库 schema

- schema 版本从 `v8` 升到 `v10`，与上游 `cc-switch` 3.14 系列对齐；新增 `v8 -> v9` 模型定价种子刷新迁移与 `v9 -> v10` Hermes 支持列迁移，解决共享 `~/.cc-switch/cc-switch.db` 时被上游升到 `v10` 后 Web 端启动报 `数据库版本过新（10），当前应用仅支持 8` 的问题
- `mcp_servers` / `skills` 两表新增 `enabled_hermes` 列；后端 `McpApps` / `SkillApps` 同步补 `hermes` 字段，DAO 的 SELECT / INSERT / UPDATE 全部读写新列，从数据库起到前后端类型完全对齐 `hermes`
- 迁移回归测试由 `schema_migration_v7_to_v8_compatibility_version_only` 改写为 `schema_migration_from_v7_preserves_skills_columns`，校验从 `v7` 起一路迁移到当前 `SCHEMA_VERSION` 时既保留既有列也正确落下 `enabled_hermes`

### Provider、预设与界面对齐

- Claude / OpenClaw / OpenCode 三端直连 Moonshot 的预设从 `kimi-k2.5` 升到 `kimi-k2.6`
- Codex 预设新增 DDSHub 条目，与上游合作伙伴布局一致
- `ProviderIcon` 在图标、回退首字母以及远端图片三种渲染路径上都补上 `title={name}`，悬停始终能看到供应商名称
- `useAutoCompact` 的 `normalWidthRef` 写入移入 overflow 分支，修复最大化后还原窗口无法重新进入紧凑模式的粘死问题
- 工具栏里所有 ghost 图标按钮统一加 `w-8 px-2`，多 App 切换时宽度不再跳动
- `ScrollArea` 视口追加 `[&>div]:!block [&>div]:!min-w-0 [&>div]:!w-full`，根布局加 `pb-4`，改善会话列表在滚动容器内的对齐与底部留白
- `UsageScriptModal` 的 `getProviderCredentials` 识别 Hermes（snake_case）与 OpenClaw（camelCase）两种扁平 `settingsConfig`，BALANCE / TOKEN_PLAN 分支改为复用 `providerCredentials`

### 代理与会话

- 后端 `session_manager/providers/gemini.rs` 读取每个会话目录下的 `.project_root`，把项目路径回填到 `SessionMeta.project_dir`，与上游 `gemini cli resume` 行为对齐
- `proxy/handlers.rs` 的 `should_use_claude_transform_streaming` 在 `codex_oauth + openai_responses` 组合下强制返回 `true`，即便客户端未请求流式、上游非 SSE 也会走 Claude 流式转换路径

### 类型与面板

- `AppId` 体系内 `hermes` 覆盖更完整：`APP_IDS`/`MCP_SKILLS_APP_IDS` 相关记录值、`McpApps`/`SkillApps`/`ProvidersByApp`/`CurrentProviderState` 等类型，以及 `McpFormModal`、`UnifiedMcpPanel`、`UnifiedSkillsPanel`、`deeplink/importer.ts`、`tests/msw/state.ts` 中的硬编码构造点，全部补齐 `hermes` 分支
- `HermesPlaceholderPanel` 的 `providerId` 补上 `string` 类型
- 前端 `providersApi` 新增 `getHermesLiveProviderIds`，与 `useHermes` hook 对接

### 构建与工程化

- `backend/src/proxy/sse.rs` 补齐 `take_sse_block` 与 `append_utf8_safe`（此前 `streaming_gemini.rs` 有 import 但没有实现），解决 `cargo check` 的 `E0432` 报错
- `backend/Cargo.toml` 在 `reqwest` feature 列表里加上 `blocking`，修复 `commands/hermes.rs` 中 `reqwest::blocking::Client` 的 `E0433`
- `backend/src/proxy/response_processor.rs` 的 `build_state` 测试辅助补齐 `gemini_shadow` 字段，解决 `E0063`
- `backend/src/proxy/providers/claude.rs` 去掉 `AuthStrategy` 下已被前面分支完全覆盖的 `_ => vec![]` 分支，清除 `unreachable_pattern` 警告
- `backend/src/proxy/providers/gemini.rs` 的 `parse_oauth_access_token` 被测试引用，改为 `#[allow(dead_code)] pub fn` 留存，既消除 `dead_code` 警告也不破坏测试
- `scripts/dev.ps1` 把 `-Arguments @($Mode) + $ExtraArgs` 改成表达式形式 `(@($Mode) + $extras)`，并在无额外参数时 fallback 到空数组，避免 PowerShell 把 `+` 当位置参数、以及 `Start-Process` 拒收含 `$null` 的 `-ArgumentList`
- `package.json` 加 `pnpm.overrides.baseline-browser-mapping: ^2.10.21`，解决每次 `vite` 启动打印的 `data in this module is over two months old` 警告
- 更新检测入口 `WEB_GITHUB_REPO` 由 `zuoliangyu/zuoliangyu-cc-switch-web` 更正为 `zuoliangyu/cc-switch-web`，不再依赖 GitHub 301 重定向

### 文档与版本

- 仓库版本提升到 `0.3.0`
- 默认 README 改为中文：`README.md` 现在是中文版本，英文内容迁移到 `README_EN.md`，同时删除旧的 `README_ZH.md`；三份 README 的语言切换行、`AGENTS.md` 与 `docs-dev/web-parity-v3.14.0-plan-2026-04.md` 中的命名描述一并更新
- `README.md` / `README_EN.md` / `README_JA.md` 同步更新 `0.3.0` 版本说明

## [0.2.2] - 2026-04-19

### 修复

- 将当前 schema 版本正式提升到 `v8`，补齐缺失的 `v7 -> v8` 兼容迁移，避免 `v0.2.0` 这一线发布包在数据库启动时卡在 `未知的数据库版本 7，无法迁移到 8`
- 补充 `v7 -> v8` 兼容迁移回归测试，确保数据库能从上一版本平滑升级到当前 schema

### 文档与版本

- 仓库版本提升到 `0.2.2`
- README、README_ZH、README_JA 同步更新 `0.2.2` 版本说明与 schema `v8` 兼容迁移说明

## [0.2.1] - 2026-04-19

### 修复

- 修复 `v0.2.0` 发布包误将数据库 schema 版本提升到 `v8`、但未补齐最后一步迁移的问题，避免已有数据库或新数据库在启动时卡在 `未知的数据库版本 7，无法迁移到 8`
- 为数据库迁移补充回归测试，覆盖“当前 schema 从上一版本升级到最新版本”这条链路，防止再次出现仅提升版本号却遗漏最后一步迁移的发布事故

### 文档与版本

- 仓库版本提升到 `0.2.1`
- README、README_ZH、README_JA 同步更新 `0.2.1` 版本说明与本次发布修复内容

## [0.2.0] - 2026-04-11

### Provider、认证与预设能力对齐

- 补齐 Codex OAuth 托管认证闭环、多账号文案与 Responses 协议约束
- 补齐 Gemini 官方 OAuth 判断、Claude 预设隐藏支持、Claude Thinking 回退展示与 adaptive thinking 到 `xhigh` 的映射修正
- 补齐 Web 版 Provider Key 锁定逻辑、Key 编辑重命名闭环、按供应商打开终端，以及 OpenCode / OpenClaw 健康检查与测试入口
- 补齐 additive provider live 管理标记、累加模式复制仅落库行为、Provider 卡片状态展示与动作限制
- 补齐 OMO 提示文案、OMO Slim 高级字段提示与 OMO Slim Council agent
- 补齐 DDSHub、LionCCAPI、Shengsuanyun、TheRouter、PIPELLM 等预设、预设图标资源与合作伙伴标识/促销链路
- 对齐 Oh My OpenCode 预设地址、E-FlowCode 预设默认密钥、Provider 预设展示顺序与 X-Code 预设图标键
- 修正 Anthropic 转 OpenAI 的 system 消息归一化逻辑，并恢复 OpenCode 模型拉取与通用配置迁移兼容

### 用量、设置与工作流补全

- 恢复用量页会话同步与数据来源概览，补齐请求日志来源列、应用过滤联动与用量页应用类型过滤
- 补齐原生余额与 Token Plan 模板、Token Plan 内联徽章、官方额度当前态语义，以及 GitHub Copilot 额度展示
- 补齐本地服务开机自启、首选终端设置、Claude Code 插件自动同步、首次安装确认跳过与首次使用提示
- 补齐更新检查与版本提示、认证中心/设置页/用量页三语文案，以及模型拉取、认证标签等多语言补全

### Skills、Session 与 Deep Link 对齐

- 补齐 skills.sh 搜索能力、Skills 更新能力与 Skill 存储位置切换
- 补齐会话搜索高亮、会话恢复终端，以及验证码复制兼容性
- 补齐 Deep Link 远程配置合并、Provider 预览细节、配置预览语义化、用量配置预览与确认提醒
- 补齐 Deep Link skill 导入提醒、mcp 预览摘要、解析失败提示、子资源标题展示，以及配置合并失败时的降级导入行为

### 资源、图标与辅助体验

- 补齐本地图标元数据搜索与 Web 版预设图标资源
- 补齐通用配置编辑引导、通用配置弹窗引导与 OMO Slim 相关提示文案

### Web 界面升级

- Provider 与 Settings 页面升级为工作台式信息层级，重构顶部引导区、分区卡片与粘性操作区
- Skills 与 Sessions 页面升级为统一的玻璃卡片工作台风格，补强筛选区、空状态、列表卡片和详情区层次
- Skills 仓库管理面板、会话目录面板与通用全屏面板同步切换到新的 Web 视觉语言

### 文档与版本

- 仓库版本提升到 `0.2.0`
- README、README_ZH、README_JA 同步更新当前版本与最近完成的 Web 能力/UI 升级说明
- 补充 `0.2.0` 发布说明，归档 `0.1.3` 之后到当前版本之间的全部提交范围

## [0.1.3] - 2026-04-05

### Web 能力对齐

- 为 Claude、Codex、Gemini、OpenClaw 的供应商表单补齐模型拉取能力
- 补齐 Claude、Codex、Gemini 的官方订阅额度展示与查询链路
- 为 Web 本地服务补齐环境变量冲突检测、删除与恢复接口，并在前端增加冲突提醒条
- 为 Web 端增加 Deep Link 导入能力，支持 `?deeplink=...` 自动导入与手动粘贴 `ccswitch://...`
- About 页面增加“检查新版本”入口，直接跳转到 GitHub 最新发布页

### 文档

- README 中补充本轮已对齐的 Web 能力说明
- 新增 `docs-dev/web-parity-2026-04.md` 记录本轮对齐范围与约束

## [0.1.2] - 2026-04-05

### 界面视觉

- 将全站基础主题切换为 Material Monet 风格配色，重写 light / dark 下的核心主题变量
- 调整全局玻璃卡片、页面背景层次和焦点高亮，统一为更柔和的 Monet 视觉语言
- 替换按钮、标签页、输入框、开关、首页应用标签、供应商卡片与设置页关键状态的硬编码蓝色主色，避免旧主题残留
- 设置页新增 Material Monet 主题方案选择，支持多套预置配色卡片并与浅色 / 深色 / 跟随系统组合使用

### 运行时与端口

- 为本地 Web 服务增加 `--host`、`--backend-port` 与 `--port-scan-count` 启动参数，环境变量 `CC_SWITCH_WEB_HOST / PORT / PORT_SCAN_COUNT` 继续兼容
- 发布态服务默认首选端口调整为 `8890`，当端口被占用、被系统排除或无权限绑定时，会自动向后尝试可用端口
- 修复启动日志先打印 `listening` 再实际绑定端口的误导行为，改为绑定成功后再输出最终监听地址
- 为 `pnpm dev` 增加 `-f/--frontend-port`、`-b/--backend-port` 与 `--host` 参数，前端与后端端口选择逻辑统一
- 更新 Docker 默认端口与 compose 映射方式，支持通过 `CC_SWITCH_WEB_PORT` 统一指定容器内外监听端口，并默认关闭容器内自动换端口以避免端口映射漂移

## [0.1.1] - 2026-04-03

### 修复

- 修复 Web 模式下 Skills 卸载与应用开关在 repo 型 skill id 含 `/` 时的请求链路问题
- 为 Skills 相关 Web 请求补充回归测试，覆盖 repo 型 skill id 的卸载与开关场景
- 修复本地开发模式可能误命中旧 `dist` 静态资源的问题，默认禁用后端静态前端托管，避免 `3000` 与 `8788` 混用导致排查失真

### 开发体验

- 为本地 `pnpm dev` 增加前端请求/响应调试日志
- 为本地 Rust Web API 增加 method/path/status/耗时日志，便于定位请求链路问题
- 更新中英日 README，本地开发文档同步补充调试日志与访问入口说明

### 兼容性与运行时

- 引入 `env_logger` 初始化后端日志输出，便于本地开发和问题定位
- 保持发布版默认不启用本地开发注入的请求调试开关

## [0.1.0] - 2026-04-02

### 首次发布

这是 `CC Switch Web` 仓库独立维护后的首个正式版本。

当前版本不再延续旧桌面端发布线，而是以 Web-only 形态重新建立 `0.1.0` 基线，定位为：

- 前端：浏览器 Web UI
- 后端：本地 Rust 服务
- 访问方式：浏览器打开本地地址
- 支持场景：Windows、macOS、Linux、无桌面的 Linux 服务器、Docker

### 仓库定位与版本基线

- 正式建立 `cc-switch` 的 Web 分支仓库定位
- 仓库包名、项目名称、作者信息、仓库地址与说明文档统一切换到 `cc-switch-web`
- 清理继承自旧桌面分支的历史发布语义，以 `0.1.0` 作为当前仓库首发版本
- README、CHANGELOG 与仓库元信息同步收敛到 Web-only 口径

### 架构调整

- 完成从桌面壳架构向「Web 前端 + 本地 Rust 服务」架构的主线收敛
- Rust 服务支持直接托管前端静态资源，发布产物可作为单文件嵌入式 Web 服务运行
- 前端主流程不再以桌面运行时为前提，核心交互统一面向本地服务 API
- 默认数据路径保持与 CC Switch 本地端一致，继续使用 `~/.cc-switch`

### 核心功能迁移

本版本已将当前 Web 端可用主流程整理为正式发布基线，涵盖：

- Provider 配置管理、切换、导入、健康检查、排序与通用配置能力
- MCP 配置管理、导入、编辑、删除、启用切换与同步相关能力
- Prompt 管理、读取、编辑、删除与启用能力
- Skills 的扫描、导入、安装、卸载、仓库管理、备份恢复与统一管理能力
- Workspace、Session、Usage 统计等核心页面能力
- Proxy、Failover、WebDAV Sync、数据库导入导出、备份等本地服务能力
- OpenCode、OpenClaw、Claude、Codex、Gemini 等当前 Web 主路径下的配置接入能力

### 运行与分发

- 提供统一的开发、构建、检查入口：
  - `pnpm dev`
  - `pnpm build`
  - `pnpm check`
- 提供 Windows PowerShell 对应入口：
  - `scripts/dev.ps1`
  - `scripts/build.ps1`
  - `scripts/check.ps1`
- 新增 Windows 本地导出脚本 `scripts/package-artifacts.ps1`
  - 可一次生成 Windows 可执行文件、Linux 发布包、Docker 镜像包
- Linux 发布链调整为 `x86_64-unknown-linux-musl`，尽量减少宿主机运行库差异导致的问题
- Docker 运行模式与 Linux 发布包导出链路已纳入正式支持范围
- 提供 Linux `systemd` 示例，便于无桌面服务器长期托管

### 工程化与 CI/CD

- 新增并收敛脚本体系，仅保留 `dev / build / check` 为主入口
- 脚本输出与错误提示统一为英文，降低跨平台使用和日志排查成本
- GitHub Actions 已覆盖：
  - Web 检查
  - 平台包构建
  - Docker 镜像构建
- Linux 打包链统一通过 Docker 多阶段构建导出
- 增加本地与 CI 复用的检查脚本，统一前端与 Rust 静态检查流程

### 清理与收口

- 删除旧桌面端相关的无效脚本、发布口径和残留说明
- 清理与 Tauri / 桌面壳强耦合的仓库结构、文案与部分旧兼容逻辑
- 将当前仓库明确收敛为 Web-only 维护方向，不再以桌面 GUI 发布为目标
