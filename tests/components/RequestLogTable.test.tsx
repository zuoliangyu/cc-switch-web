import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  REQUEST_LOG_COLUMN_LABEL_KEYS,
  type RequestLogColumnId,
} from "@/components/usage/requestLogColumns";
import { RequestLogTable } from "@/components/usage/RequestLogTable";
import type { RequestLog } from "@/types/usage";

const useRequestLogsMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/query/usage", () => ({
  useRequestLogs: () => useRequestLogsMock(),
}));

vi.mock("@/hooks/useMoneyFormat", () => ({
  useMoneyFormat: () => ({
    money: (value: number) => `$${value}`,
    usdHint: () => undefined,
  }),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: "zh" },
  }),
}));

const allColumns = Object.keys(
  REQUEST_LOG_COLUMN_LABEL_KEYS,
) as RequestLogColumnId[];

const row = (overrides: Partial<RequestLog>) => {
  useRequestLogsMock.mockReturnValue({
    data: {
      data: [
        {
          requestId: "r",
          providerId: "p1",
          providerName: "P1",
          appType: "agy",
          model: "gemini-3-pro",
          costMultiplier: "1",
          inputTokens: 0,
          freshInputTokens: 0,
          outputTokens: 0,
          cacheReadTokens: 0,
          cacheCreationTokens: 0,
          inputCostUsd: "0",
          outputCostUsd: "0",
          cacheReadCostUsd: "0",
          cacheCreationCostUsd: "0",
          totalCostUsd: "0",
          isStreaming: true,
          latencyMs: 400,
          statusCode: 429,
          createdAt: 1_760_000_000,
          ...overrides,
        },
      ],
      total: 1,
      page: 0,
      pageSize: 20,
    },
    isLoading: false,
  });
  render(
    <RequestLogTable
      range={{ preset: "today" }}
      refreshIntervalMs={0}
      columns={allColumns}
    />,
  );
  const cells = within(screen.getAllByRole("row")[1]).getAllByRole("cell");
  return (id: RequestLogColumnId) => cells[allColumns.indexOf(id)];
};

// 上游 RequestLogTable.test.tsx 的同名用例（b87db925a）
describe("RequestLogTable agy 流", () => {
  beforeEach(() => {
    useRequestLogsMock.mockReset();
  });

  it("distinguishes unreported Antigravity stream usage from zero cost", () => {
    const cell = row({ requestId: "agy:s:1" });

    expect(cell("cost")).toHaveTextContent("common.unknown");
    for (const id of [
      "freshInput",
      "output",
      "cacheRead",
      "cacheWrite",
      "hitRate",
    ] as const) {
      expect(cell(id)).toHaveTextContent("—");
      expect(cell(id)).toHaveAttribute("title", "common.unknown");
    }
    expect(cell("statusCode")).toHaveTextContent("429");
  });

  it("会话补齐计数后照常显示", () => {
    const cell = row({
      requestId: "agy:s:1",
      outputTokens: 12,
      totalCostUsd: "0.5",
    });

    expect(cell("cost")).not.toHaveTextContent("common.unknown");
    expect(cell("output")).toHaveTextContent("12");
  });
});

