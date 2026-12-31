import { afterEach, describe, expect, it, vi } from "vitest";

import {
  fetchWebExchangeRates,
  getWebModelStats,
  getWebProviderStats,
  getWebUsageFirstDate,
  getWebUsageSummary,
  getWebUsageSummaryByApp,
  getWebUsageTrends,
} from "@/lib/runtime/client/web";

const okJson = (body: unknown) =>
  new Response(JSON.stringify(body), {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });

describe("web runtime usage requests", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("downloads a filtered export from the authenticated Web route", async () => {
    const { invoke } = await vi.importActual<
      typeof import("@/lib/runtime/client/core")
    >("@/lib/runtime/client/core");
    const fetchMock = vi.fn(
      async (_url: string, _options: RequestInit) =>
        new Response("usage", {
          headers: {
            "Content-Disposition": 'attachment; filename="usage.csv"',
            "X-Record-Count": "4",
          },
        }),
    );
    vi.stubGlobal("fetch", fetchMock);
    const click = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => {});
    const url = class extends URL {
      static createObjectURL = vi.fn(() => "blob:usage");
      static revokeObjectURL = vi.fn();
    };
    vi.stubGlobal("URL", url);
    vi.useFakeTimers();
    try {
      const input = {
        format: "csv",
        scope: "filtered",
        filters: { appType: "codex" },
      };
      expect(await invoke("export_usage_data", input)).toEqual({
        filePath: "usage.csv",
        format: "csv",
        recordCount: 4,
      });
      expect(fetchMock.mock.calls[0][0]).toMatch(/\/api\/usage\/export$/);
      expect(JSON.parse(String(fetchMock.mock.calls[0][1].body))).toEqual(
        input,
      );
      expect(click).toHaveBeenCalledTimes(1);
      vi.advanceTimersByTime(1000);
      expect(url.revokeObjectURL).toHaveBeenCalledWith("blob:usage");
    } finally {
      click.mockRestore();
      vi.useRealTimers();
    }
  });

  it("keeps privacy preview samples out of Web debug logs", async () => {
    const { invoke } = await vi.importActual<
      typeof import("@/lib/runtime/client/core")
    >("@/lib/runtime/client/core");
    const fetchMock = vi.fn(async (_url: string, _options: RequestInit) =>
      okJson({ text: "redacted" }),
    );
    vi.stubGlobal("fetch", fetchMock);
    const log = vi.spyOn(console, "info").mockImplementation(() => {});
    try {
      await invoke("preview_privacy_filter", {
        config: { enabled: true },
        sampleText: "private-sample",
      });
      const [path, options] = fetchMock.mock.calls[0];
      expect(path).toMatch(/\/api\/settings\/privacy-filter\/preview$/);
      expect(options.method).toBe("POST");
      expect(JSON.parse(String(options.body)).sampleText).toBe(
        "private-sample",
      );
      expect(JSON.stringify(log.mock.calls)).not.toContain("private-sample");
    } finally {
      log.mockRestore();
    }
  });

  it("passes the provider proxy only in the JSON body", async () => {
    const { invoke } = await vi.importActual<
      typeof import("@/lib/runtime/client/core")
    >("@/lib/runtime/client/core");
    const fetchMock = vi.fn().mockImplementation(async () => okJson([]));
    vi.stubGlobal("fetch", fetchMock);
    const proxyUrl = "http://alice:secret@localhost:8080";
    const baseUrl = "https://example.com";
    const targets = {
      fetch_models_for_config: "/api/providers/models/fetch",
      test_api_endpoints: "/api/providers/endpoints/test",
      get_coding_plan_quota: "/api/subscription/coding-plan",
      get_balance: "/api/subscription/balance",
    };
    for (const [command, path] of Object.entries(targets)) {
      await invoke(command, {
        baseUrl,
        apiKey: "test-key",
        urls: [baseUrl],
        proxyUrl,
      });
      const [url, init] = fetchMock.mock.calls.at(-1)!;
      expect(url).toBe(path);
      expect(init.method).toBe("POST");
      expect(JSON.parse(init.body).proxyUrl).toBe(proxyUrl);
    }
  });

  it("sends the dashboard scope filters to every stats route", async () => {
    const fetchMock = vi.fn().mockImplementation(async () => okJson([]));
    vi.stubGlobal("fetch", fetchMock);

    await getWebUsageSummary(10, 20, "codex", "Packy & Co", "gpt-5.5");
    await getWebUsageTrends(10, 20, undefined, "Packy & Co");
    await getWebProviderStats(10, 20, "claude", undefined, "claude-sonnet-4-6");
    await getWebModelStats(undefined, undefined, undefined, "Codex (Session)");
    await getWebUsageSummaryByApp(10, 20, "Packy & Co", "gpt-5.5");

    const urls = fetchMock.mock.calls.map(([url]) => url as string);
    expect(urls).toEqual([
      "/api/usage/summary?startDate=10&endDate=20&appType=codex&providerName=Packy+%26+Co&model=gpt-5.5",
      "/api/usage/trends?startDate=10&endDate=20&providerName=Packy+%26+Co",
      "/api/usage/provider-stats?startDate=10&endDate=20&appType=claude&model=claude-sonnet-4-6",
      "/api/usage/model-stats?providerName=Codex+%28Session%29",
      "/api/usage/summary-by-app?startDate=10&endDate=20&providerName=Packy+%26+Co&model=gpt-5.5",
    ]);
  });

  it("reads the first usage date and exchange rates from the service", async () => {
    const fetchMock = vi
      .fn()
      .mockImplementationOnce(async () => okJson("2025-11-02"))
      .mockImplementationOnce(async () =>
        okJson({
          rates: { CNY: 6.9 },
          fetchedAt: 1_700_000_000_000,
          source: "open.er-api.com",
        }),
      );
    vi.stubGlobal("fetch", fetchMock);

    await expect(getWebUsageFirstDate("claude")).resolves.toBe("2025-11-02");
    await expect(fetchWebExchangeRates()).resolves.toEqual({
      rates: { CNY: 6.9 },
      fetchedAt: 1_700_000_000_000,
      source: "open.er-api.com",
    });
    expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
      "/api/usage/first-date?appType=claude",
      "/api/usage/exchange-rates",
    ]);
  });
});
