import { useMemo } from "react";
import { useQueries } from "@tanstack/react-query";
import { resolveAuthSections } from "@/components/settings/auth/authSectionOrder";
import { parseFiniteNumber } from "@/components/usage/format";
import type { ManagedAuthProvider } from "@/lib/api/auth";
import { useSettingsQuery } from "@/lib/query";
import { managedAuthStatusQuery } from "@/lib/query/managedAuth";
import { useUsageSummary } from "@/lib/query/usage";
import type { UsageRangeSelection } from "@/types/usage";

const TODAY: UsageRangeSelection = { preset: "today" };
const MANAGED_AUTH_PROVIDERS: ManagedAuthProvider[] = [
  "github_copilot",
  "codex_oauth",
  "xai_oauth",
];

/**
 * 侧栏「用量统计」行尾的今日数字（上游 useSidebarStatus 的用量部分），以及授权中心的入口藏着时
 * 有没有账号要重新登录。Web 侧栏不显示模式标签；授权中心的入口在时也不另挂提醒，所以不查。
 */
export function useSidebarStatus({
  usage = true,
  authHidden = false,
}: {
  /** 用量统计功能开着才查今日用量；关着时各项都是 0 */
  usage?: boolean;
  /** 授权中心的入口关掉了：账号要重新登录时得把入口放回来，这时才查账号状态 */
  authHidden?: boolean;
} = {}) {
  const { data: settings } = useSettingsQuery();
  const { data: cachedTodaySummary } = useUsageSummary(TODAY, undefined, {
    enabled: usage,
    refetchInterval: 60_000,
  });
  // 查询停了缓存还在：功能关着时不拿旧数显示
  const todaySummary = usage ? cachedTodaySummary : undefined;

  const watchedTargets = useMemo(() => {
    if (!authHidden) return new Set<string>();
    const { visibleSections } = resolveAuthSections({
      visibleApps: settings?.visibleApps,
      managedApps: settings?.managedApps,
      appOrder: settings?.appOrder,
      authSectionOrder: settings?.authSectionOrder,
      hiddenAuthSections: settings?.hiddenAuthSections,
      // 只看下面三类账号，和 Antigravity 那张卡无关
      agySupported: false,
    });
    return new Set<string>(visibleSections.map((section) => section.target));
  }, [
    authHidden,
    settings?.visibleApps,
    settings?.managedApps,
    settings?.appOrder,
    settings?.authSectionOrder,
    settings?.hiddenAuthSections,
  ]);
  const authStatuses = useQueries({
    queries: MANAGED_AUTH_PROVIDERS.map((provider) => ({
      ...managedAuthStatusQuery(provider),
      enabled: watchedTargets.has(provider),
      refetchInterval: 60_000,
    })),
  });
  const authNeedsAttention = authStatuses.some(
    (query, index) =>
      watchedTargets.has(MANAGED_AUTH_PROVIDERS[index]) &&
      Boolean(
        query.data?.accounts.some(
          (account) =>
            account.requires_reauth || account.reauth_required === true,
        ),
      ),
  );

  const todayCost = parseFiniteNumber(todaySummary?.totalCost) ?? 0;
  // 和用量页「真实消耗 Tokens」同口径
  const todayTokens = todaySummary?.realTotalTokens ?? 0;
  const todayRequests = todaySummary?.totalRequests ?? 0;
  const todayHitRate = todaySummary?.cacheHitRate ?? 0;

  return {
    todayCost,
    todayTokens,
    todayRequests,
    todayHitRate,
    authNeedsAttention,
  };
}
