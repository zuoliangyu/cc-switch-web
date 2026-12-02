import { describe, expect, it } from "vitest";
import { getRequestCacheHitRate } from "@/components/usage/RequestLogTable";
import type { RequestLog } from "@/types/usage";

// 上游 RequestLogTable.test.tsx 里新增输入 / 命中率相关断言的等价用例（Web 没有那个文件）：
// 新增输入由后端按汇总口径算好（freshInputTokens），前端不再自己减缓存
const log = (overrides: Partial<RequestLog>): RequestLog =>
  ({
    requestId: "r",
    providerId: "p1",
    appType: "claude",
    model: "m",
    costMultiplier: "1",
    inputTokens: 0,
    freshInputTokens: 0,
    outputTokens: 10,
    cacheReadTokens: 0,
    cacheCreationTokens: 0,
    inputCostUsd: "0",
    outputCostUsd: "0",
    cacheReadCostUsd: "0",
    cacheCreationCostUsd: "0",
    totalCostUsd: "0",
    isStreaming: true,
    latencyMs: 0,
    statusCode: 200,
    createdAt: 0,
    ...overrides,
  }) as RequestLog;

describe("getRequestCacheHitRate", () => {
  it("uses the backend fresh input net of both cache reads and cache writes", () => {
    // Codex：输入含命中与写入，后端给出新增输入 100
    expect(
      getRequestCacheHitRate(
        log({
          appType: "codex",
          inputTokens: 1_000,
          freshInputTokens: 100,
          cacheReadTokens: 300,
          cacheCreationTokens: 600,
        }),
      ),
    ).toEqual({ rate: 300 / 1_000, cacheable: 1_000 });
  });

  it("counts Gemini hits against the backend fresh input", () => {
    expect(
      getRequestCacheHitRate(
        log({
          appType: "gemini",
          inputTokens: 1_000,
          freshInputTokens: 1,
          cacheReadTokens: 999,
        }),
      ),
    ).toEqual({ rate: 999 / 1_000, cacheable: 1_000 });
  });

  it("has no hit rate without cacheable input", () => {
    expect(getRequestCacheHitRate(log({}))).toBeNull();
  });
});
