import { screen } from "@testing-library/react";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { describe, expect, it, vi } from "vitest";
import { RequestDetailPanel } from "@/components/usage/RequestDetailPanel";
import type { RequestLog } from "@/types/usage";

// 上游 tests/components/RequestDetailPanel.test.tsx 中思考强度与估算速度的用例
// （ae62da59a、0301a64b8）；读取失败、重试的用例在 UsageSpeedPanels.test.tsx
const useRequestDetailMock = vi.hoisted(() => vi.fn());

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options && "value" in options ? `${key}:${options.value}` : key,
    i18n: { resolvedLanguage: "en", language: "en" },
  }),
}));

vi.mock("@/lib/query/usage", () => ({
  useRequestDetail: (id: string) => useRequestDetailMock(id),
}));

const log = (overrides: Partial<RequestLog>): RequestLog => ({
  requestId: "req_1",
  providerId: "p1",
  providerName: "GitHub Copilot",
  appType: "claude",
  model: "claude-opus-5-5",
  costMultiplier: "1",
  inputTokens: 3_066,
  freshInputTokens: 3_066,
  outputTokens: 1_512,
  cacheReadTokens: 71_300,
  cacheCreationTokens: 2_048,
  inputCostUsd: "0.0123",
  outputCostUsd: "0.0302",
  cacheReadCostUsd: "0.0143",
  cacheCreationCostUsd: "0.0102",
  totalCostUsd: "0.0670",
  isStreaming: true,
  latencyMs: 26_400,
  firstTokenMs: 3_200,
  statusCode: 200,
  createdAt: 1_759_212_000,
  ...overrides,
});

const renderWith = (request: RequestLog) => {
  useRequestDetailMock.mockReturnValue({ data: request, isLoading: false });
  render(
    <RequestDetailPanel requestId={request.requestId} onClose={vi.fn()} />,
  );
};

describe("RequestDetailPanel", () => {
  it.each([
    { reasoningEffort: "high", expected: "high" },
    { reasoningEffort: "none", expected: "none" },
    { reasoningEffort: null, expected: "—" },
    { reasoningEffort: undefined, expected: "—" },
  ])(
    "shows recorded reasoning effort $reasoningEffort in the details",
    ({ reasoningEffort, expected }) => {
      renderWith(log({ reasoningEffort }));

      const label = screen.getByText("usage.reasoningEffort");
      expect(label.nextElementSibling).toHaveTextContent(expected);
    },
  );

  it("shows speed, first token and duration for routed requests", () => {
    renderWith(log({}));

    // 1512 / (26.4 - 3.2) ≈ 65
    expect(screen.getByText("usage.speedValue:65")).toBeInTheDocument();
    expect(screen.getByText("3.2s")).toBeInTheDocument();
    expect(screen.getByText("26.4s")).toBeInTheDocument();
  });

  it("shows an estimated speed and duration for session logs", () => {
    renderWith(
      log({
        dataSource: "session_log",
        firstTokenMs: undefined,
        outputTokens: 1_800,
        latencyMs: 20_000,
      }),
    );

    // 1800 / 20 s，含首字等待
    expect(
      screen.getByText("usage.speedEstimatedValue:90"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("usage.detail.durationEstimated"),
    ).toBeInTheDocument();
    expect(screen.queryByText("usage.detail.firstToken")).toBeNull();
  });

  it.each([
    // 1800 / (20 − 3.3) s
    ["codex_session", 108],
    // 首字口径没核实过的来源仍按整段耗时：1800 / 20 s
    ["kimi_session", 90],
  ])("shows the estimated first token for %s", (dataSource, speed) => {
    renderWith(
      log({
        dataSource,
        firstTokenMs: 3_300,
        outputTokens: 1_800,
        latencyMs: 20_000,
      }),
    );

    expect(
      screen.getByText("usage.detail.firstTokenEstimated"),
    ).toBeInTheDocument();
    expect(screen.getByText("3.3s")).toBeInTheDocument();
    expect(
      screen.getByText(`usage.speedEstimatedValue:${speed}`),
    ).toBeInTheDocument();
    expect(screen.queryByText("usage.detail.firstToken")).toBeNull();
  });
});
