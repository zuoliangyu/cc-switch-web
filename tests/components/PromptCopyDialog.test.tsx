import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PromptCopyDialog } from "@/components/prompts/PromptCopyDialog";
import { renderWithQueryClient } from "../utils/testQueryClient";
const upsert = vi.hoisted(() => vi.fn());
const getSettings = vi.hoisted(() => vi.fn());
vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    promptsApi: { ...actual.promptsApi, upsertPrompt: upsert },
    settingsApi: { ...actual.settingsApi, get: getSettings },
  };
});
vi.mock("sonner", () => ({ toast: { success: vi.fn() } }));

const renderDialog = (onClose = vi.fn()) =>
  renderWithQueryClient(
    <PromptCopyDialog
      source="claude"
      prompt={{
        id: "original",
        name: "Rules",
        content: "keep",
        enabled: true,
      }}
      onClose={onClose}
    />,
  );

describe("PromptCopyDialog", () => {
  beforeEach(() => {
    upsert.mockReset();
    getSettings.mockReset().mockResolvedValue({});
  });

  it("copies disabled records and retries only failed destinations", async () => {
    upsert.mockImplementation((app: string) =>
      app === "gemini"
        ? Promise.reject(new Error("offline"))
        : Promise.resolve(),
    );
    const close = vi.fn();
    renderDialog(close);
    fireEvent.click(screen.getByRole("checkbox", { name: "Codex" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Gemini CLI" }));
    fireEvent.click(screen.getByRole("button", { name: "common.copy" }));
    await screen.findByRole("alert");
    expect(upsert).toHaveBeenCalledTimes(2);
    for (const [, id, prompt] of upsert.mock.calls) {
      expect(id).not.toBe("original");
      expect(prompt).toMatchObject({ id, content: "keep", enabled: false });
    }
    expect(close).not.toHaveBeenCalled();
    expect(screen.getByRole("checkbox", { name: "Codex" })).toBeDisabled();
    upsert.mockResolvedValue(undefined);
    fireEvent.click(screen.getByRole("button", { name: "common.copy" }));
    await waitFor(() => expect(close).toHaveBeenCalledOnce());
    expect(upsert).toHaveBeenCalledTimes(3);
    expect(upsert.mock.calls[2][0]).toBe("gemini");
  });

  it("offers every enabled and shown app except the source and Claude Desktop", async () => {
    getSettings.mockResolvedValue({
      managedApps: ["claude", "claude-desktop", "codex", "kimi", "stepcode"],
      visibleApps: { codex: false },
    });
    renderDialog();
    await waitFor(() =>
      expect(screen.queryByRole("checkbox", { name: "Gemini CLI" })).toBeNull(),
    );
    expect(
      screen
        .getAllByRole("checkbox")
        .map((box) => box.closest("label")?.textContent),
    ).toEqual(["Kimi Code", "Step Code"]);
  });
});
