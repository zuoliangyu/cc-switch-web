import { describe, expect, it } from "vitest";
import { codebuddyProviderPresets } from "@/config/codebuddyProviderPresets";
import { workbuddyProviderPresets } from "@/config/workbuddyProviderPresets";
import { zcodeProviderPresets } from "@/config/zcodeProviderPresets";

/** 手写的可以换型号或协议；其余和 WorkBuddy 一致。 */
const ZCODE_HAND_WRITTEN = new Set([
  "DeepSeek",
  "MiniMax",
  "MiniMax Pay-as-you-go",
  "Xiaomi MiMo",
  "ModelGo",
  "DeepRouter",
  "OpenKodo",
  "OpenDesign",
]);
const CODEBUDDY_HAND_WRITTEN = new Set([
  "DeepSeek",
  "Xiaomi MiMo",
  "ModelGo",
  "DeepRouter",
  "OpenKodo",
  "OpenDesign",
]);
/** 同一家同一套餐在目标应用里已经有了，只是名字不同。 */
const ZCODE_SAME = {
  Kimi: "Moonshot Kimi",
  "Zhipu GLM": "BigModel API Key",
  "Zhipu GLM en": "Z.ai API Key",
  "StepFun Step Plan": "StepFun",
};
const CODEBUDDY_SAME = { Longcat: "LongCat", "StepFun Step Plan": "StepFun" };

// 上游只给赞助商派生；Web 不区分赞助商，WorkBuddy 有的 Chat 预设全部派生
describe("ZCode 和 CodeBuddy 从 WorkBuddy 的 Chat 预设派生", () => {
  it("WorkBuddy 有的每一家在两个应用里都能找到", () => {
    const missing = (
      presets: { name: string }[],
      same: Record<string, string>,
    ) => {
      const names = new Set(presets.map((preset) => preset.name));
      return workbuddyProviderPresets
        .map(({ name }) => same[name] ?? name)
        .filter((name) => !names.has(name));
    };
    expect(missing(zcodeProviderPresets, ZCODE_SAME)).toEqual([]);
    expect(missing(codebuddyProviderPresets, CODEBUDDY_SAME)).toEqual([]);
  });

  it.each([
    ["ZCode", zcodeProviderPresets, Object.keys(ZCODE_SAME)],
    ["CodeBuddy", codebuddyProviderPresets, Object.keys(CODEBUDDY_SAME)],
  ] as const)("%s 里同一家只出现一次", (_app, presets, replaced) => {
    const names = presets.map((preset) => preset.name.toLowerCase());
    expect(names.filter((name, i) => names.indexOf(name) !== i)).toEqual([]);
    const exact = new Set(presets.map((preset) => preset.name));
    expect(replaced.filter((name) => exact.has(name))).toEqual([]);
  });

  it("地址、模型和上限与 WorkBuddy 相同，协议是 Chat Completions", () => {
    let zcodeChecked = 0;
    let codebuddyChecked = 0;
    for (const {
      name,
      apiKeyUrl,
      settingsConfig,
    } of workbuddyProviderPresets) {
      if (!ZCODE_HAND_WRITTEN.has(name) && !(name in ZCODE_SAME)) {
        const zcode = zcodeProviderPresets.find((p) => p.name === name)!;
        expect(zcode.apiKeyUrl, name).toBe(apiKeyUrl);
        expect(zcode.settingsConfig.kind, name).toBe("openai-compatible");
        expect(
          `${zcode.settingsConfig.options?.baseURL}/chat/completions`,
          name,
        ).toBe(settingsConfig.url);
        const models = zcode.settingsConfig.models ?? {};
        // 数字开头的 id 会被对象提前，只比内容
        expect(Object.keys(models).sort(), name).toEqual(
          settingsConfig.models.map((model) => model.id).sort(),
        );
        for (const model of settingsConfig.models) {
          expect(models[model.id].name, `${name}/${model.id}`).toBeTruthy();
          expect(models[model.id].limit?.context).toBe(model.maxInputTokens);
          expect(models[model.id].limit?.output).toBe(model.maxOutputTokens);
        }
        zcodeChecked++;
      }

      if (!CODEBUDDY_HAND_WRITTEN.has(name) && !(name in CODEBUDDY_SAME)) {
        const codebuddy = codebuddyProviderPresets.find(
          (p) => p.name === name,
        )!;
        const [model] = settingsConfig.models;
        expect(codebuddy.apiKeyUrl, name).toBe(apiKeyUrl);
        expect(codebuddy.providerKey, name).toBe(model.id);
        expect(codebuddy.settingsConfig, name).toMatchObject({
          vendor: name,
          url: settingsConfig.url,
          apiKey: "",
          supportsToolCall: true,
          supportsImages: model.supportsImages,
          supportsReasoning: model.supportsReasoning,
        });
        expect(codebuddy.settingsConfig.maxInputTokens, name).toBe(
          model.maxInputTokens,
        );
        expect(codebuddy.settingsConfig.maxOutputTokens, name).toBe(
          model.maxOutputTokens,
        );
        codebuddyChecked++;
      }
    }
    expect(zcodeChecked).toBeGreaterThan(100);
    expect(codebuddyChecked).toBeGreaterThan(100);
  });

  it("后端不收 0：没有核对过上限的模型不写这个字段", () => {
    for (const { name, settingsConfig } of codebuddyProviderPresets) {
      for (const field of ["maxInputTokens", "maxOutputTokens"] as const) {
        if (field in settingsConfig)
          expect(settingsConfig[field], `${name} ${field}`).toBeGreaterThan(0);
      }
    }
  });

  it("只有官方登录卡是 official，自定义模板排最后", () => {
    expect(
      codebuddyProviderPresets
        .filter((preset) => preset.category === "official")
        .map((preset) => preset.name),
    ).toEqual(["WorkBuddy Code Official"]);
    expect(
      zcodeProviderPresets.filter((preset) => preset.category === "official"),
    ).toEqual([]);
    expect(zcodeProviderPresets.at(-1)?.isCustomTemplate).toBe(true);
  });

  it("OpenModel 没有 Chat 接口：ZCode 走 Responses，CodeBuddy 不提供", () => {
    const preset = zcodeProviderPresets.find((p) => p.name === "OpenModel");
    expect(preset?.settingsConfig.kind).toBe("openai");
    expect(codebuddyProviderPresets.map((p) => p.name)).not.toContain(
      "OpenModel",
    );
  });

  it("同一厂商的每个版本都分得清", () => {
    for (const presets of [zcodeProviderPresets, codebuddyProviderPresets]) {
      const labels = new Map<string, string[]>();
      for (const { family, planKey, regionKey } of presets) {
        if (!family || family === "sudocode") continue;
        const label = `${planKey ?? ""}/${regionKey ?? ""}`;
        labels.set(family, [...(labels.get(family) ?? []), label]);
      }
      for (const [family, list] of labels) {
        expect(new Set(list).size, `${family}: ${list}`).toBe(list.length);
      }
    }
  });
});
