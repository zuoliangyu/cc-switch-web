/**
 * Antigravity 深链接的网关模型表（上游 `28773ef6` / `0dab2c55` 在后端 `deeplink/provider.rs`
 * 的 `agy_model_table` / `build_agy_settings`；Web 的深链接导入在前端，按行为改写到这里）。
 *
 * 链接是不可信输入：config 的 `gateway` 只收模型表（`models`、`defaultModel`、
 * `modelOptions` 里的几个键），形状按后端 `agy_direct::validate_gateway_options` 同一套规则
 * 校验，确认框打开时（合并 config）就报错；协议只看 `apiFormat`，请求头、CA 证书等忽略。
 */
import { agyGemini4ModelOptions } from "@/config/agyPresetModels";

/** 链接可以带进来的模型选项（`gateway.modelOptions.<模型>` 的键）。 */
const AGY_MODEL_OPTION_KEYS = [
  "displayName",
  "maxTokens",
  "maxOutputTokens",
  "effortVariants",
  "defaultEffort",
  "supportsImages",
] as const;

const EFFORT_LEVELS = ["low", "medium", "high", "xhigh", "max"];

/** agy 收到的输出上限超过上下文的一半时每次对话都报错（同后端 `AGY_MIN_CONTEXT_TO_OUTPUT_RATIO`） */
const MIN_CONTEXT_TO_OUTPUT_RATIO = 2;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);

const isNil = (value: unknown) => value === undefined || value === null;

/** Rust `char::is_control`（Unicode Cc：U+0000–U+001F、U+007F–U+009F） */
// eslint-disable-next-line no-control-regex
const hasControl = (text: string) => /[\u0000-\u001f\u007f-\u009f]/.test(text);

const invalid = (what: string) =>
  new Error(`Antigravity 网关设置无效：${what}`);

const invalidModel = (model: string, what: string) =>
  new Error(`Antigravity 模型 ${model}：${what}`);

const isPositiveInteger = (value: unknown): value is number =>
  typeof value === "number" && Number.isInteger(value) && value > 0;

/** `gateway.modelOptions` 的形状（同后端 `validate_model_options`） */
const validateModelOptions = (value: unknown) => {
  if (isNil(value)) return;
  if (!isRecord(value)) throw invalidModel("", "模型选项格式不对");
  for (const [model, options] of Object.entries(value)) {
    if (!isRecord(options)) throw invalidModel(model, "模型选项格式不对");
    const { displayName } = options;
    if (
      !isNil(displayName) &&
      (typeof displayName !== "string" || hasControl(displayName))
    ) {
      throw invalidModel(model, "显示名无效");
    }
    const limit = (key: string, message: string) => {
      const raw = options[key];
      if (isNil(raw)) return undefined;
      if (!isPositiveInteger(raw)) throw invalidModel(model, message);
      return raw;
    };
    const context = limit("maxTokens", "上下文窗口要填正整数");
    const output = limit("maxOutputTokens", "输出上限要填正整数");
    if (output !== undefined) {
      if (context === undefined) {
        throw invalidModel(
          model,
          "填了输出上限也要填上下文窗口，agy 只收输出上限会报错",
        );
      }
      if (context < output * MIN_CONTEXT_TO_OUTPUT_RATIO) {
        throw invalidModel(
          model,
          "上下文窗口至少要是输出上限的 2 倍，否则 agy 每次对话都会报错",
        );
      }
    }
    for (const key of ["supportsThinking", "supportsImages"]) {
      if (!isNil(options[key]) && typeof options[key] !== "boolean") {
        throw invalidModel(model, `${key} 格式不对`);
      }
    }
    const isLevel = (level: unknown) =>
      typeof level === "string" && EFFORT_LEVELS.includes(level);
    const levels = options.effortVariants;
    const levelsOk =
      isNil(levels) || (Array.isArray(levels) && levels.every(isLevel));
    const defaultOk =
      isNil(options.defaultEffort) || isLevel(options.defaultEffort);
    if (!levelsOk || !defaultOk) {
      throw invalidModel(
        model,
        "推理强度档位只能是 low、medium、high、xhigh、max",
      );
    }
  }
};

