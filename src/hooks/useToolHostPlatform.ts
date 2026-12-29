import { useQuery } from "@tanstack/react-query";
import { settingsApi } from "@/lib/api";
import type { InstallPlatform } from "@/components/apps/installCommands";
import type { ToolVersion } from "@/components/apps/useToolManagement";

/**
 * 服务端这台机器的系统和架构。浏览器和服务端可能不是同一台电脑，所以不读浏览器 UA。
 * 接口没取到时，从各工具的探测结果里推断（WSL 工具意味着服务端在 Windows 上）。
 */
export function useToolHostPlatform(
  toolVersionByName: ReadonlyMap<string, ToolVersion>,
): {
  platform: InstallPlatform | undefined;
  arch: string | undefined;
  isPending: boolean;
  retry: () => void;
} {
  const { data, isPending, isFetching, refetch } = useQuery({
    queryKey: ["tool-host-platform"],
    queryFn: () => settingsApi.getToolHostPlatform(),
    // 服务程序运行期间不会变
    staleTime: Infinity,
    retry: false,
  });
  const detected = (): InstallPlatform | undefined => {
    for (const { env_type } of toolVersionByName.values()) {
      if (env_type === "wsl") return "windows";
      if (env_type !== "unknown") return env_type;
    }
    return undefined;
  };
  const platform = !data
    ? detected()
    : data.os === "windows" || data.os === "macos"
      ? data.os
      : // 其他类 Unix 系统按 Linux 列命令
        "linux";
  return {
    platform,
    arch: data?.arch,
    isPending: isPending || isFetching,
    retry: () => void refetch(),
  };
}
