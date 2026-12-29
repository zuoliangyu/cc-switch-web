import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { http, HttpResponse } from "msw";
import { afterEach, describe, expect, it, vi } from "vitest";
import { GeneralSection } from "@/components/settings/sections/GeneralSection";
import { setDensity } from "@/lib/interfacePrefs";
import type { SettingsFormState } from "@/hooks/useSettings";
import { shouldSkipDesktopRestartConfirm } from "@/utils/desktopRestartToast";
import { server } from "../msw/server";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));
vi.mock("@/components/theme-provider", () => ({
  useTheme: () => ({ theme: "system", setTheme: vi.fn() }),
}));
vi.mock("@/components/settings/ThemeSettings", () => ({
  ThemePaletteControl: () => null,
}));
vi.mock("@/components/settings/TerminalSettings", () => ({
  TerminalSelect: () => null,
}));
vi.mock("@/components/usage/ModelTestConfigPanel", () => ({
  ModelTestConfigPanel: () => null,
}));

function renderSection() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <GeneralSection
        settings={{ language: "zh" } as SettingsFormState}
        onAutoSave={vi.fn().mockResolvedValue(true)}
        onOpenApps={vi.fn()}
      />
    </QueryClientProvider>,
  );
}

describe("GeneralSection desktop restart confirmation", () => {
  const name = "settings.confirmDesktopRestart";
  let requests = 0;
  const mockSupported = (supported: boolean) => {
    requests = 0;
    server.use(
      http.post("http://runtime.local/get_desktop_app_status", () => {
        requests += 1;
        return HttpResponse.json({
          supported,
          installed: false,
          running: false,
        });
      }),
    );
  };

  it("toggles the confirmation when this browser can restart desktop apps", async () => {
    mockSupported(true);
    renderSection();
    const toggle = await screen.findByRole("switch", { name });
    expect(toggle).toBeChecked();
    await userEvent.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(shouldSkipDesktopRestartConfirm()).toBe(true);
    await userEvent.click(toggle);
    expect(shouldSkipDesktopRestartConfirm()).toBe(false);
  });

  it("hides the switch for remote access", async () => {
    mockSupported(false);
    renderSection();
    await waitFor(() => expect(requests).toBe(1));
    expect(screen.queryByRole("switch", { name })).not.toBeInTheDocument();
  });
});

describe("GeneralSection interface density", () => {
  afterEach(() => {
    setDensity("compact");
    localStorage.clear();
  });

  it("switches density from the appearance block and remembers it", async () => {
    renderSection();

    const group = screen.getByRole("group", {
      name: "settings.general.density",
    });
    const compact = screen.getByRole("button", {
      name: "settings.general.densityCompact",
    });
    const comfortable = screen.getByRole("button", {
      name: "settings.general.densityComfortable",
    });
    expect(group).toContainElement(comfortable);
    expect(compact).toHaveAttribute("aria-pressed", "true");

    await userEvent.click(comfortable);

    expect(document.documentElement.dataset.density).toBe("comfortable");
    expect(localStorage.getItem("cc-switch-density")).toBe("comfortable");
    expect(comfortable).toHaveAttribute("aria-pressed", "true");
    // Web 用浏览器自带的缩放，不另设缩放档位
    expect(screen.queryByText("settings.general.zoom")).not.toBeInTheDocument();
  });
});
