import { http, HttpResponse } from "msw";
import { APP_IDS } from "@/config/appSpecs";
import {
  disabledFeaturesAfter,
  isFeatureSwitchedOn,
  type FeatureId,
} from "@/config/features";
import type { AppId } from "@/lib/api/types";
import type { Provider, Settings } from "@/types";
import {
  addProvider,
  deleteProvider,
  deleteSession,
  getCurrentProviderId,
  getLiveProviderIds,
  getSessionMessages,
  getProviders,
  listProviders,
  listSessions,
  searchSessionContent,
  resetProviderState,
  setCurrentProviderId,
  updateProvider,
  getSettings,
  setSettings,
  getAppConfigDirOverride,
  getResolvedAppConfigDir,
  setAppConfigDirOverrideState,
  listCustomIcons,
  addCustomIcon,
  renameCustomIcon,
  deleteCustomIcon,
  getWorkBuddyModelOwners,
} from "./state";

const RUNTIME_ENDPOINT = "http://runtime.local";

const withJson = async <T>(request: Request): Promise<T> => {
  try {
    const body = await request.text();
    if (!body) return {} as T;
    return JSON.parse(body) as T;
  } catch {
    return {} as T;
  }
};

const success = <T>(payload: T) => HttpResponse.json(payload as any);

