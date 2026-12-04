import { queryOptions } from "@tanstack/react-query";
import { authApi } from "@/lib/api";
import type { ManagedAuthProvider, ManagedAuthStatus } from "@/lib/api/auth";

/** 授权中心某一类托管账号的状态缓存键（授权中心、表单、各卡片共用） */
export const managedAuthStatusQueryKey = (authProvider: ManagedAuthProvider) =>
  ["managed-auth-status", authProvider] as const;

export function managedAuthStatusQuery(authProvider: ManagedAuthProvider) {
  return queryOptions<ManagedAuthStatus>({
    queryKey: managedAuthStatusQueryKey(authProvider),
    queryFn: () => authApi.authGetStatus(authProvider),
    staleTime: 30_000,
  });
}

/**
 * xAI 账号：代理那边可能让账号失效、换掉默认账号，不经授权中心。卡片挂载期间每 15 秒
 * 同步一次副标题与「需要重新登录」提示（xAI OAuth 卡与绑号的 Grok 官方卡）。
 */
export const xaiAuthStatusQuery = {
  ...managedAuthStatusQuery("xai_oauth"),
  refetchInterval: 15_000,
};
