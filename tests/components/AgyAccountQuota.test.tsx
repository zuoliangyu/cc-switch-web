import type { ReactNode } from "react";
import {
  QueryClient,
  QueryClientProvider,
  useQuery,
} from "@tanstack/react-query";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createInstance } from "i18next";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { AgyAccountQuota } from "@/components/settings/auth/AccountQuota";
import AgyAccountQuotaFooter from "@/components/AgyAccountQuotaFooter";
import { RefreshAllQuotaButton } from "@/components/settings/auth/RefreshAllQuotaButton";
import {
  agyAuthStatusQuery,
  invalidateAgyLoginCaches,
  syncAgyLoginOnWindowFocus,
  useAgyAccountQuota,
} from "@/lib/query/subscription";
import type {
  AgyAccountQuota as AgyAccountQuotaResult,
  SubscriptionQuota,
} from "@/types/subscription";
import zh from "@/i18n/locales/zh.json";

// 上游 b825b1b9 的 AgyAccountQuota 用例改写。D4 时 Web 没有「只手动查询」开关，
// 只收了自动模式的几条；D5 迁入 9d464634 后，文件末尾补上上游 manual-idle 的几条。

const mocks = vi.hoisted(() => ({
  getAgyAccountQuota: vi.fn(),
  getAgyAccountLastQuota: vi.fn(),
  getSettings: vi.fn(),
  authGetStatus: vi.fn(),
}));

vi.mock("@/lib/api/subscription", () => ({
  subscriptionApi: {
    getAgyAccountQuota: mocks.getAgyAccountQuota,
    getAgyAccountLastQuota: mocks.getAgyAccountLastQuota,
  },
}));

vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  authApi: { authGetStatus: mocks.authGetStatus },
  settingsApi: { get: mocks.getSettings },
}));

const i18n = createInstance();
beforeAll(async () => {
  await i18n.use(initReactI18next).init({
    lng: "zh",
    resources: { zh: { translation: zh } },
    interpolation: { escapeValue: false },
  });
});

function makeQuota(
  overrides: Partial<SubscriptionQuota> = {},
): SubscriptionQuota {
  return {
    tool: "agy",
    credentialStatus: "valid",
    credentialMessage: null,
    success: true,
    tiers: [{ name: "agy_gemini_five_hour", utilization: 30, resetsAt: null }],
    extraUsage: null,
    error: null,
    queriedAt: Date.now() - 2 * 60 * 60 * 1000,
    ...overrides,
  };
}

const NOT_FOUND_QUOTA: SubscriptionQuota = {
  tool: "agy",
  credentialStatus: "not_found",
  credentialMessage: null,
  success: false,
  tiers: [],
  extraUsage: null,
  error: null,
  queriedAt: null,
};

function newClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false, retryDelay: 0 } },
  });
}

function wrapperFor(client: QueryClient) {
  return ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <I18nextProvider i18n={i18n}>{children}</I18nextProvider>
    </QueryClientProvider>
  );
}

const refreshButton = (login: string) =>
  screen.getByRole("button", { name: `刷新 ${login} 的额度` });

