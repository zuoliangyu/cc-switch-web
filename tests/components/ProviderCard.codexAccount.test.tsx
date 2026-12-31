import { QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ProviderCard } from "@/components/providers/ProviderCard";
import type { AppId, ManagedAuthStatus } from "@/lib/api";
import type { Provider } from "@/types";
import { createTestQueryClient } from "../utils/testQueryClient";

// 上游 2abcaa6e（及其之前的 Codex 官方卡身份行）的用例，改成 Web 的写法：
// 授权中心状态经 mock 的 authApi 或预置缓存给出，不走 Tauri 的 msw 地址。
const authGetStatus = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    authApi: { ...actual.authApi, authGetStatus },
  };
});

vi.mock("@/components/providers/ProviderCardActions", () => ({
  ProviderCardActions: () => null,
}));
vi.mock("@/components/ProviderIcon", () => ({ ProviderIcon: () => null }));
vi.mock("@/components/UsageFooter", () => ({ default: () => null }));
vi.mock("@/components/SubscriptionQuotaFooter", () => ({
  default: () => null,
}));
vi.mock("@/components/CopilotQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/CodexOauthQuotaFooter", () => ({
  default: () => <div>codex-oauth-quota</div>,
}));
vi.mock("@/components/XaiOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/lib/query/failover", () => ({
  useProviderHealth: () => ({ data: undefined }),
}));
vi.mock("@/lib/query/queries", () => ({
  useUsageQuery: () => ({ data: undefined }),
}));

const managedProvider = (
  name: string,
  accountId = "account-long",
): Provider => ({
  id: "managed-official",
  name,
  category: "official",
  settingsConfig: { auth: {}, config: "" },
  meta: {
    providerType: "codex_oauth",
    authBinding: {
      source: "managed_account",
      authProvider: "codex_oauth",
      accountId,
    },
  },
});

const authStatus = (login: string): ManagedAuthStatus => ({
  provider: "codex_oauth",
  authenticated: true,
  default_account_id: "account-long",
  accounts: [
    {
      id: "account-long",
      provider: "codex_oauth",
      login,
      avatar_url: null,
      authenticated_at: 0,
      is_default: true,
      github_domain: "",
      reauth_required: false,
      requires_reauth: false,
    },
  ],
});

function renderCard(
  provider: Provider,
  options: {
    appId?: AppId;
    status?: ManagedAuthStatus;
    onEdit?: (provider: Provider) => void;
    planName?: string;
  } = {},
) {
  const queryClient = createTestQueryClient();
  if (options.planName) {
    queryClient.setQueryData(
      [
        "codex_oauth",
        "quota",
        provider.meta?.authBinding?.accountId ?? "default",
      ],
      { success: true, tiers: [], planName: options.planName },
    );
  }
  if (options.status) {
    queryClient.setQueryData(
      ["managed-auth-status", "codex_oauth"],
      options.status,
    );
  }

  return render(
    <QueryClientProvider client={queryClient}>
      <ProviderCard
        provider={provider}
        appId={options.appId ?? "codex"}
        isCurrent={false}
        presentation={{ chips: [], buttons: [] }}
        onEdit={options.onEdit ?? vi.fn()}
        onDelete={vi.fn()}
        onConfigureUsage={vi.fn()}
        onOpenWebsite={vi.fn()}
        onDuplicate={vi.fn()}
      />
    </QueryClientProvider>,
  );
}

