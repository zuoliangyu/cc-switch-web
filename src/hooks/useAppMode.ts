import { useEffect } from "react";
import {
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import type { AppId } from "@/lib/api";
import type {
  AppMode,
  AppModeView,
  RouteSwitchResult,
  StackRoleBindings,
} from "@/types/proxy";
import { proxyApi } from "@/lib/api/proxy";
import { extractErrorMessage } from "@/utils/errorUtils";
import { appModeQueryKey } from "@/lib/query/appModeKeys";
import { subscribeWindowFocus } from "@/lib/windowActivity";
import { invalidateClaudeOfficialLoginCaches } from "@/lib/query/subscription";
import { appHas, ROUTE_MODE_APP_IDS } from "@/config/appSpecs";
import type { FeatureId } from "@/config/features";

export const supportsAppMode = (app: AppId) => appHas(app, "routeMode");

/** 应用现在的模式（直连 / 路由 / 聚合），还没读到的不在里面。和 {@link useAppMode} 同一份缓存。 */
export function useAppModes(): Partial<Record<AppId, AppMode>> {
  return useQueries({
    queries: ROUTE_MODE_APP_IDS.map((app) => ({
      queryKey: appModeQueryKey(app),
      queryFn: () => proxyApi.getAppMode(app),
      staleTime: 30_000,
    })),
    combine: combineAppModes,
  });
}

function combineAppModes(
  results: { data?: AppModeView }[],
): Partial<Record<AppId, AppMode>> {
  return Object.fromEntries(
    results.flatMap((result, index) =>
      result.data ? [[ROUTE_MODE_APP_IDS[index], result.data.mode]] : [],
    ),
  );
}

/** 关掉这项功能时会退回直连的应用；和路由、聚合无关的功能没有。 */
export function appsLeavingMode(
  modes: Partial<Record<AppId, AppMode>>,
  feature: FeatureId,
): AppId[] {
  return ROUTE_MODE_APP_IDS.filter((app) => {
    const mode = modes[app] ?? "direct";
    return feature === "routing"
      ? mode !== "direct"
      : feature === "stack" && mode === "aggregation";
  });
}

type Action =
  | { kind: "restartDaemon" }
  | { kind: "adoptCatalog" }
  | { kind: "acknowledgeStale" }
  /** `quiet`：错误由调用方就地显示（确认框里），不再弹 toast */
  | { kind: "mode"; mode: AppMode; route?: string; quiet?: boolean }
  | { kind: "member"; id: string; enabled: boolean }
  | { kind: "roleBindings"; bindings: StackRoleBindings }
  | { kind: "route"; id: string };

/**
 * 只读的模式视图（和 useAppMode 同一个查询，不另外轮询）：表单按应用实际的模式给提示。
 * 不支持模式的应用返回 undefined。
 */
export function useAppModeView(app: AppId) {
  return useQuery({
    queryKey: appModeQueryKey(app),
    queryFn: () => proxyApi.getAppMode(app),
    enabled: supportsAppMode(app),
    retry: false,
  }).data;
}

export function useAppMode(app: AppId) {
  const { t } = useTranslation();
  const client = useQueryClient();
  const query = useQuery({
    queryKey: appModeQueryKey(app),
    queryFn: () => proxyApi.getAppMode(app),
    enabled: supportsAppMode(app),
    // 不定时轮询（同上游）：键在 ["providers", app] 下，进出模式、切换与供应商改动随列表失效
    // 刷新，故障转移与应用项目由服务端推送的 provider-switched 刷新（见 useAppServerEvents），
    // 其余随窗口重新聚焦重取；切页重挂 30 秒内复用缓存（上游 0663c0da）
    staleTime: 30_000,
  });
  const { refetch } = query;
  // Codex 的「仍在用旧配置」随模式视图返回，用户在别的窗口重启 Codex 后要重查才会消失。
  // refetchOnWindowFocus 只在页面由隐藏变可见时触发（见 windowActivity），且 30 秒内不重取：
  // 切回一直可见的页面得自己监听。
  useEffect(() => {
    if (app !== "codex") return;
    return subscribeWindowFocus(() => {
      void refetch({ cancelRefetch: false });
    });
  }, [app, refetch]);
  const mutation = useMutation({
    mutationFn: (action: Action): Promise<RouteSwitchResult | void> => {
      if (action.kind === "restartDaemon")
        return proxyApi.restartCodexDaemon().then(() => {});
      if (action.kind === "adoptCatalog")
        return proxyApi.adoptCodexStackCatalog().then(() => {});
      if (action.kind === "acknowledgeStale")
        return proxyApi.acknowledgeCodexStaleClients();
      if (action.kind === "mode")
        return proxyApi.setAppMode(app, action.mode, action.route);
      if (action.kind === "member")
        return proxyApi.setAggregationMember(app, action.id, action.enabled);
      if (action.kind === "roleBindings")
        return proxyApi.setStackRoleBindings(app, action.bindings);
      return proxyApi.setRoute(app, action.id);
    },
    onError: (error, action) => {
      if (action.kind === "mode" && action.quiet) return;
      if (action.kind === "roleBindings") {
        toast.error(
          t("provider.roleBindingsFailed", {
            error: extractErrorMessage(error),
          }),
        );
        return;
      }
      toast.error(extractErrorMessage(error));
    },
    onSettled: async (_data, _error, action) => {
      await Promise.all(
        [
          "providers",
          "proxyStatus",
          "proxyTakeoverStatus",
          "globalProxyConfig",
        ].map((key) => client.invalidateQueries({ queryKey: [key] })),
      );
      // Claude 回到直连会把直连那张卡写回 settings.json，绑号的官方卡可能换掉默认登录：
      // 成败都重读授权中心、默认套餐与额度（上游 9b6a9a0b 的 useModeActions.exitToDirect）
      if (
        app === "claude" &&
        action.kind === "mode" &&
        action.mode === "direct"
      ) {
        await invalidateClaudeOfficialLoginCaches(client);
      }
    },
  });
  return {
    ...query,
    pending: mutation.isPending,
    change: mutation.mutateAsync,
    /** 指定路由目标（聚合模式下是默认那家），返回后端实际生效的结果 */
    setRoute: (id: string) =>
      mutation
        .mutateAsync({ kind: "route", id })
        .then((result) => result as RouteSwitchResult),
  };
}
