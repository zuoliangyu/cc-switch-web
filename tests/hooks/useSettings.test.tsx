import { renderHook, act } from "@testing-library/react";
import { describe, it, expect, beforeEach, vi } from "vitest";
import { useSettings } from "@/hooks/useSettings";
import type { Settings } from "@/types";

const mutateAsyncMock = vi.fn();
const useSettingsQueryMock = vi.fn();
const setAppConfigDirOverrideMock = vi.fn();
const syncCurrentProvidersLiveMock = vi.fn();
const invalidateQueriesMock = vi.fn();
const setAutoLaunchMock = vi.fn();
const applyClaudeOnboardingSkipMock = vi.fn();
const clearClaudeOnboardingSkipMock = vi.fn();
const toastErrorMock = vi.fn();
const toastSuccessMock = vi.fn();

let settingsFormMock: any;
let directorySettingsMock: any;
let metadataMock: any;
let serverSettings: Settings;

vi.mock("sonner", () => ({
  toast: {
    error: (...args: unknown[]) => toastErrorMock(...args),
    success: (...args: unknown[]) => toastSuccessMock(...args),
  },
}));

vi.mock("@/hooks/useSettingsForm", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useSettingsForm")>()),
  useSettingsForm: () => settingsFormMock,
}));

vi.mock("@/hooks/useDirectorySettings", () => ({
  useDirectorySettings: () => directorySettingsMock,
}));

vi.mock("@/hooks/useSettingsMetadata", () => ({
  useSettingsMetadata: () => metadataMock,
}));

vi.mock("@/lib/query", () => ({
  useSettingsQuery: (...args: unknown[]) => useSettingsQueryMock(...args),
  useSaveSettingsMutation: () => ({
    mutateAsync: mutateAsyncMock,
    isPending: false,
  }),
}));

vi.mock("@tanstack/react-query", async () => {
  const actual = await vi.importActual<typeof import("@tanstack/react-query")>(
    "@tanstack/react-query",
  );
  return {
    ...actual,
    useQueryClient: () => ({
      invalidateQueries: (...args: unknown[]) => invalidateQueriesMock(...args),
    }),
  };
});

vi.mock("@/lib/api", () => ({
  settingsApi: {
    setAppConfigDirOverride: (...args: unknown[]) =>
      setAppConfigDirOverrideMock(...args),
    syncCurrentProvidersLive: (...args: unknown[]) =>
      syncCurrentProvidersLiveMock(...args),
    setAutoLaunch: (...args: unknown[]) => setAutoLaunchMock(...args),
    applyClaudeOnboardingSkip: () => applyClaudeOnboardingSkipMock(),
    clearClaudeOnboardingSkip: () => clearClaudeOnboardingSkipMock(),
  },
}));

const createSettingsFormMock = (overrides: Record<string, unknown> = {}) => ({
  settings: {
    claudeConfigDir: "/claude",
    codexConfigDir: "/codex",
    language: "zh",
  },
  isLoading: false,
  initialLanguage: "zh",
  readPersistedLanguage: vi.fn(() => "zh"),
  updateSettings: vi.fn(),
  resetSettings: vi.fn(),
  syncLanguage: vi.fn(),
  ...overrides,
});

const createDirectorySettingsMock = (
  overrides: Record<string, unknown> = {},
) => ({
  appConfigDir: undefined,
  resolvedDirs: {
    appConfig: "/home/mock/.cc-switch",
    claude: "/default/claude",
    codex: "/default/codex",
  },
  isLoading: false,
  markAppConfigDirSaved: vi.fn(),
  initialAppConfigDir: undefined,
  updateDirectory: vi.fn(),
  updateAppConfigDir: vi.fn(),
  browseDirectory: vi.fn(),
  browseAppConfigDir: vi.fn(),
  resetDirectory: vi.fn(),
  resetAppConfigDir: vi.fn(),
  resetAllDirectories: vi.fn(),
  ...overrides,
});

const createMetadataMock = (overrides: Record<string, unknown> = {}) => ({
  requiresRestart: false,
  isLoading: false,
  acknowledgeRestart: vi.fn(),
  setRequiresRestart: vi.fn(),
  ...overrides,
});

