import type { Settings } from "@/types";

/** WorkBuddy 的版本：国际版（WorkBuddy AI，~/.workbuddy-ai）和国内版（WorkBuddy，~/.workbuddy）是同一个应用，设置里二选一。 */
export type WorkBuddyEdition = "global" | "cn";

/**
 * 当前生效的 WorkBuddy 版本：设置里选了就用选的；没选时用后端读设置时给出的
 * `effectiveWorkbuddyEdition`（同 `qoderEdition`：没存界面语言时后端按服务进程区域回落，
 * 前端自己按语言猜会和后端读写的版本对不上）。两者都没有（旧后端）才按语言猜：
 * 中文界面默认国内版，其余默认国际版。
 */
export function workbuddyEdition(
  settings?: Pick<
    Settings,
    "workbuddyEdition" | "effectiveWorkbuddyEdition" | "language"
  > | null,
  language = "en",
): WorkBuddyEdition {
  return (
    settings?.workbuddyEdition ??
    settings?.effectiveWorkbuddyEdition ??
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
