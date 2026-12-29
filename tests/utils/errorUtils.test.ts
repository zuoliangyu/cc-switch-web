import { describe, expect, it, vi } from "vitest";
import {
  translateMcpBackendError,
  translateToolUninstallError,
} from "@/utils/errorUtils";

describe("error utilities", () => {
  it("maps the MCP servers Pi refuses to localized messages", () => {
    const t = vi.fn(
      (key: string, opts?: Record<string, unknown>) =>
        `${key}${opts ? JSON.stringify(opts) : ""}`,
    );

    expect(
      translateMcpBackendError(
        "MCP 校验失败: Pi 不支持 SSE 连接方式的 MCP 服务器，请改用 HTTP（streamable HTTP）",
        t,
      ),
    ).toBe("mcp.error.piSseUnsupported");
    expect(
      translateMcpBackendError(
        "MCP 校验失败: Pi 的 MCP 服务器名只能包含字母、数字、_ 和 -：bad name",
        t,
      ),
    ).toBe('mcp.error.piInvalidName{"id":"bad name"}');
    expect(
      translateMcpBackendError(
        "MCP 校验失败: Pi 把只差 - 和 _ 的服务器名视为同一个：dev_tools 与已有的 dev-tools 冲突",
        t,
      ),
    ).toBe('mcp.error.piNameConflict{"id":"dev_tools","other":"dev-tools"}');
  });

  it.each([
    [
      "Cannot automatically uninstall Claude Code at C:\\Tools\\claude.exe. Use the original installer or package manager to uninstall it.",
      "cannotAutoUninstall",
      { tool: "Claude Code", path: "C:\\Tools\\claude.exe" },
    ],
    [
      "Claude Code is still installed at C:\\Tools\\claude.exe. Use the original installer or package manager to uninstall it.",
      "stillInstalledAt",
      { tool: "Claude Code", path: "C:\\Tools\\claude.exe" },
    ],
    [
      "Cannot remove C:\\Tools\\claude.exe: Access is denied",
      "cannotRemoveFile",
      { path: "C:\\Tools\\claude.exe", detail: "Access is denied" },
    ],
    [
      "Cannot verify removal of C:\\Tools\\codex.cmd: permission denied",
      "cannotVerifyRemoval",
      { path: "C:\\Tools\\codex.cmd", detail: "permission denied" },
    ],
    [
      "This CLI is managed by the desktop application.",
      "desktopManaged",
      undefined,
    ],
    [
      "Cannot automatically uninstall Codex: Homebrew package my-codex is not a verified owner. Use the original installer or package manager.",
      "unverifiedHomebrewOwner",
      { tool: "Codex", package: "my-codex" },
    ],
    [
      "Cannot find the Homebrew executable at /opt/homebrew/bin/brew. Use the original package manager to uninstall this application.",
      "homebrewExecutableNotFound",
      { path: "/opt/homebrew/bin/brew" },
    ],
    [
      "Installation changed since the uninstall preview. Check installations and confirm again.",
      "changedSincePreview",
      undefined,
    ],
    [
      "Installation changed during uninstall. Check installations and try again.",
      "changedDuringUninstall",
      undefined,
    ],
    [
      "Refusing to remove directory /usr/local/bin",
      "refusingRemoveDirectory",
      { path: "/usr/local/bin" },
    ],
    [
      "Cannot inspect WSL installation: wsl failed",
      "cannotInspectWsl",
      { detail: "wsl failed" },
    ],
    [
      "Cannot identify the WSL installation paths. Use the original installer to uninstall it.",
      "cannotIdentifyWsl",
      undefined,
    ],
    ["Application is still installed", "stillInstalled", undefined],
    [
      "The uninstall plan does not match the selected tool.",
      "invalidPlan",
      undefined,
    ],
  ])("卸载报错有对应文案：%s", (message, key, params) => {
    const t = vi.fn(
      (name: string, opts?: Record<string, unknown>) =>
        `${name}${opts ? JSON.stringify(opts) : ""}`,
    );
    expect(translateToolUninstallError(message, t)).toBe(
      `settings.toolUninstallError.${key}${params ? JSON.stringify(params) : ""}`,
    );
  });

  it("认不出的卸载报错返回空字符串，由调用方显示原文", () => {
    expect(translateToolUninstallError("unrelated error", vi.fn())).toBe("");
  });
});
