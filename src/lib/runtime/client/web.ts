import type {
  SkillDiscoveryResult,
  SkillUpdateCheckResult,
  SkillAppSyncOutcome,
} from "@/lib/api/skills";
import type {
  AppMode,
  AppModeView,
  RouteSwitchResult,
  StackRoleBindings,
} from "@/types/proxy";
import type { FetchedExchangeRates, Settings } from "@/types";
import type { QoderEdition } from "@/config/qoder";
import type { WorkBuddyEdition } from "@/config/workbuddy";
import type {
  AddCustomIconResult,
  CustomIconEntry,
} from "@/lib/api/customIcons";
import type {
  CustomEndpoint,
  Provider,
  UniversalProvider,
  UniversalProvidersMap,
  UsageResult,
} from "@/types";
import type { McpServer, McpServersMap, UnreadableEntry } from "@/types";
import type { RemoteSnapshotInfo, WebDavSyncSettings } from "@/types";
import type {
  HermesHealthWarning,
  HermesModelConfig,
  HermesMemoryKind,
  HermesMemoryLimits,
  OpenClawAgentsDefaults,
  OpenClawDefaultModel,
  OpenClawEnvConfig,
  OpenClawHealthWarning,
  OpenClawModelCatalogEntry,
  OpenClawToolsConfig,
  OpenClawWriteOutcome,
} from "@/types";
import type {
  SessionContentSearchResult,
  SessionIndexStatus,
  SessionMessage,
  SessionMeta,
} from "@/types";
import type {
  PiCurrentState,
  PiPromptFileKind,
  PiPromptFileSnapshot,
  PiPromptTemplate,
  PiSessionDiscovery,
} from "@/lib/api/pi";
import type { AppId } from "@/lib/api";
import type { Prompt } from "@/lib/api";
import type {
  BackupEntry,
  CcSwitchMigrationResult,
  ConfigDownloadResult,
  ConfigTransferResult,
  LogConfig,
  OptimizerConfig,
  PrivacyFilterConfig,
  RectifierConfig,
} from "@/lib/api/settings";
import type { StreamCheckConfig } from "@/lib/api/model-test";
import type { OmoLocalFileData } from "@/types/omo";
import type {
  DeleteSessionOptions,
  DeleteSessionResult,
  LaunchSessionTerminalOptions,
} from "@/lib/api/sessions";
import type {
  Profile,
  ProfilesResponse,
  ProfileScope,
  UpdateProfileOptions,
} from "@/lib/api/profiles";
import type {
  DiscoverableSkill,
  MigrationResult,
  SkillArchiveInstallResult,
  ImportSkillSelection,
  InstalledSkill,
  SkillBackupEntry,
  SkillRepo,
  SkillRepoTokens,
  SkillsShSearchResult,
  SkillUninstallResult,
  UnmanagedSkill,
} from "@/lib/api/skills";
import type { ProviderMutationResult, SwitchResult } from "@/lib/api/providers";
import type {
  AppProxyConfig,
  FailoverQueueItem,
  GlobalProxyConfig,
  ProviderHealth,
  ProxyServerInfo,
  ProxyStatus,
  ProxyTakeoverStatus,
} from "@/types/proxy";
import type {
  DailyMemoryFileInfo,
  DailyMemorySearchResult,
} from "@/lib/api/workspace";
import type {
  DailyStats,
  LogFilters,
  ModelCatalogSource,
  ModelPricing,
  ModelsDevSyncConfig,
  ModelsDevSyncState,
  ModelStats,
  PaginatedLogs,
  ProviderStats,
  RequestLog,
  SessionSyncResult,
  UsageSummary,
  UsageSummaryByApp,
} from "@/types/usage";
import {
  getDefaultAppProxyConfig,
  getDefaultGlobalProxyConfig,
  getDefaultProxyStatus,
  getDefaultProxyTakeoverStatus,
  getDefaultSettings,
} from "./defaults";

interface ProvidersResponse {
  providers: Record<string, Provider>;
  currentProviderId: string;
}

const WEB_ACCESS_KEY_STORAGE_KEY = "cc-switch-web-access-key";
export const WEB_AUTH_REQUIRED_EVENT = "cc-switch-web-auth-required";

export function getWebAccessKey(): string | null {
  try {
    return sessionStorage.getItem(WEB_ACCESS_KEY_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function setWebAccessKey(accessKey: string): void {
  sessionStorage.setItem(WEB_ACCESS_KEY_STORAGE_KEY, accessKey);
}

export function clearWebAccessKey(): void {
  try {
    sessionStorage.removeItem(WEB_ACCESS_KEY_STORAGE_KEY);
  } catch {
    // Storage may be unavailable in hardened browser modes.
  }
}

function webRequestHeaders(accept: string): Record<string, string> {
  const headers: Record<string, string> = { Accept: accept };
  const accessKey = getWebAccessKey();
  if (accessKey) {
    headers.Authorization = `Bearer ${accessKey}`;
  }
  return headers;
}

function handleUnauthorized(response: Response): void {
  if (response.status !== 401) return;
  clearWebAccessKey();
  window.dispatchEvent(new CustomEvent(WEB_AUTH_REQUIRED_EVENT));
}

export const getWebApiBase = (): string => {
  const configured = import.meta.env.VITE_LOCAL_API_BASE?.trim();
  return configured && configured.length > 0
    ? configured.replace(/\/+$/, "")
    : "";
};

const isWebRuntimeDebugEnabled = (): boolean =>
  import.meta.env.DEV ||
  String(import.meta.env.VITE_RUNTIME_DEBUG_REQUESTS || "")
    .trim()
    .toLowerCase() === "1" ||
  String(import.meta.env.VITE_RUNTIME_DEBUG_REQUESTS || "")
    .trim()
    .toLowerCase() === "true";

function sanitizeDebugValue(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map((item) => sanitizeDebugValue(item));
  }

  if (value && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>).map(
      ([key, item]) => {
        const lowered = key.toLowerCase();
        if (
          lowered === "proxyurl" ||
          lowered === "proxy_url" ||
          lowered === "customrules" ||
          lowered.includes("password") ||
          lowered.includes("token") ||
          lowered.includes("secret") ||
          lowered.includes("apikey") ||
          lowered.includes("api_key") ||
          lowered.includes("authorization")
        ) {
          return [key, "[REDACTED]"];
        }
        return [key, sanitizeDebugValue(item)];
      },
    );
    return Object.fromEntries(entries);
  }

  return value;
}

function formatDebugBody(body: unknown): unknown {
  if (body === undefined) return undefined;
  if (body instanceof FormData) {
    return Array.from(body.entries()).map(([key, value]) => [
      key,
      value instanceof File
        ? {
            fileName: value.name,
            size: value.size,
            type: value.type,
          }
        : value,
    ]);
  }
  return sanitizeDebugValue(body);
}

function logWebRequest(method: string, path: string, body?: unknown) {
  if (!isWebRuntimeDebugEnabled()) return;

  if (body === undefined) {
    console.info(`[runtime:web] --> ${method} ${path}`);
    return;
  }

  console.info(`[runtime:web] --> ${method} ${path}`, formatDebugBody(body));
}

async function logWebResponse(
  method: string,
  path: string,
  response: Response,
): Promise<void> {
  if (!isWebRuntimeDebugEnabled()) return;

  const contentType = response.headers.get("content-type") || "";
  if (!contentType.includes("application/json")) {
    console.info(`[runtime:web] <-- ${method} ${path} ${response.status}`);
    return;
  }

  try {
    const cloned = response.clone();
    const payload = await cloned.json();
    console.info(
      `[runtime:web] <-- ${method} ${path} ${response.status}`,
      sanitizeDebugValue(payload),
    );
  } catch {
    console.info(`[runtime:web] <-- ${method} ${path} ${response.status}`);
  }
}

async function getErrorMessage(
  response: Response,
  fallback: string,
): Promise<string> {
  try {
    const contentType = response.headers.get("content-type") || "";
    if (contentType.includes("application/json")) {
      const payload = (await response.json()) as {
        error?: string;
        message?: string;
        detail?: string;
      };
      const detail = payload.error || payload.message || payload.detail;
      if (detail && detail.trim()) {
        return detail;
      }
    } else {
      const text = await response.text();
      if (text.trim()) {
        return text.trim();
      }
    }
  } catch (error) {
    console.warn("[runtime:web] failed to parse error response", error);
  }

  return fallback;
}

async function requestJson<T>(path: string): Promise<T> {
  logWebRequest("GET", path);
  const response = await fetch(`${getWebApiBase()}${path}`, {
    headers: webRequestHeaders("application/json"),
  });

  handleUnauthorized(response);
  if (!response.ok) {
    const fallback = `HTTP ${response.status} for ${path}`;
    throw new Error(await getErrorMessage(response, fallback));
  }

  await logWebResponse("GET", path, response);
  return (await response.json()) as T;
}

async function requestWithBody<T>(
  path: string,
  method: "POST" | "PUT" | "DELETE",
  body?: unknown,
): Promise<T> {
  logWebRequest(method, path, body);
  const response = await fetch(`${getWebApiBase()}${path}`, {
    method,
    headers: {
      ...webRequestHeaders("application/json"),
      "Content-Type": "application/json",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });

  handleUnauthorized(response);
  if (!response.ok) {
    const fallback = `HTTP ${response.status} for ${method} ${path}`;
    throw new Error(await getErrorMessage(response, fallback));
  }

  if (response.status === 204) {
    await logWebResponse(method, path, response);
    return undefined as T;
  }

  await logWebResponse(method, path, response);
  return (await response.json()) as T;
}

async function requestFormData<T>(
  path: string,
  formData: FormData,
): Promise<T> {
  logWebRequest("POST", path, formData);
  const response = await fetch(`${getWebApiBase()}${path}`, {
    method: "POST",
    headers: webRequestHeaders("application/json"),
    body: formData,
  });

  handleUnauthorized(response);
  if (!response.ok) {
    const fallback = `HTTP ${response.status} for POST ${path}`;
    throw new Error(await getErrorMessage(response, fallback));
  }

  await logWebResponse("POST", path, response);
  return (await response.json()) as T;
}

function parseDownloadFilename(
  contentDisposition: string | null,
  fallback: string,
): string {
  if (!contentDisposition) {
    return fallback;
  }

  const utf8Match = contentDisposition.match(/filename\*=UTF-8''([^;]+)/i);
  if (utf8Match?.[1]) {
    try {
      return decodeURIComponent(utf8Match[1]);
    } catch {
      return utf8Match[1];
    }
  }

  const plainMatch = contentDisposition.match(/filename="([^"]+)"/i);
  if (plainMatch?.[1]) {
    return plainMatch[1];
  }

  return fallback;
}

export async function getWebSettings(): Promise<Settings> {
  try {
    return await requestJson<Settings>("/api/settings");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load settings from local service",
      error,
    );
    return getDefaultSettings();
  }
}

export interface WebAuthStatus {
  required: boolean;
}

export async function getWebAuthStatus(): Promise<WebAuthStatus> {
  return requestJson<WebAuthStatus>("/api/auth/status");
}

export async function verifyWebAccessKey(accessKey: string): Promise<void> {
  setWebAccessKey(accessKey);
  try {
    await requestJson<boolean>("/api/auth/verify");
  } catch (error) {
    clearWebAccessKey();
    throw error;
  }
}

