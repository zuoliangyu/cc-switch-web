import { QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render as plainRender,
  screen,
  waitFor,
} from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { describe, expect, it, vi } from "vitest";
import { WebSidebar } from "@/components/shell/WebSidebar";
import type { Settings, VisibleApps } from "@/types";
import { server } from "../msw/server";
import {
  createTestQueryClient,
  renderWithQueryClient as render,
} from "../utils/testQueryClient";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      (options?.defaultValue as string) ?? key,
    i18n: { resolvedLanguage: "zh", language: "zh" },
  }),
}));

const visibleApps = { claude: true, codex: true } as unknown as VisibleApps;

function renderSidebar(settingsHasUpdate?: boolean) {
  const onView = vi.fn();
  render(
    <WebSidebar
      activeApp="claude"
      currentView="providers"
      visibleApps={visibleApps}
      settingsHasUpdate={settingsHasUpdate}
      onApp={vi.fn()}
      onView={onView}
    />,
  );
  return onView;
}

describe("WebSidebar update dot", () => {
  it("marks the settings entry when a new CC Switch Web version is available", () => {
    const onView = renderSidebar(true);
    const settings = screen.getByRole("button", {
      name: "nav.settingsHasUpdate",
    });
    expect(screen.getByTestId("sidebar-dot-settings")).toBeInTheDocument();
    fireEvent.click(settings);
    expect(onView).toHaveBeenCalledWith("settings");
  });

  it("shows no dot without an update", () => {
    renderSidebar(false);
    expect(
      screen.getByRole("button", { name: "settings.title" }),
    ).toBeInTheDocument();
    expect(screen.queryByTestId("sidebar-dot-settings")).toBeNull();
  });
});

describe("WebSidebar feature switches", () => {
  const renderWith = (
    settings: Partial<Settings>,
    props: Partial<React.ComponentProps<typeof WebSidebar>> = {},
  ) => {
    const client = createTestQueryClient();
    client.setQueryDefaults(["settings"], { staleTime: Infinity });
    client.setQueryData(["settings"], settings);
    plainRender(
      <QueryClientProvider client={client}>
        <WebSidebar
          activeApp="claude"
          currentView="providers"
          visibleApps={visibleApps}
          onApp={vi.fn()}
          onView={vi.fn()}
          {...props}
        />
      </QueryClientProvider>,
    );
  };
  const entry = (anchor: string) =>
    document.querySelector(`[data-tour="nav-${anchor}"]`);

  it("drops the entries of features that are turned off, and only those", () => {
    renderWith({ disabledFeatures: ["mcp", "usage", "auth", "routing"] });
    for (const off of ["mcp", "usage", "auth"]) {
      expect(entry(off), off).toBeNull();
    }
    for (const on of ["skills", "plugins", "prompts", "sessions"]) {
      expect(entry(on), on).not.toBeNull();
    }
    // 应用页和设置关不掉：功能要从那里重新打开
    expect(entry("apps")).not.toBeNull();
    expect(entry("settings")).not.toBeNull();
  });

  it("follows the choices being made in the tour before they are saved", () => {
    renderWith(
      { disabledFeatures: ["mcp"] },
      { previewDisabledFeatures: ["skills"] },
    );
    expect(entry("mcp")).not.toBeNull();
    expect(entry("skills")).toBeNull();
  });

  it("keeps the auth center entry while its page is open", () => {
    renderWith({ disabledFeatures: ["auth"] }, { currentView: "accounts" });
    expect(entry("auth")).not.toBeNull();
  });

  it("brings the auth center entry back when an account must sign in again", async () => {
    server.use(
      http.post("http://runtime.local/auth_get_status", async ({ request }) => {
        const { authProvider } = (await request.json()) as {
          authProvider: string;
        };
        const expired = authProvider === "codex_oauth";
        return HttpResponse.json({
          provider: authProvider,
          authenticated: expired,
          default_account_id: null,
          accounts: expired
            ? [
                {
                  id: "acc",
                  provider: authProvider,
                  login: "someone@example.com",
                  avatar_url: null,
                  authenticated_at: 0,
                  is_default: true,
                  requires_reauth: true,
                },
              ]
            : [],
        });
      }),
    );
    renderWith({ disabledFeatures: ["auth"] });
    expect(entry("auth")).toBeNull();
    await waitFor(() => expect(entry("auth")).not.toBeNull());
  });
});

describe("WebSidebar onboarding anchors", () => {
  it("carries the upstream tour anchors on the app list and nav items", () => {
    renderSidebar();
    for (const anchor of [
      "apps",
      "nav-mcp",
      "nav-skills",
      "nav-plugins",
      "nav-prompts",
      "nav-sessions",
      "nav-usage",
      "nav-auth",
      "nav-apps",
      "nav-settings",
    ]) {
      expect(
        document.querySelectorAll(`[data-tour="${anchor}"]`),
        anchor,
      ).toHaveLength(1);
    }
    // 应用列表整组圈：两个可见应用都在锚点里
    expect(
      document.querySelector('[data-tour="apps"]')?.querySelectorAll("button"),
    ).toHaveLength(2);
  });
});
