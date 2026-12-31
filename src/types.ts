export type ProviderCategory =
  | "official" // 官方
  | "cn_official" // 开源官方（原"国产官方"）
  | "cloud_provider" // 云服务商（AWS Bedrock 等）
  | "aggregator" // 聚合网站
  | "third_party" // 第三方供应商
  | "local" // 本机推理服务（Ollama、LM Studio 等）
  | "custom" // 自定义
  | "omo" // Oh My OpenCode
  | "omo-slim"; // Oh My OpenCode Slim

/** 库里有、但存的数据读不出来的一条记录：只能删除，原始数据保持不动。 */
export interface UnreadableEntry {
  id: string;
  name: string;
  /** 后端的解析错误，点名是哪一列 */
  error: string;
}

export interface Provider {
  id: string;
  name: string;
  settingsConfig: Record<string, any>; // 应用配置对象：Claude 为 settings.json；Codex 为 { auth, config }
  websiteUrl?: string;
  // 新增：供应商分类（用于差异化提示/能力开关）
  category?: ProviderCategory;
  createdAt?: number; // 添加时间戳（毫秒）
  sortIndex?: number; // 旧版排序索引（兼容保存，Web 展示统一按名称排序）
  // 备注信息
  notes?: string;
  // 可选：供应商元数据（仅存于统一配置存储，不写入 live 配置）
  meta?: ProviderMeta;
  // 图标配置
  icon?: string; // 图标名称（如 "openai", "anthropic"）
  iconColor?: string; // 图标颜色（Hex 格式，如 "#00A67E"）
  // 是否加入故障转移队列
  inFailoverQueue?: boolean;
}

// 自定义端点配置
export interface CustomEndpoint {
  url: string;
  addedAt: number;
  lastUsed?: number;
}

// 端点候选项（用于端点测速弹窗）
export interface EndpointCandidate {
  id?: string;
  url: string;
  isCustom?: boolean;
}

import type { AppId } from "./lib/api/types";
import type { TemplateType } from "./config/constants";
import type { Language } from "./i18n/languages";
import type { PaceWindow } from "./types/subscription";

// 用量查询脚本配置
export interface UsageScript {
  enabled: boolean; // 是否启用用量查询
  language: "javascript"; // 脚本语言
  code: string; // 脚本代码（JSON 格式配置）
  timeout?: number; // 超时时间（秒，默认 10）
  templateType?: TemplateType; // 模板类型（用于后端判断验证规则）
  apiKey?: string; // 用量查询专用的 API Key（通用模板使用）
  baseUrl?: string; // 用量查询专用的 Base URL（通用和 NewAPI 模板使用）
  accessToken?: string; // 访问令牌（NewAPI 模板使用；MiniMax 按量余额存 Admin Key）
  userId?: string; // 用户ID（NewAPI 模板使用）
  codingPlanProvider?: string; // Coding Plan 供应商标识（如 "kimi"）
  autoQueryInterval?: number; // 自动查询间隔（单位：分钟，0 表示禁用）
  autoIntervalMinutes?: number; // 自动查询间隔（分钟）- 别名字段
  request?: {
    // 请求配置
    url?: string; // 请求 URL
    method?: string; // HTTP 方法
    headers?: Record<string, string>; // 请求头
    body?: any; // 请求体
  };
}

// 单个套餐用量数据
export interface UsageData {
  planName?: string; // 套餐名称（可选）
  extra?: string; // 扩展字段，可自由补充需要展示的文本（可选）
  isValid?: boolean; // 套餐是否有效（可选）
  invalidMessage?: string; // 失效原因说明（可选，当 isValid 为 false 时显示）
  total?: number; // 总额度（可选）
  used?: number; // 已用额度（可选）
  remaining?: number; // 剩余额度（可选）
  unit?: string; // 单位（可选）
  paceWindow?: PaceWindow; // 这一档周期的时长（算消耗节奏用；没有时按档名推断）
  remainingKind?: RemainingKind; // `remaining` 不是账户余额时说明是什么
}

/** `remaining` 的含义；缺省是账户余额，`keyLimit` 是这个 Key 自己的剩余上限 */
export type RemainingKind = "keyLimit";

// 用量查询结果（支持多套餐）
export interface UsageResult {
  success: boolean;
  data?: UsageData[]; // 改为数组，支持返回多个套餐
  error?: string;
}

// 供应商单独的模型测试配置
export interface ProviderTestConfig {
  // 是否启用单独配置（false 时使用全局配置）
  enabled: boolean;
  // 测试用的模型名称（覆盖全局配置）
  testModel?: string;
  // 超时时间（秒）
  timeoutSecs?: number;
  // 测试提示词
  testPrompt?: string;
  // 降级阈值（毫秒）
  degradedThresholdMs?: number;
  // 最大重试次数
  maxRetries?: number;
}

// 供应商单独的代理配置
export interface ProviderProxyConfig {
  // 是否启用单独配置（false 时使用全局/系统代理）
  enabled: boolean;
  // 代理类型：http, https, socks5
  proxyType?: "http" | "https" | "socks5";
  // 代理主机
  proxyHost?: string;
  // 代理端口
  proxyPort?: number;
  // 代理用户名（可选）
  proxyUsername?: string;
  // 代理密码（可选）
  proxyPassword?: string;
}

