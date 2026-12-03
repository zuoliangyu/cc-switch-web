import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ProviderCard } from "@/components/providers/ProviderCard";
import type { AppId } from "@/lib/api";
import type { Provider } from "@/types";

// 官方卡「配置用量查询」入口按上游 ProviderCard 的规则统一（2026-12-03 用户定下，C7）：
// 带官方订阅额度能力的官方卡（含 Claude 官方卡、绑号卡）都能配置，另加绑号的 Codex / Grok
// 官方卡与 Copilot CLI 官方卡；其余官方卡、Copilot 反代卡、没绑号的 Codex OAuth / xAI OAuth
// 卡不开。

const subscriptionFooterProps = vi.hoisted(() => vi.fn());

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));
vi.mock("@/lib/query/failover", () => ({
  useProviderHealth: () => ({ data: undefined }),
}));
vi.mock("@/lib/query/queries", () => ({
  useUsageQuery: () => ({ data: undefined }),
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
vi.mock("@/components/CopilotCliQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/CodexOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/XaiOauthQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/KimiAccountQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/AgyAccountQuotaFooter", () => ({ default: () => null }));
vi.mock("@/components/ClaudeAccountQuotaFooter", () => ({
  default: () => null,
}));
vi.mock("@/components/providers/forms/ClaudeOfficialSection", () => ({
  ClaudeBoundAccountLine: () => null,
}));
vi.mock("@/components/providers/forms/GrokOfficialAccount", () => ({
  GrokBoundAccountLine: () => null,
}));
vi.mock("@/components/SubscriptionQuotaFooter", () => ({
  default: (props: { appId: string }) => {
    subscriptionFooterProps(props);
    return <div data-testid={`${props.appId}-quota`} />;
  },
}));
vi.mock("@/components/providers/ProviderHealthBadge", () => ({
  ProviderHealthBadge: () => null,
}));

function renderCard(provider: Provider, appId: AppId) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, enabled: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <ProviderCard
        provider={provider}
        isCurrent
        appId={appId}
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

const official = (
  id: string,
  settingsConfig: Record<string, unknown>,
  meta?: Provider["meta"],
): Provider => ({
  id,
  name: id,
  category: "official",
  settingsConfig,
  meta,
});

const bound = (authProvider: string, accountId: string): Provider["meta"] => ({
  authBinding: { source: "managed_account", authProvider, accountId },
});

const officialUsage = (
  enabled: boolean,
  autoQueryInterval?: number,
): Provider["meta"] => ({
  usage_script: {
    enabled,
    language: "javascript",
    code: "",
    templateType: "official_subscription",
    autoQueryInterval,
  },
});

function hasConfigure(provider: Provider, appId: AppId): boolean {
  const { unmount } = renderCard(provider, appId);
  const found = Boolean(
    screen.queryByRole("button", { name: "configure-usage" }),
  );
  unmount();
  return found;
}

describe("ProviderCard 官方卡的配置用量查询入口", () => {
  beforeEach(() => {
    subscriptionFooterProps.mockClear();
  });

  it("带官方订阅额度能力的官方卡都能配置（含 Claude 官方卡与绑号卡）", () => {
    expect(hasConfigure(official("claude", { env: {} }), "claude")).toBe(true);
    expect(
      hasConfigure(
        official("claude-bound", { env: {} }, bound("claude_official", "a")),
        "claude",
      ),
    ).toBe(true);
    expect(
      hasConfigure(official("codex", { auth: {}, config: "" }), "codex"),
    ).toBe(true);
    expect(
      hasConfigure(
        official(
          "codex-bound",
          { auth: {}, config: "" },
          bound("codex_oauth", "b"),
        ),
        "codex",
      ),
    ).toBe(true);
    expect(hasConfigure(official("gemini", { env: {} }), "gemini")).toBe(true);
    expect(hasConfigure(official("grok", { config: "" }), "grokbuild")).toBe(
      true,
    );
    expect(
      hasConfigure(
        official("grok-bound", { config: "" }, bound("xai_oauth", "c")),
        "grokbuild",
      ),
    ).toBe(true);
  });

  it("Copilot CLI 官方卡能配置（Credits 额度开关）", () => {
    expect(hasConfigure(official("copilot", { env: {} }), "copilot")).toBe(
      true,
    );
  });

  it("没有官方订阅额度能力的官方卡、反代卡不开", () => {
    // Web 的 agy 不算官方订阅额度应用（额度走账号查询），与上游不同
    expect(hasConfigure(official("agy", { env: {} }), "agy")).toBe(false);
    expect(
      hasConfigure(
        {
          id: "copilot-proxy",
          name: "Copilot",
          category: "third_party",
          settingsConfig: { env: {} },
          meta: { providerType: "github_copilot" },
        },
        "claude",
      ),
    ).toBe(false);
    expect(
      hasConfigure(
        {
          id: "codex-oauth",
          name: "Codex OAuth",
          category: "third_party",
          settingsConfig: { env: {} },
          meta: { providerType: "codex_oauth" },
        },
        "claude",
      ),
    ).toBe(false);
    expect(
      hasConfigure(
        {
          id: "xai-oauth",
          name: "xAI OAuth",
          category: "third_party",
          settingsConfig: {},
          meta: { providerType: "xai_oauth" },
        },
        "codex",
      ),
    ).toBe(false);
  });

  it("Codex 卡带自定义 bearer token 不算官方卡，照第三方卡走", () => {
    const provider: Provider = {
      id: "codex-bearer",
      name: "Bearer",
      category: "custom",
      settingsConfig: {
        auth: {},
        config: [
          'model_provider = "relay"',
          "[model_providers.relay]",
          'base_url = "https://relay.example.com/v1"',
          'experimental_bearer_token = "sk-relay"',
        ].join("\n"),
      },
    };
    renderCard(provider, "codex");
    expect(screen.queryByTestId("codex-quota")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "configure-usage" }),
    ).toBeInTheDocument();
  });

  it("没配置过的官方卡照旧显示官方额度（Web 默认开），关掉才隐藏，间隔按配置", () => {
    const { unmount } = renderCard(official("claude", { env: {} }), "claude");
    expect(screen.getByTestId("claude-quota")).toBeInTheDocument();
    expect(subscriptionFooterProps).toHaveBeenLastCalledWith(
      expect.objectContaining({ autoQueryInterval: undefined }),
    );
    unmount();

    const off = renderCard(
      official("gemini", { env: {} }, officialUsage(false)),
      "gemini",
    );
    expect(screen.queryByTestId("gemini-quota")).not.toBeInTheDocument();
    off.unmount();

    renderCard(
      official("codex", { auth: {}, config: "" }, officialUsage(true, 15)),
      "codex",
    );
    expect(screen.getByTestId("codex-quota")).toBeInTheDocument();
    expect(subscriptionFooterProps).toHaveBeenLastCalledWith(
      expect.objectContaining({ appId: "codex", autoQueryInterval: 15 }),
    );
  });

  it("官方卡存的是别的模板时不当作关闭", () => {
    renderCard(
      official(
        "claude",
        { env: {} },
        {
          usage_script: {
            enabled: false,
            language: "javascript",
            code: "return {}",
            templateType: "general",
          },
        },
      ),
      "claude",
    );
    expect(screen.getByTestId("claude-quota")).toBeInTheDocument();
  });
});