export const handlers = [
  http.get("*/api/sessions/windows-terminal", () => HttpResponse.json(false)),
  http.post(`${RUNTIME_ENDPOINT}/get_session_usage_last_sync`, () =>
    success(null),
  ),
  http.post(`${RUNTIME_ENDPOINT}/claude_account_submit_paste`, () =>
    success(null),
  ),
  // Antigravity ACP 登录：粘贴的授权码交给服务端等待中的 `agy acp --login`，成功
  http.post(`${RUNTIME_ENDPOINT}/agy_account_submit_paste`, () =>
    success(null),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_claude_login_switch`, () =>
    success({ active: true, blocked: null, live: null }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_claude_default_plan`, () => success(null)),
  http.post(`${RUNTIME_ENDPOINT}/get_app_mode`, async ({ request }) => {
    const { appType } = await withJson<{ appType: AppId }>(request);
    return success({
      mode: "direct",
      attached: false,
      directProviderId: getCurrentProviderId(appType) || null,
      routeProviderId: null,
      eligibleProviderIds: Object.keys(getProviders(appType)),
      aggregation: { active: false, members: [] },
    });
  }),
  http.post(
    `${RUNTIME_ENDPOINT}/get_codex_editor_view`,
    async ({ request }) => {
      const { settings } = await withJson<{
        settings: Record<string, unknown>;
      }>(request);
      return success({ settings: { config: "", ...settings }, inactive: [] });
    },
  ),
  http.post(`${RUNTIME_ENDPOINT}/save_codex_editor`, async ({ request }) => {
    const { provider, add } = await withJson<{
      provider: Provider;
      add: boolean;
    }>(request);
    if (add) addProvider("codex", provider);
    else updateProvider("codex", provider);
    return success({ clientConfigChanged: false });
  }),
  http.post(`${RUNTIME_ENDPOINT}/get_grok_editor_view`, async ({ request }) => {
    const { settings } = await withJson<{ settings: Record<string, unknown> }>(
      request,
    );
    return success({ settings: { config: "", ...settings }, inactive: [] });
  }),
  http.post(`${RUNTIME_ENDPOINT}/save_grok_editor`, async ({ request }) => {
    const { provider, add } = await withJson<{
      provider: Provider;
      add: boolean;
    }>(request);
    if (add) addProvider("grokbuild", provider);
    else updateProvider("grokbuild", provider);
    return success({ clientConfigChanged: false });
  }),
  http.post(`${RUNTIME_ENDPOINT}/get_agy_editor_view`, async ({ request }) => {
    const { settings } = await withJson<{ settings: Record<string, unknown> }>(
      request,
    );
    return success({ settings: { liveConfig: {}, ...settings }, inactive: [] });
  }),
  http.post(`${RUNTIME_ENDPOINT}/save_agy_editor`, async ({ request }) => {
    const { provider, add } = await withJson<{
      provider: Provider;
      add: boolean;
    }>(request);
    if (add) addProvider("agy", provider);
    else updateProvider("agy", provider);
    return success({ clientConfigChanged: false });
  }),
  http.post(
    `${RUNTIME_ENDPOINT}/get_gemini_editor_view`,
    async ({ request }) => {
      const { settings } = await withJson<{
        settings: Record<string, unknown>;
      }>(request);
      return success({
        settings: { env: {}, config: {}, ...settings },
        inactive: [],
      });
    },
  ),
  http.post(`${RUNTIME_ENDPOINT}/save_gemini_editor`, async ({ request }) => {
    const { provider, add } = await withJson<{
      provider: Provider;
      add: boolean;
    }>(request);
    if (add) addProvider("gemini", provider);
    else updateProvider("gemini", provider);
    return success({ clientConfigChanged: false });
  }),
  http.post(
    `${RUNTIME_ENDPOINT}/get_claude_editor_view`,
    async ({ request }) => {
      const { settings } = await withJson<{
        settings: Record<string, unknown>;
      }>(request);
      return success({ settings, inactive: [] });
    },
  ),
  http.post(`${RUNTIME_ENDPOINT}/save_claude_editor`, async ({ request }) => {
    const { provider, add } = await withJson<{
      provider: Provider;
      add: boolean;
    }>(request);
    if (add) addProvider("claude", provider);
    else updateProvider("claude", provider);
    return success({ clientConfigChanged: false });
  }),
  http.post(`${RUNTIME_ENDPOINT}/fetch_models_dev`, () =>
    HttpResponse.json({}),
  ),
  http.post(`${RUNTIME_ENDPOINT}/fetch_modelinfo_dev`, () =>
    success({
      models: JSON.stringify({ object: "list", data: [] }),
      vendors: JSON.stringify({ object: "list", data: [] }),
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/record_models_dev_sync_result`, () =>
    success(0),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_models_dev_sync_config`, () =>
    success({
      configPath: "/home/test/.cc-switch/model-pricing.json",
      config: {
        source: "models.dev",
        autoSyncEnabled: true,
        includeCommonModels: true,
        selectedModelKeys: [],
        excludedCommonModelKeys: [],
        lastSyncAt: null,
        lastSyncError: null,
      },
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_providers`, async ({ request }) => {
    const { app } = await withJson<{ app: AppId }>(request);
    return success(getProviders(app));
  }),

  http.post(`${RUNTIME_ENDPOINT}/get_current_provider`, async ({ request }) => {
    const { app } = await withJson<{ app: AppId }>(request);
    return success(getCurrentProviderId(app));
  }),

  http.post(`${RUNTIME_ENDPOINT}/switch_provider`, async ({ request }) => {
    const { id, app } = await withJson<{ id: string; app: AppId }>(request);
    const providers = listProviders(app);
    if (!providers[id]) {
      return HttpResponse.json(false, { status: 404 });
    }
    setCurrentProviderId(app, id);
    return success(true);
  }),

  http.post(`${RUNTIME_ENDPOINT}/add_provider`, async ({ request }) => {
    const { provider, app } = await withJson<{
      provider: Provider & { id?: string };
      app: AppId;
    }>(request);

    const newId = provider.id ?? `mock-${Date.now()}`;
    addProvider(app, { ...provider, id: newId });
    return success({ clientConfigChanged: false });
  }),

  http.post(`${RUNTIME_ENDPOINT}/update_provider`, async ({ request }) => {
    const { provider, app } = await withJson<{
      provider: Provider;
      app: AppId;
    }>(request);
    updateProvider(app, provider);
    return success({ clientConfigChanged: false });
  }),

  http.post(`${RUNTIME_ENDPOINT}/delete_provider`, async ({ request }) => {
    const { id, app } = await withJson<{ id: string; app: AppId }>(request);
    deleteProvider(app, id);
    return success({ clientConfigChanged: false });
  }),

  http.post(`${RUNTIME_ENDPOINT}/import_default_config`, async () => {
    resetProviderState();
    return success(true);
  }),

  http.post(`${RUNTIME_ENDPOINT}/open_external`, () => success(true)),

  http.post(`${RUNTIME_ENDPOINT}/list_sessions`, () => success(listSessions())),

  http.post(`${RUNTIME_ENDPOINT}/sync_session_index`, () => {
    const total = listSessions().length;
    return success({ running: false, processed: total, total });
  }),

  http.post(
    `${RUNTIME_ENDPOINT}/search_session_content`,
    async ({ request }) => {
      const { query, providerIds } = await withJson<{
        query: string;
        providerIds?: string[];
      }>(request);
      const total = listSessions().length;
      return success({
        hits: searchSessionContent(query, providerIds),
        status: { running: false, processed: total, total },
      });
    },
  ),

  http.post(`${RUNTIME_ENDPOINT}/cancel_session_content_search`, () =>
    success(true),
  ),
  http.post(`${RUNTIME_ENDPOINT}/clear_session_index`, () => success(true)),

  http.post(`${RUNTIME_ENDPOINT}/list_profiles`, () =>
    success({
      profiles: [],
      currentIds: {
        claude: null,
        claudeDesktop: null,
        codex: null,
      },
    }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/check_env_conflicts`, () => success([])),

  http.post(`${RUNTIME_ENDPOINT}/get_installed_skills`, () => success([])),
  http.post(`${RUNTIME_ENDPOINT}/get_missing_skills`, () => success([])),
  http.post(`${RUNTIME_ENDPOINT}/remove_missing_skills`, () => success([])),

  http.post(`${RUNTIME_ENDPOINT}/get_session_messages`, async ({ request }) => {
    const { providerId, sourcePath } = await withJson<{
      providerId: string;
      sourcePath: string;
    }>(request);
    return success(getSessionMessages(providerId, sourcePath));
  }),

  http.post(`${RUNTIME_ENDPOINT}/delete_session`, async ({ request }) => {
    const { providerId, sessionId, sourcePath } = await withJson<{
      providerId: string;
      sessionId: string;
      sourcePath: string;
    }>(request);
    return success(deleteSession(providerId, sessionId, sourcePath));
  }),

  http.post(`${RUNTIME_ENDPOINT}/delete_sessions`, async ({ request }) => {
    const { items = [] } = await withJson<{
      items?: {
        providerId: string;
        sessionId: string;
        sourcePath: string;
      }[];
    }>(request);

    return success(
      items.map((item) => ({
        providerId: item.providerId,
        sessionId: item.sessionId,
        sourcePath: item.sourcePath,
        success: deleteSession(
          item.providerId,
          item.sessionId,
          item.sourcePath,
        ),
      })),
    );
  }),

  http.post(`${RUNTIME_ENDPOINT}/get_settings`, () => success(getSettings())),
  http.post(`${RUNTIME_ENDPOINT}/get_copilot_vscode_targets`, () =>
    success([]),
  ),
  http.post(`${RUNTIME_ENDPOINT}/sync_copilot_vscode`, () => success(null)),
  http.post(`${RUNTIME_ENDPOINT}/get_copilot_vscode_sync_status`, () =>
    success({ pending: false, error: null }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_privacy_filter_config`, () =>
    success({ enabled: false, filterToolResults: false }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/set_privacy_filter_config`, () =>
    success(true),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_grokbuild_desktop_status`, () =>
    success({
      supported: true,
      installed: false,
      installPath: null,
      version: null,
      dataDirExists: false,
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/grokbuild_desktop_account_live_state`, () =>
    success({
      running: false,
      signedIn: false,
      recognized: false,
      imported: false,
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_grok_desktop_usage_status`, () =>
    success({ available: false, enabled: false, blocked: false }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/codex_forces_multi_agent_v2`, () =>
    success(false),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_codex_session_compression`, () =>
    success(false),
  ),

  http.post(
    `${RUNTIME_ENDPOINT}/set_codex_session_compression`,
    async ({ request }) => {
      const { enabled } = await withJson<{ enabled: boolean }>(request);
      return success(enabled);
    },
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_codex_sessions_disk_usage`, () =>
    success(0),
  ),

  http.post(`${RUNTIME_ENDPOINT}/save_settings`, async ({ request }) => {
    const { settings } = await withJson<{ settings: Settings }>(request);
    // 同后端：启用名单、关掉的功能、初次选择都不经这个接口改
    const { managedApps, disabledFeatures, initialSetup } = getSettings();
    setSettings({ ...settings, managedApps, disabledFeatures, initialSetup });
    return success(true);
  }),
  http.post(`${RUNTIME_ENDPOINT}/set_app_managed`, async ({ request }) => {
    const { app, managed } = await withJson<{ app: AppId; managed: boolean }>(
      request,
    );
    const current = getSettings().managedApps ?? [...APP_IDS];
    const changed = current.includes(app) !== managed;
    if (changed) {
      setSettings({
        managedApps: APP_IDS.filter((id) =>
          id === app ? managed : current.includes(id),
        ),
      });
    }
    return success({ changed, exitedRouteMode: false });
  }),
  http.post(`${RUNTIME_ENDPOINT}/set_feature_enabled`, async ({ request }) => {
    const { feature, enabled } = await withJson<{
      feature: FeatureId;
      enabled: boolean;
    }>(request);
    const changed = isFeatureSwitchedOn(getSettings(), feature) !== enabled;
    setSettings({
      disabledFeatures: disabledFeaturesAfter(getSettings(), feature, enabled),
    });
    return success(changed);
  }),
  http.post(`${RUNTIME_ENDPOINT}/get_apps_in_use`, () => success([])),
  http.post(`${RUNTIME_ENDPOINT}/complete_initial_setup`, () =>
    success("useSwitches"),
  ),

  http.post(
    `${RUNTIME_ENDPOINT}/set_app_config_dir_override`,
    async ({ request }) => {
      const { path } = await withJson<{ path: string | null }>(request);
      setAppConfigDirOverrideState(path ?? null);
      return success(true);
    },
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_app_config_dir_override`, () =>
    success(getAppConfigDirOverride()),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_app_config_dir`, () =>
    success(getResolvedAppConfigDir()),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_default_app_config_dir`, () =>
    success("/default/app"),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_config_dir`, async ({ request }) => {
    const { app } = await withJson<{ app: AppId }>(request);
    if (app === "claude") return success("/default/claude");
    if (app === "codex") return success("/default/codex");
    if (app === "gemini") return success("/default/gemini");
    return success("/default/opencode");
  }),

  http.post(
    `${RUNTIME_ENDPOINT}/get_default_config_dir`,
    async ({ request }) => {
      const { app } = await withJson<{ app: AppId }>(request);
      if (app === "claude") return success("/default/claude");
      if (app === "codex") return success("/default/codex");
      if (app === "gemini") return success("/default/gemini");
      return success("/default/opencode");
    },
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_opencode_live_provider_ids`, () =>
    success(getLiveProviderIds("opencode")),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_opencode_default_model`, () =>
    success(null),
  ),

  http.post(`${RUNTIME_ENDPOINT}/set_opencode_default_model`, () =>
    success(null),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_openclaw_live_provider_ids`, () =>
    success(getLiveProviderIds("openclaw")),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_hermes_live_provider_ids`, () =>
    success(getLiveProviderIds("hermes")),
  ),

  // 编辑 Pi / omp 的卡时要看它还在不在实际配置里，默认都不在
  ...["pi", "omp"].map((app) =>
    http.post(`${RUNTIME_ENDPOINT}/get_${app}_current_state`, () =>
      success({ enabledProviderIds: [], defaultProviderId: null }),
    ),
  ),
  // Step Code：默认没有启用任何供应商、没有登录
  http.post(`${RUNTIME_ENDPOINT}/get_stepcode_current_state`, () =>
    success({
      enabledProviderIds: [],
      defaultProviderId: null,
      defaultModel: null,
      nativeAuthProviderIds: [],
      reservedDefaultModelIds: [],
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/set_stepcode_default_model`, () =>
    success(true),
  ),
  http.post(`${RUNTIME_ENDPOINT}/stepcode_account_live`, () =>
    success({ status: "missing", accountId: null, login: null, profile: null }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/stepcode_account_quota`, () =>
    success({
      tool: "stepcode",
      credentialStatus: "valid",
      credentialMessage: null,
      success: true,
      tiers: [],
      extraUsage: null,
      error: null,
      queriedAt: Date.now(),
    }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_unreadable_providers`, () => success([])),
  http.post(`${RUNTIME_ENDPOINT}/get_unreadable_mcp_servers`, () =>
    success([]),
  ),
  http.post(`${RUNTIME_ENDPOINT}/scan_unmanaged_mcp_servers`, () =>
    success({ servers: [], failedApps: [] }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/workbuddy_model_owners`, () =>
    success(getWorkBuddyModelOwners()),
  ),
  // 授权中心的 CodeBuddy 分区一打开就读服务端的登录状态：默认没装 / 没登录
  http.post(`${RUNTIME_ENDPOINT}/codebuddy_account_live`, () =>
    success({
      state: "none",
      account_id: null,
      label: null,
      domain: null,
    }),
  ),
  // 授权中心的 Qoder 分区一打开就读账号状态：默认装了、没登录
  http.post(`${RUNTIME_ENDPOINT}/get_qoder_auth_status`, () =>
    success({ installed: true, loggedIn: false }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_qoder_config_status`, () =>
    success({ exists: false, path: "/home/mock/.qoder", edition: "global" }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_workbuddy_config_status`, () =>
    success({ exists: false, path: "/home/mock/.workbuddy" }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_zcode_config_status`, () =>
    success({
      exists: false,
      path: "/home/mock/.zcode/v2/provider_config.json",
    }),
  ),
  // 安装概览（应用排序会读）：默认没有查到任何安装
  http.post(`${RUNTIME_ENDPOINT}/list_tool_installations`, () => success([])),

  // Sync current providers live (no-op success)
  http.post(`${RUNTIME_ENDPOINT}/sync_current_providers_live`, () =>
    success({ success: true }),
  ),

  // 默认未配置全局代理：供应商代理字段可编辑
  http.post(`${RUNTIME_ENDPOINT}/get_global_proxy_url`, () => success(null)),
  // Proxy status (for SettingsPage / ProxyPanel hooks)
  http.post(`${RUNTIME_ENDPOINT}/get_proxy_status`, () =>
    success({
      running: false,
      address: "127.0.0.1",
      port: 0,
      active_connections: 0,
      total_requests: 0,
      success_requests: 0,
      failed_requests: 0,
      success_rate: 0,
      uptime_seconds: 0,
      current_provider: null,
      current_provider_id: null,
      last_request_at: null,
      last_error: null,
      failover_count: 0,
      active_targets: [],
    }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_proxy_takeover_status`, () =>
    success({
      claude: false,
      codex: false,
      gemini: false,
    }),
  ),

  http.post(`${RUNTIME_ENDPOINT}/is_live_takeover_active`, () =>
    success(false),
  ),

  // Failover / circuit breaker defaults
  http.post(`${RUNTIME_ENDPOINT}/get_failover_queue`, () => success([])),
  http.post(`${RUNTIME_ENDPOINT}/get_available_providers_for_failover`, () =>
    success([]),
  ),
  http.post(`${RUNTIME_ENDPOINT}/add_to_failover_queue`, () => success(true)),
  http.post(`${RUNTIME_ENDPOINT}/remove_from_failover_queue`, () =>
    success(true),
  ),

  http.post(`${RUNTIME_ENDPOINT}/get_circuit_breaker_config`, () =>
    success({
      failureThreshold: 3,
      successThreshold: 2,
      timeoutSeconds: 60,
      errorRateThreshold: 50,
      minRequests: 5,
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/update_circuit_breaker_config`, () =>
    success(true),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_provider_health`, () =>
    success({
      provider_id: "mock-provider",
      app_type: "claude",
      is_healthy: true,
      consecutive_failures: 0,
      last_success_at: null,
      last_failure_at: null,
      last_error: null,
      updated_at: new Date().toISOString(),
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/reset_circuit_breaker`, () => success(true)),
  http.post(`${RUNTIME_ENDPOINT}/get_custom_icons`, () =>
    success(listCustomIcons()),
  ),
  http.post(`${RUNTIME_ENDPOINT}/add_custom_icon`, async ({ request }) => {
    const { name, data } = await withJson<{ name: string; data: string }>(
      request,
    );
    return success(addCustomIcon(name, data));
  }),
  http.post(`${RUNTIME_ENDPOINT}/rename_custom_icon`, async ({ request }) => {
    const { id, name } = await withJson<{ id: string; name: string }>(request);
    return success(renameCustomIcon(id, name));
  }),
  http.post(`${RUNTIME_ENDPOINT}/delete_custom_icon`, async ({ request }) => {
    const { id } = await withJson<{ id: string }>(request);
    deleteCustomIcon(id);
    return success(null);
  }),

  // 设置页、供应商表单与卡片、授权中心、用量与会话页挂载时会读的接口。取值是全新安装、
  // 什么都没登录 / 配置时 Web 服务端的返回（见各条注释）；要测别的状态或报错就在用例里 server.use 覆盖。
  // 托管账号（auth::ManagedAuthStatus）：没有任何账号
  http.post(`${RUNTIME_ENDPOINT}/auth_get_status`, async ({ request }) => {
    const { authProvider } = await withJson<{ authProvider: string }>(request);
    return success({
      provider: authProvider,
      authenticated: false,
      default_account_id: null,
      migration_error: null,
      accounts: [],
    });
  }),
  // 用量汇总（usage_stats::UsageSummary）：没有请求记录时各项为 0，花费按 6 位小数格式化
  ...["get_usage_summary", "get_session_usage_summary"].map((command) =>
    http.post(`${RUNTIME_ENDPOINT}/${command}`, () =>
      success({
        totalRequests: 0,
        totalCost: "0.000000",
        totalInputTokens: 0,
        totalOutputTokens: 0,
        totalCacheCreationTokens: 0,
        totalCacheReadTokens: 0,
        successRate: 0,
        realTotalTokens: 0,
        cacheHitRate: 0,
      }),
    ),
  ),
  // proxy_config 列默认 auto_failover_enabled = 0
  http.post(`${RUNTIME_ENDPOINT}/get_auto_failover_enabled`, () =>
    success(false),
  ),
  http.post(
    `${RUNTIME_ENDPOINT}/get_proxy_config_for_app`,
    async ({ request }) => {
      const { appType } = await withJson<{ appType: string }>(request);
      // 初始化时 Claude 一行单独写值，其余应用用 proxy_config 列默认
      // （database/schema.rs、dao/proxy.rs 的 init_proxy_config_rows）
      const claude = appType === "claude";
      return success({
        appType,
        enabled: false,
        autoFailoverEnabled: false,
        maxRetries: claude ? 6 : 3,
        streamingFirstByteTimeout: claude ? 90 : 60,
        streamingIdleTimeout: claude ? 180 : 120,
        nonStreamingTimeout: 600,
        circuitFailureThreshold: claude ? 8 : 4,
        circuitSuccessThreshold: claude ? 3 : 2,
        circuitTimeoutSeconds: claude ? 90 : 60,
        circuitErrorRateThreshold: claude ? 0.7 : 0.6,
        circuitMinRequests: claude ? 15 : 10,
      });
    },
  ),
  // 客户端地址没设时服务端返回空串
  http.post(`${RUNTIME_ENDPOINT}/get_proxy_client_host`, () => success("")),
  // 全局出站代理没配置：null（直连）
  http.post(`${RUNTIME_ENDPOINT}/get_global_proxy_url`, () => success(null)),
  // 整流器 / 优化器（proxy/types.rs 的 Default）
  http.post(`${RUNTIME_ENDPOINT}/get_rectifier_config`, () =>
    success({
      enabled: true,
      requestThinkingSignature: true,
      requestThinkingBudget: true,
      requestMediaFallback: true,
      requestMediaHeuristic: true,
    }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_optimizer_config`, () =>
    success({
      enabled: false,
      thinkingOptimizer: true,
      cacheInjection: true,
      cacheTtl: "1h",
    }),
  ),
  // 写 / 清 ~/.claude.json 的跳过引导标记：成功
  http.post(`${RUNTIME_ENDPOINT}/apply_claude_onboarding_skip`, () =>
    success(true),
  ),
  http.post(`${RUNTIME_ENDPOINT}/clear_claude_onboarding_skip`, () =>
    success(true),
  ),
  // Hermes config.yaml 里没有 model 段：null
  http.post(`${RUNTIME_ENDPOINT}/get_hermes_model_config`, () => success(null)),
  // Antigravity 官方账号要服务端有系统钥匙串；Docker / 没有 D-Bus 的 Linux 上是 false
  http.post(`${RUNTIME_ENDPOINT}/agy_account_supported`, () => success(false)),
  // 「打开 Antigravity」：服务端启动桌面端成功（不重置这次登录）
  http.post(`${RUNTIME_ENDPOINT}/agy_account_open_desktop`, () =>
    success(null),
  ),
  // 「收录当前账号」：agy 现在登着、还没收录的号收进来
  http.post(`${RUNTIME_ENDPOINT}/agy_account_import_current`, () =>
    success({
      id: "agy-current",
      provider: "agy_oauth",
      login: "current@example.com",
      avatar_url: null,
      authenticated_at: 0,
      is_default: true,
      github_domain: "google.com",
      reauth_required: false,
      requires_reauth: false,
    }),
  ),
  // 服务端这台机器上没装 WorkBuddy / ZCode 桌面应用本体
  http.post(`${RUNTIME_ENDPOINT}/is_desktop_app_installed`, () =>
    success(false),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_official_workbuddy_installation`, () =>
    success(null),
  ),
  // 服务端这台机器上没装 Antigravity 桌面端
  http.post(`${RUNTIME_ENDPOINT}/get_agy_desktop_status`, () =>
    success({
      supported: true,
      installed: false,
      version: null,
      installPath: null,
    }),
  ),
  // 服务端这台机器上没装 DeepSeek Harness 桌面端
  http.post(`${RUNTIME_ENDPOINT}/get_dsh_desktop_status`, () =>
    success({
      supported: true,
      installed: false,
      version: null,
      installPath: null,
    }),
  ),
  // 服务端这台机器上没装 OpenCode 桌面端
  http.post(`${RUNTIME_ENDPOINT}/get_opencode_desktop_status`, () =>
    success({
      supported: true,
      installed: false,
      version: null,
      installPath: null,
    }),
  ),
  // 默认当作远程访问：不提供一键重启桌面版
  http.post(`${RUNTIME_ENDPOINT}/get_desktop_app_status`, () =>
    success({ supported: false, installed: false, running: false }),
  ),
  // 不是 macOS，或没装官方 Claude Desktop
  http.post(
    `${RUNTIME_ENDPOINT}/get_official_claude_desktop_installation`,
    () => success(null),
  ),
  // 服务端是 Linux
  http.post(`${RUNTIME_ENDPOINT}/get_tool_host_platform`, () =>
    success({ os: "linux", arch: "x86_64" }),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_tool_installation_reports`, () =>
    success([]),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_tool_installation_updates`, () =>
    success([]),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_install_manager_availability`, () =>
    success({}),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_preferred_tool_installation`, () =>
    success({
      supported: false,
      bundled_available: false,
      path: null,
      disabled_paths: [],
      disabled_real_paths: [],
      selected_path: null,
      selected_real_path: null,
      selection: "automatic",
    }),
  ),
  // 服务端这台机器上没有开着网关的 Antigravity 系统级配置
  http.post(`${RUNTIME_ENDPOINT}/get_agy_admin_gateway_path`, () =>
    success(null),
  ),
  // 服务端这台机器上的 WorkBuddy 没运行、没登录
  http.post(`${RUNTIME_ENDPOINT}/workbuddy_account_live_state`, () =>
    success({
      edition: "cn",
      installed: true,
      running: false,
      signedIn: false,
      recognized: false,
      imported: false,
    }),
  ),
  // 账号不是 WorkBuddy 当前登着的号，也没有缓存（Web 后端先判断是否当前号，再判断是否在运行）
  http.post(`${RUNTIME_ENDPOINT}/workbuddy_account_quota`, () =>
    success({
      snapshot: null,
      current: false,
      unavailable: "not_current",
      error: null,
    }),
  ),
  // Linux 服务端（claude_desktop_config::get_status）：支持，但没装、没接入
  http.post(`${RUNTIME_ENDPOINT}/get_claude_desktop_status`, () =>
    success({
      supported: true,
      installed: false,
      configured: false,
      appliedId: null,
      profilePath:
        "/home/mock/.config/Claude-3p/configLibrary/00000000-0000-4000-8000-000000157210.json",
      configLibraryPath: "/home/mock/.config/Claude-3p/configLibrary",
      mode: null,
      expectedBaseUrl: null,
      actualBaseUrl: null,
      proxyRunning: false,
      staleRawModels: false,
      missingRouteMappings: false,
      gatewayTokenConfigured: false,
    }),
  ),
];
