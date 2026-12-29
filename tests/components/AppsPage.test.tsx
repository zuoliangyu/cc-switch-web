import {
  act,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DragEndEvent } from "@dnd-kit/core";
import { APP_IDS } from "@/config/appSpecs";
import type {
  ToolInstallationReport,
  ToolUninstallCandidate,
} from "@/lib/api/settings";
import { emitRuntimeEvent } from "../msw/runtimeMocks";
import { waitForOverlayTransition } from "../utils/overlayTransition";
import { createTestQueryClient } from "../utils/testQueryClient";
import {
  candidate,
  card,
  deferred,
  isReady,
  manageInstallations,
  missing,
  mocks,
  mockToolInstallations,
  mountApps,
  onHost,
  openInstallCommands,
  openUninstall,
  openUninstallCommands,
  outdated,
  renderApps,
  report,
  rowApps,
  rowMenu,
  uninstallPlan,
  updateAllButton,
  updateButton,
  upgraded,
  type ToolVersions,
} from "./appsPageTestHelpers";

describe("AppsPage concurrent CLI upgrades", () => {
  beforeEach(() => {
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => report(tool)),
    );
  });

  it("offers a first Step Code install without an anchored update command", async () => {
    const host = onHost("macos");
    try {
      missing.add("step");
      mocks.getToolInstallationReports.mockImplementation(
        async (tools: string[]) =>
          tools.map((tool) =>
            report(
              tool,
              tool === "step"
                ? { unmanaged: true, command: "", anchored: false }
                : {},
            ),
          ),
      );
      await renderApps();
      fireEvent.click(
        card("Step Code").getByRole("button", { name: "settings.toolInstall" }),
      );
      expect(
        await screen.findByRole("button", {
          name: "settings.toolInstall curl",
        }),
      ).toBeEnabled();
    } finally {
      host.mockRestore();
    }
  });

  it("groups apps into installed and not installed sections", async () => {
    missing.add("codex");
    await renderApps();
    const installed = within(
      screen.getByRole("region", { name: "appsPage.sectionInstalled" }),
    );
    const notInstalled = within(
      screen.getByRole("region", { name: "appsPage.sectionNotInstalled" }),
    );
    expect(installed.getByText("Claude Code")).toBeInTheDocument();
    expect(installed.getByText("Claude Desktop")).toBeInTheDocument();
    expect(installed.queryByText("Codex")).toBeNull();
    expect(notInstalled.getByText("Codex")).toBeInTheDocument();
    expect(notInstalled.queryByText("Claude Code")).toBeNull();
  });

  it("orders rows by the saved app order within each section", async () => {
    missing.add("codex").add("hermes");
    mocks.settings = {
      appOrder: [
        "hermes",
        "gemini",
        "claude",
        "claude-desktop",
        "codex",
        ...APP_IDS.filter(
          (app) =>
            !["hermes", "gemini", "claude", "claude-desktop", "codex"].includes(
              app,
            ),
        ),
      ],
    };
    await renderApps();
    expect(rowApps("appsPage.sectionInstalled").slice(0, 4)).toEqual([
      "gemini",
      "claude",
      "claude-desktop",
      "grokbuild",
    ]);
    expect(rowApps("appsPage.sectionNotInstalled")).toEqual([
      "hermes",
      "codex",
    ]);
    // 只有已安装的能拖
    expect(
      within(
        screen.getByRole("region", { name: "appsPage.sectionInstalled" }),
      ).getAllByRole("button", { name: "appsPage.dragHandle" }),
    ).toHaveLength(APP_IDS.length - 2);
    expect(
      within(
        screen.getByRole("region", { name: "appsPage.sectionNotInstalled" }),
      ).queryByRole("button", { name: "appsPage.dragHandle" }),
    ).toBeNull();
  });

  // 上游 922faa60：WorkBuddy / ZCode 装了没打开过时还没有配置文件，应用本体在也算已安装
  it.each([
    ["zcode", "ZCode"],
    ["workbuddy", "WorkBuddy"],
  ])(
    "groups %s as installed when the app is there but was never opened",
    async (app, name) => {
      const missingConfig = { exists: false, path: "" };
      if (app === "zcode") {
        mocks.getZCodeConfigStatus.mockResolvedValue(missingConfig);
      } else {
        mocks.getWorkBuddyConfigStatus.mockResolvedValue(missingConfig);
      }
      await renderApps();
      await waitFor(() =>
        expect(rowApps("appsPage.sectionInstalled")).toContain(app),
      );
      expect(
        await card(name).findByText("appsPage.desktopNotConnected"),
      ).toBeInTheDocument();
      expect(mocks.isDesktopAppInstalled).toHaveBeenCalledWith(
        ...(app === "workbuddy" ? [app, "cn"] : [app]),
      );
    },
  );

  it.each(["zcode", "workbuddy"])(
    "puts %s under not installed only when neither the app nor its config is found",
    async (app) => {
      mocks.isDesktopAppInstalled.mockResolvedValue(false);
      const missingConfig = { exists: false, path: "" };
      if (app === "zcode") {
        mocks.getZCodeConfigStatus.mockResolvedValue(missingConfig);
      } else {
        mocks.getWorkBuddyConfigStatus.mockResolvedValue(missingConfig);
      }
      await renderApps();
      await waitFor(() =>
        expect(rowApps("appsPage.sectionNotInstalled")).toEqual([app]),
      );
    },
  );

  it("groups Claude Desktop by whether it is installed, not whether it is connected", async () => {
    missing.add("codex");
    mocks.desktopStatus = {
      supported: true,
      installed: true,
      configured: false,
    };
    await renderApps();
    expect(rowApps("appsPage.sectionInstalled")).toContain("claude-desktop");
    expect(
      card("Claude Desktop").getByText("appsPage.desktopNotConnected"),
    ).toBeInTheDocument();
  });

  it("shows the signed Claude Desktop bundle separately from Claude Code", async () => {
    missing.add("claude");
    mocks.getOfficialClaudeDesktopInstallation.mockResolvedValue({
      path: "/Applications/Claude.app",
      version: "1.2.3",
    });
    await renderApps();
    expect(
      await card("Claude Desktop").findByText("1.2.3"),
    ).toBeInTheDocument();
    expect(
      card("Claude Desktop").getByText("/Applications/Claude.app"),
    ).toBeInTheDocument();
    expect(
      card("Claude Desktop").queryByRole("button", {
        name: "settings.toolUpdate",
      }),
    ).toBeNull();
    expect(rowApps("appsPage.sectionNotInstalled")).toContain("claude");
  });

  it.each([
    ["macos", "https://claude.com/download"],
    ["windows", "https://claude.com/download"],
    ["linux", "https://code.claude.com/docs/en/desktop-linux#install"],
  ] as const)(
    "opens Claude Desktop install options from its app row on %s",
    async (os, downloadUrl) => {
      const host = onHost(os);
      try {
        mocks.desktopStatus = {
          supported: true,
          installed: false,
          configured: false,
        };
        await renderApps();
        expect(rowApps("appsPage.sectionNotInstalled")).toEqual([
          "claude-desktop",
        ]);
        fireEvent.click(
          card("Claude Desktop").getByRole("button", {
            name: "settings.toolInstall",
          }),
        );
        const dialog = within(screen.getByRole("dialog"));
        expect(
          dialog.getByRole("heading", { name: "Claude Desktop" }),
        ).toBeVisible();
        await waitFor(() => {
          fireEvent.click(
            dialog.getByRole("button", {
              name: "appsPage.installOfficialSite",
            }),
          );
          expect(mocks.openExternal).toHaveBeenLastCalledWith(downloadUrl);
        });
        expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
      } finally {
        host.mockRestore();
      }
    },
  );

  it("orders each installation section by APP_IDS by default", async () => {
    missing.add("opencode").add("codex");
    await renderApps();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionInstalled")).toEqual(
        APP_IDS.filter((app) => !missing.has(app)),
      ),
    );
    expect(rowApps("appsPage.sectionNotInstalled")).toEqual([
      "codex",
      "opencode",
    ]);
  });

  it("refreshes Claude Desktop after another page invalidates its shared status query", async () => {
    const { AppsPage } = await import("@/components/apps/AppsPage");
    const { CLAUDE_DESKTOP_STATUS_QUERY_KEY } =
      await import("@/lib/query/queries");
    const client = createTestQueryClient();
    mocks.desktopStatus = {
      supported: true,
      installed: true,
      configured: false,
    };
    render(
      <QueryClientProvider client={client}>
        <AppsPage />
      </QueryClientProvider>,
    );
    await waitFor(() =>
      expect(
        card("Claude Desktop").getByText("appsPage.desktopNotConnected"),
      ).toBeInTheDocument(),
    );
    mocks.desktopStatus = { ...mocks.desktopStatus, configured: true };
    await act(async () => {
      await client.invalidateQueries({
        queryKey: CLAUDE_DESKTOP_STATUS_QUERY_KEY,
      });
    });
    await waitFor(() =>
      expect(
        card("Claude Desktop").getByText("appsPage.desktopConnected"),
      ).toBeInTheDocument(),
    );
  });

  it("lets users apply alphabetical order via the header menu", async () => {
    mocks.settings = {
      appOrder: ["workbuddy", ...APP_IDS.filter((app) => app !== "workbuddy")],
    };
    const user = userEvent.setup();
    await renderApps();
    await user.click(
      screen.getByRole("button", { name: "appsPage.moreActions" }),
    );
    await user.click(
      await screen.findByRole("menuitem", { name: "appsPage.sortByName" }),
    );
    expect(mocks.autoSaveSettings).toHaveBeenCalledWith({
      appOrder: [
        "agy",
        "claude",
        "claude-desktop",
        "codebuddy",
        "codex",
        "dsh",
        "gemini",
        "copilot",
        "grokbuild",
        "hermes",
        "kimi",
        "mcode",
        "omp",
        "openclaw",
        "opencode",
        "pi",
        "qoder",
        "stepcode",
        "workbuddy",
        "zcode",
      ],
    });
  });

  it("refreshes desktop installation status with the Apps page refresh", async () => {
    mocks.desktopStatus = {
      supported: true,
      installed: false,
      configured: false,
    };
    mocks.isDesktopAppInstalled.mockImplementation(
      async (app?: string) => app !== "workbuddy",
    );
    mocks.getWorkBuddyConfigStatus.mockResolvedValue({
      exists: false,
      path: "/home/me/.workbuddy",
    });
    await renderApps();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionNotInstalled")).toEqual([
        "claude-desktop",
        "workbuddy",
      ]),
    );
    mocks.desktopStatus = {
      supported: true,
      installed: true,
      configured: false,
    };
    mocks.isDesktopAppInstalled.mockResolvedValue(true);
    fireEvent.click(
      screen.getByRole("button", { name: "appsPage.checkUpdates" }),
    );
    // 都装好后只剩一组，分组标题收起
    await waitFor(() =>
      expect(
        screen.queryByRole("region", { name: "appsPage.sectionNotInstalled" }),
      ).toBeNull(),
    );
    for (const name of ["Claude Desktop", "WorkBuddy"]) {
      expect(
        card(name).queryByRole("button", { name: "settings.toolInstall" }),
      ).toBeNull();
    }
  });

  it("shows the verified npm package version even when the CLI cannot run", async () => {
    mocks.listToolInstallations.mockResolvedValue([]);
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((info) =>
        info.name === "claude"
          ? {
              ...info,
              version: null,
              installed_but_broken: true,
              error: "Error: missing optional dependency",
            }
          : info,
      ),
    );
    mocks.getToolInstallationReports.mockImplementation(
      async (tools: string[]) =>
        tools.map((tool) =>
          report(
            tool,
            tool === "claude"
              ? {
                  package_version: "2.1.318",
                  installs: [
                    {
                      path: "/opt/homebrew/bin/claude",
                      version: null,
                      runnable: false,
                      error: "Error: missing optional dependency",
                      source: "npm",
                      is_path_default: true,
                    },
                  ],
                }
              : {},
          ),
        ),
    );
    await renderApps();
    expect(await card("Claude Code").findByText("2.1.318")).toBeInTheDocument();
    expect(card("Claude Code").getByText("npm")).toBeInTheDocument();
    expect(
      card("Claude Code").getByText("appsPage.notRunnable"),
    ).toBeInTheDocument();
  });

  it("does not render installSourceUnknown on the main row when source is system", async () => {
    mockToolInstallations("claude", [
      candidate(null, { source: "system", path: "C:/custom/claude.exe" }),
    ]);
    await renderApps();
    const claude = card("Claude Code");
    expect(await claude.findByText("C:/custom/claude.exe")).toBeInTheDocument();
    expect(claude.queryByText("appsPage.installSourceUnknown")).toBeNull();
  });

  it("saves the new order when a row is dropped onto another in its section", async () => {
    await renderApps();
    // jsdom 不做布局，算不出拖动落点：直接调各组 DndContext 收到的 onDragEnd
    const onDragEnd = mocks.dragEndHandlers.at(-1);
    expect(onDragEnd).toBeDefined();
    act(() => {
      onDragEnd?.({
        active: { id: "claude" },
        over: { id: "codex" },
      } as unknown as DragEndEvent);
    });
    const next = [
      "claude-desktop",
      "codex",
      "claude",
      ...APP_IDS.filter(
        (app) => !["claude", "claude-desktop", "codex"].includes(app),
      ),
    ];
    expect(mocks.updateSettings).toHaveBeenCalledWith({ appOrder: next });
    expect(mocks.autoSaveSettings).toHaveBeenCalledWith({ appOrder: next });
  });

  it("offers uninstall for installed tools and keeps missing tools installable", async () => {
    missing.add("codex");
    await renderApps();
    expect(
      card("Claude Code").getByRole("button", {
        name: "appsPage.rowMoreActions",
      }),
    ).toBeEnabled();
    expect(
      card("OpenCode").getByRole("button", { name: "appsPage.rowMoreActions" }),
    ).toBeEnabled();
    expect(
      card("Codex").queryByRole("button", { name: "appsPage.rowMoreActions" }),
    ).toBeNull();
    expect(
      card("Codex").getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
  });

  // 上游 eda410e5：从应用的「配置目录」进设置 → 应用配置并定位到它；Web 的入口在行尾「⋯」里
  it("opens the app's configuration directory from the row menu", async () => {
    missing.add("codex");
    const onOpenAppConfig = vi.fn();
    await renderApps({ onOpenAppConfig });
    const user = userEvent.setup();

    // 没装的应用也能去改配置目录
    await user.click(rowMenu("Codex"));
    await user.click(
      await screen.findByRole("menuitem", { name: "appPage.configDirectory" }),
    );
    expect(onOpenAppConfig).toHaveBeenCalledWith("codex");
    expect(
      screen.queryByRole("menuitem", { name: "settings.toolUninstall" }),
    ).toBeNull();
  });

  it("shows the selected path and command while retaining the resolved target for uninstall validation", async () => {
    const pending = deferred<ToolUninstallCandidate[]>();
    mocks.prepareToolUninstall.mockReturnValueOnce(pending.promise);
    await renderApps();
    await openUninstall("Claude Code");
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByRole("status")).toHaveTextContent(
      "settings.toolUninstallPreparing",
    );
    expect(
      dialog.queryByRole("button", { name: "settings.toolUninstall" }),
    ).toBeNull();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    const plan = {
      ...uninstallPlan("claude"),
      real_path: "C:/Users/me/.local/share/claude/versions/2.0.0",
      native: true,
    };
    await act(async () => pending.resolve([candidate(plan)]));
    expect(dialog.getByText(plan.path)).toBeInTheDocument();
    expect(dialog.queryByText(plan.real_path)).not.toBeInTheDocument();
    expect(dialog.getByText(plan.command)).toBeInTheDocument();
    expect(
      dialog.getByText("settings.toolUninstallNativeHint"),
    ).toBeInTheDocument();
    expect(mocks.prepareToolUninstall).toHaveBeenCalledWith("claude", {});
    fireEvent.click(
      dialog.getByRole("button", { name: "settings.toolUninstall" }),
    );
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
        ["claude"],
        "uninstall",
        {},
        plan,
      ),
    );
  });

  it("offers only manual uninstall when a plan cannot be prepared", async () => {
    mocks.prepareToolUninstall.mockRejectedValueOnce(
      new Error("Unverified Homebrew owner: mise"),
    );
    await renderApps();
    await openUninstall("Codex");
    const dialog = within(screen.getByRole("dialog"));
    expect(await dialog.findByRole("alert")).toHaveTextContent(
      "settings.toolUninstallManualRequired",
    );
    expect(
      dialog.getByText("Unverified Homebrew owner: mise"),
    ).toBeInTheDocument();
    expect(
      dialog.queryByRole("button", { name: "settings.toolUninstall" }),
    ).toBeNull();
    fireEvent.click(
      dialog.getByRole("button", { name: "settings.manualUninstallCommands" }),
    );
    expect(
      screen.getByRole("heading", { name: "settings.manualUninstallCommands" }),
    ).toBeInTheDocument();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
  });

  it("lists every installation and uninstalls only the one the user picks", async () => {
    const native = {
      ...uninstallPlan("grok"),
      path: "/Users/me/.grok/bin/grok",
      real_path: "/Users/me/.grok/bin/grok-1.0.50",
      command:
        "rm -- '/Users/me/.grok/bin/grok' '/Users/me/.grok/bin/grok-1.0.50'",
      native: true,
    };
    const npm = {
      ...uninstallPlan("grok"),
      path: "/Users/me/.nvm/versions/node/v22/bin/grok",
      command:
        "npm uninstall -g --prefix /Users/me/.nvm/versions/node/v22 @xai-official/grok",
    };
    mocks.prepareToolUninstall.mockResolvedValueOnce([
      candidate(native, { version: "1.0.50" }),
      candidate(npm, {
        version: "1.0.50",
        source: "nvm",
        is_path_default: false,
        reinstalled_by_updater: true,
      }),
      candidate(null, {
        path: "/opt/tools/grok",
        version: "0.9.0",
        is_path_default: false,
        unavailable_reason:
          "Cannot automatically uninstall Grok Build at /opt/tools/grok.",
      }),
    ]);
    await renderApps();
    await openUninstall("Grok Build");
    const dialog = within(screen.getByRole("dialog"));
    const npmRadio = await dialog.findByRole("radio", { name: npm.path });
    const nativeRadio = dialog.getByRole("radio", { name: native.path });
    const manualRadio = dialog.getByRole("radio", { name: "/opt/tools/grok" });
    expect(nativeRadio).not.toBeChecked();
    expect(npmRadio).not.toBeChecked();
    expect(manualRadio).toBeDisabled();
    expect(
      dialog.getByText(
        "Cannot automatically uninstall Grok Build at /opt/tools/grok.",
      ),
    ).toBeInTheDocument();
    expect(
      dialog.getByText("settings.toolUninstallReinstalledByUpdater"),
    ).toBeInTheDocument();
    expect(
      dialog.getByRole("button", { name: "settings.manualUninstallCommands" }),
    ).toBeInTheDocument();
    const confirm = dialog.getByRole("button", {
      name: "settings.toolUninstall",
    });
    expect(confirm).toBeDisabled();
    expect(dialog.queryByText(native.command)).toBeNull();

    fireEvent.click(npmRadio);
    expect(dialog.getByText(npm.command)).toBeInTheDocument();
    expect(dialog.queryByText("settings.toolUninstallNativeHint")).toBeNull();
    fireEvent.click(nativeRadio);
    expect(dialog.getByText(native.command)).toBeInTheDocument();
    expect(
      dialog.getByText("settings.toolUninstallNativeHint"),
    ).toBeInTheDocument();
    fireEvent.click(confirm);
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
        ["grok"],
        "uninstall",
        {},
        native,
      ),
    );
  });

  it("discards a cancelled preview instead of showing it for another tool", async () => {
    const first = deferred<ToolUninstallCandidate[]>();
    mocks.prepareToolUninstall.mockReturnValueOnce(first.promise);
    await renderApps();
    await openUninstall("Claude Code");
    fireEvent.click(
      within(screen.getByRole("dialog")).getByRole("button", {
        name: "common.cancel",
      }),
    );
    await openUninstall("Codex");
    const dialog = within(screen.getByRole("dialog"));
    expect(
      await dialog.findByText(uninstallPlan("codex").path),
    ).toBeInTheDocument();
    await act(async () => first.resolve([candidate(uninstallPlan("claude"))]));
    expect(dialog.queryByText(uninstallPlan("claude").path)).toBeNull();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
  });

  it("only offers valid Homebrew formula uninstall commands", async () => {
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((tool) => ({
        ...tool,
        env_type: "linux",
      })),
    );
    const user = userEvent.setup();
    await renderApps();
    const dialog = await openUninstallCommands(user);
    await user.click(dialog.getByRole("button", { name: "Gemini CLI" }));
    expect(dialog.getByText("Linux")).toBeInTheDocument();
    expect(
      dialog.getByText("brew uninstall --formula gemini-cli"),
    ).toBeInTheDocument();
    await user.click(dialog.getByRole("button", { name: "OpenCode" }));
    for (const formula of [
      "opencode",
      "anomalyco/tap/opencode",
      "anomalyco/tap/opencode-v2",
    ]) {
      expect(
        dialog.getByText(`brew uninstall --formula ${formula}`),
      ).toBeInTheDocument();
    }
    for (const app of ["Codex", "Claude Code", "Grok Build"]) {
      await user.click(dialog.getByRole("button", { name: app }));
      expect(dialog.queryByText(/brew uninstall --formula/)).toBeNull();
    }
  });

  it("confirms uninstall, preserves the running task across navigation and refreshes to install", async () => {
    const running = deferred<void>();
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        await running.promise;
        missing.add(tool);
      },
    );
    const view = await renderApps();
    const uninstall = () =>
      card("Claude Code").getByRole("button", {
        name: "appsPage.rowMoreActions",
      });
    await openUninstall("Claude Code");
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    fireEvent.click(
      within(screen.getByRole("dialog")).getByRole("button", {
        name: "common.cancel",
      }),
    );
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    await waitForOverlayTransition();
    await openUninstall("Claude Code");
    fireEvent.click(
      await within(screen.getByRole("dialog")).findByRole("button", {
        name: "settings.toolUninstall",
      }),
    );
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
      ["claude"],
      "uninstall",
      {},
      uninstallPlan("claude"),
    );
    expect(uninstall()).toBeDisabled();
    expect(uninstall()).toHaveAttribute("aria-busy", "true");
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(updateButton("Codex")).toBeEnabled();
    view.unmount();
    await renderApps();
    expect(uninstall()).toBeDisabled();
    expect(uninstall()).toHaveAttribute("aria-busy", "true");
    await act(async () => running.resolve());
    expect(
      card("Claude Code").queryByRole("button", {
        name: "appsPage.rowMoreActions",
      }),
    ).toBeNull();
    expect(
      card("Claude Code").getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
    expect(
      card("Claude Code").getByText("appsPage.notDetected"),
    ).toBeInTheDocument();
    expect(mocks.probeToolInstallations).toHaveBeenCalledWith(["claude"]);
    expect(mocks.success).toHaveBeenCalledOnce();
    expect(mocks.warning).not.toHaveBeenCalled();
  });

  it("keeps uninstall available for a broken installation", async () => {
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      tools.map((name) => ({
        name,
        version: null,
        latest_version: "2.0.0",
        error: "cannot run",
        installed_but_broken: true,
        env_type: "windows",
        wsl_distro: null,
      })),
    );
    await renderApps();
    expect(
      card("Claude Code").getByRole("button", {
        name: "appsPage.rowMoreActions",
      }),
    ).toBeEnabled();
    expect(
      card("Claude Code").queryByRole("button", {
        name: "settings.toolInstall",
      }),
    ).toBeNull();
  });

  it("reports uninstall failure and unlocks the tool for retry", async () => {
    mocks.runToolLifecycleAction.mockRejectedValueOnce(
      new Error("permission denied"),
    );
    const errorLog = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      await renderApps();
      await openUninstall("Claude Code");
      fireEvent.click(
        await within(screen.getByRole("dialog")).findByRole("button", {
          name: "settings.toolUninstall",
        }),
      );
      await waitFor(() =>
        expect(mocks.error).toHaveBeenCalledWith(
          "settings.toolUninstallFailed",
          {
            description: "permission denied",
            closeButton: true,
          },
        ),
      );
      expect(
        card("Claude Code").getByRole("button", {
          name: "appsPage.rowMoreActions",
        }),
      ).toBeEnabled();
      expect(updateButton("Claude Code")).toBeEnabled();
      expect(mocks.success).not.toHaveBeenCalled();
    } finally {
      errorLog.mockRestore();
    }
  });

  it.each(["rejected", "empty"])(
    "warns when uninstall succeeds but installation diagnostics are %s",
    async (result) => {
      const errorLog = vi.spyOn(console, "error").mockImplementation(() => {});
      try {
        await renderApps();
        mocks.runToolLifecycleAction.mockImplementationOnce(async () => {
          missing.add("claude");
          if (result === "rejected") {
            mocks.probeToolInstallations.mockRejectedValueOnce(
              new Error("diagnostics failed"),
            );
          } else {
            mocks.probeToolInstallations.mockResolvedValueOnce([]);
          }
        });
        await openUninstall("Claude Code");
        fireEvent.click(
          await within(screen.getByRole("dialog")).findByRole("button", {
            name: "settings.toolUninstall",
          }),
        );
        await waitFor(() =>
          expect(mocks.warning).toHaveBeenCalledWith(
            "settings.toolUninstallWarningTitle",
            {
              description: "settings.toolUninstallCheckFailed",
              closeButton: true,
            },
          ),
        );
        expect(mocks.error).not.toHaveBeenCalled();
        expect(mocks.success).not.toHaveBeenCalled();
        expect(
          card("Claude Code").getByRole("button", {
            name: "settings.toolInstall",
          }),
        ).toBeEnabled();
      } finally {
        errorLog.mockRestore();
      }
    },
  );

  it.each(["rejected", "empty"])(
    "warns when uninstall succeeds but the status refresh is %s",
    async (result) => {
      const errorLog = vi.spyOn(console, "error").mockImplementation(() => {});
      try {
        await renderApps();
        mocks.runToolLifecycleAction.mockImplementationOnce(async () => {
          if (result === "rejected") {
            mocks.getManagedToolVersions.mockRejectedValueOnce(
              new Error("refresh failed"),
            );
          } else {
            mocks.getManagedToolVersions.mockResolvedValueOnce([]);
          }
        });
        await openUninstall("Claude Code");
        fireEvent.click(
          await within(screen.getByRole("dialog")).findByRole("button", {
            name: "settings.toolUninstall",
          }),
        );
        await waitFor(() =>
          expect(mocks.warning).toHaveBeenCalledWith(
            "settings.toolUninstallWarningTitle",
            {
              description: "settings.toolUninstallCheckFailed",
              closeButton: true,
            },
          ),
        );
        expect(mocks.error).not.toHaveBeenCalled();
        expect(mocks.success).not.toHaveBeenCalled();
        expect(
          card("Claude Code").getByRole("button", {
            name: "appsPage.rowMoreActions",
          }),
        ).toBeEnabled();
      } finally {
        errorLog.mockRestore();
      }
    },
  );

  it.each([
    // Web 端按服务端卸载路径判断平台，与浏览器 UA 无关
    ["C:/tools/hermes.cmd", null, true],
    ["/home/me/.local/bin/hermes", "Ubuntu", false],
    ["/home/me/.local/bin/hermes", null, false],
  ])(
    "warns about Hermes leftovers only on native Windows (%s, %s)",
    async (path, distro, warn) => {
      mocks.prepareToolUninstall.mockResolvedValueOnce([
        candidate({
          ...uninstallPlan("hermes"),
          path,
          real_path: path,
          command: "hermes uninstall --yes",
          wsl_distro: distro,
        }),
      ]);
      mocks.runToolLifecycleAction.mockImplementationOnce(async () => {
        missing.add("hermes");
      });
      await renderApps();
      await openUninstall("Hermes");
      const dialog = within(screen.getByRole("dialog"));
      const confirm = await dialog.findByRole("button", {
        name: "settings.toolUninstall",
      });
      expect(
        dialog.queryByText("settings.toolUninstallHermesWindowsHint") !== null,
      ).toBe(warn);
      expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
      fireEvent.click(confirm);
      await waitFor(() =>
        expect(
          card("Hermes").getByRole("button", {
            name: "settings.toolInstall",
          }),
        ).toBeEnabled(),
      );
      if (warn) {
        expect(mocks.warning).toHaveBeenCalledWith(
          "settings.toolUninstallWarningTitle",
          {
            description: "settings.toolUninstallHermesWindowsHint",
            closeButton: true,
          },
        );
        expect(mocks.success).not.toHaveBeenCalled();
      } else {
        expect(mocks.warning).not.toHaveBeenCalled();
        expect(mocks.success).toHaveBeenCalledOnce();
      }
      expect(mocks.error).not.toHaveBeenCalled();
    },
  );

  it("refreshes the remaining installation after uninstall instead of reporting a broken install", async () => {
    await renderApps();
    mocks.probeToolInstallations.mockResolvedValueOnce([
      report("claude", {
        installs: [
          {
            path: "C:/remaining/claude.exe",
            version: "2.0.0",
            runnable: true,
            error: null,
            source: "system",
            is_path_default: true,
          },
        ],
      }),
    ]);
    await openUninstall("Claude Code");
    fireEvent.click(
      await within(screen.getByRole("dialog")).findByRole("button", {
        name: "settings.toolUninstall",
      }),
    );
    await waitFor(() =>
      expect(mocks.info).toHaveBeenCalledWith(
        "settings.toolUninstallRemaining",
        {
          description: "Claude Code\nappsPage.installSourceUnknown 2.0.0",
          closeButton: true,
        },
      ),
    );
    expect(
      card("Claude Code").getByText("C:/remaining/claude.exe"),
    ).toBeInTheDocument();
    expect(
      card("Claude Code").queryByText("appsPage.installSourceUnknown"),
    ).toBeNull();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitForOverlayTransition();
    await waitFor(() => expect(rowMenu("Claude Code")).toBeEnabled());
    const details = await manageInstallations("Claude Code");
    expect(
      await details.findByRole("button", { name: "settings.toolUninstall" }),
    ).toBeEnabled();
    expect(details.getByText("C:/remaining/claude.exe")).toBeInTheDocument();
    expect(mocks.warning).not.toHaveBeenCalled();
  });

  it("lets different tools preflight and submit together while blocking duplicate clicks", async () => {
    const claudeProbe = deferred<ToolInstallationReport[]>();
    const codexProbe = deferred<ToolInstallationReport[]>();
    const claudeRun = deferred<void>();
    const codexRun = deferred<void>();
    mocks.probeToolInstallations.mockImplementation(([tool]: string[]) =>
      tool === "claude" ? claudeProbe.promise : codexProbe.promise,
    );
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        await (tool === "claude" ? claudeRun.promise : codexRun.promise);
        upgraded.add(tool);
      },
    );
    await renderApps();

    fireEvent.click(updateButton("Claude Code"));
    fireEvent.click(updateButton("Claude Code"));
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(updateButton("Codex")).toBeEnabled();
    fireEvent.click(updateButton("Codex"));
    expect(mocks.probeToolInstallations.mock.calls).toEqual([
      [["claude"], false, undefined, true],
      [["codex"], false, undefined, true],
    ]);

    await act(async () => {
      claudeProbe.resolve([report("claude")]);
      codexProbe.resolve([report("codex")]);
    });
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(2);
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(updateButton("Codex")).toBeDisabled();
    expect(updateButton("Gemini CLI")).toBeEnabled();

    await act(async () => codexRun.resolve());
    expect(isReady("Codex")).toBe(true);
    expect(updateButton("Claude Code")).toBeDisabled();
    await act(async () => claudeRun.resolve());
    expect(isReady("Claude Code")).toBe(true);
    expect(mocks.success).toHaveBeenCalledTimes(2);
  });

  it("submits the remaining tools while a single upgrade is already running", async () => {
    const runs = new Map(
      ["claude", "codex", "gemini"].map((name) => [name, deferred<void>()]),
    );
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        await runs.get(tool)!.promise;
        upgraded.add(tool);
      },
    );
    await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1),
    );
    const updateAll = updateAllButton();
    expect(updateAll).toBeEnabled();
    fireEvent.click(updateAll);
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(3),
    );
    expect(mocks.probeToolInstallations).toHaveBeenNthCalledWith(
      2,
      ["codex", "gemini"],
      false,
      undefined,
      true,
    );
    expect(
      mocks.runToolLifecycleAction.mock.calls.map(([tools]) => tools),
    ).toEqual([["claude"], ["codex"], ["gemini"]]);

    await act(async () => {
      runs.get("gemini")!.resolve();
      runs.get("codex")!.resolve();
    });
    expect(isReady("Gemini CLI")).toBe(true);
    expect(isReady("Codex")).toBe(true);
    expect(updateButton("Claude Code")).toBeDisabled();
    await act(async () => runs.get("claude")!.resolve());
  });

  it("restores an ongoing upgrade after remount and receives its completion", async () => {
    const running = deferred<void>();
    mocks.runToolLifecycleAction.mockImplementationOnce(async () => {
      await running.promise;
      upgraded.add("claude");
    });
    const actionButton = () => updateButton("Claude Code");
    const view = await renderApps();
    fireEvent.click(actionButton());
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1),
    );
    view.unmount();
    await renderApps();
    const versionChecks = mocks.getManagedToolVersions.mock.calls.length;
    expect(actionButton()).toBeDisabled();
    expect(actionButton()).toHaveAttribute("aria-busy", "true");
    expect(updateButton("Codex")).toBeEnabled();
    fireEvent.click(actionButton());
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(versionChecks);
    expect(mocks.info).not.toHaveBeenCalled();
    expect(mocks.error).not.toHaveBeenCalled();
    expect(mocks.warning).not.toHaveBeenCalled();
    expect(mocks.success).not.toHaveBeenCalled();

    await act(async () => running.resolve());
    expect(isReady("Claude Code")).toBe(true);
    expect(
      screen.getByRole("button", { name: "appsPage.checkUpdates" }),
    ).toBeEnabled();
    expect(mocks.success).toHaveBeenCalledTimes(1);
  });

  it("shows an informational toast when the backend reports an ongoing upgrade", async () => {
    mocks.runToolLifecycleAction.mockRejectedValueOnce(
      "TOOL_ACTION_IN_PROGRESS",
    );
    await renderApps();
    const versionChecks = mocks.getManagedToolVersions.mock.calls.length;
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() =>
      expect(mocks.info).toHaveBeenCalledWith("settings.toolActionInProgress", {
        description: "settings.toolActionInProgressDetail",
        closeButton: true,
      }),
    );
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(versionChecks);
    expect(mocks.error).not.toHaveBeenCalled();
    expect(mocks.warning).not.toHaveBeenCalled();
    expect(mocks.success).not.toHaveBeenCalled();
  });

  it("ignores a late probe from the old page after the remounted page upgrades a tool", async () => {
    const stale = deferred<ToolVersions>();
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    let holdNextClaude = false;
    let oldResult: ToolVersions = [];
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) => {
      if (holdNextClaude && tools.includes("claude")) {
        holdNextClaude = false;
        oldResult = await getVersions(tools);
        return stale.promise;
      }
      return getVersions(tools);
    });
    // 上游 6e02dfff：重挂会复用进行中的全量探测，所以晚到的旧结果来自旧页面手动「检查更新」
    const { TOOL_NAMES } = await import("@/components/apps/useToolManagement");
    const view = await renderApps();
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
      TOOL_NAMES.length,
    );

    holdNextClaude = true;
    fireEvent.click(
      within(view.container).getByRole("button", {
        name: "appsPage.checkUpdates",
      }),
    );
    await waitFor(() =>
      expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
        TOOL_NAMES.length * 2,
      ),
    );

    view.unmount();
    const remounted = await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() => expect(isReady("Claude Code")).toBe(true));

    await act(async () => stale.resolve(oldResult));
    expect(isReady("Claude Code")).toBe(true);
    expect(card("Claude Code").queryByText("1.0.0")).not.toBeInTheDocument();
    remounted.unmount();
    await renderApps();
    expect(isReady("Claude Code")).toBe(true);
  });

  it("preserves WSL execution and refresh parameters when confirming a mixed batch after remount", async () => {
    const preflight = deferred<ToolInstallationReport[]>();
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((tool) =>
        tool.name === "claude"
          ? { ...tool, env_type: "wsl", wsl_distro: "Ubuntu" }
          : tool,
      ),
    );
    mocks.probeToolInstallations.mockImplementationOnce(
      () => preflight.promise,
    );
    const scrollIntoView = Object.getOwnPropertyDescriptor(
      HTMLElement.prototype,
      "scrollIntoView",
    );
    Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
      configurable: true,
      value: vi.fn(),
    });
    try {
      const user = userEvent.setup();
      const view = await renderApps();
      await user.click(card("Claude Code").getAllByRole("combobox")[0]);
      await user.click(screen.getByRole("option", { name: "bash" }));
      await waitFor(() => expect(updateButton("Claude Code")).toBeEnabled());
      await user.click(card("Claude Code").getAllByRole("combobox")[1]);
      await user.click(screen.getByRole("option", { name: "-lic" }));
      await waitFor(() => expect(updateButton("Claude Code")).toBeEnabled());
      fireEvent.click(updateAllButton());
      view.unmount();
      // WSL tools do not request confirmation themselves; a native tool in
      // the same batch can hold the whole batch pending confirmation.
      await act(async () =>
        preflight.resolve([
          report("claude"),
          report("codex", { needs_confirmation: true }),
          report("gemini"),
        ]),
      );
      await renderApps();
      mocks.getManagedToolVersions.mockClear();
      fireEvent.click(
        screen.getByRole("button", { name: "settings.toolUpgradeConfirmBtn" }),
      );
      await waitFor(() => expect(mocks.success).toHaveBeenCalledTimes(1));
      const preferences = {
        claude: { wslShell: "bash", wslShellFlag: "-lic" },
      };
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
        ["claude"],
        "update",
        preferences,
      );
      expect(mocks.getManagedToolVersions).toHaveBeenCalledWith(
        ["claude"],
        preferences,
      );
    } finally {
      if (scrollIntoView) {
        Object.defineProperty(
          HTMLElement.prototype,
          "scrollIntoView",
          scrollIntoView,
        );
      } else {
        Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
      }
    }
  });

  it("preserves batch progress across remounts and updates each completed tool", async () => {
    const runs = new Map(
      ["claude", "codex", "gemini"].map((name) => [name, deferred<void>()]),
    );
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        await runs.get(tool)!.promise;
        upgraded.add(tool);
      },
    );
    const view = await renderApps();
    fireEvent.click(updateAllButton());
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(3),
    );
    view.unmount();
    await act(async () => runs.get("codex")!.resolve());
    await renderApps();
    const updateAll = updateAllButton();
    expect(updateAll).toBeDisabled();
    expect(updateAll).toHaveAttribute("aria-busy", "true");
    expect(isReady("Codex")).toBe(true);
    expect(updateButton("Claude Code")).toHaveAttribute("aria-busy", "true");
    expect(updateButton("Gemini CLI")).toBeDisabled();

    await act(async () => runs.get("gemini")!.resolve());
    expect(isReady("Gemini CLI")).toBe(true);
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(updateAll).toHaveAttribute("aria-busy", "true");
    await act(async () => runs.get("claude")!.resolve());
    expect(isReady("Claude Code")).toBe(true);
    // 全部升级完、没有可升级的了：按钮收起
    expect(
      screen.queryByRole("button", { name: /settings\.updateAllTools/ }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "appsPage.checkUpdates" }),
    ).toBeEnabled();
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(3);
    expect(mocks.success).toHaveBeenCalledTimes(1);
  });

  it("preserves preflight and its confirmation when navigating away and back", async () => {
    const preflight = deferred<ToolInstallationReport[]>();
    mocks.probeToolInstallations.mockImplementationOnce(
      () => preflight.promise,
    );
    const view = await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    view.unmount();
    const remounted = await renderApps();
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(updateButton("Claude Code")).toHaveAttribute("aria-busy", "true");
    expect(mocks.probeToolInstallations).toHaveBeenCalledTimes(1);
    await act(async () =>
      preflight.resolve([report("claude", { needs_confirmation: true })]),
    );
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    remounted.unmount();
    await renderApps();
    expect(
      within(screen.getByRole("dialog")).getByText("Claude Code"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "common.cancel" }));
    expect(updateButton("Claude Code")).toBeEnabled();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() => expect(isReady("Claude Code")).toBe(true));
  });

  it("unlocks a failed background task after remount so it can be retried", async () => {
    const running = deferred<void>();
    mocks.runToolLifecycleAction.mockImplementationOnce(() => running.promise);
    const errorLog = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      const view = await renderApps();
      fireEvent.click(updateButton("Claude Code"));
      await waitFor(() =>
        expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1),
      );
      view.unmount();
      await renderApps();
      expect(updateButton("Claude Code")).toBeDisabled();
      await act(async () => running.reject(new Error("installer failed")));
      expect(updateButton("Claude Code")).toBeEnabled();
      expect(mocks.error).toHaveBeenCalledWith("settings.toolActionFailed", {
        description: "installer failed",
        closeButton: true,
      });
      fireEvent.click(updateButton("Claude Code"));
      await waitFor(() => expect(isReady("Claude Code")).toBe(true));
    } finally {
      errorLog.mockRestore();
    }
  });

  it("does not report success or failure when all requested tools are already running", async () => {
    mocks.runToolLifecycleAction.mockRejectedValue("TOOL_ACTION_IN_PROGRESS");
    await renderApps();
    const versionChecks = mocks.getManagedToolVersions.mock.calls.length;
    fireEvent.click(updateAllButton());
    await waitFor(() => expect(mocks.info).toHaveBeenCalledTimes(3));
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(versionChecks);
    expect(mocks.success).not.toHaveBeenCalled();
    expect(mocks.warning).not.toHaveBeenCalled();
    expect(mocks.error).not.toHaveBeenCalled();
  });

  it("completes other tools without counting an ongoing task as a failure", async () => {
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        if (tool === "claude") throw "TOOL_ACTION_IN_PROGRESS";
        upgraded.add(tool);
      },
    );
    await renderApps();
    fireEvent.click(updateAllButton());
    await waitFor(() => expect(mocks.success).toHaveBeenCalledTimes(1));
    expect(mocks.info).toHaveBeenCalledTimes(1);
    expect(isReady("Codex")).toBe(true);
    expect(isReady("Gemini CLI")).toBe(true);
    expect(mocks.warning).not.toHaveBeenCalled();
    expect(mocks.error).not.toHaveBeenCalled();
  });

  it("keeps genuine failures in the batch summary while excluding ongoing tasks", async () => {
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        if (tool === "claude") throw "TOOL_ACTION_IN_PROGRESS";
        if (tool === "codex") throw new Error("installer failed");
        upgraded.add(tool);
      },
    );
    const errorLog = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      await renderApps();
      fireEvent.click(updateAllButton());
      await waitFor(() =>
        expect(mocks.warning).toHaveBeenCalledWith(
          "settings.toolActionPartial",
          { description: "Codex: installer failed", closeButton: true },
        ),
      );
      expect(mocks.info).toHaveBeenCalledTimes(1);
      expect(mocks.success).not.toHaveBeenCalled();
      expect(mocks.error).not.toHaveBeenCalled();
      expect(errorLog).toHaveBeenCalledTimes(1);
    } finally {
      errorLog.mockRestore();
    }
  });

  it("releases a failed tool for retry without unlocking another running tool", async () => {
    const firstRun = deferred<void>();
    const retryRun = deferred<void>();
    const codexRun = deferred<void>();
    const geminiRun = deferred<void>();
    let claudeAttempts = 0;
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        const run =
          tool === "claude"
            ? ++claudeAttempts === 1
              ? firstRun
              : retryRun
            : tool === "codex"
              ? codexRun
              : geminiRun;
        await run.promise;
        upgraded.add(tool);
      },
    );
    const errorLog = vi.spyOn(console, "error").mockImplementation(() => {});
    await renderApps();
    fireEvent.click(updateAllButton());
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(3),
    );
    await act(async () => firstRun.reject(new Error("upgrade failed")));
    expect(updateButton("Claude Code")).toBeEnabled();
    expect(updateButton("Codex")).toBeDisabled();
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(4),
    );
    await act(async () => {
      codexRun.resolve();
      geminiRun.resolve();
    });
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(mocks.warning).toHaveBeenCalledWith(
      "settings.toolActionPartial",
      expect.objectContaining({ description: "Claude Code: upgrade failed" }),
    );
    await act(async () => retryRun.resolve());
    expect(isReady("Claude Code")).toBe(true);
    errorLog.mockRestore();
  });

  it("queues concurrent confirmation requests and releases only the cancelled tool", async () => {
    const claudeProbe = deferred<ToolInstallationReport[]>();
    const codexProbe = deferred<ToolInstallationReport[]>();
    const claudeRun = deferred<void>();
    mocks.probeToolInstallations.mockImplementation(([tool]: string[]) =>
      tool === "claude" ? claudeProbe.promise : codexProbe.promise,
    );
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        await claudeRun.promise;
        upgraded.add(tool);
      },
    );
    await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    fireEvent.click(updateButton("Codex"));
    await act(async () => {
      claudeProbe.resolve([report("claude", { needs_confirmation: true })]);
      codexProbe.resolve([report("codex", { needs_confirmation: true })]);
    });
    expect(
      within(screen.getByRole("dialog")).getByText("Claude Code"),
    ).toBeInTheDocument();
    expect(
      within(screen.getByRole("dialog")).queryByText("Codex"),
    ).not.toBeInTheDocument();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.toolUpgradeConfirmBtn" }),
    );
    expect(
      within(screen.getByRole("dialog")).getByText("Codex"),
    ).toBeInTheDocument();
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
      ["claude"],
      "update",
      {},
    );
    fireEvent.click(screen.getByRole("button", { name: "common.cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(updateButton("Codex")).toBeEnabled();
    expect(updateButton("Claude Code")).toBeDisabled();
    await act(async () => claudeRun.resolve());
  });

  it.each(["double click", "held Enter", "held Space"])(
    "does not confirm the next queued plan with a %s",
    async (gesture) => {
      const claudeProbe = deferred<ToolInstallationReport[]>();
      const codexProbe = deferred<ToolInstallationReport[]>();
      const run = deferred<void>();
      mocks.probeToolInstallations.mockImplementation(([tool]: string[]) =>
        tool === "claude" ? claudeProbe.promise : codexProbe.promise,
      );
      mocks.runToolLifecycleAction.mockImplementation(() => run.promise);
      const user = userEvent.setup();
      await renderApps();
      fireEvent.click(updateButton("Claude Code"));
      fireEvent.click(updateButton("Codex"));
      await act(async () => {
        claudeProbe.resolve([report("claude", { needs_confirmation: true })]);
        codexProbe.resolve([report("codex", { needs_confirmation: true })]);
      });
      const confirm = screen.getByRole("button", {
        name: "settings.toolUpgradeConfirmBtn",
      });
      if (gesture === "double click") {
        await user.dblClick(confirm);
      } else {
        confirm.focus();
        await user.keyboard(
          gesture === "held Enter" ? "{Enter>3/}" : "[Space>3/]",
        );
      }
      expect(mocks.runToolLifecycleAction.mock.calls).toEqual([
        [["claude"], "update", {}],
      ]);
      expect(
        within(screen.getByRole("dialog")).getByText("Codex"),
      ).toBeInTheDocument();
      if (gesture !== "double click") {
        expect(
          screen.getByRole("heading", {
            name: "settings.toolUpgradeConfirmTitle",
          }),
        ).toHaveFocus();
      }
      // 第二项仍可通过一次新的、明确的操作正常确认。
      await user.click(confirm);
      expect(mocks.runToolLifecycleAction.mock.calls).toEqual([
        [["claude"], "update", {}],
        [["codex"], "update", {}],
      ]);
      await act(async () => run.resolve());
    },
  );

  it("does not cancel the next queued plan with a double click", async () => {
    const claudeProbe = deferred<ToolInstallationReport[]>();
    const codexProbe = deferred<ToolInstallationReport[]>();
    mocks.probeToolInstallations.mockImplementation(([tool]: string[]) =>
      tool === "claude" ? claudeProbe.promise : codexProbe.promise,
    );
    const user = userEvent.setup();
    await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    fireEvent.click(updateButton("Codex"));
    await act(async () => {
      claudeProbe.resolve([report("claude", { needs_confirmation: true })]);
      codexProbe.resolve([report("codex", { needs_confirmation: true })]);
    });
    await user.dblClick(screen.getByRole("button", { name: "common.cancel" }));
    expect(
      within(screen.getByRole("dialog")).getByText("Codex"),
    ).toBeInTheDocument();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "common.cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(updateButton("Claude Code")).toBeEnabled();
    expect(updateButton("Codex")).toBeEnabled();
  });

  it("does not block another installation submission while an upgrade is running", async () => {
    const claudeRun = deferred<void>();
    missing.add("codex");
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        if (tool === "claude") await claudeRun.promise;
        upgraded.add(tool);
        missing.delete(tool);
      },
    );
    await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1),
    );
    const install = card("Codex").getByRole("button", {
      name: "settings.toolInstall",
    });
    expect(install).toBeEnabled();
    // 「安装」先打开渠道弹窗，选了渠道才提交
    fireEvent.click(install);
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByRole("heading", { name: "Codex" })).toBeInTheDocument();
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    fireEvent.click(
      dialog.getByRole("button", { name: "settings.toolInstall npm" }),
    );
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(2),
    );
    const [tools, action, , , , method] =
      mocks.runToolLifecycleAction.mock.calls[1];
    expect([tools, action, method]).toEqual([["codex"], "install", "npm"]);
    fireEvent.click(dialog.getByRole("button", { name: "common.close" }));
    await waitFor(() => expect(isReady("Codex")).toBe(true));
    expect(updateButton("Claude Code")).toBeDisabled();
    await act(async () => claudeRun.resolve());
  });

  it("shows the queue, elapsed time and latest output on the running rows", async () => {
    const claudeRun = deferred<void>();
    const codexRun = deferred<void>();
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        await (tool === "claude" ? claudeRun : codexRun).promise;
        upgraded.add(tool);
      },
    );
    await renderApps();
    fireEvent.click(updateButton("Claude Code"));
    fireEvent.click(updateButton("Codex"));
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(2),
    );

    const progress = (tool: string, stage: string, line?: string) =>
      emitRuntimeEvent("tool-lifecycle-progress", {
        tools: [tool],
        stage,
        line,
      });
    act(() => {
      progress("claude", "running");
      progress("claude", "output", "==> [4/5] Installing");
      progress("codex", "queued");
      // 没在执行的工具收到迟到的事件，不显示进度
      progress("gemini", "output", "stray line");
    });
    expect(card("Claude Code").getByText("appsPage.toolElapsed")).toBeVisible();
    expect(card("Claude Code").getByText("==> [4/5] Installing")).toBeVisible();
    expect(card("Codex").getByText("appsPage.toolQueued")).toBeVisible();
    expect(card("Gemini CLI").queryByText("stray line")).toBeNull();

    await act(async () => claudeRun.resolve());
    await waitFor(() => expect(isReady("Claude Code")).toBe(true));
    expect(card("Claude Code").queryByText("==> [4/5] Installing")).toBeNull();
    expect(card("Codex").getByText("appsPage.toolQueued")).toBeVisible();

    act(() => progress("codex", "running"));
    expect(card("Codex").queryByText("appsPage.toolQueued")).toBeNull();
    expect(card("Codex").getByText("appsPage.toolElapsed")).toBeVisible();
    await act(async () => codexRun.resolve());
    await waitFor(() => expect(isReady("Codex")).toBe(true));
  });

  it("keeps a tool locked through version refresh and remount with an expired cache", async () => {
    const refreshed =
      deferred<Awaited<ReturnType<typeof mocks.getManagedToolVersions>>>();
    const view = await renderApps();
    mocks.getManagedToolVersions.mockImplementationOnce(
      () => refreshed.promise,
    );
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() =>
      expect(
        card("Claude Code").getAllByLabelText("common.loading").length,
      ).toBeGreaterThan(0),
    );
    view.unmount();
    const now = vi
      .spyOn(Date, "now")
      .mockReturnValue(Date.now() + 11 * 60 * 1000);
    try {
      await renderApps();
      // Initial probe and the original task's refresh only: remount must not
      // probe a tool again while its installation/version refresh is pending.
      expect(
        mocks.getManagedToolVersions.mock.calls.filter(([tools]) =>
          tools.includes("claude"),
        ),
      ).toHaveLength(2);
    } finally {
      now.mockRestore();
    }
    expect(updateButton("Claude Code")).toBeDisabled();
    expect(updateButton("Claude Code")).toHaveAttribute("aria-busy", "true");
    // 缓存过期后重挂会重新检查其余应用；「检查更新」按钮加载中也在 DOM 里，
    // renderApps 不等这轮检查，Codex 这一行要等它查完才有升级按钮（Linux 上必然没查完）
    await waitFor(() => expect(updateButton("Codex")).toBeEnabled());
    fireEvent.click(updateAllButton());
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(3),
    );
    expect(
      mocks.runToolLifecycleAction.mock.calls.filter(([tools]) =>
        tools.includes("claude"),
      ),
    ).toHaveLength(1);
    await act(async () =>
      refreshed.resolve([
        {
          name: "claude",
          version: "2.0.0",
          latest_version: "2.0.0",
          error: null,
          installed_but_broken: false,
          env_type: "windows",
          wsl_distro: null,
        },
      ]),
    );
    expect(isReady("Claude Code")).toBe(true);
  });

  it("releases skipped unmanaged tools and runs the remaining batch", async () => {
    mocks.probeToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => report(tool, { unmanaged: tool === "claude" })),
    );
    await renderApps();
    fireEvent.click(updateAllButton());
    await waitFor(() => expect(isReady("Codex")).toBe(true));
    expect(isReady("Gemini CLI")).toBe(true);
    expect(updateButton("Claude Code")).toBeEnabled();
    expect(
      mocks.runToolLifecycleAction.mock.calls.map(([tools]) => tools),
    ).toEqual([["codex"], ["gemini"]]);
    expect(
      screen.getByRole("button", { name: "appsPage.checkUpdates" }),
    ).toBeEnabled();
    expect(mocks.warning).toHaveBeenCalledWith(
      "settings.toolUpgradeUnmanagedTitle",
      expect.anything(),
    );
  });
  // 上游 e6fd4acc（「下一行是 ZCode」那句按 Web 改：不断言 CodeBuddy 后面是什么）
  it("lists CodeBuddy after WorkBuddy, like the sidebar, and upgrades it on its own", async () => {
    outdated.add("codebuddy");
    const view = await renderApps();
    const names = Array.from(
      view.container.querySelectorAll("[data-tool-row]"),
      (row) => row.textContent ?? "",
    );
    const codebuddy = names.findIndex((name) => name.includes("CodeBuddy"));
    expect(names[codebuddy - 1]).toContain("WorkBuddy");
    expect(card("CodeBuddy CLI").getByText("1.0.0")).toBeInTheDocument();

    fireEvent.click(updateButton("CodeBuddy CLI"));
    await waitFor(() => expect(isReady("CodeBuddy CLI")).toBe(true));
    expect(mocks.probeToolInstallations).toHaveBeenCalledWith(["codebuddy"]);
    expect(
      mocks.runToolLifecycleAction.mock.calls.map(([tools]) => tools),
    ).toEqual([["codebuddy"]]);
  });

  it("offers to install CodeBuddy when it is missing", async () => {
    missing.add("codebuddy");
    await renderApps();
    expect(
      card("CodeBuddy CLI").queryByRole("button", {
        name: "appsPage.rowMoreActions",
      }),
    ).toBeNull();
    fireEvent.click(
      card("CodeBuddy CLI").getByRole("button", {
        name: "settings.toolInstall",
      }),
    );
    const dialog = within(screen.getByRole("dialog"));
    expect(
      dialog.getByText("npm install -g @tencent-ai/codebuddy-code"),
    ).toBeInTheDocument();
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    fireEvent.click(
      dialog.getByRole("button", { name: "settings.toolInstall npm" }),
    );
    await waitFor(() =>
      expect(
        mocks.runToolLifecycleAction.mock.calls.map(([tools]) => tools),
      ).toEqual([["codebuddy"]]),
    );
  });

  it("withholds the upgrade when the new version needs a newer Node and leaves it out of update all", async () => {
    const defaultVersions =
      mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      (await defaultVersions(tools)).map(
        (tool: { name: string; version: string | null }) => ({
          ...tool,
          update_blocked_by_node:
            tool.name === "claude" && tool.version === "1.0.0"
              ? { required: ">=24.16.0 <25 || >=26.1.0", current: "22.23.2" }
              : null,
        }),
      ),
    );
    await renderApps();
    await waitFor(() =>
      expect(
        card("Claude Code").getByText("appsPage.updateNeedsNode"),
      ).toBeInTheDocument(),
    );
    expect(
      card("Claude Code").queryByRole("button", {
        name: "settings.toolUpdate",
      }),
    ).toBeNull();
    fireEvent.click(updateAllButton());
    await waitFor(() => expect(isReady("Codex")).toBe(true));
    expect(isReady("Gemini CLI")).toBe(true);
    expect(
      mocks.runToolLifecycleAction.mock.calls.map(([tools]) => tools),
    ).toEqual([["codex"], ["gemini"]]);
  });
  it("shows diagnosed conflicts on the row, refreshes the install report and says so", async () => {
    vi.resetModules();
    const install = (path: string, isDefault: boolean) => ({
      path,
      version: "2.0.0",
      runnable: true,
      error: null,
      source: "npm",
      is_path_default: isDefault,
    });
    // 打开页面时只有一处安装；之后外部又装了一份，诊断才发现
    mocks.probeToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) =>
        tool === "claude"
          ? report(tool, {
              is_conflict: true,
              installs: [
                install("/usr/local/bin/claude", true),
                install("/opt/homebrew/bin/claude", false),
              ],
            })
          : report(tool),
      ),
    );
    await renderApps();
    expect(screen.queryByText("/opt/homebrew/bin/claude")).toBeNull();

    await userEvent.click(
      screen.getByRole("button", { name: "appsPage.moreActions" }),
    );
    await userEvent.click(
      await screen.findByRole("menuitem", { name: "settings.toolDiagnose" }),
    );

    // 冲突列表直接在行里展开，入口「另有 1 处安装」也刷新出来，并有一条提示
    expect(
      await card("Claude Code").findByText("/opt/homebrew/bin/claude"),
    ).toBeInTheDocument();
    expect(
      card("Claude Code").getByRole("button", {
        name: /appsPage\.otherInstalls/,
      }),
    ).toHaveAttribute("aria-expanded", "true");
    expect(mocks.warning).toHaveBeenCalledWith(
      "settings.toolDiagnoseConflicts",
      expect.anything(),
    );
    expect(mocks.info).not.toHaveBeenCalled();
  });

  it("reuses an in-flight background tool check without duplicate probes and renders completed cards immediately", async () => {
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    const codexReady = deferred<void>();
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) => {
      if (tools.includes("codex")) await codexReady.promise;
      return getVersions(tools);
    });
    // 安装清单与版本结果一致（都装在 PATH 默认处），版本先到的卡片不会换组重挂
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => ({
        tool,
        installs: [
          {
            path: `/usr/local/bin/${tool}`,
            source: "system",
            is_path_default: true,
          },
        ],
        is_wsl: false,
      })),
    );
    const [{ TOOL_NAMES, checkToolUpdatesInBackground }, { AppsPage }] =
      await Promise.all([
        import("@/components/apps/useToolManagement"),
        import("@/components/apps/AppsPage"),
      ]);

    const bgFirst = checkToolUpdatesInBackground();
    const bgSecond = checkToolUpdatesInBackground();
    expect(bgSecond).toBe(bgFirst);

    const view = mountApps(AppsPage);
    // 非阻塞工具各自返回后立刻渲染，不被慢工具（codex）拖住整页。
    // 安装清单到达后各行分组、重新挂载，所以每次重新查卡片
    await waitFor(() =>
      expect(card("Claude Code").getByText("1.0.0")).toBeInTheDocument(),
    );
    expect(card("Codex").getByRole("status")).toBeInTheDocument();
    expect(
      within(view.container).getByText("appsPage.checking"),
    ).toHaveAttribute("aria-hidden", "false");
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
      TOOL_NAMES.length,
    );

    await act(async () => {
      codexReady.resolve();
      await bgFirst;
    });

    await waitFor(() =>
      expect(
        within(view.container).getByText("appsPage.checkUpdates"),
      ).toHaveAttribute("aria-hidden", "false"),
    );
    expect(card("Codex").getByText("1.0.0")).toBeInTheDocument();
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
      TOOL_NAMES.length,
    );
  });

  it("falls back to a fresh page probe when the in-flight background check fails", async () => {
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    const bgGate = deferred<void>();
    let failBackground = true;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) => {
      if (failBackground) {
        await bgGate.promise;
        throw new Error("background ipc failed");
      }
      return getVersions(tools);
    });
    const [{ TOOL_NAMES, checkToolUpdatesInBackground }, { AppsPage }] =
      await Promise.all([
        import("@/components/apps/useToolManagement"),
        import("@/components/apps/AppsPage"),
      ]);

    const bg = checkToolUpdatesInBackground();
    const view = mountApps(AppsPage);
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
      TOOL_NAMES.length,
    );

    await act(async () => {
      failBackground = false;
      bgGate.resolve();
      await bg;
    });

    await waitFor(() =>
      expect(
        within(view.container).getByText("appsPage.checkUpdates"),
      ).toHaveAttribute("aria-hidden", "false"),
    );
    expect(await card("Claude Code").findByText("1.0.0")).toBeInTheDocument();
    expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
      TOOL_NAMES.length * 2,
    );
  });

  it.each(["version", "installation scan"])(
    "shows a retry instead of installation when the %s cannot access a path",
    async (source) => {
      missing.add("grok");
      const error = "Failed to inspect .grok/bin/grok.exe: os error 448";
      const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
      mocks.getManagedToolVersions.mockImplementation(
        async (tools: string[]) => {
          const results = (await getVersions(tools)) as ToolVersions;
          return results.map((info) => ({
            ...info,
            error: source === "version" && info.name === "grok" ? error : null,
          }));
        },
      );
      mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
        tools.map((tool) => ({
          tool,
          installs: [],
          error:
            source === "installation scan" && tool === "grok" ? error : null,
        })),
      );
      await renderApps();
      expect(
        await card("Grok Build").findByText("appsPage.detectionFailed"),
      ).toBeInTheDocument();
      expect(card("Grok Build").getByText(error)).toBeInTheDocument();
      expect(
        card("Grok Build").getAllByRole("button", { name: "common.retry" }),
      ).toHaveLength(1);
      expect(
        card("Grok Build").queryByRole("button", {
          name: "settings.toolInstall",
        }),
      ).toBeNull();
      expect(card("Grok Build").queryByText("appsPage.notDetected")).toBeNull();

      missing.delete("grok");
      mocks.getManagedToolVersions.mockImplementation(getVersions);
      mocks.listToolInstallations.mockResolvedValue([
        { tool: "grok", installs: [], error: null },
      ]);
      fireEvent.click(
        card("Grok Build").getByRole("button", { name: "common.retry" }),
      );
      await waitFor(() => expect(isReady("Grok Build")).toBe(true));
      await waitFor(() =>
        expect(card("Grok Build").queryByText(error)).toBeNull(),
      );
      expect(mocks.listToolInstallations).toHaveBeenLastCalledWith(["grok"]);
      expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    },
  );

  it("shows a retry for a cached version when no native path is accessible", async () => {
    outdated.clear();
    outdated.add("grok");
    const error = "Failed to inspect .grok/bin/grok.exe: os error 448";
    mocks.listToolInstallations.mockResolvedValue([
      { tool: "grok", installs: [], error },
    ]);
    await renderApps();
    const grok = card("Grok Build");
    expect(await grok.findByText(error)).toBeInTheDocument();
    expect(grok.getByText("1.0.0")).toBeInTheDocument();
    expect(grok.getByRole("button", { name: "common.retry" })).toBeEnabled();
    expect(
      grok.queryByRole("button", { name: "settings.toolUpdate" }),
    ).toBeNull();
    expect(
      grok.queryByRole("button", { name: "appsPage.rowMoreActions" }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: /settings\.updateAllTools/ }),
    ).toBeNull();
  });

  it("keeps update and uninstall available for a working copy after a partial scan", async () => {
    outdated.add("grok");
    mocks.listToolInstallations.mockResolvedValue([
      {
        tool: "grok",
        installs: [{ path: "/bin/grok", source: "npm", is_path_default: true }],
        error: "Failed to inspect .grok/bin/grok.exe: os error 448",
      },
    ]);
    await renderApps();
    expect(
      card("Grok Build").queryByText("appsPage.detectionFailed"),
    ).toBeNull();
    expect(updateButton("Grok Build")).toBeEnabled();
    await openUninstall("Grok Build");
    await waitFor(() =>
      expect(mocks.prepareToolUninstall).toHaveBeenCalledWith(
        "grok",
        expect.anything(),
      ),
    );
  });

  it.each([true, false])(
    "names failed diagnostics and keeps other results (Claude conflict: %s)",
    async (conflict) => {
      const log = vi.spyOn(console, "error").mockImplementation(() => {});
      mocks.probeToolInstallations.mockImplementation(
        async (tools: string[]) => {
          if (tools.includes("grok")) throw new Error("os error 448");
          return tools.map((tool) =>
            tool === "claude" && conflict
              ? report(tool, {
                  is_conflict: true,
                  installs: [
                    candidate(null, {
                      path: "/bin/claude",
                      is_path_default: true,
                    }),
                    candidate(null, {
                      path: "/other/claude",
                      is_path_default: false,
                    }),
                  ],
                })
              : report(tool),
          );
        },
      );
      await renderApps();
      await userEvent.click(
        screen.getByRole("button", { name: "appsPage.moreActions" }),
      );
      await userEvent.click(
        await screen.findByRole("menuitem", { name: "settings.toolDiagnose" }),
      );
      await waitFor(() =>
        expect(mocks.warning).toHaveBeenCalledWith(
          "settings.toolDiagnoseFailed",
          { description: "Grok Build", closeButton: true },
        ),
      );
      expect(mocks.info).not.toHaveBeenCalled();
      if (conflict) {
        expect(
          await card("Claude Code").findByText("/other/claude"),
        ).toBeInTheDocument();
        expect(mocks.warning).toHaveBeenCalledWith(
          "settings.toolDiagnoseConflicts",
          expect.anything(),
        );
      } else {
        expect(mocks.warning).toHaveBeenCalledTimes(1);
      }
      log.mockRestore();
    },
  );

  it("allows installing a missing WSL tool despite a Windows scan error", async () => {
    missing.add("gemini");
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((info) =>
        info.name === "gemini" ? { ...info, env_type: "wsl" } : info,
      ),
    );
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => ({
        tool,
        installs: [],
        is_wsl: tool === "gemini",
        error: tool === "gemini" ? "Windows path access denied: 448" : null,
      })),
    );
    await renderApps();
    expect(
      card("Gemini CLI").getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
    expect(
      card("Gemini CLI").getByText("appsPage.notDetected"),
    ).toBeInTheDocument();
    expect(
      card("Gemini CLI").queryByText("appsPage.detectionFailed"),
    ).toBeNull();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionNotInstalled")).toContain("gemini"),
    );
  });

  it("does not group empty local scans as absent while version probes are pending", async () => {
    const pending = deferred<void>();
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) => {
      await pending.promise;
      return getVersions(tools);
    });
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) =>
        tool === "claude"
          ? {
              tool,
              installs: [
                {
                  path: "/usr/local/bin/claude",
                  source: "system",
                  is_path_default: true,
                },
              ],
              is_wsl: false,
            }
          : { tool, installs: [], is_wsl: false },
      ),
    );
    mocks.getToolInstallationReports.mockResolvedValueOnce([]);
    const { AppsPage } = await import("@/components/apps/AppsPage");
    mountApps(AppsPage);
    // 版本探测还挂着：能读到的路径可以说明装了，空清单说明不了没装，
    // 不能先归进「未安装」并写进缓存（上游 #8362）
    await waitFor(() => {
      expect(
        card("Claude Code").getByText("/usr/local/bin/claude"),
      ).toBeInTheDocument();
    });
    expect(
      screen.queryByRole("region", { name: "appsPage.sectionNotInstalled" }),
    ).toBeNull();
    expect(
      JSON.parse(localStorage.getItem("cc-switch-cache:installed-apps") ?? "{}")
        .codex,
    ).not.toBe(false);
    expect(card("Codex").queryByText("appsPage.notDetected")).toBeNull();
    await act(async () => {
      pending.resolve();
    });
    // 版本探到后按结果修正：codex 1.0.0 归回已安装并可升级
    await waitFor(() => expect(updateButton("Codex")).toBeEnabled());
    expect(rowApps("appsPage.sectionInstalled")).toContain("codex");
  });

  it("waits for the version probe before grouping a tool that runs in WSL", async () => {
    const pending = deferred<void>();
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) => {
      await pending.promise;
      return getVersions(tools);
    });
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => ({ tool, installs: [], is_wsl: tool === "gemini" })),
    );
    const { AppsPage } = await import("@/components/apps/AppsPage");
    mountApps(AppsPage);
    // 本机清单说明不了 WSL 里装没装：不把 gemini 归进「未安装」，但 shell 选择先出来
    expect(
      await card("Gemini CLI").findByText("appsPage.wslFlag"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "appsPage.sectionNotInstalled" }),
    ).toBeNull();
    await act(async () => {
      pending.resolve();
    });
    await waitFor(() =>
      expect(rowApps("appsPage.sectionInstalled")).toContain("gemini"),
    );
  });

  it("shares one install listing between quick remounts", async () => {
    const gate = deferred<void>();
    const list = mocks.listToolInstallations.getMockImplementation()!;
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) => {
      await gate.promise;
      return list(tools);
    });
    const { AppsPage } = await import("@/components/apps/AppsPage");
    const first = mountApps(AppsPage);
    first.unmount();
    mountApps(AppsPage);
    await act(async () => {
      gate.resolve();
    });
    expect(mocks.listToolInstallations).toHaveBeenCalledTimes(1);
  });

  /** 安装概览：OpenCode 命令行默认用的是 Desktop 自带的那份，可选再带一份独立安装。 */
  function listWithDesktopOpenCode(standaloneIsDefault = false) {
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => ({
        tool,
        installs:
          tool === "opencode"
            ? [
                {
                  path: "C:/Program Files/OpenCode/opencode-cli.exe",
                  source: "desktop",
                  is_path_default: !standaloneIsDefault,
                },
                ...(standaloneIsDefault
                  ? [
                      {
                        path: "C:/npm/opencode.cmd",
                        source: "system",
                        is_path_default: true,
                      },
                    ]
                  : []),
              ]
            : [
                {
                  path: `C:/npm/${tool}.cmd`,
                  source: "system",
                  is_path_default: true,
                },
              ],
        is_wsl: false,
      })),
    );
  }

  it("does not offer a separate upgrade for the CLI bundled with OpenCode Desktop", async () => {
    outdated.add("opencode");
    listWithDesktopOpenCode();
    await renderApps();
    await waitFor(() =>
      expect(
        card("OpenCode").getByText("settings.toolUpgradeDesktopManagedDetail"),
      ).toBeInTheDocument(),
    );
    expect(
      card("OpenCode").queryByRole("button", { name: /settings\.toolUpdate/ }),
    ).toBeNull();
    expect(card("OpenCode").getByText("OpenCode Desktop")).toBeInTheDocument();

    // 「全部更新」只预检其余过期的工具
    fireEvent.click(updateAllButton());
    await waitFor(() =>
      expect(mocks.probeToolInstallations).toHaveBeenCalledWith(
        ["claude", "codex", "gemini"],
        false,
        undefined,
        true,
      ),
    );
  });

  it("still upgrades a standalone OpenCode that the command line uses", async () => {
    outdated.add("opencode");
    listWithDesktopOpenCode(true);
    await renderApps();
    await waitFor(() => expect(updateButton("OpenCode")).toBeEnabled());
    expect(
      card("OpenCode").queryByText("settings.toolUpgradeDesktopManagedDetail"),
    ).toBeNull();
  });

  it("keeps the sidebar dot off for a Desktop-managed OpenCode after the background check", async () => {
    listWithDesktopOpenCode();
    outdated.clear();
    outdated.add("opencode");
    const { checkToolUpdatesInBackground, useToolUpdatesAvailable } =
      await import("@/components/apps/useToolManagement");
    const { result } = renderHook(() => useToolUpdatesAvailable());

    await act(async () => {
      await checkToolUpdatesInBackground();
    });

    // OpenCode 过期时后台检查顺带拿安装概览，认出是 Desktop 自带的就不亮圆点
    expect(mocks.listToolInstallations).toHaveBeenCalledTimes(1);
    expect(result.current).toBe(false);
  });
});

