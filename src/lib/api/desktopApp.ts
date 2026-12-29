import { invoke } from "@/lib/runtime/client/core";
import type { AppId } from "./types";

/**
 * 运行 CC Switch 的这台电脑上，某个应用的桌面版能不能一键重启。
 * `supported` 由后端按请求来源判断：远程访问、经代理转发、在容器里运行时都是 false，
 * 前端只看它，不自己猜当前是不是本机访问。
 */
export interface DesktopRestartStatus {
  supported: boolean;
  installed: boolean;
  running: boolean;
  displayName?: string | null;
}

export const desktopAppStatusKey = (app: AppId) =>
  ["desktop-app-status", app] as const;

export const desktopAppApi = {
  async getStatus(
    app: AppId,
    forceRefresh = false,
  ): Promise<DesktopRestartStatus> {
    return await invoke("get_desktop_app_status", { app, forceRefresh });
  },

  async restart(app: AppId): Promise<void> {
    await invoke("restart_desktop_app", { app });
  },
};
