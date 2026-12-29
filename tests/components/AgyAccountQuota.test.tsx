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
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createInstance } from "i18next";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { AgyAccountQuota } from "@/components/settings/auth/AccountQuota";
import AgyAccountQuotaFooter from "@/components/AgyAccountQuotaFooter";
import SubscriptionQuotaFooter from "@/components/SubscriptionQuotaFooter";
import { RefreshAllQuotaButton } from "@/components/settings/auth/RefreshAllQuotaButton";
import {
  agyAuthStatusQuery,
  invalidateAgyLoginCaches,
  syncAgyLoginOnWindowFocus,
  useAgyAccountQuota,
  useSubscriptionQuota,
} from "@/lib/query/subscription";
import {
  AGY_CLI_MISSING,
  type AgyAccountQuota as AgyAccountQuotaResult,
  type SubscriptionQuota,
} from "@/types/subscription";
import zh from "@/i18n/locales/zh.json";

// 上游 b825b1b9 的 AgyAccountQuota 用例改写。D4 时 Web 没有「只手动查询」开关，
// 只收了自动模式的几条；D5 迁入 9d464634 后，文件末尾补上上游 manual-idle 的几条。

const mocks = vi.hoisted(() => ({
  getQuota: vi.fn(),
  getAgyAccountQuota: vi.fn(),
  getAgyAccountLastQuota: vi.fn(),
  getSettings: vi.fn(),
  authGetStatus: vi.fn(),
  toastError: vi.fn(),
  toastInfo: vi.fn(),
}));

vi.mock("sonner", () => ({
  toast: { error: mocks.toastError, info: mocks.toastInfo },
}));