describe("AppsPage enable column", () => {
  it("renders accessible enable switches for every app, all on without a list", async () => {
    vi.resetModules();
    await renderApps();
    const switches = screen.getAllByRole("switch", {
      name: /appsPage\.enableApp/,
    });
    expect(switches.length).toBeGreaterThan(0);
    for (const element of switches) {
      expect(element).toHaveAccessibleName();
      expect(element).toBeChecked();
    }
  });

  // 上游 d0da1349
  it("gives WorkBuddy only the sidebar switch, like Claude Desktop", async () => {
    vi.resetModules();
    await renderApps();
    const row = screen
      .getByText("WorkBuddy", { selector: "span" })
      .closest("[data-tool-row]") as HTMLElement;
    expect(row).not.toBeNull();
    expect(within(row).getByRole("switch")).toBeInTheDocument();
    // 和 Claude Desktop 一样：接入状态 + 说明，没有操作按钮
    expect(
      await within(row).findByText("appsPage.desktopConnected"),
    ).toBeInTheDocument();
    expect(mocks.getWorkBuddyConfigStatus).toHaveBeenCalledWith("cn");
    // 除了「已安装」组的拖动把手，行内按钮是说明问号和版本切换两个选项
    expect(
      within(row)
        .getAllByRole("button")
        .filter(
          (button) =>
            button.getAttribute("aria-label") !== "appsPage.dragHandle",
        ),
    ).toEqual([
      within(row).getByRole("button", { name: "WorkBuddy" }),
      within(row).getByRole("button", { name: "workbuddy.globalEdition" }),
      within(row).getByRole("button", { name: "workbuddy.chinaEdition" }),
    ]);
  });

  it("keeps a download entry when WorkBuddy config exists without an installed client", async () => {
    mocks.isDesktopAppInstalled.mockImplementation(
      async (app?: string) => app !== "workbuddy",
    );
    await renderApps();
    const row = card("WorkBuddy");
    expect(
      await row.findByText("appsPage.desktopConnected"),
    ).toBeInTheDocument();
    expect(
      row.getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
  });

  // 上游 d26be6ec：ZCode 是桌面应用，同样只有侧栏开关、接入状态和说明
  it("gives ZCode only the sidebar switch and its config status", async () => {
    vi.resetModules();
    await renderApps();
    const row = screen
      .getByText("ZCode", { selector: "span" })
      .closest("[data-tool-row]") as HTMLElement;
    expect(row).not.toBeNull();
    expect(within(row).getByRole("switch")).toBeInTheDocument();
    expect(
      await within(row).findByText("appsPage.desktopConnected"),
    ).toBeInTheDocument();
    expect(mocks.getZCodeConfigStatus).toHaveBeenCalled();
    expect(
      within(row)
        .getAllByRole("button")
        .filter(
          (button) =>
            button.getAttribute("aria-label") !== "appsPage.dragHandle",
        ),
    ).toEqual([within(row).getByRole("button", { name: "ZCode" })]);
  });

  // 用户 2026-12-03 定下：CodeBuddy 行（命令行工具）另写一句接入状态，看服务端上的配置文件
  it("shows whether CodeBuddy is connected under its tool row", async () => {
    vi.resetModules();
    await renderApps();
    expect(
      await card("CodeBuddy CLI").findByText("appsPage.configStatus"),
    ).toBeInTheDocument();
    expect(mocks.getCodebuddyConfigStatus).toHaveBeenCalled();
    expect(
      card("CodeBuddy CLI").getByRole("button", { name: "CodeBuddy CLI" }),
    ).toBeInTheDocument();
  });

  // 上游 e6fd4acc；开关改成启用 / 停用（上游 61868129）
  it("disables CodeBuddy with its own switch and leaves the sidebar setting alone", async () => {
    vi.resetModules();
    mocks.updateSettings.mockReset();
    mocks.autoSaveSettings.mockReset().mockResolvedValue(null);
    mocks.setAppManaged.mockClear();
    mocks.success.mockReset();
    await renderApps();
    const toggle = card("CodeBuddy CLI").getByRole("switch", {
      name: /appsPage\.enableApp/,
    });
    expect(toggle).toBeChecked();
    fireEvent.click(toggle);
    expect(mocks.updateSettings).toHaveBeenCalledWith({
      managedApps: APP_IDS.filter((app) => app !== "codebuddy"),
    });
    await waitFor(() =>
      expect(mocks.success).toHaveBeenCalledWith("appsPage.appDisabled", {
        description: "appsPage.appDisabledDesc",
      }),
    );
    expect(mocks.setAppManaged).toHaveBeenCalledWith("codebuddy", false);
    expect(mocks.autoSaveSettings).not.toHaveBeenCalled();
  });

  it("says the app left routing first", async () => {
    vi.resetModules();
    mocks.success.mockReset();
    mocks.setAppManaged.mockResolvedValueOnce({
      changed: true,
      exitedRouteMode: true,
    });
    await renderApps();
    fireEvent.click(card("CodeBuddy CLI").getByRole("switch"));
    await waitFor(() =>
      expect(mocks.success).toHaveBeenCalledWith("appsPage.appDisabled", {
        description: "appsPage.appDisabledRouteDesc",
      }),
    );
  });

  it("puts the switch back and shows the reason when disabling fails", async () => {
    vi.resetModules();
    mocks.updateSettings.mockReset();
    mocks.error.mockReset();
    mocks.setAppManaged.mockRejectedValueOnce(new Error("config is broken"));
    await renderApps();
    fireEvent.click(card("CodeBuddy CLI").getByRole("switch"));
    await waitFor(() =>
      expect(mocks.error).toHaveBeenCalledWith("settings.saveFailedGeneric", {
        description: "config is broken",
      }),
    );
    expect(mocks.updateSettings).toHaveBeenLastCalledWith({
      managedApps: undefined,
    });
  });

  it("enables a disabled app again", async () => {
    vi.resetModules();
    mocks.setAppManaged.mockClear();
    mocks.settings = { managedApps: ["claude"] };
    try {
      await renderApps();
      const toggle = card("CodeBuddy CLI").getByRole("switch");
      expect(toggle).not.toBeChecked();
      fireEvent.click(toggle);
      await waitFor(() =>
        expect(mocks.setAppManaged).toHaveBeenCalledWith("codebuddy", true),
      );
    } finally {
      mocks.settings = {};
    }
  });

  it("keeps an app hidden earlier enabled and offers to show it again", async () => {
    vi.resetModules();
    mocks.updateSettings.mockReset();
    mocks.autoSaveSettings.mockReset().mockResolvedValue(null);
    mocks.settings = { visibleApps: { codebuddy: false, kimi: false } };
    try {
      await renderApps();
      const row = card("CodeBuddy CLI");
      expect(row.getByRole("switch")).toBeChecked();
      fireEvent.click(
        row.getByRole("button", { name: /appsPage\.showInSidebar/ }),
      );
      expect(mocks.autoSaveSettings).toHaveBeenCalledWith({
        visibleApps: expect.objectContaining({ codebuddy: true, kimi: false }),
      });
    } finally {
      mocks.settings = {};
    }
  });

  it("keeps CodeBuddy on when it is the last visible app", async () => {
    vi.resetModules();
    mocks.updateSettings.mockReset();
    mocks.settings = {
      visibleApps: Object.fromEntries(
        APP_IDS.filter((app) => app !== "codebuddy").map((app) => [app, false]),
      ),
    };
    try {
      await renderApps();
      const toggle = card("CodeBuddy CLI").getByRole("switch", {
        name: /appsPage\.enableApp/,
      });
      expect(toggle).toBeChecked();
      expect(toggle).toBeDisabled();
      fireEvent.click(toggle);
      expect(mocks.updateSettings).not.toHaveBeenCalled();
    } finally {
      mocks.settings = {};
    }
  });

  it.each([false, true])(
    "shows Desktop under an installed Antigravity CLI only when Desktop is installed (%s)",
    async (desktopInstalled) => {
      missing.clear();
      // Web 版只有一组时不画分组区域：留一个未安装的，让「已安装」组照常出现
      missing.add("codex");
      mocks.settings = {};
      mocks.agyDesktopStatus.installed = desktopInstalled;

      await renderApps();

      // Web 版首屏探测完才分组，等分组出来再看
      await waitFor(() =>
        expect(rowApps("appsPage.sectionInstalled")).toContain("agy"),
      );
      const row = card("Antigravity CLI");
      expect(row.getAllByRole("switch")).toHaveLength(1);
      expect(row.queryByText("Antigravity Desktop") !== null).toBe(
        desktopInstalled,
      );
    },
  );

  it("attaches Antigravity Desktop detection under Antigravity CLI and shares the single sidebar switch", async () => {
    vi.resetModules();
    missing.clear();
    missing.add("agy");
    // 安装清单里也没有 agy：清单里有安装而版本没探到时只给「重试」不给安装（上游 6e02dfff）
    const installedReports = async (tools: string[]) =>
      tools.filter((tool) => !missing.has(tool)).map((tool) => report(tool));
    mocks.listToolInstallations.mockImplementation(installedReports);
    mocks.probeToolInstallations.mockImplementation(installedReports);
    mocks.agyDesktopStatus = {
      supported: true,
      installed: true,
      version: "2.34.0",
      installPath: "/Applications/Antigravity.app",
    };
    mocks.settings = { visibleApps: { claude: true, agy: true } };

    await renderApps();

    // 仅安装桌面版时：Antigravity 共用行归入「已安装」，不拆成独立行
    expect(rowApps("appsPage.sectionInstalled")).toContain("agy");
    expect(
      screen.queryByRole("region", { name: "appsPage.sectionNotInstalled" }),
    ).toBeNull();

    const agyRow = card("Antigravity CLI");
    // 整行只有一个启用开关，管的是 agy
    const switches = agyRow.getAllByRole("switch");
    expect(switches).toHaveLength(1);
    // CLI 未安装仍保留安装入口，下方挂载 Antigravity Desktop 本机探测结果
    expect(
      agyRow.getByRole("button", { name: "settings.toolInstall" }),
    ).toBeInTheDocument();
    const subRow = document.querySelector(
      '[data-tool-row="agy"] [data-desktop-subrow="agy"]',
    ) as HTMLElement;
    expect(subRow).not.toBeNull();
    const glyphs = Array.from(
      document.querySelectorAll('[data-tool-row="agy"] [data-app-glyph="agy"]'),
    );
    expect(glyphs).toHaveLength(2);
    expect(glyphs[0]).toHaveAttribute("data-app-glyph-badge", "terminal");
    const desktopGlyph = subRow.querySelector('[data-app-glyph="agy"]');
    expect(desktopGlyph).toBe(glyphs[1]);
    expect(desktopGlyph).toHaveAttribute("data-app-glyph-badge", "desktop");
    expect(subRow.firstElementChild?.className).not.toContain("ps-9");
    expect(within(subRow).getByText("Antigravity Desktop")).toBeInTheDocument();
    expect(within(subRow).getByText("2.34.0")).toBeInTheDocument();
    expect(
      within(subRow).getByText("/Applications/Antigravity.app"),
    ).toBeInTheDocument();
    expect(
      within(subRow).getByRole("button", { name: "Antigravity Desktop" }),
    ).toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(switches[0]);
    expect(mocks.setAppManaged).toHaveBeenLastCalledWith("agy", false);
  });

  it("groups Antigravity under not-installed when neither CLI nor Desktop is present and refreshes Desktop status on check", async () => {
    vi.resetModules();
    missing.clear();
    missing.add("agy");
    // 上一个用例只开了 claude / agy 的侧栏显示，这里恢复默认
    mocks.settings = {};
    mocks.agyDesktopStatus = {
      supported: true,
      installed: false,
      version: null,
      installPath: null,
    };
    // 本 describe 没有 beforeEach：上一组最后的用例把安装清单 mock 成每个工具都有
    // `C:/npm/<tool>.cmd`，清单有安装就算 CLI 已装（Web 与上游同一分组规则），agy 会进
    // 「已安装」。这里把清单换回空的，CLI 才真的是未安装。
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => report(tool)),
    );
    mocks.probeToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => report(tool)),
    );

    await renderApps();

    await waitFor(() =>
      expect(rowApps("appsPage.sectionNotInstalled")).toEqual(["agy"]),
    );
    const subRow = document.querySelector(
      '[data-tool-row="agy"] [data-desktop-subrow="agy"]',
    ) as HTMLElement;
    expect(subRow).not.toBeNull();
    expect(
      within(subRow).getByText("appsPage.notDetected"),
    ).toBeInTheDocument();

    const callsBefore = mocks.getAgyDesktopStatus.mock.calls.length;
    await userEvent.click(
      screen.getByRole("button", { name: /appsPage\.checkUpdates/ }),
    );
    await waitFor(() =>
      expect(mocks.getAgyDesktopStatus.mock.calls.length).toBeGreaterThan(
        callsBefore,
      ),
    );
  });
});

