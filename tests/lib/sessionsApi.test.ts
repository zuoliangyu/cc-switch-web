import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SessionContentSearchResult } from "@/types";

// Web：上游这里桩的是 Tauri 的 invoke；Web 的 sessionsApi 走运行时客户端的 invoke，
// 取消命令再由运行时转成 `POST /api/sessions/content-search/cancel`。
const core = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@/lib/runtime/client/core", () => core);

import { sessionsApi } from "@/lib/api/sessions";

describe("sessionsApi content search cancellation", () => {
  const emptyResult: SessionContentSearchResult = {
    hits: [],
    status: { running: false, processed: 0, total: 0 },
  };

  beforeEach(() => {
    core.invoke.mockReset();
  });

  it("does not send an already aborted search", async () => {
    const controller = new AbortController();
    controller.abort();
    await expect(
      sessionsApi.searchContent("的", undefined, controller.signal),
    ).rejects.toMatchObject({ name: "AbortError" });
    expect(core.invoke).not.toHaveBeenCalled();
  });

  it("cancels only the matching request and rejects a late successful reply", async () => {
    const pending: ((value: SessionContentSearchResult) => void)[] = [];
    core.invoke.mockImplementation((command: string) =>
      command === "search_session_content"
        ? new Promise((resolve) => pending.push(resolve))
        : Promise.resolve(),
    );
    const first = new AbortController();
    const second = new AbortController();
    const firstResult = sessionsApi.searchContent(
      "的",
      ["codex"],
      first.signal,
    );
    const secondResult = sessionsApi.searchContent(
      "的",
      ["codex"],
      second.signal,
    );
    const firstId = core.invoke.mock.calls[0][1].requestId;
    const secondId = core.invoke.mock.calls[1][1].requestId;
    expect(firstId).toEqual(expect.any(String));
    expect(firstId).not.toBe(secondId);
    first.abort();
    first.abort();
    expect(core.invoke.mock.calls.slice(2)).toEqual([
      ["cancel_session_content_search", { requestId: firstId }],
    ]);
    const cancelled = expect(firstResult).rejects.toMatchObject({
      name: "AbortError",
    });
    pending[0](emptyResult);
    pending[1](emptyResult);
    await cancelled;
    await expect(secondResult).resolves.toEqual(emptyResult);
    second.abort();
    expect(core.invoke).toHaveBeenCalledTimes(3);
  });

  it("preserves real SQL errors even if the signal was cancelled", async () => {
    let fail!: (error: unknown) => void;
    core.invoke.mockImplementation((command: string) =>
      command === "search_session_content"
        ? new Promise((_resolve, reject) => {
            fail = reject;
          })
        : Promise.resolve(),
    );
    const controller = new AbortController();
    const result = sessionsApi.searchContent(
      "的",
      undefined,
      controller.signal,
    );
    controller.abort();
    fail("Session index error: database disk image is malformed");
    await expect(result).rejects.toBe(
      "Session index error: database disk image is malformed",
    );
  });

  it.each([true, false])(
    "removes the abort listener after settling (success=%s)",
    async (success) => {
      const controller = new AbortController();
      if (success) core.invoke.mockResolvedValue(emptyResult);
      else core.invoke.mockRejectedValue("index open failed");
      const result = sessionsApi.searchContent(
        "的",
        undefined,
        controller.signal,
      );
      if (success) await expect(result).resolves.toEqual(emptyResult);
      else await expect(result).rejects.toBe("index open failed");
      controller.abort();
      expect(core.invoke).toHaveBeenCalledTimes(1);
    },
  );
});
