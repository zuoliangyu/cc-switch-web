import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { settingsApi } from "@/lib/api";
import {
  DIRECTORY_APP,
  DIRECTORY_APPS,
  type DirectoryAppId,
  sanitizeDir,
} from "@/config/directoryApps";
import type { SettingsFormState } from "./useSettingsForm";

type DirectoryKey = "appConfig" | DirectoryAppId;

export type ResolvedDirectories = Record<DirectoryKey, string>;

const emptyDirectories = (): ResolvedDirectories => ({
  appConfig: "",
  ...(Object.fromEntries(DIRECTORY_APPS.map(({ app }) => [app, ""])) as Record<
    DirectoryAppId,
    string
  >),
});

export type ResolvedAppDirectoryOverrides = Partial<
  Record<DirectoryAppId, string | undefined>
>;

export interface UseDirectorySettingsProps {
  settings?: SettingsFormState | null;
  onUpdateSettings: (updates: Partial<SettingsFormState>) => void;
  /** 为 false 时不查目录（不看目录的页面），默认 true */
  enabled?: boolean;
}

export interface UseDirectorySettingsResult {
  appConfigDir?: string;
  resolvedDirs: ResolvedDirectories;
  isLoading: boolean;
  initialAppConfigDir?: string;
  markAppConfigDirSaved: (value?: string) => void;
  updateDirectory: (app: DirectoryAppId, value?: string) => void;
  updateAppConfigDir: (value?: string) => void;
  browseDirectory: (app: DirectoryAppId) => Promise<void>;
  browseAppConfigDir: () => Promise<void>;
  resetDirectory: (app: DirectoryAppId) => Promise<void>;
  resetAppConfigDir: () => Promise<void>;
  resetAllDirectories: (overrides?: ResolvedAppDirectoryOverrides) => void;
}

/**
 * useDirectorySettings - 目录管理
 * 负责：
 * - appConfigDir 状态
 * - resolvedDirs 状态
 * - 目录选择（browse）
 * - 目录重置
 * - 默认值加载（由本地 Rust 服务提供）
 */
