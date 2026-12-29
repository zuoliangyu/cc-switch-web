import type { AppId } from "@/lib/api";
import { qoderEdition } from "@/config/qoder";
import { workbuddyEdition } from "@/config/workbuddy";
import type { Settings } from "@/types";

/**
 * 能改配置目录的应用，一个应用一行，顺序与 `APP_SPECS` / `AppId` 一致，也就是设置页里的顺序
 * （上游 98e43cfb、#10319）。
 * 设置字段、输入框占位文案，以及保存时目录变了要不要把当前供应商重新写进新目录
 * （syncsLive），都只在这里写一次。
 * Web 的默认目录由后端 `getDefaultConfigDir` 给出（与平台、环境变量一致），
 * 所以不像上游那样在表里写主目录下的子文件夹。
 * agy（Antigravity）的目录是配置根目录（默认 `~/.gemini`，指向其下的
 * `antigravity-cli` / `antigravity` / `config` 时后端按上级目录算）。
 */
export const DIRECTORY_APPS = [
  {
    app: "claude",
    field: "claudeConfigDir",
    placeholderKey: "settings.browsePlaceholderClaude",
    syncsLive: true,
  },
  {
    app: "claude-desktop",
    field: "claudeDesktopConfigDir",
    placeholderKey: "settings.browsePlaceholderClaudeDesktop",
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
    app: "mcode",
    field: "mcodeConfigDir",
    placeholderKey: "settings.browsePlaceholderMcode",
    syncsLive: false,
  },
  {
    app: "kimi",
    field: "kimiConfigDir",
    placeholderKey: "settings.browsePlaceholderKimi",
    syncsLive: false,
  },
  {
    app: "dsh",
    field: "dshConfigDir",
    placeholderKey: "settings.browsePlaceholderDsh",
    syncsLive: false,
  },
  {
    app: "agy",
    field: "agyConfigDir",
    placeholderKey: "settings.browsePlaceholderAgy",
    syncsLive: true,
  },
  {
    app: "omp",
    field: "ompConfigDir",
    placeholderKey: "settings.browsePlaceholderOmp",
    syncsLive: false,
  },
  {
    app: "copilot",
    field: "copilotConfigDir",
    placeholderKey: "settings.browsePlaceholderCopilot",
    syncsLive: false,
  },
  {
    app: "workbuddy",
    field: "workbuddyConfigDir",
    placeholderKey: "settings.browsePlaceholderWorkbuddy",
    // MCP / Skills / 提示词由后端保存设置时写进新目录；供应商以新目录自己的 models.json 为准
    syncsLive: false,
  },
  {
    app: "codebuddy",
    field: "codebuddyConfigDir",
    placeholderKey: "settings.browsePlaceholderCodebuddy",
    syncsLive: false,
  },
  {
    app: "zcode",
    field: "zcodeConfigDir",
    placeholderKey: "settings.browsePlaceholderZcode",
    syncsLive: true,
  },
  {
    app: "qoder",
    field: "qoderConfigDir",
    placeholderKey: "settings.browsePlaceholderQoder",
    syncsLive: false,
  },
  {
    app: "stepcode",
    field: "stepcodeConfigDir",
    placeholderKey: "settings.browsePlaceholderStepcode",
    syncsLive: false,
  },
] as const satisfies readonly {
  app: AppId;
  field: keyof Settings;
  placeholderKey: string;
  syncsLive: boolean;
}[];

type DirectoryApp = (typeof DIRECTORY_APPS)[number];
export type DirectoryAppId = DirectoryApp["app"];
export type DirectoryField =
  | DirectoryApp["field"]
  | "qoderCnConfigDir"
  | "workbuddyAiConfigDir";
export type DirectoryFields = Pick<Settings, DirectoryField>;

/** 含按版本拆分的全部目录覆盖字段（Qoder 额外带国内版 `qoderCnConfigDir`，WorkBuddy 额外带国际版 `workbuddyAiConfigDir`）。 */
export const ALL_DIRECTORY_FIELDS: readonly DirectoryField[] = [
  ...DIRECTORY_APPS.map(({ field }) => field),
  "qoderCnConfigDir",
  "workbuddyAiConfigDir",
];

/** 按当前生效的版本解析应用在设置中对应的目录覆盖字段（Qoder 国内版、WorkBuddy 国际版各有自己的字段）。 */
export const directoryFieldForApp = (
  app: DirectoryAppId,
  settings?: Pick<
    Settings,
    | "qoderEdition"
    | "effectiveQoderEdition"
    | "workbuddyEdition"
    | "effectiveWorkbuddyEdition"
    | "language"
  > | null,
  language?: string,
): DirectoryField => {
  if (app === "qoder" && qoderEdition(settings, language) === "cn") {
    return "qoderCnConfigDir";
  }
  if (
    app === "workbuddy" &&
    workbuddyEdition(settings, language) === "global"
  ) {
    return "workbuddyAiConfigDir";
  }
  return DIRECTORY_APP[app].field;
};

// 编译期保证每个 AppId 都在 DIRECTORY_APPS 中有对应条目。
type _AssertAllAppsCovered =
  Exclude<AppId, DirectoryAppId> extends never ? true : never;
const _ALL_APPS_COVERED: _AssertAllAppsCovered = true;
void _ALL_APPS_COVERED;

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

/** 每个目录字段去掉首尾空白，空的变成 undefined；键按表的顺序（按版本拆分的字段排最后） */
export const sanitizeDirectoryFields = (
  source: Partial<DirectoryFields> | null | undefined,
): DirectoryFields =>
  Object.fromEntries(
    ALL_DIRECTORY_FIELDS.map((field) => [field, sanitizeDir(source?.[field])]),
  ) as DirectoryFields;
