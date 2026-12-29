import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import UsageScriptModal from "@/components/UsageScriptModal";
import type { Provider, UsageScript } from "@/types";
import { createTestQueryClient } from "../utils/testQueryClient";

const mocks = vi.hoisted(() => ({
  getCodexOauthQuota: vi.fn(),
  getQuota: vi.fn(),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));
vi.mock("sonner", () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
    warning: vi.fn(),
    info: vi.fn(),
  },
}));
vi.mock("@/lib/query", () => ({
  useSettingsQuery: () => ({ data: { usageConfirmed: true } }),
}));
vi.mock("@/lib/api", () => ({
  usageApi: { testScript: vi.fn() },
  settingsApi: { update: vi.fn() },
}));
vi.mock("@/lib/api/copilot", () => ({
  copilotGetUsage: vi.fn(),
  copilotGetUsageForAccount: vi.fn(),
}));
vi.mock("@/lib/api/subscription", () => ({
  subscriptionApi: {
    getCodexOauthQuota: mocks.getCodexOauthQuota,
    getQuota: mocks.getQuota,
    getBalance: vi.fn(),
    getCodingPlanQuota: vi.fn(),
  },
}));
vi.mock("@/components/common/FullScreenPanel", () => ({
  FullScreenPanel: ({
    isOpen,
    children,
    footer,
  }: {
    isOpen: boolean;
    children: React.ReactNode;
    footer: React.ReactNode;
  }) =>
    isOpen ? (
      <div>
        {children}
        {footer}
      </div>
    ) : null,
}));
vi.mock("@/components/ConfirmDialog", () => ({
  ConfirmDialog: () => null,
}));
vi.mock("@/components/JsonEditor", () => ({ default: () => null }));

const provider: Provider = {
  id: "team-login",
  name: "Team Login",
  category: "custom",
  settingsConfig: { auth: {}, config: "" },
  meta: {
    authBinding: {
      source: "managed_account",
      authProvider: "codex_oauth",
      accountId: "account-42",
    },
  },
};

function renderModal(
  onSave = vi.fn<(script: UsageScript) => void>(),
  target: Provider = provider,
  appId: "codex" | "claude" | "gemini" = "codex",
) {
  const queryClient = createTestQueryClient();
  render(
    <QueryClientProvider client={queryClient}>
      <UsageScriptModal
        provider={target}
        appId={appId}
        isOpen
        onClose={vi.fn()}
        onSave={onSave}
      />
    </QueryClientProvider>,
  );
  return { queryClient, onSave };
}

describe("UsageScriptModal managed Codex account", () => {
  beforeEach(() => {
    mocks.getCodexOauthQuota.mockReset();
  });

  it("默认生成已启用的官方订阅配置", () => {
    const { onSave } = renderModal();

    expect(
      screen.getByText("usageScript.officialSubscriptionHint"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("usageScript.extractorCode"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText("usageScript.timeoutSeconds"),
    ).not.toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "usageScript.saveConfig" }),
    );

    expect(onSave).toHaveBeenCalledWith(
      expect.objectContaining({
        enabled: true,
        templateType: "official_subscription",
        autoQueryInterval: 5,
        code: "",
      }),
    );
  });

  it("测试时查询绑定账号并写入账号额度缓存", async () => {
    const quota = {
      tool: "codex_oauth",
      credentialStatus: "valid",
      credentialMessage: null,
      success: true,
      tiers: [{ name: "Plus", utilization: 25, resetsAt: null }],
      extraUsage: null,
      error: null,
      queriedAt: 1,
    };
    mocks.getCodexOauthQuota.mockResolvedValue(quota);
    const { queryClient } = renderModal();

    fireEvent.click(
      screen.getByRole("button", { name: "usageScript.testScript" }),
    );

    await waitFor(() => {
      expect(mocks.getCodexOauthQuota).toHaveBeenCalledWith("account-42");
    });
    expect(
      queryClient.getQueryData(["codex_oauth", "quota", "account-42"]),
    ).toEqual(quota);
  });
});

