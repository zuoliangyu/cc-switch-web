import type { ReactNode } from "react";
import { act, renderHook, waitFor } from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { expect, it, vi } from "vitest";
import { providersApi } from "@/lib/api";
import { useSwitchProviderMutation } from "@/lib/query/mutations";
import { createTestQueryClient } from "../utils/testQueryClient";

const mocks = vi.hoisted(() => ({
  copyText: vi.fn(async (_text: string) => undefined),
  toastError: vi.fn(),
}));
vi.mock("@/lib/clipboard", () => ({ copyText: mocks.copyText }));
vi.mock("sonner", () => ({
  toast: {
    success: vi.fn(),
    error: mocks.toastError,
    warning: vi.fn(),
    info: vi.fn(),
  },
}));

// 局域网 HTTP 访问时没有 navigator.clipboard：复制都要经 copyText 才有回退
it("copies the switch failure detail through the clipboard helper", async () => {
  vi.spyOn(providersApi, "switch").mockRejectedValue(new Error("boom"));
  const client = createTestQueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  const { result } = renderHook(() => useSwitchProviderMutation("claude"), {
    wrapper,
  });

  await act(async () => {
    await result.current.mutateAsync("provider-b").catch(() => undefined);
  });

  await waitFor(() => expect(mocks.toastError).toHaveBeenCalled());
  const options = mocks.toastError.mock.calls[0][1] as {
    action: { onClick: () => void };
  };
  options.action.onClick();
  expect(mocks.copyText).toHaveBeenCalledTimes(1);
  expect(mocks.copyText.mock.calls[0][0]).toContain("boom");
  client.clear();
});
