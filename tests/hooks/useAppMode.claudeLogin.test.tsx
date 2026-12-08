import type { ReactNode } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { server } from "../msw/server";
import { createTestQueryClient } from "../utils/testQueryClient";

// 上游 9b6a9a0b 的 tests/hooks/useModeActions.test.tsx 按 Web 结构改写：Web 没有 useModeActions，
// 进出模式走 useAppMode 的 change（后端 set_app_mode 一并处理接管与写回直连那张卡）。
// Claude 回到直连可能换掉默认登录：成败都重读授权中心、默认套餐与额度，额度重查不拖住操作。

const proxyMocks = vi.hoisted(() => ({
  getAppMode: vi.fn(),
  setAppMode: vi.fn(),
}));

vi.mock("@/lib/api/proxy", () => ({
  proxyApi: {
    getAppMode: (...args: unknown[]) => proxyMocks.getAppMode(...args),
    setAppMode: (...args: unknown[]) => proxyMocks.setAppMode(...args),
  },
}));

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
    error: vi.fn(),
  },
}));

import { useAppMode } from "@/hooks/useAppMode";
import { useSubscriptionQuota } from "@/lib/query/subscription";

const statusKey = ["managed-auth-status", "claude_official"];
const defaultPlanKey = ["claude_official", "default_plan"];
const quotaKey = ["subscription", "quota", "claude"];

function setup() {
  const client = createTestQueryClient();
  client.setQueryData(statusKey, { accounts: [] });
  client.setQueryData(defaultPlanKey, { subscriptionType: "pro" });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return { client, wrapper };
}

describe("useAppMode：Claude 回到直连后的登录缓存", () => {
  beforeEach(() => {
    proxyMocks.getAppMode.mockReset().mockResolvedValue({ mode: "routing" });
    proxyMocks.setAppMode.mockReset().mockResolvedValue(undefined);
  });

  it("回到直连后重读 Claude 官方登录缓存，不等卡住的额度重查", async () => {
    let quotaCalls = 0;
    server.use(
      http.post("http://runtime.local/get_settings", () =>
        HttpResponse.json({ officialQuotaManualOnly: false }),
      ),
      http.post("http://runtime.local/get_subscription_quota", () => {
        quotaCalls += 1;
        if (quotaCalls === 1) {
          return HttpResponse.json({
            tool: "claude",
            credentialStatus: "valid",
            credentialMessage: null,
            success: true,
            tiers: [],
            extraUsage: null,
            error: null,
            queriedAt: 1,
          });
        }
        return new Promise(() => {});
      }),
    );
    const { client, wrapper } = setup();
    const { result } = renderHook(
      () => ({
        quota: useSubscriptionQuota("claude", true),
        mode: useAppMode("claude"),
      }),
      { wrapper },
    );
    await waitFor(() => expect(result.current.quota.isSuccess).toBe(true));

    await act(async () => {
      await result.current.mode.change({
        kind: "mode",
        mode: "direct",
        quiet: true,
      });
    });

    expect(proxyMocks.setAppMode).toHaveBeenCalledWith(
      "claude",
      "direct",
      undefined,
    );
    expect(quotaCalls).toBe(2);
    expect(client.getQueryState(statusKey)?.isInvalidated).toBe(true);
    expect(client.getQueryState(defaultPlanKey)?.isInvalidated).toBe(true);
    expect(client.getQueryState(quotaKey)?.isInvalidated).toBe(true);
    client.clear();
  });

  it("回到直连失败时同样重读（可能已写了一半）", async () => {
    proxyMocks.setAppMode.mockRejectedValue(new Error("写入失败"));
    const { client, wrapper } = setup();
    const { result } = renderHook(() => useAppMode("claude"), { wrapper });

    await act(async () => {
      await result.current
        .change({ kind: "mode", mode: "direct", quiet: true })
        .catch(() => undefined);
    });

    expect(client.getQueryState(statusKey)?.isInvalidated).toBe(true);
    expect(client.getQueryState(defaultPlanKey)?.isInvalidated).toBe(true);
    client.clear();
  });

  it.each([
    ["codex", "direct"],
    ["claude", "routing"],
  ] as const)("%s 切到 %s 不动 Claude 官方登录缓存", async (app, mode) => {
    const { client, wrapper } = setup();
    client.setQueryData(quotaKey, { success: true, tiers: [] });
    const { result } = renderHook(() => useAppMode(app), { wrapper });

    await act(async () => {
      await result.current.change({
        kind: "mode",
        mode,
        route: mode === "routing" ? "p1" : undefined,
        quiet: true,
      });
    });

    expect(client.getQueryState(statusKey)?.isInvalidated).toBe(false);
    expect(client.getQueryState(defaultPlanKey)?.isInvalidated).toBe(false);
    expect(client.getQueryState(quotaKey)?.isInvalidated).toBe(false);
    client.clear();
  });
});
