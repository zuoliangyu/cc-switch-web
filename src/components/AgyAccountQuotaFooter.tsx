import React from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  agyAuthStatusQuery,
  useAgyAccountQuota,
} from "@/lib/query/subscription";
import { SubscriptionQuotaView } from "@/components/SubscriptionQuotaFooter";

interface AgyAccountQuotaFooterProps {
  accountId: string;
  inline?: boolean;
  /** 是否为当前激活的供应商 */
  isCurrent?: boolean;
  autoQueryInterval?: number;
}

/**
 * 绑了授权中心账号的 Antigravity 官方卡：显示绑定那个号的额度，和授权中心那一行共用同一份查询。
 * 这个号不是 agy 现在登着的号时，显示切走前最后一次查到的（没有就不显示）；这时点刷新只会
 * 读回同一份旧结果，另外提示只能查 agy 当前登着的号（和授权中心那一行同一句）。
 */
const AgyAccountQuotaFooter: React.FC<AgyAccountQuotaFooterProps> = ({
  accountId,
  inline = false,
  isCurrent = false,
  autoQueryInterval = 5,
}) => {
  const { t } = useTranslation();
  // 和授权中心共用同一份账号状态缓存：default_account_id 就是 agy 现在登着的号
  const { data: authStatus } = useQuery(agyAuthStatusQuery);
  const notCurrent =
    authStatus != null && authStatus.default_account_id !== accountId;
  const {
    data: quota,
    isFetching: loading,
    refetch,
    manualIdle,
  } = useAgyAccountQuota(accountId, {
    enabled: true,
    autoQuery: isCurrent && autoQueryInterval > 0,
    autoQueryIntervalMinutes: autoQueryInterval,
  });

  return (
    <SubscriptionQuotaView
      quota={quota}
      loading={loading}
      refetch={() => {
        // 照常查、原样返回（后端返回切走前的结果），只是另外说明
        const result = refetch();
        if (notCurrent) {
          toast.info(
            t("authCenter.agy.quotaRefreshNotCurrent", {
              defaultValue:
                "agy 只能查当前登着的号的额度，这里显示的是切走前最后一次查到的。切到这个号后再刷新。",
            }),
          );
        }
        return result;
      }}
      idle={manualIdle}
      appIdForExpiredHint="agy"
      inline={inline}
    />
  );
};

export default AgyAccountQuotaFooter;
