import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { RotateCw } from "lucide-react";
import type { CodexStaleClients } from "@/types/proxy";
import { APP_DISPLAY_NAME } from "@/components/shell/AppGlyph";
import { Button } from "@/components/ui/button";
import { Notice } from "@/components/ui/notice";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { desktopAppApi, desktopAppStatusKey } from "@/lib/api/desktopApp";
import {
  executeDesktopAppRestart,
  setSkipDesktopRestartConfirm,
  shouldSkipDesktopRestartConfirm,
} from "@/utils/desktopRestartToast";

interface CodexStaleClientsNoticeProps {
  staleClients: CodexStaleClients;
  pending?: boolean;
  /** 重启守护进程；失败由调用方提示，确认框在完成后关闭 */
  onRestartDaemon: () => Promise<unknown>;
  onDismiss: () => void;
}

/**
 * Codex 客户端可能缓存着旧账号或模型列表（模型目录只在启动时读，切换账号或直连、路由、聚合
 * 模式后都会变）。命令行连的守护进程确认后一键重启；运行 CC Switch 的这台电脑装了 Codex
 * 桌面版、又是在本机访问时，也可以一键重启桌面版，否则只提示用户彻底退出再开。重启会中断
 * 正在运行的任务。看不到桌面版、编辑器插件进程时（Windows）只能说「可能」，关掉提示时让
 * 后端记下现在这份（由调用方处理），同一份不再提示。
 */
export function CodexStaleClientsNotice({
  staleClients,
  pending = false,
  onRestartDaemon,
  onDismiss,
}: CodexStaleClientsNoticeProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const [confirmingDesktop, setConfirmingDesktop] = useState(false);
  const [desktopRestarting, setDesktopRestarting] = useState(false);
  const mayBeDesktop = Boolean(staleClients.others || staleClients.unverified);
  const { data: desktop } = useQuery({
    queryKey: desktopAppStatusKey("codex"),
    queryFn: () => desktopAppApi.getStatus("codex"),
    enabled: mayBeDesktop,
    retry: false,
    staleTime: 10_000,
  });
  const canRestartDesktop =
    mayBeDesktop && Boolean(desktop?.supported && desktop.installed);
  const desktopName = desktop?.displayName || APP_DISPLAY_NAME.codex;

  const restartDesktop = async () => {
    setDesktopRestarting(true);
    await executeDesktopAppRestart({
      app: "codex",
      displayName: desktopName,
      t,
      queryClient,
    });
    setDesktopRestarting(false);
  };

  const handleRestartDesktop = async () => {
    // 提示可能开了很久：点的时候重查一次是不是还在运行
    const latest = await desktopAppApi.getStatus("codex").catch(() => desktop);
    if (!latest?.supported || !latest.installed) {
      await queryClient.invalidateQueries({
        queryKey: desktopAppStatusKey("codex"),
      });
      return;
    }
    if (latest.running && !shouldSkipDesktopRestartConfirm()) {
      setConfirmingDesktop(true);
      return;
    }
    await restartDesktop();
  };

  return (
    <>
      <Notice
        tone="warning"
        title={t(
          staleClients.unverified
            ? "webMode.staleClients.unverifiedTitle"
            : staleClients.auth
              ? "webMode.staleClients.authTitle"
              : "webMode.staleClients.title",
        )}
        onDismiss={onDismiss}
        dismissLabel={t("common.close")}
        actions={
          staleClients.daemon || canRestartDesktop ? (
            <>
              {staleClients.daemon && (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={pending}
                  onClick={() => setConfirming(true)}
                >
                  <RotateCw
                    className={`h-3.5 w-3.5 ${pending ? "animate-spin" : ""}`}
                  />
                  {t("webMode.restartDaemon")}
                </Button>
              )}
              {canRestartDesktop && (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={desktopRestarting}
                  onClick={() => void handleRestartDesktop()}
                >
                  <RotateCw
                    className={`h-3.5 w-3.5 ${desktopRestarting ? "animate-spin" : ""}`}
                  />
                  {t("webMode.staleClients.restartDesktop")}
                </Button>
              )}
            </>
          ) : undefined
        }
      >
        {staleClients.daemon && (
          <span className="block">{t("webMode.staleClients.daemon")}</span>
        )}
        {staleClients.others && (
          <span className="block">{t("webMode.staleClients.others")}</span>
        )}
        {staleClients.unverified && (
          <span className="block">
            {t("webMode.staleClients.unverifiedHint")}
          </span>
        )}
      </Notice>
      <ConfirmDialog
        isOpen={confirming}
        variant="info"
        title={t("webMode.restartDaemon")}
        message={t("webMode.restartDaemonConfirm")}
        confirmText={t("common.confirm")}
        pending={pending}
        onConfirm={() => {
          void onRestartDaemon()
            .catch(() => {})
            .finally(() => setConfirming(false));
        }}
        onCancel={() => setConfirming(false)}
      />
      <ConfirmDialog
        isOpen={confirmingDesktop}
        title={t("appPage.desktopApp.confirmRestartTitle", {
          name: desktopName,
        })}
        message={t("appPage.desktopApp.confirmRestartMessage", {
          name: desktopName,
        })}
        confirmText={t("appPage.desktopApp.confirmRestart")}
        checkboxLabel={t("appPage.desktopApp.dontAskAgain")}
        onConfirm={(skipNextTime) => {
          if (skipNextTime) setSkipDesktopRestartConfirm(true);
          setConfirmingDesktop(false);
          void restartDesktop();
        }}
        onCancel={() => setConfirmingDesktop(false)}
      />
    </>
  );
}
