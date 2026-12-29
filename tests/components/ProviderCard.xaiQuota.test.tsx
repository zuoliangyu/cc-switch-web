import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ProviderCard } from "@/components/providers/ProviderCard";
import type { Provider } from "@/types";

const codexQuotaFooterProps = vi.hoisted(() => vi.fn());
const useUsageQueryOptions = vi.hoisted(() => vi.fn());

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));
vi.mock("@/lib/query/failover", () => ({
  useProviderHealth: () => ({ data: undefined }),
}));
vi.mock("@/lib/query/queries", () => ({
  useUsageQuery: (_providerId: string, _appId: string, options: unknown) => {
    useUsageQueryOptions(options);
    return { data: undefined };
  },
}));
vi.mock("@/utils/providerCapabilities", () => ({
  isManagedOfficialAccountCard: () => false,
  providerNeedsRouting: () => false,
  supportsOfficialProxyTakeover: () => false,
  resolveCodexOfficialIdentity: (appId: string, provider: Provider) =>
    appId === "codex" &&
    provider.meta?.authBinding?.source === "managed_account" &&
    provider.meta.authBinding.authProvider === "codex_oauth"
      ? "managed_account"
      : null,
}));
vi.mock("@/components/providers/ProviderCardActions", () => ({
  ProviderCardActions: (props: { onConfigureUsage?: () => void }) =>
    props.onConfigureUsage ? (
      <button onClick={props.onConfigureUsage}>configure-usage</button>
    ) : null,
}));
vi.mock("@/components/ProviderIcon", () => ({ ProviderIcon: () => null }));
vi.mock("@/components/UsageFooter", () => ({ default: () => null }));
vi.mock("@/components/CopilotQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/CodexOauthQuotaFooter", () => ({
  default: (props: unknown) => {
    codexQuotaFooterProps(props);
    return <div data-testid="codex-quota" />;
  },
}));
vi.mock("@/components/XaiOauthQuotaFooter", () => ({
  default: () => <div data-testid="xai-quota" />,
}));
vi.mock("@/components/SubscriptionQuotaFooter", () => ({
  default: ({ appId }: { appId: string }) => (
    <div data-testid={`${appId}-quota`} />
  ),
}));
vi.mock("@/components/providers/ProviderHealthBadge", () => ({
  ProviderHealthBadge: () => null,
}));

function renderCard(
  provider: Provider,
  appId: "codex" | "grokbuild",
  onConfigureUsage = vi.fn(),
  cached: [readonly unknown[], unknown][] = [],
) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, enabled: false } },
  });
  for (const [key, data] of cached) queryClient.setQueryData(key, data);
  return render(
    <QueryClientProvider client={queryClient}>
      <ProviderCard
        provider={provider}
        isCurrent
        appId={appId}
        presentation={{ chips: [], buttons: [] }}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onConfigureUsage={onConfigureUsage}
        onOpenWebsite={vi.fn()}
        onDuplicate={vi.fn()}
      />
    </QueryClientProvider>,
  );
}

