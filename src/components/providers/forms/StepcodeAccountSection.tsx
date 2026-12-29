import React from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { StepcodeRegion } from "@/lib/api/stepcodeAccount";
import { Button } from "@/components/ui/button";
import { Notice } from "@/components/ui/notice";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  ManagedAccountRemoveDialog,
  type ManagedAccountRemoveTarget,
} from "./ManagedAccountRemoveDialog";
import { useManagedAuth } from "./hooks/useManagedAuth";
import { useManagedAccountUsers } from "./hooks/useManagedAccountUsers";
import {
  ManagedAccountsGroup,
  type GroupAccountRow,
} from "@/components/settings/auth/ManagedAccountsGroup";
import { signedInDate } from "@/components/settings/auth/accountDetails";
import { StepcodeAccountQuota } from "@/components/settings/auth/AccountQuota";
import { useQuotaPlansByKey } from "@/lib/query/accountPlans";
import { invalidateManagedAuthQuotaCaches } from "@/lib/query/subscription";
import {
  stepcodeRegion,
  useStepcodeAccountSwitch,
  useStepcodeLiveSession,
} from "@/lib/query/stepcode";

/** 登录前选站点：国内（stepfun.com）和海外（stepfun.ai）的账号不互通 */
export function StepcodeRegionSelect(props: {
  value: StepcodeRegion;
  onChange: (region: StepcodeRegion) => void;
  disabled?: boolean;
  align?: "start" | "center" | "end";
}) {
  const { t } = useTranslation();
  return (
    <Select
      value={props.value}
      onValueChange={(value) => props.onChange(value as StepcodeRegion)}
      disabled={props.disabled}
    >
      <SelectTrigger
        aria-label={t("authCenter.stepcode.regionLabel")}
        className="h-7 w-[156px] text-xs"
      >
        <SelectValue />
      </SelectTrigger>
      <SelectContent align={props.align}>
        <SelectItem value="step_plan">
          {t("authCenter.stepcode.regionCn")}
        </SelectItem>
        <SelectItem value="step_plan_oversea">
          {t("authCenter.stepcode.regionOversea")}
        </SelectItem>
      </SelectContent>
    </Select>
  );
}

/**
 * 授权中心的 Step Code 账号组。「在用」是服务端这台机器上 `~/.stepcode` 现在登着的号；
 * 切号和启用供应商列表里绑定了它的官方卡是同一个后端操作。删账号只删 CC Switch 的副本。
 */
