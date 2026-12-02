import { afterEach, describe, expect, it } from "vitest";
import i18n, { i18nReady, syncLanguageFromSettings } from "@/i18n";

describe("syncLanguageFromSettings", () => {
  afterEach(async () => {
    await i18nReady;
    localStorage.removeItem("language");
    await i18n.changeLanguage("en");
  });

  it("switches to the saved language and refills the cache when localStorage is empty", async () => {
    await i18nReady;
    await i18n.changeLanguage("en");
    localStorage.removeItem("language");

    await syncLanguageFromSettings("zh");

    expect(i18n.language).toBe("zh");
    expect(localStorage.getItem("language")).toBe("zh");
  });

  it("overrides a stale cached language", async () => {
    await i18nReady;
    await i18n.changeLanguage("ja");
    localStorage.setItem("language", "ja");

    await syncLanguageFromSettings("en");

    expect(i18n.language).toBe("en");
    expect(localStorage.getItem("language")).toBe("en");
  });

  it("leaves the current language alone when nothing is saved", async () => {
    await i18nReady;
    await i18n.changeLanguage("en");

    await syncLanguageFromSettings(undefined);
    await syncLanguageFromSettings("fr");
    // Web 不提供繁中与土耳其语界面
    await syncLanguageFromSettings("zh-TW");

    expect(i18n.language).toBe("en");
    expect(localStorage.getItem("language")).toBeNull();
  });

  it("loads the saved language bundle before switching and keeps it across roundtrips", async () => {
    await i18nReady;
    // 测试环境预置了空资源包（让 t() 返回键名）；去掉它们，模拟页面里还没加载过的语言
    for (const language of ["zh", "en", "ja"]) {
      i18n.removeResourceBundle(language, "translation");
    }
    expect(i18n.hasResourceBundle("ja", "translation")).toBe(false);

    await syncLanguageFromSettings("zh");
    expect(i18n.hasResourceBundle("zh", "translation")).toBe(true);
    const zhSave = i18n.t("common.save");
    expect(zhSave).not.toBe("common.save");

    // 日文的「保存」与中文同形，往返用英文验证
    await syncLanguageFromSettings("ja");
    expect(i18n.hasResourceBundle("ja", "translation")).toBe(true);
    expect(i18n.language).toBe("ja");

    await syncLanguageFromSettings("en");
    expect(i18n.t("common.save")).not.toBe(zhSave);

    await syncLanguageFromSettings("zh");
    expect(i18n.t("common.save")).toBe(zhSave);
  });
});