describe("AppsPage OpenCode Desktop", () => {
  it.each([false, true])(
    "shows Desktop under an installed OpenCode CLI only when Desktop is installed (%s)",
    async (desktopInstalled) => {
      // 只有一组时不画分组区域：留一个未安装的
      missing.add("codex");
      mocks.opencodeDesktopStatus.installed = desktopInstalled;
      await renderApps();
      await waitFor(() =>
        expect(rowApps("appsPage.sectionInstalled")).toContain("opencode"),
      );
      const row = card("OpenCode");
      expect(row.getAllByRole("switch")).toHaveLength(1);
      expect(row.queryByText("OpenCode Desktop") !== null).toBe(
        desktopInstalled,
      );
    },
  );

  it("groups OpenCode as installed when only Desktop is installed and keeps the CLI installable", async () => {
    missing.add("opencode").add("codex");
    mocks.opencodeDesktopStatus = {
      supported: true,
      installed: true,
      version: "2.6.4",
      installPath: "/Applications/OpenCode.app",
    };
    await renderApps();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionInstalled")).toContain("opencode"),
    );
    const row = card("OpenCode");
    expect(row.getAllByRole("switch")).toHaveLength(1);
    expect(
      row.getByRole("button", { name: "settings.toolInstall" }),
    ).toBeInTheDocument();
    const subRow = document.querySelector(
      '[data-tool-row="opencode"] [data-desktop-subrow="opencode"]',
    ) as HTMLElement;
    expect(subRow).not.toBeNull();
    expect(within(subRow).getByText("OpenCode Desktop")).toBeInTheDocument();
    expect(within(subRow).getByText("2.6.4")).toBeInTheDocument();
    expect(
      within(subRow).getByText("/Applications/OpenCode.app"),
    ).toBeInTheDocument();
  });

  it("groups OpenCode under not-installed when neither CLI nor Desktop is present and refreshes Desktop status on check", async () => {
    missing.add("opencode");
    await renderApps();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionNotInstalled")).toEqual(["opencode"]),
    );
    const subRow = document.querySelector(
      '[data-tool-row="opencode"] [data-desktop-subrow="opencode"]',
    ) as HTMLElement;
    expect(subRow).not.toBeNull();
    expect(
      within(subRow).getByText("appsPage.notDetected"),
    ).toBeInTheDocument();

    const callsBefore = mocks.getOpencodeDesktopStatus.mock.calls.length;
    await userEvent.click(
      screen.getByRole("button", { name: /appsPage\.checkUpdates/ }),
    );
    await waitFor(() =>
      expect(mocks.getOpencodeDesktopStatus.mock.calls.length).toBeGreaterThan(
        callsBefore,
      ),
    );
  });
});

