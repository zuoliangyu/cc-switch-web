import type { QueryClient } from "@tanstack/react-query";
import { openclawKeys } from "@/hooks/useOpenClaw";
import { hermesKeys } from "@/hooks/useHermes";
import { invalidateZcodeProviderCaches } from "@/hooks/useZcode";
import { appHas } from "@/config/appSpecs";
import type { AppId } from "@/lib/api/types";
import { invalidatePiProviderCaches } from "./pi";

/**
 * 累加式应用的「已添加」和「默认」都现读客户端文件：往客户端文件里加了、删了供应商
 * （列表上的添加 / 移除、深链接导入）之后都要重读，否则卡片会停在旧的分组里。
 * （上游 96113d13 从 App 抽出）
 */
export async function refreshAdditiveLiveState(
  queryClient: QueryClient,
  app: AppId,
): Promise<void> {
  if (appHas(app, "piFamily")) {
    await invalidatePiProviderCaches(queryClient, app);
  } else if (app === "opencode") {
    await Promise.all([
      queryClient.invalidateQueries({
        queryKey: ["opencodeLiveProviderIds"],
      }),
      queryClient.invalidateQueries({ queryKey: ["opencodeDefaultModel"] }),
    ]);
  } else if (app === "openclaw") {
    await Promise.all([
      queryClient.invalidateQueries({
        queryKey: openclawKeys.liveProviderIds,
      }),
      queryClient.invalidateQueries({ queryKey: openclawKeys.defaultModel }),
      queryClient.invalidateQueries({ queryKey: openclawKeys.health }),
    ]);
  } else if (app === "hermes") {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: hermesKeys.liveProviderIds }),
      queryClient.invalidateQueries({ queryKey: hermesKeys.modelConfig }),
    ]);
  } else if (app === "zcode") {
    await invalidateZcodeProviderCaches(queryClient);
  } else if (
    app === "mcode" ||
    app === "kimi" ||
    app === "dsh" ||
    app === "copilot" ||
    app === "workbuddy" ||
    app === "codebuddy"
  ) {
    // MiniMax Code / Kimi Code / DeepSeek Harness / Copilot CLI / WorkBuddy / CodeBuddy 的“已添加”状态来自
    // meta.liveConfigManaged（上游 09c5d39d）。
    await queryClient.invalidateQueries({ queryKey: ["providers", app] });
  }
}