// C7：官方卡「配置用量查询」入口按上游统一后，没绑号的官方卡也能打开本弹窗
describe("UsageScriptModal 没绑号的官方卡", () => {
  const claudeOfficial: Provider = {
    id: "claude-official",
    name: "Claude Official",
    category: "official",
    settingsConfig: { env: {} },
  };

  beforeEach(() => {
    mocks.getQuota.mockReset();
    mocks.getCodexOauthQuota.mockReset();
  });

  // 用户 2026-12-03 定下跟上游（C8）：没配置过时默认关，同卡片默认不查
  it("只给官方订阅额度模板，没配置过时默认关（同卡片默认不查）", () => {
    const { onSave } = renderModal(undefined, claudeOfficial, "claude");

    const toggle = screen.getByRole("switch", {
      name: "usageScript.enableUsageQuery",
    });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(
      screen.getByRole("button", { name: "usageScript.saveConfig" }),
    );
    expect(onSave).toHaveBeenLastCalledWith(
      expect.objectContaining({
        enabled: false,
        templateType: "official_subscription",
        autoQueryInterval: 5,
      }),
    );

    fireEvent.click(toggle);
    expect(
      screen.getByText("usageScript.officialSubscriptionHint"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("usageScript.templateGeneral"),
    ).not.toBeInTheDocument();
  });

  it("沿用保存过的官方订阅开关与间隔；存的是别的模板时改回官方订阅且关着", () => {
    const first = renderModal(
      undefined,
      {
        ...claudeOfficial,
        meta: {
          usage_script: {
            enabled: false,
            language: "javascript",
            code: "",
            templateType: "official_subscription",
            autoQueryInterval: 30,
          },
        },
      },
      "claude",
    );
    fireEvent.click(
      screen.getByRole("button", { name: "usageScript.saveConfig" }),
    );
    expect(first.onSave).toHaveBeenLastCalledWith(
      expect.objectContaining({
        enabled: false,
        templateType: "official_subscription",
        autoQueryInterval: 30,
      }),
    );
    cleanup();

    const second = renderModal(
      undefined,
      {
        ...claudeOfficial,
        meta: {
          usage_script: {
            enabled: true,
            language: "javascript",
            code: "return {}",
            templateType: "general",
          },
        },
      },
      "claude",
    );
    fireEvent.click(
      screen.getByRole("button", { name: "usageScript.saveConfig" }),
    );
    expect(second.onSave).toHaveBeenLastCalledWith(
      expect.objectContaining({
        enabled: false,
        templateType: "official_subscription",
        code: "",
      }),
    );
  });

  it("测试时按 CLI 当前登录查官方额度，写进卡片额度的缓存", async () => {
    const quota = {
      tool: "gemini",
      credentialStatus: "valid",
      credentialMessage: null,
      success: true,
      tiers: [{ name: "Pro", utilization: 10, resetsAt: null }],
      extraUsage: null,
      error: null,
      queriedAt: 1,
    };
    mocks.getQuota.mockResolvedValue(quota);
    const { queryClient } = renderModal(
      undefined,
      {
        id: "gemini-official",
        name: "Google Official",
        category: "official",
        settingsConfig: { env: {} },
        meta: {
          usage_script: {
            enabled: true,
            language: "javascript",
            code: "",
            templateType: "official_subscription",
          },
        },
      },
      "gemini",
    );

    fireEvent.click(
      screen.getByRole("button", { name: "usageScript.testScript" }),
    );

    await waitFor(() => {
      expect(mocks.getQuota).toHaveBeenCalledWith("gemini", undefined);
    });
    expect(mocks.getCodexOauthQuota).not.toHaveBeenCalled();
    expect(
      queryClient.getQueryData(["subscription", "quota", "gemini"]),
    ).toEqual(quota);
  });
});
