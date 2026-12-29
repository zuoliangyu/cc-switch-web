import { fireEvent, screen, within } from "@testing-library/react";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { describe, expect, it, vi } from "vitest";
import { ProviderStatsTable } from "@/components/usage/ProviderStatsTable";
import {
  getStatsEstimatedSpeed,
  getStatsSpeed,
} from "@/components/usage/statsColumns";
import type { ProviderStats } from "@/types/usage";

// 上游同名文件的用例。与上游不同：Web 默认按供应商名称 A–Z 排，不按请求数；
// 需要按请求数看的用例先点「请求数」表头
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
const speedCell = (row: HTMLElement) => row.children[row.children.length - 2];
const firstTokenCell = (row: HTMLElement) => row.lastElementChild;

const header = (label: string) =>
  screen.getByRole("columnheader", { name: new RegExp(label) });
const click = (label: string) =>
  fireEvent.click(within(header(label)).getByRole("button", { name: label }));
const order = () =>
  screen
    .getAllByRole("row")
    .slice(1)
    .map((row) => row.firstElementChild?.textContent);

describe("ProviderStatsTable", () => {
  it("computes speed as total output over total generation time", () => {
    expect(
      getStatsSpeed(
        stat({ speedOutputTokens: 1_200, speedGenerationMs: 10_500 }),
      ),
    ).toBe("114");
    expect(
      getStatsSpeed(stat({ speedOutputTokens: 0, speedGenerationMs: 0 })),
    ).toBeNull();
    // 老后端没有这两个字段
    expect(getStatsSpeed(stat({}))).toBeNull();
  });

  it("falls back to the estimated speed, marked with ≈, when there is no exact one", () => {
    expect(
      getStatsEstimatedSpeed(
        stat({ estSpeedOutputTokens: 2_500, estSpeedDurationMs: 25_000 }),
      ),
    ).toBe("100");
    expect(getStatsEstimatedSpeed(stat({}))).toBeNull();

    useProviderStatsMock.mockReturnValue({
      isLoading: false,
      data: [
        stat({
          providerId: "_session",
          providerName: "Claude session",
          requestCount: 9,
          estSpeedOutputTokens: 2_500,
          estSpeedDurationMs: 25_000,
        }),
        // 两种都有时用精确的，不带 ≈
        stat({
          providerId: "mixed",
          providerName: "Mixed",
          requestCount: 3,
          speedOutputTokens: 9_200,
          speedGenerationMs: 100_000,
          estSpeedOutputTokens: 2_500,
          estSpeedDurationMs: 25_000,
        }),
      ],
    });

    render(
      <ProviderStatsTable range={{ preset: "7d" }} refreshIntervalMs={0} />,
    );

    const rows = screen.getAllByRole("row").slice(1);
    expect(speedCell(rows[0])).toHaveTextContent("≈100tok/s");
    expect(speedCell(rows[1])).toHaveTextContent("92tok/s");
    expect(speedCell(rows[1])).not.toHaveTextContent("≈");
  });

  it("默认按名称 A–Z，并用速度代替平均耗时", () => {
    useProviderStatsMock.mockReturnValue({
      isLoading: false,
      data: [
        stat({
          providerId: "a",
          providerName: "Kimi For Coding",
          requestCount: 30,
        }),
        stat({
          providerId: "b",
          providerName: "DeepSeek",
          requestCount: 9,
          speedOutputTokens: 9_200,
          speedGenerationMs: 100_000,
        }),
      ],
    });

    render(
      <ProviderStatsTable range={{ preset: "7d" }} refreshIntervalMs={0} />,
    );

    expect(screen.queryByText("usage.avgLatency")).not.toBeInTheDocument();
    expect(header("usage.speed")).toBeInTheDocument();
    expect(header("usage.provider")).toHaveAttribute("aria-sort", "ascending");
    expect(order()).toEqual(["DeepSeek", "Kimi For Coding"]);
    const rows = screen.getAllByRole("row").slice(1);
    expect(speedCell(rows[0])).toHaveTextContent("92tok/s");
    expect(speedCell(rows[1])).toHaveTextContent("—");
  });

  it("sorts by a clicked header like the model table, keeping — rows last", () => {
    useProviderStatsMock.mockReturnValue({
      isLoading: false,
      data: [
        stat({
          providerId: "a",
          providerName: "Kimi For Coding",
          requestCount: 30,
        }),
        stat({
          providerId: "b",
          providerName: "DeepSeek",
          requestCount: 2,
          speedOutputTokens: 9_200,
          speedGenerationMs: 100_000,
        }),
        stat({
          providerId: "c",
          providerName: "anyrouter",
          requestCount: 9,
          speedOutputTokens: 1_000,
          speedGenerationMs: 100_000,
        }),
      ],
    });

    render(
      <ProviderStatsTable range={{ preset: "7d" }} refreshIntervalMs={0} />,
    );

    click("usage.requests");
    expect(header("usage.requests")).toHaveAttribute("aria-sort", "descending");
    expect(header("usage.provider")).not.toHaveAttribute("aria-sort");
    expect(order()).toEqual(["Kimi For Coding", "anyrouter", "DeepSeek"]);

    click("usage.speed");
    expect(order()).toEqual(["DeepSeek", "anyrouter", "Kimi For Coding"]);
    click("usage.speed");
    expect(order()).toEqual(["anyrouter", "DeepSeek", "Kimi For Coding"]);
    expect(header("usage.speed")).toHaveAttribute("aria-sort", "ascending");

    // 名称不分大小写
    click("usage.provider");
    expect(order()).toEqual(["anyrouter", "DeepSeek", "Kimi For Coding"]);
    click("usage.provider");
    expect(order()).toEqual(["Kimi For Coding", "DeepSeek", "anyrouter"]);
  });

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

  it("shows the first-token median in seconds, or — without routed streams", () => {
    useProviderStatsMock.mockReturnValue({
      isLoading: false,
      data: [
        stat({ providerId: "a", providerName: "A", firstTokenMedianMs: 2_640 }),
        stat({ providerId: "b", providerName: "B", firstTokenMedianMs: null }),
        // 老后端没有这个字段
        stat({ providerId: "c", providerName: "C" }),
        // 只有会话日志推出来的首字：带 ≈
        stat({
          providerId: "d",
          providerName: "D",
          firstTokenMedianMs: null,
          estFirstTokenMedianMs: 3_300,
        }),
        // 两种都有时用精确的
        stat({
          providerId: "e",
          providerName: "E",
          firstTokenMedianMs: 1_200,
          estFirstTokenMedianMs: 3_300,
        }),
      ],
    });

    render(
      <ProviderStatsTable range={{ preset: "7d" }} refreshIntervalMs={0} />,
    );

    expect(
      screen.getByRole("columnheader", { name: /usage.firstToken/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "usage.speedSumHelpTitle" }),
    ).toHaveAccessibleDescription(
      "usage.speedSumHelp usage.metricHelpRoutedLabel usage.speedSumHelpRouted usage.metricHelpEstimatedLabel usage.speedSumHelpEstimated",
    );
    expect(
      screen.getByRole("button", { name: "usage.firstTokenSumHelpTitle" }),
    ).toHaveAccessibleDescription(
      "usage.firstTokenSumHelp usage.metricHelpRoutedLabel usage.firstTokenSumHelpRouted usage.metricHelpEstimatedLabel usage.firstTokenSumHelpEstimated",
    );
    const rows = screen.getAllByRole("row").slice(1);
    expect(firstTokenCell(rows[0])).toHaveTextContent("2.6s");
    expect(firstTokenCell(rows[1])).toHaveTextContent("—");
    expect(firstTokenCell(rows[2])).toHaveTextContent("—");
    expect(firstTokenCell(rows[3])).toHaveTextContent("≈3.3s");
    expect(firstTokenCell(rows[4])).toHaveTextContent("1.2s");
    expect(firstTokenCell(rows[4])).not.toHaveTextContent("≈");
  });
});
