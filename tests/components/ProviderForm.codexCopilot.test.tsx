import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  ProviderForm,
  type ProviderFormProps,
} from "@/components/providers/forms/ProviderForm";
import { codexProviderPresets } from "@/config/codexProviderPresets";
import { createTestQueryClient } from "../utils/testQueryClient";
import { setSettings } from "../msw/state";

// Web 版的 Codex → GitHub Copilot 表单用例（上游 f9db9f70 的用例依赖草稿投影，Web 没有）。

const copilotModelsState = vi.hoisted(() => ({
  models: [] as Array<Record<string, unknown>>,
  autoRoutingSupported: false,
}));

vi.mock("@/lib/api/copilot", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api/copilot")>();
  return {
    ...actual,
    copilotGetModels: vi.fn(async () => ({
      models: copilotModelsState.models,
      autoRoutingSupported: copilotModelsState.autoRoutingSupported,
    })),
    copilotGetModelsForAccount: vi.fn(async () => ({
      models: copilotModelsState.models,
      autoRoutingSupported: copilotModelsState.autoRoutingSupported,
    })),
  };
});
vi.mock("sonner", () => ({
  toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));

vi.mock("@/components/JsonEditor", () => ({
  default: ({ value }: { value: string }) => (
    <textarea readOnly value={value} />
  ),
}));
vi.mock("@/components/providers/forms/hooks", async (importOriginal) => ({
  ...(await importOriginal<
    typeof import("@/components/providers/forms/hooks")
  >()),
  useManagedAuth: () => ({ isAuthenticated: true, accounts: [] }),
}));
vi.mock("@/components/providers/forms/CopilotAuthSection", () => ({
  CopilotAuthSection: ({
    selectedAccountId,
    onAccountSelect,
  }: {
    selectedAccountId?: string | null;
    onAccountSelect?: (accountId: string | null) => void;
  }) => (
    <>
      <output data-testid="selected-copilot-account">
        {selectedAccountId ?? "default"}
      </output>
      <button
        type="button"
        onClick={() => onAccountSelect?.("copilot-account")}
      >
        select-copilot-account
      </button>
    </>
  ),
}));
vi.mock("@/components/providers/forms/ProviderPresetSelector", () => ({
  ProviderPresetSelector: ({
    onPresetChange,
  }: {
    onPresetChange: (id: string) => void;
  }) => (
    <button
      type="button"
      onClick={() =>
        onPresetChange(
          `codex-${codexProviderPresets.findIndex(
            (preset) => preset.providerType === "github_copilot",
          )}`,
        )
      }
    >
      choose-copilot
    </button>
  ),
}));

function renderForm(initialData?: ProviderFormProps["initialData"]) {
  setSettings({ commonConfigConfirmed: true });
  const onSubmit = vi.fn<ProviderFormProps["onSubmit"]>();
  render(
    <QueryClientProvider client={createTestQueryClient()}>
      <ProviderForm
        appId="codex"
        initialData={initialData}
        submitLabel="save-provider"
        onSubmit={onSubmit}
        onCancel={vi.fn()}
      />
    </QueryClientProvider>,
  );
  return onSubmit;
}

describe("Codex GitHub Copilot provider form", () => {
  it("saves the Copilot preset keyless with the managed account binding", async () => {
    const onSubmit = renderForm();
    fireEvent.click(screen.getByRole("button", { name: "choose-copilot" }));

    // 托管账号：不填 API Key 和端点，挂 Copilot 账号选择
    expect(document.getElementById("codexApiKey")).toBeNull();
    expect(document.getElementById("codexBaseUrl")).toBeNull();
    fireEvent.click(
      screen.getByRole("button", { name: "select-copilot-account" }),
    );
    expect(screen.getByTestId("selected-copilot-account")).toHaveTextContent(
      "copilot-account",
    );

    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.meta).toMatchObject({
      providerType: "github_copilot",
      authBinding: {
        source: "managed_account",
        authProvider: "github_copilot",
        accountId: "copilot-account",
      },
    });
    // 自动模式不写显式协议，由代理按模型能力选
    expect(submitted.meta?.codexCopilotApiFormat).toBeUndefined();
    expect(submitted.meta?.isFullUrl).toBeUndefined();
  });

  it("drops a legacy representative apiFormat and keeps unknown protocols", async () => {
    const preset = codexProviderPresets.find(
      (item) => item.providerType === "github_copilot",
    )!;
    const onSubmit = renderForm({
      name: "GitHub Copilot",
      category: "third_party",
      settingsConfig: { auth: {}, config: preset.config },
      meta: {
        providerType: "github_copilot",
        apiFormat: "openai_chat",
        codexCopilotApiFormat: "future_protocol",
        authBinding: {
          source: "managed_account",
          authProvider: "github_copilot",
          accountId: "saved-account",
        },
      },
    });

    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.meta?.apiFormat).toBeUndefined();
    // 新版本写下的协议原样保留，这一版按自动处理
    expect(submitted.meta?.codexCopilotApiFormat).toBe("future_protocol");
  });

  it("keeps an explicit Copilot protocol when editing a saved card", async () => {
    const preset = codexProviderPresets.find(
      (item) => item.providerType === "github_copilot",
    )!;
    const onSubmit = renderForm({
      name: "GitHub Copilot",
      category: "third_party",
      settingsConfig: { auth: {}, config: preset.config },
      meta: {
        providerType: "github_copilot",
        codexCopilotApiFormat: "openai_responses",
        authBinding: {
          source: "managed_account",
          authProvider: "github_copilot",
          accountId: "saved-account",
        },
      },
    });

    expect(screen.getByTestId("selected-copilot-account")).toHaveTextContent(
      "saved-account",
    );
    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.meta).toMatchObject({
      providerType: "github_copilot",
      codexCopilotApiFormat: "openai_responses",
    });
    // 托管 Copilot 不再存 apiFormat 代表值（上游 b4a07943）
    expect(submitted.meta?.apiFormat).toBeUndefined();
  });

  // 以下照上游 6da092fa：Copilot 虚拟 Auto 模型作为默认模型。
  describe("Copilot Auto default model", () => {
    // 测试环境的 t() 返回原始 key。
    const DEFAULT_MODEL_PLACEHOLDER = "codexConfig.defaultModelPlaceholder";
    beforeEach(() => {
      copilotModelsState.models = [];
      copilotModelsState.autoRoutingSupported = false;
    });

    const chooseCopilot = () => {
      const onSubmit = renderForm();
      fireEvent.click(screen.getByRole("button", { name: "choose-copilot" }));
      return onSubmit;
    };

    it("setting the first catalog row to the virtual model makes it the default model and saves without strategy meta", async () => {
      const onSubmit = chooseCopilot();
      fireEvent.change(screen.getByDisplayValue("gpt-6-astra"), {
        target: { value: "copilot-fusion-auto" },
      });

      // 虚拟模型：默认模型输入框出现，用户随时能从这里改回具体模型。
      expect(
        screen.getByPlaceholderText(DEFAULT_MODEL_PLACEHOLDER),
      ).toHaveDisplayValue("copilot-fusion-auto");
      // 「不在列表」提示不出现：能力标记会让发布目录带上虚拟项。
      expect(
        screen.queryByText(/codexConfig\.defaultModelNotInList/),
      ).not.toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
      await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));

      const saved = onSubmit.mock.calls[0][0];
      expect(
        Object.keys((saved.meta ?? {}) as Record<string, unknown>),
      ).not.toContain("copilotModelSelection");
      const parsedConfig = JSON.parse(saved.settingsConfig);
      expect(parsedConfig.config).toContain('model = "copilot-fusion-auto"');
      expect(parsedConfig.modelCatalog.models[0].model).toBe(
        "copilot-fusion-auto",
      );
    });

    it("switching the default model from the virtual model to a concrete slug saves that slug", async () => {
      const onSubmit = chooseCopilot();
      fireEvent.change(screen.getByDisplayValue("gpt-6-astra"), {
        target: { value: "copilot-fusion-auto" },
      });

      const defaultModelInput = screen.getByPlaceholderText(
        DEFAULT_MODEL_PLACEHOLDER,
      );
      fireEvent.change(defaultModelInput, { target: { value: "gpt-5.5" } });

      fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
      await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
      const parsedConfig = JSON.parse(onSubmit.mock.calls[0][0].settingsConfig);
      expect(parsedConfig.config).toContain('model = "gpt-5.5"');
      expect(parsedConfig.config).not.toContain(
        'model = "copilot-fusion-auto"',
      );
    });

    it.each(["copilot-fusion-auto", "copilot-fusion-auto[1M]"])(
      "fetch-models does not rewrite a virtual default model (%s)",
      async (virtualModel) => {
        copilotModelsState.models = [
          {
            id: "gpt-6-astra",
            supported_endpoints: ["/responses", "/chat/completions"],
          },
        ];
        chooseCopilot();
        fireEvent.change(screen.getByDisplayValue("gpt-6-astra"), {
          target: { value: virtualModel },
        });

        const fetchButton = () =>
          screen.getAllByRole("button", {
            name: /^providerForm\.(fetchModels|modelPicker\.title)$/,
            hidden: true,
          })[0];
        fireEvent.click(fetchButton());
        await waitFor(() => expect(fetchButton()).toBeEnabled());

        // 刷新列表不能把默认模型自动改写成具体 slug——那会静默换掉用户的选择。
        // 带 [1M] 标记的写法与干净 id 算同一个虚拟模型。
        expect(
          screen.getByPlaceholderText(DEFAULT_MODEL_PLACEHOLDER),
        ).toHaveDisplayValue(virtualModel);
      },
    );
  });
});
