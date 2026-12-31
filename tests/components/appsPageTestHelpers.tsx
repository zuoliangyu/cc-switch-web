import { afterAll, beforeAll, beforeEach, expect, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClientProvider } from "@tanstack/react-query";
import type { DndContextProps, DragEndEvent } from "@dnd-kit/core";
import type {
  settingsApi,
  ToolInstallationReport,
  ToolUninstallCandidate,
  ToolUninstallPlan,
} from "@/lib/api/settings";
import { createTestQueryClient } from "../utils/testQueryClient";

export type ToolVersions = Awaited<
  ReturnType<typeof settingsApi.getManagedToolVersions>
>;

const mocks = vi.hoisted(() => ({
  getManagedToolVersions: vi.fn(),
  getAgyDesktopStatus: vi.fn(),
  getGrokBuildDesktopStatus: vi.fn(),
  getDshDesktopStatus: vi.fn(),
  getOpencodeDesktopStatus: vi.fn(),
  getToolHostPlatform: vi.fn(),
  getInstallManagerAvailability: vi.fn(),
  getToolInstallationUpdates: vi.fn(),
  getPreferredToolInstallation: vi.fn(),
  setPreferredToolInstallation: vi.fn(),
  getOfficialClaudeDesktopInstallation: vi.fn(),
  getOfficialWorkbuddyInstallation: vi.fn(
    async (
      _edition?: string,
    ): Promise<{ path: string; version: string | null } | null> => null,
  ),
  isDesktopAppInstalled: vi.fn(
    async (_app?: string, _workbuddyEdition?: string) => true,
  ),
  probeToolInstallations: vi.fn(),
  listToolInstallations: vi.fn(),
  getToolInstallationReports: vi.fn(),
  runToolLifecycleAction: vi.fn(),
  prepareToolUninstall: vi.fn(),
  copyText: vi.fn(),
  openExternal: vi.fn(async () => {}),
  info: vi.fn(),
  success: vi.fn(),
  warning: vi.fn(),
  error: vi.fn(),
  settings: {} as {
    visibleApps?: Record<string, boolean>;
    managedApps?: string[];
    appOrder?: string[];
    qoderEdition?: "global" | "cn";
    workbuddyEdition?: "global" | "cn";
    preferredTerminal?: string;
  },
  updateSettings: vi.fn(),
  setAppManaged: vi.fn(async (_app: string, _managed: boolean) => ({
    changed: true,
    exitedRouteMode: false,
  })),
  autoSaveSettings: vi.fn(async () => null),
  dragEndHandlers: [] as ((event: DragEndEvent) => void)[],
  getWorkBuddyConfigStatus: vi.fn(),
  getZCodeConfigStatus: vi.fn(),
  getCodebuddyConfigStatus: vi.fn(async () => ({
    exists: false,
    path: "/home/me/.codebuddy",
  })),
  getQoderConfigStatus: vi.fn(async () => ({
    exists: false,
    path: "/home/me/.qoder",
    edition: "global" as const,
  })),
  desktopStatus: { supported: true, installed: true, configured: true },
  // 服务端这台机器的系统；浏览器的 UA 在应用页不起作用
  hostPlatform: { os: "windows", arch: "x86_64" },
  agyDesktopStatus: {
    supported: true,
    installed: false,
    version: null as string | null,
    installPath: null as string | null,
  },
  grokBuildDesktopStatus: {
    supported: true,
    installed: false,
    version: null as string | null,
    installPath: null as string | null,
  },
  dshDesktopStatus: {
    supported: true,
    installed: false,
    version: null as string | null,
    installPath: null as string | null,
  },
  opencodeDesktopStatus: {
    supported: true,
    installed: false,
    version: null as string | null,
    installPath: null as string | null,
  },
}));

