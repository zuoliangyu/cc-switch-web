import type { PropsWithChildren } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useImportMcpFromApps, useMcpDiscovery } from "@/hooks/useMcp";

const scanMock = vi.hoisted(() => vi.fn());
const importMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api/mcp", () => ({
  mcpApi: { scanUnmanaged: scanMock, importFromApps: importMock },
}));

const wrapperFor =
  (client: QueryClient) =>
  ({ children }: PropsWithChildren) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );

beforeEach(() => {
  scanMock.mockReset().mockResolvedValue({
    servers: [{ id: "a", apps: ["claude"] }],
    failedApps: [],
  });
  importMock.mockReset().mockResolvedValue(1);
});

it("only discovers when the MCP page enables it and reuses recent results", async () => {
  const client = new QueryClient();
  const wrapper = wrapperFor(client);
  const first = renderHook(({ enabled }) => useMcpDiscovery(enabled), {
    initialProps: { enabled: false },
    wrapper,
  });
  expect(scanMock).not.toHaveBeenCalled();
  first.rerender({ enabled: true });
  await waitFor(() =>
    expect(first.result.current.data?.servers).toHaveLength(1),
  );
  expect(scanMock).toHaveBeenCalledTimes(1);
  first.unmount();
  const second = renderHook(() => useMcpDiscovery(), { wrapper });
  expect(second.result.current.data?.servers).toHaveLength(1);
  expect(scanMock).toHaveBeenCalledTimes(1);
  second.unmount();
  client.clear();
});

it("imports only the chosen ids and refreshes the list and the discovery", async () => {
  const client = new QueryClient();
  const invalidate = vi.spyOn(client, "invalidateQueries");
  const { result } = renderHook(() => useImportMcpFromApps(), {
    wrapper: wrapperFor(client),
  });
  await act(() => result.current.mutateAsync(["a"]));
  expect(importMock).toHaveBeenCalledWith(["a"]);
  expect(invalidate).toHaveBeenCalledWith({ queryKey: ["mcp", "all"] });
  expect(invalidate).toHaveBeenCalledWith({ queryKey: ["mcp", "discovery"] });
  client.clear();
});
