import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { AddProviderDialog } from "@/components/providers/AddProviderDialog";
import type { AppId, AuthCenterTarget } from "@/lib/api";
import { createTestQueryClient } from "../utils/testQueryClient";

vi.mock("@/components/settings/AuthCenterPanel", () => ({
  AuthCenterPanel: ({
    authScrollTarget,
  }: {
    authScrollTarget?: AuthCenterTarget | null;
  }) => <div data-testid="auth-center-mock">{authScrollTarget}</div>,
}));

vi.mock("@/components/JsonEditor", () => ({
  default: () => null,
}));

beforeAll(() => {
  Element.prototype.scrollIntoView ??= vi.fn();
  window.matchMedia ??= vi.fn().mockReturnValue({
    matches: false,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  });
});

const claudeSwitch = (blocked: "wsl" | null) => ({
  active: blocked === null,
  blocked,
  live: null,
});

function renderDialog(
  appId: AppId,
  { blocked = null, embedded = false, agySupported = true } = {} as {
    blocked?: "wsl" | null;
    embedded?: boolean;
    agySupported?: boolean;
  },
) {
  const client = createTestQueryClient();
  // 状态先放进缓存并当成新的，不在挂载时重取：这里验的是读到之后走哪条路
  client.setDefaultOptions({ queries: { retry: false, staleTime: Infinity } });
  client.setQueryData(["claude-login-switch"], claudeSwitch(blocked));
  client.setQueryData(["agy", "account-supported"], agySupported);
  const onOpenChange = vi.fn();
  const onSubmit = vi.fn();
  const onOpenAuthCenter = vi.fn();
  render(
    <QueryClientProvider client={client}>
      <AddProviderDialog
        open
        appId={appId}
        onOpenChange={onOpenChange}
        onSubmit={onSubmit}
        onOpenAuthCenter={embedded ? undefined : onOpenAuthCenter}
      />
    </QueryClientProvider>,
  );
  return { onOpenChange, onSubmit, onOpenAuthCenter };
}

const pick = async (name: RegExp) =>
  fireEvent.click(await screen.findByRole("button", { name }));

describe("AddProviderDialog official presets route directly to Auth Center", () => {
  it.each<[AppId, RegExp, AuthCenterTarget]>([
    ["claude", /Claude Official/, "claude_official"],
    ["grokbuild", /Grok Official/, "xai_oauth"],
    ["agy", /Google Official/, "agy_oauth"],
    ["copilot", /GitHub Copilot/, "github_copilot"],
    ["workbuddy", /workbuddy\.official\.presetName/, "workbuddy_account"],
    ["codebuddy", /codebuddy\.official\.presetName/, "codebuddy_oauth"],
    ["kimi", /kimi\.oauth\.title/, "kimi_oauth"],
    ["dsh", /dsh\.account\.presetName/, "dsh_account"],
  ])("%s: %s opens the %s group", async (appId, preset, target) => {
    const { onOpenChange, onSubmit, onOpenAuthCenter } = renderDialog(appId);
    await pick(preset);
    await waitFor(() => expect(onOpenAuthCenter).toHaveBeenCalledWith(target));
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it("opens the embedded panel when the app has no Auth Center page to go to", async () => {
    const { onOpenChange } = renderDialog("claude", { embedded: true });
    await pick(/Claude Official/);
    expect(await screen.findByTestId("auth-center-mock")).toHaveTextContent(
      "claude_official",
    );
    expect(onOpenChange).not.toHaveBeenCalled();
  });

  // 这些情况授权中心登录不了，跳过去就无路可走
  it.each<[string, AppId, RegExp, Parameters<typeof renderDialog>[1]]>([
    [
      "Claude's config dir is in WSL",
      "claude",
      /Claude Official/,
      { blocked: "wsl" },
    ],
    [
      "the server can't manage agy accounts",
      "agy",
      /Google Official/,
      { agySupported: false },
    ],
    [
      "Codex users without device-code login save a follow-login card",
      "codex",
      /OpenAI Official/,
      {},
    ],
  ])("stays in the form when %s", async (_reason, appId, preset, options) => {
    const { onOpenChange, onOpenAuthCenter } = renderDialog(appId, options);
    await pick(preset);
    expect(
      await screen.findByRole("button", { name: "common.add" }),
    ).toBeInTheDocument();
    expect(onOpenAuthCenter).not.toHaveBeenCalled();
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(screen.queryByTestId("auth-center-mock")).not.toBeInTheDocument();
  });
});
