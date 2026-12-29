import { useRef } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { managedAuthStatusQueryKey } from "@/lib/query/managedAuth";
import { stepcodeAccountApi } from "@/lib/api/stepcodeAccount";
import type { SubscriptionQuota } from "@/types/subscription";
import {
  resolveDisplayUsage,
  type LastGoodSnapshot,
} from "@/lib/query/usageDisplay";
import { isManualIdle, useQuotaPolicy } from "@/lib/query/quotaPolicy";
import { extractErrorMessage } from "@/utils/errorUtils";

const REFETCH_INTERVAL = 5 * 60 * 1000;

export const STEPCODE_QUOTA_KEY = ["stepcodeAccountQuota"] as const;

let stepcodeForceRefreshEpoch = 0;

/** 授权中心「全部刷新」：下一次查询跳过后端缓存 */
export function markStepcodeQuotaForceRefresh() {
  stepcodeForceRefreshEpoch += 1;
}

const QUERY_REJECTED_PLACEHOLDER: SubscriptionQuota = {
  tool: "stepcode",
  credentialStatus: "valid",
  credentialMessage: null,
  success: false,
  tiers: [],
  extraUsage: null,
  error: null,
  queriedAt: null,
};

interface UseStepcodeAccountQuotaOptions {
  enabled?: boolean;
  autoQuery?: boolean;
  autoQueryIntervalMinutes?: number;
}

/**
 * Step Code 官方账号的 Step Plan 额度（不用先切号）。授权中心（`StepcodeAccountQuota`）和
 * 官方卡（`StepcodeAccountQuotaFooter`）共用同一份缓存。
 */
export function useStepcodeAccountQuota(
  accountId: string,
  options: UseStepcodeAccountQuotaOptions = {},
) {
  const {
    enabled = true,
    autoQuery = false,
    autoQueryIntervalMinutes = 5,
  } = options;
  const queryClient = useQueryClient();
  const force = useRef(false);
  const seenForceEpoch = useRef(stepcodeForceRefreshEpoch);
  const policy = useQuotaPolicy();
  const autoAllowed = policy.autoAllowed;
  const refetchInterval =
    autoAllowed && autoQuery && autoQueryIntervalMinutes > 0
      ? Math.max(autoQueryIntervalMinutes, 1) * 60 * 1000
      : false;

  const query = useQuery<SubscriptionQuota>({
    queryKey: [STEPCODE_QUOTA_KEY[0], accountId],
    queryFn: async () => {
      const skipCache =
        force.current || seenForceEpoch.current !== stepcodeForceRefreshEpoch;
      force.current = false;
      seenForceEpoch.current = stepcodeForceRefreshEpoch;
      const quota = await stepcodeAccountApi.quota(accountId, skipCache);
      // 登录失效或刚续期成功：账号的「需要重新登录」也跟着变，重读一次状态
      if (
        quota.credentialStatus === "expired" ||
        (skipCache && quota.success)
      ) {
        void queryClient.invalidateQueries({
          queryKey: managedAuthStatusQueryKey("stepcode_oauth"),
        });
      }
      return quota;
    },
    enabled: autoAllowed && enabled && Boolean(accountId),
    refetchInterval,
    refetchIntervalInBackground: Boolean(refetchInterval),
    refetchOnWindowFocus: Boolean(refetchInterval),
    staleTime: REFETCH_INTERVAL,
    retry: 1,
  });

  // 瞬时失败时短暂保留上一次成功的结果；换了账号就不能再用旧账号的
  const lastGoodRef = useRef<{
    key: string;
    snap: LastGoodSnapshot<SubscriptionQuota> | null;
  }>({ key: accountId, snap: null });
  if (lastGoodRef.current.key !== accountId) {
    lastGoodRef.current = { key: accountId, snap: null };
  }
  if (query.data === undefined && query.dataUpdatedAt === 0 && !query.isError) {
    lastGoodRef.current.snap = null;
  }
  const { data, lastGood } = resolveDisplayUsage(
    query.data,
    query.dataUpdatedAt,
    lastGoodRef.current.snap,
    Date.now(),
    { rejected: query.isError },
  );
  lastGoodRef.current.snap = lastGood;

  const refetch: typeof query.refetch = (refetchOptions) => {
    force.current = true;
    return query.refetch(refetchOptions);
  };

  return {
    ...query,
    refetch,
    manualIdle: isManualIdle(policy, query),
    data:
      data ??
      (query.isError
        ? {
            ...QUERY_REJECTED_PLACEHOLDER,
            error: extractErrorMessage(query.error) || null,
          }
        : undefined),
  };
}
