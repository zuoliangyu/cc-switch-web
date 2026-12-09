import { useEffect, useRef } from "react";
import type { AppId } from "@/lib/api/types";
import { APP_IDS } from "@/config/appSpecs";
import {
  SETTINGS_SECTIONS,
  type SettingsSection,
} from "@/components/settings/settingsSections";

/**
 * 启动地址里带的跳转（托盘的「打开 X 页面」「（需要路由）…」「添加供应商…」在浏览器里打开
 * `/?app=<应用>&intent=<意图>&providerId=<供应商>`，问题区「路由服务没在运行」打开
 * `/?section=routing`；对应上游的 `tray-navigate`）。
 */
export type UrlNavigation =
  | {
      app: AppId;
      /** `needsRoute`：弹「需要路由」对话框；`add`：开始添加供应商 */
      intent?: "needsRoute" | "add";
      providerId?: string;
    }
  | {
      /** 设置页的分组 */
      section: SettingsSection;
    };

const NAVIGATION_PARAMS = ["app", "intent", "providerId", "section"] as const;

export function parseUrlNavigation(search: string): UrlNavigation | null {
  const params = new URLSearchParams(search);
  const rawApp = params.get("app");
  const app = APP_IDS.find((id) => id === rawApp);
  if (!app) {
    const rawSection = params.get("section");
    const section = SETTINGS_SECTIONS.find((id) => id === rawSection);
    return section ? { section } : null;
  }
  const rawIntent = params.get("intent");
  const intent =
    rawIntent === "needsRoute" || rawIntent === "add" ? rawIntent : undefined;
  const providerId = params.get("providerId") || undefined;
  if (intent === "needsRoute" && !providerId) return { app };
  return intent === "needsRoute"
    ? { app, intent, providerId }
    : { app, intent };
}

/** 去掉跳转参数后的地址（保留其余参数和 hash），刷新页面时不会再跳一次。 */
export function stripUrlNavigation(href: string): string {
  const url = new URL(href);
  for (const name of NAVIGATION_PARAMS) url.searchParams.delete(name);
  return `${url.pathname}${url.search}${url.hash}`;
}

/** 启动时读一次地址里的跳转，交给 `onNavigate`，再用 `history.replaceState` 清掉参数。 */
export function useUrlNavigation(
  onNavigate: (navigation: UrlNavigation) => void,
): void {
  const handlerRef = useRef(onNavigate);
  handlerRef.current = onNavigate;

  useEffect(() => {
    const { search, href } = window.location;
    if (
      !NAVIGATION_PARAMS.some((name) => new URLSearchParams(search).has(name))
    )
      return;
    const navigation = parseUrlNavigation(search);
    window.history.replaceState(
      window.history.state,
      "",
      stripUrlNavigation(href),
    );
    if (navigation) handlerRef.current(navigation);
  }, []);
}