vi.mock("@/lib/api", () => ({ settingsApi: mocks }));
vi.mock("@/lib/api/providers", () => ({
  providersApi: {
    getWorkBuddyConfigStatus: mocks.getWorkBuddyConfigStatus,
    getZCodeConfigStatus: mocks.getZCodeConfigStatus,
    getCodebuddyConfigStatus: mocks.getCodebuddyConfigStatus,
    getQoderConfigStatus: mocks.getQoderConfigStatus,
  },
}));
vi.mock("@/lib/api/claudeDesktop", () => ({
  claudeDesktopApi: { getStatus: async () => mocks.desktopStatus },
}));
vi.mock("@/hooks/useSettings", () => ({
  useSettings: () => ({
    settings: mocks.settings,
    updateSettings: mocks.updateSettings,
    autoSaveSettings: mocks.autoSaveSettings,
  }),
}));
vi.mock("@dnd-kit/core", async () => {
  const actual =
    await vi.importActual<typeof import("@dnd-kit/core")>("@dnd-kit/core");
  return {
    ...actual,
    DndContext: (props: DndContextProps) => {
      if (props.onDragEnd) mocks.dragEndHandlers.push(props.onDragEnd);
      return <actual.DndContext {...props} />;
    },
  };
});
vi.mock("sonner", () => ({ toast: mocks }));
vi.mock("@/lib/clipboard", () => ({ copyText: mocks.copyText }));

export type HostOs = "windows" | "macos" | "linux";

/**
 * 设定服务端的系统，并让浏览器报告另一种系统：安装 / 卸载命令只能跟服务端走。
 * 返回值用来还原浏览器的 UA。
 */
export function onHost(os: HostOs, arch = "x86_64") {
  mocks.hostPlatform = { os, arch };
  const [userAgent, platform] =
    os === "windows"
      ? ["Mozilla/5.0 (Macintosh; Intel Mac OS X)", "MacIntel"]
      : ["Mozilla/5.0 (Windows NT 10.0; Win64; x64)", "Win32"];
  const spies = [
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(userAgent),
    vi.spyOn(navigator, "platform", "get").mockReturnValue(platform),
  ];
  return { mockRestore: () => spies.forEach((spy) => spy.mockRestore()) };
}

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

export function report(
  tool: string,
  overrides: Partial<ToolInstallationReport> = {},
): ToolInstallationReport {
  return {
    tool,
    installs: [],
    is_conflict: false,
    needs_confirmation: false,
    command: `${tool} update`,
    anchored: true,
    unmanaged: false,
    ...overrides,
  };
}

export function mockToolInstallations(
  tool: string,
  installs: ToolInstallationReport["installs"],
) {
  mocks.getToolInstallationReports.mockImplementation(async (tools: string[]) =>
    tools.map((name) =>
      report(name, { installs: name === tool ? installs : [] }),
    ),
  );
}

export async function openInstallCommands(
  user: ReturnType<typeof userEvent.setup>,
) {
  await user.click(
    screen.getByRole("button", { name: "appsPage.moreActions" }),
  );
  await user.click(
    await screen.findByRole("menuitem", { name: "appsPage.manualCommands" }),
  );
  return within(screen.getByRole("dialog"));
}

export async function openUninstallCommands(
  user: ReturnType<typeof userEvent.setup>,
) {
  await user.click(
    screen.getByRole("button", { name: "appsPage.moreActions" }),
  );
  await user.click(
    await screen.findByRole("menuitem", {
      name: "settings.manualUninstallCommands",
    }),
  );
  return within(screen.getByRole("dialog"));
}

export function uninstallPlan(tool: string): ToolUninstallPlan {
  return {
    tool,
    path: `C:/tools/${tool}.cmd`,
    real_path: `C:/tools/${tool}.cmd`,
    command: `npm uninstall -g --prefix C:/tools ${tool}`,
    native: false,
    wsl_distro: null,
  };
}

export function candidate(
  plan: ToolUninstallPlan | null,
  overrides: Partial<ToolUninstallCandidate> = {},
): ToolUninstallCandidate {
  return {
    path: plan?.path ?? "C:/tools/unknown.exe",
    version: "1.0.0",
    runnable: true,
    error: null,
    source: "system",
    is_path_default: true,
    plan,
    unavailable_reason: null,
    reinstalled_by_updater: false,
    ...overrides,
  };
}

export const upgraded = new Set<string>();
export const outdated = new Set<string>();
export const missing = new Set<string>();

