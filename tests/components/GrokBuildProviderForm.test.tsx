import { fireEvent, screen, waitFor } from "@testing-library/react";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import userEvent from "@testing-library/user-event";
import { parse as parseToml } from "smol-toml";
import { describe, expect, it, vi } from "vitest";
import { GrokBuildProviderForm } from "@/components/providers/forms/GrokBuildProviderForm";
import { expectSaveBlocked } from "../utils/saveBlocked";

vi.mock("@/components/JsonEditor", () => ({
  default: ({
    id,
    value,
    onChange,
  }: {
    id?: string;
    value: string;
    onChange: (value: string) => void;
  }) => (
    <textarea
      id={id}
      aria-label="raw-config"
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));

// 官方卡的「登录方式」读授权中心的 xAI 账号：这台机器上一个都没有
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  authApi: {
    authGetStatus: vi.fn().mockResolvedValue({
      provider: "xai_oauth",
      authenticated: false,
      default_account_id: null,
      accounts: [],
    }),
  },
}));

describe("GrokBuildProviderForm", () => {
  it("directs adding an official Grok card to the Auth Center", async () => {
    const user = userEvent.setup();
    const onAccountLoginChange = vi.fn();
    const onManageAuthAccounts = vi.fn();
    render(
      <GrokBuildProviderForm
        submitLabel="Add"
        onSubmit={vi.fn()}
        onCancel={() => {}}
        onAccountLoginChange={onAccountLoginChange}
        onManageAuthAccounts={onManageAuthAccounts}
      />,
    );

    await user.click(screen.getByRole("button", { name: /Grok Official/ }));
    expect(onAccountLoginChange).toHaveBeenCalledWith(true);
    expect(screen.queryByRole("button", { name: "Add" })).toBeNull();
    await user.click(
      screen.getByRole("button", { name: "前往授权中心管理账号" }),
    );
    expect(onManageAuthAccounts).toHaveBeenCalledWith("xai_oauth");
  });

  it("shows read-only managed account info and preserves authBinding without a login-method picker", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    const onManageAuthAccounts = vi.fn();
    render(
      <GrokBuildProviderForm
        providerId="grok-official-2"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        onManageAuthAccounts={onManageAuthAccounts}
        initialData={{
          name: "Grok Official (a@example.com)",
          category: "official",
          settingsConfig: { config: "" },
          meta: {
            authBinding: {
              source: "managed_account",
              authProvider: "xai_oauth",
              accountId: "user-a",
            },
          },
        }}
      />,
    );

    // 官方卡显示只读账号信息，不显示登录方式下拉框或 API Key / 模型等字段
    expect(screen.queryByRole("combobox", { name: "登录方式" })).toBeNull();
    expect(document.querySelector("#codexBaseUrl")).toBeNull();
    // 这台电脑的授权中心里没有这个号：照样显示出来，不悄悄改成跟随 Grok CLI 登录
    expect(await screen.findByText("不在这台电脑上的账号")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "前往授权中心" }));
    expect(onManageAuthAccounts).toHaveBeenCalledWith("xai_oauth");

    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(onSubmit).toHaveBeenCalledTimes(1);
    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.presetCategory).toBe("official");
    expect(submitted.meta.authBinding).toEqual({
      source: "managed_account",
      authProvider: "xai_oauth",
      accountId: "user-a",
    });
  });

  it("leaves an unbound official card following the Grok CLI sign-in", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    render(
      <GrokBuildProviderForm
        providerId="grokbuild-official"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{
          name: "Grok Official",
          category: "official",
          settingsConfig: { config: "" },
        }}
      />,
    );

    expect(screen.getByText("未绑定官方账号")).toBeTruthy();
    expect(screen.queryByText("跟随 Grok CLI 登录")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(onSubmit).toHaveBeenCalledTimes(1);
    expect(onSubmit.mock.calls[0][0].meta?.authBinding).toBeUndefined();
  });

  it("preserves the live global baseline across preset changes", async () => {
    const user = userEvent.setup();
    render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={vi.fn()}
        onCancel={vi.fn()}
        providerLiveBase={{
          config:
            "[ui]\ntheme = 'live-theme'\n[mcp_servers.mine]\ncommand = 'local'\n",
        }}
      />,
    );
    const readConfig = () =>
      parseToml(
        (screen.getByLabelText("raw-config") as HTMLTextAreaElement).value,
      );
    expect(readConfig()).toMatchObject({
      ui: { theme: "live-theme" },
      mcp_servers: { mine: { command: "local" } },
    });
    await user.click(screen.getByRole("button", { name: /PatewayAI/ }));
    expect(readConfig()).toMatchObject({
      ui: { theme: "live-theme" },
      mcp_servers: { mine: { command: "local" } },
    });
  });
  it("offers curated Grok Build presets and applies one", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={() => {}}
        onCancel={() => {}}
      />,
    );

    // 国产官方直连（cn_official）不在 Grok Build 预设列表里
    expect(screen.queryByRole("button", { name: /BytePlus/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /Kimi/ })).toBeNull();

    await user.click(screen.getByRole("button", { name: /PatewayAI/ }));

    const baseUrlInput =
      container.querySelector<HTMLInputElement>("#codexBaseUrl");
    const nameInput =
      container.querySelector<HTMLInputElement>('input[name="name"]');
    expect(baseUrlInput?.value).toBe("https://api.pateway.ai/v1");
    expect(nameInput?.value).toBe("PatewayAI");
  });

  it("links get-API-key to the preset website when it has no apiKeyUrl", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={() => {}}
        onCancel={() => {}}
      />,
    );

    await user.click(screen.getByRole("button", { name: /88API/ }));

    const websiteInput = container.querySelector<HTMLInputElement>(
      'input[name="websiteUrl"]',
    );
    expect(websiteInput?.value).toBe("https://88api.net");
    expect(screen.getByRole("link", { name: /API Key/ })).toHaveAttribute(
      "href",
      "https://88api.net",
    );
  });

  it("submits a complete config.toml payload with Grok defaults", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
      />,
    );

    const nameInput =
      container.querySelector<HTMLInputElement>('input[name="name"]');
    const baseUrlInput =
      container.querySelector<HTMLInputElement>("#codexBaseUrl");
    expect(nameInput).not.toBeNull();
    expect(baseUrlInput).not.toBeNull();

    fireEvent.change(nameInput!, { target: { value: "Example Relay" } });
    fireEvent.change(baseUrlInput!, {
      target: { value: "https://relay.example.com/v1" },
    });
    fireEvent.change(screen.getByLabelText("API Key"), {
      target: { value: "secret-key" },
    });
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(onSubmit).toHaveBeenCalledTimes(1);
    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.icon).toBe("");
    const settings = JSON.parse(submitted.settingsConfig);
    const config = parseToml(settings.config) as any;

    expect(config.models.default).toBe("grok-4.7");
    expect(config.model["grok-4.7"]).toEqual({
      model: "grok-4.7",
      base_url: "https://relay.example.com/v1",
      name: "Example Relay",
      api_key: "secret-key",
      api_backend: "responses",
      context_window: 500000,
    });
  });

  it("uses the Codex-style advanced section without redundant Grok fields", () => {
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={() => {}}
        onCancel={() => {}}
      />,
    );

    expect(container.querySelector("#grokbuild-profile")).toBeNull();
    expect(container.querySelector("#grokbuild-api-backend")).toBeNull();
    expect(
      screen.getByText(/高级选项|providerForm\.advancedOptionsToggle/),
    ).toBeInTheDocument();
    expect(container.querySelector("#grokbuild-context-window")).toHaveValue(
      "500000",
    );
    expect(
      screen.getByText(/上游格式|codexConfig\.upstreamFormatLabel/),
    ).toBeInTheDocument();
  });

  it.each([
    ["openai_chat", "chat_completions"],
    ["gemini_native", "responses"],
  ] as const)(
    "keeps the Grok client on Responses when the upstream uses %s",
    async (apiFormat, apiBackend) => {
      const user = userEvent.setup();
      const onSubmit = vi.fn();
      const configToml = `[models]
default = "grok-4.5"

[model."grok-4.5"]
model = "grok-4.5"
base_url = "https://relay.example.com/v1"
name = "Chat Relay"
api_key = "secret-key"
api_backend = "${apiBackend}"
context_window = 500000
`;
      render(
        <GrokBuildProviderForm
          providerId="chat-relay"
          submitLabel="Save"
          onSubmit={onSubmit}
          onCancel={() => {}}
          initialData={{
            name: "Chat Relay",
            category: "custom",
            settingsConfig: { config: configToml },
            meta: { apiFormat },
          }}
        />,
      );

      await user.click(screen.getByRole("button", { name: "Save" }));

      expect(onSubmit).toHaveBeenCalledTimes(1);
      const submitted = onSubmit.mock.calls[0][0];
      const settings = JSON.parse(submitted.settingsConfig);
      const config = parseToml(settings.config) as any;
      expect(submitted.meta.apiFormat).toBe(apiFormat);
      const selected = config.model[config.models.default];
      expect(selected.api_backend).toBe("responses");
      expect(selected.model).toBe("grok-4.5");
      expect(selected.base_url).toBe("https://relay.example.com/v1");
    },
  );

  it("locks the form and keeps the text as typed while the TOML is broken", async () => {
    const onSubmit = vi.fn();
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
      />,
    );

    // 刚打开的空表单不该有红字
    expect(screen.queryByText(/Invalid config\.toml:/)).toBeNull();

    const raw = screen.getByLabelText<HTMLTextAreaElement>("raw-config");
    const broken = '[ui]\ntheme = "dark"\n[models';
    fireEvent.change(raw, { target: { value: broken } });

    expect(screen.getByText(/Invalid config\.toml:/)).toBeInTheDocument();
    expect(container.querySelector("#codexBaseUrl")).toBeDisabled();
    await expectSaveBlocked(
      screen.getByRole("button", { name: "Save" }),
      onSubmit,
      "grokbuild-config-toml",
    );
    expect(raw.value).toBe(broken);

    fireEvent.change(raw, { target: { value: '[ui]\ntheme = "dark"\n' } });
    expect(container.querySelector("#codexBaseUrl")).toBeEnabled();
    fireEvent.change(container.querySelector("#codexBaseUrl")!, {
      target: { value: "https://relay.example.com/v1" },
    });
    expect(parseToml(raw.value)).toMatchObject({ ui: { theme: "dark" } });
  });

  it("points at each unfilled field when saving", async () => {
    const onSubmit = vi.fn();
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
      />,
    );
    const save = screen.getByRole("button", { name: "Save" });
    const type = (selector: string, value: string) =>
      fireEvent.change(container.querySelector(selector)!, {
        target: { value },
      });

    await expectSaveBlocked(save, onSubmit, "name");
    type('input[name="name"]', "Relay");
    await expectSaveBlocked(
      save,
      onSubmit,
      "codexApiKey",
      "providerForm.validation.apiKeyRequired",
    );
    type("#codexApiKey", "sk-test");
    await expectSaveBlocked(
      save,
      onSubmit,
      "codexBaseUrl",
      "providerForm.validation.urlRequired",
    );
    type("#codexBaseUrl", "https://relay.example.com/v1");

    // Web 的高级区一开始就展开；收起后保存会重新展开并跳到出错的那一项
    type("#codex-billing-multiplier", "abc");
    fireEvent.click(
      screen.getByRole("button", {
        name: /高级选项|providerForm\.advancedOptionsToggle/,
      }),
    );
    expect(container.querySelector("#codex-billing-multiplier")).toBeNull();
    await expectSaveBlocked(save, onSubmit, "codex-billing-multiplier");
  });

  it("accepts an env_key card without an API key", async () => {
    const onSubmit = vi.fn();
    render(
      <GrokBuildProviderForm
        providerId="env-relay"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{
          name: "Env Relay",
          settingsConfig: {
            config: `[models]
default = "grok-4.7"

[model."grok-4.7"]
model = "grok-4.7"
base_url = "https://relay.example.com/v1"
name = "Env Relay"
env_key = "RELAY_KEY"
api_backend = "responses"
context_window = 500000
`,
          },
        }}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledOnce());
    const { config } = JSON.parse(onSubmit.mock.calls[0][0].settingsConfig);
    expect((parseToml(config) as any).model["grok-4.7"].env_key).toBe(
      "RELAY_KEY",
    );
  });

  it("loads edit-mode values and does not resubmit stale custom endpoints", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    const config = `[models]
default = "existing-profile"

[model."existing-profile"]
model = "grok-upstream"
base_url = "https://existing.example.com/v1"
name = "Existing Relay"
api_key = "existing-key"
api_backend = "responses"
context_window = 250000
`;
    const { container } = render(
      <GrokBuildProviderForm
        providerId="existing-provider"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{
          name: "Existing Relay",
          settingsConfig: { config },
          meta: {
            custom_endpoints: {
              "https://deleted.example.com/v1": {
                url: "https://deleted.example.com/v1",
                addedAt: 1,
              },
            },
          },
        }}
      />,
    );

    expect(container.querySelector("#grokbuild-profile")).toBeNull();
    expect(
      container.querySelector<HTMLInputElement>("#codexModelName")?.value,
    ).toBe("grok-upstream");
    expect(
      container.querySelector<HTMLInputElement>("#codexBaseUrl")?.value,
    ).toBe("https://existing.example.com/v1");

    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(onSubmit).toHaveBeenCalledTimes(1);
    expect(onSubmit.mock.calls[0][0].meta.custom_endpoints).toBeUndefined();
  });

  it("preserves env_key while updating structured fields", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    const config = `[models]
default = "grok-profile"

[model."grok-profile"]
model = "grok-4.5"
base_url = "https://old.example.com/v1"
name = "Env Relay"
env_key = "XAI_API_KEY"
api_backend = "responses"
context_window = 500000
`;
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{
          name: "Env Relay",
          category: "custom",
          settingsConfig: { config },
        }}
      />,
    );

    fireEvent.change(container.querySelector("#codexBaseUrl")!, {
      target: { value: "https://new.example.com/v1" },
    });
    fireEvent.change(container.querySelector("#codex-custom-user-agent")!, {
      target: { value: "claude-cli/2.1.161" },
    });
    await user.click(screen.getByRole("button", { name: "Save" }));

    const payload = onSubmit.mock.calls[0][0];
    const settings = JSON.parse(payload.settingsConfig);
    const parsed = parseToml(settings.config) as any;
    expect(parsed.model["grok-profile"]).toMatchObject({
      base_url: "https://new.example.com/v1",
      env_key: "XAI_API_KEY",
      api_backend: "responses",
    });
    expect(parsed.model["grok-profile"]).not.toHaveProperty("api_key");
    expect(payload.meta.customUserAgent).toBe("claude-cli/2.1.161");
  });

  it("allows official providers to save empty config metadata", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{
          name: "Grok Official",
          category: "official",
          settingsConfig: { config: "" },
          icon: "grok",
          meta: { customUserAgent: "stale-agent" },
        }}
      />,
    );

    await user.click(screen.getByRole("button", { name: "Save" }));

    const payload = onSubmit.mock.calls[0][0];
    expect(JSON.parse(payload.settingsConfig)).toEqual({ config: "" });
    expect(payload.presetCategory).toBe("official");
    expect(payload.meta.customUserAgent).toBeUndefined();
  });

  // 上游 0f72ad485（#7724）：官方卡编辑页也能改 config.toml 里的全局设置，只校验语法；
  // 新增官方账号去授权中心，不显示编辑器。
  it("offers the config editor on official entries and passes edits through", async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn();
    render(
      <GrokBuildProviderForm
        providerId="grokbuild-official"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{
          name: "Grok Official",
          category: "official",
          settingsConfig: { config: "" },
        }}
      />,
    );

    const editor = screen.getByLabelText("raw-config");
    // 编辑器排在账号信息后面
    expect(
      screen.getByText("未绑定官方账号").compareDocumentPosition(editor) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    fireEvent.change(editor, { target: { value: "[ui" } });
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(onSubmit).not.toHaveBeenCalled();

    fireEvent.change(editor, {
      target: { value: '[ui]\ntheme = "dark"\n' },
    });
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(onSubmit).toHaveBeenCalledTimes(1);
    const submitted = onSubmit.mock.calls[0][0];
    expect(submitted.presetCategory).toBe("official");
    expect(JSON.parse(submitted.settingsConfig)).toEqual({
      config: '[ui]\ntheme = "dark"\n',
    });
  });

  it("shows no config editor for the official preset when adding", async () => {
    const user = userEvent.setup();
    render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={() => {}}
        onCancel={() => {}}
      />,
    );

    await user.click(screen.getByRole("button", { name: /Grok Official/ }));

    expect(screen.queryByLabelText("raw-config")).toBeNull();
  });

  it("使用 Grok Build 文案而不是 Codex 专属提示", () => {
    const config = `[models]
default = "grok-4.5"

[model."grok-4.5"]
model = "grok-4.5"
base_url = "https://relay.example.com/v1"
name = "Chat Relay"
api_key = "secret-key"
api_backend = "chat_completions"
context_window = 500000
`;
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={() => {}}
        onCancel={() => {}}
        initialData={{
          name: "Chat Relay",
          category: "custom",
          settingsConfig: { config },
          meta: { apiFormat: "openai_chat" },
        }}
      />,
    );

    expect(
      container.querySelector<HTMLInputElement>("#codexModelName")?.placeholder,
    ).toBe("grokBuild.defaultModelPlaceholder");
    expect(screen.getByText("grokBuild.defaultModelHint")).toBeInTheDocument();
    expect(screen.queryByText("codexConfig.defaultModelHint")).toBeNull();
  });
});
