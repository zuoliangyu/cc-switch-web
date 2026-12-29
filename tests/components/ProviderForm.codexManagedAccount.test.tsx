import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { http, HttpResponse } from "msw";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  ProviderForm,
  type ProviderFormProps,
  type ProviderFormValues,
} from "@/components/providers/forms/ProviderForm";
import { server } from "../msw/server";
import { setSettings } from "../msw/state";
import { createTestQueryClient } from "../utils/testQueryClient";

vi.mock("@/components/JsonEditor", () => ({
  default: ({ value }: { value: string }) => (
    <textarea readOnly value={value} />
  ),
}));

const binding = (accountId: string) => ({
  source: "managed_account" as const,
  authProvider: "codex_oauth",
  accountId,
});

function renderCodexForm(props: Partial<ProviderFormProps> = {}) {
  const onSubmit = vi.fn<ProviderFormProps["onSubmit"]>();
  render(
    <QueryClientProvider client={createTestQueryClient()}>
      <ProviderForm
        appId="codex"
        submitLabel="save-provider"
        onSubmit={onSubmit}
        onCancel={vi.fn()}
        {...props}
      />
    </QueryClientProvider>,
  );
  const save = async (): Promise<ProviderFormValues> => {
    fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
    return onSubmit.mock.calls[0][0];
  };
  return { save };
}

describe("ProviderForm Codex Official managed account", () => {
  beforeEach(() => {
    setSettings({ commonConfigConfirmed: true });
    server.use(
      http.post("http://runtime.local/auth_get_status", () =>
        HttpResponse.json({
          provider: "codex_oauth",
          authenticated: true,
          default_account_id: "acct-managed",
          accounts: [
            {
              id: "acct-managed",
              provider: "codex_oauth",
              login: "user@example.com",
              avatar_url: null,
              authenticated_at: 0,
              is_default: true,
              github_domain: "",
              reauth_required: false,
              requires_reauth: false,
            },
          ],
        }),
      ),
    );
  });

  it("keeps adding an Official card in the form for follow-local-login while still linking to the Auth Center", async () => {
    const onAccountLoginChange = vi.fn();
    const onManageAuthAccounts = vi.fn();
    const { save } = renderCodexForm({
      onAccountLoginChange,
      onManageAuthAccounts,
    });

    fireEvent.click(screen.getByRole("button", { name: /OpenAI Official/ }));
    expect(onAccountLoginChange).not.toHaveBeenCalledWith(true);
    fireEvent.click(screen.getByRole("button", { name: "前往授权中心" }));
    expect(onManageAuthAccounts).toHaveBeenCalledWith("codex_oauth");

    const submitted = await save();
    expect(submitted.presetCategory).toBe("official");
    expect(JSON.parse(submitted.settingsConfig)).toEqual({
      auth: {},
      config: "",
    });
    expect(submitted.meta?.authBinding).toBeUndefined();
    expect(submitted.meta?.providerType).toBeUndefined();
  });

  it("edits a bound official card without a login-method picker or API key field and strips OAuth secrets", async () => {
    const { save } = renderCodexForm({
      providerId: "codex-official-acct-1",
      initialData: {
        name: "Work",
        category: "official",
        settingsConfig: {
          auth: { tokens: { refresh_token: "stale-secret" } },
          config: "",
        },
        meta: {
          providerType: "codex_oauth",
          authBinding: binding("acct-managed"),
        },
      },
    });

    expect(await screen.findByText("user@example.com")).toBeInTheDocument();
    expect(
      screen.queryByRole("combobox", { name: "绑定到授权中心账号" }),
    ).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/API Key/)).not.toBeInTheDocument();

    const submitted = await save();
    expect(submitted.meta?.authBinding).toEqual(binding("acct-managed"));
    expect(submitted.meta?.providerType).toBe("codex_oauth");
    expect(JSON.parse(submitted.settingsConfig)).toEqual({
      auth: {},
      config: "",
    });
  });

  // 账号不在这台电脑上也照样能改名、备注，绑定原样保留
  it.each(["acct-managed", "deleted-account"])(
    "preserves the existing %s binding when editing a fixed Official card",
    async (accountId) => {
      const { save } = renderCodexForm({
        providerId: "codex-official",
        initialData: {
          name: "OpenAI Official",
          category: "official",
          settingsConfig: { auth: {}, config: "" },
          meta: {
            providerType: "codex_oauth",
            authBinding: binding(accountId),
          },
        },
      });
      const submitted = await save();
      expect(submitted.meta?.authBinding).toEqual(binding(accountId));
    },
  );

  it("keeps an unmarked legacy Official row on follow-login", async () => {
    const { save } = renderCodexForm({
      providerId: "legacy-unbound",
      initialData: {
        name: "Legacy Official",
        category: "official",
        settingsConfig: { auth: {}, config: "" },
      },
    });
    expect(screen.getByText("未绑定官方账号")).toBeInTheDocument();
    const submitted = await save();
    expect(submitted.meta?.authBinding).toBeUndefined();
    expect(submitted.meta?.providerType).toBeUndefined();
  });

  it.each([
    ["shows", "acct-managed"],
    ["hides", undefined],
  ])(
    "%s the managed-route hint by official identity, not only by category",
    (expected, accountId) => {
      renderCodexForm({
        providerId: "legacy-card",
        initialData: {
          name: "Legacy card",
          category: "custom",
          settingsConfig: { auth: {}, config: "" },
          meta: accountId
            ? { providerType: "codex_oauth", authBinding: binding(accountId) }
            : undefined,
        },
      });
      expect(
        screen.queryAllByText(
          /codexConfig.managedRouteHint|官方供应商的路由字段由 CC Switch 自动生成/,
        ),
      ).toHaveLength(expected === "shows" ? 1 : 0);
    },
  );
});