export async function getWebProviders(
  appId: AppId,
): Promise<ProvidersResponse> {
  try {
    return await requestJson<ProvidersResponse>(`/api/providers/${appId}`);
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load providers for ${appId} from local service`,
      error,
    );
    return {
      providers: {},
      currentProviderId: "",
    };
  }
}

/** 设置页切了 Qoder / WorkBuddy 版本还没保存时，按页面上的版本查（上游 #10319、06984b52） */
const configDirQuery = (
  qoderEdition?: QoderEdition,
  workbuddyEdition?: WorkBuddyEdition,
) => {
  const query = new URLSearchParams();
  if (qoderEdition !== undefined) query.set("qoderEdition", qoderEdition);
  if (workbuddyEdition !== undefined)
    query.set("workbuddyEdition", workbuddyEdition);
  const text = query.toString();
  return text ? `?${text}` : "";
};

export async function getWebConfigDir(
  appId: AppId,
  qoderEdition?: QoderEdition,
  workbuddyEdition?: WorkBuddyEdition,
): Promise<string> {
  return requestJson<string>(
    `/api/settings/config-dir/${appId}${configDirQuery(qoderEdition, workbuddyEdition)}`,
  );
}

export async function getWebDefaultConfigDir(
  appId: AppId,
  qoderEdition?: QoderEdition,
  workbuddyEdition?: WorkBuddyEdition,
): Promise<string> {
  return requestJson<string>(
    `/api/settings/default-config-dir/${appId}${configDirQuery(qoderEdition, workbuddyEdition)}`,
  );
}

export async function getWebCommonConfigSnippet(
  appType: string,
): Promise<string | null> {
  return requestJson<string | null>(
    `/api/settings/common-config/${encodeURIComponent(appType)}`,
  );
}

export async function setWebCommonConfigSnippet(
  appType: string,
  snippet: string,
): Promise<void> {
  await requestWithBody<void>(
    `/api/settings/common-config/${encodeURIComponent(appType)}`,
    "PUT",
    { snippet },
  );
}

export async function extractWebCommonConfigSnippet(
  appType: string,
  settingsConfig?: string,
): Promise<string> {
  return requestWithBody<string>(
    `/api/settings/common-config/${encodeURIComponent(appType)}/extract`,
    "POST",
    { settingsConfig },
  );
}

export async function updateWebTomlCommonConfigSnippet(
  configToml: string,
  snippetToml: string,
  enabled: boolean,
): Promise<string> {
  return requestWithBody<string>(
    "/api/settings/common-config/codex/update-toml",
    "POST",
    { configToml, snippetToml, enabled },
  );
}

export async function syncWebCurrentProvidersLive(): Promise<{
  success?: boolean;
  message?: string;
}> {
  return requestWithBody<{ success?: boolean; message?: string }>(
    "/api/settings/sync-current-providers-live",
    "POST",
  );
}

export async function getWebAppConfigDirOverride(): Promise<string | null> {
  return requestJson<string | null>("/api/settings/app-config-dir-override");
}

export async function getWebAppConfigDir(): Promise<string> {
  return requestJson<string>("/api/settings/app-config-dir");
}

export async function getWebDefaultAppConfigDir(): Promise<string> {
  return requestJson<string>("/api/settings/default-app-config-dir");
}

export async function setWebAppConfigDirOverride(
  path: string | null,
): Promise<boolean> {
  return requestWithBody<boolean>(
    "/api/settings/app-config-dir-override",
    "PUT",
    {
      path,
    },
  );
}

export async function getWebLatestReleaseInfo(
  currentVersion?: string,
): Promise<import("@/lib/api/settings").LatestReleaseInfo> {
  const params = new URLSearchParams();
  if (currentVersion?.trim()) {
    params.set("currentVersion", currentVersion.trim());
  }
  const query = params.toString();
  return requestJson<import("@/lib/api/settings").LatestReleaseInfo>(
    `/api/settings/latest-release${query ? `?${query}` : ""}`,
  );
}

export async function setWebAutoLaunch(enabled: boolean): Promise<boolean> {
  return requestWithBody<boolean>("/api/settings/auto-launch", "PUT", {
    enabled,
  });
}

export async function applyWebClaudePluginConfig(
  official: boolean,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/settings/claude-plugin", "POST", {
    official,
  });
}

export async function applyWebClaudeOnboardingSkip(): Promise<boolean> {
  return requestWithBody<boolean>(
    "/api/settings/claude-onboarding-skip",
    "POST",
  );
}

export async function clearWebClaudeOnboardingSkip(): Promise<boolean> {
  return requestWithBody<boolean>(
    "/api/settings/claude-onboarding-skip",
    "DELETE",
  );
}

export async function getWebOmoLocalFile(): Promise<OmoLocalFileData> {
  return requestJson<OmoLocalFileData>("/api/omo/local-file");
}

export async function getWebCurrentOmoProviderId(): Promise<string> {
  return requestJson<string>("/api/omo/current-provider-id");
}

export async function disableWebCurrentOmo(): Promise<void> {
  await requestWithBody<void>("/api/omo/disable", "POST");
}

export async function getWebOmoSlimLocalFile(): Promise<OmoLocalFileData> {
  return requestJson<OmoLocalFileData>("/api/omo-slim/local-file");
}

export async function getWebCurrentOmoSlimProviderId(): Promise<string> {
  return requestJson<string>("/api/omo-slim/current-provider-id");
}

export async function disableWebCurrentOmoSlim(): Promise<void> {
  await requestWithBody<void>("/api/omo-slim/disable", "POST");
}

export async function startWebManagedAuthLogin(
  authProvider: string,
  targetAccountId?: string | null,
  loginMethod?: string,
  githubDomain?: string,
): Promise<import("@/lib/api/auth").ManagedAuthDeviceCodeResponse> {
  return requestWithBody("/api/auth/start-login", "POST", {
    authProvider,
    targetAccountId: targetAccountId || null,
    ...(loginMethod ? { loginMethod } : {}),
    ...(githubDomain ? { githubDomain } : {}),
  });
}

export async function cancelWebManagedAuthLogin(
  authProvider: string,
  deviceCode: string,
): Promise<boolean> {
  return requestWithBody("/api/auth/cancel-login", "POST", {
    authProvider,
    deviceCode,
  });
}

export async function pollWebManagedAuthAccount(
  authProvider: string,
  deviceCode: string,
): Promise<import("@/lib/api/auth").ManagedAuthAccount | null> {
  return requestWithBody("/api/auth/poll-for-account", "POST", {
    authProvider,
    deviceCode,
  });
}

export async function getWebManagedAuthStatus(
  authProvider: string,
): Promise<import("@/lib/api/auth").ManagedAuthStatus> {
  return requestJson(`/api/auth/${encodeURIComponent(authProvider)}/status`);
}

export async function getWebCodexOauthModels(
  accountId?: string | null,
): Promise<import("@/lib/api/model-fetch").FetchedModel[]> {
  const query = accountId ? `?accountId=${encodeURIComponent(accountId)}` : "";
  return requestJson(`/api/auth/codex_oauth/models${query}`);
}

export async function getWebXaiOauthModels(
  accountId?: string | null,
): Promise<import("@/lib/api/model-fetch").FetchedModel[]> {
  const query = accountId ? `?accountId=${encodeURIComponent(accountId)}` : "";
  return requestJson(`/api/auth/xai_oauth/models${query}`);
}

export async function removeWebManagedAuthAccount(
  authProvider: string,
  accountId: string,
): Promise<void> {
  await requestWithBody("/api/auth/remove-account", "POST", {
    authProvider,
    accountId,
  });
}

export async function setWebManagedAuthDefaultAccount(
  authProvider: string,
  accountId: string,
): Promise<void> {
  await requestWithBody("/api/auth/set-default-account", "POST", {
    authProvider,
    accountId,
  });
}

export async function logoutWebManagedAuth(
  authProvider: string,
): Promise<void> {
  await requestWithBody("/api/auth/logout", "POST", { authProvider });
}

export async function getWebCopilotModels(): Promise<
  import("@/lib/api/copilot").CopilotModel[]
> {
  return requestJson<import("@/lib/api/copilot").CopilotModel[]>(
    "/api/copilot/models",
  );
}

export async function getWebCopilotModelsForAccount(
  accountId: string,
): Promise<import("@/lib/api/copilot").CopilotModel[]> {
  return requestJson<import("@/lib/api/copilot").CopilotModel[]>(
    `/api/copilot/accounts/${encodeURIComponent(accountId)}/models`,
  );
}

export async function getWebCopilotUsage(): Promise<
  import("@/lib/api/copilot").CopilotUsageResponse
> {
  return requestJson<import("@/lib/api/copilot").CopilotUsageResponse>(
    "/api/copilot/usage",
  );
}

export async function getWebCopilotUsageForAccount(
  accountId: string,
): Promise<import("@/lib/api/copilot").CopilotUsageResponse> {
  return requestJson<import("@/lib/api/copilot").CopilotUsageResponse>(
    `/api/copilot/accounts/${encodeURIComponent(accountId)}/usage`,
  );
}

export async function getWebCopilotCliSignedInAccount(): Promise<
  import("@/lib/api/copilot").CopilotCliSignedInAccount | null
> {
  return requestJson<
    import("@/lib/api/copilot").CopilotCliSignedInAccount | null
  >("/api/copilot/cli-signed-in-account");
}

/** 服务端这台机器上的 VS Code Profile（Copilot CLI 模型同步目标）。 */
export async function getWebCopilotVscodeTargets(): Promise<string[]> {
  return requestJson<string[]>("/api/copilot/vscode/targets");
}

export async function getWebCopilotVscodeSyncStatus(): Promise<
  import("@/lib/api/copilotVscode").CopilotVscodeSyncStatus
> {
  return requestJson<import("@/lib/api/copilotVscode").CopilotVscodeSyncStatus>(
    "/api/copilot/vscode/sync-status",
  );
}

export async function syncWebCopilotVscode(): Promise<void> {
  await requestWithBody<null>("/api/copilot/vscode/sync", "POST", {});
}

/** agy 额度接口的可选参数：`force` 跳过后端短时缓存，`maxAgeSecs` 限定复用窗口。 */
function agyQuotaParams(force: boolean, maxAgeSecs?: number) {
  const params = new URLSearchParams();
  if (force) params.set("force", "true");
  if (maxAgeSecs !== undefined) params.set("maxAgeSecs", String(maxAgeSecs));
  return params;
}

export async function getWebSubscriptionQuota(
  tool: string,
  options: { force?: boolean; maxAgeSecs?: number } = {},
): Promise<import("@/types/subscription").SubscriptionQuota> {
  const query = agyQuotaParams(
    options.force ?? false,
    options.maxAgeSecs,
  ).toString();
  return requestJson<import("@/types/subscription").SubscriptionQuota>(
    `/api/subscription/${encodeURIComponent(tool)}${query ? `?${query}` : ""}`,
  );
}

export async function getWebCodexOauthQuota(
  accountId: string | null,
): Promise<import("@/types/subscription").SubscriptionQuota> {
  const params = new URLSearchParams();
  if (accountId) {
    params.set("accountId", accountId);
  }
  const query = params.toString();
  return requestJson<import("@/types/subscription").SubscriptionQuota>(
    `/api/subscription/codex-oauth${query ? `?${query}` : ""}`,
  );
}

export async function getWebXaiOauthQuota(
  accountId: string | null,
): Promise<import("@/types/subscription").SubscriptionQuota> {
  const params = new URLSearchParams();
  if (accountId) params.set("accountId", accountId);
  const query = params.toString();
  return requestJson<import("@/types/subscription").SubscriptionQuota>(
    `/api/subscription/xai-oauth${query ? `?${query}` : ""}`,
  );
}

export async function getWebCodingPlanQuota(
  baseUrl: string,
  apiKey: string,
  proxyUrl?: string,
): Promise<import("@/types/subscription").SubscriptionQuota> {
  return requestWithBody<import("@/types/subscription").SubscriptionQuota>(
    "/api/subscription/coding-plan",
    "POST",
    { baseUrl, apiKey, proxyUrl },
  );
}

export async function getWebBalance(
  baseUrl: string,
  apiKey: string,
  proxyUrl?: string,
): Promise<import("@/types").UsageResult> {
  return requestWithBody<import("@/types").UsageResult>(
    "/api/subscription/balance",
    "POST",
    { baseUrl, apiKey, proxyUrl },
  );
}

export async function getWebEnvConflicts(
  app: string,
): Promise<import("@/types/env").EnvConflict[]> {
  return requestJson<import("@/types/env").EnvConflict[]>(
    `/api/env/conflicts/${encodeURIComponent(app)}`,
  );
}

export async function deleteWebEnvVars(
  conflicts: import("@/types/env").EnvConflict[],
): Promise<import("@/types/env").BackupInfo> {
  return requestWithBody<import("@/types/env").BackupInfo>(
    "/api/env/delete",
    "POST",
    { conflicts },
  );
}

export async function getWebOpenCodeDefaultModel(): Promise<string | null> {
  return requestJson<string | null>("/api/opencode/default-model");
}

export async function setWebOpenCodeDefaultModel(model: string): Promise<void> {
  await requestWithBody<boolean>("/api/opencode/default-model", "PUT", {
    model,
  });
}

export async function getWebLiveProviderIds(appId: AppId): Promise<string[]> {
  try {
    return await requestJson<string[]>(
      `/api/providers/${appId}/live-provider-ids`,
    );
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load live provider ids for ${appId} from local service`,
      error,
    );
    return [];
  }
}

export async function importWebProvidersFromLive(
  appId: AppId,
): Promise<number> {
  return requestWithBody<number>(`/api/providers/${appId}/import-live`, "POST");
}

/** 应用页 ZCode 行的接入状态（服务端上的 `~/.zcode/v2/provider_config.json`） */
export async function getWebZCodeConfigStatus(): Promise<{
  exists: boolean;
  path: string;
}> {
  return requestJson<{ exists: boolean; path: string }>(
    "/api/zcode/config-status",
  );
}