export function card(name: string) {
  return within(
    screen
      .getByText(name, { selector: "span" })
      .closest("[data-tool-row]") as HTMLElement,
  );
}

/** 已是最新：没有升级 / 安装按钮，显示新版本号。 */
export function isReady(name: string) {
  return (
    card(name).queryByRole("button", {
      name: /settings\.tool(Update|Install)/,
    }) === null && card(name).queryByText("2.0.0") !== null
  );
}

/** 某一组里各行的应用 ID，按显示顺序。 */
export function rowApps(region: string) {
  return Array.from(
    screen
      .getByRole("region", { name: region })
      .querySelectorAll<HTMLElement>("[data-tool-row]"),
    (row) => row.dataset.toolRow,
  );
}

/** 行尾「⋯」菜单打开配置目录。 */
export function rowMenu(name: string) {
  return card(name).getByRole("button", { name: "appsPage.rowMoreActions" });
}
export function rowDisclosure(name: string) {
  return card(name).getByRole("button", { name });
}

export async function openUninstall(name: string) {
  const user = userEvent.setup();
  const trigger = rowDisclosure(name);
  if (trigger.getAttribute("aria-expanded") === "false")
    await user.click(trigger);
  await user.click(
    await card(name).findByRole("button", { name: "settings.toolUninstall" }),
  );
}

/** 展开一行的安装列表。 */
export async function manageInstallations(
  name: string,
  user = userEvent.setup(),
) {
  const trigger = rowDisclosure(name);
  if (trigger.getAttribute("aria-expanded") === "false")
    await user.click(trigger);
  return within(
    await screen.findByRole("region", {
      name: "appsPage.inspectInstallations",
    }),
  );
}

export function updateButton(name: string) {
  return card(name).getByRole("button", { name: "settings.toolUpdate" });
}

type AppsPageComponent =
  (typeof import("@/components/apps/AppsPage"))["AppsPage"];

export function mountApps(
  AppsPage: AppsPageComponent,
  props: Parameters<AppsPageComponent>[0] = {},
) {
  const client = createTestQueryClient();
  return render(
    <QueryClientProvider client={client}>
      <AppsPage {...props} />
    </QueryClientProvider>,
  );
}

export async function renderApps(props: Parameters<AppsPageComponent>[0] = {}) {
  // 安装 / 升级的状态放在模块级 store 里，跨挂载保留。
  const { AppsPage } = await import("@/components/apps/AppsPage");
  const view = mountApps(AppsPage, props);
  // 页头两种文案叠在一起占宽，都一直在 DOM 里：等「检查更新」那份变成可见
  await waitFor(() =>
    expect(
      within(view.container).getByText("appsPage.checkUpdates"),
    ).toHaveAttribute("aria-hidden", "false"),
  );
  return view;
}

export const updateAllButton = () =>
  screen.getByRole("button", { name: /settings\.updateAllTools/ });

// Radix Select scrolls the focused option; jsdom does not implement scrolling.
const originalScrollIntoView = Object.getOwnPropertyDescriptor(
  HTMLElement.prototype,
  "scrollIntoView",
);
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: vi.fn(),
  });
});
afterAll(() => {
  if (originalScrollIntoView) {
    Object.defineProperty(
      HTMLElement.prototype,
      "scrollIntoView",
      originalScrollIntoView,
    );
  } else {
    Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
  }
});

