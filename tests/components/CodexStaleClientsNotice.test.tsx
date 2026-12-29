import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { http, HttpResponse } from "msw";
import { CodexStaleClientsNotice } from "@/components/providers/CodexStaleClientsNotice";
import { setSkipDesktopRestartConfirm } from "@/utils/desktopRestartToast";
import type { DesktopRestartStatus } from "@/lib/api/desktopApp";
import type { CodexStaleClients } from "@/types/proxy";
import { server } from "../msw/server";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const ENDPOINT = "http://runtime.local";
const DESKTOP_BUTTON = "webMode.staleClients.restartDesktop";
const DAEMON_BUTTON = "webMode.restartDaemon";
const CONFIRM_TITLE = "appPage.desktopApp.confirmRestartTitle";

let statusRequests = 0;
let restarts = 0;

function mockDesktop(status: Partial<DesktopRestartStatus>) {
  server.use(
    http.post(`${ENDPOINT}/get_desktop_app_status`, () => {
      statusRequests += 1;
      return HttpResponse.json({
        supported: true,
        installed: true,
        running: true,
        ...status,
      });
    }),
    http.post(`${ENDPOINT}/restart_desktop_app`, () => {
      restarts += 1;
      return HttpResponse.json(null);
    }),
  );
}

function renderNotice(staleClients: CodexStaleClients) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const onRestartDaemon = vi.fn().mockResolvedValue(undefined);
  render(
    <QueryClientProvider client={client}>
      <CodexStaleClientsNotice
        staleClients={staleClients}
        onRestartDaemon={onRestartDaemon}
        onDismiss={vi.fn()}
      />
    </QueryClientProvider>,
  );
  return { onRestartDaemon };
}

describe("CodexStaleClientsNotice", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    statusRequests = 0;
    restarts = 0;
    setSkipDesktopRestartConfirm(false);
  });

  it("restarts the desktop app after confirmation", async () => {
    mockDesktop({});
    renderNotice({ daemon: false, others: true });
    fireEvent.click(
      await screen.findByRole("button", { name: DESKTOP_BUTTON }),
    );
    expect(await screen.findByText(CONFIRM_TITLE)).toBeInTheDocument();
    expect(restarts).toBe(0);
    fireEvent.click(
      screen.getByRole("button", { name: "appPage.desktopApp.confirmRestart" }),
    );
    await waitFor(() => expect(restarts).toBe(1));
  });

  it("skips the confirmation when the user turned it off", async () => {
    setSkipDesktopRestartConfirm(true);
    mockDesktop({});
    renderNotice({ daemon: false, others: false, unverified: true });
    fireEvent.click(
      await screen.findByRole("button", { name: DESKTOP_BUTTON }),
    );
    await waitFor(() => expect(restarts).toBe(1));
    expect(screen.queryByText(CONFIRM_TITLE)).not.toBeInTheDocument();
  });

  it.each([
    ["restarting is not supported here", { supported: false }],
    ["the desktop app is not installed", { installed: false }],
  ])("only explains how to reopen it when %s", async (_name, status) => {
    mockDesktop(status);
    renderNotice({ daemon: true, others: true });
    await waitFor(() => expect(statusRequests).toBe(1));
    expect(screen.getByText("webMode.staleClients.others")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: DAEMON_BUTTON }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: DESKTOP_BUTTON }),
    ).not.toBeInTheDocument();
  });

  it("does not offer the desktop app when only the daemon is stale", async () => {
    mockDesktop({});
    const { onRestartDaemon } = renderNotice({ daemon: true, others: false });
    fireEvent.click(screen.getByRole("button", { name: DAEMON_BUTTON }));
    fireEvent.click(screen.getByRole("button", { name: "common.confirm" }));
    await waitFor(() => expect(onRestartDaemon).toHaveBeenCalledTimes(1));
    expect(statusRequests).toBe(0);
    expect(
      screen.queryByRole("button", { name: DESKTOP_BUTTON }),
    ).not.toBeInTheDocument();
  });
});
