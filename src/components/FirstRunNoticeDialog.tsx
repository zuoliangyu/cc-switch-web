import { lazy, Suspense, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import type { TourPage } from "@/components/OnboardingTour";
import { useSettingsQuery } from "@/lib/query";
import { settingsApi } from "@/lib/api";
import { useOnboardingTourRequest } from "@/lib/onboardingTour";

// 教程每个用户只自动弹一次，按需加载，不占首屏包
const OnboardingTour = lazy(() =>
  import("@/components/OnboardingTour").then((m) => ({
    default: m.OnboardingTour,
  })),
);

interface FirstRunNoticeDialogProps {
  /** 手动重看前把界面切到供应商页：要圈的侧栏、按钮、卡片都在这一页上 */
  onBeforeOpen?: () => void;
  /** 教程走到应用 / 用量 / 授权中心步骤时自动切过去，离开或结束时切回供应商页 */
  onNavigatePage?: (page: TourPage) => void;
}

/**
 * 使用教程的宿主：设置里 onboardingTourSeen 不是 true 时自动打开，
 * 跳过或看完都写成 true，以后不再自动打开；关于页可以用 startOnboardingTour() 手动重看。
 * 不沿用 firstRunNoticeConfirmed：关过旧欢迎弹窗的老用户也要看一次教程。
 * 上游看完教程后还会接着弹「界面改版」与更新摘要，Web 没有这两个弹窗，不涉及。
 */
export function FirstRunNoticeDialog({
  onBeforeOpen,
  onNavigatePage,
}: FirstRunNoticeDialogProps = {}) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: settings } = useSettingsQuery();
  // 点了就先关，不等保存回来
  const [closed, setClosed] = useState(false);
  const [replaying, setReplaying] = useState(false);

  const firstRunPending =
    !closed && settings != null && settings.onboardingTourSeen !== true;
  const isOpen = firstRunPending || replaying;

  // 手动重看（从设置 → 关于）时先回到供应商页；首次启动本来就停在供应商页，
  // 而且设置是异步读到的，那时再切页面会把用户刚点开的页面拽回去
  useOnboardingTourRequest(() => {
    onBeforeOpen?.();
    setReplaying(true);
  });

  const acknowledgeFirstRun = async () => {
    setClosed(true);
    if (!settings) return;
    try {
      const { webdavSync: _ignoredWebdavSync, ...rest } = settings;
      // firstRunNoticeConfirmed 一起写，降级回旧版也不再弹欢迎框
      await settingsApi.save({
        ...rest,
        onboardingTourSeen: true,
        firstRunNoticeConfirmed: true,
      });
      queryClient.setQueryData(["settings"], {
        ...settings,
        onboardingTourSeen: true,
        firstRunNoticeConfirmed: true,
      });
    } catch (error) {
      console.error("Failed to save onboardingTourSeen:", error);
      toast.error(t("firstRunNotice.saveFailed"));
    }
  };

  const handleClose = () => {
    setReplaying(false);
    if (firstRunPending) void acknowledgeFirstRun();
  };

  // 第一次打开前不挂载（也就不加载教程代码）；打开过之后保持挂载，关闭时的退场动画照常
  const everOpened = useRef(false);
  if (isOpen) everOpened.current = true;
  if (!everOpened.current) return null;

  return (
    <Suspense fallback={null}>
      <OnboardingTour
        open={isOpen}
        onClose={handleClose}
        onNavigatePage={onNavigatePage}
      />
    </Suspense>
  );
}
