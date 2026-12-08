import { describe, expect, it } from "vitest";
import { parse as parseToml } from "smol-toml";
import { codexProviderPresets } from "@/config/codexProviderPresets";

describe("Codex provider presets", () => {
  it("never route the API key through env_key (#429)", () => {
    // env_key 让 Codex 去读环境变量，表单里填的 Key 不会被写成
    // experimental_bearer_token，用户只能每个终端手动 export。
    for (const preset of codexProviderPresets) {
      const parsed = parseToml(preset.config) as {
        model_providers?: Record<string, { env_key?: unknown }>;
      };
      for (const table of Object.values(parsed.model_providers ?? {})) {
        expect(table.env_key, preset.name).toBeUndefined();
      }
    }
  });
});
