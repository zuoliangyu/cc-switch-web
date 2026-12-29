import { fireEvent, screen, waitFor } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PiProviderForm } from "@/components/providers/forms/PiProviderForm";
import { STEPCODE_OFFICIAL_AUTH_PROVIDER } from "@/config/stepcodeProviderPresets";
import { server } from "../msw/server";
import { expectSaveBlocked } from "../utils/saveBlocked";
import { renderWithQueryClient } from "../utils/testQueryClient";

// 上游 PiProviderForm.test.tsx 里 Step Code 那几条，按 Web 的 Pi 表单改写。

vi.mock("sonner", () => ({
  toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));
vi.mock("@/components/JsonEditor", () => ({
  default: () => null,
}));
vi.mock("@/components/providers/forms/PiModelsEditor", () => ({
  PiModelsEditor: () => null,
}));

const model = {
  id: "model-a",
  name: "Model A",
  reasoning: false,
  input: ["text"],
  contextWindow: 128000,
  maxTokens: 8192,
};

const nativeAuth = (ids: string[]) =>
  server.use(
    http.post("http://runtime.local/get_stepcode_current_state", () =>
      HttpResponse.json({
        enabledProviderIds: [],
        defaultProviderId: null,
        defaultModel: null,
        nativeAuthProviderIds: ids,
      }),
    ),
  );

const renderForm = (
  props: Partial<React.ComponentProps<typeof PiProviderForm>> = {},
) => {
  const onSubmit = vi.fn().mockResolvedValue(undefined);
  renderWithQueryClient(
    <PiProviderForm
      appId="stepcode"
      submitLabel="Save"
      onSubmit={onSubmit}
      onCancel={() => {}}
      {...props}
    />,
  );
  return onSubmit;
};

const settingsConfig = {
  api: "openai-completions",
  baseUrl: "https://example.com/v1",
  models: [model],
};

describe("Step Code provider form", () => {
  beforeEach(() => nativeAuth([]));

  it.each(["step", "STEP", " Step "])(
    "rejects the reserved key %j",
    async (value) => {
      const onSubmit = renderForm();
      fireEvent.change(screen.getByLabelText("opencode.providerKey"), {
        target: { value },
      });
      expect(
        await screen.findByText("stepcode.errors.reservedStepKey"),
      ).toBeInTheDocument();
      await expectSaveBlocked(
        screen.getByRole("button", { name: "Save" }),
        onSubmit,
        "pi-provider-key",
        "stepcode.errors.reservedStepKey",
      );
    },
  );

  it("saves without a key when auth.json already signs in this provider", async () => {
    nativeAuth(["custom"]);
    const onSubmit = renderForm({
      providerId: "custom",
      initialData: { name: "Native", settingsConfig },
    });
    // 状态读到之前仍按要填 Key 处理：等到能保存为止
    await waitFor(() => {
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(onSubmit).toHaveBeenCalled();
    });
    expect(
      JSON.parse(onSubmit.mock.calls[0][0].settingsConfig),
    ).not.toHaveProperty("apiKey");
  });

  it("requires a key for models even on a local server", async () => {
    nativeAuth(["other"]);
    const onSubmit = renderForm({
      providerId: "local",
      initialData: {
        name: "Local",
        settingsConfig: {
          ...settingsConfig,
          baseUrl: "http://localhost:4000/v1",
        },
      },
    });
    await expectSaveBlocked(
      screen.getByRole("button", { name: "Save" }),
      onSubmit,
      "pi-provider-api-key",
      "providerForm.validation.apiKeyRequired",
    );
  });

  it("keeps the key of a saved provider locked even when it is not enabled", async () => {
    renderForm({
      providerId: "saved-provider",
      initialData: { name: "Saved", settingsConfig },
    });
    expect(screen.getByLabelText("opencode.providerKey")).toBeDisabled();
    expect(
      await screen.findByText("opencode.providerKeyLockedHint"),
    ).toBeInTheDocument();
  });

  it("sends Step Plan sign-in to the Auth Center instead of creating a card", async () => {
    const onManageAuthAccounts = vi.fn();
    const onSubmit = renderForm({ onManageAuthAccounts });
    fireEvent.click(screen.getByText("stepcode.official.presetName"));
    expect(
      screen.queryByLabelText("opencode.providerKey"),
    ).not.toBeInTheDocument();
    fireEvent.click(
      await screen.findByRole("button", {
        name: /officialManaged\.manageAccounts|前往授权中心管理账号/,
      }),
    );
    expect(onManageAuthAccounts).toHaveBeenCalledWith(
      STEPCODE_OFFICIAL_AUTH_PROVIDER,
    );
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it("keeps the account binding when an official card is renamed", async () => {
    const meta = {
      authBinding: {
        source: "managed_account" as const,
        authProvider: STEPCODE_OFFICIAL_AUTH_PROVIDER,
        accountId: "1@step_plan",
      },
    };
    const onSubmit = renderForm({
      providerId: "stepcode-official-1",
      initialData: {
        name: "Step Plan",
        category: "official",
        settingsConfig: {},
        meta,
      },
    });
    expect(
      screen.queryByLabelText("opencode.providerKey"),
    ).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("provider.name"), {
      target: { value: "Work" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledOnce());
    expect(onSubmit.mock.calls[0][0]).toMatchObject({
      name: "Work",
      settingsConfig: "{}",
      presetCategory: "official",
      providerKey: "stepcode-official-1",
      meta,
    });
  });
});
