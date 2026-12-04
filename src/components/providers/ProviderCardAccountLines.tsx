import type { ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { AlertTriangle } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { Provider } from "@/types";
import {
  managedAuthStatusQuery,
  xaiAuthStatusQuery,
} from "@/lib/query/managedAuth";
import { agyAuthStatusQuery } from "@/lib/query/subscription";
import CodebuddyAccountQuotaFooter from "@/components/CodebuddyAccountQuotaFooter";
import { codebuddyRegion } from "@/components/providers/forms/CodebuddyLogin";
import type { CardChip } from "./presentation";

/*
 * 供应商卡片上各应用的托管账号行（上游 f29d0804）：每个应用的账号查询只在对应卡片上挂载，
 * 别的应用的卡不订阅这些缓存——禁用的 React Query observer 仍会返回同键的旧缓存，放在
 * ProviderCard 里统一查会让授权中心里的号漏到无关的卡上。配色沿用 Web 主题。
 */

/** 警告色（需要重新登录、账号不可用） */
const WARNING_TEXT = "text-amber-600 dark:text-amber-400";

function useResolvedAgyAccount(boundAccountId: string | null) {
  // 与表单、打开终端共用 agyAuthStatusQuery（窗口重新聚焦时重读 agy 当前登录）
  const { data } = useQuery(agyAuthStatusQuery);
  const activeAccountId = data?.default_account_id;
  const targetAccountId = boundAccountId ?? activeAccountId;
  const account = targetAccountId
    ? data?.accounts.find((item) => item.id === targetAccountId)
    : undefined;
  return { account, activeAccountId };
}

/** Antigravity 官方卡标题旁的「agy 在用」徽标，仅在支持切号的 Antigravity 官方卡上挂载。 */
export function AgyInUseChip({
  boundAccountId,
  renderChip,
}: {
  boundAccountId: string | null;
  renderChip: (chip: CardChip) => ReactNode;
}) {
  const { t } = useTranslation();
  const { account, activeAccountId } = useResolvedAgyAccount(boundAccountId);

  if (!account || account.id !== activeAccountId) {
    return null;
  }

  return renderChip({
    key: "agy-login",
    label: t("authCenter.inUseBy", { app: "agy" }),
    tone: "success",
  });
}

/**
 * Antigravity 官方卡副标题：它用的号（绑定的号，没绑就是 agy 当前登录的号）+ 当前模型 + 套餐；
 * 没查到账号且没有模型时回落默认副标题。
 */
export function AgyOfficialSubtitle({
  boundAccountId,
  agyModel,
  planSuffix,
  fallback,
}: {
  boundAccountId: string | null;
  agyModel: string | null;
  planSuffix: ReactNode;
  fallback: ReactNode;
}) {
  const { account } = useResolvedAgyAccount(boundAccountId);

  if (!account && !agyModel) {
    return fallback;
  }

  return (
    <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
      {account && (
        <span className="min-w-0 truncate" title={account.login}>
          {account.login}
        </span>
      )}
      {account && agyModel && <span aria-hidden="true">·</span>}
      {agyModel && (
        <span className="min-w-0 truncate" title={agyModel}>
          {agyModel}
        </span>
      )}
      {planSuffix}
    </div>
  );
}

/** CodeBuddy 官方登录卡副标题：绑定账号 + 国内 / 国际版站点；没绑、已删除或报错时给「选择账号」。 */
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
  const { data, isSuccess, isError } = useQuery(
    managedAuthStatusQuery("codebuddy_oauth"),
  );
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
    <div className="mt-0.5 flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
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
            <span
              className={`inline-flex shrink-0 items-center gap-1 ${WARNING_TEXT}`}
            >
              <AlertTriangle className="h-3.5 w-3.5" />
              {t("authCenter.needsReauth", {
                defaultValue: "需要重新登录",
              })}
            </span>
          )}
        </>
      ) : isError ? (
        <span
          className={`inline-flex min-w-0 items-center gap-1 ${WARNING_TEXT}`}
        >
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
          <span className="truncate">
            {t("authCenter.codebuddy.statusLoadFailed", {
              defaultValue: "无法读取 CodeBuddy 账号，请重试。",
            })}
          </span>
        </span>
      ) : isSuccess || !accountId ? (
        <>
          <span
            className={`inline-flex min-w-0 items-center gap-1 ${WARNING_TEXT}`}
          >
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
            className="shrink-0 font-medium text-primary hover:underline"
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
  const { data } = useQuery(managedAuthStatusQuery("codebuddy_oauth"));
  const account = accountId
    ? data?.accounts.find((item) => item.id === accountId)
    : undefined;

  if (!account || account.requires_reauth) {
    return null;
  }

  return <CodebuddyAccountQuotaFooter accountId={account.id} />;
}

/**
 * Codex OAuth 卡（Codex 官方卡绑了托管账号、别的应用里的 Codex 反代卡）副标题：绑了就写绑定的号，
 * 没绑回落授权中心的默认账号（上游 2abcaa6e 及之前的身份行）。
 */
