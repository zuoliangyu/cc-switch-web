import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { TFunction } from "i18next";
import { QuotaMeter } from "@/components/quota/QuotaMeter";
import {
  QuotaPaceBadge,
  QuotaPaceSlot,
} from "@/components/quota/QuotaPaceBadge";
import {
  calendarMonthWindowMs,
  computeQuotaPace,
  formatQuotaPaceHint,
  quotaLinePace,
  tierWindowMs,
  type QuotaPace,
} from "@/components/quota/quotaPace";
import { showsQuotaPace } from "@/components/quota/useQuotaPaceDisplay";
import { tierLine } from "@/components/quota/quotaRules";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const FIVE_HOURS = 5 * HOUR;

const t = ((key: string, options?: Record<string, unknown>) => {
  const templates: Record<string, string> = {
    "quota.tierLeft": "{{labelSp}}剩余 {{value}}%",
    "quota.tierUsedUp": "{{labelSp}}已用完",
    "quota.left": "剩余 {{value}}%",
    "quota.tierUsed": "{{labelSp}}已用 {{value}}%",
    "quota.used": "已用 {{value}}%",
    "quota.pace.behind": "时间进度 {{elapsed}}%（低于进度 {{diff}}%）",
    "quota.pace.ahead": "时间进度 {{elapsed}}%（超出进度 {{diff}}%）",
    "quota.pace.fast": "时间进度 {{elapsed}}%（超出进度 {{diff}}%，消耗极快）",
    "quota.pace.onPace": "时间进度 {{elapsed}}%（与进度持平）",
  };
  return (templates[key] ?? key).replace(/\{\{(\w+)\}\}/g, (_, name) =>
    String(options?.[name] ?? ""),
  );
}) as unknown as TFunction;

const iso = (ms: number) => new Date(ms).toISOString();

