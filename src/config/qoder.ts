import type { Settings } from "@/types";

/** Qoder CLI 的版本：国际版（qoder.com）和国内版（qoder.com.cn）是同一个应用，设置里二选一。 */
export type QoderEdition = "global" | "cn";

/**
 * 当前生效的 Qoder 版本：设置里选了就用选的；没选时用后端读设置时给出的
 * `effectiveQoderEdition`（Web：后端没存界面语言时按服务进程区域回落，浏览器语言它看不到，
 * 前端自己按语言猜会和后端读写的版本对不上）。两者都没有（旧后端）才按语言猜：
 * 中文界面默认国内版，其余默认国际版。
 *
 * 全新安装还在等初次选择时也按界面语言：提交选择时会把它存到后端，之后两边一致；后端这时
 * 什么应用都还没管，给的回落值只会让教程去检测另一版。
 */
export function qoderEdition(
  settings?: Pick<
    Settings,
    "qoderEdition" | "effectiveQoderEdition" | "language" | "initialSetup"
  > | null,
  language = "en",
): QoderEdition {
  return (
    settings?.qoderEdition ??
    (settings?.initialSetup === "waiting"
      ? undefined
      : settings?.effectiveQoderEdition) ??
    ((settings?.language ?? language).toLowerCase().startsWith("zh")
      ? "cn"
      : "global")
  );
}

/** 版本对应的工具 ID（应用页的安装 / 更新 / 卸载）：国际版 qodercli，国内版 qoderclicn。 */
export function qoderToolId(edition: QoderEdition): "qoder" | "qodercn" {
  return edition === "cn" ? "qodercn" : "qoder";
}
