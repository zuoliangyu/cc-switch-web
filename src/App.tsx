import { useServerEvent } from "@/hooks/useServerEvent";
import { DesktopAppRestartHost } from "@/components/shell/DesktopAppRestartHost";
import { WebSidebar } from "@/components/shell/WebSidebar";
import type { SettingsSection } from "@/components/settings/settingsSections";
import type { ProviderEditorSave } from "@/lib/api/providers";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import type { ModeView } from "@/components/providers/presentation";
import { motion, AnimatePresence } from "framer-motion";
import { toast } from "sonner";
import { useQueryClient } from "@tanstack/react-query";
import {
  Plus,
  Settings,
  ArrowLeft,
  Book,
  Wrench,
  History,
  BarChart2,
  FolderOpen,
  KeyRound,
  Shield,
  Cpu,
  LayoutDashboard,
  MoreHorizontal,
  Search,
} from "lucide-react";
import type { Provider, VisibleApps } from "@/types";
import { useProvidersQuery, useSettingsQuery } from "@/lib/query";
import { syncLanguageFromSettings } from "@/i18n";
import {
  hermesApi,
  providersApi,
  settingsApi,
  type AppId,
  type AuthCenterTarget,
} from "@/lib/api";
import { managedAuthStatusQueryKey } from "@/lib/query/managedAuth";
import { piApi } from "@/lib/api/pi";
import { piStateKey } from "@/lib/query/pi";
import type { ManagedAuthProvider } from "@/lib/api/auth";
import {
  ENV_CHECK_APPS,
  checkAllEnvConflicts,
  checkEnvConflicts,
} from "@/lib/api/env";
import { useProviderActions } from "@/hooks/useProviderActions";
import { useCopilotVscodeSyncNotifications } from "@/hooks/useCopilotVscodeSyncStatus";
import {
  isAppManaged,
  orderAppIds,
  resolveFeatureApp,
  resolveVisibleApps,
} from "@/config/appConfig";
import {
  featureLabel,
  featureOfView,
  isFeatureEnabled,
  isSettingsSectionListed,
  isViewAvailable,
} from "@/config/features";
import type { SetupChoices } from "@/lib/initialSetup";
import { APP_DISPLAY_NAME } from "@/components/shell/AppGlyph";
import { APP_IDS, APP_IDS_WITH, appHas } from "@/config/appSpecs";
import { OpenTerminalDialog } from "@/components/providers/OpenTerminalDialog";
import {
  showGrokDesktopSyncNotice,
  type GrokDesktopSyncNotice,
} from "@/lib/grokDesktopSync";
import {
  hermesKeys,
  useHermesHealth,
  useOpenHermesWebUI,
} from "@/hooks/useHermes";
import { zcodeKeys } from "@/hooks/useZcode";
import { openclawKeys, useOpenClawHealth } from "@/hooks/useOpenClaw";
import { refreshAdditiveLiveState as refreshAdditiveLiveStateFor } from "@/lib/query/additiveLiveState";
import { useProxyStatus } from "@/hooks/useProxyStatus";
import { useAppServerEvents } from "@/hooks/useAppServerEvents";
import { useUrlNavigation, type UrlNavigation } from "@/hooks/useUrlNavigation";
import { useLastValidValue } from "@/hooks/useLastValidValue";
import {
  extractErrorMessage,
  translateKimiProviderMutationError,
  translatePiProviderMutationError,
} from "@/utils/errorUtils";
import { isTextEditableTarget } from "@/utils/domUtils";
import { isOfficialAccount } from "@/utils/providerCapabilities";
import {
  COPILOT_PROVIDER_ID_MAX,
  normalizeCopilotProviderId,
} from "@/config/copilotConfig";
import { HoverTip } from "@/components/ui/hover-tip";
import { isMac } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { AppSwitcher } from "@/components/AppSwitcher";
import { ProfileSwitcher } from "@/components/profiles/ProfileSwitcher";
import { ProviderList } from "@/components/providers/ProviderList";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { discardUnsavedChanges, hasUnsavedChanges } from "@/lib/unsavedChanges";
import { EnvWarningBanner } from "@/components/env/EnvWarningBanner";
import { FirstRunNoticeDialog } from "@/components/FirstRunNoticeDialog";
import { SwitchModePanel } from "@/components/providers/mode/SwitchModePanel";
import { useAppMode, supportsAppMode } from "@/hooks/useAppMode";
import { RoutingActivationBrand } from "@/components/proxy/RoutingActivationBrand";
import { McpIcon } from "@/components/BrandIcons";
import { Button } from "@/components/ui/button";
import {
  useDisableCurrentOmo,
  useDisableCurrentOmoSlim,
} from "@/lib/query/omo";
import OpenClawHealthBanner from "@/components/openclaw/OpenClawHealthBanner";
import HermesHealthBanner from "@/components/hermes/HermesHealthBanner";
import { UpdateBadge } from "@/components/UpdateBadge";
import { useUpdate } from "@/contexts/UpdateContext";
import {
  hasOpencodeDefinition,
  isNativeOpencodeConfig,
} from "@/components/providers/forms/helpers/opencodeFormUtils";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AuthSectionsControl } from "@/components/settings/auth/AuthSectionsControl";
import { RefreshAllQuotaButton } from "@/components/settings/auth/RefreshAllQuotaButton";
import { EditProviderHost } from "@/components/providers/EditProviderHost";
import { useCreateEditProviderStore } from "@/components/providers/editProviderStore";
import { preloadOnIdle } from "@/lib/preloadOnIdle";

// 首屏只展示供应商列表；其余视图与弹窗按需加载，避免首屏包过大。
const loadAddProviderDialog = () =>
  import("@/components/providers/AddProviderDialog");
const AddProviderDialog = lazy(() =>
  loadAddProviderDialog().then((m) => ({
    default: m.AddProviderDialog,
  })),
);
const SettingsPage = lazy(() =>
  import("@/components/settings/SettingsPage").then((m) => ({
    default: m.SettingsPage,
  })),
);
const DeepLinkImportDialog = lazy(() =>
  import("@/components/deeplink/DeepLinkImportDialog").then((m) => ({
    default: m.DeepLinkImportDialog,
  })),
);
const UsageScriptModal = lazy(() => import("@/components/UsageScriptModal"));
const UnifiedMcpPanel = lazy(() => import("@/components/mcp/UnifiedMcpPanel"));
const PromptPanel = lazy(() => import("@/components/prompts/PromptPanel"));
const UnifiedSkillsPanel = lazy(
  () => import("@/components/skills/UnifiedSkillsPanel"),
);
const PluginsPage = lazy(() =>
  import("@/components/plugins/PluginsPage").then((m) => ({
    default: m.PluginsPage,
  })),
);
const UniversalProviderPanel = lazy(() =>
  import("@/components/universal").then((m) => ({
    default: m.UniversalProviderPanel,
  })),
);
const SessionManagerPage = lazy(() =>
  import("@/components/sessions/SessionManagerPage").then((m) => ({
    default: m.SessionManagerPage,
  })),
);
const WorkspaceFilesPanel = lazy(
  () => import("@/components/workspace/WorkspaceFilesPanel"),
);
const EnvPanel = lazy(() => import("@/components/openclaw/EnvPanel"));
const ToolsPanel = lazy(() => import("@/components/openclaw/ToolsPanel"));
const AgentsDefaultsPanel = lazy(
  () => import("@/components/openclaw/AgentsDefaultsPanel"),
);
const HermesMemoryPanel = lazy(
  () => import("@/components/hermes/HermesMemoryPanel"),
);

const AppsPage = lazy(() =>
  import("@/components/apps/AppsPage").then((m) => ({ default: m.AppsPage })),
);

const AuthCenterPanel = lazy(() =>
  import("@/components/settings/AuthCenterPanel").then((m) => ({
    default: m.AuthCenterPanel,
  })),
);
const UsagePage = lazy(() =>
  import("@/components/usage/UsagePage").then((m) => ({
    default: m.UsagePage,
  })),
);

function PageLoading() {
  const { t } = useTranslation();
  return (
    <div
      role="status"
      className="flex flex-1 items-center justify-center text-sm text-muted-foreground"
    >
      {t("common.loading")}
    </div>
  );
}

type View =
  | "usage"
  | "accounts"
  | "apps"
  | "providers"
  | "settings"
  | "prompts"
  | "skills"
  | "skillsDiscovery"
  | "plugins"
  | "mcp"
  | "universal"
  | "sessions"
  | "workspace"
  | "openclawEnv"
  | "openclawTools"
  | "openclawAgents"
  | "hermesMemory";

