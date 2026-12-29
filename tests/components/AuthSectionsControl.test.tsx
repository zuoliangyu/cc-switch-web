import type { ReactNode } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DragEndEvent } from "@dnd-kit/core";
import {
  AuthSectionsControl,
  type AuthSectionsControlProps,
} from "@/components/settings/auth/AuthSectionsControl";
import {
  reorderAuthSections,
  resolveAuthSections,
  toggleAuthSectionHidden,
} from "@/components/settings/auth/authSectionOrder";
import { APP_IDS } from "@/config/appSpecs";
import type { Settings } from "@/types";
import { createTestQueryClient } from "../utils/testQueryClient";

const mocks = vi.hoisted(() => ({
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
  toastError: vi.fn(),
  lastOnDragEnd: null as ((event: DragEndEvent) => void) | null,
}));

vi.mock("@dnd-kit/core", async () => ({
  ...(await vi.importActual<typeof import("@dnd-kit/core")>("@dnd-kit/core")),
  DndContext: ({
    children,
    onDragEnd,
  }: {
    children: ReactNode;
    onDragEnd?: (event: DragEndEvent) => void;
  }) => {
    mocks.lastOnDragEnd = onDragEnd ?? null;
    return <>{children}</>;
  },
}));

vi.mock("@/lib/api", async () => ({
  ...(await vi.importActual<typeof import("@/lib/api")>("@/lib/api")),
  settingsApi: {
    get: () => mocks.getSettings(),
    save: (next: Settings) => mocks.saveSettings(next),
  },
}));

vi.mock("sonner", () => ({
  toast: { error: (...args: unknown[]) => mocks.toastError(...args) },
}));

vi.mock("@/components/providers/forms/AgyOAuthSection", () => ({
  useAgyAccountSupported: () => true,
}));

const onlyVisibleApps = (...shown: string[]): Settings["visibleApps"] =>
  Object.fromEntries(
    APP_IDS.map((app) => [app, shown.includes(app)]),
  ) as Settings["visibleApps"];

const settingsOf = (patch: Partial<Settings>) => patch as Settings;

function renderControl(
  initial: Settings,
  props: AuthSectionsControlProps = {},
) {
  let persisted = initial;
  const queryClient = createTestQueryClient();
  queryClient.setQueryDefaults(["settings"], { staleTime: Infinity });
  queryClient.setQueryData(["settings"], initial);
  mocks.getSettings.mockImplementation(async () => persisted);
  mocks.saveSettings.mockImplementation(async (next: Settings) => {
    persisted = next;
  });
  const utils = render(
    <QueryClientProvider client={queryClient}>
      <AuthSectionsControl {...props} />
    </QueryClientProvider>,
  );
  return {
    ...utils,
    cached: () => queryClient.getQueryData<Settings>(["settings"]),
    persist: (next: Settings) => {
      persisted = next;
    },
  };
}

const open = () =>
  fireEvent.click(screen.getByRole("button", { name: /管理分组/ }));
/** 全局 i18n 用空语言包：按默认文案「显示 {{service}}」插值后的名称 */
const toggle = (service: string) =>
  screen.getByRole("switch", { name: `显示 ${service}` });

describe("authSectionOrder helpers", () => {
  it("omits the hidden list when empty and drops unknown ids", () => {
    expect(toggleAuthSectionHidden(undefined, "github_copilot", false)).toEqual(
      ["github_copilot"],
    );
    expect(
      toggleAuthSectionHidden(["github_copilot", "gone"], "xai_oauth", false),
    ).toEqual(["github_copilot", "xai_oauth"]);
    expect(
      toggleAuthSectionHidden(["github_copilot"], "github_copilot", true),
    ).toBeUndefined();
  });

  it("returns null when nothing moves", () => {
    const order = ["claude_official", "codex_oauth"] as const;
    expect(
      reorderAuthSections(order, "claude_official", "claude_official"),
    ).toBeNull();
    expect(
      reorderAuthSections(order, "kimi_oauth", "claude_official"),
    ).toBeNull();
  });

  it("keeps a section whose app is turned off in its saved slot", () => {
    const resolve = (apps: string[], order?: string[]) =>
      resolveAuthSections({
        visibleApps: onlyVisibleApps(...apps),
        authSectionOrder: order,
        agySupported: true,
      }).orderedEligible.map((section) => section.target);

    const initial = resolve(["claude", "codex", "kimi"]);
    const kimiFirst = reorderAuthSections(initial, "kimi_oauth", initial[0])!;
    // 关掉 Kimi 后对调 Claude 和 ChatGPT，再打开 Kimi：它还在最前面
    const without = resolve(["claude", "codex"], kimiFirst);
    expect(without).not.toContain("kimi_oauth");
    const swapped = reorderAuthSections(
      without,
      "codex_oauth",
      "claude_official",
      kimiFirst,
    )!;
    const restored = resolve(["claude", "codex", "kimi"], swapped);
    expect(restored[0]).toBe("kimi_oauth");
    expect(restored.indexOf("codex_oauth")).toBeLessThan(
      restored.indexOf("claude_official"),
    );
  });

  it("leaves out sections whose apps are disabled, even if still marked visible", () => {
    const targets = (managedApps?: string[]) =>
      resolveAuthSections({
        visibleApps: onlyVisibleApps("claude", "kimi"),
        managedApps,
        agySupported: true,
      }).orderedEligible.map((section) => section.target);
    expect(targets()).toContain("kimi_oauth");
    expect(targets(["claude"])).not.toContain("kimi_oauth");
    expect(targets(["claude"])).toContain("claude_official");
  });

  it("leaves Antigravity out where the server cannot switch its login", () => {
    const targets = (agySupported: boolean) =>
      resolveAuthSections({
        visibleApps: onlyVisibleApps("agy"),
        agySupported,
      }).orderedEligible.map((section) => section.target);
    expect(targets(true)).toEqual(["agy_oauth"]);
    expect(targets(false)).toEqual([]);
  });
});