describe("quotaPace", () => {
  const now = Date.parse("2026-12-08T07:23:00Z");

  it("computes pace for 5-hour and weekly windows in used mode", () => {
    // 5 小时窗口还剩 4h02m（已过 58 分钟 ≈ 19.33%），已用 5% → 低于进度 14%
    const fiveHour = quotaLinePace(
      tierLine(
        t,
        {
          name: "agy_gemini_five_hour",
          utilization: 5,
          resetsAt: iso(now + 4 * HOUR + 2 * MINUTE),
        },
        "Gemini 5 小时",
        { display: "used" },
      ),
      now,
    )!;
    expect(fiveHour.markerPercent).toBeCloseTo((58 / 300) * 100, 2);
    expect(fiveHour).toMatchObject({
      elapsedRounded: 19,
      deltaPercent: -14,
      status: "behind",
    });
    expect(formatQuotaPaceHint(t, fiveHour)).toBe(
      "时间进度 19%（低于进度 14%）",
    );

    // 每周窗口还剩 4d20h（已过 52h ≈ 30.95%），已用 24% → 低于进度 7%
    const weekly = quotaLinePace(
      tierLine(
        t,
        {
          name: "agy_gemini_weekly",
          utilization: 24,
          resetsAt: iso(now + 116 * HOUR),
        },
        "Gemini 每周",
        { display: "used" },
      ),
      now,
    );
    expect(weekly).toMatchObject({
      elapsedRounded: 31,
      deltaPercent: -7,
      status: "behind",
    });
  });

  it("mirrors marker position in left mode while keeping status consistent", () => {
    // 5 小时已过 1 小时（20%），已用 45% → 超出进度 25%（极快）
    const pace = (display: "left" | "used") =>
      quotaLinePace(
        tierLine(
          t,
          {
            name: "five_hour",
            utilization: 45,
            resetsAt: iso(now + 4 * HOUR),
          },
          "5 小时",
          { display },
        ),
        now,
      )!;
    expect(pace("left")).toMatchObject({
      markerRounded: 80,
      display: "left",
      status: "fast",
      deltaPercent: 25,
    });
    expect(pace("used")).toMatchObject({
      markerRounded: 20,
      display: "used",
      status: "fast",
    });
    expect(formatQuotaPaceHint(t, pace("left"))).toBe(
      "时间进度 20%（超出进度 25%，消耗极快）",
    );
  });

  it.each([
    [17, "behind"],
    [18, "on_pace"],
    [20, "on_pace"],
    [22, "on_pace"],
    [23, "ahead"],
    [39, "ahead"],
    [40, "fast"],
  ])("classifies %i%% used at 20%% elapsed as %s", (used, status) => {
    expect(
      computeQuotaPace({
        left: 100 - used,
        resetsAt: iso(now + 4 * HOUR),
        windowMs: FIVE_HOURS,
        now,
        display: "used",
      })?.status,
    ).toBe(status);
  });

  it("anchors elapsed time to queriedAt for stale snapshots while still hiding past resetsAt", () => {
    const resetsAt = iso(now + 4 * HOUR);
    const at = (current: number, queriedAt: number) =>
      computeQuotaPace({
        left: 70,
        resetsAt,
        windowMs: FIVE_HOURS,
        now: current,
        queriedAt,
        display: "used",
      });
    // 2 小时后仍展示旧快照：不能按现在的 60% 把旧数据误算成低于进度
    expect(at(now + 2 * HOUR, now)).toMatchObject({
      elapsedRounded: 20,
      deltaPercent: 10,
      status: "ahead",
    });
    // 越过重置点后仍按现在隐藏
    expect(at(now + 4 * HOUR + 1000, now)).toBeNull();
    // queriedAt 无效时回退到现在
    expect(at(now + 2 * HOUR, 0)).toMatchObject({
      elapsedRounded: 60,
      status: "behind",
    });
  });

  it("computes calendar month windows including month-end clamping and the billing time zone", () => {
    const month = (at: string) => calendarMonthWindowMs(Date.parse(at));
    expect(month("2027-01-01T00:00:00Z")).toBe(31 * DAY);
    expect(month("2026-03-01T00:00:00Z")).toBe(28 * DAY);
    // 3 月 31 日倒推一个月对齐 2 月 28 日
    expect(month("2026-03-31T00:00:00Z")).toBe(31 * DAY);
    // 带时区偏移时按账单时区的日期算，得 28 天而非转 UTC 后的 31 天
    const tzReset = "2026-03-01T00:00:00+08:00";
    expect(tierWindowMs("monthly", Date.parse(tzReset), tzReset)).toBe(
      28 * DAY,
    );
    expect(
      tierWindowMs("completions", Date.parse("2027-01-01T00:00:00Z")),
    ).toBe(31 * DAY);
    expect(tierWindowMs("12_hour", now)).toBe(12 * HOUR);
    expect(tierWindowMs("14_day", now)).toBe(14 * DAY);
    expect(tierWindowMs("balance", now)).toBeNull();
  });

  it("uses the supplied billing period and skips ambiguous or inferred windows", () => {
    const at = Date.parse("2027-02-01T00:00:00Z");
    const line = { key: "monthly", left: 91, resetsAt: "2027-02-28T00:00:00Z" };
    expect(quotaLinePace(line, at)).toBeNull();
    expect(
      quotaLinePace({ ...line, paceWindow: { seconds: 28 * 86400 } }, at),
    ).toMatchObject({ elapsedRounded: 4, status: "ahead" });
    expect(
      quotaLinePace(
        {
          key: "five_hour",
          left: 40,
          resetsAt: "2027-02-01T04:00:00Z",
          paceWindow: "unknown",
        },
        at,
      ),
    ).toBeNull();
  });

  it.each([
    ["no reset time", 95, null],
    ["a blank reset time", 95, "   "],
    ["a used-up tier", 0, iso(now + 2.5 * HOUR)],
    ["a tier rounding to used up", 0.5, iso(now + 2.5 * HOUR)],
    ["a past reset", 50, iso(now - 1000)],
    ["a reset further away than the window", 80, iso(now + 5 * HOUR)],
  ])("hides pace for %s", (_, left, resetsAt) => {
    expect(
      computeQuotaPace({ left, resetsAt, windowMs: FIVE_HOURS, now }),
    ).toBeNull();
  });

  it("uses preserved tierName when callers override the key, and honors paceDisabled", () => {
    const line = tierLine(
      t,
      {
        name: "five_hour",
        utilization: 5,
        resetsAt: `  ${iso(now + 4 * HOUR)}  `,
      },
      "5 小时",
      { display: "used" },
    );
    // UsageFooter 为避免列表 key 冲突会改写 key
    expect(quotaLinePace({ ...line, key: "0-five_hour" }, now)).toMatchObject({
      elapsedRounded: 20,
      status: "behind",
    });
    expect(quotaLinePace({ ...line, paceDisabled: true }, now)).toBeNull();
  });

  it("projects run-out from the average burn rate, anchored at the query time", () => {
    // 窗口过了一半已用 90%：每小时 36%，剩下 10% 约 17 分钟用完
    const queriedAt = now - 30 * MINUTE;
    const fast = computeQuotaPace({
      left: 10,
      resetsAt: iso(queriedAt + 2.5 * HOUR),
      windowMs: FIVE_HOURS,
      now,
      queriedAt,
    })!;
    expect(Math.round((fast.runsOutAt! - queriedAt) / MINUTE)).toBe(17);

    // 撑得到重置、或一点没用：不推算
    for (const [left, resetIn] of [
      [85, 104 * MINUTE],
      [100, HOUR],
    ]) {
      expect(
        computeQuotaPace({
          left,
          resetsAt: iso(now + resetIn),
          windowMs: FIVE_HOURS,
          now,
        })?.runsOutAt,
      ).toBeNull();
    }
  });

  it("reads an untouched tier without a reset time as roomy, with no marker", () => {
    const untouched = (resetsAt: string | null, name: string, used = 0) =>
      quotaLinePace(
        tierLine(t, { name, utilization: used, resetsAt }, ""),
        now,
      );
    for (const resetsAt of [null, "   "]) {
      const pace = untouched(resetsAt, "agy_third_party_five_hour")!;
      expect(pace).toMatchObject({ status: "behind", notStarted: true });
      expect(formatQuotaPaceHint(t, pace)).toBe("quota.pace.notStarted");
      const { container, unmount } = render(
        <QuotaMeter percent={100} fillClassName="bg-green-500" pace={pace} />,
      );
      expect(container.querySelector("[data-pace-marker]")).toBeNull();
      unmount();
    }
    expect(untouched(null, "five_hour", 3)).toBeNull();
    expect(untouched(null, "mystery_tier")).toBeNull();
  });

  // Web 没有托盘面板：桌面版写下的 tray 按关处理，main 按开处理
  it("maps the stored display mode to on or off", () => {
    expect(showsQuotaPace(undefined)).toBe(true);
    expect(showsQuotaPace("all")).toBe(true);
    expect(showsQuotaPace("main")).toBe(true);
    expect(showsQuotaPace("tray")).toBe(false);
    expect(showsQuotaPace("off")).toBe(false);
  });
});

