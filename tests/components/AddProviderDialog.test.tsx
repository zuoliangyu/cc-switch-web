import { useEffect } from "react";
import { createPortal } from "react-dom";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { hasUnsavedChanges } from "@/lib/unsavedChanges";
import { AddProviderDialog } from "@/components/providers/AddProviderDialog";
import type { ProviderFormValues } from "@/components/providers/forms/ProviderForm";
import { usePresetStep } from "@/components/providers/forms/presetStep";

vi.mock("@/components/ui/dialog", () => ({
  Dialog: ({ children }: { children: React.ReactNode }) => (
    <div>{children}</div>
  ),
  DialogContent: ({ children }: { children: React.ReactNode }) => (
    <div>{children}</div>
  ),
  DialogHeader: ({ children }: { children: React.ReactNode }) => (
    <div>{children}</div>
  ),
  DialogTitle: ({ children }: { children: React.ReactNode }) => (
    <h1>{children}</h1>
  ),
  DialogDescription: ({ children }: { children: React.ReactNode }) => (
    <p>{children}</p>
  ),
  DialogFooter: ({ children }: { children: React.ReactNode }) => (
    <div>{children}</div>
  ),
}));

let mockFormValues: ProviderFormValues;
let mockHasPresetSelector = false;
let submittingCallbacks: Array<(submitting: boolean) => void> = [];
let stackLayoutCallbacks: Array<(stackLayout: boolean) => void> = [];
let universalProps: {
  onUniversalPresetSelect?: unknown;
  onManageUniversalProviders?: unknown;
} = {};

vi.mock("@/components/providers/forms/ProviderForm", () => ({
  ProviderForm: ({
    onSubmit,
    onSubmittingChange,
    onStackLayoutChange,
    onManageAuthAccounts,
    onUniversalPresetSelect,
    onManageUniversalProviders,
  }: {
    onSubmit: (values: ProviderFormValues) => void;
    onSubmittingChange?: (submitting: boolean) => void;
    onStackLayoutChange?: (stackLayout: boolean) => void;
    onManageAuthAccounts?: (target: "codex_oauth") => void;
    onUniversalPresetSelect?: unknown;
    onManageUniversalProviders?: unknown;
  }) => {
    const presetStep = usePresetStep();
    const registerSelector = presetStep?.registerSelector;
    universalProps = { onUniversalPresetSelect, onManageUniversalProviders };
    useEffect(() => {
      if (mockHasPresetSelector) return registerSelector?.();
    }, [registerSelector]);
    useEffect(() => {
      if (onSubmittingChange) {
        submittingCallbacks.push(onSubmittingChange);
      }
    }, [onSubmittingChange]);
    useEffect(() => {
      if (onStackLayoutChange) {
        stackLayoutCallbacks.push(onStackLayoutChange);
      }
    }, [onStackLayoutChange]);
    return (
      <form
        id="provider-form"
        onSubmit={(event) => {
          event.preventDefault();
          onSubmit(mockFormValues);
        }}
      >
        {mockHasPresetSelector && presetStep?.step === "pick" && presetStep.host
          ? createPortal(
              <button type="button" onClick={() => presetStep.setStep("form")}>
                pick-preset
              </button>,
              presetStep.host,
            )
          : null}
        <button
          type="button"
          onClick={() => onManageAuthAccounts?.("codex_oauth")}
        >
          manage-auth
        </button>
      </form>
    );
  },
}));

vi.mock("@/components/providers/AuthSettingsPanel", () => ({
  AuthSettingsPanel: ({ target }: { target: string | null }) =>
    target ? (
      <div data-testid="auth-settings-panel">
        {target}
        <button type="button" role="switch" aria-checked="false">
          auth-switch
        </button>
      </div>
    ) : null,
}));

