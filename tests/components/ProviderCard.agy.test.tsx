import { QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ProviderCard } from "@/components/providers/ProviderCard";
import type { ManagedAuthStatus } from "@/lib/api";
import { agyAuthStatusQuery, subscriptionKeys } from "@/lib/query/subscription";
import type { Provider } from "@/types";
import { createTestQueryClient } from "../utils/testQueryClient";

vi.mock("@/components/providers/ProviderActions", () => ({
  ProviderActions: () => null,
}));
vi.mock("@/components/ProviderIcon", () => ({ ProviderIcon: () => null }));
vi.mock("@/components/UsageFooter", () => ({ default: () => null }));
vi.mock("@/components/SubscriptionQuotaFooter", () => ({
  default: ({ appId }: { appId: string }) => (
    <span data-testid="subscription-quota">{appId}</span>
  ),
}));
vi.mock("@/components/CopilotQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/CodexOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/XaiOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/AgyAccountQuotaFooter", () => ({
  default: ({ accountId }: { accountId: string }) => (
    <span data-testid="agy-account-quota">{accountId}</span>
  ),
}));
// Web 由服务端告诉前端能不能切号（只有 macOS 钥匙串），不看浏览器平台
const platform = vi.hoisted(() => ({ mac: true }));
vi.mock("@/components/providers/forms/AgyOAuthSection", () => ({
  useAgyAccountSupported: () => platform.mac,
}));
vi.mock("@/lib/query/failover", () => ({
  useProviderHealth: () => ({ data: undefined }),
}));
vi.mock("@/lib/query/queries", () => ({
  useUsageQuery: () => ({ data: undefined }),
}));

function renderCard(
  provider: Provider,
  appId: "agy" | "gemini" = "agy",
  cachedAgyAuthStatus?: ManagedAuthStatus,
  cachedPlanName?: string,
) {
  const queryClient = createTestQueryClient();
  if (cachedAgyAuthStatus) {
    // 禁用的 React Query observer 仍会拿到同键的已有缓存
    queryClient.setQueryDefaults(agyAuthStatusQuery.queryKey, {
      staleTime: Infinity,
    });
    queryClient.setQueryData(agyAuthStatusQuery.queryKey, cachedAgyAuthStatus);
  }
  if (cachedPlanName) {
    const accountId = provider.meta?.authBinding?.accountId;
    queryClient.setQueryData(
      accountId
        ? ["agy_oauth", "quota", accountId]
        : subscriptionKeys.quota(appId),
      { success: true, planName: cachedPlanName },
    );
  }
  return render(
    <QueryClientProvider client={queryClient}>
      <ProviderCard
        provider={provider}
        appId={appId}
        isCurrent={false}
        presentation={{ chips: [], buttons: [] }}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onConfigureUsage={vi.fn()}
        onOpenWebsite={vi.fn()}
        onDuplicate={vi.fn()}
      />
    </QueryClientProvider>,
  );
}

const relay: Provider = {
  id: "relay",
  name: "Relay",
  settingsConfig: {
    env: {
      GEMINI_API_KEY: "k",
      GOOGLE_GEMINI_BASE_URL: "https://relay.example.com",
    },
    config: { model: { name: "Gemini 3.1 Pro (High)" } },
  },
};

describe("ProviderCard Antigravity subtitle", () => {
  it("shows the endpoint on key cards like Claude Code / Codex, not the gateway models", () => {
    renderCard({
      ...relay,
      settingsConfig: {
        ...relay.settingsConfig,
        gateway: {
          models: ["gemini-3.6-pro", "gemini-3.8-flash"],
          defaultModel: "gemini-3.8-flash",
        },
      },
    });
    expect(screen.getByText("https://relay.example.com")).toBeInTheDocument();
    expect(screen.queryByText("gemini-3.8-flash +1")).not.toBeInTheDocument();
    expect(screen.queryByText("Gemini 3.1 Pro (High)")).not.toBeInTheDocument();
  });

  it("does not show the legacy display-name model", () => {
    renderCard({
      ...relay,
      settingsConfig: { env: { GEMINI_MODEL: "Gemini 3.8 Flash (Low)" } },
    });
    expect(
      screen.queryByText("Gemini 3.8 Flash (Low)"),
    ).not.toBeInTheDocument();
  });

  it("keeps showing the endpoint for Gemini CLI cards", () => {
    renderCard(relay, "gemini");
    expect(screen.queryByText("Gemini 3.1 Pro (High)")).not.toBeInTheDocument();
  });
});

