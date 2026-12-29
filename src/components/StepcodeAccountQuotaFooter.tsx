import React from "react";
import { useTranslation } from "react-i18next";
import { useStepcodeAccountQuota } from "@/hooks/useStepcodeAccountQuota";
import { SubscriptionQuotaView } from "@/components/SubscriptionQuotaFooter";
import { useQuotaDisplay } from "@/components/quota/useQuotaDisplay";

interface StepcodeAccountQuotaFooterProps {
  accountId: string;
  inline?: boolean;
  isCurrent?: boolean;
}

/** Step Code 官方 Step Plan 卡的额度：查卡片绑定的那个号，和授权中心共用同一份查询。 */
const StepcodeAccountQuotaFooter: React.FC<StepcodeAccountQuotaFooterProps> = ({
  accountId,
  inline = false,
  isCurrent = false,
}) => {
  const { t } = useTranslation();
  const display = useQuotaDisplay();
  const {
    data: quota,
    isFetching: loading,
    refetch,
    manualIdle,
  } = useStepcodeAccountQuota(accountId, {
    enabled: true,
    autoQuery: isCurrent,
  });

  return (
    <SubscriptionQuotaView
      quota={quota}
      loading={loading}
      refetch={refetch}
      idle={manualIdle}
      inline={inline}
      display={display}
      emptyText={t("stepcode.official.noSubscription")}
    />
  );
};

export default StepcodeAccountQuotaFooter;