describe("AddProviderDialog", () => {
  beforeEach(() => {
    mockHasPresetSelector = false;
    submittingCallbacks = [];
    stackLayoutCallbacks = [];
    universalProps = {};
    mockFormValues = {
      name: "Test Provider",
      websiteUrl: "https://provider.example.com",
      settingsConfig: JSON.stringify({ env: {}, config: {} }),
      meta: {
        custom_endpoints: {
          "https://api.new-endpoint.com": {
            url: "https://api.new-endpoint.com",
            addedAt: 1,
          },
        },
      },
    };
  });

  it("显示预设填写提示并收紧顶部间距", async () => {
    const { container } = render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="claude"
        onSubmit={vi.fn()}
      />,
    );

    // 表单里没有预设选择器（ProviderForm 是替身）：编辑视图到了直接进第 2 步
    expect(
      await screen.findByText("provider.addFooterHint"),
    ).toBeInTheDocument();
    expect(container.ownerDocument.querySelector(".pt-3")).not.toBeNull();
  });

  it("使用 ProviderForm 返回的自定义端点", async () => {
    const handleSubmit = vi.fn().mockResolvedValue(undefined);
    const handleOpenChange = vi.fn();

    render(
      <AddProviderDialog
        open
        onOpenChange={handleOpenChange}
        appId="claude"
        onSubmit={handleSubmit}
      />,
    );

    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
    fireEvent.click(screen.getByRole("button", { name: "common.add" }));

    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));

    const submitted = handleSubmit.mock.calls[0][0];
    expect(submitted.meta?.custom_endpoints).toEqual(
      mockFormValues.meta?.custom_endpoints,
    );
    expect(handleOpenChange).toHaveBeenCalledWith(false);
  });

  it.each([
    ["绑了 xAI 账号时新建一张卡", "user-a", undefined],
    ["不绑账号时补回固定的种子卡", undefined, true],
  ] as const)("Grok Official：%s", async (_label, accountId, ensureSeed) => {
    const handleSubmit = vi.fn().mockResolvedValue(undefined);
    mockFormValues = {
      name: "Grok Official",
      websiteUrl: "https://x.ai/grok",
      settingsConfig: JSON.stringify({ config: "" }),
      presetId: "grokbuild-official",
      presetCategory: "official",
      meta: accountId
        ? {
            authBinding: {
              source: "managed_account",
              authProvider: "xai_oauth",
              accountId,
            },
          }
        : undefined,
    };

    render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="grokbuild"
        onSubmit={handleSubmit}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "common.add" }));
    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));
    // Web 只在要补种子卡时带这个字段（上游写 false）
    expect(handleSubmit.mock.calls[0][0].ensureGrokBuildOfficialSeed).toBe(
      ensureSeed,
    );
  });

  it.each([
    ["绑了 ChatGPT 账号时新建一张卡", "account-a", undefined],
    ["不绑账号时补回固定的种子卡", undefined, true],
  ] as const)("Codex Official：%s", async (_label, accountId, ensureSeed) => {
    const handleSubmit = vi.fn().mockResolvedValue(undefined);
    mockFormValues = {
      name: accountId ? "user@example.com" : "OpenAI Official",
      websiteUrl: "https://chatgpt.com/codex",
      settingsConfig: JSON.stringify({ auth: {}, config: "" }),
      presetId: "codex-0",
      presetCategory: "official",
      meta: accountId
        ? {
            authBinding: {
              source: "managed_account",
              authProvider: "codex_oauth",
              accountId,
            },
          }
        : undefined,
    };

    render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="codex"
        onSubmit={handleSubmit}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "common.add" }));
    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));
    expect(handleSubmit.mock.calls[0][0].ensureCodexOfficialSeed).toBe(
      ensureSeed,
    );
  });

  it("在缺少自定义端点时回退到配置中的 baseUrl", async () => {
    const handleSubmit = vi.fn().mockResolvedValue(undefined);

    mockFormValues = {
      name: "Base URL Provider",
      websiteUrl: "",
      settingsConfig: JSON.stringify({
        env: { ANTHROPIC_BASE_URL: "https://claude.base" },
        config: {},
      }),
    };

    render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="claude"
        onSubmit={handleSubmit}
      />,
    );

    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
    fireEvent.click(screen.getByRole("button", { name: "common.add" }));

    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));

    const submitted = handleSubmit.mock.calls[0][0];
    expect(submitted.meta?.custom_endpoints).toEqual({
      "https://claude.base": {
        url: "https://claude.base",
        addedAt: expect.any(Number),
        lastUsed: undefined,
      },
    });
  });

  it("从 Grok Build config.toml 提取自定义端点", async () => {
    const handleSubmit = vi.fn().mockResolvedValue(undefined);
    mockFormValues = {
      name: "Grok Relay",
      websiteUrl: "",
      settingsConfig: JSON.stringify({
        config: `[models]
default = "grok-4.5"

[model."grok-4.5"]
model = "grok-4.5"
base_url = "https://grok.example.com/v1"
name = "Grok Relay"
api_key = "secret"
api_backend = "responses"
context_window = 500000
`,
      }),
    };

    render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="grokbuild"
        onSubmit={handleSubmit}
      />,
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
    fireEvent.click(screen.getByRole("button", { name: "common.add" }));

    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));
    expect(handleSubmit.mock.calls[0][0].meta?.custom_endpoints).toEqual({
      "https://grok.example.com/v1": {
        url: "https://grok.example.com/v1",
        addedAt: expect.any(Number),
        lastUsed: undefined,
      },
    });
  });

  it("Grok Build 官方预设走现有 seed 流程", async () => {
    const handleSubmit = vi.fn().mockResolvedValue(undefined);
    mockFormValues = {
      name: "Grok Official",
      websiteUrl: "https://x.ai/grok",
      settingsConfig: JSON.stringify({ config: "" }),
      presetId: "grokbuild-official",
      presetCategory: "official",
    };

    render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="grokbuild"
        onSubmit={handleSubmit}
      />,
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
    fireEvent.click(screen.getByRole("button", { name: "common.add" }));

    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));
    expect(handleSubmit.mock.calls[0][0].ensureGrokBuildOfficialSeed).toBe(
      true,
    );
  });
  it("先选预设再填写，第 2 步的返回回到选预设", async () => {
    mockHasPresetSelector = true;
    const onOpenChange = vi.fn();
    render(
      <AddProviderDialog
        open
        onOpenChange={onOpenChange}
        appId="claude"
        onSubmit={vi.fn()}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "pick-preset" }));
    expect(
      screen.getByRole("button", { name: "common.add" }),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "providerPreset.backToPick" }),
    );
    expect(
      screen.getByRole("button", { name: "pick-preset" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "common.add" }),
    ).not.toBeInTheDocument();
    expect(onOpenChange).not.toHaveBeenCalled();

    // 第 1 步的返回关掉添加页
    fireEvent.click(
      screen.getByRole("button", { name: "provider.backToList" }),
    );
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("表单里的「添加或管理账号」打开授权中心，返回先关它、不离开表单", async () => {
    const onOpenChange = vi.fn();
    render(
      <AddProviderDialog
        open
        onOpenChange={onOpenChange}
        appId="codex"
        onSubmit={vi.fn()}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "manage-auth" }));
    expect(screen.getByTestId("auth-settings-panel")).toHaveTextContent(
      "codex_oauth",
    );

    // 授权中心渲染在表单面板外面，里面的开关不算表单的未保存改动
    fireEvent.click(screen.getByRole("switch", { name: "auth-switch" }));
    expect(hasUnsavedChanges()).toBe(false);

    fireEvent.click(
      screen.getByRole("button", { name: "providerPreset.backToPick" }),
    );
    expect(screen.queryByTestId("auth-settings-panel")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "manage-auth" })).toBeVisible();
    expect(onOpenChange).not.toHaveBeenCalled();
  });

  it("clears the nested auth panel before the dialog reopens", async () => {
    const props = {
      onOpenChange: vi.fn(),
      appId: "codex" as const,
      onSubmit: vi.fn(),
    };
    const { rerender } = render(<AddProviderDialog open {...props} />);

    fireEvent.click(await screen.findByRole("button", { name: "manage-auth" }));
    expect(screen.getByTestId("auth-settings-panel")).toHaveTextContent(
      "codex_oauth",
    );

    rerender(<AddProviderDialog open={false} {...props} />);
    rerender(<AddProviderDialog open {...props} />);

    await waitFor(() => {
      expect(
        screen.queryByTestId("auth-settings-panel"),
      ).not.toBeInTheDocument();
    });
  });

  it("只有能接收统一供应商的应用才拿到统一预设入口", async () => {
    const { rerender } = render(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="omp"
        onSubmit={vi.fn()}
      />,
    );
    await screen.findByRole("button", { name: "common.add" });
    expect(universalProps.onUniversalPresetSelect).toBeUndefined();
    expect(universalProps.onManageUniversalProviders).toBeUndefined();

    rerender(
      <AddProviderDialog
        open
        onOpenChange={vi.fn()}
        appId="claude"
        onSubmit={vi.fn()}
      />,
    );
    await waitFor(() =>
      expect(universalProps.onUniversalPresetSelect).toBeTypeOf("function"),
    );
    expect(universalProps.onManageUniversalProviders).toBeTypeOf("function");
  });

  // 上游 9b6a9a0b：表单回报的聚合布局 / 提交中只属于当前会话，换应用或重新打开不残留
  it("resets stackLayout and submitting state when switching appId or reopening", async () => {
    const props = {
      onOpenChange: vi.fn(),
      onSubmit: vi.fn(),
    };
    const { rerender } = render(
      <AddProviderDialog open appId="codex" {...props} />,
    );

    const addButton = await screen.findByRole("button", { name: "common.add" });
    await waitFor(() => expect(stackLayoutCallbacks.length).toBeGreaterThan(0));

    act(() => {
      stackLayoutCallbacks.at(-1)?.(true);
      submittingCallbacks.at(-1)?.(true);
    });
    expect(screen.getByText("provider.formSubtitleStack")).toBeInTheDocument();
    expect(addButton).toBeDisabled();

    rerender(<AddProviderDialog open appId="gemini" {...props} />);
    await waitFor(() =>
      expect(
        screen.queryByText("provider.formSubtitleStack"),
      ).not.toBeInTheDocument(),
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );

    act(() => submittingCallbacks.at(-1)?.(true));
    expect(screen.getByRole("button", { name: "common.add" })).toBeDisabled();

    rerender(<AddProviderDialog open={false} appId="gemini" {...props} />);
    rerender(<AddProviderDialog open appId="gemini" {...props} />);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "common.add" })).toBeEnabled(),
    );
  });

  it("does not close a newly opened dialog when a previous app save resolves late", async () => {
    let resolveSave!: () => void;
    const handleSubmit = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        }),
    );
    const handleOpenChange = vi.fn();

    const { rerender } = render(
      <AddProviderDialog
        open
        onOpenChange={handleOpenChange}
        appId="codex"
        onSubmit={handleSubmit}
      />,
    );

    const addButton = await screen.findByRole("button", { name: "common.add" });
    await waitFor(() => expect(addButton).toBeEnabled());
    fireEvent.click(addButton);
    await waitFor(() => expect(handleSubmit).toHaveBeenCalledTimes(1));

    rerender(
      <AddProviderDialog
        open={false}
        onOpenChange={handleOpenChange}
        appId="codex"
        onSubmit={handleSubmit}
      />,
    );
    rerender(
      <AddProviderDialog
        open
        onOpenChange={handleOpenChange}
        appId="gemini"
        onSubmit={handleSubmit}
      />,
    );
    handleOpenChange.mockClear();

    await act(async () => {
      resolveSave();
    });

    expect(handleOpenChange).not.toHaveBeenCalled();
  });
});