const DRAG_BAR_HEIGHT = 0; // px
const HEADER_HEIGHT = 64; // px
/** 页面自己画上游页头（AppPageHeader）的视图 */
const PAGES_WITH_OWN_HEADER = new Set<View>([
  "usage",
  "apps",
  "mcp",
  "skills",
  "skillsDiscovery",
  "plugins",
  "sessions",
]);
const STORAGE_KEY = "cc-switch-last-app";
const getInitialApp = (): AppId => {
  const saved = localStorage.getItem(STORAGE_KEY) as AppId | null;
  if (saved && APP_IDS.includes(saved)) {
    return saved;
  }
  return "claude";
};

const VIEW_STORAGE_KEY = "cc-switch-last-view";
const VALID_VIEWS: View[] = [
  "usage",
  "accounts",
  "apps",
  "providers",
  "settings",
  "prompts",
  "skills",
  "skillsDiscovery",
  "plugins",
  "mcp",
  "universal",
  "sessions",
  "workspace",
  "openclawEnv",
  "openclawTools",
  "openclawAgents",
  "hermesMemory",
];

const getInitialView = (): View => {
  const saved = localStorage.getItem(VIEW_STORAGE_KEY) as View | null;
  if (saved && VALID_VIEWS.includes(saved)) {
    return saved;
  }
  return "providers";
};

