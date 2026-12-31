import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { QueryClientProvider, type QueryClient } from "@tanstack/react-query";
import { useForm } from "react-hook-form";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Form } from "@/components/ui/form";
import {
  AgyGatewayFields,
  agyGatewayFromSettings,
  type AgyWireProtocol,
} from "@/components/providers/forms/AgyGatewayFields";
import {
  fetchModelsForConfig,
  showFetchModelsError,
  type FetchedModel,
} from "@/lib/api/model-fetch";
import { createTestQueryClient } from "../utils/testQueryClient";

vi.mock("@/lib/api/model-fetch", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/model-fetch")>()),
  fetchModelsForConfig: vi.fn(),
  showFetchModelsError: vi.fn(),
}));

interface GatewayProps {
  apiKey?: string;
  baseUrl?: string;
  wireProtocol?: AgyWireProtocol;
  customHeaders?: Record<string, string>;
  proxyUrl?: string;
}

function Gateway({
  client,
  apiKey = "fixture",
  baseUrl = "https://relay.example",
  wireProtocol = "genai",
  customHeaders,
  proxyUrl = "",
}: GatewayProps & { client: QueryClient }) {
  const form = useForm();
  return (
    <QueryClientProvider client={client}>
      <Form {...form}>
        <AgyGatewayFields
          apiKey={apiKey}
          baseUrl={baseUrl}
          upstreamStreamMode="auto"
          onUpstreamStreamModeChange={vi.fn()}
          proxyUrl={proxyUrl}
          onProxyUrlChange={vi.fn()}
          value={agyGatewayFromSettings({
            gateway: { wireProtocol, customHeaders, models: ["gemini-kept"] },
          })}
          onChange={vi.fn()}
        />
      </Form>
    </QueryClientProvider>
  );
}

function mountGateway() {
  const client = createTestQueryClient();
  const view = render(<Gateway client={client} />);
  return (props: GatewayProps = {}) =>
    view.rerender(<Gateway client={client} {...props} />);
}

const fetchButton = () =>
  screen.getByRole("button", { name: "providerForm.fetchModels" });

describe("Antigravity model discovery", () => {
  beforeEach(() => {
    vi.mocked(fetchModelsForConfig).mockReset();
    vi.mocked(showFetchModelsError).mockReset();
  });

  it.each([
    { apiKey: "changed" },
    { baseUrl: "https://other.example" },
    { wireProtocol: "openai" as const },
    { customHeaders: { "X-Tenant": "other" } },
  ])(
    "forgets the fetched list but keeps configured models after changing %o",
    async (props) => {
      vi.mocked(fetchModelsForConfig).mockResolvedValueOnce([
        { id: "old", ownedBy: null },
      ]);
      const update = mountGateway();
      fireEvent.click(fetchButton());
      const dialog = await screen.findByRole("dialog");
      fireEvent.click(
        within(dialog).getByRole("button", { name: "common.cancel" }),
      );
      update(props);
      expect(fetchButton()).toBeEnabled();
      expect(screen.getByDisplayValue("gemini-kept")).toBeInTheDocument();
    },
  );

  // 改过去又改回来也算改过：第一次的结果晚到时，不能盖住第二次的加载状态或列表
  it("ignores late results across an A → B → A change, even while the new request is pending", async () => {
    let finish!: (models: FetchedModel[]) => void;
    let fail!: (error: Error) => void;
    vi.mocked(fetchModelsForConfig)
      .mockReturnValueOnce(
        new Promise((resolve) => {
          finish = resolve;
        }),
      )
      .mockReturnValueOnce(
        new Promise((_, reject) => {
          fail = reject;
        }),
      )
      .mockResolvedValueOnce([{ id: "current", ownedBy: null }]);
    const update = mountGateway();
    fireEvent.click(fetchButton());
    update({ apiKey: "other" });
    expect(fetchButton()).toBeEnabled();
    fireEvent.click(fetchButton());
    await act(async () => finish([{ id: "stale", ownedBy: null }]));
    expect(fetchButton()).toBeDisabled();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    update();
    fireEvent.click(fetchButton());
    const dialog = await screen.findByRole("dialog");
    await act(async () => fail(new Error("outdated")));
    expect(showFetchModelsError).not.toHaveBeenCalled();
    expect(within(dialog).getByText("current")).toBeInTheDocument();
    expect(within(dialog).queryByText("stale")).not.toBeInTheDocument();
  });

  // OpenAI 协议没填地址时不能拿着 Key 去问 Google
  it("asks for an address instead of querying Google with an OpenAI-protocol key", () => {
    const update = mountGateway();
    update({ baseUrl: "  ", wireProtocol: "openai" });
    fireEvent.click(fetchButton());
    expect(fetchModelsForConfig).not.toHaveBeenCalled();
    expect(showFetchModelsError).toHaveBeenCalledWith(null, expect.anything(), {
      hasApiKey: true,
      hasBaseUrl: false,
    });
  });

  it("passes the trimmed provider proxy URL when fetching models", async () => {
    vi.mocked(fetchModelsForConfig).mockResolvedValueOnce([
      { id: "gemini-proxied", ownedBy: null },
    ]);
    render(
      <Gateway
        client={createTestQueryClient()}
        proxyUrl=" socks5://127.0.0.1:1080 "
      />,
    );
    fireEvent.click(fetchButton());
    await screen.findByRole("dialog");
    expect(fetchModelsForConfig).toHaveBeenLastCalledWith(
      "https://relay.example",
      "fixture",
      false,
      undefined,
      undefined,
      expect.objectContaining({
        apiFormat: "google-generative-ai",
        proxyUrl: "socks5://127.0.0.1:1080",
      }),
    );
  });
});