describe("ProviderCard Antigravity official quota", () => {
  const official: Provider = {
    id: "official",
    name: "Antigravity",
    category: "official",
    settingsConfig: { config: {} },
    meta: {
      usage_script: {
        enabled: true,
        language: "javascript",
        code: "",
        templateType: "official_subscription",
      },
    },
  };

  // agy 规格 officialSubscription 同上游为 true（D4a）：没配置过用量查询时默认显示额度，
  // 在「配置用量查询」里关掉后不显示
  it("shows the signed-in quota on the official card", () => {
    renderCard(official);
    expect(screen.getByTestId("subscription-quota")).toHaveTextContent("agy");
  });

  it("shows the quota by default when usage was never configured", () => {
    renderCard({ ...official, meta: {} });
    expect(screen.getByTestId("subscription-quota")).toHaveTextContent("agy");
  });

  it("hides the quota when the usage query is turned off", () => {
    renderCard({
      ...official,
      meta: {
        usage_script: { ...official.meta!.usage_script!, enabled: false },
      },
    });
    expect(screen.queryByTestId("subscription-quota")).not.toBeInTheDocument();
    expect(screen.queryByTestId("agy-account-quota")).not.toBeInTheDocument();
  });

  const bound: Provider = {
    ...official,
    meta: {
      ...official.meta,
      authBinding: {
        source: "managed_account",
        authProvider: "agy_oauth",
        accountId: "sub-b",
      },
    },
  };

  it("shows the bound account's quota, not agy's current sign-in", () => {
    platform.mac = true;
    renderCard(bound);
    expect(screen.getByTestId("agy-account-quota")).toHaveTextContent("sub-b");
    expect(screen.queryByTestId("subscription-quota")).not.toBeInTheDocument();
  });

  it("ignores the binding where accounts cannot be switched", () => {
    platform.mac = false;
    renderCard(bound);
    expect(screen.getByTestId("subscription-quota")).toHaveTextContent("agy");
    expect(screen.queryByTestId("agy-account-quota")).not.toBeInTheDocument();
    platform.mac = true;
  });
});

// 上游 72dccf7e0：查到账号后备注不能被邮箱盖掉
describe("ProviderCard Antigravity official notes", () => {
  const account = (id: string, login: string, isDefault: boolean) => ({
    id,
    provider: "agy_oauth" as const,
    login,
    avatar_url: null,
    authenticated_at: 1,
    is_default: isDefault,
    github_domain: "",
    requires_reauth: false,
  });
  const cachedAgyAuthStatus: ManagedAuthStatus = {
    provider: "agy_oauth",
    authenticated: true,
    default_account_id: "agy-active",
    accounts: [
      account("agy-active", "alice@example.com", true),
      account("agy-other", "bob@example.com", false),
    ],
  };
  const official: Provider = {
    id: "agy-official",
    name: "Antigravity",
    category: "official",
    settingsConfig: { config: {} },
  };
  const boundMeta: Provider["meta"] = {
    authBinding: {
      source: "managed_account",
      authProvider: "agy_oauth",
      accountId: "agy-other",
    },
  };

  it("preserves manual notes alongside the subscription tier on bound official cards", () => {
    renderCard(
      { ...official, notes: "  Work account  ", meta: boundMeta },
      "agy",
      cachedAgyAuthStatus,
      "AI Pro",
    );
    const subtitle = screen.getByText("Work account");
    expect(subtitle).toHaveAttribute("title", "Work account");
    expect(subtitle).toHaveClass("truncate");
    expect(screen.getByText("· AI Pro")).toBeInTheDocument();
    expect(screen.queryByText("bob@example.com")).not.toBeInTheDocument();
  });

  it("preserves manual notes alongside the subscription tier on unbound official cards", () => {
    renderCard(
      { ...official, notes: "Personal account" },
      "agy",
      cachedAgyAuthStatus,
      "AI Ultra",
    );
    expect(screen.getByText("Personal account")).toHaveAttribute(
      "title",
      "Personal account",
    );
    expect(screen.getByText("· AI Ultra")).toBeInTheDocument();
    expect(screen.queryByText("alice@example.com")).not.toBeInTheDocument();
  });

  it("falls back to the account email when manual notes are whitespace only", () => {
    renderCard(
      { ...official, notes: "   ", meta: boundMeta },
      "agy",
      cachedAgyAuthStatus,
    );
    expect(screen.getByText("bob@example.com")).toHaveAttribute(
      "title",
      "bob@example.com",
    );
  });
});
