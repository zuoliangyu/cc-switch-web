import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { UniversalProviderPanel } from "@/components/universal/UniversalProviderPanel";
import type { UniversalProvider } from "@/types";

const api = vi.hoisted(() => ({
  getAll: vi.fn(),
  upsert: vi.fn(),
  sync: vi.fn(),
  delete: vi.fn(),
}));
const toast = vi.hoisted(() => ({
  success: vi.fn(),
  error: vi.fn(),
  warning: vi.fn(),
  info: vi.fn(),
}));

vi.mock("@/lib/api", () => ({ universalProvidersApi: api }));
vi.mock("sonner", () => ({ toast }));
// t 必须是稳定引用：loadProviders 依赖 [t]，变了就会重新加载。
const i18n = vi.hoisted(() => ({ t: (key: string) => key }));
vi.mock("react-i18next", () => ({ useTranslation: () => i18n }));
// 与真实弹窗一样：提交后立即关闭，不等保存完成。
vi.mock("@/components/universal/UniversalProviderFormModal", () => ({
  UniversalProviderFormModal: ({
    isOpen,
    editingProvider,
    onSave,
    onSaveAndSync,
    onClose,
  }: {
    isOpen: boolean;
    editingProvider?: UniversalProvider | null;
    onSave: (provider: UniversalProvider) => void;
    onSaveAndSync: (provider: UniversalProvider) => void;
    onClose: () => void;
  }) =>
    !isOpen ? null : editingProvider ? (
      <button
        onClick={() => {
          onSaveAndSync({ ...editingProvider, name: "Relay renamed" });
          onClose();
        }}
      >
        save and sync {editingProvider.name}
      </button>
    ) : (
      <button
        onClick={() => {
          onSave(newProvider);
          onClose();
        }}
      >
        submit new provider
      </button>
    ),
}));

const provider = {
  id: "u1",
  name: "Relay",
  providerType: "newapi",
  apps: { claude: true, codex: true, gemini: true },
  baseUrl: "https://relay.example.com",
  apiKey: "sk-test",
  models: {},
} as unknown as UniversalProvider;

const newProvider = { ...provider, id: "u2", name: "Gateway" };

describe("UniversalProviderPanel add", () => {
  let stored: Record<string, UniversalProvider>;

  beforeEach(() => {
    vi.clearAllMocks();
    stored = {};
    api.getAll.mockImplementation(async () => ({ ...stored }));
    api.upsert.mockImplementation(async (next: UniversalProvider) => {
      stored[next.id] = next;
      return true;
    });
  });

  const addProvider = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(
      await screen.findByRole("button", { name: "universalProvider.add" }),
    );
    await user.click(
      screen.getByRole("button", { name: "submit new provider" }),
    );
  };

  it("creates the first provider from the button the empty hint points to", async () => {
    const user = userEvent.setup();
    api.sync.mockResolvedValue(true);
    render(<UniversalProviderPanel />);

    await screen.findByText("universalProvider.emptyHint");
    await addProvider(user);

    await screen.findByText("Gateway");
    expect(api.sync).toHaveBeenCalledWith("u2");
    expect(toast.success).toHaveBeenCalledWith(
      "universalProvider.addedAndSynced",
    );
    // 列表不为空后入口仍在
    expect(
      screen.getByRole("button", { name: "universalProvider.add" }),
    ).toBeInTheDocument();
  });

  it("warns and shows the added provider when only the sync fails", async () => {
    const user = userEvent.setup();
    api.sync.mockRejectedValue(new Error("config.toml is not writable"));
    render(<UniversalProviderPanel />);
    await addProvider(user);

    await screen.findByText("Gateway");
    expect(toast.warning).toHaveBeenCalledWith(
      "universalProvider.addedButSyncFailed",
    );
    expect(toast.error).not.toHaveBeenCalled();
  });
});

describe("UniversalProviderPanel edit during add", () => {
  it("keeps an editor opened while the new provider is still syncing", async () => {
    const user = userEvent.setup();
    vi.clearAllMocks();
    api.getAll.mockResolvedValue({ u1: provider });
    api.upsert.mockResolvedValue(true);
    let finishSync = () => {};
    api.sync.mockReturnValue(
      new Promise<boolean>((resolve) => {
        finishSync = () => resolve(true);
      }),
    );
    render(<UniversalProviderPanel />);

    await user.click(
      await screen.findByRole("button", { name: "universalProvider.add" }),
    );
    await user.click(
      screen.getByRole("button", { name: "submit new provider" }),
    );
    await user.click(screen.getByRole("button", { name: "common.edit" }));
    finishSync();

    await waitFor(() => expect(toast.success).toHaveBeenCalled());
    await screen.findByText("Relay");
    expect(
      screen.getByRole("button", { name: "save and sync Relay" }),
    ).toBeInTheDocument();
  });
});

describe("UniversalProviderPanel save and sync", () => {
  let stored: UniversalProvider;

  beforeEach(() => {
    vi.clearAllMocks();
    stored = provider;
    api.getAll.mockImplementation(async () => ({ u1: stored }));
    api.upsert.mockImplementation(async (next: UniversalProvider) => {
      stored = next;
      return true;
    });
  });

  const editAndSave = async (user: ReturnType<typeof userEvent.setup>) => {
    render(<UniversalProviderPanel />);
    await user.click(
      await screen.findByRole("button", { name: "common.edit" }),
    );
    await user.click(
      screen.getByRole("button", { name: "save and sync Relay" }),
    );
  };

  it("warns and shows the saved values when only the sync fails", async () => {
    const user = userEvent.setup();
    api.sync.mockRejectedValue(new Error("settings.json is not valid JSON"));
    await editAndSave(user);

    await waitFor(() =>
      expect(toast.warning).toHaveBeenCalledWith(
        "universalProvider.savedButSyncFailed",
      ),
    );
    expect(toast.error).not.toHaveBeenCalled();
    // 再次编辑必须从已保存的值开始，否则下一次保存会把改动盖回去
    await screen.findByText("Relay renamed");
    await user.click(screen.getByRole("button", { name: "common.edit" }));
    expect(
      screen.getByRole("button", { name: "save and sync Relay renamed" }),
    ).toBeInTheDocument();
  });

  it("reports a failed save as an error and does not sync", async () => {
    const user = userEvent.setup();
    api.upsert.mockRejectedValue(new Error("db locked"));
    await editAndSave(user);

    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith("universalProvider.saveError"),
    );
    expect(api.sync).not.toHaveBeenCalled();
    expect(toast.warning).not.toHaveBeenCalled();
  });

  it("reports success when both steps succeed", async () => {
    const user = userEvent.setup();
    api.sync.mockResolvedValue(true);
    await editAndSave(user);

    await waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        "universalProvider.savedAndSynced",
      ),
    );
    await screen.findByText("Relay renamed");
  });
});
