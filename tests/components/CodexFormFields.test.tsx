import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { useState, type ReactNode } from "react";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CodexFormFields } from "@/components/providers/forms/CodexFormFields";
import type {
  CodexApiFormat,
  CodexCatalogModel,
  CodexChatReasoning,
} from "@/types";
import { http, HttpResponse } from "msw";
import { server } from "../msw/server";

const fetchXaiOauthModelsMock = vi.hoisted(() => vi.fn());
const fetchModelsForConfigMock = vi.hoisted(() => vi.fn());

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

vi.mock("sonner", () => ({
  toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() },
}));
vi.mock("@/hooks/useGlobalProxy", () => ({
  useGlobalProxyUrl: () => ({ data: null }),
  useTestProxy: () => ({ mutate: vi.fn(), isPending: false }),
}));

vi.mock("@/components/ui/form", () => ({
  FormLabel: ({ children }: { children: ReactNode }) => (
    <label>{children}</label>
  ),
}));

vi.mock("@/lib/api/model-fetch", () => ({
  fetchModelsForConfig: fetchModelsForConfigMock,
  fetchXaiOauthModels: fetchXaiOauthModelsMock,
  // 取模型带上 Header 覆盖（上游 315aeda7）：测试里按 JSON 原样解析
  modelFetchRequestHeaders: (json: string) =>
    json.trim() ? (JSON.parse(json) as Record<string, string>) : undefined,
  showFetchModelsError: vi.fn(),
}));

vi.mock("@/components/providers/forms/XaiOAuthSection", () => ({
  XaiOAuthSection: ({ selectedAccountId }: { selectedAccountId?: string }) => (
    <div data-testid="xai-oauth-account">{selectedAccountId}</div>
  ),
}));

vi.mock("@/components/providers/forms/shared", async (importOriginal) => ({
  ...(await importOriginal<
    typeof import("@/components/providers/forms/shared")
  >()),
  ApiKeySection: () => <div data-testid="api-key-field" />,
  EndpointField: () => <div data-testid="endpoint-field" />,
}));

function renderXaiOauthFields() {
  render(
    <CodexFormFields
      proxyUrl=""
      onProxyUrlChange={vi.fn()}
      isXaiOauthPreset
      isXaiOauthAuthenticated
      selectedXaiAccountId="xai-account"
      codexApiKey=""
      onApiKeyChange={vi.fn()}
      category="third_party"
      shouldShowApiKeyLink
      websiteUrl="https://x.ai/grok"
      shouldShowSpeedTest
      codexBaseUrl="https://api.x.ai/v1"
      onBaseUrlChange={vi.fn()}
      isFullUrl={false}
      onFullUrlChange={vi.fn()}
      isEndpointModalOpen={false}
      onEndpointModalToggle={vi.fn()}
      autoSelect={false}
      onAutoSelectChange={vi.fn()}
      apiFormat="openai_responses"
      onApiFormatChange={vi.fn()}
      promptCacheRouting="auto"
      onPromptCacheRoutingChange={vi.fn()}
      modelName="grok-4.5"
      onModelNameChange={vi.fn()}
      speedTestEndpoints={[]}
      customUserAgent=""
      onCustomUserAgentChange={vi.fn()}
      localProxyHeadersOverride=""
      onLocalProxyHeadersOverrideChange={vi.fn()}
      localProxyBodyOverride=""
      onLocalProxyBodyOverrideChange={vi.fn()}
    />,
  );
}

