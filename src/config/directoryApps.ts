import type { AppId } from "@/lib/api";
import type { Settings } from "@/types";

/**
 * 能改配置目录的应用，一个应用一行，顺序就是设置页里的顺序（上游 98e43cfb）。
 * 设置字段、输入框占位文案，以及保存时目录变了要不要把当前供应商重新写进新目录
 * （syncsLive），都只在这里写一次。
 * Web 的默认目录由后端 `getDefaultConfigDir` 给出（与平台、环境变量一致），
 * 所以不像上游那样在表里写主目录下的子文件夹。
 */
export const DIRECTORY_APPS = [
  {
    app: "claude",
    field: "claudeConfigDir",
    placeholderKey: "settings.browsePlaceholderClaude",
    syncsLive: true,
  },
  {
    app: "codex",
    field: "codexConfigDir",
    placeholderKey: "settings.browsePlaceholderCodex",
    syncsLive: true,
  },
  {
    app: "gemini",
    field: "geminiConfigDir",
    placeholderKey: "settings.browsePlaceholderGemini",
    syncsLive: true,
  },
  {
    app: "grokbuild",
    field: "grokConfigDir",
    placeholderKey: "settings.browsePlaceholderGrok",
    syncsLive: true,
  },
  {
    app: "opencode",
    field: "opencodeConfigDir",
    placeholderKey: "settings.browsePlaceholderOpencode",
    syncsLive: true,
  },
  {
    app: "openclaw",
    field: "openclawConfigDir",
    placeholderKey: "settings.browsePlaceholderOpenclaw",
    syncsLive: true,
  },
  {
    app: "hermes",
    field: "hermesConfigDir",
    placeholderKey: "settings.browsePlaceholderHermes",
    syncsLive: true,
  },
  {
    app: "pi",
    field: "piConfigDir",
    placeholderKey: "settings.browsePlaceholderPi",
    syncsLive: false,
  },
  {
    app: "omp",
    field: "ompConfigDir",
    placeholderKey: "settings.browsePlaceholderOmp",
    syncsLive: false,
  },
  {
    app: "dsh",
    field: "dshConfigDir",
    placeholderKey: "settings.browsePlaceholderDsh",
    syncsLive: false,
  },
  {
    app: "zcode",
    field: "zcodeConfigDir",
    placeholderKey: "settings.browsePlaceholderZcode",
    syncsLive: true,
  },
] as const satisfies readonly {
  app: AppId;
  field: keyof Settings;
  placeholderKey: string;
  syncsLive: boolean;
}[];

type DirectoryApp = (typeof DIRECTORY_APPS)[number];
export type DirectoryAppId = DirectoryApp["app"];
export type DirectoryField = DirectoryApp["field"];
export type DirectoryFields = Pick<Settings, DirectoryField>;

export const DIRECTORY_APP = Object.fromEntries(
  DIRECTORY_APPS.map((entry) => [entry.app, entry]),
) as Record<DirectoryAppId, DirectoryApp>;

export const isDirectoryApp = (app: AppId): app is DirectoryAppId =>
  Object.prototype.hasOwnProperty.call(DIRECTORY_APP, app);

export const sanitizeDir = (value?: string | null): string | undefined => {
  if (!value) return undefined;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : undefined;
};

/** 每个目录字段去掉首尾空白，空的变成 undefined；键按表的顺序 */
export const sanitizeDirectoryFields = (
  source: Partial<DirectoryFields> | null | undefined,
): DirectoryFields =>
  Object.fromEntries(
    DIRECTORY_APPS.map(({ field }) => [field, sanitizeDir(source?.[field])]),
  ) as DirectoryFields;