describe("AgyAccountQuota", () => {
  beforeEach(() => {
    mocks.getAgyAccountQuota.mockReset();
    mocks.getAgyAccountLastQuota.mockReset();
    mocks.getSettings.mockReset();
    mocks.getSettings.mockResolvedValue({});
    mocks.authGetStatus.mockReset();
  });

  it("shows the stored local snapshot with a disabled refresh button for non-current accounts", async () => {
    const user = userEvent.setup();
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());

    render(
      <AgyAccountQuota accountId="b" login="b@example.com" isCurrent={false} />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(await screen.findByText(/剩余 70%/)).toBeInTheDocument();
    expect(screen.getByText("2 小时前")).toBeInTheDocument();
    expect(mocks.getAgyAccountLastQuota).toHaveBeenCalledWith("b");
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();

    const button = refreshButton("b@example.com");
    expect(button).toHaveAttribute("aria-disabled", "true");
    await user.click(button);
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
    expect(mocks.getAgyAccountLastQuota).toHaveBeenCalledTimes(1);
  });

  it("shows the switch-to-check hint when a non-current account has no local snapshot", async () => {
    const user = userEvent.setup();
    mocks.getAgyAccountLastQuota.mockResolvedValue(null);

    render(
      <AgyAccountQuota accountId="b" login="b@example.com" isCurrent={false} />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(
      await screen.findByText(zh.authCenter.agy.quotaNotCurrent),
    ).toBeInTheDocument();
    const button = refreshButton("b@example.com");
    expect(button).toHaveAttribute("aria-disabled", "true");
    // 重复点击置灰的刷新按钮不会卸载整列，也不会触发查询
    await user.click(button);
    await user.click(button);
    expect(
      screen.getByText(zh.authCenter.agy.quotaNotCurrent),
    ).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
  });

  it("falls back to the switch-to-check hint when a stored non-current snapshot is unsuccessful", async () => {
    mocks.getAgyAccountLastQuota.mockResolvedValue({
      ...NOT_FOUND_QUOTA,
      credentialStatus: "valid",
      error: "stale failure",
    });

    render(
      <AgyAccountQuota accountId="b" login="b@example.com" isCurrent={false} />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(
      await screen.findByText(zh.authCenter.agy.quotaNotCurrent),
    ).toBeInTheDocument();
    expect(screen.queryByText("stale failure")).not.toBeInTheDocument();
  });

  it("queries the live quota for the current account and switches to the local snapshot when it is no longer current", async () => {
    const snapshot = makeQuota({
      tiers: [
        { name: "agy_gemini_five_hour", utilization: 15, resetsAt: null },
      ],
    });
    mocks.getAgyAccountQuota.mockResolvedValue(snapshot);
    mocks.getAgyAccountLastQuota.mockResolvedValue(snapshot);

    const { rerender } = render(
      <AgyAccountQuota accountId="a" login="a@example.com" isCurrent />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(await screen.findByText(/剩余 85%/)).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false);
    expect(refreshButton("a@example.com")).toHaveAttribute(
      "aria-disabled",
      "false",
    );

    rerender(
      <AgyAccountQuota accountId="a" login="a@example.com" isCurrent={false} />,
    );

    expect(await screen.findByText(/剩余 85%/)).toBeInTheDocument();
    expect(mocks.getAgyAccountLastQuota).toHaveBeenCalledWith("a");
    expect(refreshButton("a@example.com")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
  });

  it("resets cached not_found without removing the query and refreshes auth status before quota queries in invalidateAgyLoginCaches", async () => {
    const order: string[] = [];
    const client = newClient();
    client.setQueryData(["agy_oauth", "quota", "a"], makeQuota());
    client.setQueryData(["agy_oauth", "quota", "b"], NOT_FOUND_QUOTA);
    client.setQueryData(["agy_oauth", "last_quota", "a"], null);
    client.setQueryData(agyAuthStatusQuery.queryKey, {
      provider: "agy_oauth",
      authenticated: true,
      default_account_id: "a",
      accounts: [],
    });
    const unsubscribe = client.getQueryCache().subscribe((event) => {
      if (event.type === "updated" && event.action.type === "invalidate") {
        order.push(event.query.queryKey.join(":"));
      }
    });

    await invalidateAgyLoginCaches(client);
    unsubscribe();

    expect(client.getQueryData(["agy_oauth", "quota", "b"])).toBeUndefined();
    expect(
      client.getQueryCache().find({ queryKey: ["agy_oauth", "quota", "b"] }),
    ).toBeDefined();
    expect(client.getQueryData(["agy_oauth", "quota", "a"])).toBeDefined();
    expect(
      client.getQueryState(["agy_oauth", "last_quota", "a"])?.isInvalidated,
    ).toBe(true);
    expect(
      client.getQueryState(agyAuthStatusQuery.queryKey)?.isInvalidated,
    ).toBe(true);
    expect(order.indexOf("managed-auth-status:agy_oauth")).toBeLessThan(
      order.indexOf("agy_oauth:quota:a"),
    );
  });

  it("makes Refresh all skip non-current Antigravity quota queries", async () => {
    mocks.getAgyAccountQuota.mockResolvedValue(makeQuota());

    const client = newClient();
    client.setQueryData(agyAuthStatusQuery.queryKey, {
      provider: "agy_oauth",
      authenticated: true,
      default_account_id: "a",
      accounts: [],
    });

    // 绑了非当前号的官方卡也会直接挂着 `["agy_oauth", "quota", id]`
    function DirectObservers() {
      const a = useAgyAccountQuota("a");
      const b = useAgyAccountQuota("b");
      return (
        <span>
          {a.data?.success ? "a-loaded" : "a-idle"}/
          {b.data?.success ? "b-loaded" : "b-idle"}
        </span>
      );
    }

    render(
      <>
        <DirectObservers />
        <RefreshAllQuotaButton />
      </>,
      { wrapper: wrapperFor(client) },
    );

    expect(await screen.findByText("a-loaded/b-loaded")).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(2);

    fireEvent.click(
      screen.getByRole("button", { name: zh.authCenter.quota.refreshAll }),
    );

    await vi.waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(3),
    );
    // 「全部刷新」让当前号跳过后端短时缓存（上游 d1ccdfc4 的 force）
    expect(mocks.getAgyAccountQuota).toHaveBeenLastCalledWith("a", true);
  });

  // 以下几条是上游 manual-idle 用例（D4 时 Web 还没有「自动查询额度」开关，D5 随 9d464634 补上）

  it("keeps current account in manual-idle state without auto-reading disk snapshot when manual-only is enabled", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountQuota.mockResolvedValue(
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 10, resetsAt: null },
        ],
      }),
    );

    render(<AgyAccountQuota accountId="a" login="a@example.com" isCurrent />, {
      wrapper: wrapperFor(newClient()),
    });

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
    expect(mocks.getAgyAccountLastQuota).not.toHaveBeenCalled();

    expect(refreshButton("a@example.com")).toHaveAttribute(
      "aria-disabled",
      "false",
    );
    fireEvent.click(refreshButton("a@example.com"));
    expect(await screen.findByText(/剩余 90%/)).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", true);
  });

  it("recovers to manual-idle instead of hiding the column when a newly current account had cached not_found", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.authGetStatus.mockResolvedValue({
      provider: "agy_oauth",
      authenticated: true,
      default_account_id: "b",
      accounts: [],
    });
    let resolveQuota!: (quota: SubscriptionQuota) => void;
    mocks.getAgyAccountQuota.mockImplementation(
      () =>
        new Promise<SubscriptionQuota>((resolve) => {
          resolveQuota = resolve;
        }),
    );

    const client = newClient();
    // 之前作为非当前号（例如供应商卡片）在共享缓存里留下 not_found
    client.setQueryData(["agy_oauth", "quota", "b"], NOT_FOUND_QUOTA);
    await invalidateAgyLoginCaches(client);

    render(<AgyAccountQuota accountId="b" login="b@example.com" isCurrent />, {
      wrapper: wrapperFor(client),
    });

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    const button = refreshButton("b@example.com");
    expect(button).toHaveAttribute("aria-disabled", "false");

    // 点击手动刷新期间显示「正在查询额度…」+ 转圈，不卸载闪烁
    fireEvent.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-busy", "true"));
    expect(screen.getByText(zh.authCenter.quota.loading)).toBeInTheDocument();

    resolveQuota(
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 20, resetsAt: null },
        ],
      }),
    );
    expect(await screen.findByText(/剩余 80%/)).toBeInTheDocument();
  });

  it("surfaces refetch errors instead of falling back to manual-idle when cached not_found fails to refresh", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.authGetStatus.mockResolvedValue({
      provider: "agy_oauth",
      authenticated: true,
      default_account_id: "b",
      accounts: [],
    });
    mocks.getAgyAccountQuota.mockRejectedValue(
      new Error("Antigravity quota query timed out"),
    );

    const client = newClient();
    client.setQueryData(["agy_oauth", "quota", "b"], NOT_FOUND_QUOTA);
    await invalidateAgyLoginCaches(client);

    render(<AgyAccountQuota accountId="b" login="b@example.com" isCurrent />, {
      wrapper: wrapperFor(client),
    });

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    fireEvent.click(refreshButton("b@example.com"));

    expect(
      await screen.findByText("Antigravity quota query timed out"),
    ).toBeInTheDocument();
    expect(screen.getByText(zh.quota.failed)).toBeInTheDocument();
  });

  it("switches cleanly from a manually queried current row to the local snapshot row when another account becomes current", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    const snapshot = makeQuota({
      tiers: [
        { name: "agy_gemini_five_hour", utilization: 15, resetsAt: null },
      ],
    });
    mocks.getAgyAccountQuota.mockResolvedValue(snapshot);
    mocks.getAgyAccountLastQuota.mockResolvedValue(snapshot);

    const { rerender } = render(
      <AgyAccountQuota accountId="a" login="a@example.com" isCurrent />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    fireEvent.click(refreshButton("a@example.com"));
    expect(await screen.findByText(/剩余 85%/)).toBeInTheDocument();

    rerender(
      <AgyAccountQuota accountId="a" login="a@example.com" isCurrent={false} />,
    );

    expect(await screen.findByText(/剩余 85%/)).toBeInTheDocument();
    expect(mocks.getAgyAccountLastQuota).toHaveBeenCalledWith("a");
    expect(refreshButton("a@example.com")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
  });

  it("makes Refresh all query the idle current account but skip non-current accounts in manual-only mode", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(null);
    mocks.getAgyAccountQuota.mockResolvedValue(
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 40, resetsAt: null },
        ],
      }),
    );

    const client = newClient();
    client.setQueryData(agyAuthStatusQuery.queryKey, {
      provider: "agy_oauth",
      authenticated: true,
      default_account_id: "a",
      accounts: [],
    });

    render(
      <>
        <AgyAccountQuota accountId="a" login="a@example.com" isCurrent />
        <AgyAccountQuota
          accountId="b"
          login="b@example.com"
          isCurrent={false}
        />
        <RefreshAllQuotaButton />
      </>,
      { wrapper: wrapperFor(client) },
    );

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    expect(
      await screen.findByText(zh.authCenter.agy.quotaNotCurrent),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: zh.authCenter.quota.refreshAll }),
    );

    expect(await screen.findByText(/剩余 60%/)).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(1);
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", true);
  });

  it("deduplicates concurrent window-focus sync across multiple AgyAccountQuotaFooter cards", async () => {
    mocks.getSettings.mockResolvedValue({});
    mocks.authGetStatus
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "a",
        accounts: [],
      })
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "b",
        accounts: [],
      });

    let resolveQuotaB!: (quota: AgyAccountQuotaResult) => void;
    mocks.getAgyAccountQuota.mockImplementation((id: string) => {
      if (id === "a") {
        return Promise.resolve(
          makeQuota({
            tiers: [
              { name: "agy_gemini_five_hour", utilization: 10, resetsAt: null },
            ],
          }),
        );
      }
      return new Promise<AgyAccountQuotaResult>((resolve) => {
        resolveQuotaB = resolve;
      });
    });

    const client = newClient();
    // 目标账号 b 预先有非 not_found 快照，确保无去重时第二次 invalidateQueries 会触发 cancelRefetch 重发请求
    client.setQueryData(
      ["agy_oauth", "quota", "b"],
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 50, resetsAt: null },
        ],
      }),
    );

    render(
      <>
        <AgyAccountQuotaFooter accountId="a" isCurrent />
        <AgyAccountQuotaFooter accountId="b" isCurrent={false} />
      </>,
      { wrapper: wrapperFor(client) },
    );

    expect(await screen.findByText("剩余 90%")).toBeInTheDocument();
    expect(screen.getByText("剩余 50%")).toBeInTheDocument();
    await waitFor(() => expect(mocks.authGetStatus).toHaveBeenCalledTimes(1));
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(1);

    mocks.authGetStatus.mockClear();
    mocks.getAgyAccountQuota.mockClear();

    // 两张卡各自订阅回焦（上游 d1ccdfc4），一次 focus 事件只查一次登录状态
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });

    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(1),
    );
    expect(mocks.authGetStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("b", false);

    // 等待一轮微任务后再校验，确保没有被 cancelRefetch 取消重发第二次查询
    await act(async () => {
      await Promise.resolve();
    });
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveQuotaB(
        makeQuota({
          tiers: [
            { name: "agy_gemini_five_hour", utilization: 20, resetsAt: null },
          ],
        }),
      );
    });

    expect(await screen.findByText("剩余 80%")).toBeInTheDocument();
    expect(mocks.authGetStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(1);
  });

  it("releases the focus-sync lock once auth_status completes so a later focus during a slow quota fetch is not swallowed", async () => {
    mocks.getSettings.mockResolvedValue({});
    mocks.authGetStatus
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "a",
        accounts: [],
      })
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "b",
        accounts: [],
      })
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "c",
        accounts: [],
      });

    let resolveQuotaB!: (quota: AgyAccountQuotaResult) => void;
    mocks.getAgyAccountQuota.mockImplementation((id: string) => {
      if (id === "b") {
        return new Promise<AgyAccountQuotaResult>((resolve) => {
          resolveQuotaB = resolve;
        });
      }
      return Promise.resolve(
        makeQuota({
          tiers: [
            { name: "agy_gemini_five_hour", utilization: 10, resetsAt: null },
          ],
        }),
      );
    });

    const client = newClient();
    client.setQueryData(
      ["agy_oauth", "quota", "b"],
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 50, resetsAt: null },
        ],
      }),
    );
    client.setQueryData(
      ["agy_oauth", "quota", "c"],
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 60, resetsAt: null },
        ],
      }),
    );

    function Observers() {
      useQuery(agyAuthStatusQuery);
      const b = useAgyAccountQuota("b");
      const c = useAgyAccountQuota("c");
      return (
        <span>
          {b.data?.tiers[0]?.utilization ?? "none"}/
          {c.data?.tiers[0]?.utilization ?? "none"}
        </span>
      );
    }

    render(<Observers />, { wrapper: wrapperFor(client) });
    expect(await screen.findByText("50/60")).toBeInTheDocument();
    await waitFor(() => expect(mocks.authGetStatus).toHaveBeenCalledTimes(1));
    mocks.authGetStatus.mockClear();

    let focusOneA!: Promise<void>;
    let focusOneB!: Promise<void>;
    act(() => {
      focusOneA = syncAgyLoginOnWindowFocus(client);
      focusOneB = syncAgyLoginOnWindowFocus(client);
    });

    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("b", false),
    );
    expect(mocks.authGetStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(1);

    // 首次聚焦的 b 额度查询仍在挂起期间，再次聚焦（外部已切到 c）不能被吞掉
    await act(async () => {
      await syncAgyLoginOnWindowFocus(client);
    });

    expect(mocks.authGetStatus).toHaveBeenCalledTimes(2);
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(2);
    expect(mocks.getAgyAccountQuota).toHaveBeenLastCalledWith("c", false);
    expect(await screen.findByText("50/10")).toBeInTheDocument();

    await act(async () => {
      resolveQuotaB(
        makeQuota({
          tiers: [
            { name: "agy_gemini_five_hour", utilization: 25, resetsAt: null },
          ],
        }),
      );
      await Promise.all([focusOneA, focusOneB]);
    });
    expect(await screen.findByText("25/10")).toBeInTheDocument();
  });

  // 以下三条是上游 d1ccdfc4 的用例（当前号 not_found 重试、force 参数、卡片自己订阅回焦）
  it("shows failed state with retry button for current account not_found and recovers with force refresh", async () => {
    mocks.getSettings.mockResolvedValue({});
    let resolveRetry!: (quota: SubscriptionQuota) => void;
    mocks.getAgyAccountQuota
      .mockResolvedValueOnce(NOT_FOUND_QUOTA)
      .mockImplementationOnce(
        () =>
          new Promise<SubscriptionQuota>((resolve) => {
            resolveRetry = resolve;
          }),
      );

    render(<AgyAccountQuota accountId="a" login="a@example.com" isCurrent />, {
      wrapper: wrapperFor(newClient()),
    });

    expect(
      await screen.findByText(zh.authCenter.agy.quotaNotFound),
    ).toBeInTheDocument();
    expect(screen.getByText(zh.quota.failed)).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false);

    const button = refreshButton("a@example.com");
    expect(button).toHaveAttribute("aria-disabled", "false");

    fireEvent.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-busy", "true"));
    expect(screen.getByText(zh.authCenter.quota.loading)).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenNthCalledWith(2, "a", true);

    resolveRetry(
      makeQuota({
        tiers: [
          { name: "agy_gemini_five_hour", utilization: 25, resetsAt: null },
        ],
      }),
    );
    expect(await screen.findByText(/剩余 75%/)).toBeInTheDocument();
  });

  it("passes force=false on automatic queries and force=true only on manual refetch", async () => {
    mocks.getSettings.mockResolvedValue({});
    mocks.getAgyAccountQuota.mockResolvedValue(makeQuota());

    let latestRefetch!: () => Promise<unknown>;
    function Observer() {
      const q = useAgyAccountQuota("a");
      latestRefetch = q.refetch;
      return <span>{q.data?.success ? "ok" : "idle"}</span>;
    }

    const client = newClient();
    render(<Observer />, { wrapper: wrapperFor(client) });

    expect(await screen.findByText("ok")).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenNthCalledWith(1, "a", false);

    await act(async () => {
      await latestRefetch();
    });
    expect(mocks.getAgyAccountQuota).toHaveBeenNthCalledWith(2, "a", true);

    await act(async () => {
      await client.invalidateQueries({ queryKey: ["agy_oauth", "quota", "a"] });
    });
    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(3),
    );
    expect(mocks.getAgyAccountQuota).toHaveBeenNthCalledWith(3, "a", false);
  });

  it("syncs AgyAccountQuotaFooter auth status and quota on window focus", async () => {
    mocks.getSettings.mockResolvedValue({});
    mocks.authGetStatus
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "a",
        accounts: [],
      })
      .mockResolvedValueOnce({
        provider: "agy_oauth",
        authenticated: true,
        default_account_id: "b",
        accounts: [],
      });
    mocks.getAgyAccountQuota
      .mockResolvedValueOnce(NOT_FOUND_QUOTA)
      .mockResolvedValueOnce(
        makeQuota({
          tiers: [
            { name: "agy_gemini_five_hour", utilization: 20, resetsAt: null },
          ],
        }),
      );

    const client = newClient();
    render(<AgyAccountQuotaFooter accountId="b" isCurrent />, {
      wrapper: wrapperFor(client),
    });

    await waitFor(() =>
      expect(mocks.authGetStatus).toHaveBeenCalledWith("agy_oauth"),
    );
    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("b", false),
    );
    expect(screen.queryByText("剩余 80%")).not.toBeInTheDocument();

    act(() => {
      window.dispatchEvent(new Event("focus"));
    });

    expect(await screen.findByText("剩余 80%")).toBeInTheDocument();
    expect(mocks.authGetStatus).toHaveBeenCalledTimes(2);
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(2);
    expect(mocks.getAgyAccountQuota).toHaveBeenLastCalledWith("b", false);
  });

  // 当前号 not_found 显示重试（上游 d1ccdfc4）；网关在用且没有快照时重试也查不到，仍隐藏整列。
  it("hides current account quota column instead of showing not_found retry when Enterprise Gateway is in use without a snapshot", async () => {
    mocks.getSettings.mockResolvedValue({});
    mocks.getAgyAccountQuota.mockResolvedValue({
      ...NOT_FOUND_QUOTA,
      gatewayInUse: true,
    });

    const { container } = render(
      <AgyAccountQuota accountId="a" login="a@example.com" isCurrent />,
      { wrapper: wrapperFor(newClient()) },
    );

    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false),
    );
    await waitFor(() => expect(container).toBeEmptyDOMElement());
    expect(
      screen.queryByRole("button", { name: "刷新 a@example.com 的额度" }),
    ).not.toBeInTheDocument();
  });

  it("still shows stored snapshot when Enterprise Gateway is in use", async () => {
    mocks.getSettings.mockResolvedValue({});
    mocks.getAgyAccountQuota.mockResolvedValue({
      ...makeQuota(),
      gatewayInUse: true,
    });

    render(<AgyAccountQuota accountId="a" login="a@example.com" isCurrent />, {
      wrapper: wrapperFor(newClient()),
    });

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
  });
});