describe("AppsPage DeepSeek Harness Desktop", () => {
  it.each([false, true])(
    "shows Desktop under an installed DeepSeek Harness CLI only when Desktop is installed (%s)",
    async (desktopInstalled) => {
      // 只有一组时不画分组区域：留一个未安装的
      missing.add("codex");
      mocks.dshDesktopStatus.installed = desktopInstalled;
      await renderApps();
      await waitFor(() =>
        expect(rowApps("appsPage.sectionInstalled")).toContain("dsh"),
      );
      const row = card("DeepSeek Harness");
      expect(row.getAllByRole("switch")).toHaveLength(1);
      expect(row.queryByText("DeepSeek Harness Desktop") !== null).toBe(
        desktopInstalled,
      );
    },
  );

  it("attaches DeepSeek Harness Desktop detection under DeepSeek Harness and shares the single sidebar switch", async () => {
    missing.add("dsh");
    mocks.dshDesktopStatus = {
      supported: true,
      installed: true,
      version: "0.3.0-rc.2",
      installPath: "/Applications/DeepSeek Harness.app",
    };
    mocks.settings = { visibleApps: { claude: true, dsh: true } };

    await renderApps();

    // 只装了桌面版也归入「已安装」，不另起一行
    await waitFor(() =>
      expect(
        screen.queryByRole("region", { name: "appsPage.sectionNotInstalled" }),
      ).toBeNull(),
    );
    const dshRow = card("DeepSeek Harness");
    const switches = dshRow.getAllByRole("switch");
    expect(switches).toHaveLength(1);
    expect(
      dshRow.getByRole("button", { name: "settings.toolInstall" }),
    ).toBeInTheDocument();
    const subRow = document.querySelector(
      '[data-tool-row="dsh"] [data-desktop-subrow="dsh"]',
    ) as HTMLElement;
    expect(subRow).not.toBeNull();
    const glyphs = Array.from(
      document.querySelectorAll('[data-tool-row="dsh"] [data-app-glyph="dsh"]'),
    );
    expect(glyphs).toHaveLength(2);
    expect(glyphs[0]).toHaveAttribute("data-app-glyph-badge", "terminal");
    expect(glyphs[1]).toBe(subRow.querySelector('[data-app-glyph="dsh"]'));
    expect(glyphs[1]).toHaveAttribute("data-app-glyph-badge", "desktop");
    expect(
      within(subRow).getByText("DeepSeek Harness Desktop"),
    ).toBeInTheDocument();
    expect(within(subRow).getByText("0.3.0-rc.2")).toBeInTheDocument();
    expect(
      within(subRow).getByText("/Applications/DeepSeek Harness.app"),
    ).toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(switches[0]);
    expect(mocks.setAppManaged).toHaveBeenLastCalledWith("dsh", false);
  });

  it("groups DeepSeek Harness under not-installed when neither CLI nor Desktop is present and refreshes Desktop status on check", async () => {
    missing.add("dsh");
    await renderApps();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionNotInstalled")).toEqual(["dsh"]),
    );
    const subRow = document.querySelector(
      '[data-tool-row="dsh"] [data-desktop-subrow="dsh"]',
    ) as HTMLElement;
    expect(subRow).not.toBeNull();
    expect(
      within(subRow).getByText("appsPage.notDetected"),
    ).toBeInTheDocument();

    const callsBefore = mocks.getDshDesktopStatus.mock.calls.length;
    await userEvent.click(
      screen.getByRole("button", { name: /appsPage\.checkUpdates/ }),
    );
    await waitFor(() =>
      expect(mocks.getDshDesktopStatus.mock.calls.length).toBeGreaterThan(
        callsBefore,
      ),
    );
  });

  it("reports a broken CLI bundled with DeepSeek Harness Desktop without offering to change it", async () => {
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((tool) =>
        tool.name === "dsh"
          ? {
              ...tool,
              version: null,
              latest_version: null,
              installed_but_broken: true,
              error: "dsh exited with code 1",
            }
          : tool,
      ),
    );
    mocks.getToolInstallationReports.mockImplementation(
      async (tools: string[]) =>
        tools.map((tool) =>
          report(
            tool,
            tool === "dsh"
              ? {
                  unmanaged: true,
                  installs: [
                    {
                      path: "/usr/local/bin/dsh",
                      version: null,
                      runnable: false,
                      error: null,
                      source: "desktop",
                      is_path_default: true,
                    },
                  ],
                }
              : {},
          ),
        ),
    );
    await renderApps();
    const row = card("DeepSeek Harness");
    expect(await row.findByText("DeepSeek Harness Desktop")).toBeVisible();
    expect(row.getByText("appsPage.notRunnable")).toBeVisible();
    expect(row.getByText(/dsh exited with code 1/)).toBeVisible();
    expect(
      row.queryByRole("button", {
        name: /settings\.tool(Install|Update|Uninstall)/,
      }),
    ).toBeNull();
  });

  it.each([
    ["windows", true],
    ["wsl", false],
  ])(
    "counts Desktop as installed in the install dialog on %s: %s",
    async (env_type, expected) => {
      const host = onHost("windows");
      missing.add("dsh");
      mocks.dshDesktopStatus.installed = true;
      const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
      mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
        ((await getVersions(tools)) as ToolVersions).map((tool) =>
          tool.name === "dsh"
            ? {
                ...tool,
                env_type,
                wsl_distro: env_type === "wsl" ? "Ubuntu" : null,
              }
            : tool,
        ),
      );
      try {
        const user = userEvent.setup();
        await renderApps();
        const dialog = await openInstallCommands(user);
        await user.click(
          dialog.getByRole("button", { name: "DeepSeek Harness" }),
        );
        if (env_type === "wsl")
          await user.click(dialog.getByRole("button", { name: "WSL" }));
        expect(
          dialog.queryByText("appsPage.installAlreadyInstalled") !== null,
        ).toBe(expected);
      } finally {
        host.mockRestore();
      }
    },
  );
});

