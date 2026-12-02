import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiKeySection } from "@/components/providers/forms/shared/ApiKeySection";
import type { ProviderCategory } from "@/types";

const { copyText } = vi.hoisted(() => ({
  copyText: vi.fn(() => Promise.resolve()),
}));
vi.mock("@/lib/clipboard", () => ({ copyText }));

const { toast } = vi.hoisted(() => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));
vi.mock("sonner", () => ({ toast }));

it("必填提示不会拦截空 Key 提交确认", () => {
  const onSubmit = vi.fn((event: React.FormEvent) => event.preventDefault());
  render(
    <form onSubmit={onSubmit}>
      <ApiKeySection
        required
        value=""
        onChange={vi.fn()}
        shouldShowLink={false}
        websiteUrl=""
      />
      <button type="submit">保存</button>
    </form>,
  );
  const input = screen.getByLabelText("API Key *");
  expect(input).toHaveAttribute("aria-required", "true");
  expect(input).not.toHaveAttribute("required");
  fireEvent.click(screen.getByRole("button", { name: "保存" }));
  expect(onSubmit).toHaveBeenCalledTimes(1);
});

it.each<{
  category?: ProviderCategory;
  disabled?: boolean;
  required?: boolean;
}>([
  { category: "official", required: true, disabled: false },
  { category: "cloud_provider", required: true },
  { disabled: true, required: true },
  {},
])("无需校验的 Key 不标记为必填：%j", (props) => {
  render(
    <ApiKeySection
      {...props}
      value=""
      onChange={vi.fn()}
      shouldShowLink={false}
      websiteUrl=""
    />,
  );
  const input = screen.getByLabelText("API Key");
  expect(input).not.toHaveAttribute("aria-required");
  expect(input).not.toHaveAttribute("required");
});

it("提供 API Key 获取链接，不带推广内容", () => {
  render(
    <ApiKeySection
      value=""
      onChange={vi.fn()}
      shouldShowLink
      websiteUrl="https://example.com/keys"
    />,
  );
  expect(screen.getAllByRole("link")).toHaveLength(1);
  expect(screen.getByRole("link")).toHaveAttribute(
    "href",
    "https://example.com/keys",
  );
});

// 上游 9be88e3e：明文手打 Key 时不让 macOS 自动改大写、自动纠错
it("turns off autocorrect and auto-capitalization on the key input", () => {
  render(
    <ApiKeySection
      value="sk-test"
      onChange={vi.fn()}
      shouldShowLink={false}
      websiteUrl=""
    />,
  );
  const input = screen.getByLabelText("API Key");

  expect(input).toHaveAttribute("autocorrect", "off");
  expect(input).toHaveAttribute("autocapitalize", "off");
  expect(input).toHaveAttribute("spellcheck", "false");
});

// 上游 698b1b7f：标签行的「复制」按钮
describe("API Key copy button", () => {
  const renderKey = (
    props: Partial<React.ComponentProps<typeof ApiKeySection>> = {},
  ) =>
    render(
      <ApiKeySection
        value="sk-abcdef1234567890"
        onChange={vi.fn()}
        shouldShowLink={false}
        websiteUrl=""
        {...props}
      />,
    );

  it("copies the whole key from the label row", async () => {
    copyText.mockClear();
    toast.success.mockClear();
    renderKey();

    await userEvent.click(screen.getByRole("button", { name: /common\.copy/ }));

    expect(copyText).toHaveBeenCalledWith("sk-abcdef1234567890");
    expect(toast.success).toHaveBeenCalledWith("apiKeyInput.copied");
  });

  it("copies the trimmed key, matching what forms save", async () => {
    copyText.mockClear();
    renderKey({ value: "  sk-abcdef1234567890\n" });

    await userEvent.click(screen.getByRole("button", { name: /common\.copy/ }));

    expect(copyText).toHaveBeenCalledWith("sk-abcdef1234567890");
  });

  it("shows the failure toast when copying fails", async () => {
    copyText.mockRejectedValueOnce(new Error("clipboard denied"));
    toast.error.mockClear();
    renderKey();

    await userEvent.click(screen.getByRole("button", { name: /common\.copy/ }));

    expect(toast.error).toHaveBeenCalledWith("apiKeyInput.copyFailed");
  });

  it.each([
    ["the key is empty", { value: "" }],
    ["the key is whitespace only", { value: "   " }],
    ["the input is disabled", { category: "official" as const }],
  ])("hides the copy button when %s", (_name, props) => {
    renderKey(props);

    expect(
      screen.queryByRole("button", { name: /common\.copy/ }),
    ).not.toBeInTheDocument();
  });
});
