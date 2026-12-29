import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { describe, it, expect, vi, beforeEach } from "vitest";
import type { ReactElement } from "react";
import type { Provider } from "@/types";
import {
  ProviderList,
  type SwitchModeProps,
} from "@/components/providers/ProviderList";
import { FullScreenPanel } from "@/components/common/FullScreenPanel";
import { hermesKeys } from "@/hooks/useHermes";
import { createTestQueryClient } from "../utils/testQueryClient";

const providerCardRenderSpy = vi.fn();
const getClaudeDesktopStatusMock = vi.hoisted(() => vi.fn());
const importDefaultMock = vi.hoisted(() => vi.fn());
const getHermesLiveProviderIdsMock = vi.hoisted(() => vi.fn());
const toastErrorMock = vi.hoisted(() => vi.fn());
const getUnreadableMock = vi.hoisted(() => vi.fn());

vi.mock("sonner", () => ({
  toast: { error: toastErrorMock, info: vi.fn(), success: vi.fn() },
}));

vi.mock("@/lib/api/providers", () => ({
  providersApi: {
    importDefault: importDefaultMock,
    importOpenCodeFromLive: vi.fn(),
    importOpenClawFromLive: vi.fn(),
    getOpenCodeLiveProviderIds: vi.fn(),
    getHermesLiveProviderIds: getHermesLiveProviderIdsMock,
    getUnreadable: getUnreadableMock,
    delete: vi.fn(),
  },
}));

vi.mock("@/lib/api/claudeDesktop", () => ({
  claudeDesktopApi: { getStatus: getClaudeDesktopStatusMock },
}));

vi.mock("@/components/providers/ProviderCard", () => ({
  ProviderCard: (props: any) => {
    providerCardRenderSpy(props);
    const {
      provider,
      presentation,
      onEdit,
      onDelete,
      onDuplicate,
      onConfigureUsage,
    } = props;

    return (
      <div data-testid={`provider-card-${provider.id}`}>
        <button
          data-testid={`switch-${provider.id}`}
          // 主操作由 presentation 算好（切换 / 添加 / 移除…），点第一个按钮
          onClick={() => presentation.buttons[0]?.onClick()}
        >
          switch
        </button>
        <button
          data-testid={`edit-${provider.id}`}
          onClick={() => onEdit(provider)}
        >
          edit
        </button>
        <button
          data-testid={`duplicate-${provider.id}`}
          onClick={() => onDuplicate(provider)}
        >
          duplicate
        </button>
        <button
          data-testid={`usage-${provider.id}`}
          onClick={() => onConfigureUsage(provider)}
        >
          usage
        </button>
        <button
          data-testid={`delete-${provider.id}`}
          onClick={() => onDelete(provider)}
        >
          delete
        </button>
        <span data-testid={`is-current-${provider.id}`}>
          {props.isCurrent ? "current" : "inactive"}
        </span>
      </div>
    );
  },
}));

const dshAccountStatusMock = vi.fn();

vi.mock("@/components/providers/DshAccount", () => ({
  useDshAccountStatus: (enabled: boolean) =>
    enabled ? dshAccountStatusMock() : { data: undefined },
  accountName: (status: any, fallback: string) =>
    status.profile?.name ?? fallback,
  DshAccountCard: ({ status }: any) => (
    <div data-testid="dsh-account-card">{status.profile?.name}</div>
  ),
}));

vi.mock("@/components/UsageFooter", () => ({
  default: () => <div data-testid="usage-footer" />,
}));

// WorkBuddy 官方登录卡：账号状态与切换由 useWorkBuddyOfficial 提供（它自己的用例在
// WorkBuddyAccountSection 里），这里只看 ProviderList 怎么用它
const workbuddyOfficialMock = vi.hoisted(() => ({
  state: {
    accountIds: null as ReadonlySet<string> | null,
    currentAccountId: null as string | null,
    running: false,
    switching: false,
  },
  switchTo: vi.fn(async () => {}),
  enabled: [] as boolean[],
}));
vi.mock("@/components/providers/useWorkBuddyOfficial", () => ({
  useWorkBuddyOfficial: (enabled: boolean) => {
    workbuddyOfficialMock.enabled.push(enabled);
    return {
      state: workbuddyOfficialMock.state,
      switchTo: workbuddyOfficialMock.switchTo,
    };
  },
}));

