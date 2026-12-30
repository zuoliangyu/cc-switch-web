import { beforeEach, describe, expect, it, vi } from "vitest";

const warning = vi.fn();
const success = vi.fn();
const getModelsDevSyncConfig = vi.fn();
const saveModelsDevSyncConfig = vi.fn();

// Web 直接用 sonner 的 toast（上游包了一层 @/lib/toast）
vi.mock("sonner", () => ({
  toast: { warning, success, error: vi.fn() },
}));
vi.mock("@/lib/api/usage", () => ({
  usageApi: { getModelsDevSyncConfig, saveModelsDevSyncConfig },
}));

async function load() {
  vi.resetModules();
  // 提示正文要带上失败原因，得用真实语言包插值：测试环境预置的是空资源包，
  // 换成按需加载的英文包（`ensureLocaleLoaded` 只在没有资源包时加载）。
  const {
    default: i18n,
    i18nReady,
    ensureLocaleLoaded,
  } = await import("@/i18n");
  await i18nReady;
  i18n.removeResourceBundle("en", "translation");
  await ensureLocaleLoaded("en");
  await i18n.changeLanguage("en");
  return import("@/lib/backgroundTaskNotice");
}

type Options = { action: { onClick: () => void }; description: string };
const lastOptions = () => warning.mock.calls.at(-1)?.[1] as Options;

describe("notifyBackgroundTaskFailed", () => {
  beforeEach(() => {
    warning.mockReset();
    success.mockReset();
    getModelsDevSyncConfig.mockReset();
    saveModelsDevSyncConfig.mockReset();
    localStorage.clear();
  });

  it("names the failed task and shows each task at most once per launch", async () => {
    const { notifyBackgroundTaskFailed } = await load();
    notifyBackgroundTaskFailed("updateCheck", new Error("offline"));
    notifyBackgroundTaskFailed("updateCheck", new Error("offline"));
    notifyBackgroundTaskFailed(
      "modelsDevSync",
      new Error(
        "error sending request for url (https://dl.ccswitch.io/latest.json)",
      ),
    );

    const { default: i18n } = await import("@/i18n");
    expect(warning.mock.calls.map((call) => call[0])).toEqual([
      i18n.t("backgroundTask.updateCheckFailed.title"),
      i18n.t("backgroundTask.modelsDevSyncFailed.title"),
    ]);
    // 连接层失败的原文换成一句话
    expect(lastOptions().description).toContain(
      i18n.t("backgroundTask.networkError"),
    );
    expect(lastOptions().description).not.toContain("offline");
  });

  it("stays quiet in later launches after the user mutes the update check", async () => {
    const first = await load();
    first.notifyBackgroundTaskFailed("updateCheck", "offline");
    lastOptions().action.onClick();

    const next = await load();
    next.notifyBackgroundTaskFailed("updateCheck", "offline");
    expect(warning).toHaveBeenCalledTimes(1);
  });

  it.each([
    "invalid or missing access key",
    "request origin not allowed: unexpected Host header. Set CC_SWITCH_WEB_ALLOWED_ORIGINS or CC_SWITCH_WEB_ACCESS_KEY to allow this address.",
  ])("leaves %s to the access gate (Web)", async (rejected) => {
    const { notifyBackgroundTaskFailed } = await load();
    notifyBackgroundTaskFailed("modelsDevSync", new Error(rejected));
    expect(warning).not.toHaveBeenCalled();
    // 放行后真正的失败仍会提示
    notifyBackgroundTaskFailed("modelsDevSync", new Error("Failed to fetch"));
    expect(warning).toHaveBeenCalledTimes(1);
    const { default: i18n } = await import("@/i18n");
    expect(lastOptions().description).toContain(
      i18n.t("backgroundTask.networkError"),
    );
  });

  it("turns off models.dev auto sync from the notice", async () => {
    const config = {
      autoSyncEnabled: true,
      includeCommonModels: true,
      selectedModelKeys: ["a"],
      excludedCommonModelKeys: [],
      lastSyncAt: null,
      lastSyncError: null,
    };
    getModelsDevSyncConfig.mockResolvedValue({ config, configPath: "/x" });
    saveModelsDevSyncConfig.mockResolvedValue(undefined);

    const { notifyBackgroundTaskFailed } = await load();
    notifyBackgroundTaskFailed("modelsDevSync", "offline", {
      source: "modelinfo.dev",
    });
    expect(lastOptions().description).toContain("modelinfo.dev");
    lastOptions().action.onClick();

    await vi.waitFor(() => expect(success).toHaveBeenCalled());
    expect(saveModelsDevSyncConfig).toHaveBeenCalledWith({
      ...config,
      autoSyncEnabled: false,
    });
  });
});
