import { renderHook, act, waitFor } from "@testing-library/react";
import { describe, it, expect, beforeEach, vi } from "vitest";
import { useDirectorySettings } from "@/hooks/useDirectorySettings";
import type { SettingsFormState } from "@/hooks/useSettingsForm";

const getAppConfigDirOverrideMock = vi.hoisted(() => vi.fn());
const getAppConfigDirMock = vi.hoisted(() => vi.fn());
const getDefaultAppConfigDirMock = vi.hoisted(() => vi.fn());
const getConfigDirMock = vi.hoisted(() => vi.fn());
const getDefaultConfigDirMock = vi.hoisted(() => vi.fn());
const setAppConfigDirOverrideMock = vi.hoisted(() => vi.fn());
const toastErrorMock = vi.hoisted(() => vi.fn());
const toastInfoMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api", () => ({
  settingsApi: {
    getAppConfigDirOverride: getAppConfigDirOverrideMock,
    getAppConfigDir: getAppConfigDirMock,
    getDefaultAppConfigDir: getDefaultAppConfigDirMock,
    getConfigDir: getConfigDirMock,
    getDefaultConfigDir: getDefaultConfigDirMock,
    setAppConfigDirOverride: setAppConfigDirOverrideMock,
  },
}));

vi.mock("sonner", () => ({
  toast: {
    error: (...args: unknown[]) => toastErrorMock(...args),
    info: (...args: unknown[]) => toastInfoMock(...args),
  },
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      (options?.defaultValue as string) ?? key,
  }),
}));

const createSettings = (
  overrides: Partial<SettingsFormState> = {},
): SettingsFormState => ({
  claudeConfigDir: "/claude/custom",
  codexConfigDir: "/codex/custom",
  language: "zh",
  ...overrides,
});

