import { invoke } from "@/lib/runtime/client/core";
import type {
  Provider,
  UniversalProvider,
  UniversalProvidersMap,
  UnreadableEntry,
} from "@/types";
import type { AppId } from "./types";
import type { WorkBuddyEdition } from "@/config/workbuddy";
import type { RouteSwitchResult } from "@/types/proxy";

export interface ProviderEditorSave {
  base: Record<string, unknown>;
  onConflict: "refuse" | "keepMine" | "keepTheirs";
}
export interface ProviderEditorView {
  settings: Record<string, unknown>;
  inactive: { path: string[]; value: unknown }[];
}

/**
 * Codex 切换让新会话换了组（openai ↔ custom），统一会话历史又关着：
 * 新版 Codex 只能继续当前组的会话，切换前那组从此只读。
 */
export interface CodexHistorySplitHint {
  /** 切换前新会话记的 provider id（"openai" 或 "custom"） */
  previousBucket: string;
  currentBucket: string;
  /** 记在切换前那组、现在只能查看的会话数 */
  lockedThreads: number;
}

export interface SwitchResult {
  warnings: string[];
  /** 这次选的是本地路由的目标时才有 */
  route?: RouteSwitchResult;
  codexHistorySplit?: CodexHistorySplitHint;
}

/** 新增、编辑、删除供应商的结果 */
export interface ProviderMutationResult {
  /** 这次保存改写了客户端自己的配置：只在启动时读配置的客户端要重启 */
  clientConfigChanged: boolean;
}

export interface OpenTerminalOptions {
  cwd?: string;
  /** 只给这一次启动加跳过权限确认的参数 */
  skipPermissions?: boolean;
  /** 接在生成的参数后面的附加参数 */
  extraArgs?: string;
  /** Antigravity 官方卡：本次启动用 agy 当前的登录，不切到卡上绑定的账号 */
  agyUseCurrentLogin?: boolean;
}

