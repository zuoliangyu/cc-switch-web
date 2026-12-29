import { vi, expect, it, describe } from "vitest";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import {
  mocks,
  report,
  uninstallPlan,
  candidate,
  upgraded,
  missing,
  card,
  manageInstallations,
  openUninstall,
  rowApps,
  renderApps,
} from "./appsPageTestHelpers";
import type { ToolVersions } from "./appsPageTestHelpers";

// 其余卸载流程（选副本、取消、失败重试、Hermes 残留提示等）在 AppsPage.test.tsx
describe("AppsPage uninstall flows", () => {
  it("uninstalls only the selected international copy while the China edition remains active", async () => {
    mocks.settings = { qoderEdition: "cn" };
    const globalPlan = uninstallPlan("qoder");
    const chinaPlan = uninstallPlan("qodercn");
    mocks.getToolInstallationReports.mockImplementation(
      async (names: string[]) =>
        names.map((tool) =>
          report(tool, {
            installs:
              tool === "qoder" || tool === "qodercn"
                ? [candidate(tool === "qoder" ? globalPlan : chinaPlan)]
                : [],
          }),
        ),
    );
    const user = userEvent.setup();
    await renderApps();
    const details = await manageInstallations("Qoder CLI CN", user);
    expect(details.getByText(chinaPlan.path)).toBeVisible();
    const globalCopy = within(
      details.getByText(globalPlan.path).closest("li")!,
    );
    await user.click(
      globalCopy.getByRole("button", { name: "settings.toolUninstall" }),
    );
    const dialog = within(await screen.findByRole("dialog"));
    expect(await dialog.findByText(globalPlan.path)).toBeVisible();
    expect(dialog.queryByText(chinaPlan.path)).toBeNull();
    await user.click(
      dialog.getByRole("button", { name: "settings.toolUninstall" }),
    );
    await waitFor(() =>
      expect(mocks.runToolLifecycleAction).toHaveBeenCalledWith(
        ["qoder"],
        "uninstall",
        {},
        globalPlan,
      ),
    );
    expect(mocks.runToolLifecycleAction).toHaveBeenCalledTimes(1);
    expect(mocks.autoSaveSettings).not.toHaveBeenCalled();
    expect(details.getByText(chinaPlan.path)).toBeVisible();
  });

  it("reports the Official desktop copy after removing the last standalone CLI", async () => {
    const original = mocks.getManagedToolVersions.getMockImplementation()!;
    const desktop = {
      path: "/Applications/ChatGPT.app",
      version: "26.1117.41037",
      bundled_cli_version: "0.171.0-alpha.13",
    };
    const plan = uninstallPlan("codex");
    const npm = candidate(plan, { source: "npm", version: "0.171.0" });
    mocks.getManagedToolVersions.mockImplementation(async (tools: string[]) =>
      ((await original(tools)) as ToolVersions).map((version) =>
        version.name === "codex"
          ? {
              ...version,
              desktop_installation: desktop,
              desktop_managed: true,
              version: null,
              latest_version: null,
            }
          : version,
      ),
    );
    const reports = async (tools: string[]) =>
      tools.map((tool) =>
        report(tool, {
          installs: tool === "codex" && !upgraded.has(tool) ? [npm] : [],
        }),
      );
    mocks.getToolInstallationReports.mockImplementation(reports);
    mocks.probeToolInstallations.mockImplementation(reports);
    mocks.prepareToolUninstall.mockResolvedValueOnce([npm]);
    const user = userEvent.setup();
    await renderApps();
    const app = card("Codex");
    const details = await manageInstallations("Codex", user);
    await user.click(
      await details.findByRole("button", { name: "settings.toolUninstall" }),
    );
    const dialog = within(await screen.findByRole("dialog"));
    expect(await dialog.findByText(npm.path)).toBeVisible();
    await user.click(
      dialog.getByRole("button", { name: "settings.toolUninstall" }),
    );
    await waitFor(() =>
      expect(mocks.info).toHaveBeenCalledWith(
        "settings.toolUninstallRemaining",
        { description: "Codex\nOfficial 26.1117.41037", closeButton: true },
      ),
    );
    expect(app.queryByText(npm.path)).toBeNull();
    expect(
      app.queryByRole("button", { name: "settings.toolUninstall" }),
    ).toBeNull();
    expect(app.getAllByText(desktop.version).length).toBeGreaterThan(0);
  });

  it("refreshes overviews after uninstalling the last copy so the row leaves the installed group", async () => {
    mocks.listToolInstallations.mockImplementation(async (tools: string[]) =>
      tools.map((tool) => ({
        tool,
        installs:
          tool === "claude" && !missing.has("claude")
            ? [
                {
                  path: "C:/tools/claude.cmd",
                  source: "npm",
                  is_path_default: true,
                },
              ]
            : [],
        is_wsl: false,
      })),
    );
    mocks.runToolLifecycleAction.mockImplementation(
      async ([tool]: string[]) => {
        missing.add(tool);
      },
    );

    await renderApps();
    expect(rowApps("appsPage.sectionInstalled")).toContain("claude");
    mocks.listToolInstallations.mockClear();

    await openUninstall("Claude Code");
    fireEvent.click(
      await within(screen.getByRole("dialog")).findByRole("button", {
        name: "settings.toolUninstall",
      }),
    );

    await waitFor(() =>
      expect(mocks.listToolInstallations).toHaveBeenCalledWith(["claude"]),
    );
    await waitFor(() =>
      expect(rowApps("appsPage.sectionInstalled")).not.toContain("claude"),
    );
    expect(rowApps("appsPage.sectionNotInstalled")).toContain("claude");
    expect(
      card("Claude Code").getByRole("button", { name: "settings.toolInstall" }),
    ).toBeEnabled();
  });

  it("localizes backend unavailable_reason strings in the uninstall confirm dialog", async () => {
    mocks.prepareToolUninstall.mockResolvedValueOnce([
      candidate(null, {
        path: "C:\\Tools\\claude.exe",
        unavailable_reason:
          "Cannot automatically uninstall Claude Code at C:\\Tools\\claude.exe. Use the original installer or package manager to uninstall it.",
      }),
    ]);
    await renderApps();
    await openUninstall("Claude Code");
    const dialog = within(screen.getByRole("dialog"));
    expect(
      await dialog.findByText(
        "settings.toolUninstallError.cannotAutoUninstall",
      ),
    ).toBeInTheDocument();
  });

  it("localizes backend uninstall execution error strings in failure toasts", async () => {
    mocks.runToolLifecycleAction.mockRejectedValueOnce(
      new Error(
        "Claude Code is still installed at C:/tools/claude.exe. Use the original installer or package manager to uninstall it.",
      ),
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
            description: "settings.toolUninstallError.stillInstalledAt",
            closeButton: true,
          },
        ),
      );
    } finally {
      errorLog.mockRestore();
    }
  });
});
