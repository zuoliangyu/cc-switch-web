import type { Settings } from "@/types";

/** WorkBuddy 的版本：国际版（WorkBuddy AI，~/.workbuddy-ai）和国内版（WorkBuddy，~/.workbuddy）是同一个应用，设置里二选一。 */
export type WorkBuddyEdition = "global" | "cn";

/**
 * 当前生效的 WorkBuddy 版本：设置里选了就用选的；没选时用后端读设置时给出的
 * `effectiveWorkbuddyEdition`（同 `qoderEdition`：没存界面语言时后端按服务进程区域回落，
 * 前端自己按语言猜会和后端读写的版本对不上）。两者都没有（旧后端）才按语言猜：
 * 中文界面默认国内版，其余默认国际版。
 *
 * 全新安装还在等初次选择时也按界面语言：提交选择时会把它存到后端，之后两边一致；后端这时
 * 什么应用都还没管，给的回落值只会让教程去检测另一版。
 */
export function workbuddyEdition(
  settings?: Pick<
    Settings,
    | "workbuddyEdition"
    | "effectiveWorkbuddyEdition"
    | "language"
    | "initialSetup"
  > | null,
  language = "en",
): WorkBuddyEdition {
  return (
    settings?.workbuddyEdition ??
    (settings?.initialSetup === "waiting"
      ? undefined
      : settings?.effectiveWorkbuddyEdition) ??
    ((settings?.language ?? language).toLowerCase().startsWith("zh")
      ? "cn"
      : "global")
  );
}

/** 版本对应的应用显示名：国际版 WorkBuddy AI，国内版 WorkBuddy。 */
export function workbuddyAppName(edition: WorkBuddyEdition): string {
  return edition === "global" ? "WorkBuddy AI" : "WorkBuddy";
}

/** 版本对应的默认数据目录展示名。 */
export function workbuddyDataDirDisplay(edition: WorkBuddyEdition): string {
  return edition === "global" ? "~/.workbuddy-ai" : "~/.workbuddy";
}