export async function importWebDefaultProviderConfig(
  appId: AppId,
): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/providers/${appId}/import-default`,
    "POST",
  );
}

export async function streamCheckWebProvider(
  appId: AppId,
  providerId: string,
): Promise<import("@/lib/api/model-test").StreamCheckResult> {
  return requestWithBody<import("@/lib/api/model-test").StreamCheckResult>(
    `/api/providers/${appId}/stream-check/${encodeURIComponent(providerId)}`,
    "POST",
  );
}

export async function getWebLiveProviderSettings(
  appId: AppId,
): Promise<Record<string, unknown>> {
  return requestJson<Record<string, unknown>>(
    `/api/providers/${appId}/live-settings`,
  );
}

export async function getWebProviderUsage(
  appId: AppId,
  providerId: string,
): Promise<UsageResult> {
  return requestJson<UsageResult>(
    `/api/providers/${appId}/${encodeURIComponent(providerId)}/usage`,
  );
}

export async function fetchWebProviderModels(
  baseUrl: string,
  apiKey: string,
  isFullUrl?: boolean,
  modelsUrl?: string,
  customUserAgent?: string,
  apiFormat?: string,
  requestHeaders?: Record<string, string>,
  includeNonChatModels?: boolean,
  proxyUrl?: string,
): Promise<import("@/lib/api/model-fetch").FetchedModel[]> {
  return requestWithBody<import("@/lib/api/model-fetch").FetchedModel[]>(
    "/api/providers/models/fetch",
    "POST",
    {
      baseUrl,
      apiKey,
      isFullUrl,
      modelsUrl,
      customUserAgent,
      apiFormat,
      requestHeaders,
      includeNonChatModels,
      proxyUrl,
    },
  );
}

export async function getWebOpenCodeModels(): Promise<
  import("@/lib/api/model-fetch").OpenCodeModelRef[]
> {
  return requestJson("/api/opencode/models");
}

/// 取后端进程能读到的 Windows 环境变量白名单映射，供前端展开 %USERPROFILE% 类占位符。
export async function fetchWebWindowsEnvPaths(): Promise<
  Record<string, string>
> {
  const path = "/api/settings/windows-env-paths";
  logWebRequest("GET", path, undefined);
  const response = await fetch(`${getWebApiBase()}${path}`, {
    method: "GET",
    headers: webRequestHeaders("application/json"),
  });
  handleUnauthorized(response);
  if (!response.ok) {
    const fallback = `HTTP ${response.status} for GET ${path}`;
    throw new Error(await getErrorMessage(response, fallback));
  }
  await logWebResponse("GET", path, response);
  return (await response.json()) as Record<string, string>;
}

export async function testWebUsageScript(
  appId: AppId,
  providerId: string,
  payload: {
    scriptCode: string;
    timeout?: number;
    apiKey?: string;
    baseUrl?: string;
    accessToken?: string;
    userId?: string;
    templateType?: string;
  },
): Promise<UsageResult> {
  return requestWithBody<UsageResult>(
    `/api/providers/${appId}/${encodeURIComponent(providerId)}/usage/test`,
    "POST",
    payload,
  );
}

export async function testWebApiEndpoints(
  urls: string[],
  timeoutSecs?: number,
  proxyUrl?: string,
): Promise<import("@/lib/api/providerRuntime").EndpointLatencyResult[]> {
  return requestWithBody<
    import("@/lib/api/providerRuntime").EndpointLatencyResult[]
  >("/api/providers/endpoints/test", "POST", {
    urls,
    timeoutSecs,
    proxyUrl,
  });
}

export async function getWebCustomEndpoints(
  appId: AppId,
  providerId: string,
): Promise<CustomEndpoint[]> {
  return requestJson<CustomEndpoint[]>(
    `/api/providers/${appId}/${encodeURIComponent(providerId)}/custom-endpoints`,
  );
}

export async function addWebCustomEndpoint(
  appId: AppId,
  providerId: string,
  url: string,
): Promise<void> {
  await requestWithBody<void>(
    `/api/providers/${appId}/${encodeURIComponent(providerId)}/custom-endpoints`,
    "POST",
    { url },
  );
}

export async function removeWebCustomEndpoint(
  appId: AppId,
  providerId: string,
  url: string,
): Promise<void> {
  await requestWithBody<void>(
    `/api/providers/${appId}/${encodeURIComponent(providerId)}/custom-endpoints`,
    "DELETE",
    { url },
  );
}

export async function getWebUniversalProviders(): Promise<UniversalProvidersMap> {
  return requestJson<UniversalProvidersMap>("/api/universal-providers");
}

export async function upsertWebUniversalProvider(
  provider: UniversalProvider,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/universal-providers", "POST", provider);
}

export async function deleteWebUniversalProvider(id: string): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/universal-providers/${encodeURIComponent(id)}`,
    "DELETE",
  );
}

export async function syncWebUniversalProvider(id: string): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/universal-providers/${encodeURIComponent(id)}/sync`,
    "POST",
  );
}

// 「我的图标」：用户上传过的自定义图标库
export async function getWebCustomIcons(): Promise<CustomIconEntry[]> {
  return requestJson<CustomIconEntry[]>("/api/custom-icons");
}

export async function addWebCustomIcon(
  name: string,
  data: string,
): Promise<AddCustomIconResult> {
  return requestWithBody<AddCustomIconResult>("/api/custom-icons", "POST", {
    name,
    data,
  });
}

export async function renameWebCustomIcon(
  id: string,
  name: string,
): Promise<CustomIconEntry> {
  return requestWithBody<CustomIconEntry>(
    `/api/custom-icons/${encodeURIComponent(id)}`,
    "PUT",
    { name },
  );
}

export async function deleteWebCustomIcon(id: string): Promise<void> {
  await requestWithBody<void>(
    `/api/custom-icons/${encodeURIComponent(id)}`,
    "DELETE",
  );
}

/** Kimi「添加」：写进 config.toml，但不改默认模型 */
export async function addWebProviderToLiveConfig(
  appId: AppId,
  id: string,
): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/providers/${appId}/live-config/${encodeURIComponent(id)}`,
    "POST",
  );
}

/** models.dev 的 api.json，由后端代理拉取 */
export async function fetchWebModelsDev(): Promise<unknown> {
  return requestJson<unknown>("/api/usage/models-dev");
}

export async function fetchWebModelInfoDev(): Promise<unknown> {
  return requestJson<unknown>("/api/usage/modelinfo-dev");
}

/** 一键重启这台电脑上的桌面应用；后端只接受本机访问 */
export const desktopAppWeb = {
  status: <T>(app: AppId, forceRefresh = false) =>
    requestJson<T>(
      `/api/desktop-app/${app}/status${forceRefresh ? "?forceRefresh=true" : ""}`,
    ),
  restart: <T>(app: AppId) =>
    requestWithBody<T>(`/api/desktop-app/${app}/restart`, "POST"),
};

/** Antigravity 官方账号（只有服务端是 macOS 时能用）与模型列表 */
export const agyWeb = {
  /** `force` 时跳过后端短时缓存（上游 d1ccdfc4），`maxAgeSecs` 限定后端复用上次结果的窗口 */
  quota: <T>(accountId: string, force = false, maxAgeSecs?: number) => {
    const params = agyQuotaParams(force, maxAgeSecs);
    params.set("accountId", accountId);
    return requestJson<T>(`/api/auth/agy/quota?${params.toString()}`);
  },
  lastQuota: <T>(accountId: string) =>
    requestJson<T>(
      `/api/auth/agy/last-quota?accountId=${encodeURIComponent(accountId)}`,
    ),
  openLoginTerminal: <T>() =>
    requestWithBody<T>("/api/auth/agy/open-login-terminal", "POST"),
  /** 「添加账号」桌面端登录等待中在服务端打开 Antigravity 桌面端（上游 700ff619） */
  openDesktop: <T>() =>
    requestWithBody<T>("/api/auth/agy/open-desktop", "POST"),
  /** 收录 agy 当前登着、还没收录的号（上游 30f54adc） */
  importCurrent: <T>() =>
    requestWithBody<T>("/api/auth/agy/import-current", "POST"),
  /** ACP 登录：把用户粘贴的授权码或回调地址交给服务端等待中的 `agy acp --login`（上游 137f5f7c） */
  submitPaste: <T>(flowId: string, value: string) =>
    requestWithBody<T>("/api/auth/agy/paste", "POST", { flowId, value }),
  supported: <T>() => requestJson<T>("/api/auth/agy/supported"),
  /** 服务端这台机器上 Antigravity 桌面端的安装状态（上游 `get_agy_desktop_status`） */
  desktopStatus: <T>() => requestJson<T>("/api/agy/desktop-status"),
  /** 服务端这台机器上 DeepSeek Harness 桌面端的安装状态（上游 90266a60a） */
  dshDesktopStatus: <T>() => requestJson<T>("/api/dsh/desktop-status"),
  /** 服务端这台机器上 OpenCode 桌面端的安装状态（上游 04d62a086） */
  opencodeDesktopStatus: <T>() =>
    requestJson<T>("/api/opencode/desktop-status"),
  /** 服务端是 macOS、且签名核对通过时，官方 Claude Desktop 的位置与版本；否则为 null */
  officialClaudeDesktop: <T>() =>
    requestJson<T>("/api/claude-desktop/official-installation"),
  /**
   * 服务端这台机器上开着网关、会压过 CC Switch 设置的 Antigravity 系统级配置的路径，
   * 没有则为 null（上游 06ff9e44 `get_agy_admin_gateway_path`）
   */
  adminGatewayPath: <T>() => requestJson<T>("/api/agy/admin-gateway-path"),
  /** 服务端这台机器上有没有装 WorkBuddy / ZCode 桌面应用本体（上游 922faa60 `is_desktop_app_installed`） */
  desktopAppInstalled: <T>(app: string, workbuddyEdition?: WorkBuddyEdition) =>
    requestJson<T>(
      `/api/desktop-app/installed?app=${encodeURIComponent(app)}${
        workbuddyEdition
          ? `&workbuddyEdition=${encodeURIComponent(workbuddyEdition)}`
          : ""
      }`,
    ),
  models: <T>(payload: Record<string, unknown>) =>
    requestWithBody<T>("/api/providers/agy/models", "POST", payload),
};

/** 不传版本时后端用设置里选的那个 */
const workbuddyEditionQuery = (edition?: WorkBuddyEdition | null) =>
  edition ? `?edition=${encodeURIComponent(edition)}` : "";

/**
 * WorkBuddy 官方账号（`/api/auth/workbuddy/*`，账号快照与 WorkBuddy 都在服务端这台机器上）；
 * 列表、切换、删除走通用 `/api/auth/*`。另有自定义模型表单用的 models.json 占用查询。
 */
export const workbuddyWeb = {
  liveState: <T>() => requestJson<T>("/api/auth/workbuddy/live-state"),
  importCurrent: <T>(edition?: WorkBuddyEdition | null) =>
    requestWithBody<T>(
      `/api/auth/workbuddy/import-current${workbuddyEditionQuery(edition)}`,
      "POST",
    ),
  prepareNewLogin: <T>(
    reauthAccountId: string | null,
    edition: WorkBuddyEdition | null,
  ) =>
    requestWithBody<T>("/api/auth/workbuddy/prepare-new-login", "POST", {
      reauthAccountId,
      edition,
    }),
  openApp: <T>(edition?: WorkBuddyEdition | null) =>
    requestWithBody<T>(
      `/api/auth/workbuddy/open-app${workbuddyEditionQuery(edition)}`,
      "POST",
    ),
  quota: <T>(accountId: string, force: boolean) =>
    requestJson<T>(
      `/api/auth/workbuddy/quota?accountId=${encodeURIComponent(accountId)}&force=${force ? "true" : "false"}`,
    ),
  modelOwners: <T>() => requestJson<T>("/api/workbuddy/model-owners"),
  configStatus: <T>(edition?: WorkBuddyEdition | null) =>
    requestJson<T>(
      `/api/workbuddy/config-status${workbuddyEditionQuery(edition)}`,
    ),
  /** 服务端是 macOS、且签名核对通过时，这个版本桌面端的位置与版本；否则为 null */
  officialInstallation: <T>(edition?: WorkBuddyEdition | null) =>
    requestJson<T>(
      `/api/workbuddy/official-installation${workbuddyEditionQuery(edition)}`,
    ),
};

/**
 * CodeBuddy 官方账号（`/api/auth/codebuddy/*`，账号副本、CodeBuddy 凭据文件与登录终端都在服务端
 * 这台机器上）；列表、终端登录、切换、删除走通用 `/api/auth/*`（provider `codebuddy_oauth`）。
 */
export const codebuddyWeb = {
  live: <T>() => requestJson<T>("/api/auth/codebuddy/live"),
  importCurrent: <T>() =>
    requestWithBody<T>("/api/auth/codebuddy/import-current", "POST"),
  openLoginTerminal: <T>() =>
    requestWithBody<T>("/api/auth/codebuddy/open-login-terminal", "POST"),
  switchProvider: <T>(providerId: string) =>
    requestWithBody<T>("/api/auth/codebuddy/switch-provider", "POST", {
      providerId,
    }),
  quota: <T>(accountId: string, lang: string, force: boolean) =>
    requestJson<T>(
      `/api/auth/codebuddy/quota?accountId=${encodeURIComponent(accountId)}&lang=${encodeURIComponent(lang)}&force=${force ? "true" : "false"}`,
    ),
  configStatus: <T>() => requestJson<T>("/api/codebuddy/config-status"),
};

