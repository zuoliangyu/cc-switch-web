import { GrokDesktopAccountSelect } from "./GrokOfficialAccount";
import { providerProxyUrl } from "@/lib/proxyUrl";
import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { useForm } from "react-hook-form";
import { zodResolver } from "@hookform/resolvers/zod";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Form,
  FormControl,
  FormField,
  FormItem,
  FormLabel,
  FormMessage,
} from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import JsonEditor from "@/components/JsonEditor";
import { providerSchema, type ProviderFormData } from "@/lib/schemas/provider";
import {
  buildLocalProxyRequestOverrides,
  formatRequestOverrideObject,
} from "@/lib/requestOverrides";
import type {
  CodexApiFormat,
  CodexChatReasoning,
  PromptCacheRoutingMode,
  ProviderCategory,
  ProviderMeta,
} from "@/types";
import type { ProviderFormProps, ProviderFormValues } from "./ProviderForm";
import { BasicFormFields } from "./BasicFormFields";
import {
  CodexFormFields,
  type CodexFormFieldsActions,
} from "./CodexFormFields";
import {
  toUpstreamStreamModeChoice,
  upstreamStreamModeMeta,
  type UpstreamStreamModeChoice,
} from "./UpstreamStreamModeField";
import { ProviderPresetSelector } from "./ProviderPresetSelector";
import {
  grokBuildOfficialPreset,
  grokBuildProviderPresets,
  type GrokBuildProviderPreset,
} from "@/config/grokBuildProviderPresets";
import {
  codexApiFormatFromWireApi,
  extractCodexBaseUrl,
  extractCodexModelName,
  extractCodexWireApi,
} from "@/utils/codexConfigUtils";
import {
  GROK_BUILD_DEFAULT_API_BACKEND,
  GROK_BUILD_DEFAULT_CONTEXT_WINDOW,
  hasDefaultGrokModelTable,
  parseGrokBuildConfig,
  supportsGrokDesktopSync,
  updateGrokBuildConfig,
  validateGrokBuildConfigSyntax,
} from "@/utils/grokBuildConfig";
import { positiveInteger } from "@/lib/modelMetadata";
import { settingsApi } from "@/lib/api/settings";
import { useFormIssues } from "./hooks/useFormIssues";
import {
  NAME_FIELD,
  apiKeyIssues,
  nameIssues,
  routeOptionIssues,
  urlIssues,
  type FormIssue,
} from "./helpers/formIssues";
import {
  FieldError,
  OfficialAccountAddForm,
  OfficialAccountManagedInfo,
  TokenLimitInput,
  useOfficialAccountAddStep,
} from "./shared";
import { GROKBUILD_OFFICIAL_PROVIDER_ID } from "@/utils/providerCapabilities";
import { resolveManagedAccountId } from "@/lib/authBinding";

type GrokBuildProviderFormProps = Omit<ProviderFormProps, "appId">;

const CONFIG_FIELD = "grokbuild-config-toml";
const BILLING_MULTIPLIER_FIELD = "codex-billing-multiplier";

// 预设列表见 grokBuildProviderPresets.ts：独立维护（与 Codex 预设无联动），
// 不含官方 / OAuth / 国产官方直连 / 纯开源托管站，默认模型为 Grok 系。
const grokPresetEntries: Array<{
  id: string;
  preset: GrokBuildProviderPreset;
}> = [
  { id: GROKBUILD_OFFICIAL_PROVIDER_ID, preset: grokBuildOfficialPreset },
  ...grokBuildProviderPresets.map((preset, index) => ({
    id: `grokbuild-${index}`,
    preset,
  })),
];

