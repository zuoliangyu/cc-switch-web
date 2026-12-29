import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { ProviderForm } from "@/components/providers/forms/ProviderForm";
import { createTestQueryClient } from "../utils/testQueryClient";

vi.mock("@/components/JsonEditor", () => ({
  default: ({ value }: { value: string }) => (
    <textarea readOnly value={value} />
  ),
}));

vi.mock("@/components/providers/forms/hooks", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("@/components/providers/forms/hooks")>();
  const signedOut = {
    isAuthenticated: false,
    isStatusSuccess: true,
    accounts: [],
  };
  return {
    ...actual,
    useCopilotAuth: () => signedOut,
    useCodexOauth: () => signedOut,
    useXaiOauth: () => signedOut,
  };
});

function renderForm(appId: "agy" | "gemini") {
  const onSubmit = vi.fn();
  const view = render(
    <QueryClientProvider client={createTestQueryClient()}>
      <ProviderForm
        appId={appId}
        submitLabel="save-provider"
        onSubmit={onSubmit}
        onCancel={vi.fn()}
      />
    </QueryClientProvider>,
  );
  return { onSubmit, ...view };
}

const presetButtons = (name: string) =>
  screen
    .getAllByRole("button")
    .filter(
      (button) =>
        button.querySelector("span.truncate")?.textContent?.trim() === name,
    );

async function savePreset(appId: "agy" | "gemini", name: string) {
  const { onSubmit, unmount } = renderForm(appId);
  const matches = presetButtons(name);
  expect(matches, `预设按钮「${name}」应唯一`).toHaveLength(1);
  fireEvent.click(matches[0]);
  const keyInput = await waitFor(() => {
    const input = document.getElementById("apiKey");
    expect(input).not.toBeNull();
    return input!;
  });
  fireEvent.change(keyInput, { target: { value: "fixture-key" } });
  fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
  await waitFor(() => expect(onSubmit).toHaveBeenCalledOnce());
  const [row] = onSubmit.mock.calls[0];
  unmount();
  return { row, settings: JSON.parse(row.settingsConfig) };
}

// 上游的这两条在 ProviderForm.addDraftProjection.test.tsx（草稿投影，Web 没有）
describe("Gemini CLI / Antigravity 预设", () => {
  it.each(["gemini", "agy"] as const)(
    "%s 用 API Key 保存 Gemini API 预设，不带 Google 登录标记",
    async (appId) => {
      const { row, settings } = await savePreset(appId, "Gemini API");
      expect(row.presetCategory).toBe("cn_official");
      expect(row.meta?.partnerPromotionKey).not.toBe("google-official");
      expect(settings.env).toMatchObject({
        GOOGLE_GEMINI_BASE_URL: "https://generativelanguage.googleapis.com",
        GEMINI_API_KEY: "fixture-key",
        GEMINI_MODEL: "gemini-helium",
      });
      if (appId === "agy") {
        expect(settings.gateway).toMatchObject({
          models: ["gemini-4-hydrogen", "gemini-4-neon", "gemini-4-carbon"],
          defaultModel: "gemini-4-hydrogen",
          modelOptions: {
            "gemini-4-hydrogen": {
              effortVariants: ["low", "medium", "high", "xhigh"],
            },
          },
        });
      } else {
        expect(settings.gateway).toBeUndefined();
      }
    },
  );

  it("Chat 格式的预设：Antigravity 走 OpenAI 网关，Gemini CLI 不显示", async () => {
    const { settings } = await savePreset("agy", "ModelGo");
    expect(settings.env.GOOGLE_GEMINI_BASE_URL).toBe("https://api.modelgo.ai");
    expect(settings.gateway.wireProtocol).toBe("openai");
    expect(settings.gateway.defaultModel).toBe("gemini-4-hydrogen");

    renderForm("gemini");
    expect(presetButtons("PackyCode")).toHaveLength(1);
    expect(presetButtons("ModelGo")).toHaveLength(0);
  });
});
