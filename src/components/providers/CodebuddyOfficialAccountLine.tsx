import { useQuery } from "@tanstack/react-query";
import { AlertTriangle } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { Provider } from "@/types";
import { authApi } from "@/lib/api";
import type { ManagedAuthStatus } from "@/lib/api";
import CodebuddyAccountQuotaFooter from "@/components/CodebuddyAccountQuotaFooter";
import { codebuddyRegion } from "@/components/providers/forms/CodebuddyLogin";

/**
 * 与 useManagedAuth("codebuddy_oauth") 共用同一份缓存（上游 `managedAuthStatusQuery`，
 * Web 没有那个工厂函数，键与查询函数照 useManagedAuth 写）。
 */
function useCodebuddyAuthStatus() {
  return useQuery<ManagedAuthStatus>({
    queryKey: ["managed-auth-status", "codebuddy_oauth"],
    queryFn: () => authApi.authGetStatus("codebuddy_oauth"),
    staleTime: 30000,
  });
}

/**
 * CodeBuddy 官方登录卡的第二行：绑定的账号与站点（国内版 / 国际版）；没绑、已删除时提示并给
 * 「选择账号」。上游放在 ProviderCardAccountLines.tsx，Web 没有那个文件，单独成文件。
 */
export function CodebuddyOfficialAccountLine({
  provider,
  accountId,
  manualNote,
  onEdit,
}: {
  provider: Provider;
  accountId: string | null;
  manualNote?: string;
  onEdit: (provider: Provider) => void;
}) {
  const { t } = useTranslation();
  const { data, isSuccess, isError } = useCodebuddyAuthStatus();
  const account = accountId
    ? data?.accounts.find((item) => item.id === accountId)
    : undefined;
  const regionLabel = (() => {
    const region = codebuddyRegion(account?.github_domain);
    if (region === "mainland")
      return t("authCenter.codebuddy.mainland", { defaultValue: "国内版" });
    if (region === "global")
      return t("authCenter.codebuddy.global", { defaultValue: "国际版" });
    return account?.github_domain || null;
  })();

  return (
    <div className="mt-0.5 flex min-w-0 items-center gap-2 text-caption text-fg-2">
      {account ? (
        <>
          <span
            className="min-w-0 truncate"
            title={manualNote ?? account.login}
          >
            {manualNote ??
              [account.login, regionLabel].filter(Boolean).join(" · ")}
          </span>
          {account.requires_reauth && (
            <span className="inline-flex shrink-0 items-center gap-1 text-warning-text">
              <AlertTriangle className="h-3.5 w-3.5" />
              {t("authCenter.needsReauth", {
                defaultValue: "需要重新登录",
              })}
            </span>
          )}
        </>
      ) : isError ? (
        <span className="inline-flex min-w-0 items-center gap-1 text-warning-text">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
          <span className="truncate">
            {t("authCenter.codebuddy.statusLoadFailed", {
              defaultValue: "无法读取 CodeBuddy 账号，请重试。",
            })}
          </span>
        </span>
      ) : isSuccess || !accountId ? (
        <>
          <span className="inline-flex min-w-0 items-center gap-1 text-warning-text">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">
              {accountId
                ? t("codebuddy.official.accountDeleted", {
                    defaultValue: "账号已删除，请重新选择",
                  })
                : t("codebuddy.official.unbound", {
                    defaultValue: "还没有选择账号，请编辑卡片选择一个",
                  })}
            </span>
          </span>
          <button
            type="button"
            className="shrink-0 text-body font-medium text-action-text hover:underline"
            onClick={() => onEdit(provider)}
          >
            {t("codex.chooseAccount", {
              defaultValue: "选择账号",
            })}
          </button>
        </>
      ) : (
        <span className="min-w-0 truncate">
          {t("codebuddy.official.statusLoading", {
            defaultValue: "正在读取账号…",
          })}
        </span>
      )}
    </div>
  );
}

/** CodeBuddy 官方登录卡右侧额度列，与副标题共用同一份 React Query 缓存。 */
export function CodebuddyOfficialQuota({
  accountId,
}: {
  accountId: string | null;
}) {
  const { data } = useCodebuddyAuthStatus();
  const account = accountId
    ? data?.accounts.find((item) => item.id === accountId)
    : undefined;

  if (!account || account.requires_reauth) {
    return null;
  }

  return <CodebuddyAccountQuotaFooter accountId={account.id} />;
}
