import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PiProviderForm } from "@/components/providers/forms/PiProviderForm";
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

const renderForm = (appId: "pi" | "omp", api: string) =>
  renderWithQueryClient(
    <PiProviderForm
      appId={appId}
      submitLabel="Save"
      onSubmit={() => {}}
      onCancel={() => {}}
      initialData={{ name: "gateway", settingsConfig: { api } }}
    />,
  );

const apiSelect = (api: string) => {
  const trigger = screen
    .getAllByRole("combobox")
    .find((element) => element.textContent === api);
  if (!trigger) throw new Error(`no API format select showing ${api}`);
  return trigger;
};

// 上游 8ddb73e4：Pi 的协议下拉加 Mistral 原生协议，omp 的 schema 不认它，不给
describe("PiProviderForm API formats", () => {
  let scrollIntoViewDescriptor: PropertyDescriptor | undefined;

  beforeEach(() => {
    // Radix Select 打开时会滚到选中项，jsdom 没有 scrollIntoView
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
      delete (HTMLElement.prototype as { scrollIntoView?: unknown })
        .scrollIntoView;
    }
  });

  it("offers the Mistral API format in Pi but not in omp", async () => {
    const user = userEvent.setup();
    for (const appId of ["pi", "omp"] as const) {
      const { unmount } = renderForm(appId, "openai-completions");
      await user.click(apiSelect("openai-completions"));
      await screen.findByRole("option", { name: "anthropic-messages" });
      const mistral = screen.queryByRole("option", {
        name: "mistral-conversations",
      });
      if (appId === "pi") expect(mistral).toBeInTheDocument();
      else expect(mistral).not.toBeInTheDocument();
      await user.keyboard("{Escape}");
      unmount();
    }
  });

  it("keeps showing an existing omp API value the format list no longer offers", () => {
    renderForm("omp", "mistral-conversations");
    expect(apiSelect("mistral-conversations")).toHaveTextContent(
      "mistral-conversations",
    );
  });
});
