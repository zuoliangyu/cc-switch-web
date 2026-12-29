import { useCallback, useMemo } from "react";
import {
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { authApi } from "@/lib/api";
import {
  stepcodeAccountApi,
  type StepcodeRegion,
} from "@/lib/api/stepcodeAccount";
import { managedAuthStatusQueryKey } from "@/lib/query/managedAuth";
import { piStateKey } from "@/lib/query/pi";
import { invalidateManagedAuthQuotaCaches } from "@/lib/query/subscription";
import type { Provider } from "@/types";
import type { StepcodeAccountsState } from "@/components/providers/presentation";
import { extractErrorMessage } from "@/utils/errorUtils";

const STATUS_KEY = managedAuthStatusQueryKey("stepcode_oauth");
const LIVE_KEY = ["stepcodeAccountLive"] as const;
const STATE_KEY = piStateKey("stepcode");

const errText = (error: unknown) => extractErrorMessage(error) || String(error);
const invalidateKeys = (
  queryClient: QueryClient,
  keys: readonly (readonly string[])[],
) =>
  Promise.all(
    keys.map((queryKey) => queryClient.invalidateQueries({ queryKey })),
  );

/** 站点：后端给的是登录配置名（`step_plan` / `step_plan_oversea`）或域名，两种都认 */
export function stepcodeRegion(value?: string | null): StepcodeRegion | null {
  const text = value?.trim().toLowerCase() ?? "";
  if (text.includes("oversea") || text.includes("stepfun.ai")) {
    return "step_plan_oversea";
  }
  return text === "step_plan" || text.includes("stepfun.com")
    ? "step_plan"
    : null;
}

export function useStepcodeRegionLabel() {
  const { t } = useTranslation();
  return useCallback(
    (value?: string | null) => {
      const region = stepcodeRegion(value);
      if (region === "step_plan") return t("authCenter.stepcode.regionCn");
      if (region === "step_plan_oversea") {
        return t("authCenter.stepcode.regionOversea");
      }
      return value || null;
    },
    [t],
  );
}

/** 授权中心：Step Code 现在登着谁、收录当前账号 */
export function useStepcodeLiveSession(
  isPolling: boolean,
  refetchStatus: () => Promise<unknown>,
) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const regionLabel = useStepcodeRegionLabel();
  const invalidate = useCallback(
    (liveOnly = false) =>
      invalidateKeys(
        queryClient,
        liveOnly ? [LIVE_KEY] : [LIVE_KEY, STATE_KEY],
      ),
    [queryClient],
  );
  const { data: live } = useQuery({
    queryKey: LIVE_KEY,
    queryFn: stepcodeAccountApi.live,
    refetchInterval: isPolling ? false : 15_000,
  });
  const importCurrent = useMutation({
    mutationFn: stepcodeAccountApi.importCurrent,
    onSuccess: async (account) => {
      toast.success(
        t("authCenter.stepcode.imported", { login: account.login }),
      );
      await refetchStatus();
      await invalidate();
      await invalidateManagedAuthQuotaCaches(queryClient, "stepcode_oauth", {
        accountId: account.id,
      });
      await queryClient.invalidateQueries({
        queryKey: ["providers", "stepcode"],
        refetchType: "all",
      });
    },
    onError: (error) => toast.error(errText(error)),
  });
  const liveLogin =
    [live?.login, regionLabel(live?.profile)].filter(Boolean).join(" · ") ||
    t("common.unknown");
  return { live, liveLogin, importCurrent, regionLabel, invalidate };
}

function useStepcodeSwitch<T>(
  mutationFn: (arg: T) => Promise<unknown>,
  getName: (arg: T) => string,
) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn,
    onSuccess: (_result, arg) => {
      toast.success(t("stepcode.official.switched", { name: getName(arg) }), {
        closeButton: true,
      });
    },
    onError: (error) => {
      toast.error(
        t("stepcode.official.switchFailed", { error: errText(error) }),
        { closeButton: true },
      );
    },
    onSettled: () =>
      invalidateKeys(queryClient, [STATUS_KEY, LIVE_KEY, STATE_KEY]),
  });
}

/** 授权中心账号「⋯」里的切号：和官方卡的「启用」落到同一个后端操作 */
export function useStepcodeAccountSwitch() {
  const { mutate, isPending } = useStepcodeSwitch(
    ({ accountId }: { accountId: string; login: string }) =>
      authApi.authSetDefaultAccount("stepcode_oauth", accountId),
    ({ login }) => login,
  );
  const switchToAccount = useCallback(
    (accountId: string, login: string) => mutate({ accountId, login }),
    [mutate],
  );
  return { switchToAccount, switching: isPending };
}

/**
 * 供应商列表里 Step Plan 官方卡要的东西：授权中心收录的账号、Step Code 现在登着的号
 * （和授权中心共用同一份查询，15 秒刷新一次），以及卡片上的「启用 / 设为默认」。
 */
export function useStepcodeOfficialCards(enabled: boolean): {
  state: StepcodeAccountsState;
  switchAccount: (provider: Provider) => void;
} {
  const { data, isSuccess, isError } = useQuery({
    queryKey: STATUS_KEY,
    queryFn: () => authApi.authGetStatus("stepcode_oauth"),
    enabled,
    staleTime: 30_000,
    refetchInterval: enabled ? 15_000 : false,
  });
  const { mutate, isPending, variables } = useStepcodeSwitch(
    (provider: Provider) => stepcodeAccountApi.switchProvider(provider.id),
    (provider) => provider.name,
  );
  const state = useMemo<StepcodeAccountsState>(
    () => ({
      status: isSuccess ? "ready" : isError ? "error" : "loading",
      currentAccountId: data?.default_account_id ?? null,
      accounts: (data?.accounts ?? []).map((account) => ({
        id: account.id,
        requiresReauth: account.requires_reauth,
      })),
      switchingId: isPending ? variables?.id : null,
    }),
    [isSuccess, isError, data, isPending, variables],
  );
  const switchAccount = useCallback(
    (provider: Provider) => mutate(provider),
    [mutate],
  );
  return { state, switchAccount };
}
