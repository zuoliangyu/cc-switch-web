import { SkillsIcon } from "@/components/BrandIcons";
import { isFeatureEnabled, isViewListed } from "@/config/features";
import { memo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  BarChart2,
  Book,
  History,
  KeyRound,
  LayoutGrid,
  Menu,
  Network,
  PanelLeftClose,
  Puzzle,
  Settings,
} from "lucide-react";
import type { AppId } from "@/lib/api";
import type { VisibleApps } from "@/types";
import { APP_DISPLAY_NAME, AppGlyph } from "./AppGlyph";
import { cn } from "@/lib/utils";
import type { TourAnchor } from "@/components/OnboardingTour";
import { useSettingsQuery } from "@/lib/query";
import { useMoneyFormat } from "@/hooks/useMoneyFormat";
import { useAppDisplayOrder } from "@/hooks/useAppDisplayOrder";
import { useSidebarStatus } from "@/hooks/useSidebarStatus";
import {
  fmtInt,
  formatHitRatePercent,
  formatTokensCompact,
  getLocaleFromLanguage,
  getResolvedLang,
  resolveSidebarToday,
  type SidebarTodayItem,
} from "@/components/usage/format";

export type GlobalView =
  | "providers"
  | "mcp"
  | "skills"
  | "plugins"
  | "prompts"
  | "universal"
  | "sessions"
  | "usage"
  | "accounts"
  | "apps"
  | "settings";

/** 使用教程圈侧栏项时找它用（上游侧栏的 nav-* 锚点；Web 的授权中心页叫 accounts） */
const TOUR_ANCHOR: Partial<Record<GlobalView, TourAnchor>> = {
  mcp: "nav-mcp",
  skills: "nav-skills",
  plugins: "nav-plugins",
  prompts: "nav-prompts",
  sessions: "nav-sessions",
  usage: "nav-usage",
  accounts: "nav-auth",
  apps: "nav-apps",
  settings: "nav-settings",
};