/**
 * Step Code 账号（`/api/auth/stepcode/*`，账号副本和 `~/.stepcode` 都在服务端这台机器上）与
 * 默认模型、编辑保存；列表、浏览器登录、切换、删除走通用 `/api/auth/*`（provider `stepcode_oauth`）。
 */
export const stepcodeWeb = {
  live: <T>() => requestJson<T>("/api/auth/stepcode/live"),
  importCurrent: <T>() =>
    requestWithBody<T>("/api/auth/stepcode/import-current", "POST"),
  switchProvider: <T>(providerId: string) =>
    requestWithBody<T>("/api/auth/stepcode/switch-provider", "POST", {
      providerId,
    }),
  quota: <T>(accountId: string, force: boolean) =>
    requestJson<T>(
      `/api/auth/stepcode/quota?accountId=${encodeURIComponent(accountId)}&force=${force ? "true" : "false"}`,
    ),
  setDefaultModel: <T>(providerId: string, modelId: string | null) =>
    requestWithBody<T>("/api/stepcode/default-model", "POST", {
      providerId,
      modelId,
    }),
  saveEditor: <T>(payload: unknown) =>
    requestWithBody<T>("/api/providers/stepcode/editor/save", "POST", payload),
};

/**
 * Qoder CLI 账号与「设为默认」（`/api/qoder/*`）：按设置里选的版本读写服务端那台机器上的
 * Qoder 数据目录；登录在服务端运行 `qodercli login`，授权链接交给浏览器打开。
 */
export const qoderWeb = {
  authStatus: <T>() => requestJson<T>("/api/qoder/auth/status"),
  importCurrent: <T>() =>
    requestWithBody<T>("/api/qoder/auth/import-current", "POST"),
  startLogin: <T>(accountId: string | null) =>
    requestWithBody<T>("/api/qoder/auth/login", "POST", { accountId }),
  pollLogin: <T>(flowId: string) =>
    requestJson<T>(`/api/qoder/auth/login/${encodeURIComponent(flowId)}`),
  cancelLogin: <T>(flowId: string) =>
    requestWithBody<T>(
      `/api/qoder/auth/login/${encodeURIComponent(flowId)}`,
      "DELETE",
    ),
  useAccount: <T>(accountId: string) =>
    requestWithBody<T>(
      `/api/qoder/auth/accounts/${encodeURIComponent(accountId)}/use`,
      "POST",
    ),
  deleteAccount: <T>(accountId: string) =>
    requestWithBody<T>(
      `/api/qoder/auth/accounts/${encodeURIComponent(accountId)}`,
      "DELETE",
    ),
  setDefaultModel: <T>(providerId: string, model: string | null) =>
    requestWithBody<T>("/api/qoder/default-model", "POST", {
      providerId,
      model,
    }),
  configStatus: <T>() => requestJson<T>("/api/qoder/config-status"),
};

/** Claude Code 官方订阅账号（`/api/auth/claude/*`）；加号、列表、删号走通用 `/api/auth/*` */
export const claudeAccountWeb = {
  submitPaste: <T>(flowId: string, pasted: string) =>
    requestWithBody<T>("/api/auth/claude/paste", "POST", { flowId, pasted }),
  quota: <T>(accountId: string) =>
    requestJson<T>(
      `/api/auth/claude/quota?accountId=${encodeURIComponent(accountId)}`,
    ),
  defaultPlan: <T>() => requestJson<T>("/api/auth/claude/default-plan"),
  loginSwitch: <T>() => requestJson<T>("/api/auth/claude/login-switch"),
};

/** DeepSeek Harness 的 DeepSeek 账号（`/api/dsh/account*`）：浏览器登录，Web 与 Desktop 共用 */
export const dshWeb = {
  /** `remote` 为 false 时后端只读本机登录，不去平台查资料和余额 */
  status: <T>(remote: boolean) =>
    requestJson<T>(`/api/dsh/account?remote=${remote ? "true" : "false"}`),
  signOut: <T>() => requestWithBody<T>("/api/dsh/account", "DELETE"),
  loginStart: <T>() => requestWithBody<T>("/api/dsh/account/login", "POST"),
  loginPoll: <T>(flowId: string) =>
    requestJson<T>(`/api/dsh/account/login/${encodeURIComponent(flowId)}`),
  loginCancel: <T>(flowId: string) =>
    requestWithBody<T>(
      `/api/dsh/account/login/${encodeURIComponent(flowId)}`,
      "DELETE",
    ),
};

/** Kimi Code 官方账号设备登录（`/api/auth/kimi/*`） */
export const kimiOAuthWeb = {
  /** `identify` 为 false 时后端不联网查账号昵称 */
  status: <T>(identify: boolean) =>
    requestJson<T>(
      `/api/auth/kimi/status?identify=${identify ? "true" : "false"}`,
    ),
  start: <T>(payload: Record<string, unknown>) =>
    requestWithBody<T>("/api/auth/kimi/start", "POST", payload),
  poll: <T>(payload: Record<string, unknown>) =>
    requestWithBody<T>("/api/auth/kimi/poll", "POST", payload),
  cancel: <T>(payload: Record<string, unknown>) =>
    requestWithBody<T>("/api/auth/kimi/cancel", "POST", payload),
  remove: <T>(payload: Record<string, unknown>) =>
    requestWithBody<T>("/api/auth/kimi/remove", "POST", payload),
  quota: <T>(accountId: string) =>
    requestJson<T>(
      `/api/auth/kimi/quota?accountId=${encodeURIComponent(accountId)}`,
    ),
  models: <T>(accountId: string) =>
    requestJson<T>(
      `/api/auth/kimi/models?accountId=${encodeURIComponent(accountId)}`,
    ),
  useAccount: <T>(payload: Record<string, unknown>) =>
    requestWithBody<T>("/api/auth/kimi/use-account", "POST", payload),
};

export async function removeWebProviderFromLiveConfig(
  appId: AppId,
  id: string,
): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/providers/${appId}/live-config/${encodeURIComponent(id)}`,
    "DELETE",
  );
}

export async function getWebProxyStatus(): Promise<ProxyStatus> {
  try {
    return await requestJson<ProxyStatus>("/api/proxy/status");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load proxy status from local service",
      error,
    );
    return getDefaultProxyStatus();
  }
}

export async function getWebProxyTakeoverStatus(): Promise<ProxyTakeoverStatus> {
  try {
    return await requestJson<ProxyTakeoverStatus>("/api/proxy/takeover-status");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load proxy takeover status from local service",
      error,
    );
    return getDefaultProxyTakeoverStatus();
  }
}

export async function getWebClaudeDesktopStatus(): Promise<
  import("@/types/claudeDesktop").ClaudeDesktopStatus
> {
  const { getDefaultClaudeDesktopStatus } =
    await import("@/types/claudeDesktop");
  try {
    return await requestJson("/api/claude-desktop/status");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load claude-desktop status from local service",
      error,
    );
    return getDefaultClaudeDesktopStatus();
  }
}

export async function getWebClaudeDesktopDefaultRoutes(): Promise<
  import("@/types/claudeDesktop").ClaudeDesktopDefaultRoute[]
> {
  try {
    return await requestJson("/api/claude-desktop/default-routes");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load claude-desktop default routes",
      error,
    );
    return [];
  }
}

export async function getWebGlobalProxyConfig(): Promise<GlobalProxyConfig> {
  try {
    return await requestJson<GlobalProxyConfig>("/api/proxy/global-config");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load global proxy config from local service",
      error,
    );
    return getDefaultGlobalProxyConfig();
  }
}

export async function getWebGlobalProxyUrl(): Promise<string | null> {
  return requestJson<string | null>("/api/proxy/global-url");
}

export async function setWebGlobalProxyUrl(url: string): Promise<void> {
  return requestWithBody<void>("/api/proxy/global-url", "PUT", { value: url });
}

export async function testWebProxyUrl(
  url: string,
): Promise<import("@/lib/api/globalProxy").ProxyTestResult> {
  return requestWithBody<import("@/lib/api/globalProxy").ProxyTestResult>(
    "/api/proxy/test",
    "POST",
    { value: url },
  );
}

export async function scanWebLocalProxies(): Promise<
  import("@/lib/api/globalProxy").DetectedProxy[]
> {
  return requestJson<import("@/lib/api/globalProxy").DetectedProxy[]>(
    "/api/proxy/scan-local",
  );
}

export async function diagnoseWebIp(
  url: string,
): Promise<import("@/lib/api/globalProxy").IpReport> {
  return requestWithBody<import("@/lib/api/globalProxy").IpReport>(
    "/api/proxy/diagnose-ip",
    "POST",
    { value: url },
  );
}

export async function getWebProxyConfigForApp(
  appId: AppId,
): Promise<AppProxyConfig> {
  try {
    return await requestJson<AppProxyConfig>(`/api/proxy/apps/${appId}/config`);
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load proxy config for ${appId} from local service`,
      error,
    );
    return getDefaultAppProxyConfig(appId);
  }
}

export async function startWebProxyServer(): Promise<ProxyServerInfo> {
  return requestWithBody<ProxyServerInfo>("/api/proxy/start", "POST");
}

export async function stopWebProxyWithRestore(): Promise<void> {
  return requestWithBody<void>("/api/proxy/stop-with-restore", "POST");
}

export async function setWebProxyTakeoverForApp(
  appId: AppId,
  enabled: boolean,
): Promise<void> {
  return requestWithBody<void>(`/api/proxy/apps/${appId}/takeover`, "PUT", {
    enabled,
  });
}

export async function switchWebProxyProvider(
  appId: AppId,
  providerId: string,
): Promise<RouteSwitchResult> {
  return requestWithBody<RouteSwitchResult>(
    `/api/proxy/apps/${appId}/providers/${providerId}/switch`,
    "POST",
  );
}

export async function updateWebGlobalProxyConfig(
  config: GlobalProxyConfig,
): Promise<void> {
  return requestWithBody<void>("/api/proxy/global-config", "PUT", config);
}

/** 客户端地址：写进客户端配置的代理主机，空表示按监听地址推。 */
export async function getWebProxyClientHost(): Promise<string> {
  return requestJson<string>("/api/proxy/client-host");
}

/** 保存客户端地址，后端按新地址重写接上路由的客户端。 */
export async function setWebProxyClientHost(host: string): Promise<void> {
  return requestWithBody<void>("/api/proxy/client-host", "PUT", { host });
}

export async function updateWebProxyConfigForApp(
  config: AppProxyConfig,
): Promise<void> {
  return requestWithBody<void>(
    `/api/proxy/apps/${config.appType}/config`,
    "PUT",
    config,
  );
}

export async function getWebPricingModelSource(appId: AppId): Promise<string> {
  return requestJson<string>(`/api/proxy/apps/${appId}/pricing-model-source`);
}

export async function setWebPricingModelSource(
  appId: AppId,
  value: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/proxy/apps/${appId}/pricing-model-source`,
    "PUT",
    { value },
  );
}

export async function getWebProviderHealth(
  appId: AppId,
  providerId: string,
): Promise<ProviderHealth> {
  try {
    return await requestJson<ProviderHealth>(
      `/api/failover/apps/${appId}/providers/${providerId}/health`,
    );
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load provider health for ${appId}/${providerId}`,
      error,
    );
    return {
      provider_id: providerId,
      app_type: appId,
      is_healthy: true,
      consecutive_failures: 0,
      last_success_at: null,
      last_failure_at: null,
      last_error: null,
      updated_at: new Date().toISOString(),
    };
  }
}

export async function resetWebCircuitBreaker(
  appId: AppId,
  providerId: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/failover/apps/${appId}/providers/${encodeURIComponent(providerId)}/reset-circuit-breaker`,
    "POST",
  );
}

export async function getWebFailoverQueue(
  appId: AppId,
): Promise<FailoverQueueItem[]> {
  try {
    return await requestJson<FailoverQueueItem[]>(
      `/api/failover/apps/${appId}/queue`,
    );
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load failover queue for ${appId} from local service`,
      error,
    );
    return [];
  }
}

export async function addWebProviderToFailoverQueue(
  appId: AppId,
  providerId: string,
): Promise<void> {
  return requestWithBody<void>(`/api/failover/apps/${appId}/queue`, "POST", {
    providerId,
  });
}

export async function removeWebProviderFromFailoverQueue(
  appId: AppId,
  providerId: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/failover/apps/${appId}/queue/${providerId}`,
    "DELETE",
  );
}

export async function getWebAutoFailoverEnabled(
  appId: AppId,
): Promise<boolean> {
  try {
    return await requestJson<boolean>(
      `/api/failover/apps/${appId}/auto-enabled`,
    );
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load auto failover flag for ${appId}`,
      error,
    );
    return false;
  }
}