function App() {
  const { hasUpdate } = useUpdate();
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  // 服务端推送的切换、同步等事件（对应上游 App.tsx 的 Tauri 事件监听）
  useAppServerEvents();

  const [activeApp, setActiveApp] = useState<AppId>(getInitialApp);
  const [currentView, setCurrentView] = useState<View>(getInitialView);
  const [settingsSection, setSettingsSection] =
    useState<SettingsSection>("general");
  // 从应用页的「配置目录」进入设置时，定位并闪烁该应用的配置区域（上游 eda410e5）
  const [appConfigScrollTarget, setAppConfigScrollTarget] = useState<AppId>();
  const openSettings = useCallback(
    (section: SettingsSection, appConfigTarget?: AppId) => {
      setSettingsSection(section);
      setAppConfigScrollTarget(appConfigTarget);
      setCurrentView("settings");
    },
    [],
  );
  const [isAddOpen, setIsAddOpen] = useState(false);
  // 新增 / 编辑面板第一次打开时才挂载（才去加载表单代码），之后保留以便关闭动画
  const [hasOpenedAdd, setHasOpenedAdd] = useState(false);
  useEffect(() => {
    if (isAddOpen) setHasOpenedAdd(true);
  }, [isAddOpen]);
  // 新增供应商时选了官方登录预设：跳到授权中心并滚到对应分组，离开后清掉
  const [authScrollTarget, setAuthScrollTarget] =
    useState<AuthCenterTarget | null>(null);
  useEffect(() => {
    if (currentView !== "accounts") setAuthScrollTarget(null);
  }, [currentView]);
  const handleOpenAuthCenter = useCallback((target: AuthCenterTarget) => {
    setAuthScrollTarget(target);
    setCurrentView("accounts");
  }, []);
  // 供应商页顶部正在看的那格（直连 / 路由 / 聚合），由 SwitchModePanel 报上来。打开新增、
  // 编辑时记下当时那格（新增记在 formModeView，编辑随供应商记进 editProviderStore），
  // 表单按它选布局：在聚合那格打开就是聚合的简化表单（上游 fe831f0a）。
  const [providerModeView, setProviderModeView] = useState<{
    app: AppId;
    view: ModeView;
  } | null>(null);
  const [formModeView, setFormModeView] = useState<ModeView>();
  const handleProviderModeViewChange = useCallback(
    (app: AppId, view: ModeView) => setProviderModeView({ app, view }),
    [],
  );
  // 换了应用、新面板还没报上来时为 undefined：表单按应用实际生效的模式
  const currentModeView =
    providerModeView?.app === activeApp ? providerModeView.view : undefined;
  const openAddProvider = (view: ModeView | undefined) => {
    setFormModeView(view);
    setIsAddOpen(true);
  };
  // 托盘里点了直连下需要路由的那家：在浏览器里打开应用页后弹「需要路由」对话框
  const [trayNeedsRoute, setTrayNeedsRoute] = useState<{
    app: AppId;
    providerId: string;
    nonce: number;
  } | null>(null);
  // 供应商搜索面板：页头按钮和 ⌘F 都能打开；换应用或离开供应商页就收起
  const [providerSearchOpen, setProviderSearchOpen] = useState(false);
  // 页头里给模式连接徽标留的位置（SwitchModePanel 通过 portal 画进来）
  const [modeStatusSlot, setModeStatusSlot] = useState<HTMLDivElement | null>(
    null,
  );
  useEffect(() => {
    setProviderSearchOpen(false);
  }, [activeApp, currentView]);

  const handleViewChange = (nextView: View) => {
    setCurrentView(nextView);
  };

  // 会话页的初始应用筛选：侧栏进来、重启恢复到会话页时都是「全部应用」，
  // 只有应用页上的「会话」入口带当前应用
  const [sessionsAppFilter, setSessionsAppFilter] = useState<string>("all");
  const openAppSessions = () => {
    // Claude Desktop 没有单独的会话记录，看 Claude Code 的（它停用了就看全部）
    const app = activeApp === "claude-desktop" ? "claude" : activeApp;
    setSessionsAppFilter(isAppManaged(settingsData, app) ? app : "all");
    handleViewChange("sessions");
  };

  // 编辑页里有未保存的修改：先确认，确认放弃后再执行这次导航
  const [pendingLeave, setPendingLeave] = useState<(() => void) | null>(null);
  const confirmLeaveRef = useRef<(proceed: () => void) => boolean>(() => false);
  confirmLeaveRef.current = (proceed) => {
    if (!hasUnsavedChanges()) return false;
    setPendingLeave(() => proceed);
    return true;
  };

  // 托盘在浏览器里打开 `/?app=…&intent=…`：选中应用的供应商页，再按意图开添加 / 弹「需要路由」；
  // `/?section=…`（问题区「路由服务没在运行」）：打开设置的对应分组
  // 要等设置读到才知道那个应用、那项功能停没停用，先记下来
  const [pendingLink, setPendingLink] = useState<UrlNavigation | null>(null);
  // 这次是从链接直接打开的设置：停在设置页期间不自动弹教程，免得把页面切走
  const [settingsFromLink, setSettingsFromLink] = useState(false);
  useUrlNavigation((navigation) => {
    if ("section" in navigation) {
      const navigate = () => {
        setSettingsFromLink(true);
        openSettings(navigation.section);
      };
      if (!confirmLeaveRef.current(navigate)) navigate();
    }
    setPendingLink(navigation);
  });
  const followLink = (navigation: UrlNavigation) => {
    if ("section" in navigation) {
      if (!isSettingsSectionListed(settingsData, navigation.section)) {
        toast.info(
          t("nav.featureNotEnabled", { name: featureLabel(t, "routing") }),
          { description: t("nav.featureNotEnabledDesc") },
        );
      }
      return;
    }
    const { app, intent, providerId } = navigation;
    if (!isAppManaged(settingsData, app)) {
      toast.info(t("nav.appNotEnabled", { name: APP_DISPLAY_NAME[app] }), {
        description: t("nav.appNotEnabledDesc"),
      });
      return;
    }
    const navigate = () => {
      setActiveApp(app);
      setCurrentView("providers");
      // 还在等初次选择：先把教程走完，这时什么都存不进去
      if (settingsData?.initialSetup) return;
      // 换了应用、新面板还没报上来：表单按它实际生效的模式
      if (intent === "add") openAddProvider(undefined);
      if (intent === "needsRoute" && providerId) {
        setTrayNeedsRoute({ app, providerId, nonce: Date.now() });
      }
    };
    if (!confirmLeaveRef.current(navigate)) navigate();
  };

  useEffect(() => {
    localStorage.setItem(VIEW_STORAGE_KEY, currentView);
  }, [currentView]);

  const { data: settingsData, isError: settingsFailed } = useSettingsQuery();
  useEffect(() => {
    if (!pendingLink || (!settingsData && !settingsFailed)) return;
    setPendingLink(null);
    followLink(pendingLink);
    // followLink 每次渲染都是新函数，只在链接和设置就绪时处理一次
  }, [pendingLink, settingsData, settingsFailed]);
  useCopilotVscodeSyncNotifications(settingsData?.copilotVscode);
  // 首屏语言来自 localStorage 缓存；拿到后端保存的语言后再校正一次
  useEffect(() => {
    void syncLanguageFromSettings(settingsData?.language).catch((error) =>
      console.warn("[i18n] Failed to load the saved language", error),
    );
  }, [settingsData?.language]);
  // 启用着、也没从侧栏隐藏的应用；停用的应用界面上哪儿都不出现
  const visibleApps = useMemo<VisibleApps>(
    () =>
      resolveVisibleApps({
        visibleApps: settingsData?.visibleApps,
        managedApps: settingsData?.managedApps,
      }),
    [settingsData?.visibleApps, settingsData?.managedApps],
  );

  // 在教程里勾选时，侧栏先照勾选显示；只影响侧栏，其他地方等保存后按设置来
  const [setupPreview, setSetupPreview] = useState<SetupChoices | null>(null);
  const sidebarApps = useMemo<VisibleApps>(
    () =>
      setupPreview
        ? resolveVisibleApps({
            visibleApps: settingsData?.visibleApps,
            managedApps: setupPreview.apps,
          })
        : visibleApps,
    [setupPreview, settingsData?.visibleApps, visibleApps],
  );

  // 默认打开的应用跟应用页拖出来的顺序走
  const getFirstVisibleApp = (): AppId =>
    orderAppIds(settingsData?.appOrder).find((app) => visibleApps[app]) ??
    "claude";

  // 正看着的应用在别的页面被停用了：换走之前说明一声。教程里刚取消勾选的不用说
  const previousManagedRef = useRef(settingsData);
  useEffect(() => {
    const previous = previousManagedRef.current;
    previousManagedRef.current = settingsData;
    if (
      previous &&
      setupPreview === null &&
      currentView === "providers" &&
      isAppManaged(previous, activeApp) &&
      !isAppManaged(settingsData, activeApp)
    ) {
      toast.info(
        t("nav.appNotEnabled", { name: APP_DISPLAY_NAME[activeApp] }),
        { description: t("nav.appNotEnabledDesc") },
      );
    }
  }, [settingsData]);

  useEffect(() => {
    if (!visibleApps[activeApp]) {
      setActiveApp(getFirstVisibleApp());
    }
  }, [visibleApps, activeApp]);

  // 当前页面的功能被关掉了（别的页面关的，或者上次停在这一页）：回到供应商页
  useEffect(() => {
    if (isViewAvailable(settingsData, currentView)) return;
    const feature = featureOfView(currentView);
    if (feature) {
      toast.info(
        t("nav.featureNotEnabled", { name: featureLabel(t, feature) }),
        { description: t("nav.featureNotEnabledDesc") },
      );
    }
    setCurrentView("providers");
  }, [settingsData, currentView]);
  // 设置里的这一节属于关掉的功能（「本地路由」）：停在有功能开关的「通用」
  const shownSettingsSection = isSettingsSectionListed(
    settingsData,
    settingsSection,
  )
    ? settingsSection
    : "general";

  useEffect(() => {
    if (currentView === "hermesMemory" && activeApp !== "hermes") {
      setCurrentView("providers");
    }
  }, [activeApp, currentView]);

  useEffect(() => {
    const checkEnvOnStartup = async () => {
      try {
        const allConflicts = await checkAllEnvConflicts();
        const flatConflicts = Object.values(allConflicts).flat();

        if (flatConflicts.length > 0) {
          setEnvConflicts(flatConflicts);
          if (!sessionStorage.getItem("env_banner_dismissed")) {
            setShowEnvBanner(true);
          }
        }
      } catch (error) {
        console.error(
          "[App] Failed to check environment conflicts on startup:",
          error,
        );
      }
    };

    void checkEnvOnStartup();
  }, []);

  // 只在应用真正切换时查：首次挂载已由上面的启动检查覆盖（上游 0663c0da）
  const prevActiveAppRef = useRef<AppId>(activeApp);
  useEffect(() => {
    if (prevActiveAppRef.current === activeApp) return;
    prevActiveAppRef.current = activeApp;
    if (!(ENV_CHECK_APPS as readonly string[]).includes(activeApp)) {
      return;
    }

    const checkEnvOnSwitch = async () => {
      try {
        const conflicts = await checkEnvConflicts(activeApp);
        if (conflicts.length === 0) {
          return;
        }

        setEnvConflicts((previous) => {
          const existingKeys = new Set(
            previous.map(
              (conflict) => `${conflict.varName}:${conflict.sourcePath}`,
            ),
          );
          const nextConflicts = conflicts.filter(
            (conflict) =>
              !existingKeys.has(`${conflict.varName}:${conflict.sourcePath}`),
          );
          return [...previous, ...nextConflicts];
        });

        if (!sessionStorage.getItem("env_banner_dismissed")) {
          setShowEnvBanner(true);
        }
      } catch (error) {
        console.error(
          "[App] Failed to check environment conflicts on app switch:",
          error,
        );
      }
    };

    void checkEnvOnSwitch();
  }, [activeApp]);

  // 正在编辑的供应商不放 App 的 state：开关编辑页时不让整个 App 和列表重渲染（上游 d0e47b2d）
  const editProviderStore = useCreateEditProviderStore();
  // 新增页和编辑页共用的表单很大，启动后空闲时先拉好（编辑页在 EditProviderHost 里预取）
  useEffect(() => preloadOnIdle(loadAddProviderDialog), []);
  const [usageProvider, setUsageProvider] = useState<Provider | null>(null);
  // 每次打开用量脚本弹窗算一次新会话：同一张卡关了再开、或切应用后同 id 的卡，都不沿用上次的表单状态
  const [usageModalSession, setUsageModalSession] = useState(0);
  const openUsageScriptModal = useCallback((provider: Provider) => {
    setUsageModalSession((n) => n + 1);
    setUsageProvider(provider);
  }, []);
  const [confirmAction, setConfirmAction] = useState<{
    provider: Provider;
    action: "remove" | "delete";
  } | null>(null);
  const [envConflicts, setEnvConflicts] = useState<
    import("@/types/env").EnvConflict[]
  >([]);
  const [showEnvBanner, setShowEnvBanner] = useState(false);
  const [envBannerHeight, setEnvBannerHeight] = useState(0);

  useEffect(() => {
    setIsAddOpen(false);
    editProviderStore.close();
    setUsageProvider(null);
    setConfirmAction(null);
  }, [activeApp, currentView]);

  const effectiveUsageProvider = useLastValidValue(usageProvider);
  const mainScrollRef = useRef<HTMLElement>(null);
  const providerScrollContainerRef = useRef<HTMLDivElement>(null);

  // 切换应用时回到列表顶部，避免沿用上一个应用的滚动位置（上游 4837fe2c）。
  useLayoutEffect(() => {
    if (currentView !== "providers") return;

    for (const container of [
      mainScrollRef.current,
      providerScrollContainerRef.current,
    ]) {
      if (container) {
        container.scrollTop = 0;
        container.scrollLeft = 0;
      }
    }
  }, [activeApp, currentView]);

  const promptPanelRef = useRef<any>(null);
  const addActionButtonClass = "theme-floating-action rounded-full w-8 h-8";

  const {
    isRunning: isProxyRunning,
    takeoverStatus,
    status: proxyStatus,
  } = useProxyStatus();
  const isCurrentAppTakeoverActive =
    (appHas(activeApp, "routeMode") && takeoverStatus?.[activeApp]) || false;

  const { data, isLoading, refetch } = useProvidersQuery(activeApp, {
    isProxyRunning,
  });
  const providers = useMemo(() => data?.providers ?? {}, [data]);
  const currentProviderId = data?.currentProviderId ?? "";
  const appMode = useAppMode(activeApp);
  const isOpenClawView =
    activeApp === "openclaw" &&
    (currentView === "providers" ||
      currentView === "workspace" ||
      currentView === "sessions" ||
      currentView === "openclawEnv" ||
      currentView === "openclawTools" ||
      currentView === "openclawAgents");
  const { data: openclawHealthWarnings = [] } =
    useOpenClawHealth(isOpenClawView);
  const isHermesView =
    activeApp === "hermes" &&
    (currentView === "providers" || currentView === "hermesMemory");
  const { data: hermesHealthWarnings = [] } = useHermesHealth(isHermesView);
  // 功能关着时，页头和「更多」菜单里也没有它的入口
  const mcpEnabled = isFeatureEnabled(settingsData, "mcp");
  const promptsEnabled = isFeatureEnabled(settingsData, "prompts");
  const usageEnabled = isFeatureEnabled(settingsData, "usage");
  const sessionsEnabled = isFeatureEnabled(settingsData, "sessions");
  const hasSkillsSupport = isFeatureEnabled(settingsData, "skills");
  const hasSessionSupport =
    sessionsEnabled &&
    (activeApp === "claude" ||
      activeApp === "codex" ||
      activeApp === "grokbuild" ||
      activeApp === "opencode" ||
      activeApp === "openclaw" ||
      activeApp === "gemini" ||
      activeApp === "pi" ||
      activeApp === "omp" ||
      activeApp === "stepcode" ||
      activeApp === "mcode" ||
      activeApp === "dsh");

  const {
    addProvider,
    updateProvider,
    switchProvider,
    deleteProvider,
    saveUsageScript,
    setAsDefaultModel,
  } = useProviderActions(
    activeApp,
    isProxyRunning,
    isProxyRunning && isCurrentAppTakeoverActive,
  );

  // Kimi「添加」：写进 config.toml 但不改默认模型；改默认模型走「设为默认」（切换）
  // Kimi「添加」只写进 config.toml、不改默认模型；「切换」走 switchProvider。
  // Copilot CLI 的自带模型卡同理：「添加」只写进 providers.json，默认模型在 copilot 里用 /model 选。
  // Qoder 的「添加」写进当前版本 settings.json 的 providers；官方账号卡的「添加」走切号
  const addNativeProviderToConfig = async (
    provider: Provider,
    app: "kimi" | "copilot" | "qoder",
  ) => {
    try {
      await providersApi.addToLiveConfig(provider.id, app);
    } catch (error) {
      toast.error(extractErrorMessage(error));
      return;
    } finally {
      // 失败也重读：文件可能在客户端里改过，「已添加」状态要跟上
      await queryClient.invalidateQueries({ queryKey: ["providers", app] });
    }
    toast.success(
      t("notifications.addToConfigSuccess", { defaultValue: "已添加到配置" }),
    );
  };

  const disableOmoMutation = useDisableCurrentOmo();
  const handleDisableOmo = () => {
    disableOmoMutation.mutate(undefined, {
      onSuccess: () => {
        toast.success(t("omo.disabled", { defaultValue: "OMO 已停用" }));
      },
      onError: (error: Error) => {
        toast.error(
          t("omo.disableFailed", {
            defaultValue: "停用 OMO 失败: {{error}}",
            error: extractErrorMessage(error),
          }),
        );
      },
    });
  };

  const disableOmoSlimMutation = useDisableCurrentOmoSlim();
  const handleDisableOmoSlim = () => {
    disableOmoSlimMutation.mutate(undefined, {
      onSuccess: () => {
        toast.success(t("omo.disabled", { defaultValue: "OMO 已停用" }));
      },
      onError: (error: Error) => {
        toast.error(
          t("omo.disableFailed", {
            defaultValue: "停用 OMO 失败: {{error}}",
            error: extractErrorMessage(error),
          }),
        );
      },
    });
  };

  // 后台查到了 ChatGPT workspace 名称，账号的显示名变了
  useServerEvent<ManagedAuthProvider>("managed-auth-updated", (provider) => {
    void queryClient.invalidateQueries({
      queryKey: managedAuthStatusQueryKey(provider),
    });
  });

  // 主界面和托盘切换、新增、保存 Grok Build 卡片都走这一个事件
  useServerEvent<GrokDesktopSyncNotice>("grokbuild-desktop-sync", (notice) => {
    showGrokDesktopSyncNotice(notice, t);
  });

  const currentViewRef = useRef(currentView);
  const isEnvBannerVisible = showEnvBanner && envConflicts.length > 0;
  const headerTopOffset =
    DRAG_BAR_HEIGHT + (isEnvBannerVisible ? envBannerHeight : 0);
  // 窄屏把页头操作挪到第二行的页面；MCP、Skills、统一供应商的操作已在页内页头里
  const resourceToolbar = ["prompts"].includes(currentView);
  const [launchDashboardOpen, setLaunchDashboardOpen] = useState(false);
  const openHermesWebUI = useOpenHermesWebUI(() =>
    setLaunchDashboardOpen(true),
  );

  useEffect(() => {
    if (!isEnvBannerVisible && envBannerHeight !== 0) {
      setEnvBannerHeight(0);
    }
  }, [envBannerHeight, isEnvBannerVisible]);

  useEffect(() => {
    currentViewRef.current = currentView;
  }, [currentView]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "," && (event.metaKey || event.ctrlKey)) {
        event.preventDefault();
        // 已在设置页：不算离开，不弹确认，也不清掉编辑页的未保存登记
        if (currentViewRef.current === "settings") return;
        const openSettings = () => setCurrentView("settings");
        if (!confirmLeaveRef.current(openSettings)) openSettings();
        return;
      }

      if (event.key !== "Escape" || event.defaultPrevented) return;

      if (document.body.style.overflow === "hidden") return;

      const view = currentViewRef.current;
      if (view === "providers") return;

      if (isTextEditableTarget(event.target)) return;

      event.preventDefault();
      setCurrentView(view === "skillsDiscovery" ? "skills" : "providers");
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, []);

  const handleOpenWebsite = async (url: string) => {
    try {
      await settingsApi.openExternal(url);
    } catch (error) {
      const detail =
        extractErrorMessage(error) ||
        t("notifications.openLinkFailed", {
          defaultValue: "链接打开失败",
        });
      toast.error(detail);
    }
  };

  const handleEditProvider = async ({
    provider,
    originalId,
    editorSave,
  }: {
    provider: Provider;
    originalId?: string;
    editorSave?: ProviderEditorSave;
  }) => {
    await updateProvider(provider, originalId, editorSave);
    // 不在这里关编辑页：保存成功后由发起保存的那次编辑会话自己关；这时用户可能已经打开了
    // 别的卡的编辑页，这里一关就把新的那页关掉了（上游 49e82664）
  };

  // 累加式应用的「已添加」和「默认」都现读客户端文件，移除前后重读一遍
  const refreshAdditiveLiveState = (app: AppId) =>
    refreshAdditiveLiveStateFor(queryClient, app);

  const handleConfirmAction = async () => {
    if (!confirmAction) return;
    const { provider, action } = confirmAction;

    if (action === "remove") {
      // Remove from live config only (for additive mode apps like OpenCode/OpenClaw)
      // Does NOT delete from database - provider remains in the list
      try {
        await providersApi.removeFromLiveConfig(provider.id, activeApp);
      } catch (error) {
        const detail = extractErrorMessage(error);
        const description =
          (appHas(activeApp, "piFamily")
            ? translatePiProviderMutationError(detail, t)
            : activeApp === "kimi"
              ? translateKimiProviderMutationError(detail, t)
              : "") || detail;
        // 默认模型可能在客户端里改过、页面还是旧的：失败了也重读，让「默认」和移除按钮跟上
        void refreshAdditiveLiveState(activeApp).catch(() => undefined);
        toast.error(t("notifications.removeFromConfigFailed"), {
          description: description || t("common.unknown"),
          closeButton: true,
        });
        return;
      }
      await refreshAdditiveLiveState(activeApp);
      toast.success(
        t("notifications.removeFromConfigSuccess", {
          defaultValue: "已从配置移除",
        }),
        { closeButton: true },
      );
    } else {
      await deleteProvider(provider.id);
    }
    setConfirmAction(null);
  };

  const generateUniqueProviderCopyKey = (
    originalKey: string,
    existingKeys: string[],
  ): string => {
    const baseKey = `${originalKey}-copy`;

    if (!existingKeys.includes(baseKey)) {
      return baseKey;
    }

    let counter = 2;
    while (existingKeys.includes(`${baseKey}-${counter}`)) {
      counter++;
    }
    return `${baseKey}-${counter}`;
  };

  const handleDuplicateProvider = async (provider: Provider) => {
    // CodeBuddy's provider key is the model id sent upstream and is locked in
    // the editor, so a "-copy" key would be an unusable model. Cards hide the
    // action; this guards any other caller.
    if (activeApp === "codebuddy") return;
    if (
      activeApp === "opencode" &&
      provider.category !== "omo" &&
      provider.category !== "omo-slim"
    ) {
      // A copy gets a new ID, so it cannot inherit a built-in definition.
      // Native V2 declarations name their package in `package`, not `npm`.
      const isNative = isNativeOpencodeConfig(
        JSON.stringify(provider.settingsConfig),
        provider.meta?.opencodeConfigFormat,
      );
      if (
        !hasOpencodeDefinition(
          provider.settingsConfig,
          isNative ? "package" : "npm",
        )
      ) {
        toast.error(
          t(
            isNative
              ? "opencode.duplicateRequiresNativeDefinition"
              : "opencode.duplicateRequiresDefinition",
          ),
        );
        return;
      }
    }

    const duplicatedProvider: Omit<Provider, "id" | "createdAt"> & {
      providerKey?: string;
      addToLive?: boolean;
    } = {
      name: `${provider.name} copy`,
      settingsConfig: JSON.parse(JSON.stringify(provider.settingsConfig)), // 深拷贝
      websiteUrl: provider.websiteUrl,
      category: provider.category,
      meta: provider.meta
        ? JSON.parse(JSON.stringify(provider.meta))
        : undefined, // 深拷贝
      icon: provider.icon,
      iconColor: provider.iconColor,
    };

    if (
      activeApp === "opencode" ||
      activeApp === "openclaw" ||
      activeApp === "hermes" ||
      activeApp === "zcode" ||
      activeApp === "pi" ||
      activeApp === "omp" ||
      activeApp === "stepcode"
    ) {
      let liveProviderIds: string[] = [];
      try {
        liveProviderIds =
          activeApp === "opencode"
            ? await queryClient.ensureQueryData({
                queryKey: ["opencodeLiveProviderIds"],
                queryFn: () => providersApi.getOpenCodeLiveProviderIds(),
              })
            : activeApp === "openclaw"
              ? await queryClient.ensureQueryData({
                  queryKey: openclawKeys.liveProviderIds,
                  queryFn: () => providersApi.getOpenClawLiveProviderIds(),
                })
              : activeApp === "hermes"
                ? await queryClient.ensureQueryData({
                    queryKey: hermesKeys.liveProviderIds,
                    queryFn: () => providersApi.getHermesLiveProviderIds(),
                  })
                : activeApp === "zcode"
                  ? await queryClient.ensureQueryData({
                      queryKey: zcodeKeys.liveProviderIds,
                      queryFn: () => providersApi.getZCodeLiveProviderIds(),
                    })
                  : activeApp === "omp" || activeApp === "stepcode"
                    ? (
                        await queryClient.ensureQueryData({
                          queryKey: piStateKey(activeApp),
                          queryFn: () => piApi.getCurrentState(activeApp),
                        })
                      ).enabledProviderIds
                    : await queryClient.ensureQueryData({
                        queryKey: ["piLiveProviderIds"],
                        queryFn: () => providersApi.getPiLiveProviderIds(),
                      });
      } catch (error) {
        console.error(
          "[App] Failed to load live provider IDs for duplication",
          error,
        );
        const errorMessage = extractErrorMessage(error);
        toast.error(
          t("notifications.duplicateLiveIdsLoadFailed", {
            defaultValue: "读取配置中的供应商标识失败，请先修复配置后再试",
          }) + (errorMessage ? `: ${errorMessage}` : ""),
        );
        return;
      }

      const existingKeys = Array.from(
        new Set([...Object.keys(providers), ...liveProviderIds]),
      );
      duplicatedProvider.providerKey = generateUniqueProviderCopyKey(
        provider.id,
        existingKeys,
      );
      duplicatedProvider.addToLive = false;
    } else if (
      activeApp === "mcode" ||
      activeApp === "dsh" ||
      activeApp === "kimi"
    ) {
      // The list includes live custom nodes; the backend also guards native account keys.
      duplicatedProvider.providerKey = generateUniqueProviderCopyKey(
        provider.id,
        Object.keys(providers),
      );
      if (activeApp === "kimi") {
        // Kimi 的模型键以供应商键为前缀，复制出来的卡要改成新键，也先不写进 config.toml
        const models = duplicatedProvider.settingsConfig.models ?? {};
        duplicatedProvider.settingsConfig.models = Object.fromEntries(
          Object.entries(models).map(([key, value]) => [
            `${duplicatedProvider.providerKey}/${key.startsWith(`${provider.id}/`) ? key.slice(provider.id.length + 1) : key}`,
            {
              ...(value as Record<string, unknown>),
              provider: duplicatedProvider.providerKey,
            },
          ]),
        );
        duplicatedProvider.addToLive = false;
      }
    } else if (activeApp === "agy") {
      // 复制启动配置，不切 agy 的全局登录（后端只在 addToLive 时按绑定切号）
      duplicatedProvider.addToLive = false;
    } else if (activeApp === "workbuddy") {
      // WorkBuddy model IDs are unique across models.json, so a copy that kept
      // the same models would collide; keep it out of the file until edited.
      duplicatedProvider.providerKey = generateUniqueProviderCopyKey(
        provider.id,
        Object.keys(providers),
      );
      duplicatedProvider.addToLive = false;
    } else if (activeApp === "copilot") {
      // 自带模型卡的 id 就是 providers.json 里的供应商名，副本另起一个；官方卡仍用随机 id。
      // 副本都先不写进 providers.json（官方卡本来就不写）
      if (!isOfficialAccount(activeApp, provider)) {
        // 后端要求供应商名不超过 64 个字符：给「-copy-N」留出位置再截断
        const base =
          normalizeCopilotProviderId(provider.id).slice(
            0,
            COPILOT_PROVIDER_ID_MAX - "-copy-999".length,
          ) || "copilot";
        duplicatedProvider.providerKey = generateUniqueProviderCopyKey(
          base,
          Object.keys(providers),
        );
      }
      duplicatedProvider.addToLive = false;
    }

    await addProvider(duplicatedProvider);
  };

  // 「打开终端」先弹对话框选目录，再由对话框去打开
  const [terminalProvider, setTerminalProvider] = useState<Provider | null>(
    null,
  );
  const handleOpenTerminal = (provider: Provider) => {
    setTerminalProvider(provider);
  };

  const handleImportSuccess = async () => {
    try {
      await queryClient.invalidateQueries({
        queryKey: ["providers"],
        refetchType: "all",
      });
      await queryClient.refetchQueries({
        queryKey: ["providers"],
        type: "all",
      });
    } catch (error) {
      console.error("[App] Failed to refresh providers after import", error);
      await refetch();
    }
  };

  const renderContent = () => {
    // 功能关着：上面的 effect 马上会切回供应商页，这一帧不挂载它的页面（不发它的请求）
    if (!isViewAvailable(settingsData, currentView)) return null;
    const content = (() => {
      switch (currentView) {
        case "accounts":
          return (
            <div className="px-6 py-4">
              <AuthCenterPanel authScrollTarget={authScrollTarget} />
            </div>
          );
        case "usage":
          // 页头、筛选行和滚动区由用量页自己排（上游 S6 版式），外面不再套内边距
          return (
            <UsagePage onOpenRoutingSettings={() => openSettings("routing")} />
          );
        case "apps":
          return (
            <AppsPage
              onOpenAppConfig={(app) => openSettings("appConfig", app)}
            />
          );
        case "settings":
          return (
            <SettingsPage
              section={shownSettingsSection}
              onSectionChange={(section) => {
                if (section === shownSettingsSection && !appConfigScrollTarget)
                  return;
                const select = () => {
                  setSettingsSection(section);
                  setAppConfigScrollTarget(undefined);
                };
                if (!confirmLeaveRef.current(select)) select();
              }}
              appConfigScrollTarget={appConfigScrollTarget}
              onImportSuccess={handleImportSuccess}
              onOpenApps={() => setCurrentView("apps")}
              onOpenApp={(app) => {
                setActiveApp(app);
                setCurrentView("providers");
              }}
            />
          );
        case "prompts":
          return (
            <PromptPanel
              key={activeApp}
              ref={promptPanelRef}
              open={true}
              onOpenChange={() => setCurrentView("providers")}
              appId={activeApp}
            />
          );
        case "skills":
        case "skillsDiscovery":
          // 「已安装 / 发现」合成一页；旧的 skillsDiscovery 视图直接打开「发现」段
          return (
            <UnifiedSkillsPanel
              key={currentView}
              initialView={
                currentView === "skillsDiscovery" ? "discover" : "installed"
              }
            />
          );
        case "mcp":
          return <UnifiedMcpPanel />;
        case "plugins":
          return (
            <PluginsPage
              apps={APP_IDS_WITH.plugins.filter((app) => visibleApps[app])}
              initialApp={
                resolveFeatureApp(
                  settingsData,
                  [activeApp, "claude"],
                  APP_IDS_WITH.plugins,
                ) ?? "claude"
              }
            />
          );
        case "universal":
          return (
            <div className="px-6 pt-4">
              <UniversalProviderPanel />
            </div>
          );

        case "sessions":
          return (
            <SessionManagerPage appId={sessionsAppFilter} fromApp={activeApp} />
          );
        case "workspace":
          return <WorkspaceFilesPanel />;
        case "openclawEnv":
          return <EnvPanel />;
        case "openclawTools":
          return <ToolsPanel />;
        case "openclawAgents":
          return <AgentsDefaultsPanel />;
        case "hermesMemory":
          return <HermesMemoryPanel />;
        default:
          return (
            <div className="px-6 flex flex-col flex-1 min-h-0 overflow-hidden">
              <div
                ref={providerScrollContainerRef}
                className="flex-1 overflow-y-auto overflow-x-hidden pb-12 px-1"
              >
                <AnimatePresence mode="wait">
                  <motion.div
                    key={activeApp}
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    exit={{ opacity: 0 }}
                    transition={{ duration: 0.15 }}
                    className="space-y-4"
                  >
                    {(() => {
                      const listProps = {
                        searchOpen: providerSearchOpen,
                        onSearchOpenChange: setProviderSearchOpen,
                        onEdit: (provider: Provider) =>
                          editProviderStore.open(provider, currentModeView),
                        onDelete: (provider: Provider) =>
                          setConfirmAction({ provider, action: "delete" }),
                        onDuplicate: handleDuplicateProvider,
                        onConfigureUsage: openUsageScriptModal,
                        onOpenWebsite: handleOpenWebsite,
                        onOpenTerminal:
                          activeApp === "claude" ||
                          activeApp === "codex" ||
                          activeApp === "agy" ||
                          activeApp === "grokbuild" ||
                          activeApp === "copilot"
                            ? handleOpenTerminal
                            : undefined,
                        onCreate: () => openAddProvider(currentModeView),
                      };
                      if (supportsAppMode(activeApp)) {
                        return (
                          <SwitchModePanel
                            key={activeApp}
                            app={activeApp}
                            statusSlot={modeStatusSlot}
                            providers={providers}
                            currentProviderId={currentProviderId}
                            isLoading={isLoading}
                            state={appMode}
                            serviceRunning={isProxyRunning}
                            onSwitch={switchProvider}
                            onViewChange={handleProviderModeViewChange}
                            onOpenRoutingSettings={() => {
                              openSettings("routing");
                            }}
                            needsRouteRequest={
                              trayNeedsRoute?.app === activeApp
                                ? trayNeedsRoute
                                : undefined
                            }
                            onNeedsRouteHandled={() => setTrayNeedsRoute(null)}
                            {...listProps}
                          />
                        );
                      }
                      return (
                        <ProviderList
                          {...listProps}
                          providers={providers}
                          currentProviderId={currentProviderId}
                          appId={activeApp}
                          isLoading={isLoading}
                          onSwitch={
                            activeApp === "kimi" ||
                            activeApp === "copilot" ||
                            activeApp === "qoder"
                              ? (provider: Provider) =>
                                  addNativeProviderToConfig(provider, activeApp)
                              : switchProvider
                          }
                          onRemoveFromConfig={
                            appHas(activeApp, "additive")
                              ? (provider) =>
                                  setConfirmAction({
                                    provider,
                                    action: "remove",
                                  })
                              : undefined
                          }
                          onDisableOmo={
                            activeApp === "opencode"
                              ? handleDisableOmo
                              : undefined
                          }
                          onDisableOmoSlim={
                            activeApp === "opencode"
                              ? handleDisableOmoSlim
                              : undefined
                          }
                          onSetAsDefault={
                            activeApp === "openclaw" ||
                            activeApp === "opencode" ||
                            activeApp === "qoder" ||
                            activeApp === "stepcode"
                              ? setAsDefaultModel
                              : activeApp === "hermes" || activeApp === "kimi"
                                ? (provider: Provider) =>
                                    switchProvider(provider)
                                : undefined
                          }
                        />
                      );
                    })()}
                  </motion.div>
                </AnimatePresence>
              </div>
            </div>
          );
      }
    })();

    return (
      <AnimatePresence mode="wait">
        <motion.div
          key={currentView}
          className="flex flex-1 min-h-0 flex-col"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.2 }}
        >
          <Suspense fallback={<PageLoading />}>{content}</Suspense>
        </motion.div>
      </AnimatePresence>
    );
  };

  return (
    <div
      className={`app-shell ${resourceToolbar ? "resource-toolbar-page" : ""} md:pl-14 flex flex-col h-screen overflow-hidden bg-background text-foreground selection:bg-primary/30 pb-4`}
      style={{
        overflowX: "hidden",
        paddingTop: `calc(${headerTopOffset}px + var(--web-header-height, ${HEADER_HEIGHT}px))`,
      }}
    >
      <div
        className="fixed top-0 left-0 right-0 z-[60]"
        style={{ height: DRAG_BAR_HEIGHT }}
      />

      {isEnvBannerVisible && (
        <EnvWarningBanner
          conflicts={envConflicts}
          topOffset={DRAG_BAR_HEIGHT}
          onHeightChange={setEnvBannerHeight}
          onDismiss={() => {
            setShowEnvBanner(false);
            sessionStorage.setItem("env_banner_dismissed", "true");
          }}
          onDeleted={async () => {
            try {
              const allConflicts = await checkAllEnvConflicts();
              const flatConflicts = Object.values(allConflicts).flat();
              setEnvConflicts(flatConflicts);
              if (flatConflicts.length === 0) {
                setShowEnvBanner(false);
              }
            } catch (error) {
              console.error(
                "[App] Failed to re-check conflicts after deletion:",
                error,
              );
            }
          }}
        />
      )}

      <header
        className="fixed inset-x-0 md:left-14 z-50 transition-colors duration-300 bg-background/80 backdrop-blur-md"
        style={{
          top: headerTopOffset,
          height: `var(--web-header-height, ${HEADER_HEIGHT}px)`,
        }}
      >
        <div
          data-page-toolbar
          className="flex h-full items-center justify-between gap-2 px-6"
        >
          <div className="flex items-center gap-1">
            {currentView !== "providers" ? (
              <div className="flex items-center gap-2">
                <Button
                  variant="outline"
                  size="icon"
                  aria-label={t("common.back")}
                  onClick={() =>
                    setCurrentView(
                      currentView === "skillsDiscovery"
                        ? "skills"
                        : "providers",
                    )
                  }
                  className="mr-2 rounded-lg"
                >
                  <ArrowLeft className="w-4 h-4" />
                </Button>
                {/* 这几页自带上游页头（图标 + 标题 + 操作），外壳的标题只留给读屏，避免显示两遍 */}
                <h1
                  className={cn(
                    "text-lg font-semibold",
                    PAGES_WITH_OWN_HEADER.has(currentView) && "sr-only",
                  )}
                >
                  {currentView === "usage" && t("nav.usage")}
                  {currentView === "accounts" && t("settings.authCenter.title")}
                  {currentView === "apps" && t("nav.apps")}
                  {currentView === "settings" && t("settings.title")}
                  {currentView === "prompts" &&
                    t("prompts.title", { appName: t(`apps.${activeApp}`) })}
                  {currentView === "skills" && t("skills.title")}
                  {currentView === "skillsDiscovery" && t("skills.title")}
                  {currentView === "mcp" && t("mcp.unifiedPanel.title")}
                  {currentView === "universal" &&
                    t("universalProvider.title", {
                      defaultValue: "统一供应商",
                    })}
                  {currentView === "sessions" && t("sessionManager.title")}
                  {currentView === "workspace" && t("workspace.title")}
                  {currentView === "openclawEnv" && t("openclaw.env.title")}
                  {currentView === "openclawTools" && t("openclaw.tools.title")}
                  {currentView === "openclawAgents" &&
                    t("openclaw.agents.title")}
                  {currentView === "hermesMemory" && t("hermes.memory.title")}
                </h1>
              </div>
            ) : (
              <div className="flex items-center gap-2">
                {!appHas(activeApp, "piFamily") && (
                  <RoutingActivationBrand
                    active={isProxyRunning && isCurrentAppTakeoverActive}
                    contextKey={activeApp}
                    ready={
                      proxyStatus !== undefined && takeoverStatus !== undefined
                    }
                  />
                )}
                {/* 模式连接徽标（上游 v7）：实际生效的模式与那家，不跟随正在查看的页签；窄屏改画在模式行下 */}
                {supportsAppMode(activeApp) && (
                  <div
                    ref={setModeStatusSlot}
                    className="hidden min-w-0 max-w-[16rem] md:flex"
                  />
                )}
                <Button
                  variant="ghost"
                  size="icon"
                  onClick={() => openSettings("general")}
                  title={t("common.settings")}
                  className="hover:bg-black/5 dark:hover:bg-white/5"
                >
                  <Settings className="w-4 h-4" />
                </Button>
                <UpdateBadge onClick={() => openSettings("about")} />
                {isCurrentAppTakeoverActive && usageEnabled && (
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={() => handleViewChange("usage")}
                    title={t("usage.title", {
                      defaultValue: "使用统计",
                    })}
                    className="hover:bg-black/5 dark:hover:bg-white/5"
                  >
                    <BarChart2 className="w-4 h-4" />
                  </Button>
                )}
              </div>
            )}
          </div>

          <div className="flex flex-1 min-w-0 items-center justify-end gap-1.5">
            {currentView === "providers" &&
              activeApp !== "mcode" &&
              activeApp !== "dsh" &&
              activeApp !== "workbuddy" &&
              activeApp !== "codebuddy" &&
              activeApp !== "qoder" &&
              activeApp !== "stepcode" &&
              (settingsData?.showProfileSwitcher ?? false) && (
                <div className="flex shrink-0 items-center">
                  <ProfileSwitcher activeApp={activeApp} />
                </div>
              )}
            <div className="flex min-w-0 flex-1 items-center justify-end overflow-hidden">
              {(currentView === "providers" || currentView === "prompts") && (
                <AppSwitcher
                  activeApp={activeApp}
                  onSwitch={setActiveApp}
                  visibleApps={visibleApps}
                />
              )}
            </div>
            <div className="flex shrink-0 items-center">
              <div className="flex shrink-0 items-center gap-1.5 ml-auto">
                {currentView === "accounts" && (
                  <>
                    <AuthSectionsControl
                      onHideSection={(target) =>
                        // 正定位着的那张也能隐藏：不清掉定位，它会一直显示
                        setAuthScrollTarget((prev) =>
                          prev === target ? null : prev,
                        )
                      }
                    />
                    <span data-tour="auth-refresh" className="inline-flex">
                      <RefreshAllQuotaButton />
                    </span>
                  </>
                )}
                {currentView === "prompts" && (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => promptPanelRef.current?.openAdd()}
                    className="hover:bg-black/5 dark:hover:bg-white/5"
                  >
                    <Plus className="w-4 h-4 mr-2" />
                    {t("prompts.add")}
                  </Button>
                )}
                {currentView === "providers" && (
                  <>
                    {(settingsData?.showProviderSearch ?? true) && (
                      <HoverTip
                        content={t("provider.searchButtonTip", {
                          shortcut: isMac() ? "⌘F" : "Ctrl+F",
                          defaultValue: "搜索供应商（{{shortcut}}）",
                        })}
                      >
                        <Button
                          variant="ghost"
                          size="icon"
                          className="h-8 w-8"
                          aria-label={t("provider.searchAriaLabel", {
                            defaultValue: "搜索供应商",
                          })}
                          aria-pressed={providerSearchOpen}
                          onClick={() => setProviderSearchOpen((open) => !open)}
                        >
                          <Search className="h-4 w-4" />
                        </Button>
                      </HoverTip>
                    )}
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          variant="ghost"
                          size="icon"
                          className="h-8 w-8 md:hidden"
                          title={t("common.more", "更多")}
                        >
                          <MoreHorizontal className="h-4 w-4" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent
                        align="end"
                        className="w-48 md:hidden"
                      >
                        {activeApp === "openclaw" ? (
                          <>
                            <DropdownMenuItem
                              onSelect={() => handleViewChange("workspace")}
                            >
                              <FolderOpen className="h-4 w-4" />
                              {t("workspace.manage")}
                            </DropdownMenuItem>
                            {sessionsEnabled && (
                              <DropdownMenuItem onSelect={openAppSessions}>
                                <History className="h-4 w-4" />
                                {t("sessionManager.title")}
                              </DropdownMenuItem>
                            )}
                            <DropdownMenuItem
                              onSelect={() => handleViewChange("openclawEnv")}
                            >
                              <KeyRound className="h-4 w-4" />
                              {t("openclaw.env.title")}
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              onSelect={() => handleViewChange("openclawTools")}
                            >
                              <Shield className="h-4 w-4" />
                              {t("openclaw.tools.title")}
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              onSelect={() =>
                                handleViewChange("openclawAgents")
                              }
                            >
                              <Cpu className="h-4 w-4" />
                              {t("openclaw.agents.title")}
                            </DropdownMenuItem>
                          </>
                        ) : activeApp === "hermes" ? (
                          <>
                            {hasSkillsSupport && (
                              <DropdownMenuItem
                                onSelect={() => handleViewChange("skills")}
                              >
                                <Wrench className="h-4 w-4" />
                                {t("skills.manage")}
                              </DropdownMenuItem>
                            )}
                            <DropdownMenuItem
                              onSelect={() => handleViewChange("hermesMemory")}
                            >
                              <Book className="h-4 w-4" />
                              {t("hermes.memory.title")}
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              onSelect={() => void openHermesWebUI()}
                            >
                              <LayoutDashboard className="h-4 w-4" />
                              {t("hermes.webui.open")}
                            </DropdownMenuItem>
                            {mcpEnabled && (
                              <DropdownMenuItem
                                onSelect={() => handleViewChange("mcp")}
                              >
                                <McpIcon size={16} />
                                {t("mcp.title")}
                              </DropdownMenuItem>
                            )}
                          </>
                        ) : (
                          <>
                            {hasSkillsSupport && (
                              <DropdownMenuItem
                                onSelect={() => handleViewChange("skills")}
                              >
                                <Wrench className="h-4 w-4" />
                                {t("skills.manage")}
                              </DropdownMenuItem>
                            )}
                            {promptsEnabled && (
                              <DropdownMenuItem
                                onSelect={() => handleViewChange("prompts")}
                              >
                                <Book className="h-4 w-4" />
                                {t("prompts.manage")}
                              </DropdownMenuItem>
                            )}
                            {hasSessionSupport && (
                              <DropdownMenuItem onSelect={openAppSessions}>
                                <History className="h-4 w-4" />
                                {t("sessionManager.title")}
                              </DropdownMenuItem>
                            )}
                            {mcpEnabled && (
                              <DropdownMenuItem
                                onSelect={() => handleViewChange("mcp")}
                              >
                                <McpIcon size={16} />
                                {t("mcp.title")}
                              </DropdownMenuItem>
                            )}
                          </>
                        )}
                        <DropdownMenuSeparator />
                        <DropdownMenuItem
                          onSelect={() => openAddProvider(currentModeView)}
                        >
                          <Plus className="h-4 w-4" />
                          {t("header.addProvider")}
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>

                    <div className="hidden items-center gap-1 rounded-xl bg-muted p-1 md:flex">
                      <AnimatePresence mode="wait">
                        <motion.div
                          key={
                            activeApp === "openclaw"
                              ? "openclaw"
                              : activeApp === "hermes"
                                ? "hermes"
                                : "default"
                          }
                          className="flex items-center gap-1"
                          initial={{ opacity: 0 }}
                          animate={{ opacity: 1 }}
                          exit={{ opacity: 0 }}
                          transition={{ duration: 0.15 }}
                        >
                          {activeApp === "openclaw" ? (
                            <>
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => handleViewChange("workspace")}
                                className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                title={t("workspace.manage")}
                              >
                                <FolderOpen className="w-4 h-4" />
                              </Button>
                              {sessionsEnabled && (
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={openAppSessions}
                                  className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                  title={t("sessionManager.title")}
                                >
                                  <History className="w-4 h-4" />
                                </Button>
                              )}
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => handleViewChange("openclawEnv")}
                                className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                title={t("openclaw.env.title")}
                              >
                                <KeyRound className="w-4 h-4" />
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() =>
                                  handleViewChange("openclawTools")
                                }
                                className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                title={t("openclaw.tools.title")}
                              >
                                <Shield className="w-4 h-4" />
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() =>
                                  handleViewChange("openclawAgents")
                                }
                                className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                title={t("openclaw.agents.title")}
                              >
                                <Cpu className="w-4 h-4" />
                              </Button>
                            </>
                          ) : activeApp === "hermes" ? (
                            <>
                              {hasSkillsSupport && (
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={() => handleViewChange("skills")}
                                  className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                  title={t("skills.manage")}
                                >
                                  <Wrench className="w-4 h-4" />
                                </Button>
                              )}
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => handleViewChange("hermesMemory")}
                                className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                title={t("hermes.memory.title")}
                              >
                                <Book className="w-4 h-4" />
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => void openHermesWebUI()}
                                className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                title={t("hermes.webui.open")}
                              >
                                <LayoutDashboard className="w-4 h-4" />
                              </Button>
                              {mcpEnabled && (
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={() => handleViewChange("mcp")}
                                  className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                  title={t("mcp.title")}
                                >
                                  <McpIcon size={16} />
                                </Button>
                              )}
                            </>
                          ) : (
                            <>
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => handleViewChange("skills")}
                                className={cn(
                                  "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5",
                                  "transition-all duration-200 ease-in-out overflow-hidden",
                                  hasSkillsSupport
                                    ? "opacity-100 w-8 scale-100 px-2"
                                    : "opacity-0 w-0 scale-75 pointer-events-none px-0 -ml-1",
                                )}
                                title={t("skills.manage")}
                              >
                                <Wrench className="flex-shrink-0 w-4 h-4" />
                              </Button>
                              {promptsEnabled && (
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={() => handleViewChange("prompts")}
                                  className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                  title={t("prompts.manage")}
                                >
                                  <Book className="w-4 h-4" />
                                </Button>
                              )}
                              <Button
                                variant="ghost"
                                size="sm"
                                onClick={openAppSessions}
                                className={cn(
                                  "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5",
                                  "transition-all duration-200 ease-in-out overflow-hidden",
                                  hasSessionSupport
                                    ? "opacity-100 w-8 scale-100 px-2"
                                    : "opacity-0 w-0 scale-75 pointer-events-none px-0 -ml-1",
                                )}
                                title={t("sessionManager.title")}
                              >
                                <History className="flex-shrink-0 w-4 h-4" />
                              </Button>
                              {mcpEnabled && (
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={() => handleViewChange("mcp")}
                                  className="text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5 w-8 px-2"
                                  title={t("mcp.title")}
                                >
                                  <McpIcon size={16} />
                                </Button>
                              )}
                            </>
                          )}
                        </motion.div>
                      </AnimatePresence>
                    </div>

                    <Button
                      onClick={() => openAddProvider(currentModeView)}
                      size="icon"
                      data-tour="add-provider"
                      aria-label={t("header.addProvider")}
                      title={t("header.addProvider")}
                      className={`ml-2 hidden md:inline-flex ${addActionButtonClass}`}
                    >
                      <Plus className="w-5 h-5" />
                    </Button>
                  </>
                )}
              </div>
            </div>
          </div>
        </div>
      </header>

      <WebSidebar
        activeApp={activeApp}
        currentView={currentView}
        visibleApps={sidebarApps}
        previewDisabledFeatures={setupPreview?.disabledFeatures}
        settingsHasUpdate={hasUpdate}
        onApp={(app) => {
          setActiveApp(app);
          setCurrentView("providers");
        }}
        onView={(view) => {
          // 「设置」上的绿点说的是 CC Switch Web 有新版本，点进去直接到「关于」
          if (view === "settings") {
            openSettings(hasUpdate ? "about" : shownSettingsSection);
            return;
          }
          if (view === "sessions") setSessionsAppFilter("all");
          handleViewChange(view);
        }}
      />

      <main
        ref={mainScrollRef}
        className="flex-1 min-h-0 flex flex-col overflow-y-auto animate-fade-in"
      >
        {isOpenClawView && openclawHealthWarnings.length > 0 && (
          <OpenClawHealthBanner warnings={openclawHealthWarnings} />
        )}
        {isHermesView && hermesHealthWarnings.length > 0 && (
          <HermesHealthBanner
            warnings={hermesHealthWarnings}
            onOpenConfig={() => openHermesWebUI("/config")}
          />
        )}
        {renderContent()}
      </main>

      <Suspense fallback={null}>
        {(isAddOpen || hasOpenedAdd) && (
          <AddProviderDialog
            open={isAddOpen}
            onOpenChange={setIsAddOpen}
            appId={activeApp}
            onSubmit={addProvider}
            modeView={formModeView}
            onOpenAuthCenter={handleOpenAuthCenter}
          />
        )}
      </Suspense>

      <EditProviderHost
        store={editProviderStore}
        appId={activeApp}
        onSubmit={handleEditProvider}
        isProxyTakeover={isProxyRunning && isCurrentAppTakeoverActive}
      />

      {effectiveUsageProvider && (
        <Suspense fallback={null}>
          <UsageScriptModal
            key={`${activeApp}:${effectiveUsageProvider.id}:${usageModalSession}`}
            provider={effectiveUsageProvider}
            appId={activeApp}
            isOpen={Boolean(usageProvider)}
            onClose={() => setUsageProvider(null)}
            onSave={(script) => {
              if (usageProvider) {
                void saveUsageScript(usageProvider, script);
              }
            }}
          />
        </Suspense>
      )}

      <ConfirmDialog
        isOpen={Boolean(confirmAction)}
        title={
          confirmAction?.action === "remove"
            ? t("confirm.removeProvider")
            : t("confirm.deleteProvider")
        }
        message={
          confirmAction
            ? confirmAction.action === "remove"
              ? t("confirm.removeProviderMessage", {
                  name: confirmAction.provider.name,
                })
              : t("confirm.deleteProviderMessage", {
                  name: confirmAction.provider.name,
                })
            : ""
        }
        onConfirm={() => void handleConfirmAction()}
        onCancel={() => setConfirmAction(null)}
      />
      <OpenTerminalDialog
        provider={terminalProvider}
        appId={activeApp}
        onClose={() => setTerminalProvider(null)}
      />
      <ConfirmDialog
        isOpen={pendingLeave !== null}
        title={t("common.unsavedLeaveTitle")}
        message={t("common.unsavedLeaveMessage")}
        confirmText={t("common.unsavedLeaveConfirm")}
        cancelText={t("common.unsavedLeaveCancel")}
        zIndex="top"
        onConfirm={() => {
          const proceed = pendingLeave;
          setPendingLeave(null);
          discardUnsavedChanges();
          proceed?.();
        }}
        onCancel={() => setPendingLeave(null)}
      />
      <ConfirmDialog
        isOpen={launchDashboardOpen}
        title={t("hermes.webui.launchConfirmTitle")}
        message={t("hermes.webui.launchConfirmMessage")}
        confirmText={t("hermes.webui.launchConfirmAction")}
        variant="info"
        onConfirm={() => {
          setLaunchDashboardOpen(false);
          void (async () => {
            try {
              await hermesApi.launchDashboard();
              toast.success(t("hermes.webui.launching"));
            } catch (error) {
              toast.error(t("hermes.webui.launchFailed"), {
                description: extractErrorMessage(error) || undefined,
              });
            }
          })();
        }}
        onCancel={() => setLaunchDashboardOpen(false)}
      />
      <FirstRunNoticeDialog
        autoOpenPaused={settingsFromLink && currentView === "settings"}
        onSetupPreview={setSetupPreview}
        onBeforeOpen={() => {
          // 教程要圈的元素都在供应商页上：从设置 → 关于重新打开时先回到这一页
          setIsAddOpen(false);
          editProviderStore.close();
          setCurrentView("providers");
        }}
        onNavigatePage={(page) => {
          setIsAddOpen(false);
          editProviderStore.close();
          // Web 的授权中心页叫 accounts
          setCurrentView(page === "auth" ? "accounts" : page);
        }}
      />
      <DesktopAppRestartHost />
      <Suspense fallback={null}>
        <DeepLinkImportDialog />
      </Suspense>
    </div>
  );
}

export default App;
