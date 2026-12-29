import { describe, expect, it } from "vitest";
import {
  STEPCODE_API_FORMATS,
  stepcodeProviderPresets,
} from "./stepcodeProviderPresets";

describe("stepcodeProviderPresets", () => {
  it("只提供 Step Code 认的三种接口格式", () => {
    expect(STEPCODE_API_FORMATS).toEqual([
      "openai-completions",
      "openai-responses",
      "anthropic-messages",
    ]);
    expect(stepcodeProviderPresets.length).toBeGreaterThanOrEqual(50);
    for (const preset of stepcodeProviderPresets) {
      expect(STEPCODE_API_FORMATS).toContain(preset.settingsConfig.api);
    }
    for (const format of STEPCODE_API_FORMATS) {
      expect(
        stepcodeProviderPresets.some(
          (preset) => preset.settingsConfig.api === format,
        ),
      ).toBe(true);
    }
  });

  it("包含 OpenAI API（openai-responses）", () => {
    const openai = stepcodeProviderPresets.find(
      (preset) => preset.name === "OpenAI API",
    );
    expect(openai?.settingsConfig.api).toBe("openai-responses");
    expect(openai?.settingsConfig.baseUrl).toBe("https://api.openai.com/v1");
  });

  it("不用保留标识 step，各预设的标识不重复", () => {
    const keys = new Set<string>();
    for (const preset of stepcodeProviderPresets) {
      const normalized = preset.providerKey.trim().toLowerCase();
      expect(normalized).not.toBe("step");
      expect(keys.has(normalized)).toBe(false);
      keys.add(normalized);
    }

    for (const [name, providerKey] of [
      ["StepFun", "cc-switch-step-fun"],
      ["StepFun en", "cc-switch-step-fun-en"],
      ["StepFun Step Plan", "cc-switch-step-fun-step-plan"],
      ["OpenAI API", "cc-switch-openai-api"],
      ["Kimi", "cc-switch-kimi"],
      ["Kimi For Coding", "cc-switch-kimi-for-coding"],
    ] as const) {
      expect(
        stepcodeProviderPresets.some(
          (preset) =>
            preset.name === name && preset.providerKey === providerKey,
        ),
        name,
      ).toBe(true);
    }
  });
});
