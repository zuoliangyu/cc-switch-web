import { mcodeOnlyPiPresets } from "./mcodeProviderPresets";
import {
  piProviderPresets,
  type PiApiFormat,
  type PiProviderPreset,
} from "./piProviderPresets";

/** Step Code 的 `~/.stepcode/models.json` 认的接口格式 */
export const STEPCODE_API_FORMATS: readonly PiApiFormat[] = [
  "openai-completions",
  "openai-responses",
  "anthropic-messages",
];

/**
 * 「Step Plan 官方账号」不是 models.json 里的条目：卡片绑定授权中心的一个 Step Code 账号
 * （`meta.authBinding`，authProvider 为 `stepcode_oauth`），启用时切换 Step Code 的当前登录，
 * 并把内置供应商 `step` 设为默认。
 */
export const STEPCODE_OFFICIAL_AUTH_PROVIDER = "stepcode_oauth";

const STEPCODE_OFFICIAL_PRESET: PiProviderPreset = {
  name: "Step Plan Official",
  nameKey: "stepcode.official.presetName",
  providerKey: "",
  websiteUrl: "https://platform.stepfun.com",
  category: "official",
  icon: "stepfun",
  settingsConfig: {
    name: "",
    baseUrl: "",
    api: "openai-completions",
    apiKey: "",
    models: [],
  },
};

/**
 * Step Code 的预设取自 Pi 的预设，再加一条 OpenAI API（`openai-responses`）。
 * `step`（不分大小写）是 Step Code 内置供应商的保留标识，预设不能用；接口格式只留它认的三种。
 */
export const stepcodeProviderPresets: PiProviderPreset[] = [
  STEPCODE_OFFICIAL_PRESET,
  ...[...piProviderPresets, ...mcodeOnlyPiPresets].filter(
    (preset) =>
      STEPCODE_API_FORMATS.includes(preset.settingsConfig.api) &&
      preset.providerKey.trim().toLowerCase() !== "step",
  ),
];