/** 链接 `gateway` 里模型表部分的形状（同后端 `validate_gateway_options` 对这三个键的规则） */
const validateLinkGateway = (link: Record<string, unknown>) => {
  const { defaultModel, models, modelOptions } = link;
  if (
    !isNil(defaultModel) &&
    (typeof defaultModel !== "string" || hasControl(defaultModel))
  ) {
    throw invalid("defaultModel");
  }
  if (!isNil(models)) {
    if (!Array.isArray(models)) throw invalid("models must be a list");
    for (const model of models) {
      if (typeof model !== "string") throw invalid("models must be strings");
      if (hasControl(model)) throw invalid("models");
    }
  }
  validateModelOptions(modelOptions);
};

const text = (value: unknown) =>
  typeof value === "string" && value.trim() ? value.trim() : undefined;

/**
 * Antigravity 卡的模型表（行 `gateway` 里的 `models`、`defaultModel`、`modelOptions`），一个模型
 * 都没有时为空对象。
 *
 * `link` 是链接 config 里的 `gateway`。默认模型依次取 `defaultModel`（URL 的 `model`）、
 * `gateway.defaultModel`、第一个模型，排到最前（表单里第一行就是默认）。Gemini 4 没写的上下文、
 * 思考等级等自动补上，和选预设一样，导入后就能切强度。
 */
export const agyModelTable = (
  link: unknown,
  defaultModel: string | undefined,
): Record<string, unknown> => {
  if (!isNil(link) && !isRecord(link)) {
    throw new Error("Antigravity config/gateway must be an object");
  }
  const gateway = isRecord(link) ? link : {};
  validateLinkGateway(gateway);

  const listed = Array.isArray(gateway.models) ? gateway.models : [];
  const ids: string[] = [];
  for (const id of [
    text(defaultModel) ?? text(gateway.defaultModel),
    ...listed.map(text),
  ]) {
    if (id && !ids.includes(id)) ids.push(id);
  }
  if (ids.length === 0) return {};

  const allOptions = isRecord(gateway.modelOptions) ? gateway.modelOptions : {};
  const options: Record<string, Record<string, unknown>> = {};
  for (const id of ids) {
    const given = Object.prototype.hasOwnProperty.call(allOptions, id)
      ? allOptions[id]
      : undefined;
    const own: Record<string, unknown> = {};
    if (isRecord(given)) {
      for (const key of AGY_MODEL_OPTION_KEYS) {
        if (!isNil(given[key])) own[key] = given[key];
      }
    }
    const known = agyGemini4ModelOptions(id);
    if (known) {
      // 上下文和输出上限互相有约束，链接写了任何一个就都按链接的
      const hasLimits = "maxTokens" in own || "maxOutputTokens" in own;
      for (const [key, value] of Object.entries(known)) {
        const limit = key === "maxTokens" || key === "maxOutputTokens";
        if (!(key in own || (limit && hasLimits))) own[key] = value;
      }
    }
    if (Object.keys(own).length > 0) options[id] = own;
  }
  return {
    models: ids,
    defaultModel: ids[0],
    ...(Object.keys(options).length > 0 ? { modelOptions: options } : {}),
  };
};

export interface AgyLinkModel {
  id: string;
  displayName?: string;
  /** 思考等级；没有就是不能切 */
  levels: string[];
}

/**
 * Antigravity 链接会导入的模型（确认框列出），默认模型在最前。规则同 `agyModelTable`；
 * `request.model` 要先经 `mergeDeepLinkConfig`，那时它就是默认模型。config 解不开或形状不对时
 * 合并阶段已经报错，这里只按能读到的显示。
 */
export const agyLinkModels = (
  gatewayConfig: unknown,
  model: string | undefined,
): AgyLinkModel[] => {
  let table: Record<string, unknown>;
  try {
    table = agyModelTable(
      isRecord(gatewayConfig) ? gatewayConfig : null,
      model,
    );
  } catch {
    table = agyModelTable(null, model);
  }
  const ids = (table.models as string[] | undefined) ?? [];
  const all = (table.modelOptions ?? {}) as Record<
    string,
    Record<string, unknown>
  >;
  return ids.map((id) => {
    const { displayName, effortVariants } = all[id] ?? {};
    return {
      id,
      ...(typeof displayName === "string" && displayName.trim()
        ? { displayName: displayName.trim() }
        : {}),
      levels: Array.isArray(effortVariants)
        ? effortVariants.filter(
            (level): level is string => typeof level === "string",
          )
        : [],
    };
  });
};