describe("useDirectorySettings", () => {
  const onUpdateSettings = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();

    getAppConfigDirOverrideMock.mockResolvedValue(null);
    getAppConfigDirMock.mockResolvedValue("/default/app");
    getDefaultAppConfigDirMock.mockResolvedValue("/default/app");
    getConfigDirMock.mockImplementation(async (app: string) => {
      if (app === "claude") return "/remote/claude";
      if (app === "codex") return "/remote/codex";
      if (app === "gemini") return "/remote/gemini";
      if (app === "grokbuild") return "/remote/grokbuild";
      if (app === "dsh") return "/remote/dsh";
      if (app === "zcode") return "/remote/zcode";
      return "/remote/opencode";
    });
    getDefaultConfigDirMock.mockImplementation(
      async (app: string) => `/default/${app}`,
    );
  });

  it("initializes directories using overrides and remote defaults", async () => {
    getAppConfigDirOverrideMock.mockResolvedValue("  /override/app  ");

    const { result } = renderHook(() =>
      useDirectorySettings({ settings: createSettings(), onUpdateSettings }),
    );

    await waitFor(() => expect(result.current.isLoading).toBe(false));

    expect(result.current.appConfigDir).toBe("/override/app");
    expect(result.current.resolvedDirs).toEqual({
      appConfig: "/override/app",
      claude: "/remote/claude",
      "claude-desktop": "/remote/opencode",
      codex: "/remote/codex",
      gemini: "/remote/gemini",
      grokbuild: "/remote/grokbuild",
      opencode: "/remote/opencode",
      openclaw: "/remote/opencode",
      hermes: "/remote/opencode",
      pi: "/remote/opencode",
      mcode: "/remote/opencode",
      kimi: "/remote/opencode",
      omp: "/remote/opencode",
      dsh: "/remote/dsh",
      agy: "/remote/opencode",
      copilot: "/remote/opencode",
      workbuddy: "/remote/opencode",
      codebuddy: "/remote/opencode",
      zcode: "/remote/zcode",
      qoder: "/remote/opencode",
      stepcode: "/remote/opencode",
    });
  });

  it.each([
    ["claude", "claudeConfigDir"],
    ["claude-desktop", "claudeDesktopConfigDir"],
    ["codex", "codexConfigDir"],
    ["gemini", "geminiConfigDir"],
    ["grokbuild", "grokConfigDir"],
    ["opencode", "opencodeConfigDir"],
    ["openclaw", "openclawConfigDir"],
    ["hermes", "hermesConfigDir"],
    ["pi", "piConfigDir"],
    ["mcode", "mcodeConfigDir"],
    ["kimi", "kimiConfigDir"],
    ["omp", "ompConfigDir"],
    ["dsh", "dshConfigDir"],
    ["agy", "agyConfigDir"],
    ["copilot", "copilotConfigDir"],
    ["workbuddy", "workbuddyConfigDir"],
    ["codebuddy", "codebuddyConfigDir"],
    ["zcode", "zcodeConfigDir"],
    // 中文界面没选版本：Qoder 是国内版，目录字段是 qoderCnConfigDir
    ["qoder", "qoderCnConfigDir"],
    ["stepcode", "stepcodeConfigDir"],
  ] as const)(
    "syncs the %s display when form drafts are discarded",
    async (app, field) => {
      const initialSettings = createSettings({ [field]: undefined });
      const { result, rerender } = renderHook(
        ({ settings }) => useDirectorySettings({ settings, onUpdateSettings }),
        { initialProps: { settings: initialSettings } },
      );
      await waitFor(() => expect(result.current.isLoading).toBe(false));
      const backendDirectory = result.current.resolvedDirs[app];
      rerender({
        settings: { ...initialSettings, skipClaudeOnboarding: true },
      });
      expect(result.current.resolvedDirs[app]).toBe(backendDirectory);

      act(() => result.current.updateAppConfigDir("/unsaved/app"));
      rerender({
        settings: { ...initialSettings, [field]: "/unsaved/config" },
      });
      expect(result.current.resolvedDirs[app]).toBe("/unsaved/config");

      // 别的设置自动保存后重新读取：草稿被丢弃，显示回到后端解析的目录
      rerender({ settings: initialSettings });
      await waitFor(() =>
        expect(result.current.resolvedDirs[app]).toBe(backendDirectory),
      );
      expect(result.current.appConfigDir).toBe("/unsaved/app");
      expect(result.current.resolvedDirs.appConfig).toBe("/unsaved/app");

      rerender({ settings: { ...initialSettings, [field]: "/saved/config" } });
      expect(result.current.resolvedDirs[app]).toBe("/saved/config");
    },
  );

  it.each(["edit", "resetAll"] as const)(
    "ignores an older backend resolution after a newer %s",
    async (action) => {
      const initialSettings = createSettings({ claudeConfigDir: undefined });
      const { result, rerender } = renderHook(
        ({ settings }) => useDirectorySettings({ settings, onUpdateSettings }),
        { initialProps: { settings: initialSettings } },
      );
      await waitFor(() => expect(result.current.isLoading).toBe(false));
      rerender({
        settings: { ...initialSettings, claudeConfigDir: "/discarded" },
      });
      let finishResolution!: (directory: string) => void;
      getConfigDirMock.mockImplementationOnce(
        () =>
          new Promise<string>((resolve) => {
            finishResolution = resolve;
          }),
      );
      rerender({ settings: initialSettings });

      if (action === "resetAll") {
        act(() =>
          result.current.resetAllDirectories({ claude: "/reset/claude" }),
        );
      } else {
        act(() => result.current.updateDirectory("claude", "/newer/draft"));
        rerender({
          settings: { ...initialSettings, claudeConfigDir: "/newer/draft" },
        });
      }
      await act(async () => finishResolution("/older/backend"));
      expect(result.current.resolvedDirs.claude).toBe(
        action === "edit" ? "/newer/draft" : "/reset/claude",
      );
    },
  );

  it("does not resolve a local reset against the persisted custom directory", async () => {
    const initialSettings = createSettings();
    const { result, rerender } = renderHook(
      ({ settings }) => useDirectorySettings({ settings, onUpdateSettings }),
      { initialProps: { settings: initialSettings } },
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));
    getConfigDirMock.mockClear();
    await act(() => result.current.resetDirectory("claude"));
    rerender({ settings: { ...initialSettings, claudeConfigDir: undefined } });
    expect(result.current.resolvedDirs.claude).toBe("/default/claude");
    expect(getConfigDirMock).not.toHaveBeenCalled();
  });

  it("shows manual input notice when browsing directory in web mode", async () => {
    const { result } = renderHook(() =>
      useDirectorySettings({
        settings: createSettings({ claudeConfigDir: undefined }),
        onUpdateSettings,
      }),
    );

    await waitFor(() => expect(result.current.isLoading).toBe(false));

    await act(async () => {
      await result.current.browseDirectory("claude");
    });

    expect(toastInfoMock).toHaveBeenCalled();
    expect(onUpdateSettings).not.toHaveBeenCalled();
    expect(result.current.resolvedDirs.claude).toBe("/remote/claude");
  });

  it("browseDirectory does not mutate state in web mode", async () => {
    const { result } = renderHook(() =>
      useDirectorySettings({ settings: createSettings(), onUpdateSettings }),
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));

    await act(async () => {
      await result.current.browseDirectory("codex");
    });

    expect(result.current.resolvedDirs.codex).toBe("/remote/codex");
    expect(onUpdateSettings).not.toHaveBeenCalledWith({
      codexConfigDir: expect.anything(),
    });
    expect(toastInfoMock).toHaveBeenCalled();
    expect(toastErrorMock).not.toHaveBeenCalled();
  });

  it("shows manual input notice when browsing app config directory in web mode", async () => {
    const { result } = renderHook(() =>
      useDirectorySettings({
        settings: createSettings(),
        onUpdateSettings,
      }),
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));

    await act(async () => {
      await result.current.browseAppConfigDir();
    });

    expect(result.current.appConfigDir).toBeUndefined();
    expect(result.current.resolvedDirs.appConfig).toBe("/default/app");
    expect(toastInfoMock).toHaveBeenCalled();
  });

  it.each([
    ["claude", "claudeConfigDir"],
    ["claude-desktop", "claudeDesktopConfigDir"],
    ["codex", "codexConfigDir"],
    ["gemini", "geminiConfigDir"],
    ["grokbuild", "grokConfigDir"],
    ["opencode", "opencodeConfigDir"],
    ["openclaw", "openclawConfigDir"],
    ["hermes", "hermesConfigDir"],
    ["pi", "piConfigDir"],
    ["mcode", "mcodeConfigDir"],
    ["kimi", "kimiConfigDir"],
    ["omp", "ompConfigDir"],
    ["dsh", "dshConfigDir"],
    ["agy", "agyConfigDir"],
    ["copilot", "copilotConfigDir"],
    ["workbuddy", "workbuddyConfigDir"],
    ["codebuddy", "codebuddyConfigDir"],
    ["zcode", "zcodeConfigDir"],
    ["qoder", "qoderCnConfigDir"],
    ["stepcode", "stepcodeConfigDir"],
  ] as const)(
    "resets the %s directory to the backend default",
    async (app, field) => {
      const { result } = renderHook(() =>
        useDirectorySettings({
          settings: createSettings({ [field]: "/custom/dir" }),
          onUpdateSettings,
        }),
      );
      await waitFor(() => expect(result.current.isLoading).toBe(false));

      await act(async () => {
        await result.current.resetDirectory(app);
      });

      expect(onUpdateSettings).toHaveBeenCalledWith({ [field]: undefined });
      expect(result.current.resolvedDirs[app]).toBe(`/default/${app}`);
    },
  );

  it("resets the app config directory to the backend default", async () => {
    const { result } = renderHook(() =>
      useDirectorySettings({ settings: createSettings(), onUpdateSettings }),
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));

    await act(async () => {
      await result.current.resetAppConfigDir();
    });

    expect(result.current.resolvedDirs.appConfig).toBe("/default/app");
  });

  it("resetAllDirectories applies provided resolved values", async () => {
    const { result } = renderHook(() =>
      useDirectorySettings({ settings: createSettings(), onUpdateSettings }),
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));

    act(() => {
      result.current.resetAllDirectories({
        claude: "/server/claude",
        codex: "/server/codex",
        gemini: "/server/gemini",
        grokbuild: "/server/grokbuild",
        opencode: "/server/opencode",
        pi: "/server/pi",
      });
    });

    expect(result.current.resolvedDirs.claude).toBe("/server/claude");
    expect(result.current.resolvedDirs.codex).toBe("/server/codex");
    expect(result.current.resolvedDirs.gemini).toBe("/server/gemini");
    expect(result.current.resolvedDirs.grokbuild).toBe("/server/grokbuild");
    expect(result.current.resolvedDirs.opencode).toBe("/server/opencode");
    expect(result.current.resolvedDirs.pi).toBe("/server/pi");
    expect(result.current.resolvedDirs.openclaw).toBe("/default/openclaw");
  });
  it("reset uses the baseline moved after a successful save", async () => {
    const { result } = renderHook(() =>
      useDirectorySettings({ settings: createSettings(), onUpdateSettings }),
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));
    act(() => {
      result.current.markAppConfigDirSaved("/saved/new-dir");
      result.current.updateAppConfigDir("/unsaved/draft");
    });
    act(() => result.current.resetAllDirectories());
    expect(result.current.appConfigDir).toBe("/saved/new-dir");
  });

  // 上游 0663c0da：不看目录的页面不查目录；Web 的默认目录由后端给，不经 Tauri 的路径 IPC
  it("skips all directory requests when disabled and loads once when enabled", async () => {
    const disabled = renderHook(() =>
      useDirectorySettings({
        settings: createSettings(),
        onUpdateSettings,
        enabled: false,
      }),
    );
    await waitFor(() => expect(disabled.result.current.isLoading).toBe(false));
    expect(getDefaultAppConfigDirMock).not.toHaveBeenCalled();
    expect(getDefaultConfigDirMock).not.toHaveBeenCalled();
    expect(getConfigDirMock).not.toHaveBeenCalled();
    expect(getAppConfigDirOverrideMock).not.toHaveBeenCalled();

    const enabled = renderHook(() =>
      useDirectorySettings({
        settings: createSettings(),
        onUpdateSettings,
        enabled: true,
      }),
    );
    await waitFor(() => expect(enabled.result.current.isLoading).toBe(false));
    expect(getDefaultAppConfigDirMock).toHaveBeenCalledTimes(1);
    expect(getAppConfigDirOverrideMock).toHaveBeenCalledTimes(1);

    // 重渲染不重查
    enabled.rerender();
    expect(getAppConfigDirOverrideMock).toHaveBeenCalledTimes(1);
  });

  // 上游 #10319：Qoder 国际版 / 国内版的目录覆盖彼此独立。Web 的默认目录由后端按版本给出。
  describe("Qoder editions", () => {
    const editionDir =
      (prefix: string) => async (app: string, edition?: "global" | "cn") =>
        app === "qoder"
          ? `${prefix}/qoder-${edition ?? "saved"}`
          : `${prefix}/${app}`;

    beforeEach(() => {
      getConfigDirMock.mockImplementation(editionDir("/native"));
      getDefaultConfigDirMock.mockImplementation(editionDir("/default"));
    });

    it("isolates Qoder overrides per edition across edition switches and resets", async () => {
      const initialSettings = createSettings({
        qoderEdition: "global",
        qoderConfigDir: "/custom/qoder-global",
        qoderCnConfigDir: undefined,
      });
      const { result, rerender } = renderHook(
        ({ settings }) => useDirectorySettings({ settings, onUpdateSettings }),
        { initialProps: { settings: initialSettings } },
      );
      await waitFor(() => expect(result.current.isLoading).toBe(false));
      expect(getConfigDirMock).toHaveBeenCalledWith("qoder", "global");
      expect(result.current.resolvedDirs.qoder).toBe("/native/qoder-global");

      rerender({ settings: { ...initialSettings, qoderEdition: "cn" } });
      await waitFor(() =>
        expect(result.current.resolvedDirs.qoder).toBe("/native/qoder-cn"),
      );
      expect(getDefaultConfigDirMock).toHaveBeenCalledWith("qoder", "cn");

      act(() => {
        result.current.updateDirectory("qoder", "/custom/qoder-cn");
      });
      expect(onUpdateSettings).toHaveBeenCalledWith({
        qoderCnConfigDir: "/custom/qoder-cn",
      });

      rerender({
        settings: {
          ...initialSettings,
          qoderEdition: "global",
          qoderConfigDir: "/custom/qoder-global",
          qoderCnConfigDir: "/custom/qoder-cn",
        },
      });
      await waitFor(() =>
        expect(result.current.resolvedDirs.qoder).toBe("/custom/qoder-global"),
      );

      await act(async () => {
        await result.current.resetDirectory("qoder");
      });
      expect(onUpdateSettings).toHaveBeenLastCalledWith({
        qoderConfigDir: undefined,
      });
      expect(result.current.resolvedDirs.qoder).toBe("/default/qoder-global");
    });

    it.each(["edition", "language"] as const)(
      "resolves the selected Qoder directory before a %s change is saved",
      async (change) => {
        // 后端保存的仍是国际版：只有显式带上版本才能查到新版本的目录
        const initial = createSettings({
          language: "en",
          qoderEdition: change === "edition" ? "global" : undefined,
        });
        const { result, rerender } = renderHook(
          ({ settings }) =>
            useDirectorySettings({ settings, onUpdateSettings }),
          { initialProps: { settings: initial } },
        );
        await waitFor(() => expect(result.current.isLoading).toBe(false));
        expect(result.current.resolvedDirs.qoder).toBe("/native/qoder-global");

        rerender({
          settings: {
            ...initial,
            ...(change === "edition"
              ? { qoderEdition: "cn" as const }
              : { language: "zh" as const }),
          },
        });
        await waitFor(() =>
          expect(result.current.resolvedDirs.qoder).toBe("/native/qoder-cn"),
        );
      },
    );

    it("edits and resets only the selected Qoder edition and rejects stale directory reads", async () => {
      const initial = createSettings({
        qoderEdition: "global",
        qoderConfigDir: "/custom/global",
        qoderCnConfigDir: "/custom/cn",
      });
      const { result, rerender } = renderHook(
        ({ settings }) => useDirectorySettings({ settings, onUpdateSettings }),
        { initialProps: { settings: initial } },
      );
      await waitFor(() => expect(result.current.isLoading).toBe(false));
      rerender({ settings: { ...initial, qoderEdition: "cn" } });
      await waitFor(() =>
        expect(result.current.resolvedDirs.qoder).toBe("/custom/cn"),
      );
      act(() => result.current.updateDirectory("qoder", "/edited/cn"));
      expect(onUpdateSettings).toHaveBeenLastCalledWith({
        qoderCnConfigDir: "/edited/cn",
      });
      await act(async () => result.current.resetDirectory("qoder"));
      expect(onUpdateSettings).toHaveBeenLastCalledWith({
        qoderCnConfigDir: undefined,
      });
      expect(result.current.resolvedDirs.qoder).toBe("/default/qoder-cn");
      rerender({ settings: initial });
      await waitFor(() =>
        expect(result.current.resolvedDirs.qoder).toBe("/custom/global"),
      );

      let resolveCn!: (path: string) => void;
      getConfigDirMock.mockImplementationOnce(
        () =>
          new Promise<string>((resolve) => {
            resolveCn = resolve;
          }),
      );
      rerender({
        settings: {
          ...initial,
          qoderEdition: "cn",
          qoderCnConfigDir: undefined,
        },
      });
      await waitFor(() =>
        expect(getConfigDirMock).toHaveBeenLastCalledWith("qoder", "cn"),
      );
      rerender({ settings: initial });
      await waitFor(() =>
        expect(result.current.resolvedDirs.qoder).toBe("/custom/global"),
      );
      await act(async () => resolveCn("/env/cn"));
      expect(result.current.resolvedDirs.qoder).toBe("/custom/global");
    });
  });

  it("isolates WorkBuddy overrides per edition across edition switches, resets, and stale reads", async () => {
    const editionDir =
      (prefix: string) =>
      async (
        app: string,
        _qoderEdition?: "global" | "cn",
        wbEdition?: "global" | "cn",
      ) =>
        app === "workbuddy"
          ? `${prefix}/workbuddy-${wbEdition ?? "saved"}`
          : `${prefix}/${app}`;
    getConfigDirMock.mockImplementation(editionDir("/native"));
    getDefaultConfigDirMock.mockImplementation(editionDir("/default"));
    const initial = createSettings({
      workbuddyEdition: "cn",
      workbuddyConfigDir: "/custom/wb-cn",
      workbuddyAiConfigDir: "/custom/wb-ai",
    });
    const { result, rerender } = renderHook(
      ({ settings }) => useDirectorySettings({ settings, onUpdateSettings }),
      { initialProps: { settings: initial } },
    );
    await waitFor(() => expect(result.current.isLoading).toBe(false));
    expect(getConfigDirMock).toHaveBeenCalledWith("workbuddy", undefined, "cn");

    rerender({ settings: { ...initial, workbuddyEdition: "global" } });
    await waitFor(() =>
      expect(result.current.resolvedDirs.workbuddy).toBe("/custom/wb-ai"),
    );
    act(() => result.current.updateDirectory("workbuddy", "/edited/wb-ai"));
    expect(onUpdateSettings).toHaveBeenLastCalledWith({
      workbuddyAiConfigDir: "/edited/wb-ai",
    });
    await act(async () => result.current.resetDirectory("workbuddy"));
    expect(onUpdateSettings).toHaveBeenLastCalledWith({
      workbuddyAiConfigDir: undefined,
    });
    expect(result.current.resolvedDirs.workbuddy).toBe(
      "/default/workbuddy-global",
    );
    rerender({ settings: initial });
    await waitFor(() =>
      expect(result.current.resolvedDirs.workbuddy).toBe("/custom/wb-cn"),
    );

    let resolveAi!: (path: string) => void;
    getConfigDirMock.mockImplementationOnce(
      () =>
        new Promise<string>((resolve) => {
          resolveAi = resolve;
        }),
    );
    rerender({
      settings: {
        ...initial,
        workbuddyEdition: "global",
        workbuddyAiConfigDir: undefined,
      },
    });
    await waitFor(() =>
      expect(getConfigDirMock).toHaveBeenLastCalledWith(
        "workbuddy",
        undefined,
        "global",
      ),
    );
    rerender({ settings: initial });
    await waitFor(() =>
      expect(result.current.resolvedDirs.workbuddy).toBe("/custom/wb-cn"),
    );
    await act(async () => resolveAi("/env/wb-ai"));
    expect(result.current.resolvedDirs.workbuddy).toBe("/custom/wb-cn");
  });
});