describe("CodexFormFields", () => {
  // 上游 e8bfa2ab / 166d6e81 / 2ef23b3f：卡上的「保留官方 Fast 档」换成模型列表每行的
  // Fast / Lite 下拉，只给原生 Responses，Copilot 不显示。
  describe("per-model Fast and Lite", () => {
    function renderTierForm({
      apiFormat = "openai_responses",
      catalogModels,
      onCatalogModelsChange = vi.fn(),
      isCopilotPreset = false,
      isXaiOauthPreset = false,
    }: {
      apiFormat?: CodexApiFormat;
      catalogModels: CodexCatalogModel[];
      onCatalogModelsChange?: ReturnType<typeof vi.fn>;
      isCopilotPreset?: boolean;
      isXaiOauthPreset?: boolean;
    }) {
      return render(
        <CodexFormFields
          proxyUrl=""
          onProxyUrlChange={vi.fn()}
          codexApiKey="sk-test"
          onApiKeyChange={vi.fn()}
          category="third_party"
          shouldShowApiKeyLink={false}
          websiteUrl="https://example.com"
          shouldShowSpeedTest
          codexBaseUrl="https://relay.example/v1"
          onBaseUrlChange={vi.fn()}
          isFullUrl={false}
          onFullUrlChange={vi.fn()}
          isEndpointModalOpen={false}
          onEndpointModalToggle={vi.fn()}
          autoSelect={false}
          onAutoSelectChange={vi.fn()}
          apiFormat={apiFormat}
          onApiFormatChange={vi.fn()}
          isCopilotPreset={isCopilotPreset}
          isXaiOauthPreset={isXaiOauthPreset}
          promptCacheRouting="auto"
          onPromptCacheRoutingChange={vi.fn()}
          modelName="gpt-5.5"
          onModelNameChange={vi.fn()}
          catalogModels={catalogModels}
          onCatalogModelsChange={onCatalogModelsChange}
          speedTestEndpoints={[]}
          customUserAgent=""
          onCustomUserAgentChange={vi.fn()}
          localProxyHeadersOverride=""
          onLocalProxyHeadersOverrideChange={vi.fn()}
          localProxyBodyOverride=""
          onLocalProxyBodyOverrideChange={vi.fn()}
        />,
      );
    }

    beforeEach(() => {
      // jsdom 没有 scrollIntoView，Radix 下拉打开时会调。
      Element.prototype.scrollIntoView = vi.fn();
    });

    it("only shows the row selects on native Responses and not for Copilot", () => {
      const responses = renderTierForm({
        catalogModels: [{ model: "gpt-5.5" }],
      });
      const fast = screen.getByRole("combobox", {
        name: "codexConfig.catalogFastLabel",
      });
      const lite = screen.getByRole("combobox", {
        name: "codexConfig.catalogLiteLabel",
      });
      expect(fast).toHaveTextContent("codexConfig.tierDefaultOff");
      expect(lite).toHaveTextContent("codexConfig.tierDefaultOff");
      expect(
        screen.queryByRole("switch", {
          name: "codexConfig.officialSpeedTiersLabel",
        }),
      ).toBeNull();
      responses.unmount();

      const chat = renderTierForm({
        apiFormat: "openai_chat",
        catalogModels: [{ model: "gpt-5.5" }],
      });
      expect(
        screen.queryByRole("combobox", {
          name: "codexConfig.catalogFastLabel",
        }),
      ).toBeNull();
      chat.unmount();

      renderTierForm({
        isCopilotPreset: true,
        catalogModels: [{ model: "gpt-5.5", fast: true, lite: true }],
      });
      expect(
        screen.queryByRole("combobox", {
          name: "codexConfig.catalogFastLabel",
        }),
      ).toBeNull();
      expect(
        screen.queryByRole("combobox", {
          name: "codexConfig.catalogLiteLabel",
        }),
      ).toBeNull();
    });

    it("shows stored values and updates the selected row", async () => {
      const user = userEvent.setup();
      const onCatalogModelsChange = vi.fn();
      renderTierForm({
        catalogModels: [{ model: "model-1", fast: true, lite: true }],
        onCatalogModelsChange,
      });
      expect(
        screen.getByRole("combobox", { name: "codexConfig.catalogFastLabel" }),
      ).toHaveTextContent("codexConfig.tierEnabled");

      await user.click(
        screen.getByRole("combobox", { name: "codexConfig.catalogLiteLabel" }),
      );
      await user.click(
        await screen.findByRole("option", { name: "codexConfig.tierDisabled" }),
      );
      expect(onCatalogModelsChange).toHaveBeenLastCalledWith(
        expect.arrayContaining([
          expect.objectContaining({
            model: "model-1",
            fast: true,
            lite: false,
          }),
        ]),
      );

      await user.click(
        screen.getByRole("combobox", { name: "codexConfig.catalogFastLabel" }),
      );
      await user.click(
        await screen.findByRole("option", {
          name: "codexConfig.tierDefaultOff",
        }),
      );
      const last = onCatalogModelsChange.mock.calls.at(-1)?.[0];
      expect(last?.[0]?.fast).toBeUndefined();
    });

    // 上游 ff0d1c434：每行的工具模式，不选就不写这个键。
    it("sets and resets the tool mode of a row", async () => {
      const user = userEvent.setup();
      const onCatalogModelsChange = vi.fn();
      renderTierForm({
        catalogModels: [{ model: "model-1" }],
        onCatalogModelsChange,
      });
      const box = screen.getByRole("combobox", {
        name: "codexConfig.catalogToolModeLabel",
      });
      expect(box).toHaveTextContent("codexConfig.toolModeDefault");
      await user.click(box);
      await user.click(
        await screen.findByRole("option", { name: "codexConfig.toolModeCode" }),
      );
      expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
        expect.objectContaining({
          model: "model-1",
          toolMode: "code_mode_only",
        }),
      ]);
      await user.click(box);
      await user.click(
        await screen.findByRole("option", {
          name: "codexConfig.toolModeDefault",
        }),
      );
      expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
        expect.objectContaining({ model: "model-1", toolMode: undefined }),
      ]);
    });

    // 转换协议、Copilot 不认它；xAI 登录经路由会丢掉 Code Mode 用的自定义工具。
    it.each([
      { apiFormat: "openai_chat" as const },
      { apiFormat: "gemini_native" as const },
      { isCopilotPreset: true },
      { isXaiOauthPreset: true },
    ])("hides the tool mode for %o", (overrides) => {
      renderTierForm({
        catalogModels: [{ model: "model-1", toolMode: "code_mode_only" }],
        ...overrides,
      });
      expect(
        screen.queryByRole("combobox", {
          name: "codexConfig.catalogToolModeLabel",
        }),
      ).toBeNull();
    });

    // 上游 688d208d8（#7688）：glm-5.3 行改名成 glm-5.3-flash 后沿用了它隐藏的 ["text"]，
    // Codex 拦下图片，界面上又没有改回来的地方。
    it("drops the hidden image-input declaration when the row's model changes", async () => {
      const onCatalogModelsChange = vi.fn();
      renderTierForm({
        catalogModels: [{ model: "glm-5.3", inputModalities: ["text"] }],
        onCatalogModelsChange,
      });
      fireEvent.change(
        screen.getByLabelText("codexConfig.catalogColumnModel"),
        { target: { value: "glm-5.3-flash" } },
      );
      await waitFor(() =>
        expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
          expect.objectContaining({ model: "glm-5.3-flash" }),
        ]),
      );
      expect(
        onCatalogModelsChange.mock.calls.at(-1)?.[0][0],
      ).not.toHaveProperty("inputModalities");
    });

    it("keeps the image-input declaration when only other fields change", async () => {
      const onCatalogModelsChange = vi.fn();
      renderTierForm({
        catalogModels: [{ model: "glm-5.3", inputModalities: ["text"] }],
        onCatalogModelsChange,
      });
      fireEvent.change(
        screen.getByLabelText("codexConfig.catalogColumnDisplay"),
        { target: { value: "GLM 5.3" } },
      );
      await waitFor(() =>
        expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
          expect.objectContaining({
            model: "glm-5.3",
            displayName: "GLM 5.3",
            inputModalities: ["text"],
          }),
        ]),
      );
    });
  });

  it("xAI OAuth 模式隐藏凭据和端点，并用绑定账号拉取模型", async () => {
    fetchXaiOauthModelsMock.mockResolvedValueOnce([{ id: "grok-4.5" }]);
    renderXaiOauthFields();

    expect(screen.getByTestId("xai-oauth-account")).toHaveTextContent(
      "xai-account",
    );
    expect(screen.queryByTestId("api-key-field")).toBeNull();
    expect(screen.queryByTestId("endpoint-field")).toBeNull();
    expect(document.getElementById("codexApiFormat")).toBeNull();
    // 没有模型列表：默认模型框带自己的获取按钮
    expect(document.getElementById("codexModelName")).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "providerForm.fetchModels" }),
    );

    await waitFor(() =>
      expect(fetchXaiOauthModelsMock).toHaveBeenCalledWith("xai-account"),
    );
  });

  it("编辑模型目录时保留原生 Responses 隐藏能力字段", async () => {
    const onCatalogModelsChange = vi.fn();
    render(
      <CodexFormFields
        proxyUrl=""
        onProxyUrlChange={vi.fn()}
        codexApiKey="sk-test"
        onApiKeyChange={vi.fn()}
        category="third_party"
        shouldShowApiKeyLink={false}
        websiteUrl="https://example.com"
        shouldShowSpeedTest={false}
        codexBaseUrl="https://example.com/v1"
        onBaseUrlChange={vi.fn()}
        isFullUrl={false}
        onFullUrlChange={vi.fn()}
        isEndpointModalOpen={false}
        onEndpointModalToggle={vi.fn()}
        autoSelect={false}
        onAutoSelectChange={vi.fn()}
        apiFormat="openai_responses"
        onApiFormatChange={vi.fn()}
        promptCacheRouting="auto"
        onPromptCacheRoutingChange={vi.fn()}
        modelName="mimo-v2.5-pro"
        onModelNameChange={vi.fn()}
        catalogModels={[
          {
            model: "mimo-v2.5-pro",
            displayName: "MiMo",
            contextWindow: 262144,
            supportsParallelToolCalls: true,
            inputModalities: ["text", "image"],
            baseInstructions: "You are MiMo.",
          },
        ]}
        onCatalogModelsChange={onCatalogModelsChange}
        speedTestEndpoints={[]}
        customUserAgent=""
        onCustomUserAgentChange={vi.fn()}
        localProxyHeadersOverride=""
        onLocalProxyHeadersOverrideChange={vi.fn()}
        localProxyBodyOverride=""
        onLocalProxyBodyOverrideChange={vi.fn()}
      />,
    );

    fireEvent.change(
      screen.getByLabelText("codexConfig.catalogColumnDisplay"),
      { target: { value: "MiMo 2.5" } },
    );

    await waitFor(() =>
      expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
        expect.objectContaining({
          displayName: "MiMo 2.5",
          supportsParallelToolCalls: true,
          inputModalities: ["text", "image"],
          baseInstructions: "You are MiMo.",
        }),
      ]),
    );
  });

  it("默认模型不在列表里时提示并加到第一行；选拉到的模型补参数并带着默认模型", async () => {
    HTMLElement.prototype.scrollIntoView = vi.fn();
    server.use(
      http.post("http://runtime.local/fetch_models_dev", () =>
        HttpResponse.json({
          example: {
            api: "https://example.com/v1",
            models: {
              "outside-model": { limit: { context: 9000 } },
              "remote-model": {
                limit: { context: 64000 },
                modalities: { input: ["text", "image"] },
                reasoning_options: [
                  { type: "discrete", values: ["low", "high"] },
                ],
              },
            },
          },
        }),
      ),
    );
    fetchModelsForConfigMock.mockResolvedValueOnce([
      { id: "mapped-model" },
      { id: "remote-model", ownedBy: "remote" },
    ]);
    const onCatalogModelsChange = vi.fn();
    const onModelNameChange = vi.fn();
    render(
      <CodexFormFields
        proxyUrl=""
        onProxyUrlChange={vi.fn()}
        codexApiKey="sk-test"
        onApiKeyChange={vi.fn()}
        category="third_party"
        shouldShowApiKeyLink={false}
        websiteUrl="https://example.com"
        shouldShowSpeedTest
        codexBaseUrl="https://example.com/v1"
        onBaseUrlChange={vi.fn()}
        isFullUrl={false}
        onFullUrlChange={vi.fn()}
        isEndpointModalOpen={false}
        onEndpointModalToggle={vi.fn()}
        autoSelect={false}
        onAutoSelectChange={vi.fn()}
        apiFormat="openai_responses"
        onApiFormatChange={vi.fn()}
        promptCacheRouting="auto"
        onPromptCacheRoutingChange={vi.fn()}
        modelName="outside-model"
        onModelNameChange={onModelNameChange}
        catalogModels={[{ model: "mapped-model" }]}
        onCatalogModelsChange={onCatalogModelsChange}
        speedTestEndpoints={[]}
        customUserAgent="cc-switch-test"
        onCustomUserAgentChange={vi.fn()}
        localProxyHeadersOverride=""
        onLocalProxyHeadersOverrideChange={vi.fn()}
        localProxyBodyOverride=""
        onLocalProxyBodyOverrideChange={vi.fn()}
      />,
    );

    // 有模型列表：没有单独的默认模型框，拉取在列表标题上，拉到后打开选择弹窗
    expect(document.getElementById("codexModelName")).toBeNull();
    fireEvent.click(
      screen.getByRole("button", { name: "providerForm.fetchModels" }),
    );
    const picker = await screen.findByRole("dialog");
    fireEvent.click(
      within(picker).getByRole("button", { name: "common.cancel" }),
    );
    expect(onCatalogModelsChange).not.toHaveBeenCalled();

    expect(
      screen.getByText("codexConfig.defaultModelNotInList"),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "codexConfig.addToModelList" }),
    );
    await waitFor(() =>
      expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
        expect.objectContaining({
          model: "outside-model",
          displayName: "outside-model",
          contextWindow: "9000",
        }),
        expect.objectContaining({ model: "mapped-model" }),
      ]),
    );
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "providerForm.searchModelAriaLabel",
      })[0],
    );
    fireEvent.click(
      await screen.findByRole("option", { name: "remote-model" }),
    );
    // 第一行就是默认模型：换成拉到的模型时默认模型跟着变
    await waitFor(() =>
      expect(onCatalogModelsChange).toHaveBeenLastCalledWith([
        expect.objectContaining({
          model: "remote-model",
          contextWindow: "9000",
        }),
        expect.objectContaining({ model: "mapped-model" }),
      ]),
    );
    expect(onModelNameChange).toHaveBeenCalledWith("remote-model");
  });
});

