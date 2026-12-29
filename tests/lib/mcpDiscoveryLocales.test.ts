import { createInstance } from "i18next";
import { describe, expect, it } from "vitest";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";

describe("MCP discovery messages", () => {
  it.each(Object.entries({ en, zh, ja }))(
    "resolves the real %s resources and interpolates counts and app names",
    async (lng, translation) => {
      const i18n = createInstance();
      await i18n.init({ lng, resources: { [lng]: { translation } } });
      for (const key of [
        "available",
        "review",
        "ignore",
        "readOnly",
        "partial",
        "failed",
        "retry",
        "dialogTitle",
        "dialogLead",
        "searchPlaceholder",
        "searchAria",
        "selectAll",
        "selectNone",
        "foundIn",
        "submit",
      ]) {
        const fullKey = `mcpPage.discovery.${key}`;
        const message = i18n.t(fullKey, { count: 2, apps: "Codex" });
        expect(message).not.toBe(fullKey);
        expect(message).not.toContain("{{");
      }
      expect(i18n.t("mcpPage.discovery.available", { count: 2 })).toContain(
        "2",
      );
      expect(i18n.t("mcpPage.discovery.partial", { apps: "Codex" })).toContain(
        "Codex",
      );
      expect(i18n.t("mcpPage.discovery.foundIn", { apps: "Codex" })).toContain(
        "Codex",
      );
      expect(i18n.t("mcpPage.discovery.submit", { count: 2 })).toContain("2");
    },
  );
});
