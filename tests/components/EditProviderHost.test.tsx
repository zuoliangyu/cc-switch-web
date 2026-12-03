import { act, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Provider } from "@/types";
import { EditProviderHost } from "@/components/providers/EditProviderHost";
import { createEditProviderStore } from "@/components/providers/editProviderStore";

// 上游 d0e47b2d：正在编辑的供应商放进只被编辑页宿主订阅的小 store，第一次打开后宿主一直挂着
const dialogProps = vi.hoisted(() => vi.fn());
vi.mock("@/components/providers/EditProviderDialog", () => ({
  EditProviderDialog: (props: {
    open: boolean;
    provider: Provider | null;
    modeView?: string;
    onOpenChange: (open: boolean) => void;
  }) => {
    dialogProps(props);
    return (
      <div data-testid="edit-dialog" data-open={String(props.open)}>
        {props.provider?.name}
        <button onClick={() => props.onOpenChange(false)}>close</button>
      </div>
    );
  },
}));
vi.mock("@/lib/preloadOnIdle", () => ({ preloadOnIdle: () => () => {} }));

const provider = (id: string): Provider => ({
  id,
  name: `Provider ${id}`,
  settingsConfig: {},
});

describe("EditProviderHost", () => {
  it("没打开过时不挂编辑页；打开、关闭只经 store，关闭后保留最后的内容", async () => {
    const store = createEditProviderStore();
    render(
      <EditProviderHost
        store={store}
        appId="claude"
        onSubmit={vi.fn()}
        isProxyTakeover={false}
      />,
    );
    expect(screen.queryByTestId("edit-dialog")).not.toBeInTheDocument();

    act(() => store.open(provider("a"), "stack"));
    const dialog = await screen.findByTestId("edit-dialog");
    expect(dialog).toHaveAttribute("data-open", "true");
    expect(dialog).toHaveTextContent("Provider a");
    expect(dialogProps).toHaveBeenLastCalledWith(
      expect.objectContaining({ modeView: "stack" }),
    );

    act(() => screen.getByRole("button", { name: "close" }).click());
    expect(store.getSnapshot()).toBeNull();
    expect(screen.getByTestId("edit-dialog")).toHaveAttribute(
      "data-open",
      "false",
    );
    expect(screen.getByTestId("edit-dialog")).toHaveTextContent("Provider a");

    act(() => store.open(provider("b")));
    expect(screen.getByTestId("edit-dialog")).toHaveAttribute(
      "data-open",
      "true",
    );
    expect(screen.getByTestId("edit-dialog")).toHaveTextContent("Provider b");
  });

  it("store 只在有变化时通知订阅者", () => {
    const store = createEditProviderStore();
    const listener = vi.fn();
    const unsubscribe = store.subscribe(listener);
    store.close();
    expect(listener).not.toHaveBeenCalled();
    store.open(provider("a"));
    store.close();
    expect(listener).toHaveBeenCalledTimes(2);
    unsubscribe();
    store.open(provider("b"));
    expect(listener).toHaveBeenCalledTimes(2);
  });
});