// 上游 0de95ced（#8970）：开了思考支持时可选思考开关字段，上游只认 reasoning_effort 时选「不发送」
describe("CodexFormFields thinking toggle field", () => {
  function ReasoningHarness() {
    const [reasoning, setReasoning] = useState<CodexChatReasoning>({
      supportsThinking: true,
      supportsEffort: true,
    });
    return (
      <>
        <div data-testid="reasoning-state">{JSON.stringify(reasoning)}</div>
        <CodexFormFields
          proxyUrl=""
          onProxyUrlChange={vi.fn()}
          codexApiKey="sk-test"
          onApiKeyChange={vi.fn()}
          category="third_party"
          shouldShowApiKeyLink={false}
          websiteUrl=""
          shouldShowSpeedTest
          codexBaseUrl="https://api.example.com/v1"
          onBaseUrlChange={vi.fn()}
          isFullUrl={false}
          onFullUrlChange={vi.fn()}
          isEndpointModalOpen={false}
          onEndpointModalToggle={vi.fn()}
          autoSelect={false}
          onAutoSelectChange={vi.fn()}
          apiFormat="openai_chat"
          onApiFormatChange={vi.fn()}
          promptCacheRouting="auto"
          onPromptCacheRoutingChange={vi.fn()}
          modelName="kimi-k2"
          onModelNameChange={vi.fn()}
          codexChatReasoning={reasoning}
          onCodexChatReasoningChange={setReasoning}
          speedTestEndpoints={[]}
          customUserAgent=""
          onCustomUserAgentChange={vi.fn()}
          localProxyHeadersOverride=""
          onLocalProxyHeadersOverrideChange={vi.fn()}
          localProxyBodyOverride=""
          onLocalProxyBodyOverrideChange={vi.fn()}
        />
      </>
    );
  }

  const openAdvanced = () => {
    const toggle = screen.getByRole("button", {
      name: /providerForm.advancedOptionsToggle/,
    });
    if (toggle.getAttribute("aria-expanded") !== "true") {
      fireEvent.click(toggle);
    }
  };

  it("lets the thinking field be turned off for reasoning_effort-only upstreams", async () => {
    // jsdom 没有 scrollIntoView，下拉打开时会调
    Element.prototype.scrollIntoView = vi.fn();
    const user = userEvent.setup();
    render(<ReasoningHarness />);
    openAdvanced();

    await user.click(
      screen.getByRole("combobox", { name: "codexConfig.thinkingParamLabel" }),
    );
    await user.click(
      await screen.findByRole("option", {
        name: "codexConfig.thinkingParamNone",
      }),
    );

    expect(screen.getByTestId("reasoning-state")).toHaveTextContent(
      '"thinkingParam":"none"',
    );
    expect(screen.getByTestId("reasoning-state")).toHaveTextContent(
      '"supportsEffort":true',
    );
  });

  it("hides the thinking field when thinking support is off", () => {
    render(<ReasoningHarness />);
    openAdvanced();
    fireEvent.click(
      screen.getByRole("switch", { name: "codexConfig.reasoningModeToggle" }),
    );
    expect(
      screen.queryByRole("combobox", {
        name: "codexConfig.thinkingParamLabel",
      }),
    ).not.toBeInTheDocument();
  });
});

