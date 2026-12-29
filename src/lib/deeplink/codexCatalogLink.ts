/**
 * Codex 供应商链接附带的模型目录（上游 `fa97fce7d`，后端 `deeplink/codex_link.rs` 的 `model_catalog` /
 * `default_reasoning_effort`；Web 的深链接导入在前端，按行为改写到这里）。
 *
 * 链接是不可信输入：`config.modelCatalog.models` 只收展示名和模型能力声明（上下文窗口、模态、
 * 并行工具调用、思考等级），形状不对就报错；`baseInstructions` 会覆盖系统提示词，确认框里又看不到，
 * 不从链接导入。确认框和保存用同一个函数，看到的就是存下来的。
 */
import type { CodexCatalogModel } from "@/types";

/** 从低到高；保存和显示都按这个顺序 */
const REASONING_EFFORTS = [
  "none",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
  "ultra",
];

const INPUT_MODALITIES = ["text", "image", "audio"];

/** 聚合给 Codex 用的模型名前缀，供应商自己的模型不能占用 */
const RESERVED_PREFIX = "ccs-";

export interface CodexLinkCatalog {
  /** 归一化后的模型，默认模型在最前，至少一个 */
  models: CodexCatalogModel[];
  defaultModel: string;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);

const isNil = (value: unknown) => value === undefined || value === null;

const invalid = (what: string) => new Error(`Codex 模型目录无效：${what}`);

/** 单行文本：是字符串，且不含控制字符（Unicode Cc） */
const singleLine = (value: unknown, what: string): string => {
  if (typeof value !== "string") throw invalid(`${what} 必须是字符串`);
  if (/\p{Cc}/u.test(value)) throw invalid(`${what} 不能包含控制字符`);
  return value.trim();
};

const parseEntry = (item: unknown): CodexCatalogModel => {
  if (!isRecord(item)) throw invalid("models 的每一项必须是对象");
  const model = singleLine(item.model, "model");
  if (!model) throw invalid("model 不能为空");
  if (model.startsWith(RESERVED_PREFIX)) {
    throw invalid(`模型 ${model} 用了保留前缀 ${RESERVED_PREFIX}`);
  }
  const fail = (what: string) => invalid(`模型 ${model} 的 ${what}`);
  const row: CodexCatalogModel = { model };

  const displayName = item.displayName ?? item.display_name;
  if (!isNil(displayName)) {
    const name = singleLine(displayName, "displayName");
    if (name) row.displayName = name;
  }

  const contextWindow = item.contextWindow ?? item.context_window;
  if (!isNil(contextWindow)) {
    if (
      typeof contextWindow !== "number" ||
      !Number.isSafeInteger(contextWindow) ||
      contextWindow <= 0
    ) {
      throw fail("contextWindow 必须是正整数");
    }
    row.contextWindow = contextWindow;
  }

  const parallel =
    item.supportsParallelToolCalls ?? item.supports_parallel_tool_calls;
  if (!isNil(parallel)) {
    if (typeof parallel !== "boolean") {
      throw fail("supportsParallelToolCalls 必须是布尔值");
    }
    row.supportsParallelToolCalls = parallel;
  }

  /** 字符串数组：不能为空，每一项都要在 `allowed` 里，重复的只留一个 */
  const list = (value: unknown, what: string, allowed: string[]) => {
    if (!Array.isArray(value)) throw fail(`${what} 必须是数组`);
    const items = value.map((entry) => singleLine(entry, what));
    const unknown = items.find((entry) => !allowed.includes(entry));
    if (unknown !== undefined) throw fail(`${what} 不支持 ${unknown}`);
    if (items.length === 0) throw fail(`${what} 不能为空`);
    return [...new Set(items)];
  };

  const modalities = item.inputModalities ?? item.input_modalities;
  if (!isNil(modalities)) {
    row.inputModalities = list(modalities, "inputModalities", INPUT_MODALITIES);
  }

  const levels = item.reasoningLevels ?? item.reasoning_levels;
  if (!isNil(levels)) {
    const declared = list(levels, "reasoningLevels", REASONING_EFFORTS);
    row.reasoningLevels = REASONING_EFFORTS.filter((effort) =>
      declared.includes(effort),
    );
  }

  const defaultLevel =
    item.defaultReasoningLevel ?? item.default_reasoning_level;
  if (!isNil(defaultLevel)) {
    const level = singleLine(defaultLevel, "defaultReasoningLevel");
    if (level) {
      if (!REASONING_EFFORTS.includes(level)) {
        throw fail(`defaultReasoningLevel 不支持 ${level}`);
      }
      if (row.reasoningLevels && !row.reasoningLevels.includes(level)) {
        throw fail(`defaultReasoningLevel ${level} 不在 reasoningLevels 里`);
      }
      row.defaultReasoningLevel = level;
    }
  }
  return row;
};

/**
 * 校验并归一化链接 JSON `config.modelCatalog`。没带、或没有任何模型时返回 null；形状不对时抛错。
 *
 * `explicitDefault`（URL 的 `model` 或内嵌 config.toml 的 `model`）排到第一行，和表单保存的规则
 * 一致；目录里没有它时补一行。
 */
export const codexLinkCatalog = (
  raw: unknown,
  explicitDefault: string | undefined,
): CodexLinkCatalog | null => {
  if (isNil(raw)) return null;
  if (!isRecord(raw)) throw invalid("modelCatalog 必须是对象");
  if (!Array.isArray(raw.models)) {
    throw invalid("modelCatalog.models 必须是数组");
  }

  const models: CodexCatalogModel[] = [];
  for (const item of raw.models) {
    const row = parseEntry(item);
    if (!models.some((existing) => existing.model === row.model)) {
      models.push(row);
    }
  }

  if (explicitDefault?.trim()) {
    const id = singleLine(explicitDefault, "model");
    if (id.startsWith(RESERVED_PREFIX)) {
      throw invalid(`模型 ${id} 用了保留前缀 ${RESERVED_PREFIX}`);
    }
    const index = models.findIndex((row) => row.model === id);
    if (index > 0) {
      models.unshift(...models.splice(index, 1));
    } else if (index < 0 && models.length > 0) {
      models.unshift({ model: id });
    }
  }

  return models.length > 0 ? { models, defaultModel: models[0].model } : null;
};

/**
 * 没附带 config.toml 时写进行的 `model_reasoning_effort`。它会盖过目录里每个模型自己的默认等级，
 * 所以按默认模型来：声明了默认等级就用它；没声明时沿用 `high`，档位里没有 `high` 就用最高一档。
 */
export const codexLinkReasoningEffort = (
  catalog: CodexLinkCatalog | null,
): string => {
  const row = catalog?.models[0];
  if (row?.defaultReasoningLevel) return row.defaultReasoningLevel;
  const levels = row?.reasoningLevels;
  if (!levels?.length || levels.includes("high")) return "high";
  return levels[levels.length - 1];
};

/**
 * 确认框列出的模型。`request.model` 要先经 `mergeDeepLinkConfig`，那时它就是默认模型；形状不对时
 * 合并阶段已经报错，保存时也会再次拒绝，这里不列。
 */
export const codexLinkModels = (
  raw: unknown,
  model: string | undefined,
): CodexCatalogModel[] => {
  try {
    return codexLinkCatalog(raw, model)?.models ?? [];
  } catch {
    return [];
  }
};