// Mock hooks that use QueryClient
vi.mock("@/hooks/useStreamCheck", () => ({
  useStreamCheck: () => ({
    checkProvider: vi.fn(),
    isChecking: () => false,
  }),
}));

vi.mock("@/lib/query/failover", () => ({
  useAutoFailoverEnabled: () => ({ data: false }),
  useFailoverQueue: () => ({ data: [] }),
  useAddToFailoverQueue: () => ({ mutate: vi.fn() }),
  useRemoveFromFailoverQueue: () => ({ mutate: vi.fn() }),
  useReorderFailoverQueue: () => ({ mutate: vi.fn() }),
}));

function createProvider(overrides: Partial<Provider> = {}): Provider {
  return {
    id: overrides.id ?? "provider-1",
    name: overrides.name ?? "Test Provider",
    settingsConfig: overrides.settingsConfig ?? {},
    category: overrides.category,
    createdAt: overrides.createdAt,
    sortIndex: overrides.sortIndex,
    meta: overrides.meta,
    websiteUrl: overrides.websiteUrl,
  };
}

function renderWithQueryClient(ui: ReactElement) {
  const queryClient = createTestQueryClient();

  return {
    ...render(
      <QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>,
    ),
    queryClient,
  };
}

beforeEach(() => {
  providerCardRenderSpy.mockClear();
  importDefaultMock.mockReset();
  toastErrorMock.mockReset();
  getUnreadableMock.mockReset();
  getUnreadableMock.mockResolvedValue([]);
  getClaudeDesktopStatusMock.mockResolvedValue({
    supported: true,
    configured: false,
    appliedId: null,
    profilePath: null,
    configLibraryPath: null,
    mode: null,
    expectedBaseUrl: null,
    actualBaseUrl: null,
    proxyRunning: false,
    staleRawModels: false,
    missingRouteMappings: false,
    gatewayTokenConfigured: false,
  });
});

/** 直连生效、正在看直连页：除了直连那家，每张卡的主操作都是「切换」 */
function directSwitchMode(
  directId: string,
  switchDirect: (provider: Provider) => void,
): SwitchModeProps {
  const noop = () => undefined;
  return {
    active: "direct",
    view: "direct",
    directId,
    routeId: null,
    failoverOn: false,
    queue: [],
    stackMembers: new Map(),
    serviceRunning: false,
    routingReason: () => "",
    actions: {
      switchDirect,
      needsRouteDialog: noop,
      exitAndUse: noop,
      routeTo: noop,
      queueAdd: noop,
      queueRemove: noop,
      stackAdd: noop,
      stackRemove: noop,
      stackSetDefault: noop,
    },
  };
}