export async function setWebAutoFailoverEnabled(
  appId: AppId,
  enabled: boolean,
): Promise<void> {
  return requestWithBody<void>(
    `/api/failover/apps/${appId}/auto-enabled`,
    "PUT",
    { enabled },
  );
}

export async function saveWebSettings(settings: Settings): Promise<boolean> {
  return requestWithBody<boolean>("/api/settings", "PUT", settings);
}

export async function setWebAppManaged(
  app: string,
  enabled: boolean,
): Promise<{ changed: boolean; exitedRouteMode: boolean }> {
  return requestWithBody(
    `/api/settings/apps/${encodeURIComponent(app)}/managed`,
    "PUT",
    { enabled },
  );
}

export async function setWebFeatureEnabled(
  feature: string,
  enabled: boolean,
): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/settings/features/${encodeURIComponent(feature)}`,
    "PUT",
    { enabled },
  );
}

export async function getWebAppsInUse(): Promise<string[]> {
  return requestJson<string[]>("/api/settings/apps-in-use");
}

export async function completeWebInitialSetup(
  apps: string[] | null,
  disabledFeatures: string[],
  language?: string,
): Promise<string> {
  return requestWithBody<string>("/api/settings/initial-setup", "POST", {
    apps,
    disabledFeatures,
    language,
  });
}

export async function hasWebCodexUnifyHistoryBackup(): Promise<boolean> {
  return requestJson<boolean>("/api/settings/codex-unify-history-backup");
}

export async function getWebCodexForcesMultiAgentV2(): Promise<boolean> {
  return requestJson<boolean>("/api/settings/codex-forces-multi-agent-v2");
}

export async function getWebCodexSessionCompression(): Promise<boolean> {
  return requestJson<boolean>("/api/settings/codex-session-compression");
}

export async function setWebCodexSessionCompression(
  enabled: boolean,
): Promise<boolean> {
  return requestWithBody<boolean>(
    "/api/settings/codex-session-compression",
    "PUT",
    { enabled },
  );
}

export async function getWebCodexSessionsDiskUsage(): Promise<number> {
  return requestJson<number>("/api/settings/codex-sessions-disk-usage");
}

export async function restoreWebCodexUnifiedHistory(): Promise<
  import("@/lib/api/settings").CodexUnifyHistoryRestoreResult
> {
  return requestWithBody<
    import("@/lib/api/settings").CodexUnifyHistoryRestoreResult
  >("/api/settings/codex-unify-history-restore", "POST");
}

export async function testWebdavConnection(
  settings: WebDavSyncSettings,
  preserveEmptyPassword = true,
): Promise<{ success: boolean; message?: string }> {
  return requestWithBody<{ success: boolean; message?: string }>(
    "/api/webdav/test",
    "POST",
    {
      settings,
      preserveEmptyPassword,
    },
  );
}

export async function uploadWebdavSync(
  allowPlaintextOverwrite = false,
): Promise<{
  status: string;
  warning?: string;
}> {
  return requestWithBody<{ status: string; warning?: string }>(
    "/api/webdav/upload",
    "POST",
    { allowPlaintextOverwrite },
  );
}

export async function downloadWebdavSync(): Promise<{
  status: string;
  warning?: string;
}> {
  return requestWithBody<{ status: string; warning?: string }>(
    "/api/webdav/download",
    "POST",
  );
}

export async function saveWebdavSyncSettings(
  settings: WebDavSyncSettings,
  passwordTouched = false,
  encryptionKeyTouched = false,
): Promise<{ success: boolean }> {
  return requestWithBody<{ success: boolean }>("/api/webdav/settings", "POST", {
    settings,
    passwordTouched,
    encryptionKeyTouched,
  });
}

export async function clearWebdavSyncSettings(): Promise<{ success: boolean }> {
  return requestWithBody<{ success: boolean }>(
    "/api/webdav/settings/clear",
    "POST",
  );
}

export async function fetchWebdavRemoteInfo(): Promise<
  RemoteSnapshotInfo | { empty: true }
> {
  return requestJson<RemoteSnapshotInfo | { empty: true }>(
    "/api/webdav/remote-info",
  );
}

export const canResumeOnWindows = () =>
  requestJson<boolean>("/api/sessions/windows-terminal");

export const getWebGrokDesktop = (action: "status" | "live-state" | "usage") =>
  requestJson("/api/grokbuild/desktop/" + action);

export const updateWebGrokDesktop = (
  action:
    | "usage"
    | "prepare-new-login"
    | "open-app"
    | "retry-sync"
    | "import-current",
  body?: unknown,
) =>
  requestWithBody(
    "/api/grokbuild/desktop/" + action,
    action === "usage" ? "PUT" : "POST",
    body,
  );

export const getWebPrivacyRules = () =>
  requestJson("/api/settings/privacy-filter/builtins");

// 预览文本和处理后的样本均不进入运行时调试日志。
export async function previewWebPrivacyFilter(input: unknown) {
  const response = await fetch(
    getWebApiBase() + "/api/settings/privacy-filter/preview",
    {
      method: "POST",
      headers: {
        ...webRequestHeaders("application/json"),
        "Content-Type": "application/json",
      },
      body: JSON.stringify(input),
    },
  );
  handleUnauthorized(response);
  if (!response.ok)
    throw new Error(await getErrorMessage(response, "HTTP " + response.status));
  return response.json();
}

export async function downloadWebUsage(format: string, input: unknown) {
  const response = await fetch(getWebApiBase() + "/api/usage/export", {
    method: "POST",
    headers: {
      ...webRequestHeaders("*/*"),
      "Content-Type": "application/json",
    },
    body: JSON.stringify(input),
  });
  handleUnauthorized(response);
  if (!response.ok)
    throw new Error(await getErrorMessage(response, "HTTP " + response.status));
  const name = parseDownloadFilename(
    response.headers.get("content-disposition"),
    "usage." + format,
  );
  const link = document.createElement("a");
  link.href = URL.createObjectURL(await response.blob());
  link.download = name;
  try {
    document.body.appendChild(link);
    link.click();
  } finally {
    link.remove();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
  return {
    format,
    filePath: name,
    recordCount: Number(response.headers.get("x-record-count")),
  };
}

export async function downloadWebConfigExport(
  defaultName: string,
): Promise<ConfigDownloadResult> {
  const response = await fetch(
    `${getWebApiBase()}/api/config/export?filename=${encodeURIComponent(defaultName)}`,
    {
      headers: {
        ...webRequestHeaders("application/sql,text/plain,*/*"),
      },
    },
  );

  handleUnauthorized(response);
  if (!response.ok) {
    const fallback = `HTTP ${response.status} for GET /api/config/export`;
    throw new Error(await getErrorMessage(response, fallback));
  }

  return {
    fileName: parseDownloadFilename(
      response.headers.get("content-disposition"),
      defaultName,
    ),
    blob: await response.blob(),
  };
}

export async function importWebConfigUpload(
  file: File,
): Promise<ConfigTransferResult> {
  const formData = new FormData();
  formData.append("file", file, file.name);
  return requestFormData<ConfigTransferResult>("/api/config/import", formData);
}

export async function migrateWebFromCcSwitch(): Promise<CcSwitchMigrationResult> {
  return requestWithBody<CcSwitchMigrationResult>(
    "/api/settings/migrate-from-cc-switch",
    "POST",
  );
}

export async function getWebRectifierConfig(): Promise<RectifierConfig> {
  return requestJson<RectifierConfig>("/api/settings/rectifier");
}

export async function setWebRectifierConfig(
  config: RectifierConfig,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/settings/rectifier", "PUT", config);
}

export async function getWebOptimizerConfig(): Promise<OptimizerConfig> {
  return requestJson<OptimizerConfig>("/api/settings/optimizer");
}

export async function setWebOptimizerConfig(
  config: OptimizerConfig,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/settings/optimizer", "PUT", config);
}

export async function getWebPrivacyFilterConfig(): Promise<PrivacyFilterConfig> {
  return requestJson<PrivacyFilterConfig>("/api/settings/privacy-filter");
}

export async function setWebPrivacyFilterConfig(
  config: PrivacyFilterConfig,
): Promise<boolean> {
  return requestWithBody<boolean>(
    "/api/settings/privacy-filter",
    "PUT",
    config,
  );
}

export async function getWebLogConfig(): Promise<LogConfig> {
  return requestJson<LogConfig>("/api/settings/log-config");
}

export async function setWebLogConfig(config: LogConfig): Promise<boolean> {
  return requestWithBody<boolean>("/api/settings/log-config", "PUT", config);
}

export async function getWebStreamCheckConfig(): Promise<StreamCheckConfig> {
  return requestJson<StreamCheckConfig>("/api/settings/stream-check-config");
}

export async function setWebStreamCheckConfig(
  config: StreamCheckConfig,
): Promise<void> {
  return requestWithBody<void>(
    "/api/settings/stream-check-config",
    "PUT",
    config,
  );
}

export async function createWebDbBackup(): Promise<string> {
  return requestWithBody<string>("/api/backups/db", "POST");
}

export async function listWebDbBackups(): Promise<BackupEntry[]> {
  return requestJson<BackupEntry[]>("/api/backups/db");
}

export async function restoreWebDbBackup(
  filename: string,
): Promise<{ backupId: string; warning: string | null }> {
  return requestWithBody(
    `/api/backups/db/${encodeURIComponent(filename)}/restore`,
    "POST",
  );
}

export async function renameWebDbBackup(
  oldFilename: string,
  newName: string,
): Promise<string> {
  return requestWithBody<string>("/api/backups/db/rename", "PUT", {
    oldFilename,
    newName,
  });
}

export async function listWebBackupLocations(): Promise<
  import("@/lib/api/settings").BackupLocation[]
> {
  return requestJson("/api/backups/locations");
}

export async function deleteWebBackupLocation(id: string): Promise<number> {
  return requestWithBody<number>(
    `/api/backups/locations/${encodeURIComponent(id)}`,
    "DELETE",
  );
}

export async function deleteWebDbBackup(filename: string): Promise<void> {
  return requestWithBody<void>(
    `/api/backups/db/${encodeURIComponent(filename)}`,
    "DELETE",
  );
}

export async function getWebCodexEditorView(payload: unknown) {
  return requestWithBody<import("@/lib/api/providers").ProviderEditorView>(
    "/api/providers/codex/editor/view",
    "POST",
    payload,
  );
}
export async function saveWebCodexEditor(payload: unknown) {
  return requestWithBody<ProviderMutationResult>(
    "/api/providers/codex/editor/save",
    "POST",
    payload,
  );
}
export async function getWebGrokEditorView(payload: unknown) {
  return requestWithBody<import("@/lib/api/providers").ProviderEditorView>(
    "/api/providers/grokbuild/editor/view",
    "POST",
    payload,
  );
}
export async function saveWebGrokEditor(payload: unknown) {
  return requestWithBody<ProviderMutationResult>(
    "/api/providers/grokbuild/editor/save",
    "POST",
    payload,
  );
}
export async function getWebAgyEditorView(payload: unknown) {
  return requestWithBody<import("@/lib/api/providers").ProviderEditorView>(
    "/api/providers/agy/editor/view",
    "POST",
    payload,
  );
}
export async function saveWebAgyEditor(payload: unknown) {
  return requestWithBody<ProviderMutationResult>(
    "/api/providers/agy/editor/save",
    "POST",
    payload,
  );
}
export async function getWebGeminiEditorView(payload: unknown) {
  return requestWithBody<import("@/lib/api/providers").ProviderEditorView>(
    "/api/providers/gemini/editor/view",
    "POST",
    payload,
  );
}
export async function saveWebGeminiEditor(payload: unknown) {
  return requestWithBody<ProviderMutationResult>(
    "/api/providers/gemini/editor/save",
    "POST",
    payload,
  );
}
export async function getWebClaudeEditorView(
  settings: Record<string, unknown>,
) {
  return requestWithBody<import("@/lib/api/providers").ProviderEditorView>(
    "/api/providers/claude/editor/view",
    "POST",
    settings,
  );
}
export async function saveWebClaudeEditor(payload: unknown) {
  return requestWithBody<ProviderMutationResult>(
    "/api/providers/claude/editor/save",
    "POST",
    payload,
  );
}

export async function addWebProvider(
  appId: AppId,
  provider: Provider,
  addToLive?: boolean,
  withoutSwitching?: boolean,
): Promise<ProviderMutationResult> {
  return requestWithBody<ProviderMutationResult>(
    `/api/providers/${appId}`,
    "POST",
    {
      provider,
      addToLive,
      // 只保存行、不切换（深链接导入关掉「导入后立即切换」时）
      ...(withoutSwitching ? { withoutSwitching: true } : {}),
    },
  );
}

export async function updateWebProvider(
  appId: AppId,
  provider: Provider,
  originalId?: string,
): Promise<ProviderMutationResult> {
  return requestWithBody<ProviderMutationResult>(
    `/api/providers/${appId}/${encodeURIComponent(originalId ?? provider.id)}`,
    "PUT",
    provider,
  );
}

export async function deleteWebProvider(
  appId: AppId,
  id: string,
): Promise<ProviderMutationResult> {
  return requestWithBody<ProviderMutationResult>(
    `/api/providers/${appId}/${id}`,
    "DELETE",
  );
}

export async function switchWebProvider(
  appId: AppId,
  id: string,
): Promise<SwitchResult> {
  return requestWithBody<SwitchResult>(
    `/api/providers/${appId}/${id}/switch`,
    "POST",
  );
}

export async function openWebProviderTerminal(
  appId: AppId,
  providerId: string,
  cwd?: string,
  skipPermissions?: boolean,
  extraArgs?: string,
  agyUseCurrentLogin?: boolean,
): Promise<boolean> {
  return requestWithBody<boolean>(
    `/api/providers/${appId}/${encodeURIComponent(providerId)}/open-terminal`,
    "POST",
    { cwd, skipPermissions, extraArgs, agyUseCurrentLogin },
  );
}

export async function getWebMcpServers(): Promise<McpServersMap> {
  try {
    return await requestJson<McpServersMap>("/api/mcp/servers");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load mcp servers from local service",
      error,
    );
    return {};
  }
}

/** 库里读不出来的 MCP 服务器：不在 getWebMcpServers 里，只能删除（上游 fca6b1bb） */
export async function getWebUnreadableMcpServers(): Promise<UnreadableEntry[]> {
  return requestJson<UnreadableEntry[]>("/api/mcp/servers/unreadable");
}

/** 库里读不出来的供应商：不在 getWebProviders 里，只能删除（上游 fca6b1bb） */
export async function getWebUnreadableProviders(
  appId: AppId,
): Promise<UnreadableEntry[]> {
  return requestJson<UnreadableEntry[]>(`/api/providers/${appId}/unreadable`);
}

export async function upsertWebMcpServer(server: McpServer): Promise<void> {
  return requestWithBody<void>("/api/mcp/servers", "POST", server);
}

export async function deleteWebMcpServer(id: string): Promise<boolean> {
  return requestWithBody<boolean>(`/api/mcp/servers/${id}`, "DELETE");
}

export async function toggleWebMcpApp(
  serverId: string,
  appId: AppId,
  enabled: boolean,
): Promise<void> {
  return requestWithBody<void>(
    `/api/mcp/servers/${serverId}/apps/${appId}`,
    "PUT",
    {
      enabled,
    },
  );
}

export async function scanWebUnmanagedMcpServers(): Promise<
  import("@/lib/api/mcp").McpDiscoveryResult
> {
  return requestJson("/api/mcp/servers/unmanaged");
}

/** 传 ids 只导入这些名字，不传导入全部 */
export async function importWebMcpFromApps(ids?: string[]): Promise<number> {
  return requestWithBody<number>("/api/mcp/servers/import", "POST", { ids });
}

export async function getWebPrompts(
  appId: AppId,
): Promise<Record<string, Prompt>> {
  try {
    return await requestJson<Record<string, Prompt>>(`/api/prompts/${appId}`);
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load prompts for ${appId} from local service`,
      error,
    );
    return {};
  }
}

