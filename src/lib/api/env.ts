import { invoke } from "@/lib/runtime/client/core";
import type { BackupInfo, EnvConflict } from "@/types/env";

export async function checkEnvConflicts(
  appType: string,
): Promise<EnvConflict[]> {
  return invoke("check_env_conflicts", { app: appType });
}

export async function deleteEnvVars(
  conflicts: EnvConflict[],
): Promise<BackupInfo> {
  return invoke("delete_env_vars", { conflicts });
}

/** 后端会查环境变量冲突的应用（其余应用后端没有关键词，查了也是空）。 */
export const ENV_CHECK_APPS = ["claude", "codex", "gemini"] as const;

let inflightCheckAllEnvConflicts: Promise<
  Record<string, EnvConflict[]>
> | null = null;

/**
 * 检查所有应用的环境变量冲突（含在途去重，避免 StrictMode 双重扫描；上游 0663c0da）
 * @returns 按应用类型分组的环境变量冲突
 */
export async function checkAllEnvConflicts(): Promise<
  Record<string, EnvConflict[]>
> {
  inflightCheckAllEnvConflicts ??= (async () => {
    const results: Record<string, EnvConflict[]> = {};

    await Promise.all(
      ENV_CHECK_APPS.map(async (app) => {
        try {
          results[app] = await checkEnvConflicts(app);
        } catch (error) {
          console.error(`检查 ${app} 环境变量失败:`, error);
          results[app] = [];
        }
      }),
    );

    return results;
  })().finally(() => {
    inflightCheckAllEnvConflicts = null;
  });

  return inflightCheckAllEnvConflicts;
}
