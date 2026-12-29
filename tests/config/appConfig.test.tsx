import { describe, expect, it } from "vitest";
import {
  isAppManaged,
  orderAppIds,
  resolveFeatureApp,
  resolveVisibleApps,
} from "@/config/appConfig";
import { APP_IDS } from "@/config/appSpecs";
import type { VisibleApps } from "@/types";

/** 老版本存下来的可能只有几个应用，其余照默认显示 */
const saved = (apps: Partial<VisibleApps>) => apps as VisibleApps;

describe("enabled apps", () => {
  it("enables every app until a list exists, and none when it is empty", () => {
    for (const settings of [undefined, null, {}]) {
      expect(APP_IDS.every((app) => isAppManaged(settings, app))).toBe(true);
    }
    expect(APP_IDS.some((app) => isAppManaged({ managedApps: [] }, app))).toBe(
      false,
    );
    // 不认识的名字不影响认识的
    const settings = { managedApps: ["future-app", "claude"] };
    expect(APP_IDS.filter((app) => isAppManaged(settings, app))).toEqual([
      "claude",
    ]);
  });

  it("keeps old sidebar hiding apart from disabling", () => {
    // 以前从侧栏隐藏的应用升级后仍是启用着，只是照旧不显示
    const hidden = { visibleApps: saved({ gemini: false }) };
    expect(isAppManaged(hidden, "gemini")).toBe(true);
    expect(resolveVisibleApps(hidden).gemini).toBe(false);
    expect(resolveVisibleApps(hidden).claude).toBe(true);

    // 停用的一律不显示，不管侧栏设置怎么写
    const disabled = {
      managedApps: ["claude"],
      visibleApps: saved({ codex: true }),
    };
    expect(APP_IDS.filter((app) => resolveVisibleApps(disabled)[app])).toEqual([
      "claude",
    ]);
  });

  it("opens feature pages on an enabled app", () => {
    const candidates = ["claude", "codex", "gemini"] as const;
    // 从侧栏隐藏但还启用着的可以选（Claude Desktop 借用 Claude Code 的内容）
    expect(
      resolveFeatureApp(
        { visibleApps: saved({ claude: false }) },
        ["claude-desktop", "claude"],
        candidates,
      ),
    ).toBe("claude");
    // 停用的跳过，取侧栏里第一个显示着的，按用户排的顺序
    expect(
      resolveFeatureApp(
        { managedApps: ["codex", "gemini"], appOrder: ["gemini", "codex"] },
        ["claude"],
        candidates,
      ),
    ).toBe("gemini");
    expect(
      resolveFeatureApp({ managedApps: ["kimi"] }, ["claude"], candidates),
    ).toBeNull();
  });
});

describe("orderAppIds", () => {
  it("falls back to the default order when nothing is saved", () => {
    expect(orderAppIds(undefined)).toEqual(APP_IDS);
    expect(orderAppIds([])).toEqual(APP_IDS);
  });

  it("keeps the saved order and drops unknown or repeated ids", () => {
    const saved = [...APP_IDS].reverse();
    expect(orderAppIds(["future-app", ...saved, "claude"])).toEqual(saved);
  });

  it("puts an app missing from the saved order after its default predecessor", () => {
    const saved = APP_IDS.filter((app) => app !== "kimi");
    const [first, ...rest] = saved;
    // 把 mcode（kimi 默认的前一个）挪到最后，kimi 应跟着它
    const moved = [first, ...rest.filter((app) => app !== "mcode"), "mcode"];
    expect(orderAppIds(moved)).toEqual([...moved, "kimi"]);
    expect(orderAppIds(APP_IDS.filter((app) => app !== "claude"))[0]).toBe(
      "claude",
    );
  });
  it("uses page-specific defaults without changing the shared default order", () => {
    const defaults = [...APP_IDS].reverse();
    expect(orderAppIds(undefined, defaults)).toEqual(defaults);
    expect(orderAppIds([], defaults)).toEqual(defaults);
    const [first, ...rest] = defaults;
    expect(orderAppIds(rest, defaults)).toEqual([first, ...rest]);
    expect(orderAppIds(undefined)).toEqual(APP_IDS);
  });
});