export async function upsertWebPrompt(
  appId: AppId,
  id: string,
  prompt: Prompt,
): Promise<void> {
  return requestWithBody<void>(`/api/prompts/${appId}/${id}`, "PUT", prompt);
}

export async function deleteWebPrompt(appId: AppId, id: string): Promise<void> {
  return requestWithBody<void>(`/api/prompts/${appId}/${id}`, "DELETE");
}

export async function enableWebPrompt(appId: AppId, id: string): Promise<void> {
  return requestWithBody<void>(`/api/prompts/${appId}/${id}/enable`, "POST");
}

export async function importWebPromptFromFile(appId: AppId): Promise<string> {
  return requestWithBody<string>(`/api/prompts/${appId}/import`, "POST");
}

export async function getWebCurrentPromptFileContent(
  appId: AppId,
): Promise<string | null> {
  try {
    return await requestJson<string | null>(
      `/api/prompts/${appId}/current-file`,
    );
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load current prompt file for ${appId} from local service`,
      error,
    );
    return null;
  }
}

export async function getWebInstalledSkills(): Promise<InstalledSkill[]> {
  try {
    return await requestJson<InstalledSkill[]>("/api/skills/installed");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load installed skills from local service",
      error,
    );
    return [];
  }
}

export async function getWebSkillBackups(): Promise<SkillBackupEntry[]> {
  try {
    return await requestJson<SkillBackupEntry[]>("/api/skills/backups");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load skill backups from local service",
      error,
    );
    return [];
  }
}

export async function uninstallWebSkillUnified(
  id: string,
): Promise<SkillUninstallResult> {
  return requestWithBody<SkillUninstallResult>(
    "/api/skills/uninstall",
    "POST",
    {
      id,
    },
  );
}

export async function toggleWebSkillApp(
  id: string,
  app: AppId,
  enabled: boolean,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/skills/apps/toggle", "PUT", {
    id,
    app,
    enabled,
  });
}

export async function getWebUnmanagedSkills(): Promise<UnmanagedSkill[]> {
  try {
    return await requestJson<UnmanagedSkill[]>("/api/skills/unmanaged");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to scan unmanaged skills from local service",
      error,
    );
    return [];
  }
}

export async function importWebSkillsFromApps(
  imports: ImportSkillSelection[],
): Promise<InstalledSkill[]> {
  return requestWithBody<InstalledSkill[]>(
    "/api/skills/import",
    "POST",
    imports,
  );
}

export async function getWebSkillRepos(): Promise<SkillRepo[]> {
  try {
    return await requestJson<SkillRepo[]>("/api/skills/repos");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load skill repos from local service",
      error,
    );
    return [];
  }
}

export async function addWebSkillRepo(repo: SkillRepo): Promise<boolean> {
  return requestWithBody<boolean>("/api/skills/repos", "POST", repo);
}

export async function removeWebSkillRepo(
  owner: string,
  name: string,
): Promise<boolean> {
  // GitLab 的 owner 是分组路径，可含 `/`：整段编码成一个路径参数
  return requestWithBody<boolean>(
    `/api/skills/repos/${encodeURIComponent(owner)}/${encodeURIComponent(name)}`,
    "DELETE",
  );
}

/** 设置了访问令牌的主机（令牌本身不回前端） */
export async function getWebSkillRepoTokens(): Promise<SkillRepoTokens> {
  return requestJson<SkillRepoTokens>("/api/skills/repo-tokens");
}

/** 保存一台主机的访问令牌：令牌只放请求体，不进地址 */
export async function setWebSkillRepoToken(
  host: string,
  token: string,
): Promise<string> {
  return requestWithBody<string>("/api/skills/repo-tokens", "POST", {
    host,
    token,
  });
}

export async function deleteWebSkillRepoToken(host: string): Promise<string> {
  return requestWithBody<string>(
    `/api/skills/repo-tokens/${encodeURIComponent(host)}`,
    "DELETE",
  );
}

export async function discoverWebAvailableSkills(
  forceRefresh = false,
): Promise<SkillDiscoveryResult> {
  return requestJson<SkillDiscoveryResult>(
    forceRefresh
      ? "/api/skills/discover?forceRefresh=true"
      : "/api/skills/discover",
  );
}
export async function discoverWebRepoSkills(
  owner: string,
  name: string,
): Promise<SkillDiscoveryResult> {
  return requestWithBody<SkillDiscoveryResult>(
    "/api/skills/discover-repo",
    "POST",
    { owner, name },
  );
}
/** 不传 `ids` 检查全部；传了只检查这些 Skill 所在的仓库 */
export async function checkWebSkillUpdates(
  ids?: string[],
): Promise<SkillUpdateCheckResult> {
  return requestWithBody<SkillUpdateCheckResult>(
    "/api/skills/updates",
    "POST",
    { ids },
  );
}
/** 主副本已经不在、只剩记录的 Skill，返回 ID */
export async function getWebMissingSkills(): Promise<string[]> {
  return requestJson<string[]>("/api/skills/missing");
}
/** 只移除主副本已经不在的 Skill 记录，返回实际移除的 ID */
export async function removeWebMissingSkills(ids: string[]): Promise<string[]> {
  return requestWithBody<string[]>("/api/skills/missing/remove", "POST", {
    ids,
  });
}
export async function resyncWebSkills(): Promise<SkillAppSyncOutcome[]> {
  return requestWithBody<SkillAppSyncOutcome[]>("/api/skills/resync", "POST");
}
/** 刷新本地 Skill 的过期元数据，返回实际更新的数量 */
export async function refreshWebLocalSkillMetadata(): Promise<number> {
  return requestWithBody<number>("/api/skills/refresh-local-metadata", "POST");
}
export async function installWebSkillUnified(
  skill: DiscoverableSkill,
  currentApp: AppId,
): Promise<InstalledSkill> {
  return requestWithBody<InstalledSkill>("/api/skills/install", "POST", {
    skill,
    currentApp,
  });
}

export async function updateWebSkill(id: string): Promise<InstalledSkill> {
  return requestWithBody<InstalledSkill>("/api/skills/update", "POST", { id });
}

export async function migrateWebSkillStorage(
  target: import("@/types").SkillStorageLocation,
): Promise<MigrationResult> {
  return requestWithBody<MigrationResult>(
    "/api/skills/storage/migrate",
    "POST",
    { target },
  );
}

export async function searchWebSkillsSh(
  query: string,
  limit: number,
): Promise<SkillsShSearchResult> {
  const params = new URLSearchParams({ query, limit: String(limit) });
  return requestJson<SkillsShSearchResult>(
    `/api/skills/skillssh/search?${params.toString()}`,
  );
}

export async function deleteWebSkillBackup(backupId: string): Promise<boolean> {
  return requestWithBody<boolean>(`/api/skills/backups/${backupId}`, "DELETE");
}

export async function restoreWebSkillBackup(
  backupId: string,
  currentApp: AppId,
): Promise<InstalledSkill> {
  return requestWithBody<InstalledSkill>(
    `/api/skills/backups/${backupId}`,
    "POST",
    {
      currentApp,
    },
  );
}

export async function installWebSkillArchives(
  files: File[],
  currentApp: AppId,
): Promise<SkillArchiveInstallResult[]> {
  const formData = new FormData();
  formData.append("currentApp", currentApp);
  files.forEach((file) => {
    formData.append("archives", file, file.name);
  });
  return requestFormData<SkillArchiveInstallResult[]>(
    "/api/skills/install-archives",
    formData,
  );
}

export async function getWebWorkspaceFile(
  filename: string,
): Promise<string | null> {
  return requestJson<string | null>(
    `/api/workspace/files/${encodeURIComponent(filename)}`,
  );
}

export async function saveWebWorkspaceFile(
  filename: string,
  content: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/workspace/files/${encodeURIComponent(filename)}`,
    "PUT",
    { content },
  );
}

export async function listWebDailyMemoryFiles(): Promise<
  DailyMemoryFileInfo[]
> {
  return requestJson<DailyMemoryFileInfo[]>("/api/workspace/daily-memory");
}

export async function getWebDailyMemoryFile(
  filename: string,
): Promise<string | null> {
  return requestJson<string | null>(
    `/api/workspace/daily-memory/${encodeURIComponent(filename)}`,
  );
}

export async function saveWebDailyMemoryFile(
  filename: string,
  content: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/workspace/daily-memory/${encodeURIComponent(filename)}`,
    "PUT",
    { content },
  );
}

export async function deleteWebDailyMemoryFile(
  filename: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/workspace/daily-memory/${encodeURIComponent(filename)}`,
    "DELETE",
  );
}

export async function searchWebDailyMemoryFiles(
  query: string,
): Promise<DailyMemorySearchResult[]> {
  return requestJson<DailyMemorySearchResult[]>(
    `/api/workspace/daily-memory/search?query=${encodeURIComponent(query)}`,
  );
}

export async function getWebWorkspaceDirectoryPath(
  subdir: "workspace" | "memory",
): Promise<string> {
  return requestJson<string>(
    `/api/workspace/directories/${encodeURIComponent(subdir)}/path`,
  );
}

export async function getWebOpenClawDefaultModel(): Promise<OpenClawDefaultModel | null> {
  try {
    return await requestJson<OpenClawDefaultModel | null>(
      "/api/openclaw/default-model",
    );
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load openclaw default model from local service",
      error,
    );
    return null;
  }
}

export async function setWebOpenClawDefaultModel(
  model: OpenClawDefaultModel,
): Promise<OpenClawWriteOutcome> {
  return requestWithBody<OpenClawWriteOutcome>(
    "/api/openclaw/default-model",
    "PUT",
    model,
  );
}

