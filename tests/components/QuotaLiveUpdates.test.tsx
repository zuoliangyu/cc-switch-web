import type { ReactElement } from "react";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { createInstance } from "i18next";
import { I18nextProvider, initReactI18next } from "react-i18next";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import zh from "@/i18n/locales/zh.json";
import en from "@/i18n/locales/en.json";
import type { QuotaTier, SubscriptionQuota } from "@/types/subscription";
import { SubscriptionQuotaView } from "@/components/SubscriptionQuotaFooter";
import {
  MIN_REFRESH_SPIN_MS,
  QuotaLines,
  REFRESH_RESULT_MS,
} from "@/components/quota/QuotaLines";
import { resetCreditsLine, tierLine } from "@/components/quota/quotaRules";
import {
  AccountQuotaColumn,
  subscriptionQuotaState,
} from "@/components/settings/auth/AccountQuota";

const START_MS = Date.parse("2026-09-09T12:00:00Z");
const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
const iso = (ms: number) => new Date(ms).toISOString();

const testI18n = createInstance();

beforeAll(async () => {
  await testI18n.use(initReactI18next).init({
    lng: "zh",
    fallbackLng: "zh",
    resources: { zh: { translation: zh }, en: { translation: en } },
    interpolation: { escapeValue: false },
  });
});

const withI18n = (ui: ReactElement) => (
  <I18nextProvider i18n={testI18n}>{ui}</I18nextProvider>
);

const advance = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

const baseTiers: QuotaTier[] = [
  { name: "five_hour", utilization: 12, resetsAt: null },
  { name: "seven_day", utilization: 25, resetsAt: null },
];

const agyTiers = (
  geminiFiveHour: string | null,
  geminiWeekly: string | null,
): QuotaTier[] => [
  {
    name: "agy_gemini_five_hour",
    utilization: 10,
    resetsAt: geminiFiveHour,
  },
  { name: "agy_gemini_weekly", utilization: 40, resetsAt: geminiWeekly },
  { name: "agy_third_party_five_hour", utilization: 95, resetsAt: null },
  { name: "agy_third_party_weekly", utilization: 20, resetsAt: null },
];

const makeQuota = (
  tiers: QuotaTier[],
  overrides: Partial<SubscriptionQuota> = {},
): SubscriptionQuota => ({
  tool: "codex",
  credentialStatus: "valid",
  credentialMessage: null,
  success: true,
  tiers,
  extraUsage: null,
  error: null,
  queriedAt: null,
  ...overrides,
});

const view = (quota: SubscriptionQuota, inline = true, refetch = vi.fn()) =>
  withI18n(
    <SubscriptionQuotaView
      quota={quota}
      loading={false}
      refetch={refetch}
      inline={inline}
    />,
  );

const openResets = (count: number) => {
  fireEvent.click(
    screen.getByRole("button", { name: `查看 ${count} 次重置各自的到期时间` }),
  );
  return screen.getByRole("dialog", { name: "存下的限额重置" });
};

const openTiers = () => {
  fireEvent.click(screen.getByRole("button", { name: "查看各档额度" }));
  return screen.getByRole("dialog", { name: "各档额度" });
};

