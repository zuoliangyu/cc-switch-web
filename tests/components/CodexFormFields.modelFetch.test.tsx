import type { ComponentProps } from "react";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { FormProvider, useForm } from "react-hook-form";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { CodexFormFields } from "@/components/providers/forms/CodexFormFields";
import {
  copilotGetModels,
  copilotGetModelsForAccount,
  type CopilotModel,
  type CopilotModelOptions,
} from "@/lib/api/copilot";
import { fetchModelsForConfig, type FetchedModel } from "@/lib/api/model-fetch";

vi.mock("@/hooks/useGlobalProxy", () => ({
  useGlobalProxyUrl: () => ({ data: null }),
  useTestProxy: () => ({ mutate: vi.fn(), isPending: false }),
}));

vi.mock("@/lib/api/copilot", () => ({
  copilotGetModels: vi.fn(),
  copilotGetModelsForAccount: vi.fn(),
}));
vi.mock("@/lib/api/model-fetch", () => ({
  fetchModelsForConfig: vi.fn(),
  fetchXaiOauthModels: vi.fn(),
  modelFetchRequestHeaders: vi.fn(),
  showFetchModelsError: vi.fn(),
}));
vi.mock("sonner", () => ({
  toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));
vi.mock("@/components/providers/forms/CopilotAuthSection", () => ({
  CopilotAuthSection: () => null,
}));
vi.mock("@/components/providers/forms/XaiOAuthSection", () => ({
  XaiOAuthSection: () => null,
}));
vi.mock("@/components/providers/forms/shared", async (importOriginal) => {
  const actual =
    await importOriginal<
      typeof import("@/components/providers/forms/shared")
    >();
  return {
    ...actual,
    ModelDropdown: ({ models }: { models: FetchedModel[] }) => (
      <output data-testid="model-options">
        {models.map((model) => model.id).join(",")}
      </output>
    ),
  };
});

type Props = ComponentProps<typeof CodexFormFields>;
type ProviderKind = "copilot" | "xai" | "config";

function modelOptions(
  models: CopilotModel[],
  autoRoutingSupported = false,
): CopilotModelOptions {
  return { models, autoRoutingSupported };
}

function pendingModels() {
  let resolve!: (options: CopilotModelOptions) => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<CopilotModelOptions>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return {
    promise,
    resolve: (models: CopilotModel[]) => resolve(modelOptions(models)),
    reject,
  };
}

function advertisedModel(id = "model-1"): CopilotModel & FetchedModel {
  return {
    id,
    name: "Model One",
    vendor: "vendor",
    ownedBy: "vendor",
    model_picker_enabled: true,
    supported_endpoints: ["/responses"],
    context_window: 400_000,
  };
}

function makeProps(kind: ProviderKind): Props {
  return {
    isCopilotPreset: kind === "copilot",
    isCopilotAuthenticated: true,
    selectedGitHubAccountId: "github-account",
    isXaiOauthPreset: kind === "xai",
    isXaiOauthAuthenticated: true,
    selectedXaiAccountId: "xai-account",
    codexApiKey: "test-key",
    onApiKeyChange: vi.fn(),
    category: "third_party",
    shouldShowApiKeyLink: false,
    websiteUrl: "",
    shouldShowSpeedTest: false,
    codexBaseUrl: "https://example.com/v1",
    onBaseUrlChange: vi.fn(),
    isFullUrl: false,
    onFullUrlChange: vi.fn(),
    isEndpointModalOpen: false,
    onEndpointModalToggle: vi.fn(),
    autoSelect: false,
    onAutoSelectChange: vi.fn(),
    modelName: "model-1",
    onModelNameChange: vi.fn(),
    apiFormat: "openai_chat",
    onApiFormatChange: vi.fn(),
    promptCacheRouting: "auto",
    onPromptCacheRoutingChange: vi.fn(),
    catalogModels: [],
    onCatalogModelsChange: vi.fn(),
    speedTestEndpoints: [],
    customUserAgent: "",
    onCustomUserAgentChange: vi.fn(),
    proxyUrl: "",
    onProxyUrlChange: vi.fn(),
    localProxyHeadersOverride: "",
    onLocalProxyHeadersOverrideChange: vi.fn(),
    localProxyBodyOverride: "",
    onLocalProxyBodyOverrideChange: vi.fn(),
  };
}

function Harness(props: Props) {
  const form = useForm();
  return (
    <FormProvider {...form}>
      <CodexFormFields {...props} />
    </FormProvider>
  );
}

// 有模型列表时拉取按钮在列表标题上，拉到模型后变成「选择模型」并打开选择弹窗（上游 f7244745）
const fetchButton = () =>
  screen.getAllByRole("button", {
    name: /^providerForm\.(fetchModels|modelPicker\.title)$/,
    hidden: true,
  })[0];

describe("Codex model-fetch lifecycle", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.spyOn(console, "warn").mockImplementation(() => {});
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("fetches only models supporting the selected Copilot protocol", async () => {
    const responsesModel = advertisedModel("responses-model");
    const chatModel = {
      ...advertisedModel("chat-model"),
      supported_endpoints: ["/chat/completions"],
    };
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([responsesModel, chatModel]),
    );
    const props = {
      ...makeProps("copilot"),
      copilotApiFormat: "openai_chat" as const,
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());
    await waitFor(() => expect(fetchButton()).toBeEnabled());
    expect(props.onModelNameChange).toHaveBeenCalledWith("chat-model");
    expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
      expect.objectContaining({ model: "chat-model" }),
    ]);
  });

  it("discards a pending model list after the Copilot protocol changes", async () => {
    const pending = pendingModels();
    vi.mocked(copilotGetModelsForAccount).mockReturnValue(pending.promise);
    const props = makeProps("copilot");
    const { rerender } = render(<Harness {...props} />);
    fireEvent.click(fetchButton());
    rerender(<Harness {...props} copilotApiFormat="openai_chat" />);
    await act(async () => pending.resolve([advertisedModel()]));
    expect(props.onCatalogModelsChange).not.toHaveBeenCalled();
    expect(props.onModelNameChange).not.toHaveBeenCalled();
    expect(toast.success).not.toHaveBeenCalled();
  });

  it.each(["gpt-6-astra", "claude-model"])(
    "prefers an available GPT model without replacing a valid selection (%s)",
    async (currentModel) => {
      vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
        modelOptions([
          advertisedModel("claude-model"),
          advertisedModel("gpt-available"),
        ]),
      );
      const props = { ...makeProps("copilot"), modelName: currentModel };
      render(<Harness {...props} />);
      fireEvent.click(fetchButton());
      await waitFor(() => expect(fetchButton()).toBeEnabled());
      if (currentModel === "claude-model") {
        expect(props.onModelNameChange).not.toHaveBeenCalled();
      } else {
        expect(props.onModelNameChange).toHaveBeenCalledWith("gpt-available");
      }
    },
  );

  it("keeps Copilot filtering, applies reported prompt limits and selects a default model", async () => {
    vi.mocked(copilotGetModels).mockResolvedValue(
      modelOptions([
        advertisedModel(),
        {
          ...advertisedModel("messages-only"),
          supported_endpoints: ["/v1/messages"],
        },
      ]),
    );
    const props = {
      ...makeProps("copilot"),
      selectedGitHubAccountId: null,
      modelName: "unavailable",
      catalogModels: [{ model: "model-1", contextWindow: 200_000 }],
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(props.onModelNameChange).toHaveBeenCalledWith("model-1"),
    );
    expect(copilotGetModels).toHaveBeenCalledTimes(1);
    expect(copilotGetModelsForAccount).not.toHaveBeenCalled();
    expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
      expect.objectContaining({ model: "model-1", contextWindow: 400_000 }),
    ]);
  });

  it("publishes Auto from account capability metadata without attaching it to a concrete model", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([advertisedModel("gpt-auto-pool")], true),
    );
    const props = makeProps("copilot");
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());
    await waitFor(() =>
      expect(props.onCatalogModelsChange).toHaveBeenCalledWith(
        expect.arrayContaining([
          expect.objectContaining({ model: "copilot-fusion-auto" }),
          expect.objectContaining({ model: "gpt-auto-pool" }),
        ]),
      ),
    );
    expect(screen.getByTestId("model-options")).toHaveTextContent(
      "copilot-fusion-auto",
    );
  });

  it("does not replace a pinned Auto default model when refreshing", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([advertisedModel("gpt-available")], true),
    );
    const props = {
      ...makeProps("copilot"),
      modelName: "copilot-fusion-auto[1M]",
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());
    await waitFor(() => expect(props.onCatalogModelsChange).toHaveBeenCalled());
    expect(props.onModelNameChange).not.toHaveBeenCalled();
  });

  it("overrides stale managed metadata with live Copilot capabilities", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([
        {
          ...advertisedModel(),
          context_window: 922_000,
          supports_parallel_tool_calls: true,
          supports_vision: true,
          reasoning_effort: ["none", "low", "medium", "high", "xhigh"],
        },
      ]),
    );
    const props = {
      ...makeProps("copilot"),
      catalogModels: [
        {
          model: "model-1",
          contextWindow: 1_048_576,
          supportsParallelToolCalls: false,
          inputModalities: ["text"],
          reasoningLevels: ["max"],
          baseInstructions: "Keep me",
        },
      ],
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
        expect.objectContaining({
          model: "model-1",
          contextWindow: 922_000,
          supportsParallelToolCalls: true,
          inputModalities: ["text", "image"],
          reasoningLevels: ["none", "low", "medium", "high", "xhigh"],
          baseInstructions: "Keep me",
        }),
      ]),
    );
  });

  it("preserves existing managed metadata when Copilot omits it", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([
        {
          ...advertisedModel(),
          context_window: undefined,
        },
      ]),
    );
    const props = {
      ...makeProps("copilot"),
      catalogModels: [
        {
          model: "model-1",
          contextWindow: 222_000,
          supportsParallelToolCalls: true,
          inputModalities: ["text", "image"],
          reasoningLevels: ["high", "max"],
        },
      ],
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
        expect.objectContaining({
          model: "model-1",
          contextWindow: 222_000,
          supportsParallelToolCalls: true,
          inputModalities: ["text", "image"],
          reasoningLevels: ["high", "max"],
        }),
      ]),
    );
  });

  it.each([
    { vision: true, previous: undefined, expected: ["text", "image"] },
    { vision: true, previous: ["text"], expected: ["text", "image"] },
    {
      vision: true,
      previous: ["text", "image"],
      expected: ["text", "image"],
    },
    { vision: false, previous: undefined, expected: ["text"] },
    { vision: false, previous: ["text"], expected: ["text"] },
    { vision: false, previous: ["text", "image"], expected: ["text"] },
    { vision: undefined, previous: undefined, expected: undefined },
    { vision: undefined, previous: ["text"], expected: ["text"] },
    {
      vision: undefined,
      previous: ["text", "image"],
      expected: ["text", "image"],
    },
  ])(
    "maps Copilot vision=$vision with previous modalities=$previous",
    async ({ vision, previous, expected }) => {
      vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
        modelOptions([{ ...advertisedModel(), supports_vision: vision }]),
      );
      const props = {
        ...makeProps("copilot"),
        catalogModels: previous
          ? [{ model: "model-1", inputModalities: previous }]
          : [],
      };
      render(<Harness {...props} />);
      fireEvent.click(fetchButton());

      await waitFor(() => expect(fetchButton()).toBeEnabled());
      expect(props.onCatalogModelsChange).toHaveBeenCalledOnce();
      const [models] = vi.mocked(props.onCatalogModelsChange!).mock.calls[0];
      expect(models).toHaveLength(1);
      expect(models[0].model).toBe("model-1");
      expect(models[0].inputModalities).toEqual(expected);
      if (expected === undefined) {
        expect(models[0]).not.toHaveProperty("inputModalities");
      }
    },
  );

  it("clears stale reasoning levels when Copilot explicitly reports none", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([
        {
          ...advertisedModel(),
          reasoning_effort: [],
        },
      ]),
    );
    const props = {
      ...makeProps("copilot"),
      catalogModels: [
        {
          model: "model-1",
          reasoningLevels: ["high", "max"],
        },
      ],
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
        expect.objectContaining({
          model: "model-1",
          reasoningLevels: [],
        }),
      ]),
    );
  });
  // 上游 aab0ea57 / 17e20a59：空列表按原因提示，Codex 不提示手填 gpt-4.1 / gpt-4o
  it("explains an account without picker-enabled Copilot models", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(modelOptions([]));
    render(<Harness {...makeProps("copilot")} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(toast.info).toHaveBeenCalledWith("copilot.noPickerModels"),
    );
    expect(toast.success).not.toHaveBeenCalled();
  });

  // 上游 6da092fa：隐藏模型也能让账号支持 Auto，这时只提供虚拟 Auto 项、不提示「无可选模型」。
  it("offers only Auto when hidden account models provide zero-discount capability", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([], true),
    );
    const props = makeProps("copilot");
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
        expect.objectContaining({ model: "copilot-fusion-auto" }),
      ]),
    );
    expect(screen.getByTestId("model-options")).toHaveTextContent(
      "copilot-fusion-auto",
    );
    expect(toast.info).not.toHaveBeenCalled();
    expect(toast.success).not.toHaveBeenCalled();
  });

  it("keeps editable Auto catalog metadata when refreshing the model list", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([], true),
    );
    const props = {
      ...makeProps("copilot"),
      catalogModels: [
        {
          model: "copilot-fusion-auto[1M]",
          displayName: "My Auto route",
          contextWindow: 1_000_000,
          baseInstructions: "Custom Auto instructions",
          reasoningLevels: ["low", "high"],
          inputModalities: ["text", "image"],
        },
      ],
    };
    render(<Harness {...props} />);
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(props.onCatalogModelsChange).toHaveBeenCalledWith([
        expect.objectContaining({
          model: "copilot-fusion-auto",
          displayName: "My Auto route",
          contextWindow: 1_000_000,
          baseInstructions: "Custom Auto instructions",
          reasoningLevels: ["low", "high"],
          inputModalities: ["text", "image"],
        }),
      ]),
    );
  });

  it("Gemini Native 按 Gemini 的规则取模型，换协议后丢掉在途的旧列表", async () => {
    let resolveFetch!: (models: FetchedModel[]) => void;
    vi.mocked(fetchModelsForConfig).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveFetch = resolve;
        }),
    );
    const props = {
      ...makeProps("config"),
      apiFormat: "gemini_native" as const,
    };
    const { rerender } = render(<Harness {...props} />);
    fireEvent.click(fetchButton());
    expect(vi.mocked(fetchModelsForConfig).mock.calls[0][5]).toMatchObject({
      apiFormat: "google-generative-ai",
    });

    rerender(<Harness {...props} apiFormat="openai_responses" />);
    await act(async () => resolveFetch([advertisedModel("stale-model")]));
    expect(toast.info).not.toHaveBeenCalled();
    expect(screen.queryByText(/stale-model/)).toBeNull();

    vi.mocked(fetchModelsForConfig).mockResolvedValueOnce([]);
    await waitFor(() => expect(fetchButton()).toBeEnabled());
    fireEvent.click(fetchButton());
    await waitFor(() => expect(fetchModelsForConfig).toHaveBeenCalledTimes(2));
    expect(
      vi.mocked(fetchModelsForConfig).mock.calls[1][5]?.apiFormat,
    ).toBeUndefined();
  });

  it("explains Copilot models that do not support the selected format", async () => {
    vi.mocked(copilotGetModelsForAccount).mockResolvedValue(
      modelOptions([advertisedModel("responses-model")]),
    );
    render(
      <Harness
        {...makeProps("copilot")}
        copilotApiFormat={"openai_chat" as const}
      />,
    );
    fireEvent.click(fetchButton());

    await waitFor(() =>
      expect(toast.info).toHaveBeenCalledWith("copilot.noModelsForApiFormat"),
    );
    expect(toast.success).not.toHaveBeenCalled();
  });
});
