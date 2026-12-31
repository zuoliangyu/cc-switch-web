import { screen } from "@testing-library/react";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { describe, expect, it, vi } from "vitest";
import { UsageSettingsSheet } from "@/components/usage/UsageSettingsSheet";
import { KNOWN_APP_TYPES } from "@/types/usage";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options && "total" in options ? `${key}:${options.total}` : key,
    i18n: { resolvedLanguage: "en", language: "en" },
  }),
}));

const renderSheet = (enabled: boolean, syncedLabel?: string) =>
  render(
    <UsageSettingsSheet
      onOpenExport={() => {}}
      open
      onOpenChange={vi.fn()}
      sessionAutoSyncEnabled={enabled}
      syncedLabel={syncedLabel}
      syncing={false}
      onSyncNow={vi.fn()}
      rebuildingCodex={false}
      onRebuildCodex={vi.fn()}
      refreshIntervalMs={30_000}
      refreshIntervalOptions={[30_000]}
      onRefreshIntervalChange={vi.fn()}
      onOpenPricing={vi.fn()}
    />,
  );

describe("UsageSettingsSheet 会话日志扫描卡片", () => {
  const summary = `usage.sources.coverageSummary:${KNOWN_APP_TYPES.length}`;

  it.each([
    [true, undefined, summary],
    [true, "synced just now", `${summary} · synced just now`],
    [false, undefined, "usage.sources.cadenceOff"],
    [false, "synced just now", "usage.sources.cadenceOff · synced just now"],
  ])("自动扫描 %s、同步状态 %s 时只留一行", (enabled, synced, expected) => {
    renderSheet(enabled, synced);

    expect(screen.getByText(expected)).toBeInTheDocument();
  });

  it("扫描周期和支持的应用在帮助提示里", () => {
    renderSheet(true);

    const help = screen.getByRole("button", {
      name: "usage.sources.scanHelpTitle",
    });
    const text = help.getAttribute("aria-describedby");
    const body = document.getElementById(text as string)?.textContent ?? "";
    expect(body).toContain("usage.sources.cadenceBackground");
    expect(body).toContain("usage.sources.cadenceForeground");
    expect(body).toContain(
      `usage.sources.supportedLabel:${KNOWN_APP_TYPES.length}`,
    );
    expect(body).toContain("Claude Code");
    expect(body).toContain("ZCode");
    expect(body).toMatch(/usage\.sources\.unsupportedLabelHermes.*OpenClaw/);
  });
});