const paceOf = (patch: Partial<QuotaPace>): QuotaPace => ({
  markerPercent: 20,
  markerRounded: 20,
  display: "used",
  elapsedPercent: 20,
  elapsedRounded: 20,
  deltaPercent: -15,
  status: "behind",
  runsOutAt: null,
  ...patch,
});

describe("QuotaMeter", () => {
  it("draws the marker and colors the over-pace part", () => {
    const { container, rerender } = render(
      <QuotaMeter
        percent={5}
        fillClassName="bg-green-500"
        display="used"
        pace={paceOf({})}
      />,
    );
    const marker = () =>
      container.querySelector<HTMLElement>("[data-pace-marker]");
    const fill = () =>
      container.querySelector<HTMLElement>(".rounded-full > span");
    expect(marker()?.dataset.paceMarker).toBe("behind");
    expect(marker()?.style.left).toBe("20%");
    expect(fill()?.style.width).toBe("5%");

    rerender(
      <QuotaMeter
        percent={35}
        fillClassName="bg-green-500"
        display="used"
        pace={paceOf({ status: "ahead", deltaPercent: 15 })}
      />,
    );
    expect(marker()?.className).toContain("amber");
    expect(fill()?.style.backgroundImage).toContain("var(--quota-pace-over)");

    rerender(
      <QuotaMeter
        percent={50}
        fillClassName="bg-green-500"
        display="used"
        pace={paceOf({ status: "fast", deltaPercent: 30 })}
      />,
    );
    expect(marker()?.className).toContain("red");
    expect(fill()?.style.backgroundImage).toContain("var(--quota-pace-fast)");

    // 剩余模式极快：缺口铺红色底纹
    rerender(
      <QuotaMeter
        percent={50}
        fillClassName="bg-green-500"
        display="left"
        pace={paceOf({ status: "fast", display: "left", markerPercent: 80 })}
      />,
    );
    expect(
      container.querySelector<HTMLElement>(".rounded-full")?.style
        .backgroundImage,
    ).toContain("var(--quota-pace-fast-deficit)");

    rerender(
      <QuotaMeter percent={50} fillClassName="bg-green-500" pace={null} />,
    );
    expect(marker()).toBeNull();
  });

  it.each([
    ["warning", "fast", true],
    ["warning", "ahead", false],
    ["danger", "fast", false],
  ] as const)(
    "on a %s bar, %s overshoot shown: %s",
    (tone, status, overlaid) => {
      const { container } = render(
        <QuotaMeter
          percent={85}
          fillClassName="bg-orange-500"
          display="used"
          tone={tone}
          pace={paceOf({ status })}
        />,
      );
      const image = container.querySelector<HTMLElement>(
        ".rounded-full > span",
      )!.style.backgroundImage;
      expect(image.includes("var(--quota-pace-fast)")).toBe(overlaid);
    },
  );
});