describe("AuthSectionsControl", () => {
  beforeEach(() => {
    mocks.getSettings.mockReset();
    mocks.saveSettings.mockReset();
    mocks.toastError.mockReset();
    mocks.lastOnDragEnd = null;
  });

  it("renders nothing when no section is eligible", () => {
    const { container } = renderControl(
      settingsOf({ visibleApps: onlyVisibleApps() }),
    );
    expect(container.firstChild).toBeNull();
  });

  it("hides a section, saves it and reports it", async () => {
    const onHideSection = vi.fn();
    const { cached } = renderControl(
      settingsOf({ visibleApps: onlyVisibleApps("claude", "codex", "agy") }),
      { onHideSection },
    );
    open();
    expect(toggle("GitHub Copilot")).toHaveAttribute("aria-checked", "true");
    fireEvent.click(toggle("GitHub Copilot"));
    await waitFor(() =>
      expect(mocks.saveSettings).toHaveBeenCalledWith(
        expect.objectContaining({ hiddenAuthSections: ["github_copilot"] }),
      ),
    );
    expect(cached()?.hiddenAuthSections).toEqual(["github_copilot"]);
    expect(screen.getByText("4/5")).toBeInTheDocument();
    expect(onHideSection).toHaveBeenCalledWith("github_copilot");

    // 重新显示不通知
    fireEvent.click(toggle("GitHub Copilot"));
    await waitFor(() => expect(mocks.saveSettings).toHaveBeenCalledTimes(2));
    expect(onHideSection).toHaveBeenCalledTimes(1);
  });

  it("reorders by dragging and resets", async () => {
    renderControl(
      settingsOf({ visibleApps: onlyVisibleApps("claude", "codex", "agy") }),
    );
    open();
    act(() =>
      mocks.lastOnDragEnd?.({
        active: { id: "agy_oauth" },
        over: { id: "claude_official" },
      } as DragEndEvent),
    );
    await waitFor(() =>
      expect(mocks.saveSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          authSectionOrder: [
            "agy_oauth",
            "claude_official",
            "github_copilot",
            "codex_oauth",
            "xai_oauth",
          ],
        }),
      ),
    );
    fireEvent.click(await screen.findByRole("button", { name: "重置" }));
    await waitFor(() =>
      expect(mocks.saveSettings).toHaveBeenLastCalledWith(
        expect.objectContaining({
          hiddenAuthSections: undefined,
          authSectionOrder: undefined,
        }),
      ),
    );
  });

  it("rolls back and reports a failed save", async () => {
    const { cached } = renderControl(
      settingsOf({ visibleApps: onlyVisibleApps("claude", "codex") }),
    );
    mocks.saveSettings.mockRejectedValueOnce(new Error("disk full"));
    open();
    fireEvent.click(toggle("GitHub Copilot"));
    await waitFor(() => expect(mocks.toastError).toHaveBeenCalled());
    expect(cached()?.hiddenAuthSections).toBeUndefined();
  });

  it("saves rapid toggles one by one on top of what was actually saved", async () => {
    const { cached, persist } = renderControl(
      settingsOf({ visibleApps: onlyVisibleApps("claude", "codex") }),
    );
    const saves: Array<{
      next: Settings;
      resolve: () => void;
      reject: () => void;
    }> = [];
    mocks.saveSettings.mockImplementation(
      (next: Settings) =>
        new Promise<void>((resolve, reject) => {
          saves.push({
            next,
            resolve: () => {
              persist(next);
              resolve();
            },
            reject: () => reject(new Error("first failed")),
          });
        }),
    );
    open();
    fireEvent.click(toggle("GitHub Copilot"));
    fireEvent.click(toggle("ChatGPT"));
    fireEvent.click(toggle("xAI"));
    expect(cached()?.hiddenAuthSections).toEqual([
      "github_copilot",
      "codex_oauth",
      "xai_oauth",
    ]);

    // 第一次没存上：后面的以磁盘上的为底，不会把它带回来
    await waitFor(() => expect(saves).toHaveLength(1));
    await act(async () => saves[0].reject());
    await waitFor(() => expect(saves).toHaveLength(2));
    expect(saves[1].next.hiddenAuthSections).toEqual(["codex_oauth"]);
    await act(async () => saves[1].resolve());
    await waitFor(() => expect(saves).toHaveLength(3));
    await act(async () => saves[2].resolve());
    await waitFor(() =>
      expect(cached()?.hiddenAuthSections).toEqual([
        "codex_oauth",
        "xai_oauth",
      ]),
    );
    expect(mocks.toastError).toHaveBeenCalledTimes(1);
  });
});