export const StepcodeAccountSection: React.FC<{
  helpSide?: "top" | "bottom";
}> = ({ helpSide }) => {
  const { t, i18n } = useTranslation();
  const queryClient = useQueryClient();
  const [region, setRegion] = React.useState<StepcodeRegion>("step_plan");
  const invalidateRef = React.useRef<(accountId?: string) => void>(() => {});
  const auth = useManagedAuth("stepcode_oauth", undefined, {
    loginDomain: region,
    onLoginComplete: (account) => invalidateRef.current(account.id),
  });
  const { accounts, defaultAccountId } = auth;
  const { live, liveLogin, importCurrent, regionLabel, invalidate } =
    useStepcodeLiveSession(auth.isPolling, auth.refetchStatus);
  invalidateRef.current = (accountId) => {
    void invalidate();
    if (accountId) {
      void invalidateManagedAuthQuotaCaches(queryClient, "stepcode_oauth", {
        accountId,
      });
    }
  };
  const accountUsers = useManagedAccountUsers(
    "stepcode_oauth",
    defaultAccountId,
  );
  const { switchToAccount, switching } = useStepcodeAccountSwitch();
  const [removeTarget, setRemoveTarget] =
    React.useState<ManagedAccountRemoveTarget | null>(null);

  // 账号表变了或 Step Code 换了号，当前登录的状态也跟着变
  const accountKey = accounts.map((account) => account.id).join(",");
  React.useEffect(() => {
    void invalidate(true);
  }, [accountKey, defaultAccountId, invalidate]);

  const plans = useQuotaPlansByKey(
    accounts.map((account) => [
      account.id,
      ["stepcodeAccountQuota", account.id],
    ]),
    (data) => (data as { planName?: string | null }).planName,
  );

  const rows: GroupAccountRow[] = accounts.map((account) => {
    const date = signedInDate(account.authenticated_at, i18n.language);
    return {
      id: account.id,
      login: account.login,
      avatarUrl: account.avatar_url,
      details: [
        account.requires_reauth ? null : plans[account.id],
        regionLabel(account.github_domain || account.account_kind),
        account.requires_reauth
          ? t("authCenter.stepcode.expiredNote")
          : date && t("authCenter.signedInOn", { date }),
      ].filter(Boolean),
      isDefault: defaultAccountId === account.id,
      needsReauth: account.requires_reauth,
      users: accountUsers([account.id]),
      quota: (
        <StepcodeAccountQuota accountId={account.id} login={account.login} />
      ),
    };
  });

  const status = auth.isStatusError
    ? "error"
    : auth.isStatusSuccess
      ? "ready"
      : "loading";
  const notice =
    live?.status === "uncollected" ? (
      <Notice
        title={t("authCenter.stepcode.uncollected", { login: liveLogin })}
        actions={
          <Button
            type="button"
            variant="outline"
            size="compact"
            disabled={importCurrent.isPending}
            onClick={() => importCurrent.mutate()}
          >
            {t("authCenter.stepcode.importCurrent")}
          </Button>
        }
      />
    ) : live?.status === "platform" ? (
      <Notice title={t("authCenter.stepcode.platformSignIn")} />
    ) : live?.status === "invalid" ? (
      <Notice tone="warning" title={t("authCenter.stepcode.invalid")} />
    ) : undefined;

  return (
    <ManagedAccountsGroup
      slug="stepcode"
      name="Step Code"
      iconName="stepfun"
      help={t("authCenter.group.stepcodeHelp")}
      helpSide={helpSide}
      accounts={rows}
      status={status}
      statusErrorText={t("authCenter.stepcode.statusLoadFailed")}
      onRetryStatus={() => void auth.refetchStatus()}
      notice={notice}
      emptyText={t("authCenter.stepcode.empty")}
      onAdd={auth.addAccount}
      loginControl={
        <StepcodeRegionSelect
          value={region}
          onChange={setRegion}
          disabled={auth.isAddingAccount}
          align="end"
        />
      }
      defaultLabel={t("authCenter.stepcode.current")}
      setDefaultLabel={t("authCenter.switchAppTo", { app: "Step Code" })}
      onSetDefault={(accountId) =>
        switchToAccount(
          accountId,
          accounts.find((account) => account.id === accountId)?.login ??
            accountId,
        )
      }
      settingDefault={switching}
      canReauth
      // 重新登录要回到这个账号自己的站点，不看上面选的
      onReauth={(accountId) => {
        const account = accounts.find((item) => item.id === accountId);
        auth.reauthAccount(
          accountId,
          stepcodeRegion(account?.github_domain || account?.account_kind) ??
            region,
        );
      }}
      onRemove={(accountId, login) =>
        setRemoveTarget({ kind: "one", accountId, login })
      }
      removing={auth.isRemovingAccount}
      login={{
        starting: auth.isAddingAccount && !auth.isPolling,
        polling: auth.isPolling,
        pollingState: auth.pollingState,
        deviceCode: auth.deviceCode,
        error: auth.error,
        completedLogin: auth.lastCompletedLogin,
        onCancel: auth.cancelAuth,
        onRetry: auth.retryAuth,
      }}
    >
      <p className="m-0 border-t border-border py-2.5 pe-3 ps-4 text-xs text-muted-foreground">
        {t("authCenter.stepcode.localOnly")}
      </p>
      <ManagedAccountRemoveDialog
        target={removeTarget}
        serviceName="Step Code"
        users={
          removeTarget?.kind === "one"
            ? accountUsers([removeTarget.accountId])
            : []
        }
        othersRemain={accounts.length > 1}
        note={t("authCenter.stepcode.removeNote")}
        pending={auth.isRemovingAccount}
        onConfirm={() => {
          if (removeTarget?.kind === "one")
            auth.removeAccount(removeTarget.accountId);
          setRemoveTarget(null);
        }}
        onCancel={() => setRemoveTarget(null)}
      />
    </ManagedAccountsGroup>
  );
};