export async function getWebOpenClawModelCatalog(): Promise<Record<
  string,
  OpenClawModelCatalogEntry
> | null> {
  try {
    return await requestJson<Record<string, OpenClawModelCatalogEntry> | null>(
      "/api/openclaw/model-catalog",
    );
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load openclaw model catalog from local service",
      error,
    );
    return null;
  }
}

export async function setWebOpenClawModelCatalog(
  catalog: Record<string, OpenClawModelCatalogEntry>,
): Promise<OpenClawWriteOutcome> {
  return requestWithBody<OpenClawWriteOutcome>(
    "/api/openclaw/model-catalog",
    "PUT",
    catalog,
  );
}

export async function getWebOpenClawAgentsDefaults(): Promise<OpenClawAgentsDefaults | null> {
  try {
    return await requestJson<OpenClawAgentsDefaults | null>(
      "/api/openclaw/agents-defaults",
    );
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load openclaw agents defaults from local service",
      error,
    );
    return null;
  }
}

export async function setWebOpenClawAgentsDefaults(
  defaults: OpenClawAgentsDefaults,
): Promise<OpenClawWriteOutcome> {
  return requestWithBody<OpenClawWriteOutcome>(
    "/api/openclaw/agents-defaults",
    "PUT",
    defaults,
  );
}

export async function getWebOpenClawEnv(): Promise<OpenClawEnvConfig> {
  try {
    return await requestJson<OpenClawEnvConfig>("/api/openclaw/env");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load openclaw env config from local service",
      error,
    );
    return {};
  }
}

export async function setWebOpenClawEnv(
  env: OpenClawEnvConfig,
): Promise<OpenClawWriteOutcome> {
  return requestWithBody<OpenClawWriteOutcome>("/api/openclaw/env", "PUT", env);
}

export async function getWebOpenClawTools(): Promise<OpenClawToolsConfig> {
  try {
    return await requestJson<OpenClawToolsConfig>("/api/openclaw/tools");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load openclaw tools config from local service",
      error,
    );
    return {};
  }
}

export async function setWebOpenClawTools(
  tools: OpenClawToolsConfig,
): Promise<OpenClawWriteOutcome> {
  return requestWithBody<OpenClawWriteOutcome>(
    "/api/openclaw/tools",
    "PUT",
    tools,
  );
}

export async function getWebOpenClawHealth(): Promise<OpenClawHealthWarning[]> {
  try {
    return await requestJson<OpenClawHealthWarning[]>("/api/openclaw/health");
  } catch (error) {
    console.warn(
      "[runtime:web] failed to load openclaw health warnings from local service",
      error,
    );
    return [];
  }
}

export async function getWebOpenClawLiveProvider(
  providerId: string,
): Promise<Record<string, unknown> | null> {
  try {
    return await requestJson<Record<string, unknown> | null>(
      `/api/openclaw/live-provider/${encodeURIComponent(providerId)}`,
    );
  } catch (error) {
    console.warn(
      `[runtime:web] failed to load openclaw live provider ${providerId} from local service`,
      error,
    );
    return null;
  }
}

export async function getWebHermesMemory(
  kind: HermesMemoryKind,
): Promise<string> {
  return requestJson<string>(`/api/hermes/memory/${encodeURIComponent(kind)}`);
}

export async function getWebHermesHealth(): Promise<HermesHealthWarning[]> {
  return requestJson<HermesHealthWarning[]>("/api/hermes/health");
}

export async function getWebHermesModelConfig(): Promise<HermesModelConfig | null> {
  return requestJson<HermesModelConfig | null>("/api/hermes/model");
}

export async function getWebHermesLiveProviderIds(): Promise<string[]> {
  return requestJson<string[]>("/api/hermes/live-provider-ids");
}

export async function getWebHermesWebUiUrl(
  path?: string | null,
): Promise<string> {
  const query = path ? `?path=${encodeURIComponent(path)}` : "";
  return requestJson<string>(`/api/hermes/web-ui-url${query}`);
}

export async function launchWebHermesDashboard(): Promise<void> {
  return requestWithBody<void>("/api/hermes/dashboard", "POST");
}

export async function setWebHermesMemory(
  kind: HermesMemoryKind,
  content: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/hermes/memory/${encodeURIComponent(kind)}`,
    "PUT",
    { content },
  );
}

export async function getWebHermesMemoryLimits(): Promise<HermesMemoryLimits> {
  return requestJson<HermesMemoryLimits>("/api/hermes/memory-limits");
}

export async function setWebHermesMemoryEnabled(
  kind: HermesMemoryKind,
  enabled: boolean,
): Promise<void> {
  return requestWithBody<void>(
    `/api/hermes/memory/${encodeURIComponent(kind)}/enabled`,
    "PUT",
    { enabled },
  );
}

export async function getWebSessions(): Promise<SessionMeta[]> {
  return requestJson<SessionMeta[]>("/api/sessions");
}

/** 后台同步会话正文索引；进度经服务端推送 `session-index-status` */
export async function syncWebSessionIndex(): Promise<SessionIndexStatus> {
  return requestWithBody<SessionIndexStatus>(
    "/api/sessions/content-index/sync",
    "POST",
  );
}

export async function searchWebSessionContent(
  query: string,
  providerIds?: string[],
  limit?: number,
  requestId?: string,
): Promise<SessionContentSearchResult> {
  return requestWithBody<SessionContentSearchResult>(
    "/api/sessions/content-search",
    "POST",
    { query, providerIds, limit, requestId },
  );
}

/** 取消一次正文搜索；取消先于搜索请求到达时后端也会记住这个 id */
export async function cancelWebSessionContentSearch(
  requestId: string,
): Promise<boolean> {
  return requestWithBody<boolean>(
    "/api/sessions/content-search/cancel",
    "POST",
    { requestId },
  );
}

export async function clearWebSessionIndex(): Promise<boolean> {
  return requestWithBody<boolean>("/api/sessions/content-index", "DELETE");
}

export async function getWebSessionMessages(
  providerId: string,
  sourcePath: string,
): Promise<SessionMessage[]> {
  return requestJson<SessionMessage[]>(
    `/api/sessions/messages?providerId=${encodeURIComponent(providerId)}&sourcePath=${encodeURIComponent(sourcePath)}`,
  );
}

export async function launchWebSessionTerminal(
  options: LaunchSessionTerminalOptions,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/sessions/launch-terminal", "POST", {
    command: options.command,
    cwd: options.cwd ?? undefined,
    customConfig: options.customConfig ?? undefined,
  });
}

export async function deleteWebSession(
  options: DeleteSessionOptions,
): Promise<boolean> {
  return requestWithBody<boolean>("/api/sessions", "DELETE", options);
}

export async function deleteWebSessions(
  items: DeleteSessionOptions[],
): Promise<DeleteSessionResult[]> {
  return requestWithBody<DeleteSessionResult[]>(
    "/api/sessions/delete-batch",
    "POST",
    items,
  );
}

export const getWebPiState = (
  app: "pi" | "omp" | "stepcode" = "pi",
): Promise<PiCurrentState> => requestJson<PiCurrentState>(`/api/${app}/state`);

/** omp 会不会把这个 apiKey 解析成服务端环境或 `.env` 里的值（深链接导入前检查） */
export const isWebOmpApiKeyReference = (value: string): Promise<boolean> =>
  requestWithBody<boolean>("/api/omp/api-key-reference", "POST", { value });

/** 只改 Pi / Oh My Pi / Step Code 供应商的用量脚本（元数据），不重写原生配置文件 */
export const updateWebPiProviderUsageScript = (
  app: "pi" | "omp" | "stepcode",
  id: string,
  usageScript: unknown,
): Promise<boolean> =>
  requestWithBody<boolean>(
    `/api/providers/${app}/${encodeURIComponent(id)}/usage-script`,
    "PUT",
    { usageScript },
  );

export const getWebPiPromptFile = (
  kind: PiPromptFileKind,
): Promise<PiPromptFileSnapshot> =>
  requestJson<PiPromptFileSnapshot>(`/api/pi/prompt-files/${kind}`);

export const saveWebPiPromptFile = (
  kind: PiPromptFileKind,
  expectedRevision: string,
  content: string,
): Promise<PiPromptFileSnapshot> =>
  requestWithBody<PiPromptFileSnapshot>(`/api/pi/prompt-files/${kind}`, "PUT", {
    expectedRevision,
    content,
  });

export const deleteWebPiPromptFile = (
  kind: PiPromptFileKind,
  expectedRevision: string,
): Promise<boolean> =>
  requestWithBody<boolean>(`/api/pi/prompt-files/${kind}`, "DELETE", {
    expectedRevision,
  });

export const listWebPiPromptTemplates = (): Promise<PiPromptTemplate[]> =>
  requestJson<PiPromptTemplate[]>("/api/pi/prompt-templates");

export const saveWebPiPromptTemplate = (
  slug: string,
  originalSlug: string | undefined,
  expectedRevision: string,
  content: string,
): Promise<PiPromptTemplate> =>
  requestWithBody<PiPromptTemplate>(
    `/api/pi/prompt-templates/${encodeURIComponent(slug)}`,
    "PUT",
    { originalSlug, expectedRevision, content },
  );

export const deleteWebPiPromptTemplate = (
  slug: string,
  expectedRevision: string,
): Promise<boolean> =>
  requestWithBody<boolean>(
    `/api/pi/prompt-templates/${encodeURIComponent(slug)}`,
    "DELETE",
    { expectedRevision },
  );

export const getWebPiSessionDiscovery = (): Promise<PiSessionDiscovery> =>
  requestJson<PiSessionDiscovery>("/api/pi/session-discovery");

/** 用量统计接口共用的查询串：时间范围 + Dashboard 顶栏筛选（应用、供应商、模型） */
function usageScopeQuery(
  startDate?: number,
  endDate?: number,
  appType?: string,
  providerName?: string,
  model?: string,
): string {
  const params = new URLSearchParams();
  if (typeof startDate === "number") params.set("startDate", String(startDate));
  if (typeof endDate === "number") params.set("endDate", String(endDate));
  if (appType) params.set("appType", appType);
  if (providerName) params.set("providerName", providerName);
  if (model) params.set("model", model);
  return params.toString();
}

export async function getWebUsageSummaryByApp(
  startDate?: number,
  endDate?: number,
  providerName?: string,
  model?: string,
): Promise<UsageSummaryByApp[]> {
  const query = usageScopeQuery(
    startDate,
    endDate,
    undefined,
    providerName,
    model,
  );
  return requestJson<UsageSummaryByApp[]>(
    `/api/usage/summary-by-app${query ? `?${query}` : ""}`,
  );
}

/** 最早有用量记录的本地日期 `YYYY-MM-DD`，没有记录时为 null */
export async function getWebUsageFirstDate(
  appType?: string,
  providerName?: string,
  model?: string,
): Promise<string | null> {
  const query = usageScopeQuery(
    undefined,
    undefined,
    appType,
    providerName,
    model,
  );
  return requestJson<string | null>(
    `/api/usage/first-date${query ? `?${query}` : ""}`,
  );
}

/** 取 USD 对各显示币种的汇率：服务端先试 open.er-api.com，失败退 floatrates.com */
export async function fetchWebExchangeRates(): Promise<FetchedExchangeRates> {
  return requestJson<FetchedExchangeRates>("/api/usage/exchange-rates");
}

export async function getWebUsageSummary(
  startDate?: number,
  endDate?: number,
  appType?: string,
  providerName?: string,
  model?: string,
): Promise<UsageSummary> {
  const query = usageScopeQuery(
    startDate,
    endDate,
    appType,
    providerName,
    model,
  );
  return requestJson<UsageSummary>(
    `/api/usage/summary${query ? `?${query}` : ""}`,
  );
}

export async function getWebUsageTrends(
  startDate?: number,
  endDate?: number,
  appType?: string,
  providerName?: string,
  model?: string,
): Promise<DailyStats[]> {
  const query = usageScopeQuery(
    startDate,
    endDate,
    appType,
    providerName,
    model,
  );
  return requestJson<DailyStats[]>(
    `/api/usage/trends${query ? `?${query}` : ""}`,
  );
}

export async function getWebProviderStats(
  startDate?: number,
  endDate?: number,
  appType?: string,
  providerName?: string,
  model?: string,
): Promise<ProviderStats[]> {
  const query = usageScopeQuery(
    startDate,
    endDate,
    appType,
    providerName,
    model,
  );
  return requestJson<ProviderStats[]>(
    `/api/usage/provider-stats${query ? `?${query}` : ""}`,
  );
}

export async function getWebModelStats(
  startDate?: number,
  endDate?: number,
  appType?: string,
  providerName?: string,
  model?: string,
): Promise<ModelStats[]> {
  const query = usageScopeQuery(
    startDate,
    endDate,
    appType,
    providerName,
    model,
  );
  return requestJson<ModelStats[]>(
    `/api/usage/model-stats${query ? `?${query}` : ""}`,
  );
}

export async function getWebRequestLogs(
  filters: LogFilters,
  page: number,
  pageSize: number,
): Promise<PaginatedLogs> {
  return requestWithBody<PaginatedLogs>("/api/usage/request-logs", "POST", {
    filters,
    page,
    pageSize,
  });
}

export async function getWebRequestDetail(
  requestId: string,
): Promise<RequestLog | null> {
  return requestJson<RequestLog | null>(
    `/api/usage/request-logs/${encodeURIComponent(requestId)}`,
  );
}

export async function getWebModelPricing(): Promise<ModelPricing[]> {
  return requestJson<ModelPricing[]>("/api/usage/model-pricing");
}

export async function updateWebModelPricing(
  modelId: string,
  displayName: string,
  inputCost: string,
  outputCost: string,
  cacheReadCost: string,
  cacheCreationCost: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/usage/model-pricing/${encodeURIComponent(modelId)}`,
    "PUT",
    {
      displayName,
      inputCost,
      outputCost,
      cacheReadCost,
      cacheCreationCost,
    },
  );
}

