import { render, screen, within } from "@testing-library/react";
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