export function useDirectorySettings({
  settings,
  onUpdateSettings,
  enabled = true,
}: UseDirectorySettingsProps): UseDirectorySettingsResult {
  const { t } = useTranslation();

  const [appConfigDir, setAppConfigDir] = useState<string | undefined>(
    undefined,
  );
  const [resolvedDirs, setResolvedDirs] =
    useState<ResolvedDirectories>(emptyDirectories);
  const [isLoading, setIsLoading] = useState(enabled);
  const hasLoadedRef = useRef(false);

  const defaultsRef = useRef<ResolvedDirectories>(emptyDirectories());
  const initialAppConfigDirRef = useRef<string | undefined>(undefined);

  // 加载目录信息：只在需要目录的页面（`enabled`）加载，加载过一次后不随重挂重查（上游 0663c0da）
  useEffect(() => {
    if (!enabled) {
      setIsLoading(false);
      return;
    }
    if (hasLoadedRef.current) return;

    let active = true;
    setIsLoading(true);

    const load = async () => {
      try {
        const [
          overrideRaw,
          resolvedAppConfigDir,
          remoteDirs,
          defaultAppConfig,
          defaultDirs,
        ] = await Promise.all([
          settingsApi.getAppConfigDirOverride(),
          settingsApi.getAppConfigDir(),
          Promise.all(
            DIRECTORY_APPS.map(({ app }) => settingsApi.getConfigDir(app)),
          ),
          settingsApi.getDefaultAppConfigDir(),
          Promise.all(
            DIRECTORY_APPS.map(({ app }) =>
              settingsApi.getDefaultConfigDir(app),
            ),
          ),
        ]);

        if (!active) return;

        hasLoadedRef.current = true;
        const normalizedOverride = sanitizeDir(overrideRaw ?? undefined);

        const defaults = emptyDirectories();
        const resolved = emptyDirectories();
        defaults.appConfig = defaultAppConfig ?? "";
        resolved.appConfig =
          normalizedOverride ?? resolvedAppConfigDir ?? defaults.appConfig;
        DIRECTORY_APPS.forEach(({ app }, i) => {
          defaults[app] = defaultDirs[i] ?? "";
          resolved[app] = remoteDirs[i] || defaults[app];
        });
        defaultsRef.current = defaults;

        setAppConfigDir(normalizedOverride);
        initialAppConfigDirRef.current = normalizedOverride;

        setResolvedDirs(resolved);
      } catch (error) {
        console.error(
          "[useDirectorySettings] Failed to load directory info",
          error,
        );
      } finally {
        if (active) {
          setIsLoading(false);
        }
      }
    };

    void load();
    return () => {
      active = false;
    };
  }, [enabled]);

  // 设置被重新读取时（例如别的设置项自动保存后），表单里的目录草稿会回到已保存的值；
  // 显示的目录跟着回去，本地刚改的那次不算（上游 99277921）。
  const previousSettingsRef = useRef(settings);
  const localDirectoryUpdatesRef = useRef<ResolvedAppDirectoryOverrides>({});
  // 每个目录的显示版本号：较新的编辑 / 重置之后，晚到的后端解析结果不再覆盖
  const directoryRevisionsRef = useRef<Partial<Record<DirectoryAppId, number>>>(
    {},
  );
  const bumpRevision = (key: DirectoryAppId) => {
    const revision = (directoryRevisionsRef.current[key] ?? 0) + 1;
    directoryRevisionsRef.current[key] = revision;
    return revision;
  };
  useEffect(() => {
    const previousSettings = previousSettingsRef.current;
    previousSettingsRef.current = settings;
    if (!previousSettings || !settings) return;

    for (const { app: key, field } of DIRECTORY_APPS) {
      const value = sanitizeDir(settings[field]);
      if (value === sanitizeDir(previousSettings[field])) {
        continue;
      }
      if (
        key in localDirectoryUpdatesRef.current &&
        localDirectoryUpdatesRef.current[key] === value
      ) {
        delete localDirectoryUpdatesRef.current[key];
        continue;
      }
      delete localDirectoryUpdatesRef.current[key];
      const revision = bumpRevision(key);
      setResolvedDirs((prev) => ({
        ...prev,
        [key]: value ?? defaultsRef.current[key],
      }));
      if (value !== undefined) continue;

      // 清掉的覆盖交给后端解析：默认目录可能随平台或环境变量变化
      void settingsApi.getConfigDir(key).then(
        (resolved) => {
          setResolvedDirs((prev) =>
            directoryRevisionsRef.current[key] === revision
              ? { ...prev, [key]: resolved }
              : prev,
          );
        },
        (error) => {
          console.error(
            "[useDirectorySettings] Failed to resolve config dir",
            error,
          );
        },
      );
    }
  }, [settings]);

  useEffect(
    () => () => {
      for (const { app } of DIRECTORY_APPS) bumpRevision(app);
    },
    [],
  );

  const updateDirectoryState = useCallback(
    (key: DirectoryKey, value?: string) => {
      const sanitized = sanitizeDir(value);
      if (key === "appConfig") {
        setAppConfigDir(sanitized);
      } else {
        // 本地编辑已在下面更新显示，等这次改动回到 settings 时不再重复处理；
        // 也不让更早发出的后端解析盖掉它
        bumpRevision(key);
        localDirectoryUpdatesRef.current[key] = sanitized;
        onUpdateSettings({ [DIRECTORY_APP[key].field]: sanitized });
      }

      setResolvedDirs((prev) => ({
        ...prev,
        [key]: sanitized ?? defaultsRef.current[key],
      }));
    },
    [onUpdateSettings],
  );

  const updateAppConfigDir = useCallback(
    (value?: string) => {
      updateDirectoryState("appConfig", value);
    },
    [updateDirectoryState],
  );

  const updateDirectory = useCallback(
    (app: DirectoryAppId, value?: string) => {
      updateDirectoryState(app, value);
    },
    [updateDirectoryState],
  );

  const browseDirectory = useCallback(
    async (_app: DirectoryAppId) => {
      toast.info(
        t("settings.selectFileFailed", {
          defaultValue: "Web 版请直接手动填写目录路径",
        }),
      );
    },
    [t],
  );

  const browseAppConfigDir = useCallback(async () => {
    toast.info(
      t("settings.selectFileFailed", {
        defaultValue: "Web 版请直接手动填写目录路径",
      }),
    );
  }, [t]);

  const resetDirectory = useCallback(
    async (app: DirectoryAppId) => {
      if (!defaultsRef.current[app]) {
        try {
          const fallback = await settingsApi.getDefaultConfigDir(app);
          defaultsRef.current = {
            ...defaultsRef.current,
            [app]: fallback,
          };
        } catch (error) {
          console.error(
            "[useDirectorySettings] Failed to reload default config dir",
            error,
          );
        }
      }
      updateDirectoryState(app, undefined);
    },
    [updateDirectoryState],
  );

  const resetAppConfigDir = useCallback(async () => {
    if (!defaultsRef.current.appConfig) {
      try {
        const fallback = await settingsApi.getDefaultAppConfigDir();
        defaultsRef.current = {
          ...defaultsRef.current,
          appConfig: fallback,
        };
      } catch (error) {
        console.error(
          "[useDirectorySettings] Failed to reload default app config dir",
          error,
        );
      }
    }
    updateDirectoryState("appConfig", undefined);
  }, [updateDirectoryState]);

  const resetAllDirectories = useCallback(
    (overrides?: ResolvedAppDirectoryOverrides) => {
      for (const { app } of DIRECTORY_APPS) bumpRevision(app);
      setAppConfigDir(initialAppConfigDirRef.current);
      const next = emptyDirectories();
      next.appConfig =
        initialAppConfigDirRef.current ?? defaultsRef.current.appConfig;
      for (const { app } of DIRECTORY_APPS) {
        next[app] = overrides?.[app] ?? defaultsRef.current[app];
      }
      setResolvedDirs(next);
    },
    [],
  );

  const markAppConfigDirSaved = useCallback((value?: string) => {
    initialAppConfigDirRef.current = value;
  }, []);

  return {
    appConfigDir,
    resolvedDirs,
    isLoading,
    initialAppConfigDir: initialAppConfigDirRef.current,
    markAppConfigDirSaved,
    updateDirectory,
    updateAppConfigDir,
    browseDirectory,
    browseAppConfigDir,
    resetDirectory,
    resetAppConfigDir,
    resetAllDirectories,
  };
}
