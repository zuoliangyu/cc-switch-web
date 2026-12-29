import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { AlertTriangle } from "lucide-react";
import { authApi } from "@/lib/api";
import type { Provider } from "@/types";
import { workbuddyAppName } from "@/config/workbuddy";
import { WORKBUDDY_ACCOUNT_AUTH_PROVIDER } from "@/config/workbuddyOfficialMeta";
import { workbuddyPlanLabel } from "@/components/settings/auth/workbuddyPlan";
import { useWorkBuddyEdition } from "@/hooks/useWorkBuddyEdition";
import {
  boundWorkBuddyAccountId,
  workbuddyAccountIdEdition,
  workbuddyStatusKey,
} from "./workbuddyOfficial";
import { useWorkBuddyAccountQuota } from "./workbuddyQuota";

interface WorkBuddyOfficialAccountLineProps {
  provider: Provider;
}

/**
 * WorkBuddy 官方登录卡的第二行：绑定账号的昵称和套餐（查到过额度时用后端给的套餐名，否则用
 * 明文画像里的版型）；账号属于另一个版本、被移除或未绑定时只作提示，不在卡片里切号。
 */
export function WorkBuddyOfficialAccountLine({
  provider,
}: WorkBuddyOfficialAccountLineProps) {
  const { t } = useTranslation();
  const edition = useWorkBuddyEdition();
  const bound = boundWorkBuddyAccountId(provider);
  const boundEdition = bound ? workbuddyAccountIdEdition(bound) : null;
  const otherEdition =
    boundEdition && edition && boundEdition !== edition ? boundEdition : null;
  const queryEnabled = Boolean(edition) && !otherEdition;
  const {
    data: statusData,
    isSuccess,
    isError,
  } = useQuery({
    queryKey: workbuddyStatusKey(edition),
    queryFn: () => authApi.authGetStatus(WORKBUDDY_ACCOUNT_AUTH_PROVIDER),
    enabled: queryEnabled,
    staleTime: 30_000,
  });
  const account =
    bound && queryEnabled
      ? statusData?.accounts.find((item) => item.id === bound)
      : undefined;
  const note = provider.notes?.trim();
  // 和右侧额度列共用一份查询，不会多查
  const { data: quota } = useWorkBuddyAccountQuota(account ? bound : null);
  const planName = quota?.snapshot?.planName?.trim();

  if (otherEdition) {
    const hint = t("workbuddy.official.otherEditionHint", {
      app: workbuddyAppName(otherEdition),
    });
    return (
      <div className="mt-0.5 flex min-w-0 items-center gap-1 text-xs text-amber-600 dark:text-amber-400">
        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
        <span className="truncate" title={hint}>
          {hint}
        </span>
      </div>
    );
  }
  if (account) {
    const plan =
      planName ||
      (account.account_kind
        ? workbuddyPlanLabel(t, account.account_kind)
        : undefined);
    const parts = [account.login, ...(plan ? [plan] : [])].join(" · ");
    return (
      <div className="mt-0.5 flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
        <span className="min-w-0 truncate" title={note ?? parts}>
          {note ?? parts}
        </span>
        {account.requires_reauth && (
          <span className="inline-flex shrink-0 items-center gap-1 text-amber-600 dark:text-amber-400">
            <AlertTriangle className="h-3.5 w-3.5" />
            {t("authCenter.needsReauth")}
          </span>
        )}
      </div>
    );
  }
  if (queryEnabled && isError) {
    return (
      <div className="mt-0.5 flex min-w-0 items-center gap-1 text-xs text-amber-600 dark:text-amber-400">
        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
        <span className="truncate">{t("codex.accountStatusUnavailable")}</span>
      </div>
    );
  }
  if ((!queryEnabled || !isSuccess) && bound) {
    return (
      <div className="mt-0.5 min-w-0 truncate text-xs text-muted-foreground">
        {t("codex.accountLoading")}
      </div>
    );
  }
  return (
    <div className="mt-0.5 flex min-w-0 items-center gap-2 text-xs">
      <span className="inline-flex min-w-0 items-center gap-1 text-amber-600 dark:text-amber-400">
        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
        <span className="truncate">
          {bound
            ? t("workbuddy.official.accountRemoved")
            : t("workbuddy.official.unboundManaged")}
        </span>
      </span>
    </div>
  );
}
