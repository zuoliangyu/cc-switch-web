import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RequestLog } from "@/types/usage";
import { RequestDetailPanel } from "@/components/usage/RequestDetailPanel";

const detail = vi.hoisted(() => ({ current: null as RequestLog | null }));
const copyTextMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/clipboard", () => ({
  copyText: (text: string) => copyTextMock(text),
}));

vi.mock("@/lib/query/usage", () => ({
  useRequestDetail: () => ({
    data: detail.current,
    isLoading: false,
    error: null,
    refetch: vi.fn(),
  }),
}));

vi.mock("@/lib/query", () => ({
  useSettingsQuery: () => ({ data: undefined }),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: "zh" },
  }),
}));

function makeLog(overrides: Partial<RequestLog>): RequestLog {
  return {
    requestId: "req-1",
    providerId: "p1",
    providerName: "Packy",
    appType: "claude",
    model: "kimi-k2",
    requestModel: "claude-sonnet-4-6",
    costMultiplier: "1",
    inputTokens: 100,
    freshInputTokens: 100,
    outputTokens: 20,
    cacheReadTokens: 0,
    cacheCreationTokens: 0,
    inputCostUsd: "0.01",
    outputCostUsd: "0.02",
    cacheReadCostUsd: "0",
    cacheCreationCostUsd: "0",
    totalCostUsd: "0.03",
    isStreaming: false,
    latencyMs: 100,
    statusCode: 200,
    createdAt: 1_760_000_000,
    ...overrides,
  } as RequestLog;
}

describe("RequestDetailPanel 计价模型", () => {
  beforeEach(() => {
    detail.current = null;
  });

  it("计价模型与模型不同时单列一行", () => {
    detail.current = makeLog({ pricingModel: "claude-sonnet-4-6" });
    render(<RequestDetailPanel requestId="req-1" onClose={() => {}} />);
    expect(screen.getByText("usage.pricingModel")).toBeInTheDocument();
  });

  it("计价模型与模型相同或为空时不重复显示", () => {
    detail.current = makeLog({ pricingModel: "kimi-k2" });
    const { unmount } = render(
      <RequestDetailPanel requestId="req-1" onClose={() => {}} />,
    );
    expect(screen.queryByText("usage.pricingModel")).not.toBeInTheDocument();
    unmount();

    detail.current = makeLog({ pricingModel: undefined });
    render(<RequestDetailPanel requestId="req-1" onClose={() => {}} />);
    expect(screen.queryByText("usage.pricingModel")).not.toBeInTheDocument();
  });
});

describe("RequestDetailPanel 请求 ID 复制", () => {
  it("行内截断显示时仍复制完整请求 ID", async () => {
    const longId =
      "resp_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    copyTextMock.mockResolvedValue(undefined);
    detail.current = makeLog({ requestId: longId });
    render(<RequestDetailPanel requestId={longId} onClose={() => {}} />);

    fireEvent.click(
      screen.getByRole("button", { name: "usage.detail.copyRequestId" }),
    );

    await waitFor(() => expect(copyTextMock).toHaveBeenCalledWith(longId));
  });
});

// 上游 RequestDetailPanel.test.tsx 的同名用例（Web 没有那个文件，放在这里）
describe("RequestDetailPanel 新增输入", () => {
  it("shows fresh input net of both cache reads and cache writes", () => {
    detail.current = makeLog({
      appType: "codex",
      model: "gpt-6-sol",
      requestModel: undefined,
      inputTokens: 1_000,
      freshInputTokens: 100,
      cacheReadTokens: 300,
      cacheCreationTokens: 600,
    });
    render(<RequestDetailPanel requestId="req-1" onClose={() => {}} />);

    expect(
      screen.getByText("100 (usage.rawInputLabel: 1,000)"),
    ).toBeInTheDocument();
  });
});

// 上游 RequestDetailPanel.test.tsx 的同名用例（b87db925a）
describe("RequestDetailPanel agy 流", () => {
  it("shows the stream error without presenting absent usage as free", () => {
    detail.current = makeLog({
      appType: "agy",
      requestId: "agy:s:1",
      isStreaming: true,
      statusCode: 429,
      errorMessage: "HTTP 200 / SSE 429",
      inputTokens: 0,
      freshInputTokens: 0,
      outputTokens: 0,
      totalCostUsd: "0",
    });
    render(<RequestDetailPanel requestId="agy:s:1" onClose={() => {}} />);

    expect(screen.getByText("HTTP 200 / SSE 429")).toBeInTheDocument();
    expect(screen.getAllByText("common.unknown")).toHaveLength(2);
    expect(screen.queryByText("usage.freshInput")).not.toBeInTheDocument();
  });
});

// 上游 RequestDetailPanel.test.tsx 的同名用例（d4290287）
describe("RequestDetailPanel 速度", () => {
  it("explains why buffered burst outputs have no speed", () => {
    detail.current = makeLog({
      isStreaming: true,
      outputTokens: 2_000,
      latencyMs: 350,
      firstTokenMs: 200,
    });
    render(<RequestDetailPanel requestId="req-1" onClose={() => {}} />);

    expect(screen.getByText("usage.detail.speedBurst")).toBeInTheDocument();
  });
});

// 上游 RequestDetailPanel.test.tsx 的同名用例（c38262344、f49d5a221、212616944）
describe("RequestDetailPanel 计价档位", () => {
  const show = (overrides: Partial<RequestLog>) => {
    detail.current = makeLog(overrides);
    render(<RequestDetailPanel requestId="req-1" onClose={() => {}} />);
  };
  const value = (label: string) => screen.getByText(label).nextElementSibling;

  it("splits Fast and long context out of the provider multiplier", () => {
    show({
      appType: "codex",
      costMultiplier: "3",
      pricingTier: "fast,long_context",
    });

    expect(value("usage.fastMode")).toHaveTextContent("×2");
    expect(value("usage.longContext")).toHaveTextContent(
      "usage.longContextRate",
    );
    expect(value("usage.costMultiplier")).toHaveTextContent("×1.5");
  });

  it("shows Ultrafast with the rate it was priced at", () => {
    show({
      appType: "codex",
      costMultiplier: "2.4",
      pricingTier: "ultrafast_x3,long_context",
    });

    expect(value("usage.ultrafastMode")).toHaveTextContent("×3");
    expect(value("usage.costMultiplier")).toHaveTextContent(/^×0\.8$/);
    expect(value("usage.longContext")).toBeInTheDocument();
    expect(screen.queryByText("usage.fastMode")).toBeNull();
    expect(
      screen.getByRole("img", { name: "usage.ultrafastMode" }),
    ).toBeInTheDocument();
  });

  it("shows Fast alone without a multiplier row when the provider adds none", () => {
    show({ appType: "codex", costMultiplier: "2", pricingTier: "fast" });

    expect(screen.getByText("usage.fastMode")).toBeInTheDocument();
    expect(screen.queryByText("usage.costMultiplier")).toBeNull();
    expect(screen.queryByText("usage.longContext")).toBeNull();
  });

  it.each([
    ["peak", "usage.peakPrice"],
    ["off_peak", "usage.offPeakPrice"],
  ])("names the DeepSeek price period (%s)", (pricingTier, expected) => {
    show({ model: "deepseek-v4.1-flash", pricingTier });

    expect(value("usage.pricePeriod")).toHaveTextContent(expected);
    expect(screen.queryByText("usage.longContext")).toBeNull();
  });
});
