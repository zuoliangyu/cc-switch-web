import { fireEvent, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { UsageHeatmap } from "@/components/usage/UsageHeatmap";
import { resolveUsageRange } from "@/lib/usageRange";
import { renderWithQueryClient as render } from "../utils/testQueryClient";

const trends = vi.hoisted(() => vi.fn());
const firstDate = vi.hoisted(() => vi.fn());
vi.mock("@/lib/query/usage", () => ({
  useUsageTrends: trends,
  useUsageFirstDate: firstDate,
}));

describe("全部时间热力图", () => {
  it("全部时间从零开始，热力图的结束时间持续跟随当前时间", () => {
    expect(resolveUsageRange({ preset: "all" }, 9000000)).toEqual({
      startDate: 0,
      endDate: 9000,
    });
    expect(
      resolveUsageRange(
        {
          preset: "custom",
          customStartDate: 1,
          customEndDate: 2,
          liveEndTime: true,
        },
        9000000,
      ),
    ).toEqual({ startDate: 1, endDate: 9000 });
  });

  it("按本地日期展示用量，支持键盘查看，深浅跟着指标条选的指标", () => {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    // 最早一条就在今天：只画一段 53 周
    firstDate.mockReturnValue({
      isSuccess: true,
      isPending: false,
      data: null,
    });
    trends.mockReturnValue({
      isLoading: false,
      data: [
        {
          date: today.toISOString(),
          requestCount: 3,
          totalInputTokens: 100,
          totalOutputTokens: 50,
          totalCacheCreationTokens: 10,
          totalCacheReadTokens: 20,
          totalCost: "1.5",
        },
      ],
    });
    const { rerender } = render(
      <UsageHeatmap metric="tokens" appType="codex" refreshIntervalMs={0} />,
    );
    expect(trends).toHaveBeenCalledWith(
      expect.objectContaining({ preset: "custom", liveEndTime: true }),
      expect.objectContaining({ appType: "codex" }),
      expect.objectContaining({ enabled: true }),
    );
    // 日格是原生按钮（上游 b00a3efb），键盘可聚焦，聚焦时显示同一张提示卡
    const todayKey = `${today.getFullYear()}-${today.getMonth() + 1}-${today.getDate()}`;
    const day = document.querySelector<HTMLElement>(
      `[data-day-key="${todayKey}"]`,
    )!;
    expect(day.tagName).toBe("BUTTON");
    expect(day).not.toHaveAttribute("tabindex", "-1");
    fireEvent.focus(day);
    expect(screen.getByRole("tooltip")).toHaveTextContent("180");
    fireEvent.blur(day);
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
    const tokensStyle = day.getAttribute("style");
    rerender(
      <UsageHeatmap metric="requests" appType="codex" refreshIntervalMs={0} />,
    );
    const dayByRequests = document.querySelector<HTMLElement>(
      `[data-day-key="${todayKey}"]`,
    )!;
    expect(dayByRequests).toBeInTheDocument();
    // 只有一天有数据：换指标后它仍是最深一档
    expect(dayByRequests.getAttribute("style")).toBe(tokensStyle);
  });
});
