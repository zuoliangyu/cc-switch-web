import {
  lazy,
  Suspense,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import type { TourChoice, TourPage } from "@/components/OnboardingTour";
import {
  InitialAppChoices,
  InitialFeatureChoices,
  InitialModeChoices,
  useInitialSetupDraft,
} from "@/components/InitialSetupChoices";
import { isLanguage, languageFromLocale } from "@/i18n/languages";
import { useSettingsQuery } from "@/lib/query";
import { settingsApi } from "@/lib/api";
import {
  applySetupChoices,
  currentChoices,
  type SetupChoices,
} from "@/lib/initialSetup";
import { useOnboardingTourRequest } from "@/lib/onboardingTour";
import { extractErrorMessage } from "@/utils/errorUtils";
import type { Settings } from "@/types";

// 教程只在全新安装时自动弹一次，按需加载，不占首屏包
const OnboardingTour = lazy(() =>
  import("@/components/OnboardingTour").then((m) => ({
    default: m.OnboardingTour,
  })),
);

interface FirstRunNoticeDialogProps {
  /** 打开教程时把界面切到供应商页：要圈的侧栏、按钮、卡片都在这一页上 */
  onBeforeOpen?: () => void;
  /** 教程走到应用 / 用量 / 授权中心步骤时自动切过去，离开或结束时切回供应商页 */
  onNavigatePage?: (page: TourPage) => void;
  /** 教程里的勾选变了：侧栏只显示勾上的；不在选的时候给 null。要传稳定的函数 */
  onSetupPreview?: (preview: SetupChoices | null) => void;
  /** 先不自动弹（比如从托盘的链接直接打开了设置里的某一节），变回 false 时再弹 */
  autoOpenPaused?: boolean;
}

/** 教程这次为什么开着：全新安装自动弹的，还是从关于页重看 */
type Session = "firstRun" | "replay";

/**
 * 使用教程的宿主。只有服务端说「在等初次选择」（`settings.initialSetup`，只会出现在全新安装上）
 * 时才自动打开；老用户不自动弹，可以从关于页用 startOnboardingTour() 重看。
 *
 * 教程的「应用」「共用功能」「连接模式」三步带着勾选，走到最后一步点主按钮才一起保存。
 * 自动打开时中途跳过：选好往下走过的几步照样保存，其余按默认（应用全启用、功能全开），因为
 * 服务端在等这个答复才开始导入。重看时从现在的设置开始勾，中途关掉什么都不改。
 *
 * 几个浏览器可能同时开着教程：先提交的算数，其余页面收到 `initial-setup-finished` 后
 * `initialSetup` 消失，教程自己收起。
 */
export function FirstRunNoticeDialog({
  onBeforeOpen,
  onNavigatePage,
  onSetupPreview,
  autoOpenPaused = false,
}: FirstRunNoticeDialogProps = {}) {
  const { t, i18n } = useTranslation();
  const queryClient = useQueryClient();
  const { data: settings } = useSettingsQuery();
  // 点了就先关，不等保存回来
  const [closed, setClosed] = useState(false);
  const [replayRequested, setReplayRequested] = useState(false);
  // 正在保存，或者保存到一半失败了等着重试：这时服务端可能已经不再等，教程不能跟着收起
  const [submitted, setSubmitted] = useState(false);

  const offered = !closed && settings?.initialSetup != null;
  const firstRunOpen =
    !closed &&
    ((offered && !autoOpenPaused) || (submitted && !replayRequested));
  const session: Session | null = firstRunOpen
    ? "firstRun"
    : replayRequested
      ? "replay"
      : null;
  const isOpen = session !== null;

  // 选好往下走过的几步，和当时选的
  const [confirmedSteps, setConfirmedSteps] = useState<TourChoice[]>([]);
  const [confirmed, setConfirmed] = useState<Partial<SetupChoices>>({});
  // 关掉教程到保存完之间，侧栏先按要保存的显示
  const [saving, setSaving] = useState<SetupChoices | null>(null);
  const [skipWaiting, setSkipWaiting] = useState(false);
  const draft = useInitialSetupDraft(
    settings,
    isOpen || skipWaiting,
    session === "replay",
  );

  const preview: SetupChoices | null = isOpen && draft.ready ? draft : saving;
  const previewKey = preview
    ? `${preview.apps.join()}|${preview.disabledFeatures.join()}`
    : null;
  useEffect(() => {
    onSetupPreview?.(
      preview
        ? { apps: preview.apps, disabledFeatures: preview.disabledFeatures }
        : null,
    );
    // draft 每次渲染都是新对象，内容变没变看 previewKey
  }, [onSetupPreview, previewKey]);

  const uiLanguage = () =>
    isLanguage(i18n.language)
      ? i18n.language
      : languageFromLocale(i18n.language ?? "");

  const latestSettings = () =>
    queryClient.getQueryData<Settings>(["settings"]) ?? settings;

  // 服务端答过 useSwitches 之后它就不再等了，再提交会被当成「别处已经选过」：重试直接逐项保存
  const claimed = useRef(false);
  const saveChoices = async (choices: SetupChoices, from: Session) => {
    try {
      if (from === "firstRun" && !claimed.current) {
        const outcome = await settingsApi.completeInitialSetup(
          choices.apps,
          choices.disabledFeatures,
          uiLanguage(),
        );
        if (outcome === "alreadyCompleted") {
          toast.info(t("tutorial.setup.alreadyChosen"));
          return;
        }
        if (outcome === "completed") return;
        claimed.current = true;
      }
      const current = latestSettings();
      if (current) await applySetupChoices(current, choices);
    } finally {
      // 后端导入、同步过各应用的供应商、MCP、提示词，界面上的数据都要重读；中途失败时
      // 前面几项也已经生效，重读之后再试只会改剩下的
      await queryClient.invalidateQueries();
    }
  };

  const reportSaveError = (error: unknown) => {
    toast.error(t("tutorial.setup.failed"), {
      description: extractErrorMessage(error) || undefined,
    });
  };

  // 打开网页时会回到上次停留的页面，教程要圈的都在供应商页上。用 layout effect：赶在画出来
  // 之前切，不会先闪一下原来的页面
  useLayoutEffect(() => {
    if (firstRunOpen) onBeforeOpen?.();
    // 只在弹出的那一刻切一次；onBeforeOpen 每次渲染都是新函数
  }, [firstRunOpen]);

  // 手动重看是从设置 → 关于点的，也先回到供应商页。还在等初次选择时走的就是首次那一套
  useOnboardingTourRequest(() => {
    if (firstRunOpen) return;
    onBeforeOpen?.();
    if (offered) return;
    draft.reset();
    setConfirmedSteps([]);
    setConfirmed({});
    setReplayRequested(true);
  });

  const acknowledgeFirstRun = async () => {
    // 刚保存过选择、导入过供应商：拿最新的设置来写，别用打开教程时的旧值盖回去
    const latest = latestSettings();
    if (!latest) return;
    try {
      const {
        webdavSync: _webdavSync,
        initialSetup: _initialSetup,
        ...rest
      } = latest;
      // firstRunNoticeConfirmed 一起写，降级回旧版也不再弹欢迎框。没人来选、已经放行过的
      // 还没存语言，在这里补上，Qoder、WorkBuddy 的默认版本跟着它走
      await settingsApi.save({
        ...rest,
        language: rest.language ?? uiLanguage(),
        onboardingTourSeen: true,
        firstRunNoticeConfirmed: true,
      });
      await queryClient.invalidateQueries({ queryKey: ["settings"] });
    } catch (error) {
      console.error("Failed to save onboardingTourSeen:", error);
      toast.error(t("firstRunNotice.saveFailed"));
    }
  };

  const endFirstRun = async () => {
    setClosed(true);
    setSubmitted(false);
    await acknowledgeFirstRun();
  };

  const finish = async () => {
    const from = session;
    if (!from) return;
    if (from === "firstRun") setSubmitted(true);
    try {
      await saveChoices(draft, from);
    } catch (error) {
      reportSaveError(error);
      throw error;
    }
    if (from === "firstRun") await endFirstRun();
    else setReplayRequested(false);
  };

  const saveSkipped = async (apps?: SetupChoices["apps"]) => {
    const choices: SetupChoices = {
      ...currentChoices(latestSettings() ?? {}),
      ...(apps && { apps }),
      ...confirmed,
    };
    setSaving(choices);
    setClosed(true);
    try {
      await saveChoices(choices, "firstRun");
    } catch (error) {
      reportSaveError(error);
    } finally {
      setSaving(null);
    }
    await endFirstRun();
  };

  const skip = () => {
    setClosed(true);
    if (settings?.initialSetup === "waiting" && !confirmed.apps)
      setSkipWaiting(true);
    else void saveSkipped();
  };

  // 检测可能还没跑完（刚打开就点了跳过）：等默认勾选定下来再保存
  useEffect(() => {
    if (!skipWaiting || !draft.defaultsSettled) return;
    setSkipWaiting(false);
    void saveSkipped(draft.defaultApps);
    // 只等这两个条件；saveSkipped、draft 每次渲染都是新的
  }, [skipWaiting, draft.defaultsSettled]);

  const handleClose = () => {
    if (session === "firstRun") void skip();
    else setReplayRequested(false);
  };

  const confirmStep = (choice: TourChoice) => {
    setConfirmedSteps((steps) => [...new Set([...steps, choice])]);
    if (choice === "apps") {
      draft.confirmApps();
      setConfirmed((prev) => ({ ...prev, apps: draft.apps }));
    } else {
      setConfirmed((prev) => ({
        ...prev,
        disabledFeatures: draft.disabledFeatures,
      }));
    }
  };

  // 第一次打开前不挂载（也就不加载教程代码）；打开过之后保持挂载，关闭时照常收尾
  const everOpened = useRef(false);
  if (isOpen) everOpened.current = true;
  if (!everOpened.current) return null;

  return (
    <Suspense fallback={null}>
      <OnboardingTour
        open={isOpen}
        onClose={handleClose}
        onNavigatePage={onNavigatePage}
        // 还没保存：现在关着的页面进不去，刚取消勾选的也不用再讲
        disabledFeatures={
          isOpen
            ? [
                ...new Set([
                  ...(settings?.disabledFeatures ?? []),
                  ...draft.disabledFeatures,
                ]),
              ]
            : settings?.disabledFeatures
        }
        setup={
          isOpen
            ? {
                appsContent: <InitialAppChoices draft={draft} />,
                featuresContent: <InitialFeatureChoices draft={draft} />,
                modesContent: <InitialModeChoices draft={draft} />,
                // 可能从侧栏隐藏过应用：至少要有一个会显示的，否则侧栏是空的
                canConfirmApps: draft.apps.some(
                  (app) => settings?.visibleApps?.[app] !== false,
                ),
                confirmed: confirmedSteps,
                onConfirm: confirmStep,
                importsOnFinish: settings?.initialSetup === "waiting",
                replaying: session === "replay",
                onFinish: finish,
              }
            : undefined
        }
      />
    </Suspense>
  );
}
