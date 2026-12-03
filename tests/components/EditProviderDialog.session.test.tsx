import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { useEffect, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import type { Provider } from "@/types";

// 上游 49e82664 的用例按 Web 结构改写：编辑页宿主在两次编辑之间一直挂着，上一次没保存完的
// 请求不能禁用下一次的保存按钮、不能关掉下一次的编辑页，冲突提示只属于发起它的那次会话。
// 上游 nativeSession 用例用 dsh / mcode 的真表单，这里换成模拟表单（和真 ProviderForm 一样
// 用 effect 报 isSubmitting），只验证 EditProviderDialog 的会话隔离。

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

vi.mock("@/lib/api", () => ({
  providersApi: { getCurrent: vi.fn().mockResolvedValue(null) },
  providerRuntimeApi: { getLiveProviderSettings: vi.fn() },
  openclawApi: { getLiveProvider: vi.fn() },
}));

const editorView = { settings: {}, inactive: [] };
vi.mock("@/hooks/useProviderEditorView", () => ({
  useProviderEditorView: () => ({
    view: editorView,
    error: undefined,
    retry: vi.fn(),
  }),
}));

vi.mock("@/components/common/FullScreenPanel", () => ({
  FullScreenPanel: ({
    isOpen,
    children,
    footer,
  }: {
    isOpen: boolean;
    children: React.ReactNode;
    footer?: React.ReactNode;
  }) =>
    isOpen ? (
      <div>
        <div>{children}</div>
        <div>{footer}</div>
      </div>
    ) : null,
}));

vi.mock("@/components/providers/AuthSettingsPanel", () => ({
  AuthSettingsPanel: () => null,
}));

vi.mock("@/components/providers/forms/ProviderForm", () => ({
  ProviderForm: ({
    initialData,
    onSubmit,
    onSubmittingChange,
  }: {
    initialData: {
      name?: string;
      settingsConfig?: Record<string, unknown>;
      meta?: Record<string, unknown>;
    };
    onSubmit: (values: {
      name: string;
      websiteUrl: string;
      settingsConfig: string;
      meta?: Record<string, unknown>;
    }) => Promise<void>;
    onSubmittingChange?: (isSubmitting: boolean) => void;
  }) => {
    const [submitting, setSubmitting] = useState(false);
    useEffect(() => {
      onSubmittingChange?.(submitting);
    }, [submitting, onSubmittingChange]);
    return (
      <form
        id="provider-form"
        onSubmit={(event) => {
          event.preventDefault();
          setSubmitting(true);
          void onSubmit({
            name: initialData.name ?? "",
            websiteUrl: "",
            settingsConfig: JSON.stringify(initialData.settingsConfig ?? {}),
            meta: initialData.meta,
          })
            .catch(() => undefined)
            .finally(() => setSubmitting(false));
        }}
      >
        <output data-testid="form-name">{initialData.name}</output>
      </form>
    );
  },
}));

import { EditProviderDialog } from "@/components/providers/EditProviderDialog";

const provider: Provider = {
  id: "example-provider",
  name: "Example provider",
  settingsConfig: { options: { baseURL: "https://example.test/v1" } },
};

function deferred() {
  let resolve!: () => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<void>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const liveConflict = (key: string) =>
  new Error(
    JSON.stringify({
      code: "LIVE_EDIT_CONFLICT",
      path: "~/.claude/settings.json",
      keys: [key],
    }),
  );

const saveButton = () => screen.getByRole("button", { name: "common.save" });

describe("EditProviderDialog 编辑会话隔离（上游 49e82664）", () => {
  it("取消一次没保存完的编辑再打开，仍能保存；旧请求完成不关新编辑页", async () => {
    const previous = deferred();
    const current = deferred();
    const onSubmit = vi
      .fn()
      .mockReturnValueOnce(previous.promise)
      .mockReturnValueOnce(current.promise);
    const props = {
      appId: "opencode" as const,
      provider,
      onSubmit,
      onOpenChange: vi.fn(),
    };
    const { rerender } = render(<EditProviderDialog open {...props} />);

    fireEvent.click(saveButton());
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(saveButton()).toBeDisabled());

    rerender(<EditProviderDialog open={false} {...props} />);
    rerender(<EditProviderDialog open {...props} />);
    const save = saveButton();
    expect(save).toBeEnabled();
    fireEvent.click(save);
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(2));

    await act(async () => previous.resolve());
    expect(props.onOpenChange).not.toHaveBeenCalled();
    expect(save).toBeDisabled();

    await act(async () => current.resolve());
    expect(props.onOpenChange).toHaveBeenCalledTimes(1);
    expect(props.onOpenChange).toHaveBeenCalledWith(false);
  });

  it("上一张卡的保存没完成时换到另一张卡，新卡可编辑、旧请求完成不关它", async () => {
    const previous = deferred();
    const props = {
      appId: "opencode" as const,
      provider,
      onSubmit: vi
        .fn()
        .mockReturnValueOnce(previous.promise)
        .mockResolvedValue(undefined),
      onOpenChange: vi.fn(),
    };
    const { rerender } = render(<EditProviderDialog open {...props} />);
    fireEvent.click(saveButton());
    await waitFor(() => expect(props.onSubmit).toHaveBeenCalledTimes(1));

    rerender(
      <EditProviderDialog
        open
        {...props}
        provider={{ ...provider, id: "other-provider", name: "Other provider" }}
      />,
    );
    expect(screen.getByTestId("form-name")).toHaveTextContent("Other provider");
    expect(saveButton()).toBeEnabled();
    await act(async () => previous.resolve());
    expect(props.onOpenChange).not.toHaveBeenCalled();

    await act(async () => fireEvent.click(saveButton()));
    await waitFor(() => expect(props.onSubmit).toHaveBeenCalledTimes(2));
    expect(props.onSubmit.mock.calls[1][0].provider).toMatchObject({
      id: "other-provider",
      name: "Other provider",
    });
    await waitFor(() => expect(props.onOpenChange).toHaveBeenCalledWith(false));
  });

  it.each(["claude", "codex", "gemini", "grokbuild"] as const)(
    "%s：旧会话的保存冲突不顶掉当前会话的冲突提示",
    async (appId) => {
      const previous = deferred();
      const props = {
        appId,
        provider: { id: "previous", name: "Previous", settingsConfig: {} },
        onOpenChange: vi.fn(),
        onSubmit: vi
          .fn()
          .mockReturnValueOnce(previous.promise)
          .mockRejectedValueOnce(liveConflict("current-setting"))
          .mockResolvedValue(undefined),
      };
      const { rerender } = render(<EditProviderDialog open {...props} />);
      fireEvent.click(saveButton());
      await waitFor(() => expect(props.onSubmit).toHaveBeenCalledTimes(1));

      rerender(<EditProviderDialog open={false} {...props} />);
      rerender(
        <EditProviderDialog
          open
          {...props}
          provider={{ ...props.provider, id: "current", name: "Current" }}
        />,
      );
      fireEvent.click(saveButton());
      await screen.findByText("current-setting");

      await act(async () => previous.reject(liveConflict("previous-setting")));
      expect(screen.queryByText("previous-setting")).not.toBeInTheDocument();
      expect(screen.getByText("current-setting")).toBeInTheDocument();
      expect(props.onOpenChange).not.toHaveBeenCalled();

      fireEvent.click(
        screen.getByRole("button", { name: "providerEditor.keepMine" }),
      );
      await waitFor(() => expect(props.onSubmit).toHaveBeenCalledTimes(3));
      expect(props.onSubmit.mock.calls[2][0]).toMatchObject({
        provider: { id: "current" },
        editorSave: { onConflict: "keepMine" },
      });
      await waitFor(() =>
        expect(props.onOpenChange).toHaveBeenCalledWith(false),
      );
    },
  );

  it("重新打开同一张卡时不带回上次的冲突提示", async () => {
    const props = {
      appId: "claude" as const,
      provider: { id: "example", name: "Example", settingsConfig: {} },
      onOpenChange: vi.fn(),
      onSubmit: vi.fn().mockRejectedValue(liveConflict("previous-setting")),
    };
    const { rerender } = render(<EditProviderDialog open {...props} />);
    fireEvent.click(saveButton());
    await screen.findByText("previous-setting");

    rerender(<EditProviderDialog open={false} {...props} />);
    rerender(<EditProviderDialog open {...props} />);
    await waitFor(() =>
      expect(screen.queryByText("previous-setting")).not.toBeInTheDocument(),
    );
    expect(saveButton()).toBeEnabled();
    expect(props.onSubmit).toHaveBeenCalledTimes(1);
  });
});