/** Expansion is local to the sidebar. The page keeps a fixed rail, so toggling never reflows the reader/editor. */
export const WebSidebar = memo(function WebSidebar({
  activeApp,
  currentView,
  visibleApps,
  previewDisabledFeatures,
  settingsHasUpdate = false,
  onApp,
  onView,
}: {
  activeApp: AppId;
  currentView: string;
  visibleApps: VisibleApps;
  /** 教程里正在勾选的功能：先照这份显示，不给就按设置 */
  previewDisabledFeatures?: string[];
  /** CC Switch Web 有新版本：「设置」上挂绿点，点进去直达「关于」 */
  settingsHasUpdate?: boolean;
  onApp: (app: AppId) => void;
  onView: (view: GlobalView) => void;
}) {
  const { t, i18n } = useTranslation();
  const { data: settings } = useSettingsQuery();
  // 与「应用」页、设置「应用配置」同一个顺序：已安装的排前，各自内部按拖出来的顺序
  const { orderedApps } = useAppDisplayOrder(settings, i18n?.language);
  const { moneyShort } = useMoneyFormat();
  const featureSettings = previewDisabledFeatures
    ? { disabledFeatures: previewDisabledFeatures }
    : settings;
  const authListed = isViewListed(featureSettings, "accounts");
  const {
    todayCost,
    todayTokens,
    todayRequests,
    todayHitRate,
    authNeedsAttention,
  } = useSidebarStatus({
    usage: isFeatureEnabled(settings, "usage"),
    authHidden: !authListed && previewDisabledFeatures === undefined,
  });
  // 关掉的功能没有入口。授权中心例外：有账号要重新登录，或者正停在这一页上，入口照样在
  const isListed = (view: GlobalView) =>
    view === "accounts"
      ? authListed || authNeedsAttention || currentView === "accounts"
      : isViewListed(featureSettings, view);
  // 选了的项里是 0 的不写（没配定价时金额总是 0）；命中率在今天还没有请求时不写；
  // 全都没有就整个不显示。两项都有时只写数、上下两行（「今日」放进悬停和读屏）
  const locale = getLocaleFromLanguage(getResolvedLang(i18n));
  const todayValue = (entry: SidebarTodayItem): string | null => {
    switch (entry) {
      case "cost":
        return todayCost > 0 ? moneyShort(todayCost) : null;
      case "tokens":
        return todayTokens > 0
          ? formatTokensCompact(todayTokens, locale)
          : null;
      case "requests":
        return todayRequests > 0
          ? t("nav.todayRequests", { value: fmtInt(todayRequests, locale) })
          : null;
      case "hitRate":
        return todayRequests > 0
          ? t("nav.todayHitRate", { value: formatHitRatePercent(todayHitRate) })
          : null;
    }
  };
  const todayValues = resolveSidebarToday(settings?.usageDisplay)
    .map(todayValue)
    .filter((part): part is string => part != null);
  const todayText =
    todayValues.length > 0
      ? t("nav.today", { value: todayValues.join(" · ") })
      : undefined;
  const todayTrailing = todayValues.length > 1 ? todayValues : todayText;
  const [expanded, setExpanded] = useState(
    () => localStorage.getItem("cc-switch-web-sidebar-expanded") === "true",
  );
  const [mobileOpen, setMobileOpen] = useState(false);
  const toggle = () =>
    setExpanded((value) => {
      localStorage.setItem("cc-switch-web-sidebar-expanded", String(!value));
      return !value;
    });
  const selectView = (view: GlobalView) => {
    onView(view);
    setMobileOpen(false);
  };
  const item = (
    id: GlobalView,
    label: string,
    icon: ReactNode,
    options: {
      dot?: boolean;
      title?: string;
      /** 名字后面的小字（「用量统计」行尾的今日数字）；数组时每项一行 */
      trailing?: string | string[];
      /** 行尾只写了数时的完整说法，放进悬停和读屏 */
      trailingLabel?: string;
    } = {},
  ) => {
    if (!isListed(id)) return null;
    const trailingLines =
      options.trailing == null
        ? []
        : Array.isArray(options.trailing)
          ? options.trailing
          : [options.trailing];
    const name = [
      options.title ?? label,
      options.trailingLabel ?? trailingLines.join(" · "),
    ]
      .filter(Boolean)
      .join(" · ");
    const showText = expanded || mobileOpen;
    return (
      <button
        key={id}
        type="button"
        aria-label={name}
        title={!expanded || trailingLines.length > 0 ? name : undefined}
        aria-current={currentView === id ? "page" : undefined}
        data-tour={TOUR_ANCHOR[id]}
        onClick={() => selectView(id)}
        className={cn(
          "flex h-nav-row w-full shrink-0 items-center gap-3 rounded-md px-3 text-sm hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring",
          currentView === id && "bg-accent font-medium",
        )}
      >
        <span className="relative inline-flex shrink-0">
          {icon}
          {options.dot && (
            <span
              aria-hidden="true"
              data-testid={`sidebar-dot-${id}`}
              className="absolute -right-1 -top-1 h-2 w-2 rounded-full bg-emerald-500 ring-2 ring-card"
            />
          )}
        </span>
        <span
          className={cn(
            "whitespace-nowrap",
            trailingLines.length > 0 && "grow text-start",
            !showText && "sr-only",
          )}
        >
          {label}
        </span>
        {showText && trailingLines.length > 0 && (
          <span
            aria-hidden="true"
            className="min-w-0 text-end text-xs leading-[13px] tabular-nums text-muted-foreground/70"
          >
            {trailingLines.map((line) => (
              <span
                key={line}
                className={
                  trailingLines.length > 1
                    ? "block whitespace-nowrap"
                    : undefined
                }
              >
                {line}
              </span>
            ))}
          </span>
        )}
      </button>
    );
  };
  return (
    <>
      <button
        type="button"
        aria-label={t("nav.menu", { defaultValue: "导航菜单" })}
        onClick={() => setMobileOpen(true)}
        className="fixed bottom-5 left-3 z-30 rounded-full border bg-card p-3 shadow-md md:hidden"
      >
        <Menu className="h-5 w-5" />
      </button>
      {mobileOpen && (
        <button
          aria-label={t("common.close")}
          onClick={() => setMobileOpen(false)}
          className="fixed inset-0 z-[64] bg-black/30 md:hidden"
        />
      )}
      <aside
        aria-label={t("nav.menu", { defaultValue: "导航菜单" })}
        data-web-sidebar
        className={cn(
          "fixed inset-y-0 left-0 z-[65] flex flex-col border-r border-border bg-card/95 p-2 backdrop-blur-md",
          expanded || mobileOpen ? "w-56 shadow-lg" : "w-14",
          !mobileOpen && "max-md:hidden",
        )}
      >
        <button
          type="button"
          onClick={mobileOpen ? () => setMobileOpen(false) : toggle}
          aria-label={t(
            expanded ? "nav.collapseSidebar" : "nav.expandSidebar",
            { defaultValue: expanded ? "收起侧栏" : "展开侧栏" },
          )}
          className="mb-2 flex h-10 shrink-0 items-center gap-3 rounded-md px-2 hover:bg-accent"
        >
          <PanelLeftClose className="h-5 w-5 shrink-0" />
          <span
            className={cn(
              "font-semibold",
              !expanded && !mobileOpen && "sr-only",
            )}
          >
            CC Switch Web
          </span>
        </button>
        <nav className="min-h-0 flex-1 space-y-1 overflow-y-auto overflow-x-hidden">
          {item("mcp", "MCP", <Network className="h-4 w-4 shrink-0" />)}
          {item(
            "skills",
            "Skills",
            <SkillsIcon className="h-4 w-4 shrink-0" />,
          )}
          {item(
            "plugins",
            t("nav.plugins"),
            <Puzzle className="h-4 w-4 shrink-0" />,
          )}
          {item(
            "prompts",
            t("nav.prompts"),
            <Book className="h-4 w-4 shrink-0" />,
          )}
          {item(
            "universal",
            t("universalProvider.title"),
            <Network className="h-4 w-4 shrink-0" />,
          )}
          {item(
            "sessions",
            t("nav.sessions"),
            <History className="h-4 w-4 shrink-0" />,
          )}
          {item(
            "usage",
            t("nav.usage"),
            <BarChart2 className="h-4 w-4 shrink-0" />,
            { trailing: todayTrailing, trailingLabel: todayText },
          )}
          {item(
            "accounts",
            t("settings.authCenter.title"),
            <KeyRound className="h-4 w-4 shrink-0" />,
          )}
          <div className="my-2 border-t border-border" />
          <div data-tour="apps" className="space-y-1">
            {orderedApps
              .filter((app) => visibleApps[app])
              .map((app) => (
                <button
                  key={app}
                  type="button"
                  aria-label={APP_DISPLAY_NAME[app]}
                  title={!expanded ? APP_DISPLAY_NAME[app] : undefined}
                  aria-current={
                    activeApp === app && currentView === "providers"
                      ? "page"
                      : undefined
                  }
                  onClick={() => {
                    onApp(app);
                    setMobileOpen(false);
                  }}
                  className={cn(
                    "flex h-9 w-full items-center gap-3 rounded-md px-3 text-sm hover:bg-accent",
                    activeApp === app &&
                      currentView === "providers" &&
                      "bg-accent font-medium",
                  )}
                >
                  <AppGlyph
                    app={app}
                    className={activeApp !== app ? "grayscale opacity-60" : ""}
                  />
                  <span
                    className={cn(
                      "whitespace-nowrap",
                      !expanded && !mobileOpen && "sr-only",
                    )}
                  >
                    {APP_DISPLAY_NAME[app]}
                  </span>
                </button>
              ))}
          </div>
        </nav>
        <div className="mt-2 space-y-1 border-t border-border pt-2">
          {item(
            "apps",
            t("nav.apps"),
            <LayoutGrid className="h-4 w-4 shrink-0" />,
          )}
          {item(
            "settings",
            t("settings.title"),
            <Settings className="h-4 w-4 shrink-0" />,
            {
              dot: settingsHasUpdate,
              title: settingsHasUpdate ? t("nav.settingsHasUpdate") : undefined,
            },
          )}
        </div>
      </aside>
    </>
  );
});
