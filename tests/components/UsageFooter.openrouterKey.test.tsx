import { providerUsageKeys } from "@/lib/query/usage";
import { render, screen } from "@testing-library/react";
import { createInstance } from "i18next";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { QueryClientProvider } from "@tanstack/react-query";
import { beforeAll, describe, expect, it } from "vitest";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import UsageFooter from "@/components/UsageFooter";
import type { UsageData } from "@/types";
import { createTestQueryClient } from "../utils/testQueryClient";

const EXPECTED = {
  en: {
    left: "Key left 42.50 USD",
    used: "Used 7.50 USD",
    full: "Remaining limit 42.50 USD",
    balance: "Balance 42.50 USD",
  },
  zh: {
    left: "Key 剩余 42.50 USD",
    used: "已用 7.50 USD",
    full: "剩余额度 42.50 USD",
    balance: "余额 42.50 USD",
  },
  ja: {
    left: "残り上限 42.50 USD",
    used: "使用済み 7.50 USD",
    full: "残り上限 42.50 USD",
    balance: "残高 42.50 USD",
  },
};
type Lang = keyof typeof EXPECTED;
const LANGS = Object.keys(EXPECTED) as Lang[];

const testI18n = createInstance();

beforeAll(async () => {
  await testI18n.use(initReactI18next).init({
    lng: "en",
    fallbackLng: "en",
    resources: {
      en: { translation: en },
      zh: { translation: zh },
      ja: { translation: ja },
    },
    interpolation: { escapeValue: false },
  });
});

async function renderFooter(
  quotaDisplay: "left" | "used",
  data: UsageData,
  lang: Lang = "en",
  inline = true,
) {
  await testI18n.changeLanguage(lang);
  const providerId = "openrouter-visual";
  const queryClient = createTestQueryClient();
  queryClient.setQueryDefaults(["settings"], { staleTime: Infinity });
  queryClient.setQueryData(["settings"], { quotaDisplay });
  // Web 的脚本用量查询键（见 useUsageQuery）
  queryClient.setQueryData(providerUsageKeys.script(providerId, "codex"), {
    success: true,
    data: [data],
  });
  return render(
    <I18nextProvider i18n={testI18n}>
      <QueryClientProvider client={queryClient}>
        <div data-testid="quota-column">
          <UsageFooter
            provider={{
              id: providerId,
              name: "OpenRouter",
              settingsConfig: {},
              meta: {},
            }}
            providerId={providerId}
            appId="codex"
            usageEnabled
            inline={inline}
          />
        </div>
      </QueryClientProvider>
    </I18nextProvider>,
  );
}

const keyLimit = (overrides: Partial<UsageData> = {}): UsageData => ({
  planName: "OpenRouter",
  total: 50,
  remaining: 42.5,
  used: 7.5,
  unit: "USD",
  isValid: true,
  remainingKind: "keyLimit",
  ...overrides,
});

const column = () => screen.getByTestId("quota-column");
const tooltips = () =>
  Array.from(column().querySelectorAll("[title]"), (el) =>
    el.getAttribute("title"),
  ).join("\n");

describe("UsageFooter OpenRouter key limit", () => {
  it.each(LANGS)(
    "labels the key's own limit apart from the account balance in %s",
    async (lang) => {
      const expected = EXPECTED[lang];
      for (const display of ["left", "used"] as const) {
        const limit = await renderFooter(display, keyLimit(), lang);
        expect(column()).toHaveTextContent(expected[display]);
        expect(column()).not.toHaveTextContent(expected.balance);
        // 悬停写全：总额、已用、剩余额度
        expect(tooltips()).toContain("50.00 USD");
        expect(tooltips()).toContain("7.50 USD");
        expect(tooltips()).toContain(expected.full);
        limit.unmount();

        // 账户余额不受「剩余 / 已用」设置影响
        const balance = await renderFooter(
          display,
          keyLimit({ remainingKind: undefined }),
          lang,
        );
        expect(column()).toHaveTextContent(expected.balance);
        balance.unmount();
      }
    },
  );

  it("shortens large amounts on the card but not in the tooltip", async () => {
    await renderFooter(
      "left",
      keyLimit({ remaining: 2000, total: 5000, used: 3000 }),
    );
    expect(column()).toHaveTextContent("Key left 2K USD");
    expect(tooltips()).toMatch(
      /Total: 5000\.00 USD.*Used: 3000\.00 USD.*Remaining limit 2000\.00 USD/,
    );
  });

  it("uses the same wording in the expanded card", async () => {
    await renderFooter("left", keyLimit(), "en", false);
    expect(column()).toHaveTextContent("Key left 42.50 USD");
    expect(tooltips()).toContain("Remaining limit 42.50 USD");
  });
});
