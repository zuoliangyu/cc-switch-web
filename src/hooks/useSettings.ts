import { useCallback, useMemo, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { settingsApi } from "@/lib/api";
import { syncCurrentProvidersLiveSafe } from "@/utils/postChangeSync";
import { invalidatePiDirectoryCaches } from "@/lib/query/pi";
import { invalidateWorkBuddyCaches } from "@/lib/query/workbuddy";
import { useSettingsQuery, useSaveSettingsMutation } from "@/lib/query";
import { pluginKeys } from "@/hooks/usePlugins";
import { qoderKeys } from "@/lib/api/qoder";
import type { Settings } from "@/types";
import {
  ALL_DIRECTORY_FIELDS,
  DIRECTORY_APPS,
  directoryFieldForApp,
  type DirectoryAppId,
  type DirectoryField,
  sanitizeDir,
  sanitizeDirectoryFields,
} from "@/config/directoryApps";
import {
  normalizeSettings,
  useSettingsForm,
  type SettingsFormState,
} from "./useSettingsForm";
import {
  useDirectorySettings,
  type ResolvedDirectories,
} from "./useDirectorySettings";
import { useSettingsMetadata } from "./useSettingsMetadata";

interface SaveResult {
  requiresRestart: boolean;
}

export interface UseSettingsResult {
  settings: SettingsFormState | null;
  isLoading: boolean;
  isSaving: boolean;
  appConfigDir?: string;
  /** 已保存的 CC Switch 数据目录：「数据」节据此判断要不要显示「保存」 */
  initialAppConfigDir?: string;
  resolvedDirs: ResolvedDirectories;
  requiresRestart: boolean;
  updateSettings: (updates: Partial<SettingsFormState>) => void;
  updateDirectory: (app: DirectoryAppId, value?: string) => void;
  updateAppConfigDir: (value?: string) => void;
  browseDirectory: (app: DirectoryAppId) => Promise<void>;
  browseAppConfigDir: () => Promise<void>;
  resetDirectory: (app: DirectoryAppId) => Promise<void>;
  resetAppConfigDir: () => Promise<void>;
  saveSettings: (
    overrides?: Partial<SettingsFormState>,
    options?: { silent?: boolean },
  ) => Promise<SaveResult | null>;
  autoSaveSettings: (
    updates: Partial<SettingsFormState>,
  ) => Promise<SaveResult | null>;
  resetSettings: () => void;
  acknowledgeRestart: () => void;
}

export type { SettingsFormState, ResolvedDirectories };

export interface UseSettingsOptions {
  /** 不看目录设置的页面传 false，省掉每个应用一次的目录查询（上游 0663c0da） */
  loadDirectories?: boolean;
}

/**
 * useSettings - 组合层
 * 负责：
 * - 组合 useSettingsForm、useDirectorySettings、useSettingsMetadata
 * - 保存设置逻辑
 * - 重置设置逻辑
 */
export function useSettings(options?: UseSettingsOptions): UseSettingsResult {
  const { t, i18n } = useTranslation();
  const { data } = useSettingsQuery();
  const saveMutation = useSaveSettingsMutation();
  const queryClient = useQueryClient();
  const loadDirectories = options?.loadDirectories ?? true;

  // 1️⃣ 表单状态管理
  const {
    settings,
    isLoading: isFormLoading,
    initialLanguage,
    readPersistedLanguage,
    updateSettings,
    resetSettings: resetForm,
    syncLanguage,
  } = useSettingsForm();
  const normalizedServerSettings = useMemo(
    () => (data ? normalizeSettings(data, readPersistedLanguage) : null),
    [data, readPersistedLanguage],
  );

  // 2️⃣ 目录管理
  const {
    appConfigDir,
    resolvedDirs,
    isLoading: isDirectoryLoading,
    initialAppConfigDir,
    markAppConfigDirSaved,
    updateDirectory,
    updateAppConfigDir,
    browseDirectory,
    browseAppConfigDir,
    resetDirectory,
    resetAppConfigDir,
    resetAllDirectories,
  } = useDirectorySettings({
    // 设置重新读取丢弃目录草稿时，显示的目录据此回到已保存值（上游 99277921）
    settings,
    onUpdateSettings: updateSettings,
    enabled: loadDirectories,
  });

  // 3️⃣ 元数据管理
  const {
    requiresRestart,
    isLoading: isMetadataLoading,
    acknowledgeRestart,
    setRequiresRestart,
  } = useSettingsMetadata();

  // 队列从最近确认持久化的快照累加更新，副作用也基于最新持久化状态比较。
  // 表单状态可能包含乐观更新，不能让未确认的值进入后续全量保存。
  const settingsRef = useRef(settings);
  const dataRef = useRef(data);
  const lastSettingsPropRef = useRef(settings);
  const lastDataPropRef = useRef(data);
  const latestAutoSaveRef = useRef<Settings | null>(null);
  const lastPersistedRef = useRef<Settings | null>(normalizedServerSettings);
  const inFlightAutoSavesRef = useRef(0);
  const autoSaveQueueRef = useRef<Promise<void>>(Promise.resolve());

  settingsRef.current = settings;
  dataRef.current = data;
  if (settings !== lastSettingsPropRef.current) {
    lastSettingsPropRef.current = settings;
    if (inFlightAutoSavesRef.current === 0) {
      latestAutoSaveRef.current = null;
    }
  }
  if (data !== lastDataPropRef.current) {
    lastDataPropRef.current = data;
    if (inFlightAutoSavesRef.current === 0) {
      latestAutoSaveRef.current = null;
      lastPersistedRef.current = normalizedServerSettings;
    }
  }

  // 重置设置
  const resetSettings = useCallback(() => {
    latestAutoSaveRef.current = null;
    lastPersistedRef.current = normalizedServerSettings;
    resetForm(data ?? null);
    syncLanguage(initialLanguage);
    resetAllDirectories(
      Object.fromEntries(
        DIRECTORY_APPS.map(({ app }) => [
          app,
          sanitizeDir(data?.[directoryFieldForApp(app, data, i18n?.language)]),
        ]),
      ),
    );
    setRequiresRestart(false);
  }, [
    data,
    i18n?.language,
    initialLanguage,
    normalizedServerSettings,
    resetForm,
    syncLanguage,
    resetAllDirectories,
    setRequiresRestart,
  ]);

  // 即时保存设置（用于 General 标签页的实时更新）
  // 仅保存基础设置字段，不触发需要手动确认或后置同步的保存流程
  const autoSaveSettings = useCallback(
    (updates: Partial<SettingsFormState>): Promise<SaveResult | null> => {
      inFlightAutoSavesRef.current += 1;
      const run = async (): Promise<SaveResult | null> => {
        try {
          const baseSettings =
            latestAutoSaveRef.current ??
            lastPersistedRef.current ??
            settingsRef.current;
          const mergedSettings = baseSettings
            ? { ...baseSettings, ...updates }
            : null;
          if (!mergedSettings) return null;

          const currentData = dataRef.current;
          const persistedSource = lastPersistedRef.current ?? currentData;
          // 目录草稿只由显式「保存」写入，自动保存沿用已确认的值
          for (const field of ALL_DIRECTORY_FIELDS) {
            if (!(field in updates)) {
              mergedSettings[field] = persistedSource?.[field];
            }
          }

          try {
            const { webdavSync: _ignoredWebdavSync, ...restSettings } =
              mergedSettings;

            const payload: Settings = {
              ...restSettings,
              ...sanitizeDirectoryFields(mergedSettings),
              language: mergedSettings.language,
            };

            // 副作用与最近一次确认保存的值比较，闭包里的 data 可能还没重新渲染
            const prevSettings = persistedSource;

            // 保存到配置文件
            await saveMutation.mutateAsync(payload);
            latestAutoSaveRef.current = mergedSettings;
            lastPersistedRef.current = payload;

            const nextLaunchOnStartup = updates.launchOnStartup;
            if (
              nextLaunchOnStartup !== undefined &&
              nextLaunchOnStartup !== (prevSettings?.launchOnStartup ?? false)
            ) {
              try {
                await settingsApi.setAutoLaunch(nextLaunchOnStartup);
              } catch (error) {
                console.warn(
                  "[useSettings] Failed to update auto-launch",
                  error,
                );
                toast.error(
                  t("settings.autoLaunchFailed", {
                    defaultValue: "设置开机自启失败",
                  }),
                );
              }
            }

            const nextEnableClaudePluginIntegration =
              updates.enableClaudePluginIntegration;
            if (
              nextEnableClaudePluginIntegration !== undefined &&
              nextEnableClaudePluginIntegration !==
                (prevSettings?.enableClaudePluginIntegration ?? false)
            ) {
              try {
                await settingsApi.applyClaudePluginConfig({
                  official: !nextEnableClaudePluginIntegration,
                });
              } catch (error) {
                console.warn(
                  "[useSettings] Failed to sync Claude plugin config",
                  error,
                );
                toast.error(
                  t("notifications.syncClaudePluginFailed", {
                    defaultValue: "同步 Claude 插件失败",
                  }),
                );
              }
            }

            const nextSkipClaudeOnboarding = updates.skipClaudeOnboarding;
            if (
              nextSkipClaudeOnboarding !== undefined &&
              nextSkipClaudeOnboarding !==
                (prevSettings?.skipClaudeOnboarding ?? false)
            ) {
              try {
                if (nextSkipClaudeOnboarding) {
                  await settingsApi.applyClaudeOnboardingSkip();
                } else {
                  await settingsApi.clearClaudeOnboardingSkip();
                }
              } catch (error) {
                console.warn(
                  "[useSettings] Failed to sync Claude onboarding skip",
                  error,
                );
                toast.error(
                  nextSkipClaudeOnboarding
                    ? t("notifications.skipClaudeOnboardingFailed", {
                        defaultValue: "跳过 Claude Code 初次安装确认失败",
                      })
                    : t("notifications.clearClaudeOnboardingSkipFailed", {
                        defaultValue: "恢复 Claude Code 初次安装确认失败",
                      }),
                );
              }
            }

            // 持久化语言偏好
            try {
              if (typeof window !== "undefined" && updates.language) {
                window.localStorage.setItem("language", updates.language);
              }
            } catch (error) {
              console.warn(
                "[useSettings] Failed to persist language preference",
                error,
              );
            }

            return { requiresRestart: false };
          } catch (error) {
            console.error("[useSettings] Failed to auto-save settings", error);
            toast.error(
              t("notifications.settingsSaveFailed", {
                defaultValue: "保存设置失败: {{error}}",
                error: (error as Error)?.message ?? String(error),
              }),
            );
            throw error;
          }
        } finally {
          inFlightAutoSavesRef.current -= 1;
        }
      };

      const task = autoSaveQueueRef.current.then(run, run);
      autoSaveQueueRef.current = task.then(
        () => undefined,
        () => undefined,
      );
      return task;
    },
    [saveMutation, t],
  );

  // 完整保存设置（用于 Advanced 标签页的手动保存）
  // 包含所有系统 API 调用和完整的验证流程
  const saveSettings = useCallback(
    async (
      overrides?: Partial<SettingsFormState>,
      options?: { silent?: boolean },
    ): Promise<SaveResult | null> => {
      const mergedSettings = settings ? { ...settings, ...overrides } : null;
      if (!mergedSettings) return null;
      try {
        const sanitizedAppDir = sanitizeDir(appConfigDir);
        const previousAppDir = initialAppConfigDir;
        const { webdavSync: _ignoredWebdavSync, ...restSettings } =
          mergedSettings;

        const payload: Settings = {
          ...restSettings,
          ...sanitizeDirectoryFields(mergedSettings),
          language: mergedSettings.language,
        };

        await saveMutation.mutateAsync(payload);
        latestAutoSaveRef.current = null;
        lastPersistedRef.current = payload;

        await settingsApi.setAppConfigDirOverride(sanitizedAppDir ?? null);

        const prevLaunchOnStartup = data?.launchOnStartup ?? false;
        const nextLaunchOnStartup = payload.launchOnStartup ?? false;
        if (nextLaunchOnStartup !== prevLaunchOnStartup) {
          try {
            await settingsApi.setAutoLaunch(nextLaunchOnStartup);
          } catch (error) {
            console.warn("[useSettings] Failed to update auto-launch", error);
            toast.error(
              t("settings.autoLaunchFailed", {
                defaultValue: "设置开机自启失败",
              }),
            );
          }
        }

        const prevEnableClaudePluginIntegration =
          data?.enableClaudePluginIntegration ?? false;
        const nextEnableClaudePluginIntegration =
          payload.enableClaudePluginIntegration ?? false;
        if (
          nextEnableClaudePluginIntegration !==
          prevEnableClaudePluginIntegration
        ) {
          try {
            await settingsApi.applyClaudePluginConfig({
              official: !nextEnableClaudePluginIntegration,
            });
          } catch (error) {
            console.warn(
              "[useSettings] Failed to sync Claude plugin config",
              error,
            );
            toast.error(
              t("notifications.syncClaudePluginFailed", {
                defaultValue: "同步 Claude 插件失败",
              }),
            );
          }
        }

        const prevSkipClaudeOnboarding = data?.skipClaudeOnboarding ?? false;
        const nextSkipClaudeOnboarding = payload.skipClaudeOnboarding ?? false;
        if (nextSkipClaudeOnboarding !== prevSkipClaudeOnboarding) {
          try {
            if (nextSkipClaudeOnboarding) {
              await settingsApi.applyClaudeOnboardingSkip();
            } else {
              await settingsApi.clearClaudeOnboardingSkip();
            }
          } catch (error) {
            console.warn(
              "[useSettings] Failed to sync Claude onboarding skip",
              error,
            );
            toast.error(
              nextSkipClaudeOnboarding
                ? t("notifications.skipClaudeOnboardingFailed", {
                    defaultValue: "跳过 Claude Code 初次安装确认失败",
                  })
                : t("notifications.clearClaudeOnboardingSkipFailed", {
                    defaultValue: "恢复 Claude Code 初次安装确认失败",
                  }),
            );
          }
        }

        try {
          // 跟随上游 cc-switch 8786f44c：增加 payload.language truthy 守卫，
          // 防止 undefined 经类型断言写入 localStorage 后续读出 "undefined" 字符串。
          if (typeof window !== "undefined" && payload.language) {
            window.localStorage.setItem("language", payload.language);
          }
        } catch (error) {
          console.warn(
            "[useSettings] Failed to persist language preference",
            error,
          );
        }

        // 任一会写 live 配置的应用目录覆盖变了，立即把当前供应商写进新目录（syncsLive）
        const previousDirs = sanitizeDirectoryFields(data);
        const dirChanged = (field: DirectoryField) =>
          payload[field] !== previousDirs[field];
        if (
          DIRECTORY_APPS.some(
            ({ field, syncsLive }) => syncsLive && dirChanged(field),
          )
        ) {
          const syncResult = await syncCurrentProvidersLiveSafe();
          if (!syncResult.ok) {
            console.warn(
              "[useSettings] Failed to sync current providers after directory change",
              syncResult.error,
            );
          }
        }

        // Pi / Oh My Pi 换了目录：供应商状态、技能和会话都换了来源
        if (dirChanged("piConfigDir")) {
          await invalidatePiDirectoryCaches(queryClient);
        }
        if (dirChanged("ompConfigDir")) {
          await invalidatePiDirectoryCaches(queryClient, "omp");
        }

        // DeepSeek Harness 换了主目录：配置档、技能、会话与官方登录都跟着换了来源
        if (dirChanged("dshConfigDir")) {
          await Promise.all([
            queryClient.invalidateQueries({ queryKey: ["providers", "dsh"] }),
            queryClient.invalidateQueries({
              queryKey: ["skills", "installed"],
            }),
            queryClient.invalidateQueries({ queryKey: ["sessions"] }),
            // DSH_ACCOUNT_STATUS_KEY：登录凭据也在 DSH 主目录里，不刷新会显示旧目录的账号
            queryClient.invalidateQueries({
              queryKey: ["dsh-account-status"],
            }),
          ]);
        }

        // 其余应用换了目录：供应商、插件、技能、会话与登录状态都换了来源（上游 #10319）
        const invalidations: Promise<void>[] = [];
        const invalidate = (queryKey: readonly unknown[]) => {
          invalidations.push(queryClient.invalidateQueries({ queryKey }));
        };
        let invalidateSkillsAndSessions = false;
        if (dirChanged("claudeDesktopConfigDir")) {
          invalidate(["providers", "claude-desktop"]);
          invalidate(["claude-desktop-status"]);
        }
        if (dirChanged("mcodeConfigDir")) {
          invalidate(["providers", "mcode"]);
          invalidate(pluginKeys.installed("mcode"));
          invalidateSkillsAndSessions = true;
        }
        if (dirChanged("kimiConfigDir")) {
          invalidate(["providers", "kimi"]);
          invalidateSkillsAndSessions = true;
        }
        if (dirChanged("agyConfigDir")) {
          invalidate(["providers", "agy"]);
          invalidate(pluginKeys.installed("agy"));
          invalidate(["agy-desktop-status"]);
          // Web 专有：系统级网关提示在配置根目录指向 WSL 时不检测（D4b）
          invalidate(["agyAdminGatewayPath"]);
          invalidateSkillsAndSessions = true;
        }
        if (dirChanged("grokConfigDir")) {
          invalidate(["grokbuild-desktop-status"]);
        }
        if (dirChanged("copilotConfigDir")) {
          invalidate(["providers", "copilot"]);
          invalidate(["copilot", "cli-signed-in-account"]);
          invalidateSkillsAndSessions = true;
        }
        if (
          dirChanged("workbuddyConfigDir") ||
          dirChanged("workbuddyAiConfigDir")
        ) {
          invalidations.push(invalidateWorkBuddyCaches(queryClient));
          invalidateSkillsAndSessions = true;
        }
        if (dirChanged("codebuddyConfigDir")) {
          invalidate(["providers", "codebuddy"]);
          invalidate(["config-status", "codebuddy"]);
          invalidateSkillsAndSessions = true;
        }
        if (dirChanged("qoderConfigDir") || dirChanged("qoderCnConfigDir")) {
          invalidate(["providers", "qoder"]);
          invalidate(qoderKeys.all);
          invalidate(["config-status", "qoder"]);
          invalidateSkillsAndSessions = true;
        }
        if (dirChanged("stepcodeConfigDir")) {
          // 供应商状态、技能、会话，以及账号登录都在 Step Code 的目录里
          invalidations.push(
            invalidatePiDirectoryCaches(queryClient, "stepcode").then(
              () => undefined,
            ),
          );
          invalidate(["managed-auth-status", "stepcode_oauth"]);
          invalidate(["stepcodeAccountLive"]);
        }
        if (invalidateSkillsAndSessions) {
          invalidate(["skills", "installed"]);
          invalidate(["sessions"]);
        }
        if (invalidations.length > 0) {
          await Promise.all(invalidations);
        }

        const appDirChanged = sanitizedAppDir !== (previousAppDir ?? undefined);
        setRequiresRestart(appDirChanged);
        markAppConfigDirSaved(sanitizedAppDir);

        if (!options?.silent) {
          toast.success(
            t("notifications.settingsSaved", {
              defaultValue: "设置已保存",
            }),
            { closeButton: true },
          );
        }

        return { requiresRestart: appDirChanged };
      } catch (error) {
        console.error("[useSettings] Failed to save settings", error);
        toast.error(
          t("notifications.settingsSaveFailed", {
            defaultValue: "保存设置失败: {{error}}",
            error: (error as Error)?.message ?? String(error),
          }),
        );
        throw error;
      }
    },
    [
      appConfigDir,
      data,
      initialAppConfigDir,
      markAppConfigDirSaved,
      saveMutation,
      settings,
      setRequiresRestart,
      t,
    ],
  );

  const isLoading = useMemo(
    () => isFormLoading || isDirectoryLoading || isMetadataLoading,
    [isFormLoading, isDirectoryLoading, isMetadataLoading],
  );

  return {
    settings,
    isLoading,
    isSaving: saveMutation.isPending,
    appConfigDir,
    initialAppConfigDir,
    resolvedDirs,
    requiresRestart,
    updateSettings,
    updateDirectory,
    updateAppConfigDir,
    browseDirectory,
    browseAppConfigDir,
    resetDirectory,
    resetAppConfigDir,
    saveSettings,
    autoSaveSettings,
    resetSettings,
    acknowledgeRestart,
  };
}