export async function getWebModelsDevSyncConfig(): Promise<ModelsDevSyncState> {
  return requestJson<ModelsDevSyncState>("/api/usage/models-dev-sync");
}

export async function saveWebModelsDevSyncConfig(
  config: ModelsDevSyncConfig,
): Promise<void> {
  return requestWithBody<void>("/api/usage/models-dev-sync", "PUT", config);
}

export async function recordWebModelsDevSyncResult(
  expectedSource: ModelCatalogSource,
  force: boolean,
  result:
    | { status: "success"; syncedAt: number; entries: ModelPricing[] }
    | { status: "failure"; error: string },
): Promise<number | null> {
  return requestWithBody<number | null>(
    "/api/usage/models-dev-sync/result",
    "POST",
    { expectedSource, force, result },
  );
}

export async function deleteWebModelPricing(modelId: string): Promise<void> {
  return requestWithBody<void>(
    `/api/usage/model-pricing/${encodeURIComponent(modelId)}`,
    "DELETE",
  );
}

export async function getWebLastSessionScan(): Promise<number | null> {
  return requestJson<number | null>("/api/usage/session-sync");
}

export async function syncWebSessionUsage(): Promise<SessionSyncResult> {
  return requestWithBody<SessionSyncResult>("/api/usage/session-sync", "POST");
}

export async function rebuildWebCodexUsage(): Promise<SessionSyncResult> {
  return requestWithBody<SessionSyncResult>("/api/usage/codex/rebuild", "POST");
}

export async function getWebProfiles(): Promise<ProfilesResponse> {
  return requestJson<ProfilesResponse>("/api/profiles");
}

export async function createWebProfile(
  name: string,
  scope: ProfileScope,
): Promise<Profile> {
  return requestWithBody<Profile>("/api/profiles", "POST", { name, scope });
}

export async function updateWebProfile(
  id: string,
  options: UpdateProfileOptions,
): Promise<Profile> {
  return requestWithBody<Profile>(
    `/api/profiles/${encodeURIComponent(id)}`,
    "PUT",
    options,
  );
}

export async function deleteWebProfile(id: string): Promise<void> {
  return requestWithBody<void>(
    `/api/profiles/${encodeURIComponent(id)}`,
    "DELETE",
  );
}

export async function applyWebProfile(
  id: string,
  scope: ProfileScope,
): Promise<string[]> {
  return requestWithBody<string[]>(
    `/api/profiles/${encodeURIComponent(id)}/apply`,
    "POST",
    { scope },
  );
}

export async function clearWebCurrentProfile(
  scope: ProfileScope,
): Promise<void> {
  return requestWithBody<void>(
    `/api/profiles/current/${encodeURIComponent(scope)}`,
    "DELETE",
  );
}

export async function getWebAppMode(appId: AppId): Promise<AppModeView> {
  return requestJson<AppModeView>(`/api/proxy/apps/${appId}/mode`);
}
export async function setWebAppMode(
  appId: AppId,
  mode: AppMode,
  routeProviderId?: string,
): Promise<void> {
  return requestWithBody<void>(`/api/proxy/apps/${appId}/mode`, "PUT", {
    mode,
    routeProviderId,
  });
}

export async function restartWebCodexDaemon(): Promise<
  "restarted" | "notRunning"
> {
  return requestWithBody("/api/proxy/codex/daemon/restart", "POST");
}
export async function adoptWebCodexStackCatalog(): Promise<string | null> {
  return requestWithBody<string | null>(
    "/api/proxy/codex/adopt-catalog",
    "POST",
  );
}
export async function acknowledgeWebCodexStaleClients(): Promise<void> {
  return requestWithBody<void>(
    "/api/proxy/codex/stale-clients/acknowledge",
    "POST",
  );
}
export async function setWebAggregationMember(
  appId: AppId,
  id: string,
  enabled: boolean,
): Promise<void> {
  return requestWithBody<void>(
    `/api/proxy/apps/${appId}/aggregation/${encodeURIComponent(id)}`,
    "PUT",
    { enabled },
  );
}
export async function setWebStackRoleBindings(
  appId: AppId,
  bindings: StackRoleBindings,
): Promise<void> {
  return requestWithBody<void>(
    `/api/proxy/apps/${appId}/aggregation-roles`,
    "PUT",
    bindings,
  );
}
export async function restartWebProxyService(
  config: GlobalProxyConfig,
): Promise<void> {
  return requestWithBody<void>("/api/proxy/restart", "POST", config);
}

export const manageWebTools = <T>(
  path:
    | "versions"
    | "installations"
    | "install-locations"
    | "action"
    | "uninstall-plan"
    | "installation-reports"
    | "installation-updates"
    | "install-managers",
  payload: Record<string, unknown>,
): Promise<T> => requestWithBody<T>(`/api/tools/${path}`, "POST", payload);

/** 服务端这台机器的系统与架构（Web 自有）：安装命令按它显示，不看浏览器。 */
export const getWebToolHostPlatform = <T>(): Promise<T> =>
  requestJson<T>("/api/tools/host-platform");

/** CC Switch 调用某个命令行工具时用服务端上的哪一处安装。 */
export const getWebPreferredToolInstallation = <T>(tool: string): Promise<T> =>
  requestJson<T>(
    `/api/tools/preferred-installation?tool=${encodeURIComponent(tool)}`,
  );

export const setWebPreferredToolInstallation = <T>(
  payload: Record<string, unknown>,
): Promise<T> =>
  requestWithBody<T>("/api/tools/preferred-installation", "PUT", payload);

/** 插件页的命令（上游 Tauri 命令同名），对应后端 `/api/plugins/:app/*`；CLI 跑在服务端机器上。 */
export type WebPluginCommand =
  | "list_installed_plugins"
  | "list_plugin_catalog"
  | "list_plugin_marketplaces"
  | "install_plugin"
  | "uninstall_plugin"
  | "set_plugin_enabled"
  | "update_plugin"
  | "add_plugin_marketplace"
  | "remove_plugin_marketplace"
  | "refresh_plugin_marketplaces";

export function invokeWebPlugins<T>(
  command: WebPluginCommand,
  args: Record<string, unknown>,
): Promise<T> {
  const base = `/api/plugins/${encodeURIComponent(String(args.app ?? ""))}`;
  switch (command) {
    case "list_installed_plugins":
      return requestJson<T>(`${base}/installed`);
    case "list_plugin_catalog":
      return requestJson<T>(`${base}/catalog`);
    case "list_plugin_marketplaces":
      return requestJson<T>(`${base}/marketplaces`);
    case "install_plugin":
      return requestWithBody<T>(`${base}/install`, "POST", { id: args.id });
    case "uninstall_plugin":
      return requestWithBody<T>(`${base}/uninstall`, "POST", { id: args.id });
    case "set_plugin_enabled":
      return requestWithBody<T>(`${base}/enabled`, "POST", {
        id: args.id,
        enabled: args.enabled,
      });
    case "update_plugin":
      return requestWithBody<T>(`${base}/update`, "POST", { id: args.id });
    case "add_plugin_marketplace":
      return requestWithBody<T>(`${base}/marketplaces`, "POST", {
        source: args.source,
      });
    case "remove_plugin_marketplace":
      return requestWithBody<T>(`${base}/marketplaces/remove`, "POST", {
        name: args.name,
      });
    case "refresh_plugin_marketplaces":
      return requestWithBody<T>(`${base}/marketplaces/refresh`, "POST", {});
  }
}

/**
 * 打开服务端事件推送（SSE）长连接。浏览器的 EventSource 带不了 Authorization 头，
 * 所以用 fetch 读流；401 时与其他接口一样清掉访问密钥并要求重新输入。
 */
export async function openWebServerEventStream(
  signal: AbortSignal,
): Promise<Response> {
  const response = await fetch(`${getWebApiBase()}/api/events`, {
    headers: webRequestHeaders("text/event-stream"),
    cache: "no-store",
    signal,
  });
  handleUnauthorized(response);
  if (!response.ok) {
    const fallback = `HTTP ${response.status} for GET /api/events`;
    throw new Error(await getErrorMessage(response, fallback));
  }
  return response;
}

/** Stream and image bytes bypass debug body logging. */
export async function streamWebSession(
  providerId: string,
  sourcePath: string,
  onChunk: (chunk: import("@/types").TranscriptChunk) => void,
): Promise<void> {
  const query = new URLSearchParams({ providerId, sourcePath });
  const response = await fetch(
    `${getWebApiBase()}/api/sessions/stream?${query}`,
    { headers: webRequestHeaders("application/x-ndjson") },
  );
  handleUnauthorized(response);
  if (!response.ok)
    throw new Error(await getErrorMessage(response, `HTTP ${response.status}`));
  if (!response.body) throw new Error("Missing transcript stream");
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let pending = "";
  let done = false;
  const accept = (line: string) => {
    if (!line.trim()) return;
    const chunk = JSON.parse(line) as import("@/types").TranscriptChunk;
    onChunk(chunk);
    if (chunk.type === "error") throw new Error(chunk.message);
    if (chunk.type === "done") done = true;
  };
  try {
    while (true) {
      const next = await reader.read();
      pending += decoder.decode(next.value, { stream: !next.done });
      let newline: number;
      while ((newline = pending.indexOf("\n")) >= 0) {
        accept(pending.slice(0, newline));
        pending = pending.slice(newline + 1);
      }
      if (pending.length > 64 * 1024 * 1024)
        throw new Error("Transcript chunk too large");
      if (next.done) break;
    }
    accept(pending);
    if (!done) throw new Error("Incomplete transcript stream");
  } finally {
    await reader.cancel();
    reader.releaseLock();
  }
}
export async function getWebSessionImage(
  payload: unknown,
): Promise<ArrayBuffer> {
  const response = await fetch(`${getWebApiBase()}/api/sessions/image`, {
    method: "POST",
    headers: {
      ...webRequestHeaders("application/octet-stream"),
      "Content-Type": "application/json",
    },
    body: JSON.stringify(payload),
  });
  handleUnauthorized(response);
  if (!response.ok)
    throw new Error(await getErrorMessage(response, `HTTP ${response.status}`));
  return response.arrayBuffer();
}
export const getWebSessionContent = (
  payload: unknown,
): Promise<import("@/lib/api/sessions").BlockContent> =>
  requestWithBody("/api/sessions/content", "POST", payload);

export const getWebSessionUsage = (
  appType: string,
  sessionId: string,
): Promise<import("@/types/usage").UsageSummary> =>
  requestJson(
    `/api/sessions/usage?${new URLSearchParams({ appType, sessionId })}`,
  );

export function resyncWebMcp(
  apps?: AppId[],
): Promise<import("@/lib/api/mcp").McpAppSyncOutcome[]> {
  return requestWithBody("/api/mcp/resync", "POST", { apps });
}

export async function getWebInstalledSkillDir(
  directory: string,
): Promise<string> {
  return requestJson<string>(
    `/api/skills/installed-dir?directory=${encodeURIComponent(directory)}`,
  );
}

export function getWebSkillStoragePaths(): Promise<{
  ccSwitch: string;
  unified: string;
}> {
  return requestJson("/api/skills/storage-paths");
}

export async function startWebMcpConnectivityChecks(
  serverIds: string[],
): Promise<string> {
  return requestWithBody<string>("/api/mcp/connectivity", "POST", {
    serverIds,
  });
}

export async function pollWebMcpConnectivityChecks(batchId: string): Promise<{
  results: {
    serverId: string;
    status: "connected" | "authRequired" | "failed";
  }[];
  done: boolean;
}> {
  return requestJson(`/api/mcp/connectivity/${encodeURIComponent(batchId)}`);
}

export async function cancelWebMcpConnectivityChecks(
  batchId: string,
): Promise<void> {
  return requestWithBody<void>(
    `/api/mcp/connectivity/${encodeURIComponent(batchId)}`,
    "DELETE",
  );
}