describe("ProviderCard subscription quota", () => {
  const officialSubscriptionOn = {
    enabled: true,
    language: "javascript" as const,
    code: "",
    templateType: "official_subscription" as const,
  };

  beforeEach(() => {
    codexQuotaFooterProps.mockClear();
    useUsageQueryOptions.mockClear();
  });

  it("xAI OAuth Provider 使用绑定账号额度 footer", () => {
    renderCard(
      {
        id: "xai-oauth",
        name: "xAI OAuth",
        category: "third_party",
        settingsConfig: {},
        meta: { providerType: "xai_oauth" },
      } as Provider,
      "codex",
    );

    expect(screen.getByTestId("xai-quota")).toBeInTheDocument();
  });

  it("Grok Build 官方 Provider 开了官方订阅额度才用官方订阅额度 footer", () => {
    // 没绑号的官方卡没配置过时默认不查（同上游，C8）
    const provider = {
      id: "grokbuild-official",
      name: "Grok Official",
      category: "official",
      settingsConfig: { config: "" },
    } as Provider;
    const { unmount } = renderCard(provider, "grokbuild");
    expect(screen.queryByTestId("grokbuild-quota")).not.toBeInTheDocument();
    unmount();

    renderCard(
      { ...provider, meta: { usage_script: officialSubscriptionOn } },
      "grokbuild",
    );

    expect(screen.getByTestId("grokbuild-quota")).toBeInTheDocument();
  });

  it("任意 Follow Login 别名默认展示额度并开放配置", () => {
    const onConfigureUsage = vi.fn();
    const provider = {
      id: "my-work-login",
      name: "Work account",
      category: "custom",
      settingsConfig: { auth: {}, config: "" },
      meta: {
        authBinding: {
          source: "managed_account",
          authProvider: "codex_oauth",
          accountId: "account-1",
        },
      },
    } as Provider;

    renderCard(provider, "codex", onConfigureUsage);

    expect(screen.getByTestId("codex-quota")).toBeInTheDocument();
    expect(codexQuotaFooterProps).toHaveBeenCalledWith(
      expect.objectContaining({ autoQueryInterval: 5 }),
    );
    expect(useUsageQueryOptions).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: false }),
    );
    fireEvent.click(screen.getByRole("button", { name: "configure-usage" }));
    expect(onConfigureUsage).toHaveBeenCalledWith(provider);
  });

  it("绑定账号尊重关闭状态和自定义轮询间隔", () => {
    const baseProvider = {
      id: "another-login",
      name: "Another account",
      category: "custom",
      settingsConfig: { auth: {}, config: "" },
      meta: {
        authBinding: {
          source: "managed_account",
          authProvider: "codex_oauth",
          accountId: "account-2",
        },
        usage_script: {
          enabled: false,
          language: "javascript",
          code: "",
          templateType: "official_subscription",
          autoQueryInterval: 12,
        },
      },
    } as Provider;

    const { unmount } = renderCard(baseProvider, "codex");
    expect(screen.queryByTestId("codex-quota")).not.toBeInTheDocument();
    unmount();

    renderCard(
      {
        ...baseProvider,
        meta: {
          ...baseProvider.meta,
          usage_script: {
            ...baseProvider.meta!.usage_script!,
            enabled: true,
          },
        },
      } as Provider,
      "codex",
    );
    expect(codexQuotaFooterProps).toHaveBeenCalledWith(
      expect.objectContaining({ autoQueryInterval: 12 }),
    );
  });

  it("副标题末尾显示额度查询带回的套餐（上游 626f0226）", () => {
    renderCard(
      {
        id: "xai-oauth",
        name: "xAI OAuth",
        category: "third_party",
        settingsConfig: {},
        websiteUrl: "https://x.ai",
        meta: { providerType: "xai_oauth" },
      } as Provider,
      "codex",
      vi.fn(),
      [
        [
          ["xai_oauth", "quota", "default"],
          { success: true, tiers: [], planName: "SuperGrok Heavy" },
        ],
      ],
    );

    expect(screen.getByText("· SuperGrok Heavy")).toBeInTheDocument();
  });

  it("官方卡读 CLI 订阅额度缓存里的套餐；查询失败时不显示", () => {
    const provider = {
      id: "codex-official",
      name: "OpenAI Official",
      category: "official",
      websiteUrl: "https://chatgpt.com",
      settingsConfig: { auth: {}, config: "" },
      meta: { usage_script: officialSubscriptionOn },
    } as Provider;
    const { unmount } = renderCard(provider, "codex", vi.fn(), [
      [
        ["subscription", "quota", "codex"],
        { success: true, tiers: [], planName: "Pro 200" },
      ],
    ]);
    expect(screen.getByText("· Pro 200")).toBeInTheDocument();
    unmount();

    renderCard(provider, "codex", vi.fn(), [
      [
        ["subscription", "quota", "codex"],
        { success: false, tiers: [], planName: "Pro 200" },
      ],
    ]);
    expect(screen.queryByText("· Pro 200")).not.toBeInTheDocument();
  });

  it("绑定账号的卡关了额度查询就不显示套餐", () => {
    renderCard(
      {
        id: "bound-login",
        name: "Bound account",
        category: "custom",
        websiteUrl: "https://chatgpt.com",
        settingsConfig: { auth: {}, config: "" },
        meta: {
          authBinding: {
            source: "managed_account",
            authProvider: "codex_oauth",
            accountId: "account-3",
          },
          usage_script: {
            enabled: false,
            language: "javascript",
            code: "",
            templateType: "official_subscription",
          },
        },
      } as Provider,
      "codex",
      vi.fn(),
      [
        [
          ["codex_oauth", "quota", "account-3"],
          { success: true, tiers: [], planName: "Plus" },
        ],
      ],
    );

    expect(screen.queryByText("· Plus")).not.toBeInTheDocument();
  });

  it("旧式 codex_oauth Provider 保持固定额度行为", () => {
    renderCard(
      {
        id: "legacy-codex-oauth",
        name: "Legacy OAuth",
        category: "third_party",
        settingsConfig: {},
        meta: {
          providerType: "codex_oauth",
          usage_script: {
            enabled: false,
            language: "javascript",
            code: "",
            autoQueryInterval: 0,
          },
        },
      } as Provider,
      "codex",
    );

    expect(screen.getByTestId("codex-quota")).toBeInTheDocument();
    expect(codexQuotaFooterProps).toHaveBeenCalledWith(
      expect.objectContaining({ autoQueryInterval: undefined }),
    );
    expect(
      screen.queryByRole("button", { name: "configure-usage" }),
    ).not.toBeInTheDocument();
  });
});