describe("live quota updates", () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.setSystemTime(START_MS);
    await testI18n.changeLanguage("zh");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it("counts resets down on the card, drops expired ones and stops the timer", () => {
    render(
      view(
        makeQuota(baseTiers, {
          resetCredits: {
            expiresAt: [iso(START_MS + HOUR_MS), iso(START_MS + 10 * DAY_MS)],
          },
        }),
      ),
    );
    expect(screen.getByText("2")).toHaveClass("text-orange-500");
    const dialog = openResets(2);
    expect(within(dialog).getByText("1h00m后")).toBeInTheDocument();

    advance(2 * MINUTE_MS);
    expect(within(dialog).getByText("58m后")).toBeInTheDocument();

    // 第一次到期：弹窗收起，只剩 1 次，颜色回到绿色
    advance(58 * MINUTE_MS);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText("1")).toHaveClass("text-green-600");
    expect(screen.getByRole("button")).toHaveTextContent(
      "每周 75% · 重置 1 次",
    );

    // 第二次到期：重置那段消失，每周那行恢复完整写法，不再计时
    advance(10 * DAY_MS);
    expect(screen.queryByText(/重置/)).not.toBeInTheDocument();
    expect(screen.getByRole("button")).toHaveTextContent("每周剩余 75%");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("turns the reset count orange when it crosses the 3-day threshold", () => {
    render(
      view(
        makeQuota(baseTiers, {
          resetCredits: { expiresAt: [iso(START_MS + 3 * DAY_MS + 45_000)] },
        }),
      ),
    );
    expect(screen.getByText("1")).toHaveClass("text-green-600");
    advance(MINUTE_MS);
    expect(screen.getByText("1")).toHaveClass("text-orange-500");
  });

  it("stops the timer once only a non-expiring reset remains", () => {
    render(
      view(
        makeQuota(baseTiers, {
          resetCredits: { expiresAt: [iso(START_MS + 45_000), null] },
        }),
      ),
    );
    expect(vi.getTimerCount()).toBe(1);
    advance(MINUTE_MS);
    expect(screen.getByText("1")).toHaveClass("text-green-600");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("removes the reset row from the expanded bars and the Accounts column once expired", async () => {
    const quota = makeQuota(baseTiers, {
      resetCredits: {
        expiresAt: [iso(START_MS + HOUR_MS), iso(START_MS + 10 * DAY_MS)],
      },
    });
    const column = withI18n(
      <AccountQuotaColumn
        login="codex@example.com"
        state={subscriptionQuotaState(testI18n.t, quota, false, "zh")}
        queriedAt={null}
        loading={false}
        onRefresh={vi.fn()}
      />,
    );
    for (const ui of [view(quota, false), column]) {
      vi.setSystemTime(START_MS);
      const { unmount } = render(ui);
      const dialog = openResets(2);
      advance(2 * MINUTE_MS);
      expect(within(dialog).getByText("58m后")).toBeInTheDocument();
      advance(58 * MINUTE_MS);
      expect(screen.getByText("剩余 1 次")).toBeInTheDocument();
      advance(10 * DAY_MS);
      expect(screen.queryByText("重置")).not.toBeInTheDocument();
      unmount();
    }

    // 语言一换，已经建好的行立刻按新语言写
    vi.setSystemTime(START_MS);
    render(column);
    await act(async () => void (await testI18n.changeLanguage("en")));
    expect(
      screen.getByRole("button", {
        name: "Show when each of the 2 resets expires",
      }),
    ).toHaveTextContent("Expires Sep 9");
  });

  it("ticks the tier list while open, keeps pace anchored to the query time and clears past resets", () => {
    render(
      view(
        makeQuota(agyTiers(null, iso(START_MS + HOUR_MS)), {
          tool: "agy",
          queriedAt: START_MS,
        }),
      ),
    );
    const dialog = openTiers();
    expect(within(dialog).getByText("1h00m后重置")).toBeInTheDocument();
    const badge = () => dialog.querySelector('[data-pace-badge="behind"]');
    expect(badge()).not.toBeNull();

    advance(2 * MINUTE_MS);
    expect(within(dialog).getByText("58m后重置")).toBeInTheDocument();
    expect(badge()).not.toBeNull();

    advance(58 * MINUTE_MS);
    expect(within(dialog).queryByText(/后重置/)).not.toBeInTheDocument();
  });

  it("schedules nothing while the tier list is closed and is fresh when opened later", () => {
    render(
      view(makeQuota(agyTiers(null, iso(START_MS + HOUR_MS)), { tool: "agy" })),
    );
    expect(vi.getTimerCount()).toBe(0);
    advance(15 * MINUTE_MS);
    const dialog = openTiers();
    expect(within(dialog).getByText("45m后重置")).toBeInTheDocument();
    fireEvent.keyDown(dialog, { key: "Escape" });
    advance(1000);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("shares one timer between the card and the open tier list, then hands it over", () => {
    const setIntervalSpy = vi.spyOn(globalThis, "setInterval");
    render(
      view(
        makeQuota(agyTiers(iso(START_MS + 45_000), iso(START_MS + HOUR_MS)), {
          tool: "agy",
        }),
      ),
    );
    const dialog = openTiers();
    expect(setIntervalSpy).toHaveBeenCalledTimes(1);

    // 卡片上那档到期后停表，明细里还没到期的那档接着走
    advance(MINUTE_MS);
    expect(within(dialog).getByText("59m后重置")).toBeInTheDocument();
    expect(setIntervalSpy).toHaveBeenCalledTimes(2);
    advance(59 * MINUTE_MS);
    expect(within(dialog).queryByText(/后重置/)).not.toBeInTheDocument();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("does not bring back expired entries when new data arrives between ticks", () => {
    const line = (now: number, expiresAt: number[]) =>
      resetCreditsLine(
        testI18n.t,
        { expiresAt: expiresAt.map(iso) },
        { now, locale: "zh" },
      )!;
    const { rerender } = render(
      withI18n(
        <QuotaLines
          lines={[line(START_MS, [START_MS + 5 * HOUR_MS])]}
          queriedAt={START_MS}
        />,
      ),
    );
    advance(20_000);
    rerender(
      withI18n(
        <QuotaLines
          lines={[
            line(START_MS + 20_000, [START_MS + 19_000, START_MS + 60_000]),
          ]}
          queriedAt={START_MS + 20_000}
        />,
      ),
    );
    expect(screen.getByText("1")).toBeInTheDocument();
    expect(screen.queryByText("2")).not.toBeInTheDocument();
    advance(40_000);
    expect(screen.queryByText(/重置/)).not.toBeInTheDocument();
  });

  it("stops the card timer once the tier's reset has passed", () => {
    const line = tierLine(
      testI18n.t,
      { name: "five_hour", utilization: 20, resetsAt: iso(START_MS + 45_000) },
      "5 小时",
    );
    render(withI18n(<QuotaLines lines={[line]} queriedAt={null} />));
    expect(vi.getTimerCount()).toBe(1);
    advance(MINUTE_MS);
    expect(screen.queryByText("0m")).not.toBeInTheDocument();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("does not leave the refresh icon stuck when an expiry collapses the split column", () => {
    const refetch = vi.fn();
    render(
      view(
        makeQuota(baseTiers, {
          resetCredits: {
            expiresAt: [iso(START_MS + 45_000), iso(START_MS + 10 * DAY_MS)],
          },
        }),
        true,
        refetch,
      ),
    );
    const weekly = screen.getByText("75%").closest("[title]")!;
    fireEvent.mouseEnter(weekly);
    fireEvent.click(weekly);
    expect(refetch).toHaveBeenCalledTimes(1);
    advance(MINUTE_MS);
    advance(MIN_REFRESH_SPIN_MS + REFRESH_RESULT_MS);
    expect(screen.getByTestId("quota-refresh-icon")).toHaveClass(
      "group-hover:block",
    );
  });
});