export type AuthBindingSource = "provider_config" | "managed_account";

export interface AuthBinding {
  source: AuthBindingSource;
  authProvider?: string;
  accountId?: string;
}

export interface ClaudeDesktopModelRoute {
  model: string;
  labelOverride?: string;
  supports1m?: boolean;
}

export type CodexChatThinkingParam =
  | "none"
  | "thinking"
  | "enable_thinking"
  | "reasoning_split";

export type CodexChatEffortParam =
  | "none"
  | "reasoning_effort"
  | "reasoning.effort";

export type CodexChatEffortValueMode =
  | "passthrough"
  | "low_high"
  | "deepseek"
  | "openrouter"
  | "zen";

export type CodexChatReasoningOutputFormat =
  | "auto"
  | "reasoning_content"
  | "reasoning"
  | "reasoning_details"
  | "think_tags";

export interface CodexChatReasoning {
  supportsThinking?: boolean;
  supportsEffort?: boolean;
  thinkingParam?: CodexChatThinkingParam;
  effortParam?: CodexChatEffortParam;
  effortValueMode?: CodexChatEffortValueMode;
  outputFormat?: CodexChatReasoningOutputFormat;
}

export type PromptCacheRoutingMode = "auto" | "enabled" | "disabled";

/** 本地路由发给上游时用不用流式（#10139、#8884）；缺省 = 跟随客户端。 */
export type UpstreamStreamMode = "stream" | "nonStream";

export interface LocalProxyRequestOverrides {
  headers?: Record<string, string>;
  body?: Record<string, unknown>;
}

// 供应商元数据（多数字段是 camelCase，与后端的 serde 名一致；只有历史字段 custom_endpoints、usage_script 是 snake_case）
export interface ClaudeStackModel {
  model: string;
  displayName?: string;
  oneM?: boolean;
}

export interface ProviderMeta {
  /** 参考成本倍率：经本地路由的请求按此倍率估算花费；没有即 1 倍 */
  billingMultiplier?: string;
  /** DeepSeek 峰谷计价；不存 = 按地址决定（`PeakPricingField`） */
  peakPricing?: boolean;
  stackModels?: ClaudeStackModel[];
  // 自定义端点：以 URL 为键，值为端点信息
  custom_endpoints?: Record<string, CustomEndpoint>;
  // 是否在切换/同步到 live 时应用通用配置片段
  commonConfigEnabled?: boolean;
  // Claude Desktop 3P 配置写入模式
  claudeDesktopMode?: "direct" | "proxy";
  // Claude Desktop 本地路由模式：Claude-safe route -> upstream model
  claudeDesktopModelRoutes?: Record<string, ClaudeDesktopModelRoute>;
  // 用量查询脚本配置
  usage_script?: UsageScript;
  // 请求地址管理：测速后自动选择最佳端点
  endpointAutoSelect?: boolean;
  // 预设识别 key（Gemini 据此识别 Google 官方 / PackyCode；Web 不展示推广文案）
  partnerPromotionKey?: string;
  // 供应商单独的模型测试配置
  testConfig?: ProviderTestConfig;
  // 供应商单独的代理配置
  proxyConfig?: ProviderProxyConfig;
  // 供应商成本倍率
  costMultiplier?: string;
  // 供应商计费模式来源
  pricingModelSource?: string;
  // API 格式（Claude / Codex 供应商使用）
  // - "anthropic": 原生 Anthropic Messages API 格式，直接透传
  // - "openai_chat": OpenAI Chat Completions 格式，需要格式转换
  // - "openai_responses": OpenAI Responses API 格式，需要格式转换
  // - "gemini_native": Gemini Native generateContent API 格式，需要格式转换
  apiFormat?:
    | "anthropic"
    | "openai_chat"
    | "openai_responses"
    | "gemini_native";
  // Missing means automatic capability routing, including legacy Copilot cards.
  // 托管 Codex Copilot 用它代替 apiFormat；缺省或不认识的值按自动处理。
  // 存原始字符串，新版本写下的选项经编辑保存也不丢。
  codexCopilotApiFormat?: string;
  // 通用认证绑定
  authBinding?: AuthBinding;
  // Grok Build 官方卡可选联动的 Grok Build Desktop 账号 ID
  grokDesktopAccountId?: string;
  // Grok Build 第三方卡：切换时把地址和 Key 也写进 Grok Build Desktop（默认不写）
  grokDesktopSync?: boolean;
  // Claude 认证字段名
  apiKeyField?: ClaudeApiKeyField;
  // 是否将 base_url 视为完整 API 端点（代理直接使用此 URL，不拼接路径）
  isFullUrl?: boolean;
  // Prompt cache key for OpenAI-compatible endpoints (improves cache hit rate)
  promptCacheKey?: string;
  // Codex Responses -> Chat 转换的会话级提示词缓存路由
  promptCacheRouting?: PromptCacheRoutingMode;
  // Codex Responses -> Chat Completions 推理能力元数据
  codexChatReasoning?: CodexChatReasoning;
  // Claude route → OpenAI Chat / Responses: how the client's thinking effort is sent upstream (absent = auto)
  claudeReasoningEffort?: ClaudeReasoningEffortMode;
  // 本地代理转发使用的自定义 User-Agent
  customUserAgent?: string;
  // Per-provider outbound proxy URL. Ignored while the global proxy is enabled.
  proxyUrl?: string;
  // 协议转换完成后应用到上游请求的本地代理覆盖项
  localProxyRequestOverrides?: LocalProxyRequestOverrides;
  // 本地代理发往上游时是否流式；返回时由代理还原成客户端要的形态
  upstreamStreamMode?: UpstreamStreamMode;
  // 累加模式应用中，该 provider 是否已写入 live config
  liveConfigManaged?: boolean;
  // Source format is needed for package-less OpenCode built-in overrides.
  opencodeConfigFormat?: "v1" | "v2";
  // 供应商类型（用于识别 Copilot 等特殊供应商）
  providerType?: string;
  // GitHub Copilot 关联账号 ID（旧字段，保留兼容读取）
  githubAccountId?: string;
}

