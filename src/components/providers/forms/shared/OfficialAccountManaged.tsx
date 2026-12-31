import { useEffect, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { AlertTriangle } from "lucide-react";
import type { UseFormReturn } from "react-hook-form";
import {
  authApi,
  type AppId,
  type AuthCenterTarget,
  type ManagedAuthProvider,
} from "@/lib/api";
import { managedAuthStatusQuery } from "@/lib/query/managedAuth";
import type { ProviderFormData } from "@/lib/schemas/provider";
import { Button } from "@/components/ui/button";
import { Form } from "@/components/ui/form";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { usePresetStep } from "../presetStep";
import { managedAccountName } from "@/lib/managedAccountName";

const WARNING_TEXT = "text-amber-600 dark:text-amber-400";

/**
 * Claude 配置目录在 WSL 里时授权中心不能登录 Claude 账号：官方预设不能跳过去，只能在表单里存
 * 一张跟随 Claude Code 当前登录的官方卡。返回 `undefined` 表示状态还没读到。
 */
export function useClaudeOfficialAddBlockedByWsl(
  appId: AppId | undefined,
): boolean | undefined {
  const isClaude = appId === "claude";
  // 与 ClaudeOfficialSection 共用同一份缓存
  const { data } = useQuery({
    queryKey: ["claude-login-switch"],
    queryFn: () => authApi.getClaudeLoginSwitch(),
    staleTime: 30000,
    enabled: isClaude,
  });
  if (!isClaude) return false;
  return data && data.active === false && data.blocked === "wsl";
}

/** 新增官方账号时是不是该显示「前往授权中心」；显示时通知外壳收起底栏的「添加」。 */
export function useOfficialAccountAddStep(
  isOfficialAccountAdd: boolean,
  onAccountLoginChange?: (active: boolean) => void,
) {
  const presetStep = usePresetStep();
  const showOfficialAccountAdd =
    isOfficialAccountAdd && (!presetStep || presetStep.step === "form");
  useEffect(() => {
    onAccountLoginChange?.(showOfficialAccountAdd);
    return () => onAccountLoginChange?.(false);
  }, [showOfficialAccountAdd, onAccountLoginChange]);
  return { showOfficialAccountAdd };
}

interface OfficialAccountAddFormProps {
  form: UseFormReturn<ProviderFormData>;
  presetSelector: ReactNode;
  showPanel: boolean;
  authProvider: AuthCenterTarget;
  onManageAuthAccounts?: (target: AuthCenterTarget) => void;
  /** 没有授权中心入口（单独渲染表单）时就地登录 */
  fallback?: ReactNode;
}

/** 新增官方账号：保留顶部的预设选择器，下面只有前往授权中心的入口。 */
export function OfficialAccountAddForm({
  form,
  presetSelector,
  showPanel,
  authProvider,
  onManageAuthAccounts,
  fallback,
}: OfficialAccountAddFormProps) {
  const { t } = useTranslation();
  return (
    <Form {...form}>
      <form
        id="provider-form"
        className="space-y-6"
        onSubmit={(event) => event.preventDefault()}
      >
        {presetSelector}
        {showPanel && (
          <div className="space-y-3">
            <p className="text-sm text-muted-foreground">
              {t("provider.form.officialManaged.addDescription", {
                defaultValue:
                  "官方账号在授权中心统一配置和管理。新增账号后会自动在供应商页面显示为独立卡片，方便随时切换。",
              })}
            </p>
            {onManageAuthAccounts ? (
              <Button
                type="button"
                variant="outline"
                onClick={() => onManageAuthAccounts(authProvider)}
              >
                {t("provider.form.officialManaged.manageAccounts", {
                  defaultValue: "前往授权中心管理账号",
                })}
              </Button>
            ) : (
              fallback
            )}
          </div>
        )}
      </form>
    </Form>
  );
}

interface OfficialAccountManagedInfoProps {
  authProvider: ManagedAuthProvider;
  accountId: string | null;
  onManageAuthAccounts?: (target: AuthCenterTarget) => void;
  /** 编辑升级前留下的、没绑账号的官方卡时传入：可以选一次账号，保存后不能再改。 */
  onBind?: (accountId: string) => void;
}

/** 编辑官方卡时说明它属于哪个账号。卡里不能换号，账号的增删在授权中心。 */
export function OfficialAccountManagedInfo({
  authProvider,
  accountId,
  onManageAuthAccounts,
  onBind,
}: OfficialAccountManagedInfoProps) {
  const { t } = useTranslation();
  const boundId = accountId?.trim() || null;
  const enabled = Boolean(boundId || onBind);
  const { data, isSuccess } = useQuery({
    ...managedAuthStatusQuery(authProvider),
    enabled,
  });
  // 停用的查询仍会给出旧缓存，不用它
  const accounts = enabled ? (data?.accounts ?? []) : [];
  const account = boundId
    ? accounts.find((item) => item.id === boundId)
    : undefined;
  const isMissing = Boolean(boundId && isSuccess && !account);
  const bindLabel = t("provider.form.officialManaged.bindOnce", {
    defaultValue: "绑定到授权中心账号",
  });

  return (
    <div className="space-y-2.5">
      <Label className="text-sm font-medium text-foreground">
        {t("provider.form.officialManaged.accountLabel", {
          defaultValue: "官方账号",
        })}
      </Label>
      <div className="space-y-2 rounded-lg border border-border bg-muted/40 px-3.5 py-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2 text-sm font-medium">
            {!boundId ? (
              <span>
                {t("provider.form.officialManaged.unboundAccount", {
                  defaultValue: "未绑定官方账号",
                })}
              </span>
            ) : isMissing ? (
              <span
                className={`inline-flex min-w-0 items-center gap-1.5 ${WARNING_TEXT}`}
              >
                <AlertTriangle className="h-4 w-4 shrink-0" />
                <span className="truncate">
                  {t("provider.form.managedAccount.missing", {
                    defaultValue: "不在这台电脑上的账号",
                  })}
                </span>
              </span>
            ) : (
              <>
                <span
                  className="min-w-0 truncate"
                  title={account ? managedAccountName(account) : boundId}
                >
                  {account ? managedAccountName(account) : boundId}
                </span>
                {account?.requires_reauth && (
                  <span
                    className={`inline-flex shrink-0 items-center gap-1 text-xs font-normal ${WARNING_TEXT}`}
                  >
                    <AlertTriangle className="h-3.5 w-3.5" />
                    {t("provider.form.managedAccount.reauthBadge", {
                      defaultValue: "需要重新登录",
                    })}
                  </span>
                )}
              </>
            )}
          </div>
          {onManageAuthAccounts && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => onManageAuthAccounts(authProvider)}
            >
              {t("provider.form.officialManaged.openAuthCenter", {
                defaultValue: "前往授权中心",
              })}
            </Button>
          )}
        </div>
        {onBind && (
          <Select
            value={boundId ?? ""}
            onValueChange={(next) => {
              // Radix Select 在表单里可能回报空串，忽略
              if (next) onBind(next);
            }}
          >
            <SelectTrigger aria-label={bindLabel}>
              <SelectValue placeholder={bindLabel} />
            </SelectTrigger>
            <SelectContent>
              {accounts.map((item) => (
                <SelectItem
                  key={item.id}
                  value={item.id}
                  disabled={item.requires_reauth}
                >
                  {managedAccountName(item)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
        <p className="text-xs text-muted-foreground">
          {onBind
            ? t("provider.form.officialManaged.bindOnceHelp", {
                defaultValue:
                  "这张卡来自升级前，还没绑定账号。只能绑定一次，保存后不能再改。",
              })
            : boundId
              ? t("provider.form.officialManaged.editBoundHelp", {
                  defaultValue:
                    "这张卡固定用此账号，换号请切换到对应账号的卡。",
                })
              : t("provider.form.officialManaged.editUnboundHelp", {
                  defaultValue: "每个官方账号各有一张卡，不能在卡里换号。",
                })}
        </p>
      </div>
    </div>
  );
}
