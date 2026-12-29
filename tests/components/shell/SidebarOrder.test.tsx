import { QueryClientProvider } from "@tanstack/react-query";
import { act, render, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { WebSidebar } from "@/components/shell/WebSidebar";
import { DEFAULT_VISIBLE_APPS, orderAppIds } from "@/config/appConfig";
import { APP_IDS } from "@/config/appSpecs";
import { writeInstalledAppsCache } from "@/hooks/useAppDisplayOrder";
import type { Settings, VisibleApps } from "@/types";
import { createTestQueryClient } from "../../utils/testQueryClient";

// 探测一直没有结果：只看本地缓存决定的顺序
const pending = vi.hoisted(() => () => new Promise<never>(() => {}));
vi.mock("@/lib/api/claudeDesktop", () => ({
  claudeDesktopApi: { getStatus: pending },
}));
vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    settingsApi: {
      ...actual.settingsApi,
      isDesktopAppInstalled: pending,
      getAgyDesktopStatus: pending,
      listToolInstallations: pending,
      getToolVersions: pending,
    },
  };
});

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: "en", language: "en" },
  }),
}));

vi.mock("@/hooks/useSidebarStatus", () => ({
  useSidebarStatus: () => ({
    appStatus: () => ({ mode: "direct", alert: false }),
    todayCost: 0,
    todayTokens: 0,
    todayRequests: 0,
    todayHitRate: 0,
    authNeedsAttention: false,
  }),
}));

const renderSidebar = (
  settings: Partial<Settings>,
  visibleApps: VisibleApps = DEFAULT_VISIBLE_APPS,
) => {
  const client = createTestQueryClient();
  client.setQueryDefaults(["settings"], { staleTime: Infinity });
  client.setQueryData(["settings"], settings);
  return render(
    <QueryClientProvider client={client}>
      <WebSidebar
        activeApp="claude"
        currentView="providers"
        visibleApps={visibleApps}
        onApp={vi.fn()}
        onView={vi.fn()}
      />
    </QueryClientProvider>,
  );
};

const appsGroupElement = () =>
  document.querySelector<HTMLElement>('[data-tour="apps"]')!;

describe("WebSidebar app ordering", () => {
  beforeEach(() => localStorage.clear());

  it("matches AppsPage order: installed visible apps first in appOrder, then uninstalled visible apps", () => {
    const installedMap = Object.fromEntries(
      APP_IDS.map((id) => [id, id === "pi" || id === "codex"]),
    ) as Record<(typeof APP_IDS)[number], boolean>;
    writeInstalledAppsCache(installedMap);

    const visibleApps: VisibleApps = {
      ...DEFAULT_VISIBLE_APPS,
      "claude-desktop": false,
    };
    const appOrder = ["pi", "codex", "claude"];

    renderSidebar({ appOrder }, visibleApps);

    const appsGroup = appsGroupElement();
    const renderedIds = within(appsGroup)
      .getAllByRole("button")
      .map((button) =>
        button
          .querySelector("[data-app-glyph]")
          ?.getAttribute("data-app-glyph"),
      );

    const baseOrder = orderAppIds(appOrder).filter((id) => visibleApps[id]);
    const expectedOrder = [
      ...baseOrder.filter((id) => installedMap[id]),
      ...baseOrder.filter((id) => !installedMap[id]),
    ];
    expect(renderedIds).toEqual(expectedOrder);
  });

  it("falls back to appOrder when installation status has not been cached yet", () => {
    const appOrder = ["gemini", "codex", "claude"];
    renderSidebar({ appOrder });

    const appsGroup = appsGroupElement();
    const renderedIds = within(appsGroup)
      .getAllByRole("button")
      .map((button) =>
        button
          .querySelector("[data-app-glyph]")
          ?.getAttribute("data-app-glyph"),
      );

    expect(renderedIds).toEqual(orderAppIds(appOrder));
  });

  it("reactively re-orders an already mounted Sidebar when writeInstalledAppsCache updates", () => {
    const appOrder = ["pi", "codex", "claude"];
    renderSidebar({ appOrder });

    const appsGroup = appsGroupElement();
    const getIds = () =>
      within(appsGroup)
        .getAllByRole("button")
        .map((button) =>
          button
            .querySelector("[data-app-glyph]")
            ?.getAttribute("data-app-glyph"),
        );

    expect(getIds()).toEqual(orderAppIds(appOrder));

    const installedMap = Object.fromEntries(
      APP_IDS.map((id) => [id, id === "claude"]),
    ) as Record<(typeof APP_IDS)[number], boolean>;

    act(() => {
      writeInstalledAppsCache(installedMap);
    });

    const baseOrder = orderAppIds(appOrder);
    expect(getIds()).toEqual([
      "claude",
      ...baseOrder.filter((id) => id !== "claude"),
    ]);
  });
});