// 上游 315aeda7：Header 覆盖也是取模型的请求身份，换了要清掉旧列表、丢弃在途响应
describe("CodexFormFields model fetch identity", () => {
  function HeadersHarness() {
    const [headers, setHeaders] = useState('{"X-Tenant": "tenant-1"}');
    return (
      <>
        <button
          type="button"
          onClick={() => setHeaders('{"X-Tenant": "tenant-2"}')}
        >
          change-headers
        </button>
        <CodexFormFields
          proxyUrl=""
          onProxyUrlChange={vi.fn()}
          codexApiKey="sk-test"
          onApiKeyChange={vi.fn()}
          category="third_party"
          shouldShowApiKeyLink={false}
          websiteUrl=""
          shouldShowSpeedTest={false}
          codexBaseUrl="https://api.example.com/v1"
          onBaseUrlChange={vi.fn()}
          isFullUrl={false}
          onFullUrlChange={vi.fn()}
          isEndpointModalOpen={false}
          onEndpointModalToggle={vi.fn()}
          autoSelect={false}
          onAutoSelectChange={vi.fn()}
          apiFormat="openai_responses"
          onApiFormatChange={vi.fn()}
          promptCacheRouting="auto"
          onPromptCacheRoutingChange={vi.fn()}
          modelName=""
          onModelNameChange={vi.fn()}
          speedTestEndpoints={[]}
          customUserAgent=""
          onCustomUserAgentChange={vi.fn()}
          localProxyHeadersOverride={headers}
          onLocalProxyHeadersOverrideChange={setHeaders}
          localProxyBodyOverride=""
          onLocalProxyBodyOverrideChange={vi.fn()}
        />
      </>
    );
  }

  // 没有模型列表时，拉到的模型出现在默认模型框旁的下拉里
  const fetchedIds = async () => {
    const trigger = screen.queryByRole("button", {
      name: "providerForm.searchModelAriaLabel",
    });
    if (!trigger) return [];
    fireEvent.click(trigger);
    const options = await screen.findAllByRole("option");
    const ids = options.map((option) => option.textContent ?? "");
    fireEvent.keyDown(document.activeElement ?? document.body, {
      key: "Escape",
    });
    return ids;
  };

  it("sends the header override and clears the list once it changes", async () => {
    fetchModelsForConfigMock.mockReset();
    fetchModelsForConfigMock.mockResolvedValueOnce([
      { id: "model-a", ownedBy: "vendor" },
    ]);
    render(<HeadersHarness />);

    fireEvent.click(
      screen.getByRole("button", { name: "providerForm.fetchModels" }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole("button", {
          name: "providerForm.searchModelAriaLabel",
        }),
      ).toBeInTheDocument(),
    );
    expect((await fetchedIds()).join(" ")).toContain("model-a");
    expect(fetchModelsForConfigMock).toHaveBeenCalledWith(
      "https://api.example.com/v1",
      "sk-test",
      false,
      undefined,
      "",
      { requestHeaders: { "X-Tenant": "tenant-1" } },
    );

    fireEvent.click(screen.getByRole("button", { name: "change-headers" }));
    await waitFor(() =>
      expect(
        screen.queryByRole("button", {
          name: "providerForm.searchModelAriaLabel",
        }),
      ).toBeNull(),
    );
  });

  it("drops a response that lands after the header override changed", async () => {
    fetchModelsForConfigMock.mockReset();
    let resolveFetch!: (models: { id: string; ownedBy: string }[]) => void;
    fetchModelsForConfigMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveFetch = resolve;
        }),
    );
    render(<HeadersHarness />);

    const fetchButton = screen.getByRole("button", {
      name: "providerForm.fetchModels",
    });
    fireEvent.click(fetchButton);
    await waitFor(() => expect(fetchModelsForConfigMock).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: "change-headers" }));
    resolveFetch([{ id: "stale-model", ownedBy: "vendor" }]);
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(await fetchedIds()).toEqual([]);
  });
});