describe("ProviderCard Codex account identity", () => {
  beforeEach(() => {
    authGetStatus.mockReset();
    authGetStatus.mockReturnValue(new Promise(() => {}));
  });

  const proxyProvider = (): Provider => ({
    ...managedProvider("Codex"),
    category: "third_party",
    websiteUrl: "https://openai.com/chatgpt/pricing",
    settingsConfig: {
      env: { ANTHROPIC_BASE_URL: "https://chatgpt.com/backend-api/codex" },
    },
  });

  it.each(["claude", "claude-desktop"] as const)(
    "shows the bound Codex account and plan instead of the website in %s",
    async (appId) => {
      authGetStatus.mockResolvedValue(authStatus("me@example.com"));
      renderCard(proxyProvider(), { appId, planName: "Plus" });

      expect(await screen.findByText("me@example.com")).toHaveClass("truncate");
      expect(screen.getByText("· Plus")).toBeInTheDocument();
      expect(
        screen.queryByText("https://openai.com/chatgpt/pricing"),
      ).not.toBeInTheDocument();
    },
  );

  it("shows the default Codex account when the proxy has no explicit binding", () => {
    const provider = proxyProvider();
    delete provider.meta!.authBinding;
    const status = authStatus("default@example.com");
    status.accounts.unshift({
      ...status.accounts[0],
      id: "another-account",
      login: "another@example.com",
      is_default: false,
    });
    renderCard(provider, { appId: "claude", status, planName: "Plus" });

    expect(screen.getByText("default@example.com")).toBeInTheDocument();
    expect(screen.getByText("· Plus")).toBeInTheDocument();
    expect(screen.queryByText("another@example.com")).not.toBeInTheDocument();
  });

  it("preserves manual notes on Codex proxy cards", () => {
    renderCard(
      { ...proxyProvider(), notes: "Work account" },
      {
        appId: "claude",
        status: authStatus("me@example.com"),
        planName: "Plus",
      },
    );

    expect(screen.getByText("Work account")).toBeInTheDocument();
    expect(screen.getByText("· Plus")).toBeInTheDocument();
    expect(screen.queryByText("me@example.com")).not.toBeInTheDocument();
  });

  it("does not replace a missing bound proxy account with the default account", () => {
    const provider = proxyProvider();
    provider.meta!.authBinding!.accountId = "deleted-account";
    renderCard(provider, {
      appId: "claude",
      status: authStatus("default@example.com"),
    });

    expect(screen.getByText("绑定的账号不可用")).toBeInTheDocument();
    expect(screen.queryByText("default@example.com")).not.toBeInTheDocument();
  });

  it("warns when the account status cannot be read", async () => {
    authGetStatus.mockRejectedValue(new Error("offline"));
    renderCard(proxyProvider(), { appId: "claude" });

    expect(await screen.findByText("无法读取账号信息")).toBeInTheDocument();
  });

  it("shows a loading line while the account status is pending", () => {
    renderCard(proxyProvider(), { appId: "claude" });

    expect(screen.getByText("正在加载账号…")).toBeInTheDocument();
  });

  it("puts the bound account's plan after the login once its quota is in", () => {
    renderCard(managedProvider("OpenAI Official"), {
      status: authStatus("me@example.com"),
      planName: "Pro 200",
    });

    expect(screen.getByText("me@example.com")).toBeInTheDocument();
    expect(screen.getByText("· Pro 200")).toBeInTheDocument();
  });

  it("leaves the plan out when the card does not query quota", () => {
    const provider = managedProvider("OpenAI Official");
    provider.meta = {
      ...provider.meta,
      usage_script: { enabled: false },
    } as Provider["meta"];
    renderCard(provider, {
      status: authStatus("me@example.com"),
      planName: "Pro 200",
    });

    expect(screen.queryByText("· Pro 200")).not.toBeInTheDocument();
  });

  it("flags a bound account that needs to sign in again", () => {
    const status = authStatus("me@example.com");
    status.accounts[0].reauth_required = true;
    renderCard(managedProvider("OpenAI Official"), { status });

    expect(screen.getByText("需要重新登录")).toBeInTheDocument();
  });

  it("shows unavailable state without offering in-card account selection for official cards", () => {
    const onEdit = vi.fn();
    const provider = managedProvider("OpenAI Official", "deleted-account");
    renderCard(provider, {
      status: authStatus("replacement@example.com"),
      onEdit,
    });

    expect(screen.getByText("绑定的账号不可用")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "选择账号" }),
    ).not.toBeInTheDocument();
    expect(onEdit).not.toHaveBeenCalled();
  });

  it("keeps a custom nickname and safely truncates a long account login", () => {
    const login =
      "a-very-long-personal-account-name-that-must-not-expand-the-card@example.com";
    renderCard(managedProvider("Work account"), {
      status: authStatus(login),
    });

    expect(
      screen.getByRole("heading", { level: 3, name: "Work account" }),
    ).toBeInTheDocument();
    expect(screen.getByTitle(login)).toHaveClass("truncate");
    expect(screen.getByTitle(login)).toHaveTextContent(login);
  });

  it("writes a generic label when the provider name already is the login", () => {
    const login = "user@example.com";
    renderCard(managedProvider(`OpenAI Official (${login})`), {
      status: authStatus(login),
    });

    expect(screen.getByText("OpenAI 账号")).toBeInTheDocument();
  });

  // #11023：同一邮箱的两个 workspace，卡名一样时只能靠副标题区分
  it("tells same-email accounts apart by workspace name", () => {
    const status = authStatus("user@example.com");
    status.accounts[0].workspace_name = "Acme";

    const { unmount } = renderCard(managedProvider("Work"), { status });
    expect(screen.getByText("user@example.com · Acme")).toBeInTheDocument();
    unmount();

    renderCard(managedProvider("user@example.com"), { status });
    expect(screen.getByText("Acme")).toHaveAttribute(
      "title",
      "user@example.com · Acme",
    );
  });

  it("keeps the provider name on the native card without follow-login copy", () => {
    renderCard({
      id: "codex-official",
      name: "OpenAI Official",
      category: "official",
      settingsConfig: { auth: {}, config: "" },
    });

    expect(
      screen.getByRole("heading", { name: "OpenAI Official" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("账号会随 Codex CLI 当前登录变化"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("codex-oauth-quota")).not.toBeInTheDocument();
    expect(authGetStatus).not.toHaveBeenCalled();
  });

  it("shows the managed account when it is bound to the fixed card", () => {
    const login = "fixed@example.com";
    renderCard(
      {
        ...managedProvider("OpenAI Official"),
        id: "codex-official",
      },
      { status: authStatus(login) },
    );

    expect(screen.getByText(login)).toBeInTheDocument();
    expect(
      screen.queryByText("账号会随 Codex CLI 当前登录变化"),
    ).not.toBeInTheDocument();
    expect(screen.getByText("codex-oauth-quota")).toBeInTheDocument();
  });

  it("shows a manual note instead of generated account guidance", () => {
    renderCard({
      id: "codex-official",
      name: "OpenAI Official",
      notes: "Primary work provider",
      category: "official",
      settingsConfig: { auth: {}, config: "" },
    });

    expect(screen.getByText("Primary work provider")).toBeInTheDocument();
    expect(
      screen.queryByText("账号会随 Codex CLI 当前登录变化"),
    ).not.toBeInTheDocument();
  });
});
