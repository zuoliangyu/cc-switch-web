import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { http, HttpResponse } from "msw";
import type { TFunction } from "i18next";
import { toast, type ExternalToast } from "sonner";
import { DesktopAppRestartHost } from "@/components/shell/DesktopAppRestartHost";
import { APP_IDS_WITH } from "@/config/appSpecs";
import type { DesktopRestartStatus } from "@/lib/api/desktopApp";
import {
  SKIP_DESKTOP_RESTART_CONFIRM_KEY,
  dismissDesktopRestartRequest,
  executeDesktopAppRestart,
  showDesktopRestartableToast,
} from "@/utils/desktopRestartToast";
import { server } from "../msw/server";

const toastMocks = vi.hoisted(() => ({
  nextId: 1,
  success: vi.fn(
    (_message: unknown, options?: ExternalToast) =>
      options?.id ?? toastMocks.nextId++,
  ),
  error: vi.fn(),
}));

vi.mock("sonner", () => ({
  toast: { success: toastMocks.success, error: toastMocks.error },
}));

const ENDPOINT = "http://runtime.local";
const t = ((key: string) => key) as unknown as TFunction;

/** 状态接口依次返回给定的结果，最后一个重复使用；返回请求次数的读取函数 */
function mockStatus(...statuses: Partial<DesktopRestartStatus>[]) {
  let requests = 0;
  server.use(
    http.post(`${ENDPOINT}/get_desktop_app_status`, () => {
      const status = statuses[Math.min(requests, statuses.length - 1)];
      requests += 1;
      return HttpResponse.json({
        supported: true,
        installed: true,
        running: false,
        ...status,
      });
    }),
  );
  return () => requests;
}

function mockRestart(respond: () => Response | Promise<Response>) {
  let restarts = 0;
  server.use(
    http.post(`${ENDPOINT}/restart_desktop_app`, () => {
      restarts += 1;
      return respond();
    }),
  );
  return () => restarts;
}

const ok = () => HttpResponse.json(null);
const settle = () => new Promise((resolve) => setTimeout(resolve, 30));

async function clickToastAction() {
  await waitFor(() => expect(toast.success).toHaveBeenCalledTimes(2));
  const action = toastMocks.success.mock.calls[1][1]?.action as unknown as {
    onClick: () => void;
  };
  act(() => action.onClick());
  return action;
}

function renderHost() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <DesktopAppRestartHost />
    </QueryClientProvider>,
  );
  return client;
}

describe("showDesktopRestartableToast", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    toastMocks.nextId = 1;
    dismissDesktopRestartRequest();
    window.localStorage.clear();
  });

  it.each([
    ["remote access or a container", { supported: false }],
    ["no desktop app installed", { installed: false }],
  ])("keeps the plain success toast for %s", async (_name, status) => {
    const requests = mockStatus(status);

    const id = showDesktopRestartableToast({
      app: "codex",
      message: "switch ok",
      t,
      options: { closeButton: true },
    });

    expect(id).toBe(1);
    expect(toast.success).toHaveBeenCalledWith("switch ok", {
      closeButton: true,
    });
    await waitFor(() => expect(requests()).toBe(1));
    await settle();
    expect(toast.success).toHaveBeenCalledTimes(1);
  });

  it("treats a failing status request as unsupported, without an error toast", async () => {
    let requests = 0;
    server.use(
      http.post(`${ENDPOINT}/get_desktop_app_status`, () => {
        requests += 1;
        return HttpResponse.json("boom", { status: 500 });
      }),
    );
    showDesktopRestartableToast({ app: "codex", message: "switch ok", t });
    await waitFor(() => expect(requests).toBe(1));
    await settle();
    expect(toast.success).toHaveBeenCalledTimes(1);
    expect(toast.error).not.toHaveBeenCalled();
  });

  it("does not ask about apps without a desktop client", async () => {
    const requests = mockStatus({});
    showDesktopRestartableToast({ app: "gemini", message: "switch ok", t });
    await settle();
    expect(requests()).toBe(0);
    expect(toast.success).toHaveBeenCalledTimes(1);
  });

  it.each([...APP_IDS_WITH.desktopApp])(
    "adds the restart action to the same toast for %s",
    async (app) => {
      mockStatus({ running: true });
      const id = showDesktopRestartableToast({
        app,
        message: "switch ok",
        t,
        options: { closeButton: true },
        requireRunning: true,
      });
      await waitFor(() => expect(toast.success).toHaveBeenCalledTimes(2));
      expect(toast.success).toHaveBeenNthCalledWith(
        2,
        "switch ok",
        expect.objectContaining({
          id,
          duration: 8000,
          closeButton: true,
          action: expect.objectContaining({
            label: "appPage.desktopApp.restartApp",
          }),
        }),
      );
    },
  );

  it("honours requireRunning when the app is stopped", async () => {
    const requests = mockStatus({ running: false });
    showDesktopRestartableToast({
      app: "claude-desktop",
      message: "switch ok",
      t,
      requireRunning: true,
    });
    await waitFor(() => expect(requests()).toBe(1));
    await settle();
    expect(toast.success).toHaveBeenCalledTimes(1);
  });

  it("adds the restart hint without replacing an existing description or longer duration", async () => {
    mockStatus({ displayName: "Claude Desktop" });
    const hintT = ((key: string, params?: Record<string, unknown>) =>
      key === "mode.toast.restartHint"
        ? ` 重启 ${params?.app} 后生效。`
        : key) as unknown as TFunction;
    const show = (options: ExternalToast) =>
      showDesktopRestartableToast({
        app: "claude-desktop",
        message: "saved",
        t: hintT,
        options,
        appendRestartHint: true,
      });

    show({});
    await waitFor(() => expect(toast.success).toHaveBeenCalledTimes(2));
    expect(toastMocks.success.mock.calls[1][1]).toMatchObject({
      description: "重启 Claude Desktop 后生效。",
      duration: 8000,
    });

    show({ description: "custom", duration: 10000 });
    await waitFor(() => expect(toast.success).toHaveBeenCalledTimes(4));
    expect(toastMocks.success.mock.calls[3][1]).toMatchObject({
      description: "custom",
      duration: 10000,
    });
  });
});