describe("ProviderList Component", () => {
  // 上游 d0da1349（改写：Web 的用例用 ProviderCard 桩和 useWorkBuddyOfficial 桩，不走 MSW）
  describe("WorkBuddy official sign-in cards", () => {
    const bound = (id: string, accountId: string) =>
      createProvider({
        id,
        name: id,
        category: "official",
        meta: {
          authBinding: {
            source: "managed_account",
            authProvider: "workbuddy_account",
            accountId,
          },
        },
      });
    const lastProps = (id: string) =>
      providerCardRenderSpy.mock.calls
        .map(([props]) => props)
        .filter((props) => props.provider.id === id)
        .at(-1);

    function setup(running: boolean) {
      workbuddyOfficialMock.state = {
        accountIds: new Set(["u-1", "u-2"]),
        currentAccountId: "u-1",
        running,
        switching: false,
      };
      workbuddyOfficialMock.switchTo.mockClear();
      workbuddyOfficialMock.enabled = [];
      const a = bound("card-a", "u-1");
      const b = bound("card-b", "u-2");
      const custom = createProvider({
        id: "custom",
        meta: { liveConfigManaged: true },
      });
      const onSwitch = vi.fn();
      renderWithQueryClient(
        <ProviderList
          providers={{ "card-a": a, "card-b": b, custom }}
          currentProviderId=""
          appId="workbuddy"
          onSwitch={onSwitch}
          onEdit={vi.fn()}
          onDelete={vi.fn()}
          onDuplicate={vi.fn()}
          onOpenWebsite={vi.fn()}
          onRemoveFromConfig={vi.fn()}
        />,
      );
      return { b, onSwitch };
    }

    it("adds another official card through the account switch, never through models.json", async () => {
      const { b, onSwitch } = setup(false);
      await screen.findByTestId("provider-card-card-b");
      // 有官方卡时才去读账号和运行状态
      expect(workbuddyOfficialMock.enabled).toContain(true);
      expect(lastProps("card-a")?.presentation.buttons[0].disabledReason).toBe(
        "workbuddy.official.onlyOne",
      );
      expect(
        lastProps("card-b")?.presentation.buttons[0].disabledReason,
      ).toBeUndefined();
      fireEvent.click(screen.getByTestId("switch-card-b"));
      expect(workbuddyOfficialMock.switchTo).toHaveBeenCalledWith(b);
      // 官方卡不走「添加到配置」；自定义模型卡照旧可以移除
      expect(onSwitch).not.toHaveBeenCalled();
      expect(
        lastProps("custom")?.presentation.buttons[0].disabledReason,
      ).toBeUndefined();
    });

    it("disables adding while WorkBuddy is running", async () => {
      setup(true);
      await screen.findByTestId("provider-card-card-b");
      expect(lastProps("card-b")?.presentation.buttons[0].disabledReason).toBe(
        "workbuddy.official.quitFirst",
      );
      expect(workbuddyOfficialMock.switchTo).not.toHaveBeenCalled();
    });
  });
  it("MiniMax 空列表说明自动读取原生配置，不提示不存在的导入按钮", async () => {
    renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="mcode"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
        onCreate={vi.fn()}
      />,
    );
    await screen.findByText("mcode.empty.title");
    expect(screen.getByText("mcode.empty.description")).toBeInTheDocument();
    expect(
      screen.queryByText("provider.noProvidersDescription"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "provider.importCurrent" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "provider.addProvider" }),
    ).toBeInTheDocument();
  });
  it("should render skeleton placeholders when loading", () => {
    const { container } = renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="claude"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
        isLoading
      />,
    );

    const placeholders = container.querySelectorAll(
      ".border-dashed.border-muted-foreground\\/40",
    );
    expect(placeholders).toHaveLength(3);
  });

  it("should show empty state and trigger create callback when no providers exist", () => {
    const handleCreate = vi.fn();

    renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="claude"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
        onCreate={handleCreate}
      />,
    );

    const addButton = screen.getByRole("button", {
      name: "provider.addProvider",
    });
    fireEvent.click(addButton);

    expect(handleCreate).toHaveBeenCalledTimes(1);
  });

  // 上游 fca6b1bb：库里读不出来的供应商单独列出（Web 的 providersApi 在本文件里是模拟的）
  const serveOneUnreadableProvider = () =>
    getUnreadableMock.mockResolvedValue([
      {
        id: "broken",
        name: "Broken",
        error: "供应商 broken 的 meta 无法解析",
      },
    ]);
  const listProps = {
    currentProviderId: "",
    onSwitch: vi.fn(),
    onEdit: vi.fn(),
    onDelete: vi.fn(),
    onDuplicate: vi.fn(),
    onOpenWebsite: vi.fn(),
    onCreate: vi.fn(),
  };

  it("lists unreadable providers apart, even when no readable one is left", async () => {
    serveOneUnreadableProvider();
    renderWithQueryClient(
      <ProviderList {...listProps} providers={{}} appId="claude" />,
    );

    expect(
      await screen.findByText("「Broken」的数据无法读取"),
    ).toBeInTheDocument();
    expect(getUnreadableMock).toHaveBeenCalledWith("claude");
    expect(
      screen.getByRole("button", { name: "provider.addProvider" }),
    ).toBeInTheDocument();
  });

  it("lists unreadable providers apart next to the readable ones", async () => {
    serveOneUnreadableProvider();
    const provider = createProvider({ id: "a", name: "A" });
    renderWithQueryClient(
      <ProviderList
        {...listProps}
        providers={{ a: provider }}
        appId="claude"
      />,
    );

    expect(
      await screen.findByText("「Broken」的数据无法读取"),
    ).toBeInTheDocument();
    expect(
      providerCardRenderSpy.mock.calls.map(([p]) => p.provider.id),
    ).toEqual(expect.arrayContaining(["a"]));
  });

  it("shows string import errors and refreshes providers after failure", async () => {
    importDefaultMock.mockRejectedValueOnce("live config is invalid");
    const { queryClient } = renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="claude"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );
    const invalidateQueries = vi.spyOn(queryClient, "invalidateQueries");

    fireEvent.click(
      screen.getByRole("button", { name: "provider.importCurrent" }),
    );

    await waitFor(() =>
      expect(toastErrorMock).toHaveBeenCalledWith("live config is invalid"),
    );
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: ["providers", "claude"],
    });
  });

  it("按名称忽略大小写排序，忽略旧排名、创建时间和当前项，并保留操作回调", () => {
    const providerA = createProvider({
      id: "a",
      name: "alpha",
      sortIndex: 9,
      createdAt: 200,
    });
    const providerB = createProvider({
      id: "b",
      name: "Beta",
      sortIndex: 0,
      createdAt: 100,
    });

    const handleSwitch = vi.fn();
    const handleEdit = vi.fn();
    const handleDelete = vi.fn();
    const handleDuplicate = vi.fn();
    const handleUsage = vi.fn();
    const handleOpenWebsite = vi.fn();

    renderWithQueryClient(
      <ProviderList
        providers={{ b: providerB, a: providerA }}
        currentProviderId="b"
        appId="claude"
        onSwitch={handleSwitch}
        switchMode={directSwitchMode("a", handleSwitch)}
        onEdit={handleEdit}
        onDelete={handleDelete}
        onDuplicate={handleDuplicate}
        onConfigureUsage={handleUsage}
        onOpenWebsite={handleOpenWebsite}
      />,
    );

    // Verify sort order
    expect(providerCardRenderSpy).toHaveBeenCalledTimes(2);
    expect(providerCardRenderSpy.mock.calls[0][0].provider.id).toBe("a");
    expect(providerCardRenderSpy.mock.calls[1][0].provider.id).toBe("b");

    // Verify current provider marker
    expect(providerCardRenderSpy.mock.calls[1][0].isCurrent).toBe(true);

    // Trigger action buttons
    fireEvent.click(screen.getByTestId("switch-b"));
    fireEvent.click(screen.getByTestId("edit-b"));
    fireEvent.click(screen.getByTestId("duplicate-b"));
    fireEvent.click(screen.getByTestId("usage-b"));
    fireEvent.click(screen.getByTestId("delete-a"));

    expect(handleSwitch).toHaveBeenCalledWith(providerB);
    expect(handleEdit).toHaveBeenCalledWith(providerB);
    expect(handleDuplicate).toHaveBeenCalledWith(providerB);
    expect(handleUsage).toHaveBeenCalledWith(providerB);
    expect(handleDelete).toHaveBeenCalledWith(providerA);
  });

  it("filters providers with the search input", () => {
    const providerAlpha = createProvider({ id: "alpha", name: "Alpha Labs" });
    const providerBeta = createProvider({ id: "beta", name: "Beta Works" });

    renderWithQueryClient(
      <ProviderList
        providers={{ alpha: providerAlpha, beta: providerBeta }}
        currentProviderId=""
        appId="claude"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );

    fireEvent.keyDown(window, { key: "f", metaKey: true });
    const searchInput = screen.getByPlaceholderText(
      "Search name, notes, or URL...",
    );
    // Initially both providers are rendered
    expect(screen.getByTestId("provider-card-alpha")).toBeInTheDocument();
    expect(screen.getByTestId("provider-card-beta")).toBeInTheDocument();

    fireEvent.change(searchInput, { target: { value: "beta" } });
    expect(screen.queryByTestId("provider-card-alpha")).not.toBeInTheDocument();
    expect(screen.getByTestId("provider-card-beta")).toBeInTheDocument();

    fireEvent.change(searchInput, { target: { value: "gamma" } });
    expect(screen.queryByTestId("provider-card-alpha")).not.toBeInTheDocument();
    expect(screen.queryByTestId("provider-card-beta")).not.toBeInTheDocument();
    expect(
      screen.getByText("No providers match your search."),
    ).toBeInTheDocument();
  });

  // 上游 c30eb4080：编辑、添加面板盖住列表时，快捷键不能打开看不见的搜索框
  it("ignores list search shortcuts while a full-screen panel is open", () => {
    const provider = createProvider({ id: "alpha", name: "Alpha Labs" });

    renderWithQueryClient(
      <>
        <ProviderList
          providers={{ alpha: provider }}
          currentProviderId=""
          appId="claude"
          onSwitch={vi.fn()}
          onEdit={vi.fn()}
          onDelete={vi.fn()}
          onDuplicate={vi.fn()}
          onOpenWebsite={vi.fn()}
        />
        <FullScreenPanel isOpen title="Edit provider" onClose={vi.fn()}>
          <input aria-label="Provider name" />
        </FullScreenPanel>
      </>,
    );

    fireEvent.keyDown(window, { key: "f", metaKey: true });

    expect(
      screen.queryByPlaceholderText("Search name, notes, or URL..."),
    ).not.toBeInTheDocument();
    expect(screen.getByTestId("provider-card-alpha")).toBeInTheDocument();
  });

  // 上游 c5efe0ba：搜索面板由页头按钮控制；关掉面板就不再过滤，搜索词留着下次打开还在
  it("only filters while the search panel is open and keeps the term", async () => {
    const providerAlpha = createProvider({ id: "alpha", name: "Alpha Labs" });
    const providerBeta = createProvider({ id: "beta", name: "Beta Works" });
    const onSearchOpenChange = vi.fn();
    const props = {
      providers: { alpha: providerAlpha, beta: providerBeta },
      currentProviderId: "",
      appId: "claude" as const,
      onSwitch: vi.fn(),
      onEdit: vi.fn(),
      onDelete: vi.fn(),
      onDuplicate: vi.fn(),
      onOpenWebsite: vi.fn(),
      onSearchOpenChange,
    };
    const queryClient = createTestQueryClient();
    const view = render(
      <QueryClientProvider client={queryClient}>
        <ProviderList {...props} searchOpen />
      </QueryClientProvider>,
    );
    fireEvent.change(
      screen.getByPlaceholderText("Search name, notes, or URL..."),
      { target: { value: "beta" } },
    );
    expect(screen.queryByTestId("provider-card-alpha")).not.toBeInTheDocument();

    // 列表里没有自己的搜索按钮，⌘F / Ctrl+F 交给页头的开关
    expect(
      screen.queryByRole("button", { name: /^搜索/ }),
    ).not.toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Close provider search" }),
    );
    expect(onSearchOpenChange).toHaveBeenLastCalledWith(false);

    view.rerender(
      <QueryClientProvider client={queryClient}>
        <ProviderList {...props} searchOpen={false} />
      </QueryClientProvider>,
    );
    // 搜索框收起有一段退出动画
    await waitFor(() =>
      expect(
        screen.queryByPlaceholderText("Search name, notes, or URL..."),
      ).not.toBeInTheDocument(),
    );
    expect(screen.getByTestId("provider-card-alpha")).toBeInTheDocument();
    expect(screen.getByTestId("provider-card-beta")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    expect(onSearchOpenChange).toHaveBeenLastCalledWith(true);
    view.rerender(
      <QueryClientProvider client={queryClient}>
        <ProviderList {...props} searchOpen />
      </QueryClientProvider>,
    );
    expect(
      screen.getByPlaceholderText("Search name, notes, or URL..."),
    ).toHaveValue("beta");
    expect(screen.queryByTestId("provider-card-alpha")).not.toBeInTheDocument();
  });

  it("does not take over Ctrl+F while typing in another field", () => {
    const providerAlpha = createProvider({ id: "alpha", name: "Alpha Labs" });
    renderWithQueryClient(
      <>
        <input aria-label="other field" />
        <ProviderList
          providers={{ alpha: providerAlpha }}
          currentProviderId=""
          appId="claude"
          onSwitch={vi.fn()}
          onEdit={vi.fn()}
          onDelete={vi.fn()}
          onDuplicate={vi.fn()}
          onOpenWebsite={vi.fn()}
        />
      </>,
    );
    screen.getByLabelText("other field").focus();
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    expect(
      screen.queryByPlaceholderText("Search name, notes, or URL..."),
    ).not.toBeInTheDocument();
  });

  it("matches the API address and puts the search field in the first list row", () => {
    const relay = createProvider({
      id: "relay",
      name: "Relay",
      settingsConfig: {
        env: { ANTHROPIC_BASE_URL: "https://relay.example.com" },
      },
    });
    const other = createProvider({ id: "other", name: "Other" });

    renderWithQueryClient(
      <ProviderList
        providers={{ relay, other }}
        currentProviderId=""
        appId="claude"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );

    fireEvent.keyDown(window, { key: "f", metaKey: true });
    const searchInput = screen.getByPlaceholderText(
      "Search name, notes, or URL...",
    );
    // 搜索框在列表上方第一行（上游 31c6f574），不是浮在卡片上的面板，也不在卡片里
    expect(searchInput.closest(".fixed")).toBeNull();
    const firstCard = screen.getByTestId("provider-card-relay");
    expect(firstCard.contains(searchInput)).toBe(false);
    expect(
      searchInput.compareDocumentPosition(firstCard) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    fireEvent.change(searchInput, { target: { value: "relay.example" } });
    expect(screen.getByTestId("provider-card-relay")).toBeInTheDocument();
    expect(screen.queryByTestId("provider-card-other")).not.toBeInTheDocument();
  });

  it("shows Claude Desktop configuration drift", async () => {
    const provider = createProvider();
    getClaudeDesktopStatusMock.mockResolvedValueOnce({
      supported: true,
      configured: true,
      appliedId: provider.id,
      profilePath: "profile.json",
      configLibraryPath: "configLibrary",
      mode: "proxy",
      expectedBaseUrl: "http://127.0.0.1:15721/claude-desktop/v1",
      actualBaseUrl: "https://stale.example.com/v1",
      proxyRunning: true,
      staleRawModels: true,
      missingRouteMappings: true,
      gatewayTokenConfigured: false,
    });

    renderWithQueryClient(
      <ProviderList
        providers={{ [provider.id]: provider }}
        currentProviderId={provider.id}
        appId="claude-desktop"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );

    expect(
      await screen.findByText("claudeDesktop.statusTitle"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("claudeDesktop.statusStaleRawModels"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("claudeDesktop.statusMissingRouteMappings"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("claudeDesktop.statusGatewayTokenMissing"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("claudeDesktop.statusBaseUrlMismatch"),
    ).toBeInTheDocument();
  });

  it("shows the signed-in DeepSeek account as an official card", async () => {
    dshAccountStatusMock.mockReturnValue({
      data: { signedIn: true, expired: false, profile: { name: "Jason" } },
    });
    renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="dsh"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );

    expect(await screen.findByTestId("dsh-account-card")).toHaveTextContent(
      "Jason",
    );
  });

  it("keeps the empty state and no account card while signed out of DeepSeek", async () => {
    dshAccountStatusMock.mockReturnValue({
      data: { signedIn: false, expired: false, profile: null },
    });
    renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="dsh"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );

    expect(await screen.findByText("dsh.empty.title")).toBeInTheDocument();
    expect(screen.queryByTestId("dsh-account-card")).not.toBeInTheDocument();
  });
});

describe("ProviderList live config read failures", () => {
  it("warns when an additive app's live config cannot be read", async () => {
    getHermesLiveProviderIdsMock.mockRejectedValue(
      new Error("Failed to parse Hermes config as YAML"),
    );

    renderWithQueryClient(
      <ProviderList
        providers={{}}
        currentProviderId=""
        appId="hermes"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );

    await screen.findByText("无法读取 apps.hermes 配置文件");
    expect(
      screen.getByText(/Failed to parse Hermes config as YAML/),
    ).toBeInTheDocument();
  });
});

describe("Hermes providers from the providers: dict", () => {
  const dictProvider = createProvider({
    id: "dict-provider",
    name: "Dict Provider",
    settingsConfig: { _cc_source: "providers_dict" },
  });
  const latestPresentation = () =>
    providerCardRenderSpy.mock.calls
      .map(([props]) => props)
      .filter((props) => props.provider.id === dictProvider.id)
      .at(-1)?.presentation;

  function renderHermes() {
    return renderWithQueryClient(
      <ProviderList
        providers={{ [dictProvider.id]: dictProvider }}
        currentProviderId=""
        appId="hermes"
        onSwitch={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
      />,
    );
  }

  it("can be deleted once Hermes no longer defines them", async () => {
    getHermesLiveProviderIdsMock.mockResolvedValue([]);
    renderHermes();

    await waitFor(() =>
      expect(latestPresentation()).toMatchObject({
        editDisabledReason: undefined,
        deleteDisabledReason: undefined,
      }),
    );
  });

  it("stay read-only while Hermes still defines them", async () => {
    getHermesLiveProviderIdsMock.mockResolvedValue([dictProvider.id]);
    renderHermes();

    await waitFor(() =>
      expect(latestPresentation()?.deleteDisabledReason).toBe(
        "provider.managedByHermesHint",
      ),
    );
  });

  it("stay read-only when the Hermes config cannot be read", async () => {
    getHermesLiveProviderIdsMock.mockRejectedValue(
      new Error("Failed to parse Hermes config as YAML"),
    );
    renderHermes();

    await screen.findByText("无法读取 apps.hermes 配置文件");
    await waitFor(() =>
      expect(latestPresentation()?.deleteDisabledReason).toBe(
        "provider.managedByHermesHint",
      ),
    );
  });

  it("lock again when re-reading the Hermes config fails", async () => {
    getHermesLiveProviderIdsMock.mockResolvedValue([]);
    const { queryClient } = renderHermes();
    await waitFor(() =>
      expect(latestPresentation()).toMatchObject({
        deleteDisabledReason: undefined,
      }),
    );

    // 刷新失败时 React Query 保留旧的 []，不能据此继续放开
    getHermesLiveProviderIdsMock.mockRejectedValue(
      new Error("Failed to parse Hermes config as YAML"),
    );
    await queryClient.invalidateQueries({
      queryKey: hermesKeys.liveProviderIds,
    });

    await waitFor(() =>
      expect(latestPresentation()?.deleteDisabledReason).toBe(
        "provider.managedByHermesHint",
      ),
    );
  });
});
