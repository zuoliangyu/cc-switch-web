import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CodexConfigSection } from "@/components/providers/forms/CodexConfigSections";

vi.mock("@/components/JsonEditor", () => ({ default: () => null }));

const windowOption = (size: "500K" | "1M") =>
  screen.getByLabelText(
    new RegExp(`codexConfig.contextWindow${size}|${size} 上下文窗口`),
  );
const limit = () =>
  screen.getByLabelText(/codexConfig.autoCompactLimit|压缩阈值/);

const renderSection = (value: string) => {
  const onChange = vi.fn();
  render(
    <CodexConfigSection
      keyFieldMode
      value={value}
      onChange={onChange}
      useCommonConfig={false}
      onCommonConfigToggle={vi.fn()}
      onEditCommonConfig={vi.fn()}
    />,
  );
  return onChange;
};

describe("Codex 上下文窗口预设（上游 ac35fdabc）", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("切换窗口时默认阈值跟着换，取消后两个覆盖都删掉", () => {
    const original =
      'model = "example"\n[profiles.work]\nmodel_context_window = 128000\n';
    const onChange = renderSection(original);
    expect(limit()).toBeDisabled();

    fireEvent.click(windowOption("500K"));
    expect(windowOption("500K")).toBeChecked();
    expect(limit()).toHaveValue("450000");
    expect(onChange).toHaveBeenLastCalledWith(
      expect.stringContaining(
        "model_context_window = 500000\nmodel_auto_compact_token_limit = 450000",
      ),
    );

    fireEvent.click(windowOption("1M"));
    expect(windowOption("500K")).not.toBeChecked();
    expect(limit()).toHaveValue("900000");
    fireEvent.click(windowOption("500K"));
    expect(windowOption("1M")).not.toBeChecked();
    expect(limit()).toHaveValue("450000");
    fireEvent.click(windowOption("500K"));
    expect(limit()).toBeDisabled();
    expect(onChange).toHaveBeenLastCalledWith(original);
  });

  it("认得 TOML 里的 500K，放得下的自定义阈值保留", () => {
    const onChange = renderSection(
      "model_context_window = 500_000\nmodel_auto_compact_token_limit = 420000\n",
    );
    expect(windowOption("500K")).toBeChecked();
    expect(limit()).toBeEnabled();
    expect(limit()).toHaveValue("420000");
    fireEvent.click(windowOption("1M"));
    expect(onChange).toHaveBeenLastCalledWith(
      "model_context_window = 1000000\nmodel_auto_compact_token_limit = 420000\n",
    );
  });

  it("新窗口放不下的阈值换成默认值，还没落下的输入不会在切换后写回来", () => {
    vi.useFakeTimers();
    const onChange = renderSection(
      "model_context_window = 1000000\nmodel_auto_compact_token_limit = 800000\n",
    );
    fireEvent.change(limit(), { target: { value: "700000" } });
    fireEvent.click(windowOption("500K"));
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith(
      "model_context_window = 500000\nmodel_auto_compact_token_limit = 450000\n",
    );
  });
});
