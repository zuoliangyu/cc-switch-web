import { http, HttpResponse } from "msw";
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
  updateSortOrder,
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
  http.post(`${RUNTIME_ENDPOINT}/get_session_usage_last_sync`, () =>
    success(null),
  ),
  http.post(`${RUNTIME_ENDPOINT}/claude_account_submit_paste`, () =>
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
    return success(true);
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
    return success(true);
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
    return success(true);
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
    return success(true);
  }),
  http.post(`${RUNTIME_ENDPOINT}/fetch_models_dev`, () =>
    HttpResponse.json({}),
  ),
  http.post(`${RUNTIME_ENDPOINT}/get_providers`, async ({ request }) => {
    const { app } = await withJson<{ app: AppId }>(request);
    return success(getProviders(app));
  }),

  http.post(`${RUNTIME_ENDPOINT}/get_current_provider`, async ({ request }) => {
    const { app } = await withJson<{ app: AppId }>(request);
    return success(getCurrentProviderId(app));
  }),

  http.post(
    `${RUNTIME_ENDPOINT}/update_providers_sort_order`,
    async ({ request }) => {
      const { updates = [], app } = await withJson<{
        updates: { id: string; sortIndex: number }[];
        app: AppId;
      }>(request);
      updateSortOrder(app, updates);
      return success(true);
    },
  ),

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
    return success(true);
  }),

  http.post(`${RUNTIME_ENDPOINT}/update_provider`, async ({ request }) => {
    const { provider, app } = await withJson<{
      provider: Provider;
      app: AppId;
    }>(request);
    updateProvider(app, provider);
    return success(true);
  }),

  http.post(`${RUNTIME_ENDPOINT}/delete_provider`, async ({ request }) => {
    const { id, app } = await withJson<{ id: string; app: AppId }>(request);
    deleteProvider(app, id);
    return success(true);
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
    setSettings(settings);
    return success(true);
  }),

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

  http.post(`${RUNTIME_ENDPOINT}/get_unreadable_providers`, () => success([])),
  http.post(`${RUNTIME_ENDPOINT}/get_unreadable_mcp_servers`, () =>
    success([]),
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

  http.post(`${RUNTIME_ENDPOINT}/get_workbuddy_config_status`, () =>
    success({ exists: false, path: "/home/mock/.workbuddy" }),
  ),

  // Sync current providers live (no-op success)
  http.post(`${RUNTIME_ENDPOINT}/sync_current_providers_live`, () =>
    success({ success: true }),
  ),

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
];