// Skill 同步方式
export type SkillSyncMethod = "auto" | "symlink" | "copy";

// Skill 存储位置
export type SkillStorageLocation = "cc_switch" | "unified";

// Claude API 格式类型
// - "anthropic": 原生 Anthropic Messages API 格式，直接透传
// - "openai_chat": OpenAI Chat Completions 格式，需要格式转换
// - "openai_responses": OpenAI Responses API 格式，需要格式转换
// - "gemini_native": Gemini Native generateContent API 格式，需要格式转换
export type ClaudeApiFormat =
  | "anthropic"
  | "openai_chat"
  | "openai_responses"
  | "gemini_native";

// Claude 路由经 OpenAI Chat / Responses 转发时思考档位的发法；缺省 = 自动
export type ClaudeReasoningEffortMode = "off" | "passthrough";

// Codex API 格式类型（跟随上游 cc-switch 1c82b8a3）
// - "openai_responses": OpenAI Responses API 格式，直接透传
// - "openai_chat": OpenAI Chat Completions 格式，需要本地路由转换
// - "gemini_native": Gemini Native generateContent 格式，需要本地路由转换（上游 2f4b9abbe）
export type CodexApiFormat =
  | "openai_responses"
  | "openai_chat"
  | "gemini_native";

export type CodexCopilotApiFormat = "auto" | "openai_responses" | "openai_chat";

// Codex 用工具的方式（目录行的 `tool_mode`）：直接调用每个工具，或只给一个 exec 工具、
// 由模型写代码调用其余工具。不选就跟随生成目录的默认值（上游 ff0d1c434）。
export type CodexToolMode = "direct" | "code_mode_only";

export interface CodexCatalogModel {
  model: string;
  displayName?: string;
  contextWindow?: string | number;
  /** 逐行 Fast / Lite（只在原生 Responses 下写进目录），不写时两个都按关 */
  fast?: boolean;
  lite?: boolean;
  /** 逐行工具模式，同样只在原生 Responses 下写进目录 */
  toolMode?: CodexToolMode;
  supportsParallelToolCalls?: boolean;
  inputModalities?: string[];
  baseInstructions?: string;
  reasoningLevels?: string[];
  defaultReasoningLevel?: string;
}

// Claude 认证字段类型
export type ClaudeApiKeyField = "ANTHROPIC_AUTH_TOKEN" | "ANTHROPIC_API_KEY";

// 主页面显示的应用配置
export type VisibleApps = Record<AppId, boolean>;

// WebDAV 同步状态
export interface WebDavSyncStatus {
  lastSyncAt?: number | null;
  lastError?: string | null;
  lastErrorSource?: string | null;
  lastRemoteEtag?: string | null;
  lastLocalManifestHash?: string | null;
  lastRemoteManifestHash?: string | null;
}

// WebDAV 同步配置
export interface WebDavSyncSettings {
  enabled?: boolean;
  autoSync?: boolean;
  baseUrl?: string;
  username?: string;
  password?: string;
  remoteRoot?: string;
  profile?: string;
  /** 云数据加密口令：只在保存时发给服务端，服务端从不回传（读回总是空） */
  encryptionKey?: string;
  /** 服务端是否已存了加密口令（只读） */
  encryptionKeySet?: boolean;
  status?: WebDavSyncStatus;
}

export type RemoteSnapshotLayout = "current" | "legacy";

export type RemoteEncryptionStatus =
  | "none"
  | "matched"
  | "missing_key"
  | "key_mismatch"
  | "unsupported_version"
  | "malformed";

// 远端快照信息（下载前预览）
export interface RemoteSnapshotInfo {
  deviceName: string;
  createdAt: string;
  snapshotId: string;
  version: number;
  protocolVersion: number;
  dbCompatVersion?: number | null;
  compatible: boolean;
  artifacts: string[];
  layout: RemoteSnapshotLayout;
  remotePath: string;
  encrypted?: boolean;
  encryptionStatus?: RemoteEncryptionStatus;
}

