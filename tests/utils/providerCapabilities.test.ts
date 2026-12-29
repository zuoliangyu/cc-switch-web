import { describe, expect, it } from "vitest";
import type { Provider } from "@/types";
import {
  providerNeedsRouting,
  resolveCodexOfficialIdentity,
  supportsConnectivityCheck,
  supportsOfficialProxyTakeover,
} from "@/utils/providerCapabilities";

const provider = (overrides: Partial<Provider> = {}): Provider => ({
  id: "p1",
  name: "Test",
  settingsConfig: {},
  ...overrides,
});

const codexConfig = (wireApi: string) =>
  `model_provider = "custom"\n\n[model_providers.custom]\nwire_api = "${wireApi}"\n`;

describe("providerNeedsRouting", () => {
  it("固定条目和任意 Follow Login 别名都支持原生登录接管", () => {
    expect(
      supportsOfficialProxyTakeover(
        "codex",
        provider({ id: "codex-official", category: "official" }),
      ),
    ).toBe(true);
    expect(
      supportsOfficialProxyTakeover(
        "codex",
        provider({
          id: "custom-official",
          category: "official",
          settingsConfig: { auth: {}, config: "" },
        }),
      ),
    ).toBe(true);
    expect(
      resolveCodexOfficialIdentity(
        "codex",
        provider({
          id: "team-account",
          category: "custom",
          settingsConfig: { auth: {}, config: "" },
          meta: {
            authBinding: {
              source: "managed_account",
              authProvider: "codex_oauth",
              accountId: "account-one",
            },
          },
        }),
      ),
    ).toBe("managed_account");
  });

  it.each([
    { auth: {}, base_url: "https://relay.example/v1" },
    { auth: { OPENAI_API_KEY: "sk-third-party" }, config: "" },
    { auth: {}, config: 'experimental_bearer_token = "relay-token"' },
    { auth: {}, config: 'model_provider = "custom"' },
  ])("明确的第三方配置不会被识别成 Follow Login", (settingsConfig) => {
    expect(
      supportsOfficialProxyTakeover(
        "codex",
        provider({
          id: "custom-official",
          category: "official",
          settingsConfig,
        }),
      ),
    ).toBe(false);
  });

  it.each([true, false])(
    "统一会话历史的镜像表把 WebSocket 设为 %s 时仍是跟随登录的官方卡（上游 ec229fe02）",
    (websockets) => {
      const official = provider({
        id: "unbound-official",
        category: "official",
        settingsConfig: {
          auth: {},
          config: `model_provider = "custom"
[model_providers.custom]
name = "OpenAI"
requires_openai_auth = true
supports_websockets = ${websockets}
wire_api = "responses"`,
        },
      });
      expect(resolveCodexOfficialIdentity("codex", official)).toBe(
        "native_login",
      );
      expect(supportsOfficialProxyTakeover("codex", official)).toBe(true);
    },
  );

  it("官方供应商不需要路由", () => {
    expect(
      providerNeedsRouting(
        "claude",
        provider({
          category: "official",
          meta: { providerType: "codex_oauth" },
        }),
      ),
    ).toBe(false);
  });

  it.each(["codex_oauth", "github_copilot", "xai_oauth"])(
    "托管 OAuth %s 不受 apiFormat 影响",
    (providerType) => {
      expect(
        providerNeedsRouting(
          "claude",
          provider({ meta: { providerType, apiFormat: "anthropic" } }),
        ),
      ).toBe(true);
    },
  );

  it("Claude 原生 Anthropic 可直连，其它格式需要路由", () => {
    expect(
      providerNeedsRouting(
        "claude",
        provider({ meta: { apiFormat: "anthropic" } }),
      ),
    ).toBe(false);
    expect(
      providerNeedsRouting(
        "claude",
        provider({ meta: { apiFormat: "openai_chat" } }),
      ),
    ).toBe(true);
  });

  it.each(["codex", "grokbuild"] as const)(
    "%s 的 Gemini Native 格式需要路由",
    (app) => {
      expect(
        providerNeedsRouting(
          app,
          provider({ meta: { apiFormat: "gemini_native" } }),
        ),
      ).toBe(true);
    },
  );

  it.each(["chat_completions", "anthropic_messages", "google-generative-ai"])(
    "Codex wire_api=%s 需要路由",
    (wireApi) => {
      expect(
        providerNeedsRouting(
          "codex",
          provider({ settingsConfig: { config: codexConfig(wireApi) } }),
        ),
      ).toBe(true);
    },
  );

  it.each([
    undefined,
    { models: [{ model: "mimo-v2.5-pro", displayName: "MiMo" }] },
  ])(
    "Codex Responses 无论是否有模型目录都可直连（目录：%j）",
    (modelCatalog) => {
      expect(
        providerNeedsRouting(
          "codex",
          provider({
            settingsConfig: { config: codexConfig("responses"), modelCatalog },
          }),
        ),
      ).toBe(false);
    },
  );

  it("Grok Build Chat 需要路由，Responses 可直连", () => {
    expect(
      providerNeedsRouting(
        "grokbuild",
        provider({ meta: { apiFormat: "openai_chat" } }),
      ),
    ).toBe(true);
    expect(
      providerNeedsRouting(
        "grokbuild",
        provider({ meta: { apiFormat: "openai_responses" } }),
      ),
    ).toBe(false);
  });
});

describe("providerNeedsRouting for Claude Desktop", () => {
  it("模型映射卡与托管 OAuth 要经路由，普通直连卡与官方卡不用", () => {
    expect(
      providerNeedsRouting(
        "claude-desktop",
        provider({ meta: { claudeDesktopMode: "proxy" } }),
      ),
    ).toBe(true);
    expect(
      providerNeedsRouting(
        "claude-desktop",
        provider({ meta: { providerType: "codex_oauth" } }),
      ),
    ).toBe(true);
    expect(
      providerNeedsRouting(
        "claude-desktop",
        provider({ meta: { claudeDesktopMode: "direct" } }),
      ),
    ).toBe(false);
    expect(
      providerNeedsRouting(
        "claude-desktop",
        provider({
          category: "official",
          meta: { claudeDesktopMode: "proxy" },
        }),
      ),
    ).toBe(false);
  });
});

describe("supportsConnectivityCheck", () => {
  it("第三方 OpenCode 供应商可以检测连通", () => {
    expect(
      supportsConnectivityCheck(
        "opencode",
        provider({
          settingsConfig: {
            npm: "@ai-sdk/openai-compatible",
            options: { baseURL: "http://127.0.0.1:8317/v1" },
          },
        }),
      ),
    ).toBe(true);
  });

  it.each(["official", "omo", "omo-slim"] as const)(
    "%s 卡片没有可探测的上游地址",
    (category) => {
      expect(
        supportsConnectivityCheck(
          "opencode",
          provider({ category, settingsConfig: {} }),
        ),
      ).toBe(false);
    },
  );

  it.each(["mcode", "dsh", "kimi", "workbuddy"] as const)(
    "%s 不支持连通检测",
    (appId) => {
      expect(supportsConnectivityCheck(appId, provider())).toBe(false);
    },
  );
});
