import { describe, expect, it } from "vitest";
import {
  openclawProviderPresets,
  rebaseOpenClawSuggestedDefaults,
  savedOpenClawModelIds,
  type OpenClawSuggestedDefaults,
} from "@/config/openclawProviderPresets";

// 上游 add1c5ab
describe("rebaseOpenClawSuggestedDefaults with saved models", () => {
  it("registers the models saved in the form, keeping preset aliases", () => {
    const preset = openclawProviderPresets.find(
      (item) => item.name === "OpenRouter",
    );

    const defaults = rebaseOpenClawSuggestedDefaults(
      preset!.suggestedDefaults!,
      "my-or",
      ["anthropic/claude-sonnet-5.5", "stealth/ox-alpha"],
    );

    expect(defaults.modelCatalog).toEqual({
      "my-or/anthropic/claude-sonnet-5.5": { alias: "Sonnet" },
      "my-or/stealth/ox-alpha": {},
    });
    expect(defaults.model).toEqual({
      primary: "my-or/anthropic/claude-sonnet-5.5",
      fallbacks: [],
    });

    const kept = rebaseOpenClawSuggestedDefaults(
      preset!.suggestedDefaults!,
      "my-or",
      [
        "stealth/ox-alpha",
        "anthropic/claude-sonnet-5.5",
        "anthropic/claude-opus-5.5",
      ],
    );
    expect(kept.model).toEqual({
      primary: "my-or/anthropic/claude-opus-5.5",
      fallbacks: ["my-or/anthropic/claude-sonnet-5.5"],
    });
  });
});

describe("savedOpenClawModelIds", () => {
  it("keeps only the non-empty model ids that were saved", () => {
    expect(
      savedOpenClawModelIds(
        JSON.stringify({ models: [{ id: "a" }, { id: " " }, { name: "b" }] }),
      ),
    ).toEqual(["a"]);
    expect(savedOpenClawModelIds("{}")).toEqual([]);
    expect(savedOpenClawModelIds("null")).toEqual([]);
  });
});

describe("rebaseOpenClawSuggestedDefaults", () => {
  it("按实际 Provider Key 重写主模型、回退模型和模型目录", () => {
    const defaults: OpenClawSuggestedDefaults = {
      model: {
        primary: "builtin/model-a",
        fallbacks: ["builtin/model-b", "model-c"],
      },
      modelCatalog: {
        "builtin/model-a": { alias: "A" },
        "builtin/model-b": { alias: "B" },
      },
    };

    expect(rebaseOpenClawSuggestedDefaults(defaults, "custom-key")).toEqual({
      model: {
        primary: "custom-key/model-a",
        fallbacks: ["custom-key/model-b", "custom-key/model-c"],
      },
      modelCatalog: {
        "custom-key/model-a": { alias: "A" },
        "custom-key/model-b": { alias: "B" },
      },
    });
    expect(defaults.model?.primary).toBe("builtin/model-a");
  });
});