// 上游 04f13831：Qoder CLI 的国际版 / 国内版是同一个应用，应用页只显示设置里选的那个版本
describe("AppsPage Qoder edition", () => {
  it("keeps the inactive Qoder edition out of batch updates", async () => {
    mocks.settings = { qoderEdition: "global" };
    outdated.clear();
    outdated.add("qoder").add("qodercn");
    await renderApps();
    fireEvent.click(updateAllButton());
    await waitFor(() => expect(isReady("Qoder CLI")).toBe(true));
    expect(
      mocks.runToolLifecycleAction.mock.calls.map(([tools]) => tools),
    ).toEqual([["qoder"]]);
  });

  it("shows the CLI of the edition chosen in settings and saves a switch", async () => {
    vi.resetModules();
    mocks.updateSettings.mockReset();
    mocks.autoSaveSettings.mockReset().mockResolvedValue(null);
    mocks.settings = { qoderEdition: "global" };
    try {
      const view = await renderApps();
      const names = Array.from(
        view.container.querySelectorAll("[data-tool-row]"),
        (row) => row.textContent ?? "",
      );
      expect(names.some((name) => name.includes("Qoder CLI CN"))).toBe(false);
      const row = card("Qoder CLI");
      const edition = row.getByRole("group", { name: "qoder.edition" });
      expect(
        within(edition).getByRole("button", { name: "qoder.globalEdition" }),
      ).toHaveAttribute("aria-pressed", "true");
      fireEvent.click(
        within(edition).getByRole("button", { name: "qoder.chinaEdition" }),
      );
      await waitFor(() =>
        expect(mocks.autoSaveSettings).toHaveBeenCalledWith({
          qoderEdition: "cn",
        }),
      );
      expect(mocks.updateSettings).toHaveBeenCalledWith({
        qoderEdition: "cn",
      });
    } finally {
      mocks.settings = {};
    }
  });

  it("defaults to the China edition for a Chinese interface", async () => {
    vi.resetModules();
    await renderApps();
    expect(card("Qoder CLI CN").getByRole("group")).toBeInTheDocument();
  });
});

