import { describe, expect, it } from "vitest";
import {
  workbuddyAppName,
  workbuddyDataDirDisplay,
  workbuddyEdition,
} from "@/config/workbuddy";
import { directoryFieldForApp } from "@/config/directoryApps";

describe("WorkBuddy edition selection", () => {
  it.each(["zh", "zh-CN", "zh-TW", "zh-Hant"])(
    "defaults %s to China",
    (language) => {
      expect(workbuddyEdition(undefined, language)).toBe("cn");
    },
  );

  it.each(["en", "ja", "tr"])("defaults %s to international", (language) => {
    expect(workbuddyEdition(undefined, language)).toBe("global");
  });

  it("keeps a manual choice when the language changes", () => {
    expect(
      workbuddyEdition({ workbuddyEdition: "global", language: "zh" }),
    ).toBe("global");
    expect(workbuddyEdition({ workbuddyEdition: "cn", language: "en" })).toBe(
      "cn",
    );
  });

  it("uses the backend's effective edition over the interface language", () => {
    // 英文界面的老用户：后端按 ~/.workbuddy 的使用痕迹定在国内版，前端不能自己猜成国际版
    expect(
      workbuddyEdition({ effectiveWorkbuddyEdition: "cn", language: "en" }),
    ).toBe("cn");
    // 手动选的仍然优先（保存前的乐观更新）
    expect(
      workbuddyEdition({
        workbuddyEdition: "global",
        effectiveWorkbuddyEdition: "cn",
      }),
    ).toBe("global");
  });

  it("follows the interface language until a fresh install has been set up", () => {
    const fresh = {
      initialSetup: "waiting",
      effectiveWorkbuddyEdition: "global",
    } as const;
    expect(workbuddyEdition(fresh, "zh")).toBe("cn");
    // 启动时按本机已装的那一版固定过：不看语言
    expect(
      workbuddyEdition({ ...fresh, workbuddyEdition: "global" }, "zh"),
    ).toBe("global");
    expect(workbuddyEdition({ ...fresh, initialSetup: "released" }, "zh")).toBe(
      "global",
    );
  });

  it("maps each edition to its display name and data dir", () => {
    expect(workbuddyAppName("cn")).toBe("WorkBuddy");
    expect(workbuddyAppName("global")).toBe("WorkBuddy AI");
    expect(workbuddyDataDirDisplay("cn")).toBe("~/.workbuddy");
    expect(workbuddyDataDirDisplay("global")).toBe("~/.workbuddy-ai");
  });

  it("keeps a separate directory override per edition", () => {
    expect(directoryFieldForApp("workbuddy", { workbuddyEdition: "cn" })).toBe(
      "workbuddyConfigDir",
    );
    expect(
      directoryFieldForApp("workbuddy", { workbuddyEdition: "global" }),
    ).toBe("workbuddyAiConfigDir");
  });
});
