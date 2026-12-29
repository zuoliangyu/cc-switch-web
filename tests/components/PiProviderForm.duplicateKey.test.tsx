import { fireEvent, screen, waitFor } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { describe, expect, it, vi } from "vitest";
import { PiProviderForm } from "@/components/providers/forms/PiProviderForm";
import type { Provider } from "@/types";
import { server } from "../msw/server";
import { setProviders } from "../msw/state";
import { expectSaveBlocked } from "../utils/saveBlocked";
import { renderWithQueryClient } from "../utils/testQueryClient";

vi.mock("sonner", () => ({
  toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));
vi.mock("@/components/JsonEditor", () => ({
  default: () => null,
}));
vi.mock("@/components/providers/forms/PiModelsEditor", () => ({
  PiModelsEditor: () => null,
}));

const existing: Provider = {
  id: "taken",
  name: "Taken",
  settingsConfig: { name: "Taken", models: [] },
};

describe("Pi provider key (upstream 1e2559ef / 5f642640)", () => {
  it("flags a key another Pi card already uses and blocks saving", async () => {
    setProviders("pi", { taken: existing });
    const onSubmit = vi.fn();
    renderWithQueryClient(
      <PiProviderForm
        appId="pi"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
      />,
    );

    const key = screen.getByLabelText("opencode.providerKey");
    fireEvent.change(key, { target: { value: "taken" } });
    expect(
      await screen.findByText("opencode.providerKeyDuplicate"),
    ).toBeInTheDocument();
    expect(key).toHaveAttribute("aria-invalid", "true");

    await expectSaveBlocked(
      screen.getByRole("button", { name: "Save" }),
      onSubmit,
      "pi-provider-key",
      "opencode.providerKeyDuplicate",
    );

    fireEvent.change(key, { target: { value: "fresh" } });
    expect(
      screen.queryByText("opencode.providerKeyDuplicate"),
    ).not.toBeInTheDocument();
  });

  // 上游 ceca75fd4：还在实际配置里的卡锁住标识，移除后可以改
  const renderEdit = (appId: "pi" | "omp", onSubmit = vi.fn()) => {
    renderWithQueryClient(
      <PiProviderForm
        appId={appId}
        providerId="saved-provider"
        submitLabel="Save"
        onSubmit={onSubmit}
        onCancel={() => {}}
        initialData={{ name: "Saved provider", settingsConfig: {} }}
      />,
    );
    return { onSubmit, key: screen.getByLabelText("opencode.providerKey") };
  };

  it.each(["pi", "omp"] as const)(
    "submits a renamed %s key after removal from live config",
    async (appId) => {
      const { key, onSubmit } = renderEdit(
        appId,
        vi.fn().mockResolvedValue(undefined),
      );
      await waitFor(() => expect(key).toBeEnabled());
      fireEvent.change(key, { target: { value: "renamed-provider" } });
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1));
      expect(onSubmit.mock.calls[0][0].providerKey).toBe("renamed-provider");
    },
  );

  it.each(["pi", "omp"] as const)(
    "blocks renaming a %s provider to an existing key",
    async (appId) => {
      setProviders(appId, { taken: existing });
      const { key, onSubmit } = renderEdit(appId);
      await waitFor(() => expect(key).toBeEnabled());
      fireEvent.change(key, { target: { value: "taken" } });
      expect(
        await screen.findByText("opencode.providerKeyDuplicate"),
      ).toBeInTheDocument();
      await expectSaveBlocked(
        screen.getByRole("button", { name: "Save" }),
        onSubmit,
        "pi-provider-key",
      );
    },
  );

  it.each(["pi", "omp"] as const)(
    "keeps the %s provider key locked while the live state is unresolved",
    async (appId) => {
      let respond!: () => void;
      const ready = new Promise<void>((resolve) => {
        respond = resolve;
      });
      server.use(
        http.post(
          `http://runtime.local/get_${appId}_current_state`,
          async () => {
            await ready;
            return HttpResponse.json({
              enabledProviderIds: ["saved-provider"],
              defaultProviderId: "saved-provider",
            });
          },
        ),
      );
      const { key } = renderEdit(appId);
      expect(key).toBeDisabled();
      respond();
      expect(
        await screen.findByText("opencode.providerKeyLockedHint"),
      ).toBeInTheDocument();
      expect(key).toBeDisabled();
      expect(key).toHaveValue("saved-provider");
    },
  );

  it("keeps request headers in a collapsed advanced section", () => {
    renderWithQueryClient(
      <PiProviderForm
        appId="pi"
        submitLabel="Save"
        onSubmit={vi.fn()}
        onCancel={() => {}}
      />,
    );
    const toggle = screen.getByRole("button", {
      name: "providerForm.advancedOptionsToggle",
    });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
  });
});
