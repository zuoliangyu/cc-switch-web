import { afterEach, describe, expect, it } from "vitest";
import i18n, { i18nReady, syncLanguageFromSettings } from "@/i18n";
import { syncDocumentLanguage } from "@/i18n/languages";

describe("document language", () => {
  afterEach(async () => {
    await i18nReady;
    localStorage.removeItem("language");
    await i18n.changeLanguage("en");
  });

  it("follows the interface language as a BCP 47 tag", async () => {
    await i18nReady;

    const expected: Array<[string, string]> = [
      ["en", "en"],
      ["zh", "zh-CN"],
      ["ja", "ja"],
    ];
    for (const [language, tag] of expected) {
      await i18n.changeLanguage(language);
      expect(document.documentElement.lang).toBe(tag);
    }
  });

  it("updates when the saved settings correct the startup language", async () => {
    await i18nReady;
    await i18n.changeLanguage("en");
    expect(document.documentElement.lang).toBe("en");

    await syncLanguageFromSettings("ja");

    expect(document.documentElement.lang).toBe("ja");
  });

  it("ignores languages the interface does not offer", () => {
    syncDocumentLanguage("zh");
    expect(document.documentElement.lang).toBe("zh-CN");

    syncDocumentLanguage("fr");
    syncDocumentLanguage("zh-TW");
    syncDocumentLanguage(null);
    expect(document.documentElement.lang).toBe("zh-CN");
  });
});