export function CodexOauthAccountLine({
  provider,
  accountId,
  manualNote,
  planSuffix,
  onEdit,
}: {
  provider: Provider;
  accountId?: string;
  manualNote?: string;
  planSuffix: ReactNode;
  onEdit: (provider: Provider) => void;
}) {
  const { t } = useTranslation();
  const { data, isSuccess, isError } = useQuery(
    managedAuthStatusQuery("codex_oauth"),
  );
  const account = data?.accounts.find(
    (item) => item.id === (accountId ?? data?.default_account_id),
  );
  const providerNameIncludesAccountLogin = Boolean(
    account?.login &&
    (provider.name.trim() === account.login ||
      provider.name.trim() === `OpenAI Official (${account.login})`),
  );

  return (
    <div className="mt-0.5 flex min-w-0 items-center text-xs text-muted-foreground">
      {account ? (
        <>
          <span
            className="min-w-0 truncate"
            title={manualNote ?? account.login}
          >
            {manualNote ??
              (providerNameIncludesAccountLogin
                ? t("codex.openAiAccount", {
                    defaultValue: "OpenAI 账号",
                  })
                : account.login)}
          </span>
          {planSuffix}
          {account.reauth_required && (
            <span
              className={`ms-2 inline-flex shrink-0 items-center gap-1 ${WARNING_TEXT}`}
            >
              <AlertTriangle className="h-3.5 w-3.5" />
              {t("codexOauth.reauthBadge", "需要重新登录")}
            </span>
          )}
        </>
      ) : isError ? (
        <span
          className={`inline-flex min-w-0 items-center gap-1 ${WARNING_TEXT}`}
        >
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
          <span className="truncate">
            {t("codex.accountStatusUnavailable", {
              defaultValue: "无法读取账号信息",
            })}
          </span>
        </span>
      ) : isSuccess ? (
        <>
          <span
            className={`inline-flex min-w-0 items-center gap-1 ${WARNING_TEXT}`}
          >
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">
              {t("codex.boundAccountUnavailable", {
                defaultValue: "绑定的账号不可用",
              })}
            </span>
          </span>
          <button
            type="button"
            className="ms-2 shrink-0 font-medium text-primary hover:underline"
            onClick={() => onEdit(provider)}
          >
            {t("codex.chooseAccount", {
              defaultValue: "选择账号",
            })}
          </button>
        </>
      ) : (
        <span className="min-w-0 truncate">
          {t("codex.accountLoading", {
            defaultValue: "正在加载账号…",
          })}
        </span>
      )}
    </div>
  );
}

/**
 * Copilot 反代卡副标题（官网地址的位置）：绑定的 GitHub 账号，没绑回落授权中心的默认账号；
 * 绑了但读不到写「状态不可用」，没绑且读不到时回落 `fallback`。
 */
export function CopilotAccountSubtitle({
  providerName,
  accountId,
  manualNote,
  planSuffix,
  fallback,
}: {
  providerName: string;
  accountId?: string;
  manualNote?: string;
  planSuffix: ReactNode;
  fallback: ReactNode;
}) {
  const { t } = useTranslation();
  const { data, isSuccess } = useQuery(
    managedAuthStatusQuery("github_copilot"),
  );
  const account = data?.accounts.find(
    (item) => item.id === (accountId ?? data?.default_account_id),
  );
  const providerNameIncludesLogin = Boolean(
    account?.login && providerName.includes(account.login),
  );

  if (account) {
    return (
      <div className="mt-0.5 flex min-w-0 items-center text-xs text-muted-foreground">
        <span className="min-w-0 truncate" title={manualNote ?? account.login}>
          {manualNote ??
            (providerNameIncludesLogin
              ? t("copilot.githubAccount", {
                  defaultValue: "GitHub 账号",
                })
              : account.login)}
        </span>
        {planSuffix}
      </div>
    );
  }

  if (accountId && isSuccess) {
    return (
      <div
        className={`mt-0.5 flex min-w-0 items-center gap-1 text-xs ${WARNING_TEXT}`}
      >
        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
        <span className="min-w-0 truncate">
          {t("copilot.statusUnavailable", {
            defaultValue: "状态不可用",
          })}
        </span>
      </div>
    );
  }

  return fallback;
}

/** xAI OAuth（SuperGrok 反代）卡副标题，挂载期间每 15 秒同步账号失效 / 默认号切换。 */
export function XaiAccountSubtitle({
  providerName,
  accountId,
  manualNote,
  planSuffix,
  fallback,
}: {
  providerName: string;
  accountId?: string;
  manualNote?: string;
  planSuffix: ReactNode;
  fallback: ReactNode;
}) {
  const { t } = useTranslation();
  const { data, isSuccess } = useQuery(xaiAuthStatusQuery);
  const account = data?.accounts.find(
    (item) => item.id === (accountId ?? data?.default_account_id),
  );
  const providerNameIncludesLogin = Boolean(
    account?.login && providerName.includes(account.login),
  );

  if (account) {
    return (
      <div className="mt-0.5 flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
        <span className="min-w-0 truncate" title={manualNote ?? account.login}>
          {manualNote ??
            (providerNameIncludesLogin
              ? t("xaiOauth.account", { defaultValue: "xAI 账号" })
              : account.login)}
        </span>
        {planSuffix}
        {account.requires_reauth && (
          <span
            className={`inline-flex shrink-0 items-center gap-1 ${WARNING_TEXT}`}
          >
            <AlertTriangle className="h-3.5 w-3.5" />
            {t("xaiOauth.reauthRequired", {
              defaultValue: "需要重新登录",
            })}
          </span>
        )}
      </div>
    );
  }

  if (accountId && isSuccess) {
    return (
      <div
        className={`mt-0.5 flex min-w-0 items-center gap-1 text-xs ${WARNING_TEXT}`}
      >
        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
        <span className="min-w-0 truncate">
          {t("copilot.statusUnavailable", {
            defaultValue: "状态不可用",
          })}
        </span>
      </div>
    );
  }

  return fallback;
}
