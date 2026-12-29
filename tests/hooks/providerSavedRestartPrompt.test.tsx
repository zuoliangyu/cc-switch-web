import type { ReactNode } from "react";
import { act, renderHook } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  useAddProviderMutation,
  useDeleteProviderMutation,
  useUpdateProviderMutation,
} from "@/lib/query/mutations";
import type { AppId } from "@/lib/api";
import type { Provider } from "@/types";

const api = vi.hoisted(() => ({
  add: vi.fn(),
  update: vi.fn(),
  delete: vi.fn(),
}));
const restartableToast = vi.hoisted(() => vi.fn());
const toastSuccess = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return { ...actual, providersApi: { ...actual.providersApi, ...api } };
});
vi.mock("@/utils/desktopRestartToast", () => ({
  showDesktopRestartableToast: restartableToast,
}));
vi.mock("sonner", () => ({
  toast: { success: toastSuccess, error: vi.fn(), info: vi.fn() },
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

const provider: Provider = { id: "p1", name: "P1", settingsConfig: {} };

const actions = {
  add: {
    message: "notifications.providerAdded",
    run: async (app: AppId, wrapper: Wrapper) => {
      const { result } = renderHook(() => useAddProviderMutation(app), {
        wrapper,
      });
      await act(async () => {
        await result.current.mutateAsync({ name: "P1", settingsConfig: {} });
      });
    },
  },
  update: {
    message: "notifications.updateSuccess",
    run: async (app: AppId, wrapper: Wrapper) => {
      const { result } = renderHook(() => useUpdateProviderMutation(app), {
        wrapper,
      });
      await act(async () => {
        await result.current.mutateAsync({ provider });
      });
    },
  },
  delete: {
    message: "notifications.deleteSuccess",
    run: async (app: AppId, wrapper: Wrapper) => {
      const { result } = renderHook(() => useDeleteProviderMutation(app), {
        wrapper,
      });
      await act(async () => {
        await result.current.mutateAsync("p1");
      });
    },
  },
};
type Wrapper = (props: { children: ReactNode }) => JSX.Element;
const names = Object.keys(actions) as (keyof typeof actions)[];

function createWrapper(): Wrapper {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return ({ children }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
}

describe("desktop restart prompt after saving a provider", () => {
  beforeEach(() => vi.clearAllMocks());

  it.each(names)(
    "%s offers a restart when it rewrote the client config",
    async (name) => {
      api[name].mockResolvedValue({ clientConfigChanged: true });
      await actions[name].run("codex", createWrapper());
      expect(restartableToast).toHaveBeenCalledTimes(1);
      expect(restartableToast).toHaveBeenCalledWith(
        expect.objectContaining({
          app: "codex",
          message: actions[name].message,
          appendRestartHint: true,
        }),
      );
      expect(toastSuccess).not.toHaveBeenCalled();
    },
  );

  // 改名、改备注、换图标，或改的是没在用的卡
  it.each(names)("%s says nothing about restarting otherwise", async (name) => {
    api[name].mockResolvedValue({ clientConfigChanged: false });
    await actions[name].run("codex", createWrapper());
    expect(restartableToast).not.toHaveBeenCalled();
    expect(toastSuccess).toHaveBeenCalledWith(actions[name].message, {
      closeButton: true,
    });
  });

  it.each(["claude", "gemini"] as const)(
    "%s has no desktop app to restart",
    async (app) => {
      api.update.mockResolvedValue({ clientConfigChanged: true });
      await actions.update.run(app, createWrapper());
      expect(restartableToast).not.toHaveBeenCalled();
      expect(toastSuccess).toHaveBeenCalledTimes(1);
    },
  );
});
