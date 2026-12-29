import type { ReactNode } from "react";
import { renderHook, act, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { http, HttpResponse } from "msw";
import { describe, it, expect, vi, beforeEach } from "vitest";
import { useProviderActions } from "@/hooks/useProviderActions";
import type { Provider, UsageScript } from "@/types";
import { server } from "../msw/server";

const toastSuccessMock = vi.fn();
const toastErrorMock = vi.fn();
const toastInfoMock = vi.fn();
const toastWarningMock = vi.fn();

vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccessMock(...args),
    error: (...args: unknown[]) => toastErrorMock(...args),
    info: (...args: unknown[]) => toastInfoMock(...args),
    warning: (...args: unknown[]) => toastWarningMock(...args),
  },
}));

const addProviderMutateAsync = vi.fn();
const updateProviderMutateAsync = vi.fn();
const deleteProviderMutateAsync = vi.fn();
const switchProviderMutateAsync = vi.fn();

const addProviderMutation = {
  mutateAsync: addProviderMutateAsync,
};
const updateProviderMutation = {
  mutateAsync: updateProviderMutateAsync,
};
const deleteProviderMutation = {
  mutateAsync: deleteProviderMutateAsync,
};
const switchProviderMutation = {
  mutateAsync: switchProviderMutateAsync,
};

const useAddProviderMutationMock = vi.fn(() => addProviderMutation);
const useUpdateProviderMutationMock = vi.fn(() => updateProviderMutation);
const useDeleteProviderMutationMock = vi.fn(() => deleteProviderMutation);
const useSwitchProviderMutationMock = vi.fn(() => switchProviderMutation);

vi.mock("@/lib/query", () => ({
  useAddProviderMutation: () => useAddProviderMutationMock(),
  useUpdateProviderMutation: () => useUpdateProviderMutationMock(),
  useDeleteProviderMutation: () => useDeleteProviderMutationMock(),
  useSwitchProviderMutation: () => useSwitchProviderMutationMock(),
}));

const providersApiUpdateMock = vi.fn();
const providersApiSetOpenCodeDefaultModelMock = vi.fn();
const openclawApiGetModelCatalogMock = vi.fn();
const openclawApiSetModelCatalogMock = vi.fn();
const openclawApiGetDefaultModelMock = vi.fn();
const openclawApiSetDefaultModelMock = vi.fn();
const openclawApiGetLiveProviderMock = vi.fn();

vi.mock("@/lib/api", () => ({
  providersApi: {
    update: (...args: unknown[]) => providersApiUpdateMock(...args),
    setOpenCodeDefaultModel: (...args: unknown[]) =>
      providersApiSetOpenCodeDefaultModelMock(...args),
  },
  openclawApi: {
    getModelCatalog: (...args: unknown[]) =>
      openclawApiGetModelCatalogMock(...args),
    setModelCatalog: (...args: unknown[]) =>
      openclawApiSetModelCatalogMock(...args),
    getDefaultModel: (...args: unknown[]) =>
      openclawApiGetDefaultModelMock(...args),
    setDefaultModel: (...args: unknown[]) =>
      openclawApiSetDefaultModelMock(...args),
    getLiveProvider: (...args: unknown[]) =>
      openclawApiGetLiveProviderMock(...args),
  },
}));

interface WrapperProps {
  children: ReactNode;
}

function createWrapper() {
  const queryClient = new QueryClient();

  const wrapper = ({ children }: WrapperProps) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );

  return { wrapper, queryClient };
}

function createProvider(overrides: Partial<Provider> = {}): Provider {
  return {
    id: "provider-1",
    name: "Test Provider",
    settingsConfig: {},
    category: "official",
    ...overrides,
  };
}

