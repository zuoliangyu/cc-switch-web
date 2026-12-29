import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSettingsQuery } from "@/lib/query";
import type { Settings } from "@/types";
import { sanitizeDirectoryFields } from "@/config/directoryApps";
import {
  DEFAULT_LANGUAGE,
  isLanguage,
  normalizeLanguageTag,
  type Language,
} from "@/i18n/languages";

export type SettingsFormState = Omit<Settings, "language"> & {
  language: Language;
};

const normalizeLanguage = (lang?: string | null): Language => {
  if (!lang) return DEFAULT_LANGUAGE;
  const normalized = normalizeLanguageTag(lang);
  return isLanguage(normalized) ? normalized : DEFAULT_LANGUAGE;
};

export function normalizeSettings(
  data: Settings,
  readPersistedLanguage: () => Language,
): SettingsFormState {
  return {
    ...data,
    enableClaudePluginIntegration: data.enableClaudePluginIntegration ?? false,
    launchOnStartup: data.launchOnStartup ?? false,
    skipClaudeOnboarding: data.skipClaudeOnboarding ?? false,
    preserveCodexOfficialAuthOnSwitch:
      data.preserveCodexOfficialAuthOnSwitch ?? false,
    unifyCodexSessionHistory: data.unifyCodexSessionHistory ?? false,
    unifyCodexMigrateExisting: data.unifyCodexMigrateExisting ?? false,
    ...sanitizeDirectoryFields(data),
    language: normalizeLanguage(data.language ?? readPersistedLanguage()),
  };
}

export interface UseSettingsFormResult {
  settings: SettingsFormState | null;
  isLoading: boolean;
  initialLanguage: Language;
  updateSettings: (updates: Partial<SettingsFormState>) => void;
  resetSettings: (serverData: Settings | null) => void;
  readPersistedLanguage: () => Language;
  syncLanguage: (lang: Language) => void;
}

/**
 * useSettingsForm - 表单状态管理
 * 负责：
 * - 表单数据状态
 * - 表单字段更新
 * - 语言同步
 * - 表单重置
 */
export function useSettingsForm(): UseSettingsFormResult {
  const { i18n } = useTranslation();
  const { data, isLoading } = useSettingsQuery();

  const readPersistedLanguage = useCallback((): Language => {
    if (typeof window !== "undefined") {
      const stored = window.localStorage.getItem("language");
      if (isLanguage(stored)) {
        return stored;
      }
    }
    return normalizeLanguage(i18n.language);
  }, [i18n]);

  // 查询缓存里已有设置时首帧就直接用，重开设置不再闪「加载中」。
  const savedSettings = useMemo(
    () => (data ? normalizeSettings(data, readPersistedLanguage) : null),
    [data, readPersistedLanguage],
  );
  const [settingsState, setSettingsState] = useState(savedSettings);
  const initialLanguageRef = useRef<Language>(savedSettings?.language ?? "zh");

  const syncLanguage = useCallback(
    (lang: Language) => {
      const current = normalizeLanguage(i18n.language);
      if (current !== lang) {
        void i18n.changeLanguage(lang);
      }
    },
    [i18n],
  );

  // 后续查询返回新设置时同步表单。
  useEffect(() => {
    if (!savedSettings) return;
    setSettingsState(savedSettings);
    initialLanguageRef.current = savedSettings.language;
    syncLanguage(savedSettings.language);
  }, [savedSettings, syncLanguage]);

  const updateSettings = useCallback(
    (updates: Partial<SettingsFormState>) => {
      setSettingsState((prev) => {
        const base =
          prev ??
          ({
            enableClaudePluginIntegration: false,
            launchOnStartup: false,
            skipClaudeOnboarding: false,
            preserveCodexOfficialAuthOnSwitch: false,
            unifyCodexSessionHistory: false,
            unifyCodexMigrateExisting: false,
            language: readPersistedLanguage(),
          } as SettingsFormState);

        const next: SettingsFormState = {
          ...base,
          ...updates,
        };

        if (updates.language) {
          const normalized = normalizeLanguage(updates.language);
          next.language = normalized;
          syncLanguage(normalized);
        }

        return next;
      });
    },
    [readPersistedLanguage, syncLanguage],
  );

  const resetSettings = useCallback(
    (serverData: Settings | null) => {
      if (!serverData) return;

      setSettingsState(normalizeSettings(serverData, readPersistedLanguage));
      syncLanguage(initialLanguageRef.current);
    },
    [readPersistedLanguage, syncLanguage],
  );

  return {
    settings: settingsState,
    isLoading,
    initialLanguage: initialLanguageRef.current,
    updateSettings,
    resetSettings,
    readPersistedLanguage,
    syncLanguage,
  };
}
