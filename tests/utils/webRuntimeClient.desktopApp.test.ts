import { afterEach, expect, it, vi } from "vitest";
import {
  deleteWebProvider,
  desktopAppWeb,
  updateWebProvider,
} from "@/lib/runtime/client/web";

afterEach(() => vi.unstubAllGlobals());

function stubFetch(body: unknown, status = 200) {
  const fetchMock = vi.fn().mockImplementation(
    async () =>
      new Response(JSON.stringify(body), {
        status,
        headers: { "Content-Type": "application/json" },
      }),
  );
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

it("reads the desktop app status and restarts it over HTTP", async () => {
  const status = { supported: true, installed: true, running: false };
  const fetchMock = stubFetch(status);

  await expect(desktopAppWeb.status("codex")).resolves.toEqual(status);
  await desktopAppWeb.status("claude-desktop", true);
  await desktopAppWeb.restart("agy");

  expect(
    fetchMock.mock.calls.map(([url, init]) => [url, init?.method]),
  ).toEqual([
    ["/api/desktop-app/codex/status", undefined],
    ["/api/desktop-app/claude-desktop/status?forceRefresh=true", undefined],
    ["/api/desktop-app/agy/restart", "POST"],
  ]);
});

it("reports why the server refused a restart, without retrying", async () => {
  const fetchMock = stubFetch({ error: "only from this computer" }, 403);
  await expect(desktopAppWeb.restart("codex")).rejects.toThrow(
    "only from this computer",
  );
  expect(fetchMock).toHaveBeenCalledTimes(1);
});

it("returns whether saving a provider rewrote the client config", async () => {
  stubFetch({ clientConfigChanged: true });
  await expect(
    updateWebProvider("codex", { id: "p", name: "P", settingsConfig: {} }),
  ).resolves.toEqual({ clientConfigChanged: true });
  await expect(deleteWebProvider("codex", "p")).resolves.toEqual({
    clientConfigChanged: true,
  });
});
