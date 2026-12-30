import { describe, expect, it } from "vitest";
import { qoderEdition, qoderToolId } from "@/config/qoder";
import { getInstallChannels } from "@/components/apps/installCommands";
import { uninstallCommandsFor } from "@/components/apps/toolUninstallCommands";

describe("Qoder edition selection", () => {
  it.each(["zh", "zh-CN", "zh-TW", "zh-Hant"])(
    "defaults %s to China",
    (language) => {
      expect(qoderEdition(undefined, language)).toBe("cn");
    },
  );

  it.each(["en", "ja", "tr"])("defaults %s to international", (language) => {
    expect(qoderEdition(undefined, language)).toBe("global");
  });

  it("keeps a manual choice when the language changes", () => {
    expect(qoderEdition({ qoderEdition: "global", language: "zh" })).toBe(
      "global",
    );
    expect(qoderEdition({ qoderEdition: "cn", language: "en" })).toBe("cn");
  });

  it("uses the backend's effective edition over the browser language", () => {
    // 后端没存界面语言时按服务进程区域回落，前端只跟它走
    expect(qoderEdition({ effectiveQoderEdition: "global" }, "zh")).toBe(
      "global",
    );
    expect(qoderEdition({ effectiveQoderEdition: "cn" }, "en")).toBe("cn");
    // 手动选的仍然优先（保存前的乐观更新）
    expect(
      qoderEdition({ qoderEdition: "cn", effectiveQoderEdition: "global" }),
    ).toBe("cn");
  });

  it("follows the interface language until a fresh install has been set up", () => {
    // 提交初次选择时界面语言才存到后端，在那之前后端给的是按服务进程区域的回落
    const fresh = {
      initialSetup: "waiting",
      effectiveQoderEdition: "global",
    } as const;
    expect(qoderEdition(fresh, "zh")).toBe("cn");
    expect(qoderEdition({ ...fresh, qoderEdition: "global" }, "zh")).toBe(
      "global",
    );
    // 已经放行、后端在按自己的版本读写：跟它走
    expect(qoderEdition({ ...fresh, initialSetup: "released" }, "zh")).toBe(
      "global",
    );
  });

  it("maps each edition to its CLI tool", () => {
    expect(qoderToolId("global")).toBe("qoder");
    expect(qoderToolId("cn")).toBe("qodercn");
  });

  it("offers the international cask only on supported platforms and only for its edition", () => {
    for (const platform of ["linux", "macos"] as const) {
      expect(getInstallChannels("qoder", platform)).toContainEqual({
        name: "Homebrew",
        method: "homebrew",
        command: "brew install --cask qoderai/qoder/qodercli",
      });
      expect(
        getInstallChannels("qodercn", platform).some(
          (c) => c.method === "homebrew",
        ),
      ).toBe(false);
    }
    // 架构取自服务端，不是打包时的目标架构
    for (const tool of ["qoder", "qodercn"] as const) {
      expect(getInstallChannels(tool, "windows", "aarch64")).toHaveLength(1);
      expect(
        getInstallChannels(tool, "windows", "aarch64")[0].guide,
      ).toBeTruthy();
      expect(
        getInstallChannels(tool, "linux", "aarch64").some(
          (c) => c.method === "curl",
        ),
      ).toBe(true);
    }
  });

  it.each(["qoder", "qodercn"] as const)(
    "uses official PowerShell and CMD scripts in the %s Windows install instructions",
    (tool) => {
      const channels = getInstallChannels(tool, "windows", "x86_64");
      const psCommand =
        channels.find((channel) => channel.name === "PowerShell")?.command ??
        "";
      const cmdCommand =
        channels.find((channel) => channel.name === "Command Prompt (CMD)")
          ?.command ?? "";
      expect(psCommand).toBe(
        tool === "qoder"
          ? "irm https://qoder.com/install.ps1 | iex"
          : "irm https://qoder.cn/install.ps1 | iex",
      );
      expect(cmdCommand).toBe(
        tool === "qoder"
          ? "curl -fsSL https://qoder.com/install.cmd -o install.cmd && install.cmd"
          : "curl -fsSL https://qoder.cn/install.cmd -o install.cmd && install.cmd",
      );
    },
  );

  it.each(["qoder", "qodercn"] as const)(
    "pairs %s install and uninstall commands",
    (tool) => {
      const install =
        getInstallChannels(tool, "macos").find(
          (channel) => channel.method === "curl",
        )?.command ?? "";
      const uninstall = uninstallCommandsFor(
        "npm",
        () => "windows",
        tool,
      ).filter(
        (command) => command.tool === "qoder" || command.tool === "qodercn",
      );
      expect(uninstall).toHaveLength(1);
      expect(uninstall[0].tool).toBe(tool);
      expect(uninstall[0].command).toContain(
        tool === "qoder" ? "@qoder-ai/qodercli" : "@qodercn-ai/qoderclicn",
      );
      expect(install).toContain(
        tool === "qoder"
          ? "https://qoder.com/install"
          : "https://qoder.cn/install",
      );
      expect(install).not.toContain(
        tool === "qoder" ? "qoder.cn" : "https://qoder.com/install",
      );
    },
  );
});
