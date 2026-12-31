import { useSyncExternalStore } from "react";
import type { QueryClient } from "@tanstack/react-query";
import type { TFunction } from "i18next";
import { toast, type ExternalToast } from "sonner";
import { APP_DISPLAY_NAME } from "@/components/shell/AppGlyph";
import { appHas } from "@/config/appSpecs";
import { desktopAppApi, desktopAppStatusKey } from "@/lib/api/desktopApp";
import type { AppId } from "@/lib/api/types";
import { extractErrorMessage } from "@/utils/errorUtils";

export const SKIP_DESKTOP_RESTART_CONFIRM_KEY =
  "cc-switch:skip-desktop-restart-confirm";

const RESTART_TOAST_MIN_DURATION_MS = 8000;

export interface DesktopRestartRequest {
  app: AppId;
  displayName: string;
  queryClient?: QueryClient;
}

let activeRequest: DesktopRestartRequest | null = null;
const requestListeners = new Set<() => void>();
const skipConfirmListeners = new Set<() => void>();
const restartingApps = new Set<AppId>();

const subscribeTo = (listeners: Set<() => void>) => (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};
const subscribeRequest = subscribeTo(requestListeners);
const subscribeSkipConfirm = subscribeTo(skipConfirmListeners);

function setActiveRequest(request: DesktopRestartRequest | null) {
  if (activeRequest === request) return;
  activeRequest = request;
  requestListeners.forEach((listener) => listener());
}

export function getDesktopRestartRequest(): DesktopRestartRequest | null {
  return activeRequest;
}

/** 等用户确认的重启请求；由 DesktopAppRestartHost 弹确认框 */
export function useDesktopRestartRequest(): DesktopRestartRequest | null {
  return useSyncExternalStore(subscribeRequest, getDesktopRestartRequest);
}

export function dismissDesktopRestartRequest(): void {
  setActiveRequest(null);
}

export function shouldSkipDesktopRestartConfirm(): boolean {
  try {
    return (
      window.localStorage.getItem(SKIP_DESKTOP_RESTART_CONFIRM_KEY) === "1"
    );
  } catch {
    return false;
  }
}

export function setSkipDesktopRestartConfirm(skip: boolean): void {
  try {
    if (skip) {
      window.localStorage.setItem(SKIP_DESKTOP_RESTART_CONFIRM_KEY, "1");
    } else {
      window.localStorage.removeItem(SKIP_DESKTOP_RESTART_CONFIRM_KEY);
    }
  } catch {
    // 浏览器禁用了本地存储：每次都确认
  }
  skipConfirmListeners.forEach((listener) => listener());
}

export function useSkipDesktopRestartConfirm(): boolean {
  return useSyncExternalStore(
    subscribeSkipConfirm,
    shouldSkipDesktopRestartConfirm,
  );
}

export async function executeDesktopAppRestart({
  app,
  displayName,
  t,
  queryClient,
}: DesktopRestartRequest & { t: TFunction }): Promise<void> {
  if (restartingApps.has(app)) return;
  restartingApps.add(app);
  try {
    await desktopAppApi.restart(app);
    toast.success(t("appPage.desktopApp.restarted", { name: displayName }), {
      closeButton: true,
    });
    if (app === "codex") {
      // 重启后客户端已载入新配置：重查「还在用旧的模型列表」提示
      await queryClient?.invalidateQueries({
        queryKey: ["providers", "codex"],
      });
    }
  } catch (error) {
    toast.error(
      t("appPage.desktopApp.restartFailed", {
        name: displayName,
        error: extractErrorMessage(error) || t("common.unknown"),
      }),
    );
  } finally {
    restartingApps.delete(app);
    await queryClient?.invalidateQueries({
      queryKey: desktopAppStatusKey(app),
    });
  }
}

/** 正在运行时先让用户确认（会中断任务），除非设了「不再提示」 */
export function requestDesktopAppRestart({
  running,
  t,
  ...request
}: DesktopRestartRequest & { running: boolean; t: TFunction }): void {
  if (restartingApps.has(request.app)) return;
  if (running && !shouldSkipDesktopRestartConfirm()) {
    setActiveRequest(request);
    return;
  }
  void executeDesktopAppRestart({ ...request, t });
}

/**
 * 立即弹出成功提示；查到这台电脑上装了该应用的桌面版（设了 `requireRunning` 时还要正在运行），
 * 再在同一条提示上加「重启应用」按钮。不支持、没装或查询失败时提示保持原样。
 */
export function showDesktopRestartableToast({
  app,
  message,
  t,
  options,
  queryClient,
  requireRunning = false,
  appendRestartHint = false,
}: {
  app: AppId;
  message: string;
  t: TFunction;
  options?: ExternalToast;
  queryClient?: QueryClient;
  requireRunning?: boolean;
  /** 提示正文没说要重启时，加按钮的同时补一行「重启 xx 后生效」 */
  appendRestartHint?: boolean;
}): string | number {
  const id = toast.success(message, options);
  if (!appHas(app, "desktopApp") || options?.action) return id;

  void desktopAppApi
    .getStatus(app)
    .then((status) => {
      if (!status.supported || !status.installed) return;
      if (requireRunning && !status.running) return;
      const displayName = status.displayName || APP_DISPLAY_NAME[app];
      const description =
        options?.description ??
        (appendRestartHint
          ? t("mode.toast.restartHint", { app: displayName }).trim()
          : undefined);

      const onClick = async () => {
        // 提示可能已经停了几秒：点的时候重查一次是不是还在运行
        let latest = status;
        try {
          latest = await desktopAppApi.getStatus(app);
        } catch {
          // 查不到就按弹提示时的状态处理
        }
        if (!latest.supported || !latest.installed) return;
        requestDesktopAppRestart({
          app,
          displayName: latest.displayName || displayName,
          running: latest.running,
          t,
          queryClient,
        });
      };

      toast.success(message, {
        ...options,
        id,
        ...(description ? { description } : {}),
        duration: Math.max(
          options?.duration ?? 0,
          RESTART_TOAST_MIN_DURATION_MS,
        ),
        closeButton: options?.closeButton ?? true,
        action: {
          label: t("appPage.desktopApp.restartApp"),
          onClick: () => void onClick(),
        },
      });
    })
    .catch(() => {
      // 检测失败当作不支持，不影响已经弹出的成功提示
    });

  return id;
}