describe("useSettings hook", () => {
  beforeEach(() => {
    mutateAsyncMock.mockReset();
    useSettingsQueryMock.mockReset();
    setAppConfigDirOverrideMock.mockReset();
    syncCurrentProvidersLiveMock.mockReset();
    setAutoLaunchMock.mockReset();
    applyClaudeOnboardingSkipMock.mockReset();
    clearClaudeOnboardingSkipMock.mockReset();
    toastErrorMock.mockReset();
    toastSuccessMock.mockReset();
    window.localStorage.clear();

    serverSettings = {
      claudeConfigDir: "/server/claude",
      codexConfigDir: "/server/codex",
      language: "zh",
    };

    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });

    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        language: "zh",
      },
    });
    directorySettingsMock = createDirectorySettingsMock();
    metadataMock = createMetadataMock();

    mutateAsyncMock.mockResolvedValue(true);
    setAppConfigDirOverrideMock.mockResolvedValue(true);
  });

  it("saves settings and flags restart when app config directory changes", async () => {
    serverSettings = {
      ...serverSettings,
      claudeConfigDir: "/server/claude",
      codexConfigDir: undefined,
      language: "en",
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });

    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        claudeConfigDir: "  /custom/claude  ",
        codexConfigDir: "   ",
        language: "en",
      },
      initialLanguage: "en",
    });

    directorySettingsMock = createDirectorySettingsMock({
      appConfigDir: "  /override/app  ",
      markAppConfigDirSaved: vi.fn(),
      initialAppConfigDir: "/previous/app",
    });

    const { result } = renderHook(() => useSettings());

    let saveResult: { requiresRestart: boolean } | null = null;
    await act(async () => {
      saveResult = await result.current.saveSettings();
    });

    expect(saveResult).toEqual({ requiresRestart: true });
    expect(mutateAsyncMock).toHaveBeenCalledTimes(1);
    const payload = mutateAsyncMock.mock.calls[0][0] as Settings;
    expect(payload.claudeConfigDir).toBe("/custom/claude");
    expect(payload.codexConfigDir).toBeUndefined();
    expect(payload.language).toBe("en");
    expect(setAppConfigDirOverrideMock).toHaveBeenCalledWith("/override/app");
    expect(metadataMock.setRequiresRestart).toHaveBeenCalledWith(true);
    expect(window.localStorage.getItem("language")).toBe("en");
    expect(toastErrorMock).not.toHaveBeenCalled();
    expect(syncCurrentProvidersLiveMock).toHaveBeenCalledTimes(1);
  });

  it("saves settings without restart when directory unchanged", async () => {
    serverSettings = {
      ...serverSettings,
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });

    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        language: "zh",
      },
      initialLanguage: "zh",
    });

    directorySettingsMock = createDirectorySettingsMock({
      appConfigDir: undefined,
      markAppConfigDirSaved: vi.fn(),
      initialAppConfigDir: undefined,
    });

    const { result } = renderHook(() => useSettings());

    let saveResult: { requiresRestart: boolean } | null = null;
    await act(async () => {
      saveResult = await result.current.saveSettings();
    });

    expect(saveResult).toEqual({ requiresRestart: false });
    expect(setAppConfigDirOverrideMock).toHaveBeenCalledWith(null);
    expect(metadataMock.setRequiresRestart).toHaveBeenCalledWith(false);
    expect(syncCurrentProvidersLiveMock).not.toHaveBeenCalled();
  });

  it("refreshes DeepSeek Harness data when its home directory changes", async () => {
    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        dshConfigDir: "  /wsl/dsh  ",
        language: "zh",
      },
    });
    invalidateQueriesMock.mockReset();

    const { result } = renderHook(() => useSettings());
    await act(async () => {
      await result.current.saveSettings();
    });

    const payload = mutateAsyncMock.mock.calls[0][0] as Settings;
    expect(payload.dshConfigDir).toBe("/wsl/dsh");
    const keys = invalidateQueriesMock.mock.calls.map(
      ([filters]) => (filters as { queryKey: unknown[] }).queryKey,
    );
    expect(keys).toEqual(
      expect.arrayContaining([
        ["providers", "dsh"],
        ["skills", "installed"],
        ["sessions"],
        ["dsh-account-status"],
      ]),
    );
    expect(syncCurrentProvidersLiveMock).not.toHaveBeenCalled();
  });

  it("resets form, language and directories using server data", () => {
    serverSettings = {
      ...serverSettings,
      claudeConfigDir: "  /server/claude  ",
      codexConfigDir: "   ",
      language: "zh",
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });

    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        language: "zh",
      },
      initialLanguage: "zh",
    });
    directorySettingsMock = createDirectorySettingsMock();

    const { result } = renderHook(() => useSettings());

    act(() => {
      result.current.resetSettings();
    });

    expect(settingsFormMock.resetSettings).toHaveBeenCalledWith(serverSettings);
    expect(settingsFormMock.syncLanguage).toHaveBeenCalledWith(
      settingsFormMock.initialLanguage,
    );
    expect(directorySettingsMock.resetAllDirectories).toHaveBeenCalledWith({
      claude: "/server/claude",
      codex: undefined,
      gemini: undefined,
      grokbuild: undefined,
      opencode: undefined,
      openclaw: undefined,
      hermes: undefined,
      pi: undefined,
      omp: undefined,
      dsh: undefined,
    });
    expect(metadataMock.setRequiresRestart).toHaveBeenCalledWith(false);
  });

  it.each([
    ["claudeConfigDir", 1],
    ["claudeDesktopConfigDir", 1],
    ["codexConfigDir", 1],
    ["geminiConfigDir", 1],
    ["grokConfigDir", 1],
    ["opencodeConfigDir", 1],
    ["openclawConfigDir", 1],
    ["hermesConfigDir", 1],
    ["piConfigDir", 0],
    ["mcodeConfigDir", 0],
    ["kimiConfigDir", 0],
    ["dshConfigDir", 0],
    ["agyConfigDir", 1],
    ["ompConfigDir", 0],
    ["copilotConfigDir", 0],
    ["workbuddyConfigDir", 0],
    ["workbuddyAiConfigDir", 0],
    ["codebuddyConfigDir", 0],
    ["zcodeConfigDir", 1],
    ["qoderConfigDir", 0],
    ["qoderCnConfigDir", 0],
    ["stepcodeConfigDir", 0],
  ] as const)(
    "saves a changed %s and projects providers %i time(s)",
    async (field, syncCalls) => {
      settingsFormMock = createSettingsFormMock({
        settings: { ...serverSettings, [field]: "  /custom/dir  " },
      });

      const { result } = renderHook(() => useSettings());

      await act(async () => {
        await result.current.saveSettings(undefined, { silent: true });
      });

      const payload = mutateAsyncMock.mock.calls[0][0] as Settings;
      expect(payload[field]).toBe("/custom/dir");
      expect(syncCurrentProvidersLiveMock).toHaveBeenCalledTimes(syncCalls);
    },
  );

  // 上游 #10319
  it("invalidates app-specific query caches when newly added directories change", async () => {
    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        claudeDesktopConfigDir: "/custom/desktop",
        mcodeConfigDir: "/custom/mcode",
        kimiConfigDir: "/custom/kimi",
        agyConfigDir: "/custom/agy",
        grokConfigDir: "/custom/grok",
        copilotConfigDir: "/custom/copilot",
        workbuddyConfigDir: "/custom/workbuddy",
        codebuddyConfigDir: "/custom/codebuddy",
        qoderConfigDir: "/custom/qoder",
      },
    });
    invalidateQueriesMock.mockReset();

    const { result } = renderHook(() => useSettings());
    await act(async () => {
      await result.current.saveSettings(undefined, { silent: true });
    });

    const keys = invalidateQueriesMock.mock.calls.map(
      ([filters]) => (filters as { queryKey: unknown[] }).queryKey,
    );
    expect(keys).toEqual(
      expect.arrayContaining([
        ["providers", "claude-desktop"],
        ["claude-desktop-status"],
        ["providers", "mcode"],
        ["plugins", "mcode", "installed"],
        ["providers", "kimi"],
        ["providers", "agy"],
        ["plugins", "agy", "installed"],
        ["agy-desktop-status"],
        ["agyAdminGatewayPath"],
        ["providers", "copilot"],
        ["copilot", "cli-signed-in-account"],
        ["providers", "workbuddy"],
        ["config-status", "workbuddy"],
        ["providers", "codebuddy"],
        ["config-status", "codebuddy"],
        ["providers", "qoder"],
        ["qoder"],
        ["config-status", "qoder"],
        ["skills", "installed"],
        ["sessions"],
      ]),
    );
  });

  it("invalidates Step Code caches when stepcodeConfigDir changes", async () => {
    serverSettings = { ...serverSettings, stepcodeConfigDir: "/old/stepcode" };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    settingsFormMock = createSettingsFormMock({
      settings: { ...serverSettings, stepcodeConfigDir: "/new/stepcode" },
    });

    const { result } = renderHook(() => useSettings());
    await act(async () => {
      await result.current.saveSettings(undefined, { silent: true });
    });

    const keys = invalidateQueriesMock.mock.calls.map(
      ([filters]) => (filters as { queryKey: unknown[] }).queryKey,
    );
    expect(keys).toEqual(
      expect.arrayContaining([
        ["managed-auth-status", "stepcode_oauth"],
        ["stepcodeAccountLive"],
        ["skills", "installed"],
        ["sessions"],
      ]),
    );
  });

  it.each(["workbuddyConfigDir", "workbuddyAiConfigDir"] as const)(
    "invalidates WorkBuddy caches when %s changes",
    async (field) => {
      settingsFormMock = createSettingsFormMock({
        settings: { ...serverSettings, [field]: "/custom/workbuddy" },
      });
      invalidateQueriesMock.mockReset();

      const { result } = renderHook(() => useSettings());
      await act(async () => {
        await result.current.saveSettings(undefined, { silent: true });
      });

      const keys = invalidateQueriesMock.mock.calls.map(
        ([filters]) => (filters as { queryKey: unknown[] }).queryKey,
      );
      expect(keys).toEqual(
        expect.arrayContaining([
          ["providers", "workbuddy"],
          ["workbuddy", "modelOwners"],
          ["config-status", "workbuddy"],
          ["managed-auth-status", "workbuddy_account"],
          ["workbuddy-account-live"],
          ["workbuddy-account-quota"],
          ["skills", "installed"],
          ["sessions"],
        ]),
      );
    },
  );

  it("invalidates Qoder caches when qoderCnConfigDir changes", async () => {
    settingsFormMock = createSettingsFormMock({
      settings: { ...serverSettings, qoderCnConfigDir: "/custom/qoder-cn" },
    });
    invalidateQueriesMock.mockReset();

    const { result } = renderHook(() => useSettings());
    await act(async () => {
      await result.current.saveSettings(undefined, { silent: true });
    });

    const payload = mutateAsyncMock.mock.calls[0][0] as Settings;
    expect(payload.qoderCnConfigDir).toBe("/custom/qoder-cn");
    const keys = invalidateQueriesMock.mock.calls.map(
      ([filters]) => (filters as { queryKey: unknown[] }).queryKey,
    );
    expect(keys).toEqual(
      expect.arrayContaining([
        ["providers", "qoder"],
        ["qoder"],
        ["skills", "installed"],
        ["sessions"],
      ]),
    );
  });

  it("refreshes Pi data when its directory changes", async () => {
    settingsFormMock = createSettingsFormMock({
      settings: { ...serverSettings, piConfigDir: "/custom/pi" },
    });
    invalidateQueriesMock.mockReset();

    const { result } = renderHook(() => useSettings());
    await act(async () => {
      await result.current.saveSettings(undefined, { silent: true });
    });

    const keys = invalidateQueriesMock.mock.calls.map(
      ([filters]) => (filters as { queryKey: unknown[] }).queryKey,
    );
    expect(keys).toEqual(expect.arrayContaining([["pi"], ["providers", "pi"]]));
  });

  it("returns null immediately when settings state is missing", async () => {
    settingsFormMock = createSettingsFormMock({
      settings: null,
    });

    const { result } = renderHook(() => useSettings());

    let resultValue: { requiresRestart: boolean } | null = null;
    await act(async () => {
      resultValue = await result.current.saveSettings();
    });

    expect(resultValue).toBeNull();
    expect(mutateAsyncMock).not.toHaveBeenCalled();
    expect(setAppConfigDirOverrideMock).not.toHaveBeenCalled();
  });

  it("throws when save mutation rejects and keeps restart flag untouched", async () => {
    settingsFormMock = createSettingsFormMock();
    directorySettingsMock = createDirectorySettingsMock({
      appConfigDir: "/override/app",
      markAppConfigDirSaved: vi.fn(),
      initialAppConfigDir: "/override/app",
    });
    const rejection = new Error("save failed");
    mutateAsyncMock.mockRejectedValueOnce(rejection);

    const { result } = renderHook(() => useSettings());

    await expect(
      act(async () => {
        await result.current.saveSettings();
      }),
    ).rejects.toThrow("save failed");

    expect(setAppConfigDirOverrideMock).not.toHaveBeenCalled();
    expect(metadataMock.setRequiresRestart).not.toHaveBeenCalledWith(true);
  });

  it("keeps directory drafts out of unrelated autosaves", async () => {
    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        claudeConfigDir: "/unsaved/claude",
        codexConfigDir: undefined,
        language: "zh",
      },
    });

    const { result } = renderHook(() => useSettings());

    await act(async () => {
      await result.current.autoSaveSettings({ skipClaudeOnboarding: true });
    });

    expect(mutateAsyncMock).toHaveBeenCalledTimes(1);
    const payload = mutateAsyncMock.mock.calls[0][0] as Record<string, unknown>;
    // 草稿只由显式「保存」写入，自动保存沿用已确认的目录
    expect(payload.claudeConfigDir).toBe("/server/claude");
    expect(payload.codexConfigDir).toBe("/server/codex");
    expect(payload.skipClaudeOnboarding).toBe(true);
  });

  it("autosaves a directory when the update names it explicitly", async () => {
    const { result } = renderHook(() => useSettings());

    await act(async () => {
      await result.current.autoSaveSettings({
        claudeConfigDir: "/explicit/claude",
      });
    });

    const payload = mutateAsyncMock.mock.calls[0][0] as Record<string, unknown>;
    expect(payload.claudeConfigDir).toBe("/explicit/claude");
    expect(payload.codexConfigDir).toBe("/server/codex");
  });

  it("accumulates same-frame autoSaveSettings calls without reverting earlier toggles", async () => {
    serverSettings = {
      ...serverSettings,
      launchOnStartup: false,
      showProfileSwitcher: true,
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        language: "zh",
      },
    });

    let resolveFirstSave!: () => void;
    mutateAsyncMock.mockImplementationOnce(
      () =>
        new Promise<boolean>((resolve) => {
          resolveFirstSave = () => resolve(true);
        }),
    );

    const { result } = renderHook(() => useSettings());

    await act(async () => {
      const first = result.current.autoSaveSettings({ launchOnStartup: true });
      const second = result.current.autoSaveSettings({
        showProfileSwitcher: false,
      });

      // 第一次保存还在途，第二次应排队等待，不会并发乱序写盘
      await Promise.resolve();
      expect(mutateAsyncMock).toHaveBeenCalledTimes(1);

      resolveFirstSave();
      await Promise.all([first, second]);
    });

    expect(mutateAsyncMock).toHaveBeenCalledTimes(2);
    const firstPayload = mutateAsyncMock.mock.calls[0][0] as Settings;
    const secondPayload = mutateAsyncMock.mock.calls[1][0] as Settings;
    expect(firstPayload.launchOnStartup).toBe(true);
    expect(firstPayload.showProfileSwitcher).toBe(true);
    expect(secondPayload.launchOnStartup).toBe(true);
    expect(secondPayload.showProfileSwitcher).toBe(false);
    // 开机自启只在第一次真正变化时调用，第二次不应按旧快照重复调用
    expect(setAutoLaunchMock).toHaveBeenCalledTimes(1);
    expect(setAutoLaunchMock).toHaveBeenCalledWith(true);
  });

  it("compares auto-launch and onboarding side effects against the latest auto-saved state", async () => {
    serverSettings = {
      ...serverSettings,
      launchOnStartup: false,
      skipClaudeOnboarding: false,
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        language: "zh",
      },
    });

    const { result } = renderHook(() => useSettings());

    await act(async () => {
      await Promise.all([
        result.current.autoSaveSettings({ launchOnStartup: true }),
        result.current.autoSaveSettings({ launchOnStartup: false }),
        result.current.autoSaveSettings({ skipClaudeOnboarding: true }),
        result.current.autoSaveSettings({ skipClaudeOnboarding: false }),
      ]);
    });

    expect(setAutoLaunchMock).toHaveBeenNthCalledWith(1, true);
    expect(setAutoLaunchMock).toHaveBeenNthCalledWith(2, false);
    expect(applyClaudeOnboardingSkipMock).toHaveBeenCalledTimes(1);
    expect(clearClaudeOnboardingSkipMock).toHaveBeenCalledTimes(1);
  });

  it("keeps the saved settings and reports once when only auto-launch fails", async () => {
    serverSettings = { ...serverSettings, launchOnStartup: false };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    settingsFormMock = createSettingsFormMock({
      settings: { ...serverSettings, language: "zh" },
    });
    setAutoLaunchMock.mockRejectedValueOnce(new Error("denied"));

    const { result } = renderHook(() => useSettings());
    let saved: unknown;
    await act(async () => {
      saved = await result.current.autoSaveSettings({ launchOnStartup: true });
    });

    // 设置已经写入：不能抛错让页面回滚，也不能报成「保存失败」
    expect(saved).toEqual({ requiresRestart: false });
    expect(toastErrorMock).toHaveBeenCalledTimes(1);
  });

  it("does not leak a failed queued auto-save into subsequent saves", async () => {
    serverSettings = {
      ...serverSettings,
      launchOnStartup: false,
      showProfileSwitcher: true,
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    settingsFormMock = createSettingsFormMock({
      settings: {
        ...serverSettings,
        language: "zh",
      },
    });

    mutateAsyncMock
      .mockRejectedValueOnce(new Error("disk full"))
      .mockResolvedValueOnce(true);

    const { result } = renderHook(() => useSettings());

    let firstError: unknown;
    await act(async () => {
      const first = result.current
        .autoSaveSettings({ launchOnStartup: true })
        .catch((error) => {
          firstError = error;
        });
      const second = result.current.autoSaveSettings({
        showProfileSwitcher: false,
      });
      await Promise.all([first, second]);
    });

    expect(firstError).toBeInstanceOf(Error);
    expect(mutateAsyncMock).toHaveBeenCalledTimes(2);
    const secondPayload = mutateAsyncMock.mock.calls[1][0] as Settings;
    expect(secondPayload.launchOnStartup).toBe(false);
    expect(secondPayload.showProfileSwitcher).toBe(false);
    expect(setAutoLaunchMock).not.toHaveBeenCalled();
  });

  it("does not save an optimistic value after a failed save crosses a render", async () => {
    serverSettings = {
      ...serverSettings,
      launchOnStartup: false,
      showProfileSwitcher: true,
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });

    let formSettings = { ...serverSettings, language: "zh" };
    settingsFormMock = createSettingsFormMock({
      settings: formSettings,
      updateSettings: (updates: Partial<typeof formSettings>) => {
        formSettings = { ...formSettings, ...updates };
        settingsFormMock.settings = formSettings;
      },
    });

    let rejectFirstSave!: (error: Error) => void;
    mutateAsyncMock.mockImplementationOnce(
      () =>
        new Promise<boolean>((_resolve, reject) => {
          rejectFirstSave = reject;
        }),
    );

    const { result, rerender } = renderHook(() => useSettings());
    let firstSave!: Promise<unknown>;
    act(() => {
      result.current.updateSettings({ launchOnStartup: true });
      firstSave = result.current
        .autoSaveSettings({ launchOnStartup: true })
        .catch(() => {
          // Match SettingsPage's optimistic rollback without forcing a render
          // before the next queued save starts.
          result.current.updateSettings({ launchOnStartup: false });
        });
    });

    await act(async () => {
      await Promise.resolve();
    });
    rerender();

    let secondSave!: Promise<unknown>;
    act(() => {
      result.current.updateSettings({ showProfileSwitcher: false });
      secondSave = result.current.autoSaveSettings({
        showProfileSwitcher: false,
      });
    });
    rerender();

    await act(async () => {
      rejectFirstSave(new Error("disk full"));
      await Promise.all([firstSave, secondSave]);
    });

    const secondPayload = mutateAsyncMock.mock.calls[1][0] as Settings;
    expect(secondPayload.launchOnStartup).toBe(false);
    expect(secondPayload.showProfileSwitcher).toBe(false);
    expect(setAutoLaunchMock).not.toHaveBeenCalled();
  });

  it("uses refreshed settings as the autosave baseline before the form rerenders", async () => {
    serverSettings = {
      ...serverSettings,
      skillStorageLocation: "cc_switch",
      skillSyncMethod: "auto",
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    const staleFormSettings = { ...serverSettings, language: "zh" };
    settingsFormMock = createSettingsFormMock({
      settings: staleFormSettings,
    });

    const { result, rerender } = renderHook(() => useSettings());

    // Simulate a successful Skills migration updating the settings cache while
    // the form still holds the pre-migration snapshot.
    serverSettings = {
      ...serverSettings,
      skillStorageLocation: "unified",
    };
    useSettingsQueryMock.mockReturnValue({
      data: serverSettings,
      isLoading: false,
    });
    rerender();

    await act(async () => {
      await result.current.autoSaveSettings({ skillSyncMethod: "copy" });
    });

    const payload = mutateAsyncMock.mock.calls[0][0] as Settings;
    expect(payload.skillStorageLocation).toBe("unified");
    expect(payload.skillSyncMethod).toBe("copy");
  });
});
