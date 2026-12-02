import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  presetApiKeyLinkUrl,
  useApiKeyLink,
} from "@/components/providers/forms/hooks/useApiKeyLink";

type Props = Parameters<typeof useApiKeyLink>[0];
type Entries = Props["presetEntries"];

describe("presetApiKeyLinkUrl", () => {
  it("prefers apiKeyUrl and falls back to the website like the main form", () => {
    expect(
      presetApiKeyLinkUrl({
        category: "aggregator",
        apiKeyUrl: "https://hub.example/key",
        websiteUrl: "https://hub.example",
      }),
    ).toBe("https://hub.example/key");
    for (const category of ["cn_official", "aggregator", "third_party"]) {
      expect(
        presetApiKeyLinkUrl({
          category: category as "aggregator",
          websiteUrl: "https://hub.example",
        }),
      ).toBe("https://hub.example");
    }
    // 云服务商预设仍可用自带的控制台链接；本地、官方没有 apiKeyUrl 时不显示
    expect(
      presetApiKeyLinkUrl({
        category: "cloud_provider",
        apiKeyUrl: "https://cloud.example/keys",
        websiteUrl: "https://cloud.example",
      }),
    ).toBe("https://cloud.example/keys");
    expect(
      presetApiKeyLinkUrl({
        category: "local",
        websiteUrl: "https://local.example",
      }),
    ).toBe("");
    expect(
      presetApiKeyLinkUrl({
        category: "official",
        websiteUrl: "https://official.example",
      }),
    ).toBe("");
    expect(presetApiKeyLinkUrl(undefined)).toBe("");
  });
});

const claudePreset = (id: string, baseUrl: string, apiKeyUrl: string) =>
  ({
    id,
    preset: {
      name: id,
      websiteUrl: `https://${id}.example`,
      apiKeyUrl,
      category: "aggregator",
      settingsConfig: { env: { ANTHROPIC_BASE_URL: baseUrl } },
    },
  }) as unknown as Entries[number];

const render = (props: Partial<Props>) =>
  renderHook(() =>
    useApiKeyLink({
      appId: "claude",
      category: "aggregator",
      selectedPresetId: null,
      presetEntries: [],
      formWebsiteUrl: "",
      ...props,
    }),
  ).result.current;

describe("useApiKeyLink", () => {
  const entries = [
    claudePreset("hub", "https://hub.example.com", "https://hub.example/key"),
    claudePreset(
      "other",
      "https://other.example.com/api",
      "https://other.example/key",
    ),
  ];

  it("edit mode finds the preset by base URL and links its apiKeyUrl", () => {
    const link = render({
      presetEntries: entries,
      formBaseUrl: "  HTTPS://hub.example.com/ ",
      formWebsiteUrl: "https://my-note.example",
    });
    expect(link.shouldShowApiKeyLink).toBe(true);
    expect(link.websiteUrl).toBe("https://hub.example/key");
    // 只返回链接，不再带赞助 / 推广字段
    expect(Object.keys(link).sort()).toEqual([
      "shouldShowApiKeyLink",
      "websiteUrl",
    ]);
  });

  it("falls back to the website field when no preset matches", () => {
    const link = render({
      presetEntries: entries,
      formBaseUrl: "https://unknown.example.com",
      formWebsiteUrl: "https://my-note.example",
    });
    expect(link.websiteUrl).toBe("https://my-note.example");
  });

  it("does not guess when presets sharing the address link to different pages", () => {
    const link = render({
      presetEntries: [
        ...entries,
        claudePreset(
          "hub-plan",
          "https://hub.example.com",
          "https://hub.example/plan",
        ),
      ],
      formBaseUrl: "https://hub.example.com",
      formWebsiteUrl: "https://my-note.example",
    });
    expect(link.websiteUrl).toBe("https://my-note.example");
  });

  it("presets sharing both the address and the link still resolve", () => {
    const link = render({
      presetEntries: [
        ...entries,
        claudePreset(
          "hub-2",
          "https://hub.example.com",
          "https://hub.example/key",
        ),
      ],
      formBaseUrl: "https://hub.example.com",
      formWebsiteUrl: "https://my-note.example",
    });
    expect(link.websiteUrl).toBe("https://hub.example/key");
  });

  it("a selected preset still wins over the base URL lookup", () => {
    const link = render({
      presetEntries: entries,
      selectedPresetId: "other",
      formBaseUrl: "https://hub.example.com",
    });
    expect(link.websiteUrl).toBe("https://other.example/key");
  });

  it("reads each app's preset address from its own field", () => {
    const codex = render({
      appId: "codex",
      presetEntries: [
        {
          id: "codex-0",
          preset: {
            name: "Hub",
            websiteUrl: "https://hub.example",
            apiKeyUrl: "https://hub.example/codex-key",
            category: "aggregator",
            auth: {},
            config:
              'model_provider = "custom"\n\n[model_providers.custom]\nbase_url = "https://hub.example.com/v1"\n',
          },
        } as unknown as Entries[number],
      ],
      formBaseUrl: "https://hub.example.com/v1",
    });
    expect(codex.websiteUrl).toBe("https://hub.example/codex-key");

    const desktop = render({
      appId: "claude-desktop",
      presetEntries: [
        {
          id: "claude-desktop-0",
          preset: {
            name: "Hub",
            websiteUrl: "https://hub.example",
            apiKeyUrl: "https://hub.example/desktop-key",
            category: "aggregator",
            baseUrl: "https://hub.example.com",
          },
        } as unknown as Entries[number],
      ],
      formBaseUrl: "https://hub.example.com",
    });
    expect(desktop.websiteUrl).toBe("https://hub.example/desktop-key");
  });
});
