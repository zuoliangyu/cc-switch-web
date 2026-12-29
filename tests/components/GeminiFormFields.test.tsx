import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useForm } from "react-hook-form";
import { Form } from "@/components/ui/form";
import { GeminiFormFields } from "@/components/providers/forms/GeminiFormFields";
import type { ComponentProps } from "react";

const api = vi.hoisted(() => ({
  fetchModelsForConfig: vi.fn(),
  getAgyModels: vi.fn(),
  showFetchModelsError: vi.fn(),
}));
vi.mock("@/lib/api/model-fetch", () => api);

function Harness(props: Partial<ComponentProps<typeof GeminiFormFields>>) {
  const form = useForm();
  return (
    <Form {...form}>
      <GeminiFormFields
        appId="agy"
        shouldShowApiKey={false}
        apiKey="fixture-key"
        onApiKeyChange={vi.fn()}
        shouldShowApiKeyLink={false}
        websiteUrl=""
        shouldShowSpeedTest={false}
        baseUrl=""
        onBaseUrlChange={vi.fn()}
        isEndpointModalOpen={false}
        onEndpointModalToggle={vi.fn()}
        onCustomEndpointsChange={vi.fn()}
        autoSelect={false}
        onAutoSelectChange={vi.fn()}
        shouldShowModelField
        model=""
        onModelChange={vi.fn()}
        speedTestEndpoints={[]}
        {...props}
      />
    </Form>
  );
}

describe("Antigravity model discovery", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    api.getAgyModels.mockResolvedValue([{ id: "Gemini 3.8 Flash (Low)" }]);
  });

  // agy 的 API Key 模式只认它内置清单里的显示名，Gemini 接口的模型 ID 用不了
  it("asks agy instead of the Gemini models API", async () => {
    render(<Harness baseUrl="https://relay.example/gemini" />);
    fireEvent.click(
      screen.getByRole("button", { name: "providerForm.fetchModels" }),
    );
    await waitFor(() =>
      expect(api.getAgyModels).toHaveBeenCalledWith({
        apiKey: "fixture-key",
        baseUrl: "https://relay.example/gemini",
      }),
    );
    expect(api.fetchModelsForConfig).not.toHaveBeenCalled();
  });
});

// 上游 373c223f
describe("Gemini CLI model discovery", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    api.fetchModelsForConfig.mockResolvedValue([{ id: "gemini-3.8-flash" }]);
  });

  // #8546：Gemini CLI 只说原生协议，取模型要走 v1beta + x-goog-api-key
  it("fetches models with the Gemini native format", async () => {
    render(<Harness appId="gemini" baseUrl="https://relay.example/gemini" />);
    fireEvent.click(
      screen.getByRole("button", { name: "providerForm.fetchModels" }),
    );
    await waitFor(() =>
      expect(api.fetchModelsForConfig).toHaveBeenCalledWith(
        "https://relay.example/gemini",
        "fixture-key",
        false,
        undefined,
        undefined,
        { apiFormat: "google-generative-ai" },
      ),
    );
    expect(api.getAgyModels).not.toHaveBeenCalled();
  });
});

// Gemini CLI 已对个人账号停服；agy 的官方登录不受影响
describe("Google official OAuth hint", () => {
  it.each([
    ["gemini", true],
    ["agy", false],
  ] as const)("mentions the shutdown for %s: %s", (appId, shown) => {
    render(<Harness appId={appId} partnerPromotionKey="google-official" />);
    expect(
      screen.queryByText("provider.form.gemini.oauthHintGeminiCli") !== null,
    ).toBe(shown);
  });
});
