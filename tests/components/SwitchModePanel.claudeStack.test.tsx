import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { http, HttpResponse } from "msw";
import { server } from "../msw/server";
import { SwitchModePanel } from "@/components/providers/mode/SwitchModePanel";
import { useAppMode } from "@/hooks/useAppMode";
import type { Provider } from "@/types";
import type {
  AppModeView,
  StackRoleBindings,
  StackRoleCandidate,
} from "@/types/proxy";

const toastSuccess = vi.hoisted(() => vi.fn());
const toastError = vi.hoisted(() => vi.fn());
vi.mock("sonner", async (importOriginal) => {
  const actual = await importOriginal<typeof import("sonner")>();
  return {
    ...actual,
    toast: Object.assign(vi.fn(), {
      ...actual.toast,
      success: toastSuccess,
      error: toastError,
    }),
  };
});

beforeAll(() => {
  Element.prototype.scrollIntoView ??= vi.fn();
});
beforeEach(() => {
  toastSuccess.mockClear();
  toastError.mockClear();
});

const providers: Record<string, Provider> = Object.fromEntries(
  [
    ["route", "Route"],
    ["kimi", "Kimi"],
  ].map(([id, name]) => [id, { id, name, settingsConfig: {} }]),
);

const candidate = (
  providerId: "route" | "kimi",
  name = "K3",
): StackRoleCandidate => ({
  providerId,
  providerName: providers[providerId].name,
  modelId: `ccs-claude-${providerId}--k3`,
  name,
  displayName: `${name}（${providers[providerId].name}）`,
});
const kimiTarget = { providerId: "kimi", modelId: "ccs-claude-kimi--k3" };

function ModePanel() {
  const state = useAppMode("claude");
  return (
    <SwitchModePanel
      app="claude"
      providers={providers}
      currentProviderId="route"
      isLoading={false}
      state={state}
      serviceRunning
      onSwitch={vi.fn()}
      onEdit={vi.fn()}
      onDelete={vi.fn()}
      onDuplicate={vi.fn()}
      onOpenWebsite={vi.fn()}
    />
  );
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <ModePanel />
    </QueryClientProvider>,
  );
}

function modeView(
  aggregation: Partial<AppModeView["aggregation"]>,
  mode: AppModeView["mode"] = "aggregation",
): AppModeView {
  return {
    mode,
    attached: true,
    directProviderId: "route",
    routeProviderId: "route",
    eligibleProviderIds: ["route", "kimi"],
    aggregation: {
      active: mode === "aggregation",
      members: [
        {
          providerId: "route",
          modelIds: ["ccs-claude-route--k3"],
          route: true,
        },
        { providerId: "kimi", modelIds: ["ccs-claude-kimi--k3"], route: false },
      ],
      roleBindings: {},
      roleCandidates: [candidate("route"), candidate("kimi")],
      ...aggregation,
    },
  };
}

/** 后端：保存后按新绑定返回视图；`calls` 记录每次提交。 */
function mockBackend(
  aggregation: Partial<AppModeView["aggregation"]> = {},
  mode: AppModeView["mode"] = "aggregation",
) {
  const calls: { appType: string; bindings: StackRoleBindings }[] = [];
  let roleBindings = aggregation.roleBindings ?? {};
  server.use(
    http.post("http://runtime.local/get_app_mode", () =>
      HttpResponse.json(modeView({ ...aggregation, roleBindings }, mode)),
    ),
    http.post(
      "http://runtime.local/set_stack_role_bindings",
      async ({ request }) => {
        const call = (await request.json()) as (typeof calls)[number];
        calls.push(call);
        roleBindings = call.bindings;
        return HttpResponse.json(null);
      },
    ),
  );
  return calls;
}

const openSettings = async () =>
  fireEvent.click(
    await screen.findByRole("button", { name: "mode.stackSettings.title" }),
  );
const tier = (name: string) => screen.findByRole("combobox", { name });
const save = () =>
  fireEvent.click(screen.getByRole("button", { name: "common.save" }));

