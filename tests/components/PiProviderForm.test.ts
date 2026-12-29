import type { TFunction } from "i18next";
import { describe, expect, it } from "vitest";
import { mergePiProviderSettings } from "@/components/providers/forms/PiProviderForm";
import {
  piModelIssues,
  type PiModelRow,
} from "@/components/providers/forms/helpers/piModelIssues";
import { piProviderPresets } from "@/config/piProviderPresets";

const t = ((key: string) => key) as unknown as TFunction;
const issuesOf = (models: readonly PiModelRow[], initialModels = models) =>
  piModelIssues(t, models, {
    canSkipModels: false,
    initialModels: initialModels === models ? [] : initialModels,
    checkThinking: true,
  }).map(({ field, message }) => [field, message]);

const model = {
  id: "model-a",
  name: "Model A",
  reasoning: true,
  input: ["text", "image"],
  contextWindow: 200000,
  maxTokens: 32000,
  thinkingLevelMap: { off: null, high: "high" },
  futureModelField: { keep: true },
};

describe("Pi Provider 配置", () => {
  it("合并结构化字段时保留未知字段和稀疏思考映射", () => {
    const result = mergePiProviderSettings(
      {
        futureProviderField: { keep: true },
        headers: { Old: "remove" },
      },
      {
        name: " Example ",
        baseUrl: " https://api.example.com/v1 ",
        apiKey: "secret",
        api: "openai-responses",
        headers: { Authorization: "Bearer test" },
        models: [model],
      },
    );

    expect(result).toMatchObject({
      name: "Example",
      baseUrl: "https://api.example.com/v1",
      futureProviderField: { keep: true },
      headers: { Authorization: "Bearer test" },
      models: [model],
    });
    expect((result.models as (typeof model)[])[0].thinkingLevelMap).toEqual({
      off: null,
      high: "high",
    });
  });

  it("地址和 Key 留空时不写进配置；编辑时不补本来没有的字段", () => {
    const fields = {
      name: "Example",
      baseUrl: " ",
      apiKey: "",
      api: "openai-completions",
      headers: {},
      models: [],
    };
    expect(
      mergePiProviderSettings({ baseUrl: "old", keep: 1 }, fields),
    ).toEqual({
      keep: 1,
      name: "Example",
      api: "openai-completions",
      models: [],
    });
    expect(
      mergePiProviderSettings({ keep: 1 }, fields, { keepPartial: true }),
    ).toEqual({ keep: 1 });
  });

  it("逐项指出缺少的模型字段和非法 thinkingLevelMap", () => {
    expect(issuesOf([{ id: "incomplete" }])).toEqual([
      ["pi-model-name-0", "pi.form.modelNameRequired"],
      ["pi-model-contextWindow-0", "pi.form.positiveNumberRequired"],
      ["pi-model-maxTokens-0", "pi.form.positiveNumberRequired"],
    ]);
    for (const thinkingLevelMap of [{ high: 1 }, { turbo: "turbo" }]) {
      expect(issuesOf([{ ...model, thinkingLevelMap }])).toEqual([
        ["pi-model-thinking-0", "pi.form.thinkingLevelMapInvalid"],
      ]);
    }
    expect(issuesOf([model])).toEqual([]);
    expect(issuesOf([])).toEqual([["pi-add-model", "opencode.modelsRequired"]]);
  });

  it("导入时就没写的字段不要求补，新加的行仍要填全", () => {
    const imported = { id: "imported" };
    expect(issuesOf([imported], [{ ...imported }])).toEqual([]);
    expect(
      issuesOf([imported, { id: "added", name: "Added" }], [{ ...imported }]),
    ).toEqual([
      ["pi-model-contextWindow-1", "pi.form.positiveNumberRequired"],
      ["pi-model-maxTokens-1", "pi.form.positiveNumberRequired"],
    ]);
  });

  it("上游 Pi 预设目录的每个模型都能通过表单校验", () => {
    for (const preset of piProviderPresets) {
      expect(
        issuesOf(
          preset.settingsConfig.models as unknown as readonly PiModelRow[],
        ),
        preset.providerKey,
      ).toEqual([]);
    }
  });
});