describe("AppsPage WorkBuddy edition", () => {
  it("detects the official WorkBuddy bundle before configuration exists", async () => {
    mocks.getWorkBuddyConfigStatus.mockResolvedValue({
      exists: false,
      path: "/home/me/.workbuddy",
    });
    mocks.isDesktopAppInstalled.mockImplementation(
      async (app?: string) => app !== "workbuddy",
    );
    mocks.getOfficialWorkbuddyInstallation.mockResolvedValue({
      path: "/Applications/WorkBuddy.app",
      version: "5.11.3",
    });
    await renderApps();
    expect(await card("WorkBuddy").findByText("5.11.3")).toBeInTheDocument();
    expect(
      card("WorkBuddy").queryByRole("button", { name: "settings.toolInstall" }),
    ).toBeNull();
    expect(
      card("WorkBuddy").queryByRole("button", { name: "settings.toolUpdate" }),
    ).toBeNull();
    expect(rowApps("appsPage.sectionInstalled")).toContain("workbuddy");
  });

  it("queries the selected edition instead of showing the domestic version on WorkBuddy AI", async () => {
    mocks.settings = { workbuddyEdition: "global" };
    mocks.getOfficialWorkbuddyInstallation.mockImplementation(
      async (edition) =>
        edition === "global"
          ? { path: "/Applications/WorkBuddy AI.app", version: "6.0.1" }
          : { path: "/Applications/WorkBuddy.app", version: "5.11.3" },
    );
    await renderApps();
    const row = card("WorkBuddy AI");
    expect(await row.findByText("6.0.1")).toBeVisible();
    expect(row.queryByText("5.11.3")).not.toBeInTheDocument();
  });

  it("hides Install when WorkBuddy AI is installed without signed version metadata", async () => {
    mocks.settings = { workbuddyEdition: "global" };
    mocks.getWorkBuddyConfigStatus.mockResolvedValue({
      exists: false,
      path: "",
    });
    await renderApps();
    await waitFor(() =>
      expect(rowApps("appsPage.sectionInstalled")).toContain("workbuddy"),
    );
    expect(
      card("WorkBuddy AI").queryByRole("button", {
        name: "settings.toolInstall",
      }),
    ).toBeNull();
  });

  it("shows the edition chosen in settings and saves a switch", async () => {
    mocks.updateSettings.mockReset();
    mocks.autoSaveSettings.mockReset().mockResolvedValue(null);
    mocks.settings = { workbuddyEdition: "global" };
    await renderApps();
    const row = card("WorkBuddy AI");
    const edition = row.getByRole("group", { name: "workbuddy.edition" });
    expect(
      within(edition).getByRole("button", { name: "workbuddy.globalEdition" }),
    ).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(
      within(edition).getByRole("button", { name: "workbuddy.chinaEdition" }),
    );
    await waitFor(() =>
      expect(mocks.autoSaveSettings).toHaveBeenCalledWith({
        workbuddyEdition: "cn",
      }),
    );
    expect(mocks.updateSettings).toHaveBeenCalledWith({
      workbuddyEdition: "cn",
    });
  });

  it("defaults to the China edition for a Chinese interface", async () => {
    await renderApps();
    expect(card("WorkBuddy").getByRole("group")).toBeInTheDocument();
  });
});
