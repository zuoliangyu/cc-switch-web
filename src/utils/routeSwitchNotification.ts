import type { TFunction } from "i18next";
import { appHas } from "@/config/appSpecs";
import type { AppId } from "@/lib/api/types";
import type { RouteSwitchResult } from "@/types/proxy";
import { APP_DISPLAY_NAME } from "@/components/shell/AppGlyph";

/** 这次路由切换要不要重启客户端才看得到：和下面提示里说没说「重启」一致 */
export function routeSwitchNeedsRestart(
  result: RouteSwitchResult,
  app: AppId,
): boolean {
  if (result.kind === "remembered") return false;
  if (result.clientConfigChanged && appHas(app, "restartToApply")) return true;
  return result.kind === "route" && app === "agy";
}

/**
 * 路由切换的提示按后端实际生效的结果给出：路由当场换上游，和客户端启动时读的配置无关；
 * 只有客户端文件也改写了才提示重启。
 */
export function routeSwitchNotification(
  result: RouteSwitchResult,
  app: AppId,
  provider: string,
  t: TFunction,
): string {
  let message: string;
  switch (result.kind) {
    case "remembered":
      message = t("webMode.toast.routeRemembered", { provider });
      break;
    case "route":
      message = result.clientConfigChanged
        ? t("webMode.toast.routeTargetChanged", { provider })
        : t("webMode.toast.routeSwitched", { provider });
      break;
    case "stack":
      message = t("webMode.toast.stackDefaultChanged", { provider });
      break;
  }
  if (
    result.kind !== "remembered" &&
    result.clientConfigChanged &&
    appHas(app, "restartToApply")
  ) {
    message += t("webMode.toast.clientConfigChanged", {
      app: APP_DISPLAY_NAME[app],
    });
  } else if (result.kind === "route" && app === "agy") {
    // genai 的模型表由路由现场给出，CLI 每次启动都会重取；桌面版只在启动时取一次
    message += t("webMode.toast.agyDesktopModelList");
  }
  return message;
}
