import type { PropsWithChildren } from "react";
import { act, renderHook, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useToggleSkillApp } from "@/hooks/useSkills";
import type { InstalledSkill } from "@/lib/api/skills";

const toggleAppMock = vi.hoisted(() => vi.fn());

vi.mock("@/lib/api/skills", () => ({
  skillsApi: {
    toggleApp: toggleAppMock,
  },
}));

function createWrapper(queryClient: QueryClient) {
  return function Wrapper({ children }: PropsWithChildren) {
    return (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );
  };
}

describe("useToggleSkillApp", () => {
  beforeEach(() => {
    toggleAppMock.mockReset();
  });

  it("rolls back only the failed cell when two toggles overlap", async () => {
    const skill = (id: string): InstalledSkill => ({
      id,
      name: id,
      directory: id,
      apps: {
        claude: false,
        "claude-desktop": false,
        codex: false,
        gemini: false,
        opencode: false,
        openclaw: false,
        hermes: false,
        pi: false,
      },
      installedAt: 0,
      updatedAt: 0,
    });
    let rejectAlpha: ((error: Error) => void) | undefined;
    toggleAppMock
      .mockImplementationOnce(
        () =>
          new Promise((_resolve, reject) => {
            rejectAlpha = reject;
          }),
      )
      .mockResolvedValueOnce(undefined);
    const queryClient = new QueryClient({
      defaultOptions: { mutations: { retry: false } },
    });
    queryClient.setQueryData<InstalledSkill[]>(
      ["skills", "installed"],
      [skill("alpha"), skill("beta")],
    );
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");
    const { result } = renderHook(
      () => ({ first: useToggleSkillApp(), second: useToggleSkillApp() }),
      { wrapper: createWrapper(queryClient) },
    );

    let failing!: Promise<unknown>;
    act(() => {
      failing = result.current.first
        .mutateAsync({ id: "alpha", app: "claude", enabled: true })
        .catch((error: unknown) => error);
    });
    await waitFor(() => expect(toggleAppMock).toHaveBeenCalledTimes(1));
    await act(async () => {
      await result.current.second.mutateAsync({
        id: "beta",
        app: "claude",
        enabled: true,
      });
    });
    await act(async () => {
      rejectAlpha?.(new Error("conflict"));
      await failing;
    });

    const apps = queryClient
      .getQueryData<InstalledSkill[]>(["skills", "installed"])
      ?.map((item) => [item.id, item.apps.claude]);
    expect(apps).toEqual([
      ["alpha", false],
      ["beta", true],
    ]);
    // 失败的那次也要重新拉列表，以后端为准
    expect(invalidateSpy).toHaveBeenCalledTimes(2);
  });
});
