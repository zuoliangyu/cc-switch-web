import type { QueryClient } from "@tanstack/react-query";
import {
  WORKBUDDY_LIVE_KEY,
  WORKBUDDY_STATUS_KEY,
} from "@/components/providers/workbuddyOfficial";
import { WORKBUDDY_QUOTA_KEY } from "@/components/providers/workbuddyQuota";

/** models.json 里已有的模型 id 及归属（按版本再加一段）。 */
export const WORKBUDDY_MODEL_OWNERS_KEY = ["workbuddy", "modelOwners"] as const;

/**
 * 换了 WorkBuddy 版本或数据目录：供应商的「已添加」、模型归属、接入状态、账号、额度和技能都换了
 * 来源。提示词页每次打开都重新读，不走这里的缓存。
 */
export const invalidateWorkBuddyCaches = async (
  queryClient: QueryClient,
): Promise<void> => {
  await Promise.all(
    [
      ["providers", "workbuddy"],
      WORKBUDDY_MODEL_OWNERS_KEY,
      ["config-status", "workbuddy"],
      WORKBUDDY_STATUS_KEY,
      WORKBUDDY_LIVE_KEY,
      WORKBUDDY_QUOTA_KEY,
      ["skills", "installed"],
    ].map((queryKey) => queryClient.invalidateQueries({ queryKey })),
  );
};