/** 用量金额的显示方式；对应 Rust `UsageDisplaySettings`。保存时后端丢掉认不出的值，前端读取时再兜底。 */
export interface UsageDisplaySettings {
  /** 显示币种（见 `DISPLAY_CURRENCIES`），缺省为 USD */
  currency?: string;
  /** 1 美元折多少目标币种，按币种存 */
  exchangeRates?: Record<string, number>;
  /** 侧栏「今日」显示哪几项（见 `SIDEBAR_TODAY_ITEMS`），缺省只显示金额；空列表＝不显示 */
  sidebarTodayItems?: string[];
  /** 请求日志列显隐：只存用户改过的列（列 id → 是否显示） */
  requestLogColumns?: Record<string, boolean>;
  /** 用量趋势图的样式（见 `TREND_CHART_TYPES`），缺省为柱形图 */
  trendChartType?: string;
  /** 汇率来源（"auto" 自动获取 / "manual" 手动填写），缺省为 manual，只有用户主动选自动才联网 */
  rateSource?: string;
  /** 自动获取到的汇率，按币种存；与手填的 `exchangeRates` 分开，切回手动不丢手填值 */
  autoExchangeRates?: Record<string, number>;
  /** 上次成功取到汇率的时间（毫秒时间戳） */
  rateFetchedAt?: number;
  /** 上次取到汇率的实际数据源（后端返回的 source），用于界面署名 */
  rateProvider?: string;
}

/** 后端 `fetch_exchange_rates` 的返回：1 美元折多少目标币种 */
export interface FetchedExchangeRates {
  rates: Record<string, number>;
  fetchedAt: number;
  /** 实际取到数据的源，界面标注用 */
  source: string;
}

// 应用设置类型（用于设置对话框与 Tauri API）

// 应用设置类型（用于设置页与本地 Web API）
// 存储在本地 ~/.cc-switch-web/settings.json，不随数据库同步
export interface Settings {
  // ===== 设备级 UI 设置 =====
  // 是否启用主页面本地代理功能（默认关闭）
  enableLocalProxy?: boolean;
  // 让之后创建的官方 Codex 会话与第三方 Provider 共用恢复历史入口
  unifyCodexSessionHistory?: boolean;
  // 用户选择把已有官方会话迁入统一历史；迁移失败时用于启动重试
  unifyCodexMigrateExisting?: boolean;
  // Codex 聚合：合并目录里每个模型都用经典子 agent 工具（默认开）
  codexStackClassicTools?: boolean;
  // Codex 聚合：子 agent 默认用的模型（`ccs-<key>/<model>`）和推理强度；不设时跟随主模型
  codexStackSubagentModel?: string;
  codexStackSubagentReasoningEffort?: string;
  // Codex 聚合：自动审批（Auto Review）用的模型（`ccs-<key>/<model>`）；不设时用 Codex 的默认
  codexStackAutoReviewModel?: string;
  // 未开启路由接管时切换第三方 Codex 供应商仍保留 auth.json 里的 ChatGPT 官方登录（默认关）
  preserveCodexOfficialAuthOnSwitch?: boolean;
  // Codex 本地路由里官方请求的额度耗尽前保护（默认开；阈值是使用率百分比，1–99）
  codexQuotaProtection?: {
    enabled: boolean;
    fiveHourThreshold: number;
    weeklyThreshold: number;
  };
  // 路由 / 聚合模式下暂停使用 Codex 官方登录（官方额度用完、发送键被锁时的应急开关；默认关）
  codexProxyWithoutOfficialLogin?: boolean;
  // User has confirmed the local proxy first-run notice
  proxyConfirmed?: boolean;
  // User has confirmed the usage query first-run notice
  usageConfirmed?: boolean;
  // 用量页的自动刷新间隔（毫秒）：用量页打开时按它扫描会话日志并刷新统计
  usageDashboardRefreshIntervalMs?: number;
  // 用量金额的显示币种与汇率等显示偏好（只影响显示，库里一律存美元）
  usageDisplay?: UsageDisplaySettings;
  // 会话用量自动扫描开关（默认开启=自动模式；关闭后仅手动同步时扫描会话日志，代理记账不受影响）
  sessionAutoSyncEnabled?: boolean;
  // 会话页搜索消息正文（默认关闭；开启后在数据目录建 session-index.db 索引，关闭时删除索引）
  sessionContentSearchEnabled?: boolean;
  // User has confirmed the stream check first-run notice
  streamCheckConfirmed?: boolean;
  // Whether to show the failover toggle independently on the main page
  enableFailoverToggle?: boolean;
  // Whether to show the project Profile switcher on the main page
  showProfileSwitcher?: boolean;
  // 供应商页的搜索按钮（默认显示；隐藏后 ⌘F / Ctrl+F 仍可打开搜索）
  showProviderSearch?: boolean;
  // User has confirmed the failover toggle first-run notice
  failoverConfirmed?: boolean;
  // User has confirmed the first-run welcome notice
  firstRunNoticeConfirmed?: boolean;
  // User has finished or skipped the onboarding tour (shown once to every user,
  // including those who dismissed the old welcome dialog)
  onboardingTourSeen?: boolean;
  // User has confirmed the auto-sync traffic warning
  autoSyncConfirmed?: boolean;
  // User has confirmed the common config first-run notice
  commonConfigConfirmed?: boolean;
  // Sync Claude Code plugin config when switching providers
  enableClaudePluginIntegration?: boolean;
  // Copilot CLI 自带模型卡同步到服务端本机 VS Code Copilot 插件（默认关）
  copilotVscode?: { enabled: boolean; targets: string[] };
  // Launch CC Switch Web local service on system startup
  launchOnStartup?: boolean;
  // Skip Claude Code first-run confirmation
  skipClaudeOnboarding?: boolean;
  // 首选语言（可选，默认中文）
  language?: Language;
  // Qoder CLI 用哪个版本（设备级）：没设时中文界面默认国内版，其余默认国际版
  qoderEdition?: "global" | "cn";
  // 只读：后端实际生效的 Qoder 版本（含没选版本时的回落），读设置时由后端给出，保存时忽略
  effectiveQoderEdition?: "global" | "cn";
  // WorkBuddy 用哪个版本（设备级）：没设时中文界面默认国内版，其余默认国际版；
  // 已在用国内版的机器启动时会固定为国内版
  workbuddyEdition?: "global" | "cn";
  // 只读：后端实际生效的 WorkBuddy 版本（含没选版本时的回落），读设置时由后端给出，保存时忽略
  effectiveWorkbuddyEdition?: "global" | "cn";
  // 按档的额度百分比写剩余还是已用（默认剩余；余额、Credits 不受影响）
  quotaDisplay?: "left" | "used";
  // 额度消耗节奏（快慢标签与进度条时间基准线，默认显示）。Web 没有托盘面板，只写 all / off；
  // tray、main 是桌面版写下的值，分别按关、开处理
  quotaPaceDisplay?: "all" | "tray" | "main" | "off";
  // 官方账号额度只在手动刷新时查询（授权中心「自动查询额度」开关；默认自动查询）
  officialQuotaManualOnly?: boolean;

