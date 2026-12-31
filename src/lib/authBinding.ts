import type { AppId, AuthCenterTarget } from "@/lib/api";
import type { ProviderMeta } from "@/types";

/** 各应用的官方账号在授权中心的哪一组（授权中心与供应商页共用这一份） */
export const OFFICIAL_AUTH_TARGET_BY_APP: Partial<
  Record<AppId, AuthCenterTarget>
> = {
  claude: "claude_official",
  codex: "codex_oauth",
  grokbuild: "xai_oauth",
  agy: "agy_oauth",
  copilot: "github_copilot",
  workbuddy: "workbuddy_account",
  codebuddy: "codebuddy_oauth",
  stepcode: "stepcode_oauth",
  kimi: "kimi_oauth",
  dsh: "dsh_account",
};

const APP_ID_BY_AUTH_TARGET: Record<AuthCenterTarget, AppId> = {
  claude_official: "claude",
  codex_oauth: "codex",
  xai_oauth: "grokbuild",
  grokbuild_desktop_account: "grokbuild",
  agy_oauth: "agy",
  github_copilot: "copilot",
  workbuddy_account: "workbuddy",
  codebuddy_oauth: "codebuddy",
  stepcode_oauth: "stepcode",
  kimi_oauth: "kimi",
  dsh_account: "dsh",
  qoder_oauth: "qoder",
};

export function appIdForAuthTarget(target: AuthCenterTarget): AppId {
  return APP_ID_BY_AUTH_TARGET[target];
}

/**
 * 选中「官方登录」预设时要直接打开的授权中心分组；为 null 时留在表单里。
 *
 * `blocked`：这台服务端不能在授权中心登录这类账号（Claude 配置目录在 WSL、Antigravity 没有可用的
 * 系统钥匙串），或者还没读到能不能。
 */
export function officialAuthTargetForPreset(
  appId: AppId | undefined,
  category: string | undefined,
  blocked = false,
): AuthCenterTarget | null {
  if (!appId || category !== "official" || blocked) return null;
  // Codex 保留表单：组织禁用设备码的用户要能存一张「跟随本机登录」的官方卡
  if (appId === "codex") return null;
  return OFFICIAL_AUTH_TARGET_BY_APP[appId] ?? null;
}

export function resolveManagedAccountId(
  meta: ProviderMeta | undefined,
  authProvider: string,
): string | null {
  const binding = meta?.authBinding;

  if (
    binding?.source === "managed_account" &&
    binding.authProvider === authProvider
  ) {
    return binding.accountId ?? null;
  }

  if (authProvider === "github_copilot") {
    return meta?.githubAccountId ?? null;
  }

  if (authProvider === "grokbuild_desktop_account") {
    return meta?.grokDesktopAccountId ?? null;
  }

  return null;
}
