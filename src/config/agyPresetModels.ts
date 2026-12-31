/**
 * Antigravity 预设和深链接自动补全的 Gemini 4 型号（同后端 `live/project/agy.rs` 的
 * `GEMINI_4_PRESET_MODELS`）。上下文、输出上限和档位取自 models.dev（2026-12-07）。
 * 深链接导入补同一份选项：上游在后端（`gemini_4_model_options`），Web 的深链接导入在前端
 * （`src/lib/deeplink/agyLink.ts` 用 `agyGemini4ModelOptions`）；`tests/config/agyGemini4Models.json`
 * 保证前后端两份一致。
 */
const AGY_GEMINI_4_MODELS = {
  "gemini-4-hydrogen": {
    maxTokens: 1048576,
    maxOutputTokens: 65536,
    effortVariants: ["low", "medium", "high", "xhigh"],
    supportsImages: true,
  },
  "gemini-4-neon": {
    maxTokens: 1048576,
    maxOutputTokens: 65536,
    effortVariants: ["low", "medium", "high", "xhigh"],
    supportsImages: true,
  },
  "gemini-4-carbon": {
    maxTokens: 1048576,
    maxOutputTokens: 32768,
    effortVariants: ["low", "medium", "high"],
    supportsImages: true,
  },
  "gemini-4-argon": {
    maxTokens: 1048576,
    maxOutputTokens: 32768,
    effortVariants: ["low", "medium", "high"],
    supportsImages: true,
  },
} as const;

export type AgyPresetModel = keyof typeof AGY_GEMINI_4_MODELS;

/** 深链接没写思考等级时导入会补上的档位（只有 Gemini 4 有），确认框照着显示。 */
export function agyDefaultEffortLevels(id: string): readonly string[] {
  return Object.prototype.hasOwnProperty.call(AGY_GEMINI_4_MODELS, id)
    ? AGY_GEMINI_4_MODELS[id as AgyPresetModel].effortVariants
    : [];
}

/**
 * 深链接点名 Gemini 4 时补上的模型选项（上下文、输出上限、档位、图片），其他模型返回
 * `undefined`。同上游后端 `gemini_4_model_options`；返回副本，调用方可以改。
 */
export function agyGemini4ModelOptions(
  id: string,
): Record<string, unknown> | undefined {
  if (!Object.prototype.hasOwnProperty.call(AGY_GEMINI_4_MODELS, id)) {
    return undefined;
  }
  const options = AGY_GEMINI_4_MODELS[id as AgyPresetModel];
  return { ...options, effortVariants: [...options.effortVariants] };
}

/**
 * Antigravity 选预设时的行设置：预设带 `agyModels` 就加上网关模型表，第一个是默认模型。
 * agy 自己向上游取到的模型调不了强度，写进模型表、选了档位才行。没带的预设照旧不写模型表，
 * 由 agy 向上游取。
 */
export function agyPresetSettings(preset: {
  settingsConfig: object;
  agyModels?: readonly AgyPresetModel[];
  apiFormat?: "openai_chat";
}): object {
  const models = preset.agyModels;
  if (!models?.length) return preset.settingsConfig;
  return {
    ...preset.settingsConfig,
    gateway: {
      ...(preset.apiFormat === "openai_chat" && { wireProtocol: "openai" }),
      models: [...models],
      defaultModel: models[0],
      modelOptions: Object.fromEntries(
        models.map((id) => [id, AGY_GEMINI_4_MODELS[id]]),
      ),
    },
  };
}
