import { useProviderEditorConflict } from "@/hooks/useProviderEditorConflict";
import { useProviderEditorView } from "@/hooks/useProviderEditorView";
import type { ProviderEditorSave } from "@/lib/api/providers";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Save } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FullScreenPanel } from "@/components/common/FullScreenPanel";
import { AuthSettingsPanel } from "@/components/providers/AuthSettingsPanel";
import type { AuthCenterTarget } from "@/lib/api";
import type { Provider } from "@/types";
import {
  ProviderForm,
  type ProviderFormValues,
} from "@/components/providers/forms/ProviderForm";
import {
  openclawApi,
  providerRuntimeApi,
  providersApi,
  type AppId,
} from "@/lib/api";
import { APP_DISPLAY_NAME } from "@/components/shell/AppGlyph";
import type { ModeView } from "@/components/providers/presentation";

interface EditProviderDialogProps {
  open: boolean;
  provider: Provider | null;
  onOpenChange: (open: boolean) => void;
  onSubmit: (payload: {
    provider: Provider;
    originalId?: string;
    editorSave?: ProviderEditorSave;
  }) => Promise<void> | void;
  appId: AppId;
  isProxyTakeover?: boolean; // 代理接管模式下不读取 live（避免显示被接管后的代理配置）
  /** 从供应商页哪一格打开的，见 ProviderForm 的同名参数 */
  modeView?: ModeView;
}

const asRecord = (value: unknown): Record<string, unknown> | null =>
  typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;

