import { describe, expect, it } from "vitest";
import { parse as parseToml } from "smol-toml";
import {
  buildGrokBuildConfig,
  extractGrokBuildBaseUrl,
  hasDefaultGrokModelTable,
  parseGrokBuildConfig,
  updateGrokBuildConfig,
  validateGrokBuildConfigSyntax,
} from "@/utils/grokBuildConfig";

describe("Grok Build config", () => {
  it("构建并回读供应商 TOML", () => {
    const config = buildGrokBuildConfig({
      model: "client-profile",
      upstreamModel: "grok-4.5",
      baseUrl: "https://relay.example.com/v1",
      name: 'Relay "A"',
      apiKey: "secret",
      apiBackend: "responses",
      contextWindow: 500000,
    });

    expect(parseGrokBuildConfig(config)).toEqual({
      model: "client-profile",
      upstreamModel: "grok-4.5",
      baseUrl: "https://relay.example.com/v1",
      name: 'Relay "A"',
      apiKey: "secret",
      envKey: "",
      apiBackend: "responses",
      contextWindow: 500000,
    });
    expect(extractGrokBuildBaseUrl(config)).toBe(
      "https://relay.example.com/v1",
    );
    expect(hasDefaultGrokModelTable(config)).toBe(true);
  });

  it("更新时保留 env_key 与无关配置，并移除旧档位", () => {
    const original = `[models]
default = "old-profile"

[model."old-profile"]
model = "grok-4.5"
base_url = "https://api.example.com/v1"
name = "Relay"
env_key = "XAI_API_KEY"
api_backend = "responses"
context_window = 500000

[mcp.servers.demo]
command = "demo"
`;
    const updated = updateGrokBuildConfig(original, {
      ...parseGrokBuildConfig(original),
      model: "new-profile",
      baseUrl: "https://updated.example.com/v1",
    });
    const parsed = parseToml(updated) as Record<string, any>;

    expect(parsed.model["new-profile"].env_key).toBe("XAI_API_KEY");
    expect(parsed.model["new-profile"]).not.toHaveProperty("api_key");
    expect(parsed.model).not.toHaveProperty("old-profile");
    expect(parsed.mcp.servers.demo.command).toBe("demo");
  });

  it("默认模型表真的存在时才算找到", () => {
    expect(hasDefaultGrokModelTable("")).toBe(false);
    expect(hasDefaultGrokModelTable("[models")).toBe(false);
    expect(hasDefaultGrokModelTable('[models]\ndefault = "missing"\n')).toBe(
      false,
    );
    expect(
      hasDefaultGrokModelTable('[models]\ndefault = "a"\n\n[model.a]\n'),
    ).toBe(true);
  });

  it("解析不了的配置原样返回，不从空文档重写", () => {
    const broken = '[ui]\ntheme = "dark"\n[models';
    expect(
      updateGrokBuildConfig(broken, {
        ...parseGrokBuildConfig(undefined),
        baseUrl: "https://api.example.com/v1",
      }),
    ).toBe(broken);
  });

  it("官方条目只校验 TOML 语法", () => {
    expect(validateGrokBuildConfigSyntax("")).toBeNull();
    expect(validateGrokBuildConfigSyntax('[ui]\ntheme = "dark"\n')).toBeNull();
    expect(validateGrokBuildConfigSyntax("[models")).not.toBeNull();
    expect(validateGrokBuildConfigSyntax("not = [valid")).not.toBeNull();
  });
});
