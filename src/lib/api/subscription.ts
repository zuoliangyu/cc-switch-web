import { invoke } from "@/lib/runtime/client/core";
import type {
  AgyAccountQuota,
  ClaudeAccountPlan,
  ClaudeAccountQuota,
  SubscriptionQuota,
} from "@/types/subscription";

export const subscriptionApi = {
  /** `force` / `maxAgeSecs` 只对 Antigravity 有意义：跳过、或限定后端复用上次结果的窗口。 */
  getQuota(
    tool: string,
    options?: { force?: boolean; maxAgeSecs?: number },
  ): Promise<SubscriptionQuota> {
    return invoke("get_subscription_quota", { tool, ...options });
  },
  getCodexOauthQuota(accountId: string | null): Promise<SubscriptionQuota> {
    return invoke("get_codex_oauth_quota", { accountId });
  },
  getXaiOauthQuota(accountId: string | null): Promise<SubscriptionQuota> {
    return invoke("get_xai_oauth_quota", { accountId });
  },
  /** 绑了账号的 Claude 官方卡：按那个账号自己的登录查，带上它的套餐 */
  getClaudeAccountQuota(accountId: string): Promise<ClaudeAccountQuota> {
    return invoke("get_claude_account_quota", { accountId });
  },
  /** Claude Code 默认登录的套餐（没绑账号的官方卡显示） */
  getClaudeDefaultPlan(): Promise<ClaudeAccountPlan | null> {
    return invoke("get_claude_default_plan");
  },
  /**
   * Antigravity 某个账号的剩余额度：agy 正登着这个号时问 agy 的 `/usage`，
   * 别的号返回切走前最后一次查到的。`force` 为 true 时跳过后端短时缓存（行内 ↻、「全部刷新」、
   * not_found 重试）；`maxAgeSecs` 是卡片自己的刷新间隔，决定后端复用上次结果的窗口。
   */
  getAgyAccountQuota(
    accountId: string,
    force = false,
    maxAgeSecs?: number,
  ): Promise<AgyAccountQuota> {
    return invoke("agy_account_quota", {
      accountId,
      ...(force ? { force } : {}),
      ...(maxAgeSecs !== undefined ? { maxAgeSecs } : {}),
    });
  },
  /** 只读本地保存的 Antigravity 额度快照，不读钥匙串、不启动 `agy`。 */
  getAgyAccountLastQuota(accountId: string): Promise<SubscriptionQuota | null> {
    return invoke("agy_account_last_quota", { accountId });
  },
  getCodingPlanQuota(
    baseUrl: string,
    apiKey: string,
    proxyUrl?: string,
  ): Promise<SubscriptionQuota> {
    return invoke("get_coding_plan_quota", {
      baseUrl,
      apiKey,
      proxyUrl: proxyUrl?.trim() || undefined,
    });
  },
  getBalance(
    baseUrl: string,
    apiKey: string,
    proxyUrl?: string,
  ): Promise<import("@/types").UsageResult> {
    return invoke("get_balance", {
      baseUrl,
      apiKey,
      proxyUrl: proxyUrl?.trim() || undefined,
    });
  },
};