  // 只读：全新安装要自动打开教程时才有（没有＝不弹）。waiting：选完才从各应用导入；
  // released：已经按全部启用工作了，选的按差异保存。由后端给出，保存时忽略
  initialSetup?: "waiting" | "released";

  // 主页面显示的应用（默认全部显示）
  visibleApps?: VisibleApps;
  // 只读：启用的应用（没有这个字段＝全部启用）。只能经 set_app_managed 修改，保存设置时后端忽略
  managedApps?: string[];
  // 只读：关掉的功能（没有这个字段＝全部开着）。只能经 set_feature_enabled 修改，保存时后端忽略
  disabledFeatures?: string[];
  // 应用页和侧栏的应用顺序（应用 ID，拖动排序后写入；缺的应用按默认顺序插回）
  appOrder?: string[];
  // 授权中心里用户自己隐藏的服务（AuthCenterTarget）
  hiddenAuthSections?: string[];
  // 授权中心里各服务的顺序；没列出的按默认顺序排在后面
  authSectionOrder?: string[];
  // 只读：每个命令行工具选定的安装（服务端上的绝对路径，或 "bundled"），缺省为自动选择。
  // 只能经 set_preferred_tool_installation 修改，保存设置时后端忽略这两项
  preferredCliPaths?: Record<string, string>;
  // 只读：每个命令行工具停用的安装路径
  disabledCliPaths?: Record<string, string[]>;

  // ===== 设备级目录覆盖 =====
  // 覆盖 Claude Code 配置目录（可选）
  claudeConfigDir?: string;
  // 覆盖 Claude Desktop 配置目录（可选）
  claudeDesktopConfigDir?: string;
  // 覆盖 Codex 配置目录（可选）
  codexConfigDir?: string;
  // 覆盖 Gemini 配置目录（可选）
  geminiConfigDir?: string;
  // 覆盖 Grok Build 配置目录（可选）
  grokConfigDir?: string;
  // 覆盖 OpenCode 配置目录（可选）
  opencodeConfigDir?: string;
  // 覆盖 OpenClaw 配置目录（可选）
  openclawConfigDir?: string;
  // 覆盖 Hermes 配置目录（可选）
  hermesConfigDir?: string;
  // 覆盖 Pi Agent 配置目录（可选）
  piConfigDir?: string;
  // 覆盖 MiniMax Code 数据目录（可选）
  mcodeConfigDir?: string;
  // 覆盖 Kimi Code 主目录（可选）
  kimiConfigDir?: string;
  // 覆盖 Oh My Pi 配置目录（可选，默认 ~/.omp/agent）
  ompConfigDir?: string;
  // 覆盖 DeepSeek Harness 主目录（相当于 DSH_HOME，可选）
  dshConfigDir?: string;
  // 覆盖 Antigravity 配置根目录（可选，默认 ~/.gemini）
  agyConfigDir?: string;
  // 覆盖 GitHub Copilot CLI 配置目录（可选）
  copilotConfigDir?: string;
  // 覆盖 WorkBuddy（国内版）数据目录（可选）
  workbuddyConfigDir?: string;
  // 覆盖 WorkBuddy AI（国际版）数据目录（可选）
  workbuddyAiConfigDir?: string;
  // 覆盖 CodeBuddy 配置目录（可选）
  codebuddyConfigDir?: string;
  // 覆盖 ZCode 配置目录（可选）
  zcodeConfigDir?: string;
  // 覆盖 Qoder CLI（国际版）配置目录（可选）
  qoderConfigDir?: string;
  // 覆盖 Qoder CLI（国内版）配置目录（可选）
  qoderCnConfigDir?: string;
  // 覆盖 Step Code 配置根目录（可选）
  stepcodeConfigDir?: string;

  // ===== 当前供应商 ID（设备级）=====
  // 当前 Claude 供应商 ID（优先于数据库 is_current）
  currentProviderClaude?: string;
  // 当前 Codex 供应商 ID（优先于数据库 is_current）
  currentProviderCodex?: string;
  // 当前 Gemini 供应商 ID（优先于数据库 is_current）
  currentProviderGemini?: string;

