import { fireEvent, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderWithQueryClient as render } from "../utils/testQueryClient";
import { ProviderForm } from "@/components/providers/forms/ProviderForm";
import { isValidBillingMultiplier } from "@/components/providers/forms/BillingMultiplierField";
import { GrokBuildProviderForm } from "@/components/providers/forms/GrokBuildProviderForm";

vi.mock("@/components/JsonEditor", () => ({
  default: ({ value }: { value: string }) => (
    <textarea readOnly value={value} />
  ),
}));

describe("供应商费用倍率", () => {
  it.each(["-1", "NaN", "Infinity", "1001", "1e2", "0.5oops"])(
    "拒绝 %s",
    (value) => expect(isValidBillingMultiplier(value)).toBe(false),
  );
  it.each(["", "0", "0.5", "1", "1.5", "1000"])("接受 %s", (value) =>
    expect(isValidBillingMultiplier(value)).toBe(true),
  );

  it.each(["0.25", ""])(
    "保存改过的倍率（%s），不丢其他元数据",
    async (value) => {
      const submit = vi.fn();
      render(
        <ProviderForm
          appId="claude"
          providerId="relay"
          initialData={{
            name: "Relay",
            settingsConfig: {
              env: {
                ANTHROPIC_AUTH_TOKEN: "test",
                ANTHROPIC_BASE_URL: "https://example.com",
              },
            },
            meta: { billingMultiplier: "0.5", partnerPromotionKey: "relay" },
          }}
          submitLabel="save-provider"
          onSubmit={submit}
          onCancel={vi.fn()}
        />,
      );
      const input = await screen.findByDisplayValue("0.5");
      fireEvent.change(input, { target: { value } });
      fireEvent.click(screen.getByRole("button", { name: "save-provider" }));
      await waitFor(() => expect(submit).toHaveBeenCalledOnce());
      expect(submit.mock.calls[0][0].meta.billingMultiplier).toBe(
        value || undefined,
      );
      expect(submit.mock.calls[0][0].meta.partnerPromotionKey).toBe("relay");
    },
  );

  it("官方卡不显示倍率", async () => {
    const { container } = render(
      <ProviderForm
        appId="claude"
        providerId="official"
        initialData={{
          name: "Claude Official",
          category: "official",
          settingsConfig: { env: {} },
          meta: { billingMultiplier: "0.5" },
        }}
        submitLabel="save-provider"
        onSubmit={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    await screen.findByRole("button", { name: "save-provider" });
    expect(container.querySelector("#claude-billing-multiplier")).toBeNull();
  });

  it("Grok Build 表单保存倍率", async () => {
    const submit = vi.fn();
    const { container } = render(
      <GrokBuildProviderForm
        submitLabel="Save"
        onSubmit={submit}
        onCancel={vi.fn()}
      />,
    );
    fireEvent.change(container.querySelector('input[name="name"]')!, {
      target: { value: "Relay" },
    });
    fireEvent.change(container.querySelector("#codexBaseUrl")!, {
      target: { value: "https://relay.example.com/v1" },
    });
    fireEvent.change(screen.getByLabelText("API Key *"), {
      target: { value: "secret-key" },
    });
    // Web 的 Grok Build 表单路由默认开着，高级区一开始就展开，不用再点
    fireEvent.change(container.querySelector("#codex-billing-multiplier")!, {
      target: { value: "0.25" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(submit).toHaveBeenCalledOnce());
    expect(submit.mock.calls[0][0].meta.billingMultiplier).toBe("0.25");
  });
});
