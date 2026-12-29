import { useContext } from "react";
import {
  QueryClient,
  QueryClientContext,
  useQuery,
} from "@tanstack/react-query";
import { settingsApi } from "@/lib/api";
import type { Settings } from "@/types";

const FALLBACK_QUERY_CLIENT = new QueryClient();

/**
 * 卡片、明细弹窗、授权中心是否展示额度消耗节奏。Web 设置里只有开 / 关（存 `"all"` / `"off"`）；
 * `"tray"` 是桌面版的「仅托盘」，在这里等于关。没设置或读到不认识的值时按默认显示。
 */
export function useShowQuotaPace(): boolean {
  const queryClient = useContext(QueryClientContext);
  const { data } = useQuery<Settings>(
    {
      queryKey: ["settings"],
      queryFn: async () => settingsApi.get(),
      enabled: Boolean(queryClient),
    },
    queryClient ?? FALLBACK_QUERY_CLIENT,
  );
  return showsQuotaPace(data?.quotaPaceDisplay);
}

/** 设置值 → 是否展示节奏 */
export function showsQuotaPace(
  mode: Settings["quotaPaceDisplay"] | null,
): boolean {
  return mode !== "off" && mode !== "tray";
}