  // ===== Skill 同步设置 =====
  // Skill 同步方式：auto（默认，优先 symlink）、symlink、copy
  skillSyncMethod?: SkillSyncMethod;
  // Skill 存储位置：cc_switch（默认）或 unified（~/.agents/skills/）
  skillStorageLocation?: SkillStorageLocation;

  // ===== WebDAV v2 同步设置 =====
  webdavSync?: WebDavSyncSettings;

  // ===== 备份策略设置 =====
  // Auto-backup interval in hours (0=disabled, default 24)
  backupIntervalHours?: number;
  // Maximum backup files to retain (default 10)
  backupRetainCount?: number;
  // Total size limit for the backups folder in MB (unset or 0 = unlimited, default)
  backupMaxTotalMb?: number;

  // ===== 终端设置 =====
  // 首选终端应用
  preferredTerminal?: string;
}

/** 原文 UTF-16 坐标，左闭右开；不得切开代理对。 */
export interface SessionTextRange {
  start: number;
  end: number;
}

/** 一条命中消息的摘录 */
export interface SessionContentSnippet {
  /** 摘录所在消息在会话里的序号 */
  messageIndex: number;
  /** 命中词附近的纯文本，空白已压缩 */
  text: string;
  /** 按完整消息匹配后映射到最终 text 的位置，避免截断改变上下文小写规则。 */
  highlights: SessionTextRange[];
}

/** 会话正文搜索的命中（search_session_content）：最多 3 条摘录，第一条最相关 */
export interface SessionContentHit {
  providerId: string;
  sourcePath: string;
  snippets: SessionContentSnippet[];
  /** 命中的消息条数 */
  matchCount: number;
}

/** 正文索引的进度；running 为 false 且 processed === total 时索引已是最新 */
export interface SessionIndexStatus {
  running: boolean;
  processed: number;
  total: number;
}

export interface SessionContentSearchResult {
  hits: SessionContentHit[];
  status: SessionIndexStatus;
}

export interface SessionMeta {
  providerId: string;
  sessionId: string;
  title?: string;
  summary?: string;
  projectDir?: string | null;
  createdAt?: number;
  lastActiveAt?: number;
  sourcePath?: string;
  resumeCommand?: string;
}

export type ToolKind =
  | "shell"
  | "read"
  | "search"
  | "edit"
  | "write"
  | "web"
  | "mcp"
  | "agent"
  | "ask"
  | "todo"
  | "other";

export type ToolStatus =
  | "success"
  | "error"
  | "interrupted"
  | "pending"
  | "unknown";

export type EventKind =
  | "aborted"
  | "compaction"
  | "model_change"
  | "thinking_level"
  | "hook"
  | "pr_link"
  | "slash_command"
  | "info"
  | "error"
  | "sub_agent"
  | "goal"
  | "cold_storage"
  | "other";

/** 大内容的「按需取」引用：前端不解析，原样回传给后端 */
export type ContentRef =
  | { kind: "jsonl"; offset: number; len: number; pointer: string }
  | {
      kind: "sqlite";
      table: string;
      id: string;
      column: string;
      pointer: string;
    }
  | { kind: "file"; relPath: string; pointer: string }
  | { kind: "sidecar"; relPath: string };

export type ImageSource =
  | { kind: "inline"; content: ContentRef }
  | { kind: "local_file"; path: string };

export interface ImageRef {
  source: ImageSource;
  mediaType: string;
  /** 解码后的字节数估算 */
  size: number;
  alt?: string;
}

export interface DiffFile {
  path: string;
  op: "add" | "update" | "delete" | "rename";
  added: number;
  removed: number;
}

export interface DiffSummary {
  files: DiffFile[];
  added: number;
  removed: number;
  full?: ContentRef;
}

export interface TextBlock {
  type: "text";
  /** 正文；带 full 时只是预览（超长注入文本） */
  text: string;
  full?: ContentRef;
}

export interface ThinkingBlock {
  type: "thinking";
  /** 可见正文的预览；可能为空（加密/只有签名） */
  text: string;
  summary?: string;
  redacted?: boolean;
  durationMs?: number;
  full?: ContentRef;
}

export interface ToolCallBlock {
  type: "tool_call";
  /** 与 ToolResultBlock.callId 配对 */
  id: string;
  rawName: string;
  kind: ToolKind;
  title: string;
  detail?: string;
  server?: string;
  inputPreview: string;
  inputTotalLen: number;
  inputFull?: ContentRef;
  diff?: DiffSummary;
  byUser?: boolean;
}

export interface ToolResultBlock {
  type: "tool_result";
  /** 为空串表示源数据没有配对信息，显示为通用「工具输出」 */
  callId: string;
  status: ToolStatus;
  preview: string;
  totalLen: number;
  lineCount: number;
  truncated: boolean;
  full?: ContentRef;
  exitCode?: number;
  durationMs?: number;
  images?: ImageRef[];
  savedPath?: string;
}

export interface ImageBlock {
  type: "image";
  image: ImageRef;
}

export interface EventBlock {
  type: "event";
  kind: EventKind;
  /** 说明；带 full 时只是预览（压缩摘要等长文本） */
  text?: string;
  url?: string;
  full?: ContentRef;
}