export function EditProviderDialog({
  open,
  provider,
  onOpenChange,
  onSubmit,
  appId,
  isProxyTakeover = false,
  modeView,
}: EditProviderDialogProps) {
  const { t } = useTranslation();
  // 编辑会话令牌：宿主（EditProviderHost）在两次编辑之间一直挂着，每次打开 / 换供应商算一次
  // 新会话。上一次没保存完的请求既不能禁用下一次的保存按钮，也不能关掉下一次的编辑页，
  // 冲突提示只属于发起它的那次会话（上游 49e82664）。
  const formSessionSequence = useRef(0);
  const formSessionToken = useMemo(
    () => ++formSessionSequence.current,
    [appId, open, provider?.id],
  );
  const currentFormSessionToken = useRef(formSessionToken);
  currentFormSessionToken.current = formSessionToken;
  // 表单用了聚合的简化布局：页头标「聚合模式」；只认当前会话（上游 9b6a9a0b）
  const [stackLayoutState, setStackLayoutState] = useState({
    token: formSessionToken,
    stackLayout: false,
  });
  const stackLayout =
    stackLayoutState.token === formSessionToken && stackLayoutState.stackLayout;
  const handleStackLayoutChange = useCallback(
    (next: boolean) => {
      if (currentFormSessionToken.current === formSessionToken) {
        setStackLayoutState({ token: formSessionToken, stackLayout: next });
      }
    },
    [formSessionToken],
  );
  const [formSubmittingState, setFormSubmittingState] = useState({
    token: formSessionToken,
    submitting: false,
  });
  const isFormSubmitting =
    formSubmittingState.token === formSessionToken &&
    formSubmittingState.submitting;
  const handleSubmittingChange = useCallback(
    (submitting: boolean) => {
      if (currentFormSessionToken.current === formSessionToken) {
        setFormSubmittingState({ token: formSessionToken, submitting });
      }
    },
    [formSessionToken],
  );
  const editorConflict = useProviderEditorConflict(
    open,
    `${appId}:${provider?.id ?? ""}:${formSessionToken}`,
  );
  const providerEditor = useProviderEditorView(
    open &&
      (appId === "claude" ||
        appId === "codex" ||
        appId === "gemini" ||
        appId === "grokbuild" ||
        appId === "agy") &&
      !!provider,
    provider?.settingsConfig ?? {},
    provider?.id ?? "",
    appId === "codex"
      ? "codex"
      : appId === "grokbuild"
        ? "grokbuild"
        : appId === "gemini"
          ? "gemini"
          : appId === "agy"
            ? "agy"
            : "claude",
    provider?.category,
  );
  // 默认使用传入的 provider.settingsConfig，若当前编辑对象是"当前生效供应商"，则尝试读取实时配置替换初始值。
  // 与 formSessionToken 绑定：同一宿主里换供应商或换应用时，不残留上一个供应商的 liveSettings
  // （上游 9b6a9a0b；Claude / Codex / Gemini / Grok Build / agy 的编辑视图由 useProviderEditorView 按身份隔离）
  const [liveState, setLiveState] = useState<{
    token: number;
    settings: Record<string, unknown> | null;
  }>({ token: formSessionToken, settings: null });
  const liveSettings =
    liveState.token === formSessionToken ? liveState.settings : null;
  const editorReady =
    (appId !== "claude" &&
      appId !== "codex" &&
      appId !== "gemini" &&
      appId !== "grokbuild" &&
      appId !== "agy" &&
      appId !== "stepcode") ||
    (appId === "stepcode" ? !!liveSettings : !!providerEditor.view);
  // 表单里「添加或管理账号」打开的授权中心（盖在表单上，关掉回到表单）
  const [authSettingsTarget, setAuthSettingsTarget] =
    useState<AuthCenterTarget | null>(null);
  useEffect(() => {
    setAuthSettingsTarget(null);
  }, [appId, open, provider?.id]);
  const handlePanelClose = useCallback(() => {
    if (authSettingsTarget) {
      setAuthSettingsTarget(null);
      return;
    }
    onOpenChange(false);
  }, [authSettingsTarget, onOpenChange]);

  // 同一编辑会话只加载一次，避免编辑期间重渲染覆盖表单
  const loadedSessionTokenRef = useRef<number | null>(null);
  const isProxyTakeoverRef = useRef(isProxyTakeover);
  isProxyTakeoverRef.current = isProxyTakeover;

  useEffect(() => {
    let cancelled = false;
    const commitLiveState = (
      loaded: boolean,
      settings: Record<string, unknown> | null,
    ) => {
      if (!cancelled && currentFormSessionToken.current === formSessionToken) {
        if (loaded) {
          loadedSessionTokenRef.current = formSessionToken;
        }
        setLiveState({ token: formSessionToken, settings });
      }
    };
    const load = async () => {
      if (!open || !provider) {
        loadedSessionTokenRef.current = null;
        commitLiveState(false, null);
        return;
      }

      if (
        appId === "claude" ||
        appId === "codex" ||
        appId === "gemini" ||
        appId === "grokbuild" ||
        appId === "agy"
      )
        return;

      // 关键修复：同一编辑会话只加载一次
      if (loadedSessionTokenRef.current === formSessionToken) {
        return;
      }

      // 代理接管模式：Live 配置已被代理改写，读取 live 会导致编辑界面展示代理地址/占位符等内容
      // 因此直接回退到 SSOT（数据库）配置，避免用户困惑与误保存
      if (isProxyTakeoverRef.current) {
        commitLiveState(true, null);
        return;
      }

      // Step Code 的列表已经把 models.json 里的内容带回来：打开时的配置就是保存时的比对基准，
      // 期间文件被别处改过，后端会拒绝覆盖
      if (appId === "stepcode") {
        commitLiveState(true, asRecord(provider.settingsConfig) ?? {});
        return;
      }

      // OpenCode uses additive mode - each provider's config is stored independently in DB
      // Reading live config would return the full opencode.json (with $schema, provider, mcp etc.)
      // instead of just the provider fragment, causing incorrect nested structure on save.
      // MiniMax Code's, Kimi Code's and Oh My Pi's native configs are owned by
      // their catalog coordinators as well.
      if (
        appId === "opencode" ||
        appId === "mcode" ||
        appId === "kimi" ||
        appId === "qoder" ||
        appId === "dsh" ||
        appId === "omp" ||
        appId === "copilot" ||
        appId === "workbuddy" ||
        appId === "codebuddy" ||
        appId === "zcode"
      ) {
        commitLiveState(true, null);
        return;
      }

      if (appId === "openclaw") {
        try {
          const live = await openclawApi.getLiveProvider(provider.id);
          commitLiveState(true, live && typeof live === "object" ? live : null);
        } catch {
          commitLiveState(true, null);
        }
        return;
      }

      try {
        const currentId = await providersApi.getCurrent(appId);
        if (currentId && provider.id === currentId) {
          try {
            const live = (await providerRuntimeApi.getLiveProviderSettings(
              appId,
            )) as Record<string, unknown>;
            commitLiveState(
              true,
              live && typeof live === "object" ? live : null,
            );
          } catch {
            // 读取实时配置失败则回退到 SSOT（不打断编辑流程）
            commitLiveState(true, null);
          }
        } else {
          commitLiveState(true, null);
        }
      } catch {
        commitLiveState(true, null);
      }
    };
    void load();
    return () => {
      cancelled = true;
    };
  }, [open, provider?.id, appId, formSessionToken]); // 只依赖 provider.id，不依赖整个 provider 对象

  const initialSettingsConfig = useMemo(() => {
    if (
      (appId === "claude" ||
        appId === "codex" ||
        appId === "gemini" ||
        appId === "grokbuild" ||
        appId === "agy") &&
      providerEditor.view
    )
      return providerEditor.view.settings;
    const storedSettings = asRecord(provider?.settingsConfig);
    return (liveSettings ?? storedSettings ?? {}) as Record<string, unknown>;
  }, [liveSettings, provider?.settingsConfig, appId, providerEditor.view]); // 只依赖表单初始化所需字段，不依赖整个 provider

  // 固定 initialData，防止 provider 对象更新时重置表单
  const initialData = useMemo(() => {
    if (!provider) return null;
    return {
      name: provider.name,
      notes: provider.notes,
      websiteUrl: provider.websiteUrl,
      settingsConfig: initialSettingsConfig,
      category: provider.category,
      meta: provider.meta,
      icon: provider.icon,
      iconColor: provider.iconColor,
    };
  }, [
    open, // 修复：编辑保存后再次打开显示旧数据，依赖 open 确保每次打开时重新读取最新 provider 数据
    provider?.id, // 只依赖 ID，provider 对象更新不会触发重新计算
    provider?.meta, // 需要依赖 meta 以便正确初始化 testConfig 和 proxyConfig
    initialSettingsConfig,
  ]);

  const handleSubmit = useCallback(
    async (values: ProviderFormValues) => {
      if (!provider) return;

      // 注意：values.settingsConfig 已经是最终的配置字符串
      // ProviderForm 已经为不同的 app 类型（Claude/Codex/Gemini/Grok Build）正确组装了配置
      const parsedConfig = JSON.parse(values.settingsConfig) as Record<
        string,
        unknown
      >;
      const nextProviderId =
        (appId === "opencode" ||
          appId === "openclaw" ||
          appId === "pi" ||
          appId === "omp") &&
        values.providerKey?.trim()
          ? values.providerKey.trim()
          : provider.id;

      const updatedProvider: Provider = {
        ...provider,
        id: nextProviderId,
        name: values.name.trim(),
        notes: values.notes?.trim() || undefined,
        websiteUrl: values.websiteUrl?.trim() || undefined,
        settingsConfig: parsedConfig,
        icon: values.icon?.trim() || undefined,
        iconColor: values.iconColor?.trim() || undefined,
        ...(values.presetCategory ? { category: values.presetCategory } : {}),
        // 保留或更新 meta 字段
        ...(values.meta ? { meta: values.meta } : {}),
      };

      if (
        (appId === "claude" ||
          appId === "codex" ||
          appId === "gemini" ||
          appId === "grokbuild" ||
          appId === "agy") &&
        !providerEditor.view
      )
        return;
      const saved = await editorConflict.run((policy) =>
        onSubmit({
          ...((appId === "claude" ||
            appId === "codex" ||
            appId === "gemini" ||
            appId === "grokbuild" ||
            appId === "agy") &&
          providerEditor.view
            ? {
                editorSave: {
                  base: providerEditor.view.settings,
                  onConflict: policy,
                },
              }
            : appId === "stepcode" && liveSettings
              ? { editorSave: { base: liveSettings, onConflict: policy } }
              : {}),
          provider: updatedProvider,
          originalId: provider.id,
        }),
      );
      if (saved && currentFormSessionToken.current === formSessionToken) {
        onOpenChange(false);
      }
    },
    [
      appId,
      onSubmit,
      onOpenChange,
      provider,
      providerEditor.view,
      liveSettings,
      editorConflict.run,
      formSessionToken,
    ],
  );

  if (!provider || !initialData) {
    return null;
  }

  return (
    <>
      {editorConflict.dialog}
      <FullScreenPanel
        // 首份编辑视图到了再打开：本地读取很快，先显示加载页会闪一下；加载失败仍打开，
        // 让用户看到原因并重试
        isOpen={open && (editorReady || !!providerEditor.error)}
        trackUnsavedChanges
        title={t("provider.editProvider")}
        subtitle={
          stackLayout
            ? t("provider.formSubtitleStack", { app: APP_DISPLAY_NAME[appId] })
            : undefined
        }
        onClose={handlePanelClose}
        footer={
          <Button
            type="submit"
            form="provider-form"
            disabled={isFormSubmitting || !editorReady}
            className="bg-primary text-primary-foreground hover:bg-primary/90"
          >
            <Save className="h-4 w-4 mr-2" />
            {t("common.save")}
          </Button>
        }
      >
        {!editorReady ? (
          <div role="status">
            {providerEditor.error
              ? t("claudeConfig.editorLoadFailed")
              : t("common.loading")}
            {providerEditor.error && (
              <Button onClick={providerEditor.retry}>
                {t("common.retry")}
              </Button>
            )}
          </div>
        ) : (
          <>
            {(appId === "claude" ||
              appId === "codex" ||
              appId === "gemini" ||
              appId === "grokbuild") &&
              !!providerEditor.view?.inactive.length && (
                <p className="text-sm text-muted-foreground">
                  {t("claudeConfig.inactiveFields")}:{" "}
                  {providerEditor.view.inactive
                    .map((field) => field.path.join("."))
                    .join(", ")}
                </p>
              )}
            <ProviderForm
              key={formSessionToken}
              appId={appId}
              providerId={provider.id}
              submitLabel={t("common.save")}
              modeView={modeView}
              onStackLayoutChange={handleStackLayoutChange}
              onSubmit={handleSubmit}
              onCancel={() => onOpenChange(false)}
              onSubmittingChange={handleSubmittingChange}
              initialData={initialData}
              showButtons={false}
              onManageAuthAccounts={setAuthSettingsTarget}
            />
          </>
        )}
      </FullScreenPanel>
      {/* 放在表单面板外面：授权中心里的开关、下拉（含渲染到 body 的选项）不沿组件树冒泡到
          表单的未保存登记；两个面板都渲染到 body，后打开的在上，Esc 按打开顺序先关它 */}
      <AuthSettingsPanel
        target={authSettingsTarget}
        onClose={() => setAuthSettingsTarget(null)}
      />
    </>
  );
}
