import { describe, expect, it } from "vitest";
import { normalizeCodexCatalogModelsForSave } from "@/components/providers/forms/ProviderForm";
import {
  mapCodexCatalogModelForForm,
  migrateLegacyOfficialSpeedTiers,
} from "@/components/providers/forms/hooks/useCodexConfigState";

describe("ProviderForm Codex catalog helpers", () => {
  it("归一化目录并移除空模型和重复模型", () => {
    expect(
      normalizeCodexCatalogModelsForSave([
        { model: " deepseek-v4-flash ", displayName: " DeepSeek " },
        { model: "deepseek-v4-flash", displayName: "Duplicate" },
        { model: "", displayName: "Empty" },
        { model: "kimi-k2", contextWindow: "128000 tokens" },
      ]),
    ).toEqual([
      { model: "deepseek-v4-flash", displayName: "DeepSeek" },
      { model: "kimi-k2", contextWindow: 128000 },
    ]);
  });

  it("保留原生 Responses 的隐藏能力字段", () => {
    expect(
      normalizeCodexCatalogModelsForSave([
        {
          model: "MiniMax-M3",
          supportsParallelToolCalls: true,
          inputModalities: ["text", "image"],
          baseInstructions: "  You are Codex based on MiniMax-M3.  ",
        },
        {
          model: "mimo-v2.5-pro",
          supportsParallelToolCalls: false,
          inputModalities: [],
          baseInstructions: "   ",
        },
      ]),
    ).toEqual([
      {
        model: "MiniMax-M3",
        supportsParallelToolCalls: true,
        inputModalities: ["text", "image"],
        baseInstructions: "You are Codex based on MiniMax-M3.",
      },
      { model: "mimo-v2.5-pro", supportsParallelToolCalls: false },
    ]);
  });

  it("round-trips per-model Fast and Lite flags without affecting other rows", () => {
    const stored = [
      { model: "fast-lite", fast: true, lite: true },
      { model: "disabled", fast: false, lite: false },
      { model: "legacy" },
    ];
    expect(
      normalizeCodexCatalogModelsForSave(
        stored.map(mapCodexCatalogModelForForm),
      ),
    ).toEqual(stored);
  });

  it("round-trips the per-model tool mode and drops unknown values", () => {
    const save = (models: unknown[]) =>
      normalizeCodexCatalogModelsForSave(
        models.map(mapCodexCatalogModelForForm),
      );
    const stored = [
      { model: "gemini", toolMode: "code_mode_only" },
      { model: "gpt-6-sol", toolMode: "direct" },
      { model: "unset" },
    ];
    expect(save(stored)).toEqual(stored);
    expect(
      save([
        { model: "snake", tool_mode: "code_mode_only" },
        { model: "unknown", toolMode: "code_mode" },
      ]),
    ).toEqual([
      { model: "snake", toolMode: "code_mode_only" },
      { model: "unknown" },
    ]);
  });

  // 卡上旧的「保留官方 Fast 档」换成逐行 Fast：只补没单独设过的 GPT 模型。
  it("turns the legacy card Fast switch into per-model Fast on GPT rows", () => {
    const rows = [
      { model: "gpt-6-sol" },
      { model: "openai/gpt-5.5" },
      { model: "gpt-6", fast: false },
      { model: "glm-5" },
    ];
    expect(migrateLegacyOfficialSpeedTiers(rows, true)).toEqual([
      { model: "gpt-6-sol", fast: true },
      { model: "openai/gpt-5.5", fast: true },
      { model: "gpt-6", fast: false },
      { model: "glm-5" },
    ]);
    expect(migrateLegacyOfficialSpeedTiers(rows, false)).toBe(rows);
  });

  it("ignores non-boolean tier values", () => {
    const stored = [
      { model: "invalid", fast: "true", lite: "false" },
      { model: "absent", fast: 1, lite: null },
    ];
    expect(
      normalizeCodexCatalogModelsForSave(
        stored.map(mapCodexCatalogModelForForm),
      ),
    ).toEqual([{ model: "invalid" }, { model: "absent" }]);
  });
});
