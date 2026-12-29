import type { ReactNode } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { CommonConfigEditor } from "@/components/providers/forms/CommonConfigEditor";

vi.mock("@/components/common/FullScreenPanel", () => ({
  FullScreenPanel: ({
    isOpen,
    title,
    onClose,
    children,
    footer,
  }: {
    isOpen: boolean;
    title: string;
    onClose: () => void;
    children: ReactNode;
    footer?: ReactNode;
  }) =>
    isOpen ? (
      <div data-testid="common-config-panel">
        <button type="button" onClick={onClose}>
          panel-close
        </button>
        <h2>{title}</h2>
        <div>{children}</div>
        <div>{footer}</div>
      </div>
    ) : null,
}));

vi.mock("@/components/JsonEditor", () => ({
  default: ({
    value,
    onChange,
  }: {
    value: string;
    onChange: (value: string) => void;
  }) => (
    <textarea
      aria-label="settings-json-editor"
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));

function renderEditor(value: string, onChange = vi.fn()) {
  render(
    <CommonConfigEditor
      value={value}
      onChange={onChange}
      useCommonConfig={false}
      onCommonConfigToggle={() => {}}
      commonConfigSnippet="{}"
      onCommonConfigSnippetChange={() => {}}
      commonConfigError=""
      onEditClick={() => {}}
      isModalOpen={false}
      onModalClose={() => {}}
    />,
  );
  return onChange;
}

const hideAttributionCheckbox = () =>
  screen.getByRole("checkbox", { name: "claudeConfig.hideAttribution" });

describe("CommonConfigEditor hide attribution toggle", () => {
  it("requires sessionUrl=false to treat attribution as hidden", () => {
    renderEditor(
      JSON.stringify({ attribution: { commit: "", pr: "" } }, null, 2),
    );

    expect(hideAttributionCheckbox()).not.toBeChecked();
  });

  it("disables commit, PR, and session URL attribution", () => {
    const onChange = renderEditor("{}");

    fireEvent.click(hideAttributionCheckbox());

    expect(onChange).toHaveBeenCalledTimes(1);
    expect(JSON.parse(onChange.mock.calls[0][0])).toEqual({
      attribution: {
        commit: "",
        pr: "",
        sessionUrl: false,
      },
    });
  });
});

// 上游 209cfa552、40ada7228：不再提供这两个开关，已保存的值保留。
describe("CommonConfigEditor removed toggles", () => {
  it("keeps saved Tool Search and Artifact values", () => {
    const onChange = renderEditor(
      JSON.stringify({
        env: { ENABLE_TOOL_SEARCH: "false", CLAUDE_CODE_DISABLE_ARTIFACT: "1" },
      }),
    );

    expect(
      screen.queryByRole("checkbox", { name: "claudeConfig.enableToolSearch" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("checkbox", { name: "claudeConfig.disableArtifact" }),
    ).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("checkbox", { name: "claudeConfig.disableAutoUpgrade" }),
    );

    expect(JSON.parse(onChange.mock.calls[0][0])).toEqual({
      env: {
        ENABLE_TOOL_SEARCH: "false",
        CLAUDE_CODE_DISABLE_ARTIFACT: "1",
        DISABLE_AUTOUPDATER: "1",
      },
    });
  });
});

describe("CommonConfigEditor auto mode server toggle", () => {
  const autoModeServerCheckbox = () =>
    screen.getByRole("checkbox", {
      name: "claudeConfig.disableAutoModeServer",
    });

  it("reads CLAUDE_CODE_AUTO_MODE_SERVER=0 as checked", () => {
    renderEditor(
      JSON.stringify({ env: { CLAUDE_CODE_AUTO_MODE_SERVER: "0" } }),
    );

    expect(autoModeServerCheckbox()).toBeChecked();
  });

  it("writes and removes the env key", () => {
    const onChange = renderEditor(
      JSON.stringify({ env: { ANTHROPIC_BASE_URL: "https://gw.example" } }),
    );

    fireEvent.click(autoModeServerCheckbox());

    expect(JSON.parse(onChange.mock.calls[0][0])).toEqual({
      env: {
        ANTHROPIC_BASE_URL: "https://gw.example",
        CLAUDE_CODE_AUTO_MODE_SERVER: "0",
      },
    });
  });

  it("drops an emptied env when unchecked", () => {
    const onChange = renderEditor(
      JSON.stringify({ env: { CLAUDE_CODE_AUTO_MODE_SERVER: "0" } }),
    );

    fireEvent.click(autoModeServerCheckbox());

    expect(JSON.parse(onChange.mock.calls[0][0])).toEqual({});
  });
});

describe("CommonConfigEditor quick toggle help", () => {
  it("gives every toggle a help button that does not toggle it", () => {
    const onChange = renderEditor("{}");

    for (const key of [
      "hideAttribution",
      "disableAutoUpgrade",
      "disableAutoModeServer",
    ]) {
      const help = screen.getByRole("button", { name: `claudeConfig.${key}` });
      expect(help).toHaveAccessibleDescription(`claudeConfig.${key}Help`);
      fireEvent.click(help);
      expect(
        screen.getByRole("checkbox", { name: `claudeConfig.${key}` }),
      ).not.toBeChecked();
    }
    expect(onChange).not.toHaveBeenCalled();
  });
});
