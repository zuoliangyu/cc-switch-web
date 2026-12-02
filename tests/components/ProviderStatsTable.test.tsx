import { screen } from "@testing-library/react";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { describe, expect, it, vi } from "vitest";
import { ProviderStatsTable } from "@/components/usage/ProviderStatsTable";
import type { ProviderStats } from "@/types/usage";

// 上游 tests/components/ProviderStatsTable.test.tsx 中命中率列的用例（Web 原来没有这个文件，
// 只迁本批相关的一条）
const useProviderStatsMock = vi.hoisted(() => vi.fn());

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: "en", language: "en" },
  }),
}));

vi.mock("@/lib/query/usage", () => ({
  useProviderStats: (...args: unknown[]) => useProviderStatsMock(...args),
}));

const stat = (overrides: Partial<ProviderStats>): ProviderStats => ({
  providerId: "p",
  appType: "claude",
  providerName: "P",
  requestCount: 1,
  totalTokens: 1_000,
  totalCost: "1",
  successRate: 100,
  avgLatencyMs: 1_000,
  cacheReadTokens: 0,
  cacheableInputTokens: 0,
  ...overrides,
});

// 列顺序：…Tokens、命中率、成功率、速度、首字
const hitRateCell = (row: HTMLElement) => row.children[row.children.length - 4];

describe("ProviderStatsTable", () => {
  it("shows the cache hit rate from summed counts, or — without cacheable input", () => {
    useProviderStatsMock.mockReturnValue({
      isLoading: false,
      data: [
        stat({
          providerId: "a",
          requestCount: 5,
          cacheReadTokens: 873,
          cacheableInputTokens: 1_000,
        }),
        stat({ providerId: "b", requestCount: 3 }),
      ],
    });

    render(
      <ProviderStatsTable range={{ preset: "7d" }} refreshIntervalMs={0} />,
    );

    expect(
      screen.getByRole("columnheader", { name: /usage.logColumns.hitRate/ }),
    ).toBeInTheDocument();
    const rows = screen.getAllByRole("row").slice(1);
    expect(hitRateCell(rows[0])).toHaveTextContent("87.3%");
    expect(hitRateCell(rows[0])).toHaveAttribute(
      "title",
      "usage.logColumns.hitRateTip",
    );
    expect(hitRateCell(rows[1])).toHaveTextContent("—");
  });
});
