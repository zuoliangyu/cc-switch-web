import userEvent from "@testing-library/user-event";
import { render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { http, HttpResponse } from "msw";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { SwitchModePanel } from "@/components/providers/mode/SwitchModePanel";
import { useAppMode } from "@/hooks/useAppMode";
import type { AppId } from "@/lib/api";
import type { Provider } from "@/types";
import { server } from "../msw/server";

const toastSuccess = vi.hoisted(() => vi.fn());
vi.mock("sonner", () => ({
  toast: {
    success: toastSuccess,
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
  },
}));

const providers: Record<string, Provider> = {
  a: { id: "a", name: "alpha", settingsConfig: {} },
};

beforeAll(() => {
  // Radix Select 打开时会滚动到选中项、捕获指针，jsdom 没有这些方法
  Element.prototype.scrollIntoView ??= vi.fn();
  Element.prototype.hasPointerCapture ??= vi.fn(() => false);
  Element.prototype.releasePointerCapture ??= vi.fn();
});

function Panel({ app }: { app: AppId }) {
  return (
    <SwitchModePanel
      app={app}
      providers={providers}
      currentProviderId="a"
      isLoading={false}
      state={useAppMode(app)}
      serviceRunning
      onSwitch={vi.fn()}
      onEdit={vi.fn()}
      onDelete={vi.fn()}
      onDuplicate={vi.fn()}
      onOpenWebsite={vi.fn()}
    />
  );
}

async function changeMode(
  app: AppId,
  from: string,
  target: "direct" | "route",
) {
  let mode = from;
  let statusRequests = 0;
  server.use(
    // agy 的官方卡会查订阅额度，和这里无关
    http.post("http://runtime.local/get_subscription_quota", () =>
      HttpResponse.json(null),
    ),
    http.post("http://runtime.local/get_app_mode", () =>
      HttpResponse.json({
        mode,
        attached: mode !== "direct",
        directProviderId: "a",
        routeProviderId: "a",
        eligibleProviderIds: ["a"],
        aggregation: { active: false, members: [] },
      }),
    ),
    http.post("http://runtime.local/set_app_mode", async ({ request }) => {
      mode = ((await request.json()) as { mode: string }).mode;
      return new HttpResponse(null, { status: 204 });
    }),
    http.post("http://runtime.local/get_desktop_app_status", () => {
      statusRequests += 1;
      return HttpResponse.json({
        supported: true,
        installed: true,
        running: true,
        displayName: "Desktop",
      });
    }),
  );
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const user = userEvent.setup();
  render(
    <QueryClientProvider client={client}>
      <Panel app={app} />
    </QueryClientProvider>,
  );
  await user.click(
    await screen.findByRole("button", { name: `mode.names.${target}` }),
  );
  await user.click(
    await screen.findByRole("button", { name: `mode.activate.${target}` }),
  );
  await user.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: target === "route" ? /confirmRoute/ : "mode.dialog.confirmDirect",
    }),
  );
  await waitFor(() => expect(toastSuccess).toHaveBeenCalled());
  return () => statusRequests;
}

describe("SwitchModePanel desktop restart", () => {
  beforeEach(() => vi.clearAllMocks());

  it("offers a restart with the hint after Codex enters routing", async () => {
    await changeMode("codex", "direct", "route");
    await waitFor(() => expect(toastSuccess).toHaveBeenCalledTimes(2));
    expect(toastSuccess).toHaveBeenLastCalledWith(
      "mode.toast.enteredRoute",
      expect.objectContaining({
        description: "mode.toast.restartHint",
        action: expect.objectContaining({
          label: "appPage.desktopApp.restartApp",
        }),
      }),
    );
  });

  it.each(["codex", "claude-desktop", "agy"] as const)(
    "offers a restart after %s goes back to direct",
    async (app) => {
      await changeMode(app, "routing", "direct");
      await waitFor(() => expect(toastSuccess).toHaveBeenCalledTimes(2));
      const [message, options] = toastSuccess.mock.calls[1];
      expect(message).toBe("mode.toast.exitedmode.toast.restartHint");
      expect(options).toHaveProperty("action");
      // 正文已经说了要重启，不再重复一行
      expect(options).not.toHaveProperty("description");
    },
  );

  it("keeps the plain toast for an app without a desktop client", async () => {
    const statusRequests = await changeMode("claude", "routing", "direct");
    expect(statusRequests()).toBe(0);
    expect(toastSuccess).toHaveBeenCalledTimes(1);
    expect(toastSuccess).toHaveBeenCalledWith("mode.toast.exited", {
      closeButton: true,
    });
  });
});
