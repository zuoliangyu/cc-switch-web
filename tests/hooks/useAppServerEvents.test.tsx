import type { PropsWithChildren } from "react";
import { act, cleanup, renderHook } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useAppServerEvents } from "@/hooks/useAppServerEvents";
import { useServerEvent } from "@/hooks/useServerEvent";
import { proxyKeys } from "@/lib/query/proxy";
import { emitRuntimeEvent } from "../msw/runtimeMocks";

const toastError = vi.hoisted(() => vi.fn());
const toastWarning = vi.hoisted(() => vi.fn());
const toastSuccess = vi.hoisted(() => vi.fn());
vi.mock("sonner", () => ({
  toast: { error: toastError, warning: toastWarning, success: toastSuccess },
}));

function setup() {
  const client = new QueryClient();
  const invalidate = vi
    .spyOn(client, "invalidateQueries")
    .mockResolvedValue(undefined);
  const wrapper = ({ children }: PropsWithChildren) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return { client, invalidate, wrapper };
}

const flush = () => act(async () => {});

describe("useServerEvent", () => {
  afterEach(cleanup);

  it("calls the latest handler and stops after unmount", async () => {
    const first = vi.fn();
    const second = vi.fn();
    const { rerender, unmount } = renderHook(
      ({ handler }) => useServerEvent("test-event", handler),
      { initialProps: { handler: first } },
    );
    await flush();
    rerender({ handler: second });
    act(() => emitRuntimeEvent("test-event", { n: 1 }));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledWith({ n: 1 });
    unmount();
    act(() => emitRuntimeEvent("test-event", { n: 2 }));
    expect(second).toHaveBeenCalledTimes(1);
  });
});

describe("useAppServerEvents", () => {
  afterEach(() => {
    cleanup();
    toastError.mockReset();
    toastWarning.mockReset();
    toastSuccess.mockReset();
  });

  it("tells the user when the Codex unify migration finishes or fails", async () => {
    const { wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("codex-unify-migration-finished", {
        migratedStateRows: 5,
        migratedJsonlFiles: 4,
        error: null,
      });
    });
    expect(toastSuccess).toHaveBeenCalledTimes(1);
    expect(toastError).not.toHaveBeenCalled();
    await act(async () => {
      emitRuntimeEvent("codex-unify-migration-finished", {
        migratedStateRows: 0,
        migratedJsonlFiles: 0,
        error: "disk full",
      });
    });
    expect(toastError).toHaveBeenCalledTimes(1);
    expect(toastSuccess).toHaveBeenCalledTimes(1);
  });

  it("refreshes the provider list, mode view and failover queue on provider-switched", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("provider-switched", {
        appType: "codex",
        providerId: "p2",
        source: "failover",
      });
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["providers", "codex"],
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["failoverQueue", "codex"],
    });
    expect(invalidate).not.toHaveBeenCalledWith({
      queryKey: ["managed-auth-status", "xai_oauth"],
    });
  });

  // 托盘里给累加式应用添加了一家：别的页面要重读客户端文件里的「已添加」
  it("re-reads the added state of additive apps on provider-switched", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("provider-switched", {
        appType: "opencode",
        providerId: "p2",
        source: "tray",
      });
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["providers", "opencode"],
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["opencodeLiveProviderIds"],
    });
  });

  // 上游 77592e14（App.tsx 托盘切卡）：别的页面切卡、应用项目、故障转移切到绑号的 Grok 官方卡时，
  // 后端可能把原 CLI 登录收进授权中心再换号
  it("refreshes the xAI account list and Grok CLI quota after a grokbuild switch", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("provider-switched", {
        appType: "grokbuild",
        providerId: "grok-official",
        source: "switch",
      });
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["managed-auth-status", "xai_oauth"],
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["subscription", "quota", "grokbuild"],
    });
  });

  it("refreshes profile, resource and proxy caches on profile-applied", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("profile-applied", { profileId: "x", scope: "claude" });
    });
    for (const queryKey of [
      ["profiles"],
      ["mcp", "all"],
      ["skills"],
      proxyKeys.takeoverStatus,
      proxyKeys.status,
      ["providers", "claude-desktop"],
    ]) {
      expect(invalidate).toHaveBeenCalledWith({ queryKey });
    }
  });

  it("toasts only failed automatic WebDAV syncs", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("webdav-sync-status-updated", {
        source: "auto",
        status: "success",
      });
    });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ["settings"] });
    expect(toastError).not.toHaveBeenCalled();
    await act(async () => {
      emitRuntimeEvent("webdav-sync-status-updated", {
        source: "auto",
        status: "error",
        error: "boom",
      });
    });
    expect(toastError).toHaveBeenCalledTimes(1);
  });

  it("warns when the system proxy hijacks the local route", async () => {
    const { wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("proxy-loopback-hijacked", {
        appType: "codex",
        origin: "http://127.0.0.1:15721",
      });
    });
    expect(toastWarning).toHaveBeenCalledTimes(1);
    expect(toastWarning.mock.calls[0][1]).toEqual({ duration: 15000 });
  });

  it("reloads the provider list of an app whose official account cards changed", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("official-account-cards-updated", { appType: "agy" });
    });
    expect(invalidate).toHaveBeenCalledTimes(1);
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: ["providers", "agy"],
      refetchType: "all",
    });
  });

  it("re-reads everything once the initial setup is answered anywhere", async () => {
    // 另一个浏览器先选完了：这边的设置、供应商、MCP 都换了，教程也靠它收起
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("initial-setup-finished", null);
    });
    expect(invalidate).toHaveBeenCalledWith();
  });

  it("invalidates everything on resync and universal provider changes", async () => {
    const { invalidate, wrapper } = setup();
    renderHook(() => useAppServerEvents(), { wrapper });
    await flush();
    await act(async () => {
      emitRuntimeEvent("universal-provider-synced", {
        action: "upsert",
        id: "u1",
      });
    });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ["providers"] });
    invalidate.mockClear();
    await act(async () => {
      emitRuntimeEvent("resync", null);
    });
    expect(invalidate).toHaveBeenCalledWith();
  });
});