export interface StepBlock {
  type: "step";
  phase: "start" | "finish";
  tokens?: number;
  costUsd?: number;
  reason?: string;
}

export type SessionBlock =
  | TextBlock
  | ThinkingBlock
  | ToolCallBlock
  | ToolResultBlock
  | ImageBlock
  | EventBlock
  | StepBlock;

export interface MessageMeta {
  model?: string;
  inputTokens?: number;
  outputTokens?: number;
  cacheReadTokens?: number;
  cacheWriteTokens?: number;
  reasoningTokens?: number;
  costUsd?: number;
  durationMs?: number;
  stopReason?: string;
}

export interface SessionMessage {
  role: string;
  /**
   * 旧格式的纯文本内容：只有 blocks 缺失时（旧后端）才下发，
   * 有 blocks 时前端一律从 blocks 推导（见 reader/turns.ts `messageText`）
   */
  content?: string;
  ts?: number;
  id?: string;
  turnId?: string;
  injected?: boolean;
  /** 旧后端 / 尚未迁移的解析器会省略 → 前端按 content 兜底 */
  blocks?: SessionBlock[];
  meta?: MessageMeta;
}

export interface TurnIndex {
  turnId: string;
  firstMessageIndex: number;
  lastMessageIndex: number;
  questionPreview: string;
  ts?: number;
  stepCount: number;
  errorCount: number;
  hasFinalReply: boolean;
  aborted: boolean;
}

export type TranscriptChunk =
  | {
      type: "header";
      total: number;
      turns: TurnIndex[];
      cached: boolean;
      parseMs: number;
    }
  | { type: "messages"; start: number; messages: SessionMessage[] }
  | { type: "done"; payloadBytes: number }
  | { type: "error"; message: string };

// MCP 服务器连接参数（宽松：允许扩展字段）
export interface McpServerSpec {
  // 可选：社区常见 .mcp.json 中 stdio 配置可不写 type
  type?: "stdio" | "http" | "sse";
  // stdio 字段
  command?: string;
  args?: string[];
  env?: Record<string, string>;
  cwd?: string;
  // http 和 sse 字段
  url?: string;
  headers?: Record<string, string>;
  // 通用字段
  [key: string]: any;
}

// v3.7.0: MCP 服务器应用启用状态
export interface McpApps {
  mcode?: boolean;
  claude: boolean;
  "claude-desktop": boolean;
  codex: boolean;
  gemini: boolean;
  grokbuild: boolean;
  opencode: boolean;
  openclaw: boolean;
  hermes: boolean;
  pi?: boolean;
  kimi?: boolean;
  dsh?: boolean;
  agy?: boolean;
  omp?: boolean;
  copilot?: boolean;
  workbuddy?: boolean;
  codebuddy?: boolean;
  zcode?: boolean;
  qoder?: boolean;
  stepcode?: boolean;
}

// MCP 服务器条目（v3.7.0 统一结构）
export interface McpServer {
  id: string;
  name: string;
  server: McpServerSpec;
  apps: McpApps; // v3.7.0: 标记应用到哪些客户端
  description?: string;
  tags?: string[];
  homepage?: string;
  docs?: string;
  // 兼容旧字段（v3.6.x 及以前）
  enabled?: boolean; // 已废弃，v3.7.0 使用 apps 字段
  source?: string;
  [key: string]: any;
}

// MCP 服务器映射（id -> McpServer）
export type McpServersMap = Record<string, McpServer>;

// ============================================================================
// 统一供应商（Universal Provider）- 跨应用共享配置
// ============================================================================

// 统一供应商的应用启用状态
export interface UniversalProviderApps {
  claude: boolean;
  codex: boolean;
  gemini: boolean;
}

// Claude 模型配置
export interface ClaudeModelConfig {
  model?: string;
  haikuModel?: string;
  sonnetModel?: string;
  opusModel?: string;
}

// Codex 模型配置
export interface CodexModelConfig {
  model?: string;
  reasoningEffort?: string;
}

// Gemini 模型配置
export interface GeminiModelConfig {
  model?: string;
}

// 各应用的模型配置
export interface UniversalProviderModels {
  claude?: ClaudeModelConfig;
  codex?: CodexModelConfig;
  gemini?: GeminiModelConfig;
}

// 统一供应商（跨应用共享配置）
export interface UniversalProvider {
  id: string;
  name: string;
  providerType: string; // "newapi" | "custom" 等
  apps: UniversalProviderApps;
  baseUrl: string;
  apiKey: string;
  models: UniversalProviderModels;
  websiteUrl?: string;
  notes?: string;
  icon?: string;
  iconColor?: string;
  meta?: ProviderMeta;
  createdAt?: number;
  sortIndex?: number;
}

// 统一供应商映射（id -> UniversalProvider）
export type UniversalProvidersMap = Record<string, UniversalProvider>;

// ============================================================================
// OpenCode 专属配置（v3.9.2+）
// ============================================================================

// OpenCode 模型配置
export interface OpenCodeModel {
  name: string;
  limit?: {
    context?: number;
    output?: number;
  };
  options?: Record<string, unknown>; // 模型级别额外选项（provider 路由等）
  // 支持任意额外字段（cost、modalities、thinking、variants 等）
  [key: string]: unknown;
}

