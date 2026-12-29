import type { TFunction } from "i18next";
import { isPiThinkingLevelMap } from "@/config/piThinkingProfiles";
import { modelIssues, type FormIssue } from "./formIssues";

export type PiModelRow = Record<string, unknown>;

/** 「添加模型」按钮与「模型 JSON」编辑框的元素 id */
export const PI_ADD_MODEL = "pi-add-model";
export const PI_MODELS_JSON = "pi-models-json";

export const piModelField = (
  index: number,
  kind: "id" | "name" | "contextWindow" | "maxTokens" | "thinking",
) => `pi-model-${kind}-${index}`;

/** 模型 JSON 读成行；不是对象数组时返回 null。 */
export function parsePiModels(value: string): PiModelRow[] | null {
  try {
    const parsed: unknown = JSON.parse(value);
    return Array.isArray(parsed) &&
      parsed.every(
        (item) => item && typeof item === "object" && !Array.isArray(item),
      )
      ? (parsed as PiModelRow[])
      : null;
  } catch {
    return null;
  }
}

const hasOwn = (value: object, key: string) =>
  Object.prototype.hasOwnProperty.call(value, key);
const text = (value: unknown) => (typeof value === "string" ? value : "");
const openDetails = (field: string) => {
  const details = document.getElementById(field)?.closest("details");
  if (details) details.open = true;
};

/** 「模型 JSON」收在折叠区里，读不通时先展开 */
export const piModelsJsonIssue: FormIssue = {
  field: PI_MODELS_JSON,
  message: "",
  reveal: () => openDetails(PI_MODELS_JSON),
};

/**
 * Pi / Oh My Pi 的模型行。从实际配置导入的模型可以只写几个字段（缺的由 Pi 补），
 * `initialModels` 里原本就没有的字段不要求补上；其余的行都要填全。
 */
export function piModelIssues(
  t: TFunction,
  models: readonly PiModelRow[],
  {
    canSkipModels,
    initialModels,
    checkThinking,
  }: {
    canSkipModels: boolean;
    initialModels: readonly PiModelRow[];
    /** thinkingLevelMap 是 Pi 独有的字段，omp 保存时会去掉 */
    checkThinking: boolean;
  },
): FormIssue[] {
  if (models.length === 0 && canSkipModels) return [];
  const idIssues = modelIssues(
    t,
    PI_ADD_MODEL,
    models.map((model, index) => ({
      field: piModelField(index, "id"),
      id: text(model.id),
    })),
    // Pi 把模型 ID 当成不透明的字符串，去掉空格就成了另一个模型
    { exactIds: true },
  );
  if (models.length === 0) return idIssues;

  return models.flatMap((model, index): FormIssue[] => {
    // 改了 ID 的行按位置认：行数没变时还是原来那一行
    const imported =
      initialModels.find(({ id }) => id === model.id) ??
      (models.length === initialModels.length
        ? initialModels[index]
        : undefined);
    const required = (key: string) =>
      hasOwn(model, key) || !imported || hasOwn(imported, key);
    const limitIssue = (
      key: "contextWindow" | "maxTokens",
      label: string,
    ): FormIssue[] => {
      const value = model[key];
      return !required(key) ||
        (typeof value === "number" && Number.isFinite(value) && value > 0)
        ? []
        : [
            {
              field: piModelField(index, key),
              message: t("pi.form.positiveNumberRequired", { label }),
            },
          ];
    };
    const thinkingField = piModelField(index, "thinking");
    return [
      ...idIssues.filter(({ field }) => field === piModelField(index, "id")),
      ...(required("name") && !text(model.name).trim()
        ? [
            {
              field: piModelField(index, "name"),
              message: t("pi.form.modelNameRequired"),
            },
          ]
        : []),
      ...limitIssue(
        "contextWindow",
        t("providerForm.tokenLimits.contextWindow"),
      ),
      ...limitIssue("maxTokens", t("providerForm.tokenLimits.maxOutputTokens")),
      ...(checkThinking &&
      hasOwn(model, "thinkingLevelMap") &&
      !isPiThinkingLevelMap(model.thinkingLevelMap)
        ? [
            {
              field: thinkingField,
              message: t("pi.form.thinkingLevelMapInvalid"),
              live: true,
              reveal: () => openDetails(thinkingField),
            },
          ]
        : []),
    ];
  });
}
