import { invoke } from "@/lib/runtime/client/core";
import type { ManagedAuthAccount } from "./auth";
import type { SubscriptionQuota } from "@/types/subscription";

/** Step Plan 的站点：国内（stepfun.com）/ 海外（stepfun.ai），两边账号不互通 */
export type StepcodeRegion = "step_plan" | "step_plan_oversea";

/** Step Code 现在的登录状态，只有显示字段。Web 看的是服务端这台机器上的 `~/.stepcode`。 */
export interface StepcodeLiveSummary {
  status: "missing" | "collected" | "uncollected" | "platform" | "invalid";
  accountId?: string | null;
  login?: string | null;
  profile?: string | null;
}

export const stepcodeAccountApi = {
  live: () => invoke<StepcodeLiveSummary>("stepcode_account_live"),

  /** 收录 Step Code 当前登录的账号（已收录就更新副本） */
  importCurrent: () =>
    invoke<ManagedAuthAccount>("stepcode_account_import_current"),

  /** 官方卡的「启用 / 设为默认」：切到卡片绑定的账号，返回账号 ID */
  switchProvider: (providerId: string) =>
    invoke<string>("stepcode_account_switch_provider", { providerId }),

  quota: (accountId: string, force = false) =>
    invoke<SubscriptionQuota>("stepcode_account_quota", { accountId, force }),
};