describe("Claude Code 聚合设置：四档模型绑定（上游 53b32e78、cb338c4b）", () => {
  it("列出四个档位；还没进聚合时也能先设好", async () => {
    mockBackend({}, "direct");
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /^mode\.names\.stack/ }),
    );
    await openSettings();
    expect(
      await screen.findByRole("heading", { name: "mode.roleBindingsTitle" }),
    ).toBeInTheDocument();
    expect(screen.getAllByRole("combobox")).toHaveLength(4);
    for (const role of ["Haiku", "Sonnet", "Opus", "Fable"]) {
      expect(await tier(role)).toBeEnabled();
    }
  });

  it("只提交选了的档位，其余跟随默认；保存后提示重新选 /model", async () => {
    const calls = mockBackend({ roleCandidates: [candidate("kimi")] });
    renderPanel();
    await openSettings();
    const button = await screen.findByRole("button", { name: "common.save" });
    expect(button).toBeDisabled();
    fireEvent.click(await tier("Opus"));
    fireEvent.click(await screen.findByRole("option", { name: "K3" }));
    save();
    await waitFor(() =>
      expect(calls).toEqual([
        { appType: "claude", bindings: { opus: kimiTarget } },
      ]),
    );
    await waitFor(() =>
      expect(toastSuccess).toHaveBeenCalledWith(
        "provider.roleBindingsSaved",
        expect.objectContaining({ description: "provider.stackReselectHint" }),
      ),
    );
  });

  it("没绑定的档位显示实际用的模型，选项按供应商分组，可以全部恢复默认", async () => {
    const calls = mockBackend({
      roleBindings: { opus: kimiTarget },
      roleDefaults: { haiku: "K3 Mini", sonnet: "K3", opus: "K3" },
    });
    renderPanel();
    await openSettings();
    // 两家的模型同名：收起时要看得出是哪一家的
    const opus = await tier("Opus");
    await waitFor(() => expect(opus).toHaveTextContent("K3（Kimi）"));
    // t() 在测试里返回 key：有默认模型的用带模型名的文案，没有的退回「跟随默认」
    expect(await tier("Haiku")).toHaveTextContent(
      "mode.roleBindingDefaultModel",
    );
    expect((await tier("Fable")).textContent).toBe("mode.roleBindingDefault");

    fireEvent.click(await tier("Haiku"));
    const kimi = await screen.findByRole("group", { name: "Kimi" });
    expect(screen.getByRole("group", { name: "Route" })).toBeInTheDocument();
    fireEvent.click(within(kimi).getByRole("option", { name: "K3" }));
    expect(await tier("Haiku")).toHaveTextContent("K3（Kimi）");

    const reset = screen.getByRole("button", {
      name: "mode.roleBindingsReset",
    });
    fireEvent.click(reset);
    expect(reset).toBeDisabled();
    save();
    await waitFor(() =>
      expect(calls).toEqual([{ appType: "claude", bindings: {} }]),
    );
  });

  it("失效的绑定保留原值并提示，改别的档位时照原样提交", async () => {
    const gone = { providerId: "kimi", modelId: "ccs-claude-kimi--old" };
    const calls = mockBackend({
      roleBindings: { opus: gone },
      roleInvalid: ["opus"],
    });
    renderPanel();
    await openSettings();
    const opus = await tier("Opus");
    await waitFor(() =>
      expect(opus).toHaveTextContent(
        "ccs-claude-kimi--old · mode.roleBindingInvalidTag",
      ),
    );
    expect(screen.getByText("mode.roleBindingInvalid")).toBeInTheDocument();
    fireEvent.click(await tier("Sonnet"));
    const kimi = await screen.findByRole("group", { name: "Kimi" });
    fireEvent.click(within(kimi).getByRole("option", { name: "K3" }));
    save();
    await waitFor(() =>
      expect(calls[0]?.bindings).toEqual({ opus: gone, sonnet: kimiTarget }),
    );
  });

  it("刷新完才关面板，期间不能再改；重新打开显示已保存的绑定", async () => {
    let saved = false;
    let resolveRefresh: (() => void) | undefined;
    server.use(
      http.post("http://runtime.local/get_app_mode", async () => {
        if (saved && !resolveRefresh) {
          await new Promise<void>((resolve) => {
            resolveRefresh = resolve;
          });
        }
        return HttpResponse.json(
          modeView({ roleBindings: saved ? { opus: kimiTarget } : {} }),
        );
      }),
      http.post("http://runtime.local/set_stack_role_bindings", () => {
        saved = true;
        return HttpResponse.json(null);
      }),
    );
    renderPanel();
    await openSettings();
    fireEvent.click(await tier("Opus"));
    const kimi = await screen.findByRole("group", { name: "Kimi" });
    fireEvent.click(within(kimi).getByRole("option", { name: "K3" }));
    save();
    await waitFor(() => expect(resolveRefresh).toBeDefined());
    expect(screen.getByText("mode.roleBindingsTitle")).toBeInTheDocument();
    for (const select of screen.getAllByRole("combobox")) {
      expect(select).toBeDisabled();
    }
    resolveRefresh?.();
    await waitFor(() =>
      expect(
        screen.queryByText("mode.roleBindingsTitle"),
      ).not.toBeInTheDocument(),
    );
    await openSettings();
    expect(await tier("Opus")).toHaveTextContent("K3（Kimi）");
  });

  it("保存失败时面板不关，选择还在，并弹出后端的错误", async () => {
    mockBackend();
    server.use(
      http.post("http://runtime.local/set_stack_role_bindings", () =>
        HttpResponse.json({ error: "locked" }, { status: 500 }),
      ),
    );
    renderPanel();
    await openSettings();
    fireEvent.click(await tier("Opus"));
    const kimi = await screen.findByRole("group", { name: "Kimi" });
    fireEvent.click(within(kimi).getByRole("option", { name: "K3" }));
    save();
    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith("provider.roleBindingsFailed"),
    );
    expect(await tier("Opus")).toHaveTextContent("K3（Kimi）");
    expect(toastSuccess).not.toHaveBeenCalled();
  });
});
