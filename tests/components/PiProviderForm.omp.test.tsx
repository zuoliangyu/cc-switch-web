import { fireEvent, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { parse as parseYaml, stringify as stringifyYaml } from "yaml";
import { PiProviderForm } from "@/components/providers/forms/PiProviderForm";
import { ompProviderPresets } from "@/config/ompProviderPresets";
import { renderWithQueryClient } from "../utils/testQueryClient";
import { expectSaveBlocked } from "../utils/saveBlocked";

vi.mock("sonner", () => ({
  toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));
vi.mock("@/components/JsonEditor", () => ({
  default: ({
    id,
    value,
    onChange,
    ariaLabel,
  }: {
    id?: string;
    value: string;
    onChange: (value: string) => void;
    ariaLabel?: string;
  }) => (
    <textarea
      id={id}
      aria-label={ariaLabel ?? "JSON"}
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));
vi.mock("@/components/providers/forms/PiModelsEditor", () => ({
  PiModelsEditor: () => null,
}));

const model = {
  id: "model-a",
  name: "Model A",
  reasoning: true,
  input: ["text"],
  contextWindow: 128000,
  maxTokens: 8192,
};
const config = {
  baseUrl: "https://api.example.com/v1",
  apiKey: "EXAMPLE_API_KEY",
  api: "openai-completions",
  models: [model],
};

const renderForm = (onSubmit = vi.fn()) => {
  renderWithQueryClient(
    <PiProviderForm
      appId="omp"
      providerId="managed"
      initialData={{ name: "Managed", settingsConfig: config }}
      submitLabel="Save"
      onSubmit={onSubmit}
      onCancel={() => {}}
    />,
  );
  return onSubmit;
};
const editor = () =>
  screen.getByLabelText(
    "providerForm.nativeConfig.title",
  ) as HTMLTextAreaElement;
const submitted = (onSubmit: ReturnType<typeof vi.fn>) =>
  JSON.parse(onSubmit.mock.calls[0][0].settingsConfig);

describe("Oh My Pi provider form", () => {
  it("shows the provider as its providers node in models.yml", async () => {
    renderForm();
    await waitFor(() =>
      expect(editor().value.startsWith("providers:\n  managed:\n")).toBe(true),
    );
    expect(parseYaml(editor().value)).toEqual({
      providers: { managed: config },
    });
  });

  it("saves without a provider-level name, which omp's schema does not define", async () => {
    const onSubmit = renderForm();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalled());
    expect(submitted(onSubmit)).not.toHaveProperty("name");
    expect(onSubmit.mock.calls[0][0].name).toBe("Managed");
  });

  it("drops Pi's thinkingLevelMap and allows no models when discovery is on", async () => {
    const onSubmit = renderForm();
    await waitFor(() => expect(editor().value).not.toBe(""));
    fireEvent.change(editor(), {
      target: {
        value: stringifyYaml({
          providers: {
            managed: {
              ...config,
              discovery: { type: "openai-models-list" },
              models: [],
            },
          },
        }),
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalled());
    expect(submitted(onSubmit)).toMatchObject({
      discovery: { type: "openai-models-list" },
      models: [],
    });

    onSubmit.mockClear();
    fireEvent.change(editor(), {
      target: {
        value: stringifyYaml({
          providers: {
            managed: {
              ...config,
              models: [{ ...model, thinkingLevelMap: { high: "high" } }],
            },
          },
        }),
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalled());
    expect(submitted(onSubmit).models[0]).not.toHaveProperty(
      "thinkingLevelMap",
    );
  });

  // 没填的项等点了保存再一起标红；Pi 的自定义卡可以不带 Key，omp 的后端不收没有 Key 的
  it.each([
    ["pi", false],
    ["omp", true],
  ] as const)(
    "lists every unfilled field of a blank %s card at once",
    async (appId, needsApiKey) => {
      const onSubmit = vi.fn();
      renderWithQueryClient(
        <PiProviderForm
          appId={appId}
          submitLabel="Save"
          onSubmit={onSubmit}
          onCancel={() => {}}
        />,
      );
      expect(
        screen.queryByText("providerForm.validation.urlRequired"),
      ).not.toBeInTheDocument();
      await expectSaveBlocked(
        screen.getByRole("button", { name: "Save" }),
        onSubmit,
        "pi-provider-key",
        "opencode.providerKeyRequired",
      );
      expect(
        screen.getByText("providerForm.fillSupplierName"),
      ).toBeInTheDocument();
      expect(
        document.getElementById("pi-provider-url-error"),
      ).toHaveTextContent("providerForm.validation.urlRequired");
      expect(
        Boolean(document.getElementById("pi-provider-api-key-error")),
      ).toBe(needsApiKey);
    },
  );

  // omp 的 validate_provider：有模型时节点自己要有地址和 Key，编辑也一样；auth 为 none 时不用 Key
  it("applies omp's own address and key rules when editing", async () => {
    const onSubmit = vi.fn();
    const edit = (settingsConfig: Record<string, unknown>) =>
      renderWithQueryClient(
        <PiProviderForm
          appId="omp"
          providerId="gateway"
          submitLabel="Save"
          onSubmit={onSubmit}
          onCancel={() => {}}
          initialData={{ name: "Gateway", settingsConfig }}
        />,
      );
    const first = edit({ api: config.api, models: config.models });
    await expectSaveBlocked(
      screen.getByRole("button", { name: "Save" }),
      onSubmit,
      "pi-provider-url",
      "providerForm.validation.urlRequired",
    );
    expect(
      document.getElementById("pi-provider-api-key-error"),
    ).toHaveTextContent("providerForm.validation.apiKeyRequired");
    first.unmount();

    const { apiKey: _apiKey, ...keyless } = config;
    edit({ ...keyless, auth: "none" });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onSubmit).toHaveBeenCalledOnce());
  });

  it("refuses to save a YAML draft that names another node", async () => {
    const onSubmit = renderForm();
    await waitFor(() => expect(editor().value).not.toBe(""));
    fireEvent.change(editor(), {
      target: { value: stringifyYaml({ providers: { other: config } }) },
    });
    expect(
      screen.getByText("providerForm.nativeConfig.scope"),
    ).toBeInTheDocument();
    // 读不通时上面的字段锁住，改好才能继续填
    expect(screen.getByLabelText("pi.provider.baseUrl")).toBeDisabled();
    await expectSaveBlocked(
      screen.getByRole("button", { name: "Save" }),
      onSubmit,
      "pi-settings-config",
    );
  });

  it("uses the Oh My Pi presets, which omit what omp's schema rejects", () => {
    expect(ompProviderPresets.length).toBeGreaterThan(0);
    for (const preset of ompProviderPresets) {
      expect(preset.settingsConfig).not.toHaveProperty("name");
    }
  });
});
