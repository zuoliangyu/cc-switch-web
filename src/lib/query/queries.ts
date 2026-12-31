import { useRef } from "react";
import { providerUsageKeys } from "@/lib/query/usage";
import { resolveDisplayUsage, type LastGoodUsage } from "./usageDisplay";
import { extractErrorMessage } from "@/utils/errorUtils";
import { sortProvidersByName } from "@/utils/providerSort";
import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import {
  providersApi,
  settingsApi,
  usageApi,
  sessionsApi,
  type AppId,
} from "@/lib/api";
import type { Provider, Settings, UsageResult, SessionMeta } from "@/types";

const sortProviders = (
  providers: Record<string, Provider>,
): Record<string, Provider> => {
  const sortedEntries = sortProvidersByName(Object.values(providers)).map(
    (provider) => [provider.id, provider] as const,
  );

  return Object.fromEntries(sortedEntries);
};

/**
 * Claude Desktop 配置状态（后端 `get_claude_desktop_status`）的缓存键：供应商页提示、
 * 应用页状态列与切换 / 导入后的失效共用一个键（上游 9b6a9a0b）。
 */
export const CLAUDE_DESKTOP_STATUS_QUERY_KEY = ["claudeDesktopStatus"] as const;

export interface ProvidersQueryData {
  providers: Record<string, Provider>;
  currentProviderId: string;
}

export interface UseProvidersQueryOptions {
  isProxyRunning?: boolean; // 代理服务是否运行中
  enabled?: boolean;
}

/**
 * 供应商列表查询的公共部分（上游 `providersQueryOptions`）。不设 staleTime：Pi、Kimi、
 * Copilot CLI 等应用的列表现读客户端自己的文件，终端里改完切回窗口要立刻重读。只想复用
 * 缓存的地方（如授权中心）在自己的订阅上加 staleTime（上游 0663c0da / 826dcec1）。
 */
export const providersQueryOptions = (appId: AppId) => ({
  queryKey: ["providers", appId] as const,
  queryFn: async (): Promise<ProvidersQueryData> => {
    let providers: Record<string, Provider> = {};
    let currentProviderId = "";

    try {
      providers = await providersApi.getAll(appId);
    } catch (error) {
      console.error("获取供应商列表失败:", error);
    }

    try {
      currentProviderId = await providersApi.getCurrent(appId);
    } catch (error) {
      console.error("获取当前供应商失败:", error);
    }

    return {
      providers: sortProviders(providers),
      currentProviderId,
    };
  },
});

export const useProvidersQuery = (
  appId: AppId,
  options?: UseProvidersQueryOptions,
): UseQueryResult<ProvidersQueryData> => {
  const { isProxyRunning = false, enabled = true } = options || {};

  return useQuery({
    ...providersQueryOptions(appId),
    enabled,
    // 当代理服务运行时，每 10 秒刷新一次供应商列表
    // 这样可以自动反映后端熔断器自动禁用代理目标的变更
    refetchInterval: isProxyRunning ? 10000 : false,
  });
};

export const useSettingsQuery = (): UseQueryResult<Settings> => {
  return useQuery({
    queryKey: ["settings"],
    queryFn: async () => settingsApi.get(),
  });
};

export interface UseUsageQueryOptions {
  enabled?: boolean;
  autoQueryInterval?: number; // 自动查询间隔（分钟），0 表示禁用
}

export const useUsageQuery = (
  providerId: string,
  appId: AppId,
  options?: UseUsageQueryOptions,
) => {
  const { enabled = true, autoQueryInterval = 0 } = options || {};

  // 计算 staleTime：如果有自动刷新间隔，使用该间隔；否则默认 5 分钟
  // 这样可以避免切换 app 页面时重复触发查询
  const staleTime =
    autoQueryInterval > 0
      ? autoQueryInterval * 60 * 1000 // 与刷新间隔保持一致
      : 5 * 60 * 1000; // 默认 5 分钟

  const query = useQuery<UsageResult>({
    queryKey: providerUsageKeys.script(providerId, appId),
    queryFn: async () => usageApi.query(providerId, appId),
    enabled: enabled && !!providerId,
    refetchInterval:
      autoQueryInterval > 0
        ? Math.max(autoQueryInterval, 1) * 60 * 1000 // 最小1分钟
        : false,
    refetchIntervalInBackground: true, // 后台也继续定时查询
    refetchOnWindowFocus: false,
    retry: false,
    staleTime, // 使用动态计算的缓存时间
    gcTime: 10 * 60 * 1000, // 缓存保留 10 分钟（组件卸载后）
  });

  const scopeKey = `${appId}:${providerId}`;
  const lastGoodRef = useRef<{ key: string; snapshot: LastGoodUsage | null }>({
    key: scopeKey,
    snapshot: null,
  });
  if (lastGoodRef.current.key !== scopeKey)
    lastGoodRef.current = { key: scopeKey, snapshot: null };
  const { data, lastQueriedAt, lastGood } = resolveDisplayUsage(
    query.data,
    query.dataUpdatedAt,
    lastGoodRef.current.snapshot,
    Date.now(),
    { rejected: query.isError },
  );
  lastGoodRef.current.snapshot = lastGood;
  return {
    ...query,
    data:
      data ??
      (query.isError
        ? {
            success: false,
            error: extractErrorMessage(query.error) || undefined,
          }
        : undefined),
    lastQueriedAt,
  };
};

export const useSessionsQuery = () => {
  return useQuery<SessionMeta[]>({
    queryKey: ["sessions"],
    queryFn: async () => sessionsApi.list(),
    staleTime: 30 * 1000,
  });
};
