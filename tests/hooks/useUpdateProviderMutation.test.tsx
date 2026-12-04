import type { ReactNode } from "react";
import { act, renderHook } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useUpdateProviderMutation } from "@/lib/query/mutations";
import type { Provider } from "@/types";

const apiMocks = vi.hoisted(() => ({
  update: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    providersApi: {
      ...actual.providersApi,
      update: (...args: unknown[]) => apiMocks.update(...args),
    },
  };
});

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (_key: string, options?: { defaultValue?: string }) =>
      options?.defaultValue ?? _key,
  }),
}));

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
  },
}));

function createWrapper() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  });
  const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );

  return { wrapper, invalidateSpy };
}

function createProvider(overrides: Partial<Provider> = {}): Provider {
  return {
    id: "provider-1",
    name: "Test Provider",
    settingsConfig: {},
    ...overrides,
  };
}

beforeEach(() => {
  apiMocks.update.mockReset().mockResolvedValue(true);
});

// 上游 77592e14 加在 useUpdateProviderMutation.test.tsx 里的 Grok 用例（Web 原来没有这个用例文件，
// 上游同文件其余用例不属于本批）
describe("useUpdateProviderMutation", () => {
  // 保存当前绑号的 Grok 官方卡可能改写 CLI 登录：成功失败都重读授权中心和 CLI 额度
  it.each([false, true])(
    "invalidates the xAI account list and Grok CLI quota after a grokbuild update (failed=%s)",
    async (fails) => {
      if (fails) apiMocks.update.mockRejectedValue(new Error("boom"));
      const { wrapper, invalidateSpy } = createWrapper();
      const { result } = renderHook(
        () => useUpdateProviderMutation("grokbuild"),
        { wrapper },
      );

      await act(async () => {
        await result.current
          .mutateAsync({ provider: createProvider() })
          .catch(() => undefined);
      });

      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: ["managed-auth-status", "xai_oauth"],
      });
      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: ["subscription", "quota", "grokbuild"],
      });
    },
  );

  it("leaves the Grok caches alone for other apps", async () => {
    const { wrapper, invalidateSpy } = createWrapper();
    const { result } = renderHook(() => useUpdateProviderMutation("claude"), {
      wrapper,
    });

    await act(async () => {
      await result.current.mutateAsync({ provider: createProvider() });
    });

    expect(invalidateSpy).not.toHaveBeenCalledWith({
      queryKey: ["managed-auth-status", "xai_oauth"],
    });
  });
});
