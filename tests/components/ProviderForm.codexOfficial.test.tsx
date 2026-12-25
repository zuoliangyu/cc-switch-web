import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ProviderForm,
  type ProviderFormProps,
} from "@/components/providers/forms/ProviderForm";
import { createTestQueryClient } from "../utils/testQueryClient";
import { setSettings } from "../msw/state";

const codexAccounts = vi.hoisted(() => [
  {
    id: "account-1",
    provider: "codex_oauth",
    login: "first@example.com",
    avatar_url: null,
    authenticated_at: 1,
    is_default: true,
    github_domain: "",
    reauth_required: false,
    requires_reauth: false,
  },
  {
    id: "account-2",
    provider: "codex_oauth",
    login: "second@example.com",
    avatar_url: null,
    authenticated_at: 2,
    is_default: false,
    github_domain: "",
    reauth_required: false,
    requires_reauth: false,
  },
]);

vi.mock("sonner", () => ({
  toast: { error: vi.fn(), success: vi.fn(), info: vi.fn(), warning: vi.fn() },
}));

vi.mock("@/components/JsonEditor", () => ({
  default: ({ value }: { value: string }) => (
    <textarea readOnly value={value} />
  ),
}));

vi.mock("@/lib/query/accountPlans", () => ({
  useAccountQuotaPlans: () => ({}),
}));

vi.mock("@/components/providers/forms/hooks/useManagedAccountUsers", () => ({
  useManagedAccountUsers: () => () => [],
}));

vi.mock("@/components/providers/forms/hooks/useCodexOauth", () => ({
  useCodexOauth: () => ({
    accounts: codexAccounts,
    defaultAccountId: "account-1",
    isStatusSuccess: true,
    isStatusError: false,
    hasAnyAccount: true,
    pollingState: "idle",
    deviceCode: null,
    error: null,
    isPolling: false,
    isAddingAccount: false,
    isRemovingAccount: false,
    isSettingDefaultAccount: false,
    addAccount: vi.fn(),
    reauthAccount: vi.fn(),
    retryAuth: vi.fn(),
    removeAccount: vi.fn(),
    setDefaultAccount: vi.fn(),
    cancelAuth: vi.fn(),
    logout: vi.fn(),
    refetchStatus: vi.fn(),
  }),
}));

vi.mock("@/components/providers/forms/hooks", async (importOriginal) => ({
  ...(await importOriginal<
    typeof import("@/components/providers/forms/hooks")
  >()),
  useManagedAuth: (provider: string) =>
    provider === "codex_oauth"
      ? {
          isAuthenticated: true,
          accounts: codexAccounts,
        }
      : { isAuthenticated: false, accounts: [] },
}));

vi.mock("@/components/providers/forms/ProviderPresetSelector", () => ({
  ProviderPresetSelector: ({
    onPresetChange,
  }: {
    onPresetChange: (id: string) => void;
  }) => (
    <button type="button" onClick={() => onPresetChange("codex-0")}>
      choose-official
    </button>
  ),
}));

function renderCodexForm(initialData?: ProviderFormProps["initialData"]) {
  setSettings({ commonConfigConfirmed: true });
  const onSubmit = vi.fn<ProviderFormProps["onSubmit"]>();
  render(
    <QueryClientProvider client={createTestQueryClient()}>
      <ProviderForm
        appId="codex"
        initialData={initialData}
        submitLabel="save-provider"
        onSubmit={onSubmit}
        onCancel={vi.fn()}
        onManageAuthAccounts={vi.fn()}
      />
    </QueryClientProvider>,
  );
  return onSubmit;
}

describe("Codex Official account binding in ProviderForm", () => {
  let scrollIntoViewDescriptor: PropertyDescriptor | undefined;

  beforeEach(() => {
    HTMLElement.prototype.hasPointerCapture = () => false;
    HTMLElement.prototype.setPointerCapture = () => {};
    HTMLElement.prototype.releasePointerCapture = () => {};
    scrollIntoViewDescriptor = Object.getOwnPropertyDescriptor(
      HTMLElement.prototype,
      "scrollIntoView",
    );
    Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
      configurable: true,
      value: vi.fn(),
    });
  });

  afterEach(() => {
    if (scrollIntoViewDescriptor) {
      Object.defineProperty(
        HTMLElement.prototype,
        "scrollIntoView",
        scrollIntoViewDescriptor,
      );
    } else {
      Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
    }
  });

  it("renders the account selector when editing an official card and rebinds on save", async () => {
    const user = userEvent.setup();
    const onSubmit = renderCodexForm({
      name: "first@example.com copy",
      category: "official",
      settingsConfig: { auth: {}, config: "" },
      meta: {
        authBinding: {
          source: "managed_account",
          authProvider: "codex_oauth",
          accountId: "account-1",
        },
      },
    });

    const combobox = screen.getByRole("combobox");
    expect(combobox).toHaveTextContent("first@example.com");
    expect(
      screen.queryByRole("button", { name: "添加账号" }),
    ).not.toBeInTheDocument();

    await user.click(combobox);
    await user.click(
      await screen.findByRole("option", { name: /second@example\.com/ }),
    );

    expect(screen.getByPlaceholderText("provider.namePlaceholder")).toHaveValue(
      "second@example.com",
    );

    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));

    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.name).toBe("second@example.com");
    expect(submitted.meta?.authBinding).toEqual({
      source: "managed_account",
      authProvider: "codex_oauth",
      accountId: "account-2",
    });
  });

  it("preserves a custom card name when rebinding to another account", async () => {
    const user = userEvent.setup();
    const onSubmit = renderCodexForm({
      name: "Work Codex",
      category: "official",
      settingsConfig: { auth: {}, config: "" },
      meta: {
        authBinding: {
          source: "managed_account",
          authProvider: "codex_oauth",
          accountId: "account-1",
        },
      },
    });

    await user.click(screen.getByRole("combobox"));
    await user.click(
      await screen.findByRole("option", { name: /second@example\.com/ }),
    );

    expect(screen.getByPlaceholderText("provider.namePlaceholder")).toHaveValue(
      "Work Codex",
    );

    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    expect(onSubmit.mock.calls[0][0].name).toBe("Work Codex");
    expect(onSubmit.mock.calls[0][0].meta?.authBinding?.accountId).toBe(
      "account-2",
    );
  });

  it("allows selecting a ChatGPT account when adding the OpenAI Official preset", async () => {
    const user = userEvent.setup();
    const onSubmit = renderCodexForm();

    fireEvent.click(screen.getByRole("button", { name: "choose-official" }));

    const combobox = await screen.findByRole("combobox");
    expect(combobox).toHaveTextContent("跟随 Codex 登录");

    await user.click(combobox);
    await user.click(
      await screen.findByRole("option", { name: /second@example\.com/ }),
    );

    expect(screen.getByPlaceholderText("provider.namePlaceholder")).toHaveValue(
      "second@example.com",
    );

    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    expect(onSubmit.mock.calls[0][0]).toMatchObject({
      name: "second@example.com",
      presetId: "codex-0",
      presetCategory: "official",
      meta: {
        authBinding: {
          source: "managed_account",
          authProvider: "codex_oauth",
          accountId: "account-2",
        },
      },
    });
  });
});