export const providersApi = {
  async getCodexEditorView(
    settings: Record<string, unknown>,
    providerId?: string,
    category?: string,
  ): Promise<ProviderEditorView> {
    return invoke("get_codex_editor_view", { settings, providerId, category });
  },
  async getGrokEditorView(
    settings: Record<string, unknown>,
    providerId?: string,
    category?: string,
  ): Promise<ProviderEditorView> {
    return invoke("get_grok_editor_view", { settings, providerId, category });
  },
  async getGeminiEditorView(
    settings: Record<string, unknown>,
    providerId?: string,
    category?: string,
  ): Promise<ProviderEditorView> {
    return invoke("get_gemini_editor_view", { settings, providerId, category });
  },
  /** Antigravity：投影后的 `~/.gemini/config/config.json` 放在 `settings.liveConfig` */
  async getAgyEditorView(
    settings: Record<string, unknown>,
    providerId?: string,
    category?: string,
  ): Promise<ProviderEditorView> {
    return invoke("get_agy_editor_view", { settings, providerId, category });
  },
  async getClaudeEditorView(
    settings: Record<string, unknown>,
  ): Promise<ProviderEditorView> {
    return invoke("get_claude_editor_view", { settings });
  },
  async getAll(appId: AppId): Promise<Record<string, Provider>> {
    return await invoke("get_providers", { app: appId });
  },

  async getCurrent(appId: AppId): Promise<string> {
    return await invoke("get_current_provider", { app: appId });
  },

  async add(
    provider: Provider,
    appId: AppId,
    addToLive?: boolean,
    editorSave?: ProviderEditorSave,
  ): Promise<ProviderMutationResult> {
    if (appId === "codex" && editorSave)
      return invoke("save_codex_editor", {
        provider,
        editor: editorSave,
        add: true,
      });
    if (appId === "grokbuild" && editorSave)
      return invoke("save_grok_editor", {
        provider,
        editor: editorSave,
        add: true,
      });
    if (appId === "gemini" && editorSave)
      return invoke("save_gemini_editor", {
        provider,
        editor: editorSave,
        add: true,
      });
    if (appId === "claude" && editorSave)
      return invoke("save_claude_editor", {
        provider,
        editor: editorSave,
        add: true,
      });
    if (appId === "agy" && editorSave)
      return invoke("save_agy_editor", {
        provider,
        editor: editorSave,
        add: true,
      });
    return await invoke("add_provider", { provider, app: appId, addToLive });
  },

  /**
   * 只保存供应商行、不切换（切换式应用）。`add` 在还没有当前供应商时会让新的这家直接生效，
   * 深链接导入时用户关掉了「导入后立即切换」就走这里。
   */
  async addWithoutSwitching(
    provider: Provider,
    appId: AppId,
  ): Promise<ProviderMutationResult> {
    return await invoke("add_provider_without_switching", {
      provider,
      app: appId,
    });
  },

  async update(
    provider: Provider,
    appId: AppId,
    originalId?: string,
    editorSave?: ProviderEditorSave,
  ): Promise<ProviderMutationResult> {
    if (appId === "codex" && editorSave)
      return invoke("save_codex_editor", {
        provider,
        editor: editorSave,
        add: false,
      });
    if (appId === "grokbuild" && editorSave)
      return invoke("save_grok_editor", {
        provider,
        editor: editorSave,
        add: false,
      });
    if (appId === "gemini" && editorSave)
      return invoke("save_gemini_editor", {
        provider,
        editor: editorSave,
        add: false,
      });
    if (appId === "claude" && editorSave)
      return invoke("save_claude_editor", {
        provider,
        editor: editorSave,
        add: false,
      });
    if (appId === "agy" && editorSave)
      return invoke("save_agy_editor", {
        provider,
        editor: editorSave,
        add: false,
      });
    // Step Code：打开编辑器后 models.json 里这一家被改过就拒绝覆盖
    if (appId === "stepcode" && editorSave)
      return invoke("save_stepcode_editor", {
        provider,
        editor: editorSave,
        add: false,
      });
    return await invoke("update_provider", {
      provider,
      app: appId,
      originalId,
    });
  },

  async delete(id: string, appId: AppId): Promise<ProviderMutationResult> {
    return await invoke("delete_provider", { id, app: appId });
  },

  /** 库里读不出来的供应商：不在 getAll 里，只能删除 */
  async getUnreadable(appId: AppId): Promise<UnreadableEntry[]> {
    return await invoke("get_unreadable_providers", { app: appId });
  },

  /** Kimi「添加」：把卡片写进 config.toml，但不改默认模型（「切换」才改） */
  async addToLiveConfig(id: string, appId: AppId): Promise<boolean> {
    return await invoke("add_provider_to_live_config", { id, app: appId });
  },

  /**
   * Remove provider from live config only (for additive mode apps like OpenCode)
   * Does NOT delete from database - provider remains in the list
   */
  async removeFromLiveConfig(id: string, appId: AppId): Promise<boolean> {
    return await invoke("remove_provider_from_live_config", { id, app: appId });
  },

  async switch(id: string, appId: AppId): Promise<SwitchResult> {
    return await invoke("switch_provider", { id, app: appId });
  },

  /** 把正在用的 Grok Build 卡再同步一次到桌面端，返回有没有同步上 */
  async retryGrokDesktopSync(): Promise<boolean> {
    return await invoke("retry_grok_desktop_sync");
  },

  async openTerminal(
    providerId: string,
    appId: AppId,
    options?: OpenTerminalOptions,
  ): Promise<boolean> {
    const { cwd, skipPermissions, extraArgs, agyUseCurrentLogin } =
      options ?? {};
    return await invoke("open_provider_terminal", {
      providerId,
      app: appId,
      cwd,
      skipPermissions,
      extraArgs,
      agyUseCurrentLogin,
    });
  },

  async importDefault(appId: AppId): Promise<boolean> {
    return await invoke("import_default_config", { app: appId });
  },

  /**
   * 从 OpenCode live 配置导入供应商到数据库
   * OpenCode 特有功能：由于累加模式，用户可能已在 opencode.json 中配置供应商
   */
  async importOpenCodeFromLive(): Promise<number> {
    return await invoke("import_opencode_providers_from_live");
  },

  /**
   * 获取 OpenCode live 配置中的供应商 ID 列表
   * 用于前端判断供应商是否已添加到 opencode.json
   */
  async getOpenCodeLiveProviderIds(): Promise<string[]> {
    return await invoke("get_opencode_live_provider_ids");
  },

  /**
   * 从 ZCode live 配置导入供应商到数据库
   */
  async importZCodeFromLive(): Promise<number> {
    return await invoke("import_zcode_providers_from_live");
  },

  /**
   * 获取 ZCode live 配置中的供应商 ID 列表
   */
  async getZCodeLiveProviderIds(): Promise<string[]> {
    return await invoke("get_zcode_live_provider_ids");
  },

  /** OpenCode 顶层 model（`<provider>/<model>`），没写时为 null */
  async getOpenCodeDefaultModel(): Promise<string | null> {
    return await invoke("get_opencode_default_model");
  },

  async setOpenCodeDefaultModel(model: string): Promise<void> {
    await invoke("set_opencode_default_model", { model });
  },

  /**
   * 获取 OpenClaw live 配置中的供应商 ID 列表
   * 用于前端判断供应商是否已添加到 openclaw.json
   */
  async getOpenClawLiveProviderIds(): Promise<string[]> {
    return await invoke("get_openclaw_live_provider_ids");
  },

  /**
   * 从 OpenClaw live 配置导入供应商到数据库
   * OpenClaw 特有功能：由于累加模式，用户可能已在 openclaw.json 中配置供应商
   */
  async importOpenClawFromLive(): Promise<number> {
    return await invoke("import_openclaw_providers_from_live");
  },

  async getPiLiveProviderIds(): Promise<string[]> {
    return await invoke("get_pi_live_provider_ids");
  },

  async importPiFromLive(): Promise<number> {
    return await invoke("import_pi_providers_from_live");
  },

  async importOmpFromLive(): Promise<number> {
    return await invoke("import_omp_providers_from_live");
  },

  async importStepcodeFromLive(): Promise<number> {
    return await invoke("import_stepcode_providers_from_live");
  },

  /**
   * 获取 Hermes live 配置中的供应商 ID 列表
   */
  async getHermesLiveProviderIds(): Promise<string[]> {
    return await invoke("get_hermes_live_provider_ids");
  },

  /**
   * WorkBuddy models.json 里已有的模型 id 及归属。WorkBuddy 里一个模型 id 只能属于一张卡
   * （id 既是唯一键又是发给上游的模型名），表单据此跳过或标出被占用的 id。
   */
  async getWorkBuddyModelOwners(): Promise<WorkBuddyModelOwner[]> {
    return await invoke("workbuddy_model_owners");
  },

  /** 「应用」页 WorkBuddy 行：服务端这台机器上有没有这个版本的数据（不传就是当前选中的）。 */
  async getWorkBuddyConfigStatus(
    edition?: WorkBuddyEdition,
  ): Promise<{ exists: boolean; path: string }> {
    return await invoke("get_workbuddy_config_status", {
      edition: edition ?? null,
    });
  },

  /** 应用页 ZCode 行：服务端上有没有 `~/.zcode/v2/provider_config.json`（上游 `get_config_status("zcode")`） */
  async getZCodeConfigStatus(): Promise<{ exists: boolean; path: string }> {
    return await invoke("get_zcode_config_status");
  },

  /** 「应用」页 CodeBuddy 行的接入状态：服务端这台机器上有没有 CodeBuddy 的 models.json / settings.json。 */
  async getCodebuddyConfigStatus(): Promise<{ exists: boolean; path: string }> {
    return await invoke("get_codebuddy_config_status");
  },

  /**
   * 「应用」页 Qoder 行的接入状态（Web 专有）：服务端这台机器上，设置里选的那个版本的数据目录
   * 下有没有 settings.json。
   */
  async getQoderConfigStatus(): Promise<{
    exists: boolean;
    path: string;
    edition: "global" | "cn";
  }> {
    return await invoke("get_qoder_config_status");
  },
};

/** WorkBuddy models.json 里的一个模型 id 及归属（CC Switch 供应商 id；null 是用户自己加的）。 */
export interface WorkBuddyModelOwner {
  id: string;
  owner: string | null;
}

// ============================================================================
// 统一供应商（Universal Provider）API
// ============================================================================

export const universalProvidersApi = {
  /**
   * 获取所有统一供应商
   */
  async getAll(): Promise<UniversalProvidersMap> {
    return await invoke("get_universal_providers");
  },

  /**
   * 添加或更新统一供应商
   */
  async upsert(provider: UniversalProvider): Promise<boolean> {
    return await invoke("upsert_universal_provider", { provider });
  },

  /**
   * 删除统一供应商
   */
  async delete(id: string): Promise<boolean> {
    return await invoke("delete_universal_provider", { id });
  },

  /**
   * 手动同步统一供应商到各应用
   */
  async sync(id: string): Promise<boolean> {
    return await invoke("sync_universal_provider", { id });
  },
};