// OpenCode 供应商选项
export interface OpenCodeProviderOptions {
  baseURL?: string;
  apiKey?: string;
  headers?: Record<string, string>;
  // 支持额外选项（timeout, setCacheKey 等）
  [key: string]: unknown;
}

// OpenCode 供应商配置（settings_config 结构）
export interface OpenCodeProviderConfig {
  npm: string; // AI SDK 包名，如 "@ai-sdk/openai-compatible"
  name?: string; // 供应商显示名称
  options: OpenCodeProviderOptions;
  models: Record<string, OpenCodeModel>;
}

// ============================================================================
// OpenClaw 专属配置（v3.11.0+）
// ============================================================================

// OpenClaw 模型配置
export interface OpenClawModel {
  id: string;
  name: string;
  alias?: string;
  reasoning?: boolean; // 是否支持推理模式（如 o1、DeepSeek R1）
  input?: string[]; // 支持的输入类型（如 ["text"]、["text", "image"]）
  cost?: {
    input: number;
    output: number;
    cacheRead?: number; // 缓存读取价格
    cacheWrite?: number; // 缓存写入价格
  };
  contextWindow?: number;
  maxTokens?: number; // 最大输出 token 数
  compat?: {
    maxTokensField?: string; // 最大输出 token 请求字段名（如 "max_tokens"）
    supportsTools?: boolean; // 自定义供应商声明模型支持工具调用
    toolSchemaProfile?: string; // 工具 schema 清理档案（如 llama-server 用 "llamacpp"）
    supportsReasoningEffort?: boolean; // 接受 reasoning effort 参数
    supportedReasoningEfforts?: string[]; // 接口接受的 effort 档位
  };
}

// OpenClaw 默认模型配置（agents.defaults.model）
export interface OpenClawDefaultModel {
  primary: string;
  fallbacks?: string[];
}

// OpenClaw 模型目录条目（agents.defaults.models 中的值）
export interface OpenClawModelCatalogEntry {
  alias?: string;
  params?: { thinking?: string };
}

export interface OpenClawHealthWarning {
  code: string;
  message: string;
  path?: string;
}

export interface OpenClawWriteOutcome {
  backupPath?: string;
  warnings: OpenClawHealthWarning[];
}

export type OpenClawToolsProfile = "minimal" | "coding" | "messaging" | "full";

// OpenClaw 供应商配置（settings_config 结构）
// 对应 OpenClaw 的 models.providers.<provider-id> 配置
export interface OpenClawProviderConfig {
  baseUrl?: string; // API 端点
  apiKey?: string; // API 密钥
  api?: string; // API 协议类型（如 "openai-completions"、"anthropic"）
  models?: OpenClawModel[]; // 可用模型列表
  headers?: Record<string, string>; // 自定义请求头（如 User-Agent）
  authHeader?: boolean; // 供应商自定义认证开关（如 Longcat）
}

// OpenClaw agents.defaults 完整配置
export interface OpenClawAgentsDefaults {
  model?: OpenClawDefaultModel;
  models?: Record<string, OpenClawModelCatalogEntry>;
  timeoutSeconds?: number;
  timeout?: number;
  [key: string]: unknown; // preserve unknown fields
}

// OpenClaw env 配置（openclaw.json 的 env 节点）
export interface OpenClawEnvConfig {
  [key: string]: unknown;
}

// OpenClaw tools 配置（openclaw.json 的 tools 节点）
export interface OpenClawToolsConfig {
  profile?: OpenClawToolsProfile | string;
  allow?: string[];
  deny?: string[];
  [key: string]: unknown; // preserve unknown fields
}

// ============================================================================
// Hermes Agent 专属配置
// ============================================================================

export interface HermesHealthWarning {
  code: string;
  message: string;
  path?: string;
}

export interface HermesModelConfig {
  default?: string;
  provider?: string;
  baseUrl?: string;
  contextLength?: number;
  maxTokens?: number;
}

export type HermesMemoryKind = "memory" | "user";

export interface HermesMemoryLimits {
  memory: number;
  user: number;
  memoryEnabled: boolean;
  userEnabled: boolean;
}

// ============================================================================
// ZCode Agent 专属配置
// 对应 ~/.zcode/v2/provider_config.json 的个人规则（providerConfigRules.providerRules[]）
// ============================================================================

// ZCode 模型配置
export interface ZCodeModel {
  name?: string;
  limit?: {
    context?: number;
    output?: number;
  };
  modalities?: {
    input: string[];
    output: string[];
  };
  reasoning?: {
    enabled?: boolean;
    variants?: string[];
    defaultVariant?: string;
  };
  // 支持任意额外字段（cost 等）
  [key: string]: unknown;
}

// ZCode 供应商选项
export interface ZCodeProviderOptions {
  baseURL?: string;
  apiKey?: string;
  // 支持额外选项（headers 等）
  [key: string]: unknown;
}

// ZCode 供应商配置（settings_config 结构）
export interface ZCodeProviderConfig {
  name?: string;
  kind?: string; // "anthropic" | "openai-compatible" | "openai"
  options?: ZCodeProviderOptions;
  enabled?: boolean | null;
  source?: string;
  models?: Record<string, ZCodeModel>;
  // 支持任意额外字段
  [key: string]: unknown;
}