export function GrokBuildProviderForm({
  providerLiveBase,
  providerId,
  submitLabel,
  onSubmit,
  onCancel,
  onSubmittingChange,
  initialData,
  showButtons = true,
  onManageAuthAccounts,
  onAccountLoginChange,
}: GrokBuildProviderFormProps) {
  const { t } = useTranslation();
  const [isDarkMode, setIsDarkMode] = useState(false);
  const initialConfigText =
    typeof initialData?.settingsConfig?.config === "string"
      ? initialData.settingsConfig.config
      : undefined;
  const initialConfig = useMemo(
    () => parseGrokBuildConfig(initialConfigText, initialData?.name),
    [initialConfigText, initialData?.name],
  );

  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(
    initialData ? null : "custom",
  );
  const [category, setCategory] = useState<ProviderCategory | undefined>(
    initialData?.category ?? "custom",
  );
  // 官方卡绑定的授权中心 xAI 账号（null = 跟随 Grok CLI 登录）
  const [selectedXaiAccountId, setSelectedXaiAccountId] = useState<
    string | null
  >(() => resolveManagedAccountId(initialData?.meta, "xai_oauth"));
  // 官方卡可选联动的 Grok Build Desktop 账号（null = 不联动桌面端）
  const [selectedDesktopAccountId, setSelectedDesktopAccountId] = useState<
    string | null
  >(() => initialData?.meta?.grokDesktopAccountId ?? null);
  const [desktopSync, setDesktopSync] = useState(
    initialData?.meta?.grokDesktopSync === true,
  );
  const { data: desktopStatus } = useQuery({
    queryKey: ["grokbuild-desktop-status"],
    queryFn: () => settingsApi.getGrokBuildDesktopStatus(),
    staleTime: 30_000,
  });
  // 没装桌面端就不出这个开关；已经打开的留着，好让人关掉
  const showDesktopSync =
    desktopStatus?.installed === true ||
    initialData?.meta?.grokDesktopSync === true;
  const showDesktopAccount =
    desktopStatus?.installed === true ||
    Boolean(initialData?.meta?.grokDesktopAccountId);
  const [partnerPromotionKey, setPartnerPromotionKey] = useState<string>();
  const [profile, setProfile] = useState(initialConfig.model);
  const [upstreamModel, setUpstreamModel] = useState(
    initialConfig.upstreamModel ?? initialConfig.model,
  );
  const [baseUrl, setBaseUrl] = useState(initialConfig.baseUrl);
  const [apiKey, setApiKey] = useState(initialConfig.apiKey);
  const [contextWindow, setContextWindow] = useState(
    String(initialConfig.contextWindow),
  );
  const [rawConfig, setRawConfig] = useState(
    initialConfigText ??
      updateGrokBuildConfig(
        typeof providerLiveBase?.config === "string"
          ? providerLiveBase.config
          : undefined,
        initialConfig,
      ),
  );
  const [apiFormat, setApiFormat] = useState<CodexApiFormat>(
    (initialData?.meta?.apiFormat as CodexApiFormat | undefined) ??
      "openai_responses",
  );
  const [codexChatReasoning, setCodexChatReasoning] =
    useState<CodexChatReasoning>(initialData?.meta?.codexChatReasoning ?? {});
  const [promptCacheRouting, setPromptCacheRouting] =
    useState<PromptCacheRoutingMode>(
      initialData?.meta?.promptCacheRouting ?? "auto",
    );
  const [takeoverEnabled, setTakeoverEnabled] = useState(true);
  const [isFullUrl, setIsFullUrl] = useState(
    initialData?.meta?.isFullUrl ?? false,
  );
  const [customUserAgent, setCustomUserAgent] = useState(
    initialData?.meta?.customUserAgent ?? "",
  );
  const [billingMultiplier, setBillingMultiplier] = useState(
    initialData?.meta?.billingMultiplier ?? "",
  );
  const [peakPricing, setPeakPricing] = useState(
    initialData?.meta?.peakPricing,
  );
  const [proxyUrl, setProxyUrl] = useState(providerProxyUrl(initialData?.meta));
  const [headersOverride, setHeadersOverride] = useState(
    formatRequestOverrideObject(
      initialData?.meta?.localProxyRequestOverrides?.headers,
    ),
  );
  const [bodyOverride, setBodyOverride] = useState(
    formatRequestOverrideObject(
      initialData?.meta?.localProxyRequestOverrides?.body,
    ),
  );
  const [upstreamStreamMode, setUpstreamStreamMode] =
    useState<UpstreamStreamModeChoice>(() =>
      toUpstreamStreamModeChoice(initialData?.meta?.upstreamStreamMode),
    );
  const [endpointAutoSelect, setEndpointAutoSelect] = useState(
    initialData?.meta?.endpointAutoSelect ?? true,
  );
  const [isEndpointModalOpen, setIsEndpointModalOpen] = useState(false);
  const [presetEndpoints, setPresetEndpoints] = useState<string[]>([]);
  const [draftCustomEndpoints, setDraftCustomEndpoints] = useState<string[]>(
    [],
  );

  const form = useForm<ProviderFormData>({
    resolver: zodResolver(providerSchema),
    defaultValues: {
      name: initialData?.name ?? initialConfig.name,
      websiteUrl: initialData?.websiteUrl ?? "",
      notes: initialData?.notes ?? "",
      settingsConfig: JSON.stringify({ config: rawConfig }),
      icon: initialData?.icon ?? "",
      iconColor: initialData?.iconColor ?? "",
    },
    mode: "onSubmit",
  });
  const { isSubmitting } = form.formState;
  const name = form.watch("name");
  const websiteUrl = form.watch("websiteUrl") ?? "";

  const isOfficial = category === "official";
  // 新增官方账号统一在授权中心登录
  const isOfficialAccountAdd = !initialData && isOfficial;
  const { showOfficialAccountAdd } = useOfficialAccountAddStep(
    isOfficialAccountAdd,
    onAccountLoginChange,
  );
  const desktopSyncSupported = supportsGrokDesktopSync({
    baseUrl,
    model: upstreamModel,
    apiFormat,
    isFullUrl,
  });
  // 语法坏了就没法只改表单管的那几项，重写会丢掉里面的全局设置：先锁住上面的字段，等改好
  const configSyntaxError = validateGrokBuildConfigSyntax(rawConfig);
  const codexFieldsRef = useRef<CodexFormFieldsActions>(null);
  const hasEnvKey = Boolean(parseGrokBuildConfig(rawConfig).envKey?.trim());
  const issues: FormIssue[] = [
    ...(isOfficial || !configSyntaxError ? nameIssues(t, name) : []),
    ...(configSyntaxError
      ? [{ field: CONFIG_FIELD, message: "" }]
      : isOfficial
        ? []
        : [
            ...apiKeyIssues(
              t,
              "codexApiKey",
              Boolean(apiKey.trim()) || hasEnvKey,
            ),
            ...urlIssues(t, "codexBaseUrl", baseUrl),
            ...routeOptionIssues({
              billingMultiplierField: BILLING_MULTIPLIER_FIELD,
              billingMultiplier,
              headersOverride,
              bodyOverride,
              reveal: () => codexFieldsRef.current?.expandAdvanced(),
            }),
          ]),
  ];
  const { errorFor, blockSave } = useFormIssues(issues, selectedPresetId ?? "");
  // 「获取 API Key」优先用预设的 apiKeyUrl（控制台 Key 页），没有就用官网，与 useApiKeyLink 一致
  const apiKeyLinkUrl =
    grokPresetEntries.find((entry) => entry.id === selectedPresetId)?.preset
      .apiKeyUrl || websiteUrl;

  useEffect(() => {
    const updateTheme = () =>
      setIsDarkMode(document.documentElement.classList.contains("dark"));
    updateTheme();
    const observer = new MutationObserver(updateTheme);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class"],
    });
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    onSubmittingChange?.(isSubmitting);
  }, [isSubmitting, onSubmittingChange]);

  const speedTestEndpoints = useMemo(() => {
    const urls = new Set<string>();
    const add = (url?: string) => {
      const normalized = url?.trim().replace(/\/+$/, "");
      if (normalized) urls.add(normalized);
    };
    add(baseUrl);
    presetEndpoints.forEach(add);
    draftCustomEndpoints.forEach(add);
    return Array.from(urls).map((url) => ({ url }));
  }, [baseUrl, draftCustomEndpoints, presetEndpoints]);

  const syncStructuredConfig = (
    overrides: Partial<ReturnType<typeof parseGrokBuildConfig>>,
  ) => {
    const next = {
      model: profile,
      upstreamModel,
      baseUrl,
      name: form.getValues("name") || initialConfig.name,
      apiKey,
      contextWindow: Number.parseInt(contextWindow, 10),
      ...overrides,
      apiBackend: GROK_BUILD_DEFAULT_API_BACKEND,
    };
    setRawConfig((current) => updateGrokBuildConfig(current, next));
  };

  const handlePresetChange = (presetId: string) => {
    setSelectedPresetId(presetId);
    if (presetId === "custom") {
      setCategory("custom");
      setPartnerPromotionKey(undefined);
      setPresetEndpoints([]);
      if (category === "official") {
        syncStructuredConfig({});
      }
      return;
    }

    if (presetId === GROKBUILD_OFFICIAL_PROVIDER_ID) {
      // 官方登录：无 API Key / 地址 / 模型表可填，提交走 ensure seed 流程
      form.setValue("name", grokBuildOfficialPreset.name);
      form.setValue("websiteUrl", grokBuildOfficialPreset.websiteUrl);
      form.setValue("icon", grokBuildOfficialPreset.icon ?? "");
      form.setValue("iconColor", grokBuildOfficialPreset.iconColor ?? "");
      setCategory("official");
      setPartnerPromotionKey(undefined);
      setPresetEndpoints([]);
      setRawConfig(
        typeof providerLiveBase?.config === "string"
          ? providerLiveBase.config
          : "",
      );
      return;
    }

    const entry = grokPresetEntries.find(
      (candidate) => candidate.id === presetId,
    );
    if (!entry) return;
    const preset = entry.preset;
    const presetName = preset.nameKey ? String(t(preset.nameKey)) : preset.name;
    const presetBaseUrl = extractCodexBaseUrl(preset.config) ?? "";
    const presetModel = extractCodexModelName(preset.config) ?? profile;
    const presetApiFormat =
      preset.apiFormat ??
      codexApiFormatFromWireApi(extractCodexWireApi(preset.config)) ??
      "openai_responses";
    const presetApiKey =
      "auth" in preset && typeof preset.auth?.OPENAI_API_KEY === "string"
        ? preset.auth.OPENAI_API_KEY
        : "";
    form.setValue("name", presetName);
    form.setValue("websiteUrl", preset.websiteUrl ?? "");
    form.setValue("icon", preset.icon ?? "");
    form.setValue("iconColor", preset.iconColor ?? "");
    setCategory(preset.category ?? "custom");
    setPartnerPromotionKey(preset.partnerPromotionKey);
    setBaseUrl(presetBaseUrl);
    setApiKey(presetApiKey);
    setUpstreamModel(presetModel);
    setApiFormat(presetApiFormat);
    setPresetEndpoints(preset.endpointCandidates ?? []);
    setRawConfig(
      updateGrokBuildConfig(
        typeof providerLiveBase?.config === "string"
          ? providerLiveBase.config
          : undefined,
        {
          model: profile,
          upstreamModel: presetModel,
          baseUrl: presetBaseUrl,
          name: presetName,
          apiKey: presetApiKey,
          apiBackend: GROK_BUILD_DEFAULT_API_BACKEND,
          contextWindow: Number.parseInt(contextWindow, 10),
        },
      ),
    );
  };

  const handleRawConfigChange = (value: string) => {
    setRawConfig(value);
    if (!hasDefaultGrokModelTable(value)) return;
    const parsed = parseGrokBuildConfig(value, form.getValues("name"));
    setProfile(parsed.model);
    setUpstreamModel(parsed.upstreamModel ?? parsed.model);
    setBaseUrl(parsed.baseUrl);
    setApiKey(parsed.apiKey);
    setContextWindow(String(parsed.contextWindow));
    if (parsed.name) form.setValue("name", parsed.name);
  };

  const handleSubmit = async (values: ProviderFormData) => {
    if (blockSave()) return;
    const name = values.name.trim();

    // 官方条目：config 快照原样透传（新增时为空），不做自定义模型字段校验，
    // 也不重建 config —— 编辑只允许改名称 / 图标等元信息和 config.toml 里的全局设置
    // （保存时后端三方比较写 live，行保持快照）；语法不对在 blockSave 里就拦下了。
    if (isOfficial) {
      // 绑了账号的卡：切过来时 Grok CLI 的登录换成这个号；不绑就跟随 Grok CLI 自己的登录
      const baseMeta: ProviderMeta | undefined = initialData?.meta
        ? {
            ...initialData.meta,
            customUserAgent: undefined,
            proxyConfig: undefined,
            proxyUrl: undefined,
            grokDesktopSync: undefined,
          }
        : undefined;
      const boundMeta: ProviderMeta | undefined = selectedXaiAccountId
        ? {
            ...(baseMeta ?? {}),
            authBinding: {
              source: "managed_account",
              authProvider: "xai_oauth",
              accountId: selectedXaiAccountId,
            },
          }
        : baseMeta?.authBinding
          ? { ...baseMeta, authBinding: undefined }
          : baseMeta;
      const officialMeta: ProviderMeta | undefined =
        selectedDesktopAccountId || boundMeta?.grokDesktopAccountId
          ? {
              ...boundMeta,
              grokDesktopAccountId: selectedDesktopAccountId ?? undefined,
            }
          : boundMeta;
      await onSubmit({
        ...values,
        name,
        websiteUrl: values.websiteUrl?.trim() ?? "",
        notes: values.notes?.trim() ?? "",
        settingsConfig: JSON.stringify({ config: rawConfig }),
        presetId: selectedPresetId ?? undefined,
        presetCategory: "official",
        meta: officialMeta,
      });
      return;
    }

    // 留空沿用 Grok Build 的默认窗口，和输入框里的提示一致
    const parsedContextWindow =
      positiveInteger(contextWindow) ?? GROK_BUILD_DEFAULT_CONTEXT_WINDOW;
    const finalConfig = updateGrokBuildConfig(rawConfig, {
      model: profile,
      upstreamModel,
      baseUrl,
      name,
      apiKey,
      apiBackend: GROK_BUILD_DEFAULT_API_BACKEND,
      contextWindow: parsedContextWindow,
    });
    const requestOverrides = buildLocalProxyRequestOverrides(
      headersOverride,
      bodyOverride,
    );

    const customEndpoints = Object.fromEntries(
      draftCustomEndpoints.map((url) => [
        url,
        { url, addedAt: Date.now(), lastUsed: undefined },
      ]),
    );
    const initialMeta = { ...(initialData?.meta ?? {}) };
    delete initialMeta.custom_endpoints;
    const meta: ProviderMeta = {
      ...initialMeta,
      apiFormat,
      isFullUrl,
      endpointAutoSelect,
      partnerPromotionKey,
      promptCacheRouting,
      codexChatReasoning,
      customUserAgent: customUserAgent.trim() || undefined,
      billingMultiplier: billingMultiplier.trim() || undefined,
      peakPricing,
      proxyConfig: undefined,
      grokDesktopAccountId: undefined,
      proxyUrl: proxyUrl.trim() || undefined,
      localProxyRequestOverrides: requestOverrides.overrides,
      upstreamStreamMode: upstreamStreamModeMeta(upstreamStreamMode),
      grokDesktopSync: desktopSync || undefined,
    };
    if (!providerId && Object.keys(customEndpoints).length > 0) {
      meta.custom_endpoints = customEndpoints;
    }
    const payload: ProviderFormValues = {
      ...values,
      name,
      websiteUrl: values.websiteUrl?.trim() ?? "",
      notes: values.notes?.trim() ?? "",
      settingsConfig: JSON.stringify({ config: finalConfig }),
      presetId: selectedPresetId ?? undefined,
      presetCategory: category ?? "custom",
      meta,
    };

    await onSubmit(payload);
  };

  const presetSelector = !initialData && (
    <ProviderPresetSelector
      selectedPresetId={selectedPresetId}
      presetEntries={grokPresetEntries}
      onPresetChange={handlePresetChange}
    />
  );

  if (isOfficialAccountAdd) {
    return (
      <OfficialAccountAddForm
        form={form}
        presetSelector={presetSelector}
        showPanel={showOfficialAccountAdd}
        authProvider="xai_oauth"
        onManageAuthAccounts={onManageAuthAccounts}
      />
    );
  }

  return (
    <Form {...form}>
      <form
        id="provider-form"
        // 网址格式不对时 zod 先拦下，其余没填的也要一起标出来
        onSubmit={form.handleSubmit(handleSubmit, blockSave)}
        className="space-y-6 glass rounded-xl p-6 border border-white/10"
      >
        {presetSelector}

        <fieldset
          disabled={!isOfficial && Boolean(configSyntaxError)}
          className="min-w-0 space-y-6 border-0 p-0 disabled:opacity-50"
        >
          <BasicFormFields form={form} nameError={errorFor(NAME_FIELD)} />

          {isOfficial && (
            <OfficialAccountManagedInfo
              authProvider="xai_oauth"
              accountId={selectedXaiAccountId}
              onManageAuthAccounts={onManageAuthAccounts}
              onBind={
                resolveManagedAccountId(initialData?.meta, "xai_oauth")
                  ? undefined
                  : setSelectedXaiAccountId
              }
            />
          )}

          {isOfficial && showDesktopAccount && (
            <GrokDesktopAccountSelect
              value={selectedDesktopAccountId}
              onChange={setSelectedDesktopAccountId}
              onManageAccounts={
                onManageAuthAccounts
                  ? () => onManageAuthAccounts("grokbuild_desktop_account")
                  : undefined
              }
            />
          )}

          {!isOfficial && (
            <>
              <CodexFormFields
                appId="grokbuild"
                providerId={providerId}
                codexApiKey={apiKey}
                onApiKeyChange={(value) => {
                  setApiKey(value);
                  syncStructuredConfig({ apiKey: value });
                }}
                category={category}
                shouldShowApiKeyLink={Boolean(apiKeyLinkUrl)}
                websiteUrl={apiKeyLinkUrl}
                shouldShowSpeedTest
                codexBaseUrl={baseUrl}
                onBaseUrlChange={(value) => {
                  setBaseUrl(value);
                  syncStructuredConfig({ baseUrl: value });
                }}
                isFullUrl={isFullUrl}
                onFullUrlChange={setIsFullUrl}
                isEndpointModalOpen={isEndpointModalOpen}
                onEndpointModalToggle={setIsEndpointModalOpen}
                onCustomEndpointsChange={setDraftCustomEndpoints}
                autoSelect={endpointAutoSelect}
                onAutoSelectChange={setEndpointAutoSelect}
                takeoverEnabled={takeoverEnabled}
                onTakeoverEnabledChange={setTakeoverEnabled}
                modelName={upstreamModel}
                onModelNameChange={(value) => {
                  setUpstreamModel(value);
                  syncStructuredConfig({ upstreamModel: value });
                }}
                apiFormat={apiFormat}
                onApiFormatChange={(value) => {
                  setApiFormat(value);
                }}
                codexChatReasoning={codexChatReasoning}
                onCodexChatReasoningChange={setCodexChatReasoning}
                promptCacheRouting={promptCacheRouting}
                onPromptCacheRoutingChange={setPromptCacheRouting}
                speedTestEndpoints={speedTestEndpoints}
                customUserAgent={customUserAgent}
                onCustomUserAgentChange={setCustomUserAgent}
                billingMultiplier={billingMultiplier}
                onBillingMultiplierChange={setBillingMultiplier}
                peakPricing={peakPricing}
                onPeakPricingChange={setPeakPricing}
                proxyUrl={proxyUrl}
                onProxyUrlChange={setProxyUrl}
                localProxyHeadersOverride={headersOverride}
                onLocalProxyHeadersOverrideChange={setHeadersOverride}
                localProxyBodyOverride={bodyOverride}
                onLocalProxyBodyOverrideChange={setBodyOverride}
                upstreamStreamMode={upstreamStreamMode}
                onUpstreamStreamModeChange={setUpstreamStreamMode}
                errorFor={errorFor}
                apiKeyRequired={!hasEnvKey}
                actionsRef={codexFieldsRef}
              />

              <FormItem>
                <FormLabel htmlFor="grokbuild-context-window">
                  {t("providerForm.tokenLimits.contextWindow", {
                    defaultValue: "上下文窗口",
                  })}
                </FormLabel>
                <TokenLimitInput
                  kind="context"
                  id="grokbuild-context-window"
                  value={contextWindow}
                  placeholder={String(GROK_BUILD_DEFAULT_CONTEXT_WINDOW)}
                  onChange={(value) => {
                    setContextWindow(value);
                    syncStructuredConfig({
                      contextWindow: Number.parseInt(value, 10),
                    });
                  }}
                />
              </FormItem>

              {showDesktopSync && (
                <div className="flex items-start justify-between gap-4">
                  <div className="min-w-0 space-y-1">
                    <Label htmlFor="grokbuild-desktop-sync">
                      {t("grokBuild.desktopSync.label", {
                        defaultValue: "同步到 Grok Build Desktop",
                      })}
                    </Label>
                    <p
                      id="grokbuild-desktop-sync-description"
                      className="m-0 text-xs text-muted-foreground"
                    >
                      {t("grokBuild.desktopSync.description", {
                        defaultValue:
                          "切换到这张卡时，把地址和 API Key 也写进桌面端，重启桌面端后生效。请求连同 Key 会经过 Grok Build 的服务器；你在桌面端里自己加的 Key 可能被替换。Plus 套餐不能用。",
                      })}
                    </p>
                    {!desktopSyncSupported && (
                      <p
                        id="grokbuild-desktop-sync-unsupported"
                        className="m-0 text-xs text-amber-600 dark:text-amber-400"
                      >
                        {t("notifications.grokBuildDesktop.unsupportedCard")}
                      </p>
                    )}
                  </div>
                  <Switch
                    id="grokbuild-desktop-sync"
                    aria-describedby={
                      desktopSyncSupported
                        ? "grokbuild-desktop-sync-description"
                        : "grokbuild-desktop-sync-description grokbuild-desktop-sync-unsupported"
                    }
                    checked={desktopSync}
                    // 已经打开的还能关掉
                    disabled={!desktopSyncSupported && !desktopSync}
                    onCheckedChange={setDesktopSync}
                  />
                </div>
              )}
            </>
          )}
        </fieldset>
        <div className="space-y-2">
          <FormLabel htmlFor={CONFIG_FIELD}>
            {t("grokBuild.rawConfig", { defaultValue: "config.toml" })}
          </FormLabel>
          <p className="text-xs text-muted-foreground">
            {t("grokBuild.keyFieldScope")}
          </p>
          <JsonEditor
            id={CONFIG_FIELD}
            value={rawConfig}
            onChange={handleRawConfigChange}
            placeholder=""
            darkMode={isDarkMode}
            rows={3}
            showValidation={false}
            language="javascript"
          />
          <FieldError
            field={CONFIG_FIELD}
            message={
              configSyntaxError
                ? t("grokBuild.invalidToml", {
                    error: configSyntaxError,
                    defaultValue: `Invalid config.toml: ${configSyntaxError}`,
                  })
                : undefined
            }
          />
        </div>

        <FormField
          control={form.control}
          name="settingsConfig"
          render={() => (
            <FormItem className="hidden">
              <FormControl>
                <Input type="hidden" />
              </FormControl>
              <FormMessage />
            </FormItem>
          )}
        />

        {showButtons && (
          <div className="flex justify-end gap-2">
            <Button variant="outline" type="button" onClick={onCancel}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={isSubmitting}>
              {submitLabel}
            </Button>
          </div>
        )}
      </form>
    </Form>
  );
}