beforeEach(() => {
  HTMLElement.prototype.hasPointerCapture = () => false;
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
  localStorage.removeItem("cc-switch-cache:installed-apps");
  vi.resetModules();
  upgraded.clear();
  outdated.clear();
  missing.clear();
  outdated.add("claude").add("codex").add("gemini");
  mocks.settings = {};
  mocks.dragEndHandlers = [];
  for (const toast of [mocks.info, mocks.success, mocks.warning, mocks.error]) {
    toast.mockReset();
  }
  mocks.openExternal.mockReset().mockResolvedValue(undefined);
  mocks.updateSettings.mockReset();
  mocks.autoSaveSettings.mockReset().mockResolvedValue(null);
  mocks.copyText.mockReset().mockResolvedValue(undefined);
  mocks.desktopStatus = { supported: true, installed: true, configured: true };
  mocks.hostPlatform = { os: "windows", arch: "x86_64" };
  mocks.agyDesktopStatus = {
    supported: true,
    installed: false,
    version: null,
    installPath: null,
  };
  mocks.dshDesktopStatus = {
    supported: true,
    installed: false,
    version: null,
    installPath: null,
  };
  // 桌面应用（WorkBuddy / ZCode）每个用例都回到默认：应用本体和配置文件都在
  mocks.opencodeDesktopStatus = {
    supported: true,
    installed: false,
    version: null,
    installPath: null,
  };
  mocks.getOpencodeDesktopStatus
    .mockReset()
    .mockImplementation(async () => mocks.opencodeDesktopStatus);
  mocks.isDesktopAppInstalled.mockReset().mockResolvedValue(true);
  mocks.getOfficialWorkbuddyInstallation.mockReset().mockResolvedValue(null);
  mocks.getWorkBuddyConfigStatus.mockReset().mockResolvedValue({
    exists: true,
    path: "/home/me/.workbuddy",
  });
  mocks.getZCodeConfigStatus.mockReset().mockResolvedValue({
    exists: true,
    path: "/home/me/.zcode",
  });
  mocks.getOfficialClaudeDesktopInstallation
    .mockReset()
    .mockResolvedValue(null);
  mocks.getAgyDesktopStatus
    .mockReset()
    .mockImplementation(async () => mocks.agyDesktopStatus);
  mocks.getGrokBuildDesktopStatus
    .mockReset()
    .mockImplementation(async () => mocks.grokBuildDesktopStatus);
  mocks.getDshDesktopStatus
    .mockReset()
    .mockImplementation(async () => mocks.dshDesktopStatus);
  mocks.getToolHostPlatform
    .mockReset()
    .mockImplementation(async () => mocks.hostPlatform);
  mocks.getInstallManagerAvailability.mockReset().mockResolvedValue({});
  mocks.getToolInstallationUpdates.mockReset().mockResolvedValue([]);
  mocks.getPreferredToolInstallation.mockReset().mockResolvedValue({
    supported: true,
    bundled_available: false,
    path: null,
    disabled_paths: [],
    disabled_real_paths: [],
    selected_path: null,
    selected_real_path: null,
    selection: "unavailable",
  });
  mocks.setPreferredToolInstallation
    .mockReset()
    .mockImplementation(
      async (_tool: string, path: string | null, enabled?: boolean) => ({
        supported: true,
        bundled_available: false,
        path: enabled === undefined ? path : null,
        disabled_paths: enabled === false && path ? [path] : [],
        disabled_real_paths: [],
        selected_path: null,
        selected_real_path: null,
        selection: path ? "explicit" : "automatic",
      }),
    );
  mocks.getManagedToolVersions
    .mockReset()
    .mockImplementation(async (tools: string[]) =>
      tools.map((name) => ({
        name,
        version: missing.has(name)
          ? null
          : upgraded.has(name) || !outdated.has(name)
            ? "2.0.0"
            : "1.0.0",
        latest_version: "2.0.0",
        error: null,
        installed_but_broken: false,
        env_type: "windows",
        wsl_distro: null,
      })),
    );
  mocks.probeToolInstallations
    .mockReset()
    .mockImplementation(async (tools: string[]) =>
      tools.map((tool) => report(tool)),
    );
  mocks.listToolInstallations.mockReset().mockResolvedValue([]);
  mocks.getToolInstallationReports
    .mockReset()
    .mockImplementation(async (tools: string[]) =>
      tools.map((tool) => report(tool)),
    );
  mocks.prepareToolUninstall
    .mockReset()
    .mockImplementation(async (tool: string) => [
      candidate(uninstallPlan(tool)),
    ]);
  mocks.runToolLifecycleAction
    .mockReset()
    .mockImplementation(async ([tool]: string[]) => {
      upgraded.add(tool);
      missing.delete(tool);
    });
});

export { mocks };
