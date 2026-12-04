// 上游 fea70d7b 的 ProviderCard.xaiAccount 用例（Web 版：mock authApi，写法同 copilotAccount 用例）
import { QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ProviderCard } from "@/components/providers/ProviderCard";
import type { ManagedAuthStatus } from "@/lib/api";
import type { Provider } from "@/types";
import { createTestQueryClient } from "../utils/testQueryClient";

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
vi.mock("@/components/ProviderIcon", () => ({
  ProviderIcon: () => null,
}));
vi.mock("@/components/UsageFooter", () => ({ default: () => null }));
vi.mock("@/components/SubscriptionQuotaFooter", () => ({
  default: () => null,
}));
vi.mock("@/components/CopilotQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/CopilotCliQuotaFooter", () => ({
  default: () => null,
}));
vi.mock("@/components/CodexOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/XaiOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/lib/query/failover", () => ({
  useProviderHealth: () => ({ data: undefined }),
}));
vi.mock("@/lib/query/queries", () => ({
  useUsageQuery: () => ({ data: undefined }),
}));

const XAI_URL = "https://api.x.ai/v1";

const xaiProvider = (
  accountId: string | null,
  overrides: Partial<Provider> = {},
): Provider => ({
  id: "xai-x",
  name: "xAI-X",
  category: "custom",
  websiteUrl: XAI_URL,
  settingsConfig: {},
  meta: {
    providerType: "xai_oauth",
    ...(accountId
      ? {
          authBinding: {
            source: "managed_account",
            authProvider: "xai_oauth",
            accountId,
          },
        }
      : {}),
  },
  ...overrides,
});

const account = (
  id: string,
  login: string,
  requiresReauth = false,
): ManagedAuthStatus["accounts"][number] => ({
  id,
  provider: "xai_oauth",
  login,
  avatar_url: null,
  authenticated_at: 0,
  is_default: false,
  github_domain: "",
  reauth_required: requiresReauth,
  requires_reauth: requiresReauth,
});

const status = (
  accounts: ManagedAuthStatus["accounts"],
  defaultAccountId: string | null = null,
): ManagedAuthStatus => ({
  provider: "xai_oauth",
  authenticated: true,
  default_account_id: defaultAccountId,
  accounts,
});

function renderCard(provider: Provider) {
  return render(
    <QueryClientProvider client={createTestQueryClient()}>
      <ProviderCard
        provider={provider}
        appId="claude"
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

describe("ProviderCard xAI OAuth account subtitle", () => {
  beforeEach(() => {
    authGetStatus.mockReset();
  });

  it("shows the bound xAI account instead of the endpoint URL", async () => {
    authGetStatus.mockResolvedValue(
      status([account("acc-1", "grok@test.com")], "acc-1"),
    );
    renderCard(xaiProvider("acc-1"));
    expect(await screen.findByText("grok@test.com")).toBeInTheDocument();
    expect(screen.queryByText(XAI_URL)).not.toBeInTheDocument();
    expect(authGetStatus).toHaveBeenCalledWith("xai_oauth");
  });

  // 上游 f29d0804：留着旧 Copilot 模板的 xAI 卡，Copilot 那边读不到账号时回落 xAI 账号
  it("falls back to the xAI account when the legacy Copilot template has no account", async () => {
    authGetStatus.mockImplementation(async (provider) =>
      provider === "github_copilot"
        ? { accounts: [], default_account_id: null }
        : status([account("xai-1", "grok@x.ai")], "xai-1"),
    );
    const provider = xaiProvider("xai-1");
    provider.meta!.usage_script = {
      enabled: true,
      language: "javascript",
      code: "",
      templateType: "github_copilot",
    };

    renderCard(provider);

    expect(await screen.findByText("grok@x.ai")).toBeInTheDocument();
  });

  it("falls back to the default account when the provider is unbound", async () => {
    authGetStatus.mockResolvedValue(
      status(
        [account("acc-1", "grok@test.com"), account("acc-2", "other@test.com")],
        "acc-2",
      ),
    );
    renderCard(xaiProvider(null));
    expect(await screen.findByText("other@test.com")).toBeInTheDocument();
    expect(screen.queryByText("grok@test.com")).not.toBeInTheDocument();
  });

  it("keeps manual notes and writes a generic label when the name has the login", async () => {
    authGetStatus.mockResolvedValue(
      status([account("acc-1", "grok@test.com")], "acc-1"),
    );
    const { unmount } = renderCard(
      xaiProvider("acc-1", { notes: "Work account" }),
    );
    expect(await screen.findByText("Work account")).toBeInTheDocument();
    unmount();

    renderCard(xaiProvider("acc-1", { name: "xAI (grok@test.com)" }));
    expect(await screen.findByText("xAI 账号")).toBeInTheDocument();
  });

  it("flags an account that needs to sign in again", async () => {
    authGetStatus.mockResolvedValue(
      status([account("acc-1", "grok@test.com", true)], "acc-1"),
    );
    renderCard(xaiProvider("acc-1"));
    expect(await screen.findByText("grok@test.com")).toBeInTheDocument();
    expect(screen.getByText("需要重新登录")).toBeInTheDocument();
  });

  it("warns when the bound account no longer exists", async () => {
    authGetStatus.mockResolvedValue(
      status([account("acc-2", "other@test.com")], "acc-2"),
    );
    renderCard(xaiProvider("deleted-account"));
    expect(await screen.findByText("状态不可用")).toBeInTheDocument();
  });
});
