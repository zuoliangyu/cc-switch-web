import { afterEach, describe, expect, it, vi } from "vitest";

import { invokeWebPlugins } from "@/lib/runtime/client/web";

const jsonResponse = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });

// 插件页的命令（上游是 Tauri 命令）在 Web 走 `/api/plugins/:app/*`；
// `core.ts` 的 `invoke` 把这十个命令名原样转给 `invokeWebPlugins`。
describe("web runtime plugin requests", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("reads lists with GET under the app path", async () => {
    const fetchMock = vi
      .fn()
      .mockImplementation(() => Promise.resolve(jsonResponse([])));
    vi.stubGlobal("fetch", fetchMock);

    await invokeWebPlugins("list_installed_plugins", { app: "grokbuild" });
    await invokeWebPlugins("list_plugin_catalog", { app: "claude" });
    await invokeWebPlugins("list_plugin_marketplaces", { app: "codex" });

    expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
      "/api/plugins/grokbuild/installed",
      "/api/plugins/claude/catalog",
      "/api/plugins/codex/marketplaces",
    ]);
    for (const [, init] of fetchMock.mock.calls) {
      expect(init?.method).toBeUndefined();
    }
  });

  it("sends write actions as POST bodies", async () => {
    const fetchMock = vi
      .fn()
      .mockImplementation(() =>
        Promise.resolve(jsonResponse({ changed: true })),
      );
    vi.stubGlobal("fetch", fetchMock);

    const id = "frontend-design@claude-plugins-official";
    await invokeWebPlugins("install_plugin", { app: "claude", id });
    await invokeWebPlugins("uninstall_plugin", { app: "claude", id });
    await invokeWebPlugins("set_plugin_enabled", {
      app: "claude",
      id,
      enabled: false,
    });
    await invokeWebPlugins("update_plugin", { app: "claude", id });
    await invokeWebPlugins("add_plugin_marketplace", {
      app: "codex",
      source: "owner/repo",
    });
    await invokeWebPlugins("remove_plugin_marketplace", {
      app: "codex",
      name: "repo",
    });
    await invokeWebPlugins("refresh_plugin_marketplaces", { app: "pi" });

    expect(
      fetchMock.mock.calls.map(([url, init]) => [
        url,
        init?.method,
        init?.body,
      ]),
    ).toEqual([
      ["/api/plugins/claude/install", "POST", JSON.stringify({ id })],
      ["/api/plugins/claude/uninstall", "POST", JSON.stringify({ id })],
      [
        "/api/plugins/claude/enabled",
        "POST",
        JSON.stringify({ id, enabled: false }),
      ],
      ["/api/plugins/claude/update", "POST", JSON.stringify({ id })],
      [
        "/api/plugins/codex/marketplaces",
        "POST",
        JSON.stringify({ source: "owner/repo" }),
      ],
      [
        "/api/plugins/codex/marketplaces/remove",
        "POST",
        JSON.stringify({ name: "repo" }),
      ],
      ["/api/plugins/pi/marketplaces/refresh", "POST", JSON.stringify({})],
    ]);
  });

  it("surfaces the backend error code so the page can show the install hint", async () => {
    vi.stubGlobal(
      "fetch",
      vi
        .fn()
        .mockResolvedValue(
          jsonResponse({ error: "PLUGIN_CLI_NOT_INSTALLED" }, 400),
        ),
    );

    await expect(
      invokeWebPlugins("list_installed_plugins", { app: "mcode" }),
    ).rejects.toThrow("PLUGIN_CLI_NOT_INSTALLED");
  });
});