describe("restarting from the toast", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    toastMocks.nextId = 1;
    dismissDesktopRestartRequest();
    window.localStorage.clear();
  });

  it("confirms while the app is running and remembers “don't ask again”", async () => {
    mockStatus({ running: true });
    const restarts = mockRestart(ok);
    const client = renderHost();
    showDesktopRestartableToast({
      app: "agy",
      message: "switch ok",
      t,
      queryClient: client,
    });

    const action = await clickToastAction();
    expect(
      await screen.findByText("appPage.desktopApp.confirmRestartTitle"),
    ).toBeInTheDocument();
    expect(restarts()).toBe(0);

    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.click(
      screen.getByRole("button", { name: "appPage.desktopApp.confirmRestart" }),
    );
    await waitFor(() => expect(restarts()).toBe(1));
    expect(window.localStorage.getItem(SKIP_DESKTOP_RESTART_CONFIRM_KEY)).toBe(
      "1",
    );
    await waitFor(() =>
      expect(
        screen.queryByText("appPage.desktopApp.confirmRestartTitle"),
      ).not.toBeInTheDocument(),
    );

    act(() => action.onClick());
    await waitFor(() => expect(restarts()).toBe(2));
    expect(
      screen.queryByText("appPage.desktopApp.confirmRestartTitle"),
    ).not.toBeInTheDocument();
  });

  it("does nothing when the confirmation is cancelled", async () => {
    mockStatus({ running: true });
    const restarts = mockRestart(ok);
    renderHost();
    showDesktopRestartableToast({ app: "agy", message: "switch ok", t });
    await clickToastAction();
    fireEvent.click(await screen.findByText("common.cancel"));
    await settle();
    expect(restarts()).toBe(0);
  });

  it("opens a stopped app without confirmation", async () => {
    mockStatus({ running: false });
    const restarts = mockRestart(ok);
    renderHost();
    showDesktopRestartableToast({ app: "agy", message: "switch ok", t });
    await clickToastAction();
    await waitFor(() => expect(restarts()).toBe(1));
    expect(
      screen.queryByText("appPage.desktopApp.confirmRestartTitle"),
    ).not.toBeInTheDocument();
  });

  it("checks again at click time whether the app is running", async () => {
    const requests = mockStatus({ running: false }, { running: true });
    const restarts = mockRestart(ok);
    renderHost();
    showDesktopRestartableToast({ app: "codex", message: "switch ok", t });
    await clickToastAction();
    expect(
      await screen.findByText("appPage.desktopApp.confirmRestartTitle"),
    ).toBeInTheDocument();
    expect(restarts()).toBe(0);
    expect(requests()).toBe(2);
  });
});

describe("executeDesktopAppRestart", () => {
  beforeEach(() => vi.clearAllMocks());

  it("sends one request for repeated clicks", async () => {
    const restarts = mockRestart(async () => {
      await settle();
      return ok();
    });
    const run = () =>
      executeDesktopAppRestart({ app: "codex", displayName: "Codex", t });
    await Promise.all([run(), run()]);
    expect(restarts()).toBe(1);
    expect(toast.success).toHaveBeenCalledTimes(1);
  });

  it("shows the failure once, does not retry, and refreshes the status", async () => {
    const restarts = mockRestart(() =>
      HttpResponse.json("did not exit", { status: 500 }),
    );
    const queryClient = new QueryClient();
    const invalidate = vi.spyOn(queryClient, "invalidateQueries");
    await executeDesktopAppRestart({
      app: "codex",
      displayName: "Codex",
      t,
      queryClient,
    });
    expect(restarts()).toBe(1);
    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.error).toHaveBeenCalledTimes(1);
    expect(toast.error).toHaveBeenCalledWith(
      "appPage.desktopApp.restartFailed",
    );
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["desktop-app-status", "codex"],
    });
  });
});
