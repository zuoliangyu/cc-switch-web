import { describe, it, expect } from "vitest";
import {
  BALANCE_PROVIDERS,
  detectBalanceProvider,
  injectBalanceUsageScript,
} from "./balanceProviders";
import { providerPresets } from "./claudeProviderPresets";
import { codexProviderPresets } from "./codexProviderPresets";
import { claudeDesktopProviderPresets } from "./claudeDesktopProviderPresets";

type TestProvider = {
  settingsConfig?: Record<string, any>;
  meta?: Record<string, any>;
};

function expectBalanceEnabled(provider: TestProvider) {
  expect(provider.meta?.usage_script).toMatchObject({
    enabled: true,
    templateType: "balance",
    code: "",
  });
}

describe("detectBalanceProvider (88API)", () => {
  it("matches 88api.ai and 88api.net hosts with or without /v1", () => {
    for (const url of [
      "https://api.88api.ai",
      "https://api.88api.ai/v1",
      "https://88api.ai/v1/",
      "https://api.88api.net",
      "https://api.88api.net/v1",
      "https://88api.net/v1/",
      "HTTPS://API.88API.NET:443/v1",
    ]) {
      expect(detectBalanceProvider(url)?.id).toBe("88api");
    }
  });

  it("ignores lookalike hosts, paths and plain HTTP", () => {
    for (const url of [
      "https://88api.ai.example.com",
      "https://example.com/88api.ai",
      "https://not88api.ai",
      "http://api.88api.ai",
      "https://88api.net.example.com/v1",
      "https://example.com/88api.net/v1",
      "https://api.88api.net@example.com/v1",
      "http://api.88api.net/v1",
    ]) {
      expect(detectBalanceProvider(url)).toBeUndefined();
    }
  });
});

describe("injectBalanceUsageScript", () => {
  it("enables the balance query when the 88API preset is added", () => {
    const claude = providerPresets.find((p) => p.name === "88API");
    const codex = codexProviderPresets.find((p) => p.name === "88API");
    const desktop = claudeDesktopProviderPresets.find(
      (p) => p.name === "88API",
    );
    expectBalanceEnabled(
      injectBalanceUsageScript("claude", {
        settingsConfig: claude!.settingsConfig as Record<string, any>,
      }),
    );
    expectBalanceEnabled(
      injectBalanceUsageScript("codex", {
        settingsConfig: { auth: codex!.auth, config: codex!.config },
      }),
    );
    expectBalanceEnabled(
      injectBalanceUsageScript("claude-desktop", {
        settingsConfig: { env: { ANTHROPIC_BASE_URL: desktop!.baseUrl } },
      }),
    );
  });

  it("keeps a usage script the provider already has", () => {
    const existing = { enabled: true, templateType: "custom", code: "({})" };
    const provider = injectBalanceUsageScript("claude", {
      settingsConfig: { env: { ANTHROPIC_BASE_URL: "https://api.88api.ai" } },
      meta: { usage_script: existing },
    });
    expect(provider.meta?.usage_script).toBe(existing);
  });

  it("leaves other balance providers for the user to enable", () => {
    const provider: TestProvider = injectBalanceUsageScript("claude", {
      settingsConfig: {
        env: { ANTHROPIC_BASE_URL: "https://api.deepseek.com/anthropic" },
      },
    });
    expect(provider.meta?.usage_script).toBeUndefined();
    expect(
      BALANCE_PROVIDERS.filter((p) => p.enabledByDefault).map((p) => p.id),
    ).toEqual(["88api"]);
  });
});