describe("QuotaPaceBadge", () => {
  const badgeText = (
    pace: Partial<QuotaPace>,
    showRunOut = true,
    now = 1_000,
  ) => {
    const { container, unmount } = render(
      <QuotaPaceBadge pace={paceOf(pace)} showRunOut={showRunOut} now={now} />,
    );
    const text = container.querySelector("[data-pace-badge]")?.textContent;
    unmount();
    return text;
  };

  it("names each pace, and turns over-pace badges into a run-out countdown", () => {
    expect(badgeText({ status: "behind" })).toBe("quota.pace.badgeRoomy");
    expect(badgeText({ status: "on_pace" })).toBe("quota.pace.badgeNormal");
    const runsOutAt = 1_000 + 40 * MINUTE;
    expect(badgeText({ status: "ahead", runsOutAt })).toBe(
      "quota.pace.runsOutIn",
    );
    // 卡片上只写状态词
    expect(badgeText({ status: "ahead", runsOutAt }, false)).toBe(
      "quota.pace.badgeAhead",
    );
  });

  it("falls back to the status word when run-out is past or under a minute away", () => {
    const fast = (left: number) =>
      badgeText({ status: "fast", runsOutAt: 1_000 + left });
    expect(fast(-1)).toBe("quota.pace.badgeFast");
    expect(fast(59_999)).toBe("quota.pace.badgeFast");
    expect(fast(60_000)).toBe("quota.pace.runsOutIn");
  });
});

describe("QuotaPaceSlot", () => {
  const ghosts = (container: HTMLElement) =>
    [...container.querySelectorAll('[aria-hidden="true"]')].map(
      (ghost) => ghost.textContent,
    );

  it("reserves the column's badge width on rows without a badge", () => {
    const { container } = render(
      <QuotaPaceSlot pace={null} columnStatuses={["behind", "ahead"]} />,
    );
    expect(container.querySelector("[data-pace-badge]")).toBeNull();
    expect(ghosts(container)).toEqual([
      "quota.pace.badgeRoomy",
      "quota.pace.badgeAhead",
    ]);
  });

  it("stacks the row's own badge over the other statuses only", () => {
    const { container } = render(
      <QuotaPaceSlot
        pace={paceOf({ status: "behind" })}
        columnStatuses={["behind", "fast"]}
      />,
    );
    expect(container.querySelectorAll("[data-pace-badge]")).toHaveLength(1);
    expect(ghosts(container)).toEqual(["quota.pace.badgeFast"]);
  });

  it("takes no space when the column has no badge at all", () => {
    const { container } = render(
      <QuotaPaceSlot pace={null} columnStatuses={[]} />,
    );
    expect(container.firstChild).toBeNull();
  });
});