vi.mock("@/lib/api/subscription", () => ({
  subscriptionApi: {
    getQuota: mocks.getQuota,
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

/** agy 现在登着 `accountId` 的登录状态 */
const signedInAs = (accountId: string) => ({
  provider: "agy_oauth" as const,
  authenticated: true,
  default_account_id: accountId,
  accounts: [],
});

const fiveHourQuota = (utilization: number, queriedAt?: number) =>
  makeQuota({
    tiers: [{ name: "agy_gemini_five_hour", utilization, resetsAt: null }],
    ...(queriedAt === undefined ? {} : { queriedAt }),
  });

const failedQuota = (error: string) =>
  makeQuota({ success: false, tiers: [], error, queriedAt: null });

/** 下一次 agy 额度查询先挂起，由用例决定什么时候返回或失败 */
function holdNextQuota() {
  let resolve!: (quota: AgyAccountQuotaResult) => void;
  let reject!: (error: Error) => void;
  mocks.getAgyAccountQuota.mockImplementationOnce(
    () =>
      new Promise<AgyAccountQuotaResult>((onResolve, onReject) => {
        resolve = onResolve;
        reject = onReject;
      }),
  );
  return {
    resolve: (quota: AgyAccountQuotaResult) => resolve(quota),
    reject: (error: Error) => reject(error),
  };
}

function renderCurrentAccount(client = newClient()) {
  return render(
    <AgyAccountQuota accountId="a" login="a@example.com" isCurrent />,
    { wrapper: wrapperFor(client) },
  );
}

const LAST_QUOTA_A = ["agy_oauth", "last_quota", "a"];

describe("AgyAccountQuota", () => {
  beforeEach(() => {
    mocks.getQuota.mockReset();
    mocks.getAgyAccountQuota.mockReset();
    mocks.getAgyAccountLastQuota.mockReset();
    mocks.getAgyAccountLastQuota.mockResolvedValue(null);
    mocks.getSettings.mockReset();
    mocks.getSettings.mockResolvedValue({});
    mocks.authGetStatus.mockReset();
    mocks.toastError.mockReset();
    mocks.toastInfo.mockReset();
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
    mocks.getAgyAccountLastQuota
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(snapshot);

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

  it("falls back to manual-idle when the current account has no stored local snapshot in manual-only mode", async () => {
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
    expect(mocks.getAgyAccountLastQuota).toHaveBeenCalledWith("a");
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();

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
    expect(mocks.toastError).not.toHaveBeenCalled();
  });

  it("switches cleanly from a manually queried current row to the local snapshot row when another account becomes current", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    const snapshot = makeQuota({
      tiers: [
        { name: "agy_gemini_five_hour", utilization: 15, resetsAt: null },
      ],
    });
    mocks.getAgyAccountQuota.mockResolvedValue(snapshot);
    mocks.getAgyAccountLastQuota
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(snapshot);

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

  it("asks to install the CLI when agy is missing, in the column and in the refresh toast", async () => {
    const missing = { ...NOT_FOUND_QUOTA, credentialMessage: AGY_CLI_MISSING };
    mocks.getSettings.mockResolvedValue({});
    mocks.getAgyAccountQuota.mockResolvedValue(missing);

    // 从没查到过：额度列直接写原因
    const { unmount } = render(
      <AgyAccountQuota accountId="a" login="a@example.com" isCurrent />,
      { wrapper: wrapperFor(newClient()) },
    );
    expect(
      await screen.findByText(zh.authCenter.agy.quotaCliMissing),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(zh.authCenter.agy.quotaNotFound),
    ).not.toBeInTheDocument();
    unmount();

    // 有上次的结果：保留旧数字，点刷新时弹出原因
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    render(<AgyAccountQuota accountId="a" login="a@example.com" isCurrent />, {
      wrapper: wrapperFor(newClient()),
    });
    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    fireEvent.click(refreshButton("a@example.com"));
    await waitFor(() =>
      expect(mocks.toastError).toHaveBeenCalledWith(zh.quota.failed, {
        description: zh.authCenter.agy.quotaCliMissing,
      }),
    );
    expect(screen.getByText("剩余 70%")).toBeInTheDocument();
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

  // 以下几条来自上游 d53cba106：当前号也回显磁盘上的 last_quota 快照
  it("shows the stored snapshot with a clickable refresh button for the current account in manual-only mode without calling agy", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    const held = holdNextQuota();
    const client = newClient();
    renderCurrentAccount(client);

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    expect(screen.getByText("2 小时前")).toBeInTheDocument();
    expect(screen.queryByText(zh.quota.manualIdle)).not.toBeInTheDocument();
    expect(mocks.getAgyAccountLastQuota).toHaveBeenCalledWith("a");
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
    const button = refreshButton("a@example.com");
    expect(button).toHaveAttribute("aria-disabled", "false");

    // 手动刷新期间保留旧快照并转圈，不闪回「正在查询额度…」
    fireEvent.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-busy", "true"));
    expect(screen.getByText("剩余 70%")).toBeInTheDocument();
    expect(
      screen.queryByText(zh.authCenter.quota.loading),
    ).not.toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", true);

    const fresh = fiveHourQuota(10, Date.now());
    held.resolve(fresh);
    expect(await screen.findByText("剩余 90%")).toBeInTheDocument();
    expect(client.getQueryData(LAST_QUOTA_A)).toEqual(fresh);
    expect(mocks.toastError).not.toHaveBeenCalled();
  });

  it("shows the stored snapshot as a placeholder while auto-refreshing the current account", async () => {
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    const held = holdNextQuota();
    const client = newClient();
    renderCurrentAccount(client);

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    await waitFor(() =>
      expect(refreshButton("a@example.com")).toHaveAttribute(
        "aria-busy",
        "true",
      ),
    );
    expect(
      screen.queryByText(zh.authCenter.quota.loading),
    ).not.toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false);

    const fresh = fiveHourQuota(20, Date.now());
    held.resolve({ ...fresh, gatewayInUse: false });
    expect(await screen.findByText("剩余 80%")).toBeInTheDocument();
    // 写回 last_quota 缓存时去掉 gatewayInUse，只留纯额度快照
    expect(client.getQueryData(LAST_QUOTA_A)).toEqual(fresh);
    expect(mocks.toastError).not.toHaveBeenCalled();
  });

  it.each([
    ["not_found", () => Promise.resolve(NOT_FOUND_QUOTA)],
    ["a timeout", () => Promise.reject(new Error("timed out"))],
  ])(
    "keeps the stored snapshot without a toast when an automatic refresh ends in %s",
    async (_name, outcome) => {
      mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
      mocks.getAgyAccountQuota.mockImplementation(outcome);
      renderCurrentAccount();

      await waitFor(() =>
        expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false),
      );
      expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
      await waitFor(() =>
        expect(refreshButton("a@example.com")).toHaveAttribute(
          "aria-busy",
          "false",
        ),
      );
      expect(screen.getByText("2 小时前")).toBeInTheDocument();
      expect(screen.queryByText(zh.quota.failed)).not.toBeInTheDocument();
      expect(mocks.toastError).not.toHaveBeenCalled();
    },
  );

  it("keeps the stored snapshot and toasts the reason when a manual refresh fails, times out, or returns not_found", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    mocks.getAgyAccountQuota
      .mockRejectedValueOnce(new Error("Antigravity quota query timed out"))
      .mockResolvedValueOnce(NOT_FOUND_QUOTA)
      .mockResolvedValueOnce({
        ...failedQuota("Sign in with Antigravity before checking quota."),
        credentialStatus: "expired",
      });
    renderCurrentAccount();
    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();

    for (const description of [
      "Antigravity quota query timed out",
      zh.authCenter.agy.quotaNotFound,
      zh.quota.reason.loginExpired,
    ]) {
      mocks.toastError.mockClear();
      fireEvent.click(refreshButton("a@example.com"));
      await waitFor(() =>
        expect(mocks.toastError).toHaveBeenCalledWith(zh.quota.failed, {
          description,
        }),
      );
      expect(screen.getByText("剩余 70%")).toBeInTheDocument();
      expect(screen.getByText("2 小时前")).toBeInTheDocument();
      expect(screen.queryByText(zh.quota.failed)).not.toBeInTheDocument();
    }
  });

  it("syncs a successful live refresh into the last_quota cache so later failures keep the latest bars", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    const fresh = fiveHourQuota(15, Date.now() - 3 * 60 * 1000);
    mocks.getAgyAccountQuota
      .mockResolvedValueOnce(fresh)
      .mockResolvedValueOnce(failedQuota("agy exited unexpectedly"))
      .mockRejectedValueOnce(new Error("Antigravity quota query timed out"));
    const client = newClient();
    renderCurrentAccount(client);

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    fireEvent.click(refreshButton("a@example.com"));
    expect(await screen.findByText("剩余 85%")).toBeInTheDocument();
    expect(client.getQueryData(LAST_QUOTA_A)).toEqual(fresh);

    for (const description of [
      "agy exited unexpectedly",
      "Antigravity quota query timed out",
    ]) {
      mocks.toastError.mockClear();
      fireEvent.click(refreshButton("a@example.com"));
      await waitFor(() =>
        expect(mocks.toastError).toHaveBeenCalledWith(zh.quota.failed, {
          description,
        }),
      );
      expect(screen.getByText("剩余 85%")).toBeInTheDocument();
      expect(screen.getByText("3 分钟前")).toBeInTheDocument();
    }
  });

  it("does not toast when the current account row unmounts before a manual refresh fails", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    const held = holdNextQuota();
    const { unmount } = renderCurrentAccount();

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    fireEvent.click(refreshButton("a@example.com"));
    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", true),
    );
    unmount();
    await act(async () => {
      held.reject(new Error("late failure"));
      await Promise.resolve();
    });
    expect(mocks.toastError).not.toHaveBeenCalled();
  });

  it("does not let an older in-flight last_quota read overwrite the synced snapshot", async () => {
    let resolveLastQuota!: (quota: SubscriptionQuota | null) => void;
    mocks.getAgyAccountLastQuota.mockImplementation(
      () =>
        new Promise<SubscriptionQuota | null>((resolve) => {
          resolveLastQuota = resolve;
        }),
    );
    const fresh = fiveHourQuota(10, Date.now());
    mocks.getAgyAccountQuota.mockResolvedValue(fresh);
    const client = newClient();
    renderCurrentAccount(client);

    expect(await screen.findByText("剩余 90%")).toBeInTheDocument();
    await act(async () => {
      resolveLastQuota(makeQuota());
      await Promise.resolve();
    });
    expect(client.getQueryData(LAST_QUOTA_A)).toEqual(fresh);
    expect(screen.getByText("剩余 90%")).toBeInTheDocument();
  });

  it("does not repopulate the last_quota cache after an in-flight live query is cancelled", async () => {
    const held = holdNextQuota();
    const client = newClient();
    renderHook(() => useAgyAccountQuota("a"), { wrapper: wrapperFor(client) });

    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false),
    );
    await act(async () => {
      await client.cancelQueries({ queryKey: ["agy_oauth", "quota", "a"] });
      held.resolve(makeQuota());
      await Promise.resolve();
    });
    expect(client.getQueryData(LAST_QUOTA_A)).toBeUndefined();
  });

  it("ignores unsuccessful stored snapshots for the current account", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(
      failedQuota("stale failure"),
    );
    renderCurrentAccount();

    expect(await screen.findByText(zh.quota.manualIdle)).toBeInTheDocument();
    expect(screen.queryByText("stale failure")).not.toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
  });

  it("does not toast a stale not_found or error when a manual refresh is cancelled mid-flight", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    const client = newClient();
    renderCurrentAccount(client);
    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    const button = refreshButton("a@example.com");

    const failOnce = async () => {
      mocks.toastError.mockClear();
      fireEvent.click(button);
      await waitFor(() => expect(mocks.toastError).toHaveBeenCalledTimes(1));
      mocks.toastError.mockClear();
    };
    const cancelMidFlight = async (options?: { revert: boolean }) => {
      const held = holdNextQuota();
      const calls = mocks.getAgyAccountQuota.mock.calls.length;
      fireEvent.click(button);
      await waitFor(() =>
        expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(calls + 1),
      );
      await act(async () => {
        await client.cancelQueries(
          { queryKey: ["agy_oauth", "quota", "a"] },
          options,
        );
        held.resolve(makeQuota());
        await Promise.resolve();
      });
      await waitFor(() => expect(button).toHaveAttribute("aria-busy", "false"));
      expect(mocks.toastError).not.toHaveBeenCalled();
    };

    // 缓存里留着 not_found / 上次的报错时取消，都不把旧失败当成这次的结果
    mocks.getAgyAccountQuota.mockResolvedValueOnce(NOT_FOUND_QUOTA);
    await failOnce();
    await cancelMidFlight();
    mocks.getAgyAccountQuota.mockRejectedValueOnce(
      new Error("previous timeout"),
    );
    await failOnce();
    await cancelMidFlight();
    // 不回滚的取消会以 CancelledError 结束，同样不提示
    await cancelMidFlight({ revert: false });
  });

  it("prefers a newer disk snapshot over an older cached live quota", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(
      fiveHourQuota(60, Date.now() - 2 * 60 * 1000),
    );
    const client = newClient();
    // 本页先缓存过旧的实时额度，之后托盘或没绑号的卡片又查到了更新的
    client.setQueryData(
      ["agy_oauth", "quota", "a"],
      fiveHourQuota(30, Date.now() - 30 * 60 * 1000),
    );
    renderCurrentAccount(client);

    expect(await screen.findByText("剩余 40%")).toBeInTheDocument();
    expect(screen.getByText("2 分钟前")).toBeInTheDocument();
    expect(screen.queryByText("剩余 70%")).not.toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
  });

  it("does not let an older or empty live response overwrite a newer cached snapshot", async () => {
    const newer = fiveHourQuota(40, Date.now() - 2 * 60 * 1000);
    mocks.getAgyAccountQuota
      .mockResolvedValueOnce(fiveHourQuota(10, Date.now() - 20 * 60 * 1000))
      .mockResolvedValueOnce(makeQuota({ tiers: [], queriedAt: Date.now() }));
    const client = newClient();
    client.setQueryData(LAST_QUOTA_A, newer);
    const { result } = renderHook(() => useAgyAccountQuota("a"), {
      wrapper: wrapperFor(client),
    });

    await waitFor(() => expect(result.current.data?.success).toBe(true));
    expect(client.getQueryData(LAST_QUOTA_A)).toEqual(newer);
    await act(async () => {
      await result.current.refetch();
    });
    expect(client.getQueryData(LAST_QUOTA_A)).toEqual(newer);
  });

  it("toasts within the keep-last-good window even without a stored snapshot, but not when the error is shown inline", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountQuota
      .mockRejectedValueOnce(new Error("Antigravity quota query timed out"))
      .mockResolvedValueOnce(failedQuota("API error (HTTP 500)"))
      .mockResolvedValueOnce(failedQuota("agy exited unexpectedly"));
    const client = newClient();
    client.setQueryData(["agy_oauth", "quota", "a"], fiveHourQuota(25));
    renderCurrentAccount(client);
    expect(await screen.findByText("剩余 75%")).toBeInTheDocument();

    // 超时、瞬时 5xx：额度列还显示旧结果，要弹提示
    for (const description of [
      "Antigravity quota query timed out",
      "API error (HTTP 500)",
    ]) {
      mocks.toastError.mockClear();
      fireEvent.click(refreshButton("a@example.com"));
      await waitFor(() =>
        expect(mocks.toastError).toHaveBeenCalledWith(zh.quota.failed, {
          description,
        }),
      );
      expect(screen.getByText("剩余 75%")).toBeInTheDocument();
      expect(screen.queryByText(zh.quota.failed)).not.toBeInTheDocument();
    }

    // 确定性失败：额度列自己报错，不再弹
    mocks.toastError.mockClear();
    fireEvent.click(refreshButton("a@example.com"));
    expect(
      await screen.findByText("agy exited unexpectedly"),
    ).toBeInTheDocument();
    expect(mocks.toastError).not.toHaveBeenCalled();
  });

  // 上游 21adc0b5c：网关在用时只读回快照，要说明原因
  it("explains why a manual refresh only returns the snapshot when a gateway is in use", async () => {
    mocks.getSettings.mockResolvedValue({ officialQuotaManualOnly: true });
    mocks.getAgyAccountLastQuota.mockResolvedValue(makeQuota());
    mocks.getAgyAccountQuota.mockResolvedValue({
      ...makeQuota(),
      gatewayInUse: true,
    });
    renderCurrentAccount();

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    fireEvent.click(refreshButton("a@example.com"));
    await waitFor(() =>
      expect(mocks.toastInfo).toHaveBeenCalledWith(
        zh.authCenter.agy.quotaRefreshGatewayInUse,
        { duration: 5000 },
      ),
    );
    expect(mocks.toastError).not.toHaveBeenCalled();
    expect(screen.getByText("剩余 70%")).toBeInTheDocument();
  });

  it.each([
    ["a gateway is in use", "a", true, "quotaRefreshGatewayInUse"],
    ["another account is signed in", "b", false, "quotaRefreshNotCurrent"],
  ] as const)(
    "explains on the bound card why refreshing returns the snapshot when %s",
    async (_name, signedIn, gatewayInUse, hint) => {
      mocks.authGetStatus.mockResolvedValue(signedInAs(signedIn));
      mocks.getAgyAccountQuota.mockResolvedValue({
        ...makeQuota(),
        gatewayInUse,
      });
      const client = newClient();
      client.setQueryData(agyAuthStatusQuery.queryKey, signedInAs(signedIn));
      render(<AgyAccountQuotaFooter accountId="a" isCurrent />, {
        wrapper: wrapperFor(client),
      });

      expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      await waitFor(() =>
        expect(mocks.toastInfo).toHaveBeenCalledWith(zh.authCenter.agy[hint], {
          duration: 5000,
        }),
      );
      expect(mocks.toastInfo).toHaveBeenCalledTimes(1);
    },
  );

  // 以下几条来自上游 88e801658：手动刷新强制重查，复用窗口跟着卡片的刷新间隔走
  it("forces the manual unbound quota refresh even while the initial fetch is pending", async () => {
    mocks.getQuota
      .mockImplementationOnce(() => new Promise(() => {}))
      .mockResolvedValue(makeQuota());
    const client = newClient();
    const { result } = renderHook(() => useSubscriptionQuota("agy", true), {
      wrapper: wrapperFor(client),
    });
    await waitFor(() => expect(mocks.getQuota).toHaveBeenCalledWith("agy"));

    await act(async () => {
      await result.current.refetch();
    });
    expect(mocks.getQuota).toHaveBeenNthCalledWith(2, "agy", { force: true });

    await act(async () => {
      await client.invalidateQueries({
        queryKey: ["subscription", "quota", "agy"],
      });
    });
    expect(mocks.getQuota).toHaveBeenNthCalledWith(3, "agy");
  });

  it("refetches an old unbound snapshot even when the server returned it just now", async () => {
    mocks.getQuota.mockResolvedValue(makeQuota({ queriedAt: Date.now() }));
    const client = newClient();
    client.setQueryData(["subscription", "quota", "agy"], makeQuota());
    render(<SubscriptionQuotaFooter appId="agy" isCurrent />, {
      wrapper: wrapperFor(client),
    });
    await waitFor(() => expect(mocks.getQuota).toHaveBeenCalledWith("agy"));
  });

  it("passes the card interval as maxAgeSecs for the unbound card and force on manual refresh", async () => {
    mocks.getQuota.mockResolvedValue(makeQuota());
    render(
      <SubscriptionQuotaFooter appId="agy" isCurrent autoQueryInterval={1} />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    expect(mocks.getQuota).toHaveBeenNthCalledWith(1, "agy", {
      maxAgeSecs: 60,
    });
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mocks.getQuota).toHaveBeenCalledTimes(2));
    expect(mocks.getQuota).toHaveBeenNthCalledWith(2, "agy", { force: true });
  });

  it("passes the card interval as maxAgeSecs for the bound card and force on manual refresh", async () => {
    mocks.authGetStatus.mockResolvedValue(signedInAs("a"));
    mocks.getAgyAccountQuota.mockResolvedValue(makeQuota());
    render(
      <AgyAccountQuotaFooter accountId="a" isCurrent autoQueryInterval={1} />,
      { wrapper: wrapperFor(newClient()) },
    );

    expect(await screen.findByText("剩余 70%")).toBeInTheDocument();
    expect(mocks.getAgyAccountQuota).toHaveBeenNthCalledWith(1, "a", false, 60);
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledTimes(2),
    );
    expect(mocks.getAgyAccountQuota).toHaveBeenNthCalledWith(2, "a", true);
  });

  it("shrinks staleTime for a live-cached bound snapshot when the card interval is shorter", async () => {
    mocks.authGetStatus.mockResolvedValue(signedInAs("a"));
    mocks.getAgyAccountQuota.mockResolvedValue(
      makeQuota({ queriedAt: Date.now() }),
    );
    const client = newClient();
    client.setQueryData(agyAuthStatusQuery.queryKey, signedInAs("a"));
    client.setQueryData(
      ["agy_oauth", "quota", "a"],
      makeQuota({ queriedAt: Date.now() - 3 * 60 * 1000 }),
    );
    render(
      <AgyAccountQuotaFooter accountId="a" isCurrent autoQueryInterval={1} />,
      { wrapper: wrapperFor(client) },
    );
    await waitFor(() =>
      expect(mocks.getAgyAccountQuota).toHaveBeenCalledWith("a", false, 60),
    );
  });

  it("does not refetch historical snapshots of non-current or gateway-in-use accounts on mount", async () => {
    mocks.authGetStatus.mockResolvedValue(signedInAs("a"));
    const client = newClient();
    client.setQueryData(agyAuthStatusQuery.queryKey, signedInAs("a"));
    client.setQueryData(["agy_oauth", "quota", "a"], {
      ...makeQuota(),
      gatewayInUse: true,
    });
    client.setQueryData(
      ["agy_oauth", "quota", "b"],
      makeQuota({ queriedAt: Date.now() - 2 * 60 * 1000 }),
    );
    render(
      <>
        <AgyAccountQuotaFooter accountId="a" isCurrent />
        <AgyAccountQuotaFooter
          accountId="b"
          isCurrent={false}
          autoQueryInterval={1}
        />
      </>,
      { wrapper: wrapperFor(client) },
    );
    expect(await screen.findAllByText("剩余 70%")).toHaveLength(2);
    // 等「自动查询额度」设置读到，确认放开后也不重查
    await waitFor(() => expect(mocks.getSettings).toHaveBeenCalled());
    await act(async () => {
      await Promise.resolve();
    });
    expect(mocks.getAgyAccountQuota).not.toHaveBeenCalled();
  });
});