beforeEach(() => {
  addProviderMutateAsync.mockReset();
  updateProviderMutateAsync.mockReset();
  deleteProviderMutateAsync.mockReset();
  switchProviderMutateAsync.mockReset();
  providersApiUpdateMock.mockReset();
  providersApiSetOpenCodeDefaultModelMock.mockReset();
  openclawApiGetModelCatalogMock.mockReset();
  openclawApiSetModelCatalogMock.mockReset();
  openclawApiGetDefaultModelMock.mockReset();
  openclawApiSetDefaultModelMock.mockReset();
  openclawApiGetLiveProviderMock.mockReset();
  toastSuccessMock.mockReset();
  toastErrorMock.mockReset();
  toastInfoMock.mockReset();
  toastWarningMock.mockReset();

  useAddProviderMutationMock.mockClear();
  useUpdateProviderMutationMock.mockClear();
  useDeleteProviderMutationMock.mockClear();
  useSwitchProviderMutationMock.mockClear();
});

describe("useProviderActions", () => {
  it("enables the balance query when an 88API provider is added", async () => {
    addProviderMutateAsync.mockResolvedValueOnce(undefined);
    const { wrapper } = createWrapper();
    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.addProvider({
        name: "88API",
        settingsConfig: {
          env: {
            ANTHROPIC_BASE_URL: "https://api.88api.net",
            ANTHROPIC_AUTH_TOKEN: "sk-test",
          },
        },
      } as Omit<Provider, "id">);
    });

    expect(addProviderMutateAsync).toHaveBeenCalledWith(
      expect.objectContaining({
        meta: expect.objectContaining({
          usage_script: expect.objectContaining({
            enabled: true,
            templateType: "balance",
          }),
        }),
      }),
    );
  });

  it("should trigger mutation when calling updateProvider", async () => {
    updateProviderMutateAsync.mockResolvedValueOnce(undefined);
    const { wrapper } = createWrapper();
    const provider = createProvider();

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.updateProvider(provider);
    });

    // updateProvider 现在转发的 payload 形态是 { provider, originalId }，
    // originalId 用于 OpenCode/OpenClaw additive 模式下的 rename 链路。
    expect(updateProviderMutateAsync).toHaveBeenCalledWith({
      provider,
      originalId: undefined,
    });
  });

  it("should switch non-Claude provider directly", async () => {
    switchProviderMutateAsync.mockResolvedValueOnce(undefined);
    const { wrapper } = createWrapper();
    const provider = createProvider({ category: "custom" });

    const { result } = renderHook(() => useProviderActions("codex"), {
      wrapper,
    });

    await act(async () => {
      await result.current.switchProvider(provider);
    });

    expect(switchProviderMutateAsync).toHaveBeenCalledWith(provider.id);
  });

  // 上游 ce30437e：按共存式能力判断「已添加到配置」，Hermes、Kimi 设默认仍算切换
  it.each(["opencode", "mcode", "dsh", "copilot", "codebuddy"] as const)(
    "says added to config when adding a %s provider",
    async (app) => {
      switchProviderMutateAsync.mockResolvedValueOnce(undefined);
      const { wrapper } = createWrapper();
      const { result } = renderHook(() => useProviderActions(app), {
        wrapper,
      });
      await act(async () => {
        await result.current.switchProvider(
          createProvider({ category: "custom" }),
        );
      });
      expect(toastSuccessMock).toHaveBeenCalledWith("已添加到配置", {
        closeButton: true,
      });
    },
  );

  it.each(["hermes", "kimi"] as const)(
    "keeps the switch wording when %s sets its default provider",
    async (app) => {
      switchProviderMutateAsync.mockResolvedValueOnce(undefined);
      const { wrapper } = createWrapper();
      const { result } = renderHook(() => useProviderActions(app), {
        wrapper,
      });
      await act(async () => {
        await result.current.switchProvider(
          createProvider({ category: "custom" }),
        );
      });
      expect(toastSuccessMock).toHaveBeenCalledWith("切换成功！", {
        closeButton: true,
      });
    },
  );

  // 直连切换会改写客户端配置；路由下只有真的改写了（或 agy 桌面版的模型列表变了）才给重启
  it.each([
    ["codex", undefined, true],
    ["claude-desktop", undefined, true],
    ["agy", undefined, true],
    ["codex", { kind: "route", clientConfigChanged: true }, true],
    ["codex", { kind: "route", clientConfigChanged: false }, false],
    ["codex", { kind: "remembered", clientConfigChanged: false }, false],
    ["agy", { kind: "route", clientConfigChanged: false }, true],
    ["gemini", undefined, false],
  ] as const)(
    "switching %s with route %o offers a desktop restart: %s",
    async (app, route, offered) => {
      server.use(
        http.post("http://runtime.local/get_desktop_app_status", () =>
          HttpResponse.json({
            supported: true,
            installed: true,
            running: true,
          }),
        ),
      );
      switchProviderMutateAsync.mockResolvedValueOnce({ warnings: [], route });
      const { wrapper } = createWrapper();
      const { result } = renderHook(() => useProviderActions(app), { wrapper });
      await act(async () => {
        await result.current.switchProvider(
          createProvider({ category: "custom" }),
        );
      });
      if (offered) {
        await waitFor(() => expect(toastSuccessMock).toHaveBeenCalledTimes(2));
        expect(toastSuccessMock.mock.calls[1][1]).toMatchObject({
          action: { label: "appPage.desktopApp.restartApp" },
        });
      } else {
        await new Promise((resolve) => setTimeout(resolve, 30));
        expect(toastSuccessMock).toHaveBeenCalledTimes(1);
        expect(toastSuccessMock.mock.calls[0][1]).not.toHaveProperty("action");
      }
    },
  );

  // 上游 5cc94b8d：路由下的切换按后端实际生效的结果提示，客户端文件没改写就不提示重启
  it("routed switches report the applied result without an unconditional restart prompt", async () => {
    const { wrapper } = createWrapper();
    const provider = createProvider({ category: "custom", name: "B" });
    const { result } = renderHook(() => useProviderActions("gemini"), {
      wrapper,
    });

    switchProviderMutateAsync.mockResolvedValueOnce({
      warnings: [],
      route: { kind: "route", clientConfigChanged: false },
    });
    await act(async () => {
      await result.current.switchProvider(provider);
    });
    expect(toastInfoMock).not.toHaveBeenCalled();
    expect(toastSuccessMock).toHaveBeenCalledTimes(1);
    expect(toastSuccessMock.mock.calls[0]?.[0]).toBe(
      "webMode.toast.routeSwitched",
    );

    switchProviderMutateAsync.mockResolvedValueOnce({
      warnings: [],
      route: { kind: "route", clientConfigChanged: true },
    });
    await act(async () => {
      await result.current.switchProvider(provider);
    });
    expect(toastSuccessMock.mock.calls[1]?.[0]).toBe(
      "webMode.toast.routeTargetChangedwebMode.toast.clientConfigChanged",
    );

    // 直连切换照旧
    switchProviderMutateAsync.mockResolvedValueOnce({ warnings: [] });
    await act(async () => {
      await result.current.switchProvider(provider);
    });
    expect(toastInfoMock).toHaveBeenCalledWith(
      "notifications.geminiRestart",
      expect.anything(),
    );
  });

  it("blocks switching providers that require proxy when proxy is not running", async () => {
    const { wrapper } = createWrapper();
    const provider = createProvider({
      category: "custom",
      meta: {
        apiFormat: "openai_chat",
      },
    });

    const { result } = renderHook(() => useProviderActions("claude", false), {
      wrapper,
    });

    await act(async () => {
      await result.current.switchProvider(provider);
    });

    expect(switchProviderMutateAsync).not.toHaveBeenCalled();
    expect(toastWarningMock).toHaveBeenCalledTimes(1);
  });

  it("blocks switching Codex full URL providers when proxy is not running", async () => {
    const { wrapper } = createWrapper();
    const provider = createProvider({
      category: "custom",
      meta: {
        isFullUrl: true,
      },
    });

    const { result } = renderHook(() => useProviderActions("codex", false), {
      wrapper,
    });

    await act(async () => {
      await result.current.switchProvider(provider);
    });

    expect(switchProviderMutateAsync).not.toHaveBeenCalled();
    expect(toastWarningMock).toHaveBeenCalledTimes(1);
  });

  it("propagates updateProvider errors", async () => {
    updateProviderMutateAsync.mockRejectedValueOnce(new Error("update failed"));
    const { wrapper } = createWrapper();
    const provider = createProvider();

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await expect(
      act(async () => {
        await result.current.updateProvider(provider);
      }),
    ).rejects.toThrow("update failed");
  });

  it("handles switch mutation errors for non-Claude provider", async () => {
    switchProviderMutateAsync.mockRejectedValueOnce(new Error("switch failed"));
    const { wrapper } = createWrapper();
    const provider = createProvider();

    const { result } = renderHook(() => useProviderActions("codex"), {
      wrapper,
    });

    await expect(
      result.current.switchProvider(provider),
    ).resolves.toBeUndefined();
  });

  it("allows the built-in Codex official provider during takeover", async () => {
    switchProviderMutateAsync.mockResolvedValueOnce({ warnings: [] });
    const { wrapper } = createWrapper();
    const provider = createProvider({ id: "codex-official" });
    const { result } = renderHook(
      () => useProviderActions("codex", true, true),
      { wrapper },
    );

    await act(async () => {
      await result.current.switchProvider(provider);
    });

    expect(switchProviderMutateAsync).toHaveBeenCalledWith("codex-official");
    expect(toastErrorMock).not.toHaveBeenCalled();
  });

  it("names a failed OMO variant cleanup instead of blaming a backfill", async () => {
    switchProviderMutateAsync.mockResolvedValueOnce({
      warnings: ["omo_variant_cleanup_failed:omo-a"],
    });
    const { wrapper } = createWrapper();
    const { result } = renderHook(() => useProviderActions("opencode"), {
      wrapper,
    });
    await act(async () => {
      await result.current.switchProvider(
        createProvider({ id: "omo-a", category: "omo" }),
      );
    });
    expect(toastWarningMock.mock.calls.map(([message]) => message)).toEqual([
      "切换成功，但未能删除另一个 OMO 变体（OMO / OMO Slim）的配置文件，OpenCode 可能同时加载两者；请在 OpenCode 配置目录中手动删除它",
    ]);
  });

  it("still reports an uncoded warning as a failed backfill", async () => {
    switchProviderMutateAsync.mockResolvedValueOnce({
      warnings: ["omo_variant_cleanup_failed:omo-a", "backfill: boom"],
    });
    const { wrapper } = createWrapper();
    const { result } = renderHook(() => useProviderActions("opencode"), {
      wrapper,
    });
    await act(async () => {
      await result.current.switchProvider(
        createProvider({ id: "omo-a", category: "omo" }),
      );
    });
    expect(toastWarningMock.mock.calls.map(([message]) => message)).toEqual([
      "切换成功，但未能删除另一个 OMO 变体（OMO / OMO Slim）的配置文件，OpenCode 可能同时加载两者；请在 OpenCode 配置目录中手动删除它",
      "切换成功，但旧供应商配置回填失败，您手动修改的配置可能未保存",
    ]);
  });

  it("should call delete mutation when calling deleteProvider", async () => {
    deleteProviderMutateAsync.mockResolvedValueOnce(undefined);
    const { wrapper } = createWrapper();

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.deleteProvider("provider-2");
    });

    expect(deleteProviderMutateAsync).toHaveBeenCalledWith("provider-2");
  });

  it("should update provider and refresh cache when saveUsageScript succeeds", async () => {
    providersApiUpdateMock.mockResolvedValueOnce(true);
    const { wrapper, queryClient } = createWrapper();
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    const provider = createProvider({
      meta: {
        usage_script: {
          enabled: false,
          language: "javascript",
          code: "",
        },
      },
    });

    const script: UsageScript = {
      enabled: true,
      language: "javascript",
      code: "return { success: true };",
      timeout: 5,
    };

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.saveUsageScript(provider, script);
    });

    expect(providersApiUpdateMock).toHaveBeenCalledWith(
      {
        ...provider,
        meta: {
          ...provider.meta,
          usage_script: script,
        },
      },
      "claude",
    );
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: ["providers", "claude"],
    });
    expect(toastSuccessMock).toHaveBeenCalledTimes(1);
  });

  it("should show error toast when saveUsageScript fails with error message", async () => {
    providersApiUpdateMock.mockRejectedValueOnce(new Error("Save failed"));
    const { wrapper } = createWrapper();
    const provider = createProvider();
    const script: UsageScript = {
      enabled: true,
      language: "javascript",
      code: "return {}",
    };

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.saveUsageScript(provider, script);
    });

    expect(toastErrorMock).toHaveBeenCalledTimes(1);
    expect(toastErrorMock.mock.calls[0]?.[0]).toBe("Save failed");
  });

  it("should use default error message when saveUsageScript fails without error message", async () => {
    providersApiUpdateMock.mockRejectedValueOnce(new Error(""));
    const { wrapper } = createWrapper();
    const provider = createProvider();
    const script: UsageScript = {
      enabled: true,
      language: "javascript",
      code: "return {}",
    };

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.saveUsageScript(provider, script);
    });

    expect(toastErrorMock).toHaveBeenCalledTimes(1);
    expect(toastErrorMock.mock.calls[0]?.[0]).toBe("用量查询配置保存失败");
  });

  it("propagates addProvider errors to caller", async () => {
    addProviderMutateAsync.mockRejectedValueOnce(new Error("add failed"));
    const { wrapper } = createWrapper();

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await expect(
      act(async () => {
        await result.current.addProvider({
          name: "temp",
          settingsConfig: {},
        } as Omit<Provider, "id">);
      }),
    ).rejects.toThrow("add failed");
  });

  it("propagates deleteProvider errors to caller", async () => {
    deleteProviderMutateAsync.mockRejectedValueOnce(new Error("delete failed"));
    const { wrapper } = createWrapper();

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await expect(
      act(async () => {
        await result.current.deleteProvider("provider-2");
      }),
    ).rejects.toThrow("delete failed");
  });

  it("handles switch mutation errors silently", async () => {
    switchProviderMutateAsync.mockRejectedValueOnce(new Error("switch failed"));
    const { wrapper } = createWrapper();
    const provider = createProvider();

    const { result } = renderHook(() => useProviderActions("claude"), {
      wrapper,
    });

    await result.current.switchProvider(provider);
  });

  // 上游 add1c5ab
  it("keeps existing OpenClaw catalog entries when registering a new provider's models", async () => {
    openclawApiGetModelCatalogMock.mockResolvedValueOnce({
      "my-or/kept": { alias: "Mine" },
      "my-or/preset": { alias: "Old" },
    });
    const { wrapper } = createWrapper();
    const { result } = renderHook(() => useProviderActions("openclaw"), {
      wrapper,
    });

    await act(async () => {
      await result.current.addProvider({
        ...createProvider(),
        suggestedDefaults: {
          modelCatalog: {
            "my-or/kept": {},
            "my-or/preset": { alias: "Opus" },
            "my-or/new": {},
          },
        },
      });
    });

    expect(openclawApiSetModelCatalogMock).toHaveBeenCalledWith({
      "my-or/kept": { alias: "Mine" },
      "my-or/preset": { alias: "Opus" },
      "my-or/new": {},
    });
  });

  it("registers models added while editing an OpenClaw provider, keeping existing entries", async () => {
    openclawApiGetLiveProviderMock.mockResolvedValueOnce({
      models: [{ id: "kept" }, { id: "new" }],
    });
    openclawApiGetModelCatalogMock.mockResolvedValueOnce({
      "my-or/kept": { alias: "Opus", custom: true },
      "other/x": {},
    });
    const { wrapper } = createWrapper();
    const { result } = renderHook(() => useProviderActions("openclaw"), {
      wrapper,
    });

    await act(async () => {
      await result.current.updateProvider(
        createProvider({
          id: "my-or",
          settingsConfig: { models: [{ id: "kept" }, { id: "new" }] },
        }),
      );
    });

    expect(openclawApiSetModelCatalogMock).toHaveBeenCalledWith({
      "my-or/kept": { alias: "Opus", custom: true },
      "other/x": {},
      "my-or/new": {},
    });
  });

  it.each([
    ["the provider is not in the live config", null, {}],
    ["no model catalog is set", { models: [{ id: "new" }] }, null],
  ])(
    "leaves the OpenClaw catalog alone after an edit when %s",
    async (_case, live, catalog) => {
      openclawApiGetLiveProviderMock.mockResolvedValueOnce(live);
      openclawApiGetModelCatalogMock.mockResolvedValueOnce(catalog);
      const { wrapper } = createWrapper();
      const { result } = renderHook(() => useProviderActions("openclaw"), {
        wrapper,
      });

      await act(async () => {
        await result.current.updateProvider(
          createProvider({
            id: "my-or",
            settingsConfig: { models: [{ id: "kept" }, { id: "new" }] },
          }),
        );
      });

      expect(openclawApiSetModelCatalogMock).not.toHaveBeenCalled();
    },
  );

  it("does not show backup details when setting OpenClaw default model", async () => {
    openclawApiSetDefaultModelMock.mockResolvedValueOnce({
      backupPath: "/tmp/openclaw-backup.json5",
      warnings: [],
    });

    const { wrapper } = createWrapper();
    const provider = createProvider({
      settingsConfig: {
        models: [{ id: "gpt-4.1" }, { id: "gpt-4.1-mini" }],
      },
    });

    const { result } = renderHook(() => useProviderActions("openclaw"), {
      wrapper,
    });

    await act(async () => {
      await result.current.setAsDefaultModel(provider);
    });

    expect(openclawApiSetDefaultModelMock).toHaveBeenCalledWith({
      primary: "provider-1/gpt-4.1",
      fallbacks: ["provider-1/gpt-4.1-mini"],
    });
    expect(toastSuccessMock).toHaveBeenCalledTimes(1);
    expect(toastSuccessMock.mock.calls[0]?.[1]).toEqual({ closeButton: true });
  });

  it("uses the model picked in the menu as the OpenClaw primary", async () => {
    openclawApiSetDefaultModelMock.mockResolvedValueOnce({ warnings: [] });
    const { wrapper } = createWrapper();
    const provider = createProvider({
      settingsConfig: {
        models: [{ id: "gpt-4.1" }, { id: "gpt-4.1-mini" }],
      },
    });
    const { result } = renderHook(() => useProviderActions("openclaw"), {
      wrapper,
    });

    await act(async () => {
      await result.current.setAsDefaultModel(provider, "gpt-4.1-mini");
    });

    expect(openclawApiSetDefaultModelMock).toHaveBeenCalledWith({
      primary: "provider-1/gpt-4.1-mini",
      fallbacks: ["provider-1/gpt-4.1"],
    });
  });

  it("writes OpenCode's top-level model as <provider>/<model>", async () => {
    providersApiSetOpenCodeDefaultModelMock.mockResolvedValueOnce(undefined);
    const { wrapper } = createWrapper();
    const provider = createProvider({
      settingsConfig: {
        npm: "@ai-sdk/openai-compatible",
        models: { "m-1": {}, "m-2": {} },
      },
    });
    const { result } = renderHook(() => useProviderActions("opencode"), {
      wrapper,
    });

    await act(async () => {
      await result.current.setAsDefaultModel(provider, "m-2");
    });
    expect(providersApiSetOpenCodeDefaultModelMock).toHaveBeenCalledWith(
      "provider-1/m-2",
    );

    await act(async () => {
      await result.current.setAsDefaultModel(provider, "gone");
    });
    expect(providersApiSetOpenCodeDefaultModelMock).toHaveBeenCalledTimes(1);
    expect(toastErrorMock).toHaveBeenCalled();
  });
});
