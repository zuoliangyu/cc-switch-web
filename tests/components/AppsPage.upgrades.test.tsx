import { vi, expect, it, beforeEach, describe } from "vitest";
import {
  act,
  cleanup,
  fireEvent,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ToolInstallationReport } from "@/lib/api/settings";
import {
  mocks,
  openInstallCommands,
  deferred,
  report,
  candidate,
  uninstallPlan,
  upgraded,
  outdated,
  missing,
  card,
  isReady,
  mountApps,
  onHost,
  updateButton,
  renderApps,
  updateAllButton,
} from "./appsPageTestHelpers";
import type { ToolVersions } from "./appsPageTestHelpers";
import userEvent from "@testing-library/user-event";

describe("AppsPage concurrent CLI upgrades", () => {
  it("reports an unpublished Codex platform package without retrying the update", async () => {
    outdated.clear();
    outdated.add("codex");
    const primary = candidate(null, {
      path: "C:\\Node 安装\\codex.cmd",
      source: "nvm",
      version: "1.0.0",
      is_path_default: true,
    });
    const plan = {
      tool: "codex",
      path: primary.path,
      real_path: primary.path,
      version: primary.version,
      target_version: "2.0.0",
      source: "npm",
      command: "npm install -g --prefix TEMP @openai/codex@2.0.0",
    };
    mocks.probeToolInstallations.mockResolvedValue([
      report("codex", { installs: [primary], update_plan: plan }),
    ]);
    mocks.runToolLifecycleAction.mockRejectedValueOnce(
      "CODEX_PLATFORM_PACKAGE_UNAVAILABLE",
    );
    await renderApps();
    fireEvent.click(updateButton("Codex"));
    await waitFor(() => expect(mocks.error).toHaveBeenCalledTimes(1));
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    expect(mocks.runToolLifecycleAction.mock.calls[0]).toContainEqual(plan);
    expect(mocks.error.mock.calls[0][1].description).toContain(
      "appsPage.codexPlatformPackageUnavailable",
    );
    expect(mocks.success).not.toHaveBeenCalled();
  });

  it("updates a single npm prerelease copy to the pinned prerelease instead of showing the guide", async () => {
    const original = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      (await original(tools)).map((tool: ToolVersions[number]) =>
        tool.name === "dsh"
          ? {
              ...tool,
              version: "0.2.1-rc.5",
              latest_version: "0.3.0-rc.4",
              manual_update_only: false,
            }
          : tool,
      ),
    );
    const primary = candidate(null, {
      source: "npm",
      path: "/qa/bin/dsh",
      version: "0.2.1-rc.5",
      is_path_default: true,
    });
    // 离线报告锁定不了版本，这一处仍算 unmanaged
    mocks.getToolInstallationReports.mockImplementation(
      async (tools: string[]) =>
        tools.map((tool) =>
          report(
            tool,
            tool === "dsh"
              ? { installs: [primary], unmanaged: true, command: "" }
              : {},
          ),
        ),
    );
    const plan = {
      tool: "dsh",
      path: primary.path,
      real_path: primary.path,
      version: "0.2.1-rc.5",
      target_version: "0.3.0-rc.4",
      source: "npm",
      command: "npm install -g @deepseek-ai/dsh@0.3.0-rc.4",
    };
    mocks.getToolInstallationUpdates.mockImplementation(async (tool: string) =>
      tool === "dsh"
        ? [{ installation: primary, latest_version: "0.3.0-rc.4", plan }]
        : [],
    );
    await renderApps();
    await waitFor(() => expect(updateButton("DeepSeek Harness")).toBeEnabled());
    expect(
      card("DeepSeek Harness").queryByRole("button", {
        name: "appsPage.manualUpdateGuide",
      }),
    ).toBeNull();
    expect(mocks.getToolInstallationUpdates).toHaveBeenCalledWith(
      "dsh",
      undefined,
      true,
    );
    fireEvent.click(updateButton("DeepSeek Harness"));
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.click(
      dialog.getByRole("button", { name: "settings.toolUpgradeConfirmBtn" }),
    );
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1),
    );
    expect(mocks.runToolLifecycleAction.mock.calls[0][6]).toEqual(plan);
  });

  it.each([
    { blocked: false, fail: false, mode: "ok" },
    { blocked: false, fail: false, mode: "coupled" },
    { blocked: true, fail: false, mode: "ok" },
    { blocked: false, fail: true, mode: "ok" },
    { blocked: false, fail: false, mode: "missing" },
    { blocked: false, fail: false, mode: "unrunnable" },
    { blocked: false, fail: false, mode: "fallback" },
    { blocked: false, fail: false, mode: "prerelease" },
  ])(
    "updates eligible default and secondary copies without bypassing Node requirements (blocked=$blocked, fail=$fail, mode=$mode)",
    async ({ blocked, fail, mode }) => {
      outdated.clear();
      outdated.add("kimi");
      const primary = candidate(null, {
        path: "/home/test/.local/bin/kimi",
        real_path: "/home/test/kimi/native",
        version: "1.0.0",
        source: "curl",
        is_path_default: true,
      });
      const secondary = candidate(null, {
        path: "/home/test/npm/bin/kimi",
        real_path:
          "/home/test/npm/lib/node_modules/@moonshot-ai/kimi-code/bin/kimi",
        version: "1.0.0",
        source: "npm",
        is_path_default: false,
      });
      const plan = {
        tool: "kimi",
        path: secondary.path,
        real_path: secondary.real_path!,
        source: "npm",
        version: secondary.version,
        command: "update secondary",
      };
      mocks.getToolInstallationReports.mockImplementation(
        async (tools: string[]) =>
          tools.map((tool) =>
            report(
              tool,
              tool === "kimi" ? { installs: [primary, secondary] } : {},
            ),
          ),
      );
      mocks.getToolInstallationUpdates.mockImplementation(
        async (tool: string) =>
          tool === "kimi"
            ? [
                { installation: secondary, latest_version: "2.0.0", plan },
                ...(blocked || mode === "prerelease"
                  ? [
                      {
                        installation: primary,
                        latest_version:
                          mode === "prerelease" ? "2.1.0-beta.1" : "2.0.0",
                        update_blocked_by_node: blocked
                          ? {
                              required: ">=24",
                              current: "22",
                            }
                          : undefined,
                      },
                    ]
                  : []),
              ]
            : [],
      );
      let defaultRan = false;
      let secondaryRan = false;
      mocks.probeToolInstallations.mockImplementation(async (tools: string[]) =>
        tools.map((tool) =>
          report(
            tool,
            tool === "kimi"
              ? {
                  installs:
                    mode === "missing"
                      ? []
                      : defaultRan && mode === "fallback"
                        ? [secondary]
                        : [
                            {
                              ...primary,
                              version: defaultRan ? "2.0.0" : "1.0.0",
                              runnable: !(defaultRan && mode === "unrunnable"),
                              error:
                                defaultRan && mode === "unrunnable"
                                  ? "default probe failed"
                                  : null,
                            },
                            {
                              ...secondary,
                              version:
                                secondaryRan ||
                                (defaultRan && mode === "coupled")
                                  ? "2.0.0"
                                  : "1.0.0",
                            },
                          ],
                  needs_confirmation: true,
                  confirmation_token:
                    mode === "missing" ? undefined : "default-snapshot",
                  anchored: mode !== "missing",
                  command: mode === "missing" ? "" : "update default",
                }
              : {},
          ),
        ),
      );
      mocks.runToolLifecycleAction.mockImplementation(
        async (...args: unknown[]) => {
          if (fail)
            throw new Error(args[6] ? "secondary failed" : "default failed");
          if (!args[6]) defaultRan = true;
          else secondaryRan = true;
          upgraded.add("kimi");
        },
      );
      await renderApps();
      await waitFor(() => expect(updateAllButton()).toBeEnabled());
      fireEvent.click(updateAllButton());
      const dialog = await screen.findByRole("dialog");
      fireEvent.click(
        within(dialog).getByRole("button", {
          name: "settings.toolUpgradeConfirmBtn",
        }),
      );
      await waitFor(() =>
        expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(
          blocked ||
            mode === "prerelease" ||
            mode === "missing" ||
            mode === "coupled"
            ? 1
            : 2,
        ),
      );
      if (!blocked && mode !== "prerelease" && mode !== "missing")
        expect(mocks.runToolLifecycleAction.mock.calls[0]).toEqual([
          ["kimi"],
          "update",
          {},
          undefined,
          "default-snapshot",
        ]);
      if (mode === "coupled") {
        await waitFor(() => expect(mocks.success).toHaveBeenCalled());
        expect(mocks.warning).not.toHaveBeenCalled();
        expect(mocks.error).not.toHaveBeenCalled();
      } else {
        expect(
          mocks.runToolLifecycleAction.mock.calls[
            blocked || mode === "prerelease" || mode === "missing" ? 0 : 1
          ][6],
        ).toEqual(plan);
      }
      if (mode === "unrunnable" || mode === "fallback")
        await waitFor(() =>
          expect(mocks.warning).toHaveBeenCalledWith(
            expect.anything(),
            expect.objectContaining({
              description: expect.stringContaining(
                mode === "fallback"
                  ? "appsPage.installUpdateUnverified"
                  : "default probe failed",
              ),
            }),
          ),
        );
      if (fail)
        await waitFor(() =>
          expect(mocks.error).toHaveBeenCalledWith(
            expect.anything(),
            expect.objectContaining({
              description: expect.stringMatching(
                /default failed[\s\S]*secondary failed/,
              ),
            }),
          ),
        );
    },
    15000,
  );

  it.each([false, true])(
    "waits for current prerelease ownership before enabling the complete batch (refresh=%s)",
    async (refresh) => {
      outdated.clear();
      outdated.add("claude");
      outdated.add("kimi");
      const original = mocks.getManagedToolVersions.getMockImplementation()!;
      mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
        (await original(tools)).map((tool: ToolVersions[number]) =>
          tool.name === "claude"
            ? { ...tool, version: "2.1.0", latest_version: "2.2.0-next.1" }
            : tool,
        ),
      );
      const pending = deferred<ToolInstallationReport[]>();
      mocks.getToolInstallationReports.mockReturnValue(pending.promise);
      if (refresh)
        mocks.getToolInstallationReports.mockResolvedValueOnce([
          report("claude", {
            installs: [
              candidate(null, { source: "npm", is_path_default: true }),
            ],
          }),
          report("kimi"),
        ]);
      await renderApps();
      if (refresh) {
        await waitFor(() => expect(updateAllButton()).toBeEnabled());
        fireEvent.click(
          screen.getByRole("button", { name: "appsPage.checkUpdates" }),
        );
        await waitFor(() =>
          expect(mocks.getToolInstallationReports).toHaveBeenCalledTimes(2),
        );
      }
      await waitFor(() =>
        expect(screen.getByText("appsPage.checkUpdates")).toHaveAttribute(
          "aria-hidden",
          "false",
        ),
      );
      await waitFor(() => expect(updateAllButton()).toBeDisabled());
      await act(async () =>
        pending.resolve([
          report("claude", {
            installs: [
              candidate(null, {
                source: "curl",
                version: "2.1.0",
                is_path_default: true,
              }),
            ],
          }),
          report("kimi"),
        ]),
      );
      await waitFor(() => expect(updateAllButton()).toBeEnabled());
      mocks.probeToolInstallations.mockImplementation(async (tools: string[]) =>
        tools.map((tool) => report(tool, { needs_confirmation: true })),
      );
      fireEvent.click(updateAllButton());
      await waitFor(() =>
        expect(mocks.probeToolInstallations).toHaveBeenCalledWith(
          ["claude", "kimi"],
          false,
          undefined,
          true,
        ),
      );
      expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    },
  );

  it("does not execute a rejected npm prerelease plan through the generic updater", async () => {
    outdated.clear();
    outdated.add("claude");
    const original = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      (await original(tools)).map((tool: ToolVersions[number]) =>
        tool.name === "claude"
          ? { ...tool, version: "2.1.0", latest_version: "2.2.0-next.1" }
          : tool,
      ),
    );
    const primary = candidate(null, {
      source: "npm",
      version: "2.1.0",
      is_path_default: true,
    });
    mocks.probeToolInstallations.mockResolvedValue([
      report("claude", {
        installs: [primary],
        anchored: true,
        confirmation_token: "npm-snapshot",
        update_plan: {
          tool: "claude",
          path: primary.path,
          real_path: primary.real_path!,
          version: "2.1.0",
          source: "npm",
          command: "npm install -g @anthropic-ai/claude-code@latest",
        },
      }),
    ]);
    const snapshot = mocks.probeToolInstallations.getMockImplementation()!;
    mocks.getToolInstallationReports.mockImplementation(
      async (tools: string[]) =>
        tools
          .map((tool) => (tool === "claude" ? undefined : report(tool)))
          .filter(Boolean)
          .concat(await snapshot(["claude"])),
    );
    await renderApps();
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: /settings\.updateAllTools/ }),
      ).toBeNull(),
    );
    fireEvent.click(updateButton("Claude Code"));
    await waitFor(() =>
      expect(mocks.warning).toHaveBeenCalledWith(
        "appsPage.installPrereleaseUpdate",
      ),
    );
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("passes the reviewed upgrade token when confirming an installation", async () => {
    const user = userEvent.setup();
    mocks.probeToolInstallations.mockResolvedValueOnce([
      report("claude", {
        needs_confirmation: true,
        confirmation_token: "reviewed-token",
      }),
    ]);
    await renderApps();
    await user.click(updateButton("Claude Code"));
    const dialog = within(await screen.findByRole("dialog"));
    await user.click(
      dialog.getByRole("button", { name: "settings.toolUpgradeConfirmBtn" }),
    );
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
      ["claude"],
      "update",
      {},
      undefined,
      "reviewed-token",
    );
  });

  it("opens the selected app’s install commands while another app is upgrading", async () => {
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
    fireEvent.click(install);
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByRole("heading", { name: "Codex" })).toBeVisible();
    expect(
      dialog.getByText("npm install -g @openai/codex@latest"),
    ).toBeVisible();
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    fireEvent.click(
      dialog.getByRole("button", { name: "appsPage.installOfficialSite" }),
    );
    expect(mocks.openExternal).toHaveBeenLastCalledWith(
      "https://github.com/openai/codex/releases/latest",
    );
    fireEvent.click(dialog.getByRole("button", { name: "common.close" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(install).toBeEnabled();
    expect(updateButton("Claude Code")).toBeDisabled();
    await act(async () => claudeRun.resolve());
  });

  it.each([
    ["curl", "curl", false],
    ["Homebrew", "homebrew", false],
    ["curl", "curl", true],
  ] as const)(
    "shows Codex installation actions for %s (%s, desktop=%s)",
    async (label, method, withDesktop) => {
      const platform = onHost("macos");
      const run = deferred<void>();
      try {
        missing.add("codex");
        const getVersions =
          mocks.getManagedToolVersions.getMockImplementation()!;
        mocks.getManagedToolVersions.mockImplementation(
          async (tools: string[]) =>
            (await getVersions(tools)).map((tool: ToolVersions[number]) =>
              tool.name === "codex" ? { ...tool, env_type: "macos" } : tool,
            ),
        );
        if (withDesktop) {
          const getVersions =
            mocks.getManagedToolVersions.getMockImplementation()!;
          mocks.getManagedToolVersions.mockImplementation(
            async (tools: string[]) =>
              (await getVersions(tools)).map((tool: ToolVersions[number]) =>
                tool.name === "codex"
                  ? {
                      ...tool,
                      version: null,
                      desktop_managed: true,
                      env_type: "macos",
                      desktop_installation: {
                        path: "/Applications/ChatGPT.app",
                        version: "26.1117.41037",
                      },
                    }
                  : tool,
              ),
          );
        }
        mocks.runToolLifecycleAction.mockImplementation(async () => {
          await run.promise;
          missing.delete("codex");
        });
        const newPath = "/tmp/cc-switch-qa/bin/codex";
        const newCopy = candidate(null, {
          path: newPath,
          source: method,
          version: "2.0.0",
        });
        mocks.probeToolInstallations.mockImplementation(async () => [
          report("codex", {
            installs: missing.has("codex")
              ? []
              : [
                  newCopy,
                  candidate(null, {
                    path: "/tmp/cc-switch-qa/npm/bin/codex",
                    source: "npm",
                    version: "1.0.0",
                    is_path_default: false,
                  }),
                ],
            is_conflict: true,
          }),
        ]);
        await renderApps();
        if (withDesktop) {
          const user = userEvent.setup();
          await openInstallCommands(user);
          await user.click(
            within(screen.getByRole("dialog")).getByRole("button", {
              name: "Codex",
            }),
          );
        } else {
          fireEvent.click(
            card("Codex").getByRole("button", { name: "settings.toolInstall" }),
          );
        }
        const dialog = within(screen.getByRole("dialog"));
        if (withDesktop) {
          const status = dialog.getAllByText(
            "appsPage.installAlreadyInstalled",
          )[0];
          expect(
            within(status.parentElement!).getByText(
              "appsPage.installedFromOfficialClient",
            ),
          ).toBeVisible();
        }
        const install = await dialog.findByRole("button", {
          name: `settings.toolInstall ${label}`,
        });
        expect(
          dialog.getByRole("button", { name: `common.copy ${label}` })
            .nextElementSibling,
        ).toBe(install);
        fireEvent.click(install);
        await waitFor(() =>
          expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
            ["codex"],
            "install",
            {},
            undefined,
            undefined,
            method,
          ),
        );
        expect(install).toBeDisabled();
        expect(
          dialog
            .queryByRole("button", { name: "settings.toolInstall npm" })
            ?.hasAttribute("disabled") ?? true,
        ).toBe(true);
        await act(async () => run.resolve());
        await waitFor(() =>
          expect(
            dialog.getAllByText("appsPage.installAlreadyInstalled").length,
          ).toBeGreaterThanOrEqual(2),
        );
        expect(
          dialog.getByRole("button", {
            name: `settings.toolInstall ${label}`,
          }),
        ).toBeEnabled();
        const status = dialog.getAllByText(
          "appsPage.installAlreadyInstalled",
        )[0];
        const channels = within(status.parentElement!);
        expect(
          channels.getByText(method === "homebrew" ? "Homebrew" : "curl"),
        ).toBeVisible();
        if (withDesktop) {
          expect(
            channels.getByText("appsPage.installedFromOfficialClient"),
          ).toBeVisible();
        }
        expect(
          dialog.getByRole("button", { name: `common.copy ${label}` }),
        ).toBeEnabled();
        expect(mocks.success).toHaveBeenCalledWith(
          "settings.toolActionDone",
          expect.anything(),
        );
        fireEvent.click(dialog.getByRole("button", { name: "common.close" }));
        if (withDesktop) {
          fireEvent.click(
            card("Codex").getByRole("button", {
              name: "appsPage.otherInstalls",
            }),
          );
        }
        expect(
          (await card("Codex").findAllByText(newPath)).length,
        ).toBeGreaterThan(0);
        expect(
          card("Codex").getByRole("button", {
            name: "appsPage.rowMoreActions",
          }),
        ).toBeInTheDocument();
        expect(
          card("Codex").queryByRole("button", { name: "settings.toolInstall" }),
        ).toBeNull();
      } finally {
        platform.mockRestore();
      }
    },
  );

  it("recovers a transient missing-tool result automatically without rechecking healthy tools", async () => {
    const { TOOL_NAMES } = await import("@/components/apps/useToolManagement");
    const { AppsPage } = await import("@/components/apps/AppsPage");
    vi.useFakeTimers();
    try {
      missing.add("grok");
      mountApps(AppsPage);
      await act(async () => {});
      expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
        TOOL_NAMES.length,
      );
      missing.delete("grok");
      mocks.listToolInstallations.mockResolvedValueOnce([
        report("grok", {
          installs: [
            {
              path: "C:/tools/grok.exe",
              version: "2.0.0",
              runnable: true,
              error: null,
              source: "system",
              is_path_default: true,
            },
          ],
        }),
      ]);

      await act(async () => vi.advanceTimersByTimeAsync(2000));
      expect(isReady("Grok Build")).toBe(true);
      expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
        TOOL_NAMES.length + 1,
      );
      expect(mocks.getManagedToolVersions).toHaveBeenLastCalledWith(
        ["grok"],
        {},
      );
      expect(card("Grok Build").getByText("C:/tools/grok.exe")).toBeVisible();
      expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
    } finally {
      cleanup();
      vi.useRealTimers();
    }
  });

  it("rechecks only expired failures on remount while keeping successful versions cached", async () => {
    const { TOOL_NAMES } = await import("@/components/apps/useToolManagement");
    missing.add("grok");
    const view = await renderApps();
    view.unmount();
    missing.delete("grok");
    const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 31_000);
    try {
      await renderApps();
      await waitFor(() => expect(isReady("Grok Build")).toBe(true));
      expect(mocks.getManagedToolVersions).toHaveBeenCalledTimes(
        TOOL_NAMES.length + 1,
      );
      expect(mocks.getManagedToolVersions).toHaveBeenLastCalledWith(
        ["grok"],
        {},
      );
    } finally {
      now.mockRestore();
    }
  });

  // 与上游不同：Web 保留行上的「重试」（第二波 G1），没探到版本时单独重查这一个工具
  it("keeps a retry button next to install for tools that are not detected", async () => {
    missing.add("grok");
    await renderApps();
    expect(card("Grok Build").getByText("appsPage.notDetected")).toBeVisible();
    expect(
      card("Grok Build").getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
    missing.delete("grok");
    fireEvent.click(
      card("Grok Build").getByRole("button", { name: "common.retry" }),
    );
    await waitFor(() => expect(isReady("Grok Build")).toBe(true));
    expect(
      card("Grok Build").queryByRole("button", { name: "common.retry" }),
    ).toBeNull();
  });

  it("does not offer another installation when a failed version probe still has an installation path", async () => {
    missing.add("grok");
    const grokReport = report("grok", {
      installs: [
        {
          path: "C:/tools/grok.exe",
          version: null,
          runnable: false,
          error: null,
          source: "system",
          is_path_default: true,
        },
      ],
    });
    mocks.listToolInstallations.mockResolvedValueOnce([grokReport]);
    mocks.getToolInstallationReports.mockResolvedValueOnce([grokReport]);
    await renderApps();
    expect(card("Grok Build").getByText("C:/tools/grok.exe")).toBeVisible();
    expect(
      card("Grok Build").queryByRole("button", {
        name: "settings.toolInstall",
      }),
    ).toBeNull();
    expect(
      card("Grok Build").getByRole("button", { name: "common.retry" }),
    ).toBeEnabled();
  });

  it("keeps WSL installation available when only a Windows installation is found", async () => {
    missing.add("grok");
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((tool) =>
        tool.name === "grok"
          ? { ...tool, env_type: "wsl", wsl_distro: "Ubuntu-22.04" }
          : tool,
      ),
    );
    mocks.listToolInstallations.mockResolvedValueOnce([
      report("grok", { installs: [candidate(uninstallPlan("grok"))] }),
    ]);
    await renderApps();
    expect(card("Grok Build").getByText(/Ubuntu-22.04/)).toBeVisible();
    expect(
      card("Grok Build").getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
  });

  it.each(["focus", "remount"])(
    "restores installation after an external uninstall on %s",
    async (trigger) => {
      const initialReport = report("grok", {
        installs: [candidate(uninstallPlan("grok"))],
      });
      mocks.listToolInstallations.mockResolvedValueOnce([initialReport]);
      mocks.getToolInstallationReports.mockResolvedValueOnce([initialReport]);
      const view = await renderApps();
      expect(
        card("Grok Build").getByText(uninstallPlan("grok").path),
      ).toBeVisible();
      missing.add("grok");
      mocks.listToolInstallations.mockResolvedValueOnce([report("grok")]);
      const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 600_001);
      try {
        if (trigger === "focus") {
          await act(async () => window.dispatchEvent(new Event("focus")));
        } else {
          view.unmount();
          await renderApps();
        }
        await waitFor(() =>
          expect(
            card("Grok Build").getByRole("button", {
              name: "settings.toolInstall",
            }),
          ).toBeEnabled(),
        );
        expect(
          card("Grok Build").queryByText(uninstallPlan("grok").path),
        ).toBeNull();
        expect(mocks.listToolInstallations).toHaveBeenCalledTimes(2);
        expect(mocks.listToolInstallations).toHaveBeenLastCalledWith(["grok"]);
      } finally {
        now.mockRestore();
      }
    },
  );

  it("rechecks a cached path on check updates when the tool is still not detected", async () => {
    missing.add("grok");
    const initialReport = report("grok", {
      installs: [candidate(uninstallPlan("grok"))],
    });
    mocks.listToolInstallations.mockResolvedValueOnce([initialReport]);
    mocks.getToolInstallationReports.mockResolvedValueOnce([initialReport]);
    await renderApps();
    expect(
      card("Grok Build").queryByRole("button", {
        name: "settings.toolInstall",
      }),
    ).toBeNull();
    mocks.listToolInstallations.mockResolvedValue([report("grok")]);
    fireEvent.click(
      screen.getByRole("button", { name: "appsPage.checkUpdates" }),
    );
    await waitFor(() =>
      expect(
        card("Grok Build").getByRole("button", {
          name: "settings.toolInstall",
        }),
      ).toBeEnabled(),
    );
    expect(
      card("Grok Build").queryByText(uninstallPlan("grok").path),
    ).toBeNull();
    expect(
      mocks.listToolInstallations.mock.calls.length,
    ).toBeGreaterThanOrEqual(2);
    expect(mocks.getManagedToolVersions).toHaveBeenCalledWith(["grok"], {});
    expect(mocks.runToolLifecycleAction).not.toHaveBeenCalled();
  });
});
describe("AppsPage OpenCode Desktop bundled CLI", () => {
  beforeEach(() => {
    outdated.add("opencode");
  });

  /** 安装概览：OpenCode 命令行默认用的是 Desktop 自带的那份，可选再带一份独立安装。 */
  function listWithDesktopOpenCode(standaloneIsDefault = false, isWsl = false) {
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
        is_wsl: isWsl && tool === "opencode",
      })),
    );
  }

  it("keeps OpenCode in WSL updatable when Windows also has the Desktop CLI", async () => {
    listWithDesktopOpenCode(false, true);
    const getVersions = mocks.getManagedToolVersions.getMockImplementation()!;
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await getVersions(tools)) as ToolVersions).map((tool) =>
        tool.name === "opencode"
          ? { ...tool, env_type: "wsl", wsl_distro: "Ubuntu" }
          : tool,
      ),
    );
    await renderApps();
    expect(card("OpenCode").getByText(/Ubuntu/)).toBeVisible();
    expect(updateButton("OpenCode")).toBeEnabled();
  });

  it("shows the update dot only for the selected Qoder edition", async () => {
    outdated.clear();
    outdated.add("qodercn");
    const { checkToolUpdatesInBackground, useToolUpdatesAvailable } =
      await import("@/components/apps/useToolManagement");
    const { result, rerender } = renderHook(
      ({ edition }: { edition: "qoder" | "qodercn" }) =>
        useToolUpdatesAvailable(edition),
      { initialProps: { edition: "qoder" as "qoder" | "qodercn" } },
    );
    await act(async () => {
      await checkToolUpdatesInBackground();
    });
    expect(result.current).toBe(false);
    rerender({ edition: "qodercn" });
    expect(result.current).toBe(true);
  });
});