// 上游 RequestLogTable.test.tsx 的同名用例（ae62da59a、71f5c3565、0301a64b8）
describe("RequestLogTable 思考强度与估算速度", () => {
  beforeEach(() => {
    useRequestLogsMock.mockReset();
  });

  const session = {
    appType: "codex",
    model: "gpt-6-sol",
    outputTokens: 900,
    latencyMs: 10_000,
    totalCostUsd: "0.5",
    statusCode: 200,
    dataSource: "codex_session",
  };

  it("显示记录的强度，并写进模型的悬停提示", async () => {
    const cell = row({
      ...session,
      requestModel: "requested-model",
      reasoningEffort: "xhigh",
    });

    expect(cell("reasoningEffort")).toHaveTextContent("xhigh");
    const model = cell("model").firstElementChild as HTMLElement;
    expect(model).not.toHaveAttribute("title");
    await userEvent.setup().hover(model);
    const tip = await screen.findByRole("tooltip");
    expect(
      within(tip).getByText("requested-model → gpt-6-sol"),
    ).toBeInTheDocument();
    expect(
      within(tip).getByText("usage.reasoningEffort: xhigh"),
    ).toBeInTheDocument();
  });

  it.each([
    ["none", "none"],
    [null, "—"],
    [undefined, "—"],
  ])("强度 %s 显示成 %s", (reasoningEffort, expected) => {
    const cell = row({ ...session, reasoningEffort });

    // 没记录的显示「—」；明确关闭的照原样显示 none
    expect(cell("reasoningEffort")).toHaveTextContent(expected);
  });

  it("没有强度也没有加价的模型保留原来的 title", () => {
    const cell = row(session);

    expect(cell("model").firstElementChild).toHaveAttribute(
      "title",
      "gpt-6-sol",
    );
  });

  it("会话日志推出了首字：速度减去首字，900 token / 6.7 s ≈ 134", () => {
    const cell = row({ ...session, firstTokenMs: 3_300 });

    expect(cell("speed")).toHaveTextContent("≈134tok/s");
    expect(cell("firstToken")).toHaveTextContent("≈3.3s");
  });

  it("structures the speed and first-token help", () => {
    row(session);

    expect(
      screen.getByRole("button", { name: "usage.speedHelpTitle" }),
    ).toHaveAccessibleDescription(
      "usage.speedHelp usage.metricHelpRoutedLabel usage.speedHelpRouted usage.metricHelpEstimatedLabel usage.speedHelpEstimated",
    );
    expect(
      screen.getByRole("button", { name: "usage.firstTokenHelpTitle" }),
    ).toHaveAccessibleDescription(
      "usage.firstTokenHelp usage.metricHelpRoutedLabel usage.firstTokenHelpRouted usage.metricHelpEstimatedLabel usage.firstTokenHelpEstimated",
    );
  });
});

// 上游 RequestLogTable.test.tsx 的同名用例（c38262344、19b4ae51f、f49d5a221、212616944）
describe("RequestLogTable 计价档位", () => {
  beforeEach(() => {
    useRequestLogsMock.mockReset();
  });

  const codex = {
    appType: "codex",
    model: "gpt-6-sol",
    outputTokens: 12,
    totalCostUsd: "0.5",
    statusCode: 200,
  };

  it("labels Codex surcharges and keeps only the provider's share as the multiplier", async () => {
    const cell = row({
      ...codex,
      costMultiplier: "3",
      pricingTier: "fast,long_context",
    });

    // Fast 是模型名后的闪电，长上下文是费用后的叠层图标
    expect(
      within(cell("model")).getByRole("img", { name: "usage.fastMode" }),
    ).toBeInTheDocument();
    const layers = within(cell("cost")).getByRole("img", {
      name: "usage.longContext",
    });

    await userEvent.setup().hover(layers);
    const tip = await screen.findByRole("tooltip");
    expect(tip).toHaveTextContent("usage.fastMode ×2");
    expect(tip).toHaveTextContent("usage.longContext: usage.longContextRate");
    expect(tip).toHaveTextContent("usage.costMultiplier ×1.50");
  });

  it("没有加价的行不带标记", () => {
    const cell = row(codex);

    expect(within(cell("model")).queryByRole("img")).toBeNull();
    expect(within(cell("cost")).queryByRole("img")).toBeNull();
  });

  it("marks Ultrafast after the model name", () => {
    const cell = row({
      ...codex,
      costMultiplier: "6",
      pricingTier: "ultrafast_x6",
    });

    expect(
      within(cell("model")).getByRole("img", { name: "usage.ultrafastMode" }),
    ).toBeInTheDocument();
  });

  it.each([
    ["peak", "usage.peakPrice"],
    ["off_peak", "usage.offPeakPrice"],
  ])(
    "marks DeepSeek %s prices after the cost",
    async (pricingTier, expected) => {
      const cell = row({
        ...codex,
        appType: "claude",
        model: "deepseek-v4.1-flash",
        pricingTier,
      });
      const mark = within(cell("cost")).getByRole("img", { name: expected });

      await userEvent.setup().hover(mark);
      expect(await screen.findByRole("tooltip")).toHaveTextContent(expected);
    },
  );
});
