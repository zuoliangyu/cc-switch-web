import { providerProxyUrl } from "@/lib/proxyUrl";
import {
  claudeStackModelsFromEnv,
  createClaudeStackModelRow,
  normalizeClaudeStackModels,
  type ClaudeStackModelRow,
} from "./ClaudeStackModelsField";
import type { ClaudeStackModel } from "@/types";
import { setClaudeOneMMarker } from "./hooks/useModelState";
import { overlayCodexProviderConfig } from "@/utils/codexEditorOverlay";
import { useEffect, useMemo, useState, useCallback, useRef } from "react";
import { useQuery } from "@tanstack/react-query";
import { useForm, useWatch } from "react-hook-form";
import { overlayGeminiProviderFields } from "@/utils/geminiEditorOverlay";
import {
  overlayClaudeProviderFields,
  withClaudeGatewayDefaults,
} from "@/utils/claudeEditorOverlay";
import { zodResolver } from "@hookform/resolvers/zod";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Form, FormField, FormItem, FormMessage } from "@/components/ui/form";
import { providerSchema, type ProviderFormData } from "@/lib/schemas/provider";
import {
  buildLocalProxyRequestOverrides,
  formatRequestOverrideObject,
} from "@/lib/requestOverrides";
import {
  providersApi,
  type AppId,
  type AuthCenterTarget,
  type ManagedAuthProvider,
} from "@/lib/api";
import { AgyConfigEditor } from "./AgyConfigEditor";
import {
  AGY_LIVE_CONFIG_KEY,
  parseAgyLiveConfig,
  useAgyLiveConfig,
} from "./hooks/useAgyLiveConfig";
import type {
  ProviderCategory,
  ProviderMeta,
  ProviderTestConfig,
  ClaudeApiFormat,
  CodexApiFormat,
  CodexCopilotApiFormat,
  CodexCatalogModel,
  CodexChatReasoning,
  PromptCacheRoutingMode,
  ClaudeApiKeyField,
} from "@/types";
import {
  providerPresets,
  type ProviderPreset,
} from "@/config/claudeProviderPresets";
import {
  codexProviderPresets,
  type CodexProviderPreset,
} from "@/config/codexProviderPresets";
import { agyPresetSettings } from "@/config/agyPresetModels";
import {
  geminiProviderPresets,
  type GeminiProviderPreset,
} from "@/config/geminiProviderPresets";
import { ProviderProxyField } from "./ProviderProxyField";
import {
  opencodeProviderPresets,
  type OpenCodeProviderPreset,
} from "@/config/opencodeProviderPresets";
import {
  openclawProviderPresets,
  rebaseOpenClawSuggestedDefaults,
  savedOpenClawModelIds,
  type OpenClawProviderPreset,
  type OpenClawSuggestedDefaults,
} from "@/config/openclawProviderPresets";
import {
  hermesProviderPresets,
  type HermesProviderPreset,
} from "@/config/hermesProviderPresets";
import { isHermesBuiltinProviderId } from "@/config/hermesBuiltinProviderIds";
import {
  zcodeProviderPresets,
  type ZCodeProviderPreset,
} from "@/config/zcodeProviderPresets";
import { OPENCODE_FIELD_IDS, OpenCodeFormFields } from "./OpenCodeFormFields";
import { OpenClawFormFields, openclawModelIdField } from "./OpenClawFormFields";
import { HermesFormFields, hermesModelIdField } from "./HermesFormFields";
import { ZCodeFormFields } from "./ZCodeFormFields";
import type { UniversalProviderPreset } from "@/config/universalProviderPresets";
import {
  applyTemplateValues,
  getApiKeyFromConfig,
  hasApiKeyField,
} from "@/utils/providerConfigUtils";
import {
  extractCodexModelName,
  extractCodexWireApi,
  setCodexModelName as setCodexModelNameInConfig,
  setCodexWireApi,
} from "@/utils/codexConfigUtils";
import { mergeProviderMeta } from "@/utils/providerMetaUtils";
import { appHas } from "@/config/appSpecs";
import {
  BillingMultiplierField,
  isValidBillingMultiplier,
} from "./BillingMultiplierField";
import { getCodexCustomTemplate } from "@/config/codexTemplates";
import CodexConfigEditor from "./CodexConfigEditor";
import { CommonConfigEditor } from "./CommonConfigEditor";
import GeminiConfigEditor from "./GeminiConfigEditor";
import JsonEditor from "@/components/JsonEditor";
import { Label } from "@/components/ui/label";
import { ProviderPresetSelector } from "./ProviderPresetSelector";
import { BasicFormFields } from "./BasicFormFields";
import {
  ClaudeFormFields,
  type ClaudeFormFieldsActions,
} from "./ClaudeFormFields";
import {
  toClaudeReasoningEffortChoice,
  type ClaudeReasoningEffortChoice,
} from "./ClaudeReasoningEffortField";
import {
  toUpstreamStreamModeChoice,
  upstreamStreamModeMeta,
  type UpstreamStreamModeChoice,
} from "./UpstreamStreamModeField";
import {
  CodexFormFields,
  type CodexFormFieldsActions,
} from "./CodexFormFields";
import { GeminiFormFields } from "./GeminiFormFields";
import { McodeProviderForm } from "./McodeProviderForm";
import { useAgyAccountSupported } from "./AgyOAuthSection";
import { usesGeminiStyleForm } from "@/config/appConfig";
import { KimiProviderForm } from "./KimiProviderForm";
import { QoderProviderForm } from "./QoderProviderForm";
import { CopilotProviderForm } from "./CopilotProviderForm";
import {
  AgyGatewayFields,
  agyContextField,
  agyGatewayFromSettings,
  agyGatewayToSettings,
  agyRowsWithIssue,
  type AgyGatewayDraft,
  type AgyGatewayFieldsActions,
} from "./AgyGatewayFields";
import { WorkBuddyProviderForm } from "./WorkBuddyProviderForm";
import { CodebuddyProviderForm } from "./CodebuddyProviderForm";
import {
  OMO_OTHER_FIELDS_ID,
  OmoFormFields,
  type OmoFormFieldsActions,
} from "./OmoFormFields";
import { parseOmoOtherFieldsObject } from "@/types/omo";
import { ProviderAdvancedConfig } from "./ProviderAdvancedConfig";
import {
  useProviderCategory,
  useApiKeyState,
  useBaseUrlState,
  useModelState,
  useCodexConfigState,
  useApiKeyLink,
  useTemplateValues,
  useCommonConfigSnippet,
  useCodexCommonConfig,
  useSpeedTestEndpoints,
  useCodexTomlValidation,
  useGeminiConfigState,
  useGeminiCommonConfig,
  useOmoModelSource,
  useOpencodeFormState,
  useOmoDraftState,
  useOpenclawFormState,
  useHermesFormState,
  useZcodeFormState,
  useManagedAuth,
  useFormIssues,
  useModelIdIssues,
  useSoftSaveConfirm,
} from "./hooks";
import { codexTomlError } from "./hooks/useCodexTomlValidation";
import {
  NAME_FIELD,
  modelIssues,
  nameIssues,
  providerKeyIssues,
  routeOptionIssues,
  type FormIssue,
} from "./helpers/formIssues";
import {
  CLAUDE_DEFAULT_CONFIG,
  CODEX_DEFAULT_CONFIG,
  GEMINI_DEFAULT_CONFIG,
  OPENCODE_DEFAULT_CONFIG,
  OPENCLAW_DEFAULT_CONFIG,
  hasLegacyOpencodeDefinition,
  hasNativeOpencodeDefinition,
  isNativeOpencodeConfig,
} from "./helpers/opencodeFormUtils";
import { normalizeProviderKey } from "./helpers/providerKey";
import { HERMES_DEFAULT_CONFIG } from "./hooks/useHermesFormState";
import { ZCODE_DEFAULT_CONFIG } from "./hooks/useZcodeFormState";
import { resolveManagedAccountId } from "@/lib/authBinding";
import { isOfficialAccount } from "@/utils/providerCapabilities";
import { useOpenClawLiveProviderIds } from "@/hooks/useOpenClaw";
import { useHermesLiveProviderIds } from "@/hooks/useHermes";
import { useZcodeLiveProviderIds } from "@/hooks/useZcode";
import { useProvidersQuery } from "@/lib/query/queries";
import { useAppModeView } from "@/hooks/useAppMode";
import { toModeView, type ModeView } from "@/components/providers/presentation";
import {
  FieldError,
  OfficialAccountAddForm,
  OfficialAccountManagedInfo,
  ProviderKeyField,
  useClaudeOfficialAddBlockedByWsl,
  useOfficialAccountAddStep,
  type DirectModeFormatNotice,
} from "./shared";
import { GrokBuildProviderForm } from "./GrokBuildProviderForm";
import { ClaudeDesktopProviderForm } from "./ClaudeDesktopProviderForm";
import { PiProviderForm } from "./PiProviderForm";
import { normalizeEnabledCodexChatEffortParam } from "./helpers/codexChatReasoning";

type PresetEntry = {
  id: string;
  preset:
    | ProviderPreset
    | CodexProviderPreset
    | GeminiProviderPreset
    | OpenCodeProviderPreset
    | OpenClawProviderPreset
    | HermesProviderPreset
    | ZCodeProviderPreset;
};

// 跟随上游 cc-switch 1c82b8a3：把 TOML wire_api 字符串归一为 CodexApiFormat。
const codexApiFormatFromWireApi = (
  wireApi: string | undefined,
): CodexApiFormat | undefined => {
  switch (wireApi?.trim().toLowerCase()) {
    case "chat":
    case "chat_completions":
    case "chat-completions":
    case "openai_chat":
    case "openai-chat":
      return "openai_chat";
    case "responses":
    case "openai_responses":
    case "openai-responses":
      return "openai_responses";
    case "gemini_native":
    case "gemini-native":
    case "gemini":
    case "google_generative_ai":
    case "google-generative-ai":
      return "gemini_native";
    default:
      return undefined;
  }
};

export const normalizeCodexCatalogModelsForSave = (
  models: CodexCatalogModel[],
): CodexCatalogModel[] => {
  const seen = new Set<string>();
  const normalized: CodexCatalogModel[] = [];

  for (const item of models) {
    const model = item.model.trim();
    if (!model || seen.has(model)) continue;
    seen.add(model);

    const displayName = item.displayName?.trim();
    const rawContextWindow = String(item.contextWindow ?? "").replace(
      /[^\d]/g,
      "",
    );
    const contextWindow = rawContextWindow
      ? Number.parseInt(rawContextWindow, 10)
      : undefined;
    const inputModalities = item.inputModalities?.filter(
      (modality) => typeof modality === "string" && modality.trim(),
    );
    const baseInstructions = item.baseInstructions?.trim();
    const reasoningLevels = item.reasoningLevels
      ?.filter((level) => typeof level === "string" && level.trim())
      .map((level) => level.trim());
    const defaultReasoningLevel = item.defaultReasoningLevel?.trim();

    normalized.push({
      model,
      ...(displayName ? { displayName } : {}),
      ...(contextWindow && contextWindow > 0 ? { contextWindow } : {}),
      ...(typeof item.fast === "boolean" ? { fast: item.fast } : {}),
      ...(typeof item.lite === "boolean" ? { lite: item.lite } : {}),
      ...(item.toolMode ? { toolMode: item.toolMode } : {}),
      ...(typeof item.supportsParallelToolCalls === "boolean"
        ? { supportsParallelToolCalls: item.supportsParallelToolCalls }
        : {}),
      ...(inputModalities?.length ? { inputModalities } : {}),
      ...(baseInstructions ? { baseInstructions } : {}),
      ...(reasoningLevels?.length ? { reasoningLevels } : {}),
      ...(defaultReasoningLevel ? { defaultReasoningLevel } : {}),
    });
  }

  return normalized;
};

const normalizeCodexChatReasoningForSave = (
  value?: CodexChatReasoning,
): CodexChatReasoning | undefined => {
  const supportsEffort = value?.supportsEffort === true;
  const supportsThinking = value?.supportsThinking === true || supportsEffort;
  const hasExplicitConfig = value && Object.keys(value).length > 0;

  if (!supportsThinking && !supportsEffort) {
    return hasExplicitConfig
      ? {
          supportsThinking: false,
          supportsEffort: false,
          thinkingParam: "none",
          effortParam: "none",
          outputFormat: value?.outputFormat ?? "auto",
        }
      : undefined;
  }

  return {
    supportsThinking,
    supportsEffort,
    thinkingParam: supportsThinking
      ? (value?.thinkingParam ?? "thinking")
      : "none",
    effortParam: supportsEffort
      ? normalizeEnabledCodexChatEffortParam(value?.effortParam)
      : "none",
    effortValueMode: supportsEffort
      ? (value?.effortValueMode ?? "passthrough")
      : undefined,
    outputFormat: value?.outputFormat ?? "auto",
  };
};

/**
 * 表单里的聚合模型列表：行里配了就用它（空列表是用户清空了），没配是 `null`（跟着模型映射）。
 */
const initialClaudeStackRows = (
  models: ClaudeStackModel[] | undefined,
): ClaudeStackModelRow[] | null =>
  models ? models.map((model) => createClaudeStackModelRow(model)) : null;

/** 列表的第一个模型（默认模型）写进 `ANTHROPIC_MODEL` 的样子：1M 模型带标记。 */
const claudeStackDefaultModel = (
  rows: ClaudeStackModel[],
): string | undefined => {
  const first = normalizeClaudeStackModels(rows)[0];
  return first && setClaudeOneMMarker(first.model, first.oneM === true);
};

const KEBAB_KEY = /^[a-z0-9]+(-[a-z0-9]+)*$/;
// ZCode 的 providerId 允许字母、数字、连字符、冒号、下划线
const ZCODE_KEY = /^[a-zA-Z0-9:_-]+$/;
const isJson = (text: string) => {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
};

export interface ProviderFormProps {
  providerLiveBase?: Record<string, unknown>;
  appId: AppId;
  providerId?: string;
  submitLabel: string;
  onSubmit: (values: ProviderFormValues) => Promise<void> | void;
  onCancel: () => void;
  onUniversalPresetSelect?: (preset: UniversalProviderPreset) => void;
  onManageUniversalProviders?: () => void;
  /** 账号选择处的「添加或管理账号」：打开全屏授权中心并定位到这一组（上游 fe08e10a） */
  onManageAuthAccounts?: (target: AuthCenterTarget) => void;
  onSubmittingChange?: (isSubmitting: boolean) => void;
  /** Native account login supplies its own actions instead of the provider-save footer. */
  onAccountLoginChange?: (accountLogin: boolean) => void;
  initialData?: {
    name?: string;
    websiteUrl?: string;
    notes?: string;
    settingsConfig?: Record<string, unknown>;
    category?: ProviderCategory;
    meta?: ProviderMeta;
    icon?: string;
    iconColor?: string;
  };
  showButtons?: boolean;
  /**
   * 从供应商页哪一格（直连 / 路由 / 聚合）打开的。Claude Code、Codex 只在聚合那格打开时用
   * 聚合的简化表单；没给就按应用实际生效的模式（上游 fe831f0a）。
   */
  modeView?: ModeView;
  /** 表单是否用了聚合的简化布局（页头据此在应用名后标「聚合模式」） */
  onStackLayoutChange?: (stackLayout: boolean) => void;
}

function ProviderFormFull({
  providerLiveBase,
  appId,
  providerId,
  submitLabel,
  onSubmit,
  onCancel,
  onUniversalPresetSelect,
  onManageUniversalProviders,
  onManageAuthAccounts,
  onSubmittingChange,
  onAccountLoginChange,
  initialData,
  showButtons = true,
  modeView,
  onStackLayoutChange,
}: ProviderFormProps) {
  const { t } = useTranslation();
  const isEditMode = Boolean(initialData);
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(
    initialData ? null : "custom",
  );
  const [activePreset, setActivePreset] = useState<{
    id: string;
    category?: ProviderCategory;
    partnerPromotionKey?: string;
    suggestedDefaults?: OpenClawSuggestedDefaults;
  } | null>(null);
  const [isEndpointModalOpen, setIsEndpointModalOpen] = useState(false);
  const [isCodexEndpointModalOpen, setIsCodexEndpointModalOpen] =
    useState(false);

  const [draftCustomEndpoints, setDraftCustomEndpoints] = useState<string[]>(
    () => {
      if (initialData) return [];
      return [];
    },
  );
  const [endpointAutoSelect, setEndpointAutoSelect] = useState<boolean>(
    () => initialData?.meta?.endpointAutoSelect ?? true,
  );
  const supportsFullUrl = appId === "claude" || appId === "codex";
  // 应用实际在直连时，非原生上游格式发不出请求：正在直连用的这张卡一保存就坏，别的卡切不过去。
  // 按实际模式判断（上游 e615a6f4）。
  const appModeView = useAppModeView(appId);
  const directModeFormatNotice: DirectModeFormatNotice | undefined =
    appModeView?.mode === "direct"
      ? providerId && providerId === appModeView.directProviderId
        ? "inUse"
        : "switch"
      : undefined;
  const [localIsFullUrl, setLocalIsFullUrl] = useState<boolean>(() => {
    if (!supportsFullUrl) return false;
    return initialData?.meta?.isFullUrl ?? false;
  });

  const [testConfig, setTestConfig] = useState<ProviderTestConfig>(
    () => initialData?.meta?.testConfig ?? { enabled: false },
  );
  const [proxyUrl, setProxyUrl] = useState(() =>
    providerProxyUrl(initialData?.meta),
  );
  const [codexChatReasoning, setCodexChatReasoning] =
    useState<CodexChatReasoning>(
      () => initialData?.meta?.codexChatReasoning ?? {},
    );
  const [claudeReasoningEffort, setClaudeReasoningEffort] =
    useState<ClaudeReasoningEffortChoice>(() =>
      toClaudeReasoningEffortChoice(initialData?.meta?.claudeReasoningEffort),
    );
  const [promptCacheRouting, setPromptCacheRouting] =
    useState<PromptCacheRoutingMode>(
      () => initialData?.meta?.promptCacheRouting ?? "auto",
    );
  const [customUserAgent, setCustomUserAgent] = useState(
    () => initialData?.meta?.customUserAgent ?? "",
  );
  const [localProxyHeadersOverride, setLocalProxyHeadersOverride] = useState(
    () =>
      formatRequestOverrideObject(
        initialData?.meta?.localProxyRequestOverrides?.headers,
      ),
  );
  const [localProxyBodyOverride, setLocalProxyBodyOverride] = useState(() =>
    formatRequestOverrideObject(
      initialData?.meta?.localProxyRequestOverrides?.body,
    ),
  );
  const [upstreamStreamMode, setUpstreamStreamMode] =
    useState<UpstreamStreamModeChoice>(() =>
      toUpstreamStreamModeChoice(initialData?.meta?.upstreamStreamMode),
    );

  const { category } = useProviderCategory({
    appId,
    selectedPresetId,
    isEditMode,
    initialCategory: initialData?.category,
  });
  const [billingMultiplier, setBillingMultiplier] = useState(
    () => initialData?.meta?.billingMultiplier ?? "",
  );
  const [peakPricing, setPeakPricing] = useState(
    () => initialData?.meta?.peakPricing,
  );
  // 只有走本地路由的应用记得到按供应商的花费；官方卡的花费跟单价无关，不显示。
  const supportsBillingMultiplier =
    appHas(appId, "localProxy") && category !== "official";
  // 在聚合那格打开（没给就看应用实际是否在聚合模式）时，第三方卡用聚合的简化表单：
  // 连接 + 模型列表 + 高级；两种布局共用同一份表单状态（上游 fe831f0a）。
  const useStackLayout =
    (modeView ?? (appModeView ? toModeView(appModeView.mode) : undefined)) ===
      "stack" &&
    (appId === "claude" || appId === "codex") &&
    category !== "official";
  useEffect(() => {
    onStackLayoutChange?.(useStackLayout);
    return () => onStackLayoutChange?.(false);
  }, [useStackLayout, onStackLayoutChange]);
  const isOmoCategory = appId === "opencode" && category === "omo";
  const isOmoSlimCategory = appId === "opencode" && category === "omo-slim";
  const isAnyOmoCategory = isOmoCategory || isOmoSlimCategory;

  // 上面各个 state 的初始值已经按 initialData 算好；这里只在之后 initialData 换了时重新同步。
  // 挂载时再设一遍会因为新建的 {} / [] 让整张表单多渲染一轮（打开编辑页卡顿的一部分）。
  const stateSyncedFor = useRef({ appId, initialData, supportsFullUrl });
  useEffect(() => {
    const synced = stateSyncedFor.current;
    if (
      synced.appId === appId &&
      synced.initialData === initialData &&
      synced.supportsFullUrl === supportsFullUrl
    ) {
      return;
    }
    stateSyncedFor.current = { appId, initialData, supportsFullUrl };
    setSelectedPresetId(initialData ? null : "custom");
    setActivePreset(null);

    if (!initialData) {
      setDraftCustomEndpoints([]);
    }
    setEndpointAutoSelect(initialData?.meta?.endpointAutoSelect ?? true);
    setLocalIsFullUrl(
      supportsFullUrl ? (initialData?.meta?.isFullUrl ?? false) : false,
    );
    setTestConfig(initialData?.meta?.testConfig ?? { enabled: false });
    setCodexChatReasoning(initialData?.meta?.codexChatReasoning ?? {});
    setClaudeReasoningEffort(
      toClaudeReasoningEffortChoice(initialData?.meta?.claudeReasoningEffort),
    );
    setPromptCacheRouting(initialData?.meta?.promptCacheRouting ?? "auto");
    setCustomUserAgent(initialData?.meta?.customUserAgent ?? "");
    setBillingMultiplier(initialData?.meta?.billingMultiplier ?? "");
    setPeakPricing(initialData?.meta?.peakPricing);
    setProxyUrl(providerProxyUrl(initialData?.meta));
    setLocalProxyHeadersOverride(
      formatRequestOverrideObject(
        initialData?.meta?.localProxyRequestOverrides?.headers,
      ),
    );
    setLocalProxyBodyOverride(
      formatRequestOverrideObject(
        initialData?.meta?.localProxyRequestOverrides?.body,
      ),
    );
    setUpstreamStreamMode(
      toUpstreamStreamModeChoice(initialData?.meta?.upstreamStreamMode),
    );
    setClaudeStackRows(initialClaudeStackRows(initialData?.meta?.stackModels));
  }, [appId, initialData, supportsFullUrl]);

  const defaultValues: ProviderFormData = useMemo(
    () => ({
      name: initialData?.name ?? "",
      websiteUrl: initialData?.websiteUrl ?? "",
      notes: initialData?.notes ?? "",
      settingsConfig: initialData?.settingsConfig
        ? JSON.stringify(initialData.settingsConfig, null, 2)
        : appId === "codex"
          ? CODEX_DEFAULT_CONFIG
          : usesGeminiStyleForm(appId)
            ? JSON.stringify(
                overlayGeminiProviderFields(
                  providerLiveBase ?? {},
                  JSON.parse(GEMINI_DEFAULT_CONFIG),
                ),
                null,
                2,
              )
            : appId === "opencode"
              ? OPENCODE_DEFAULT_CONFIG
              : appId === "openclaw"
                ? OPENCLAW_DEFAULT_CONFIG
                : appId === "hermes"
                  ? HERMES_DEFAULT_CONFIG
                  : appId === "zcode"
                    ? ZCODE_DEFAULT_CONFIG
                    : JSON.stringify(
                        overlayClaudeProviderFields(
                          providerLiveBase ?? {},
                          withClaudeGatewayDefaults(
                            JSON.parse(CLAUDE_DEFAULT_CONFIG) as Record<
                              string,
                              unknown
                            >,
                            "custom",
                          ),
                        ),
                        null,
                        2,
                      ),
      icon: initialData?.icon ?? "",
      iconColor: initialData?.iconColor ?? "",
    }),
    [initialData, appId, providerLiveBase],
  );

  const form = useForm<ProviderFormData>({
    resolver: zodResolver(providerSchema),
    defaultValues,
    mode: "onSubmit",
  });
  const { isSubmitting } = form.formState;

  const handleSettingsConfigChange = useCallback(
    (config: string) => {
      if (form.getValues("settingsConfig") === config) {
        return;
      }
      form.setValue("settingsConfig", config);
    },
    [form],
  );

  // 事件处理要现读 settingsConfig，不能按渲染期的快照重建 JSON：JSON 编辑器经
  // form.setValue 写入，渲染期取的快照可能早于这些改动（上游 3817c2b2）。
  const getSettingsConfig = useCallback(
    () => form.getValues("settingsConfig"),
    [form],
  );

  const [localApiKeyField, setLocalApiKeyField] = useState<ClaudeApiKeyField>(
    () => {
      if (appId !== "claude") return "ANTHROPIC_AUTH_TOKEN";
      if (initialData?.meta?.apiKeyField) return initialData.meta.apiKeyField;
      // Infer from existing config env
      const env = (initialData?.settingsConfig as Record<string, unknown>)
        ?.env as Record<string, unknown> | undefined;
      if (env?.ANTHROPIC_API_KEY !== undefined) return "ANTHROPIC_API_KEY";
      return "ANTHROPIC_AUTH_TOKEN";
    },
  );

  useEffect(() => {
    onSubmittingChange?.(isSubmitting);
  }, [isSubmitting, onSubmittingChange]);

  const {
    apiKey,
    handleApiKeyChange,
    showApiKey: shouldShowApiKey,
  } = useApiKeyState({
    initialConfig: form.getValues("settingsConfig"),
    onConfigChange: handleSettingsConfigChange,
    getConfig: getSettingsConfig,
    selectedPresetId,
    category,
    appType: appId,
    apiKeyField: appId === "claude" ? localApiKeyField : undefined,
  });

  const { baseUrl, handleClaudeBaseUrlChange } = useBaseUrlState({
    appType: appId,
    category,
    settingsConfig: form.getValues("settingsConfig"),
    codexConfig: "",
    onSettingsConfigChange: handleSettingsConfigChange,
    onCodexConfigChange: () => {},
    getSettingsConfig,
  });

  const {
    claudeModel,
    defaultHaikuModel,
    defaultHaikuModelName,
    defaultSonnetModel,
    defaultSonnetModelName,
    defaultOpusModel,
    defaultOpusModelName,
    defaultFableModel,
    defaultFableModelName,
    subagentModel,
    handleModelChange,
  } = useModelState({
    settingsConfig: form.getValues("settingsConfig"),
    onConfigChange: handleSettingsConfigChange,
    getSettingsConfig,
  });

  // 聚合模式：Claude Code 的模型列表存在 meta.stackModels。`null` 表示没配列表，显示（后端也
  // 按它发布）模型映射里的模型，跟着映射变；动过列表才存（上游 ClaudeStackModelsField）。
  const [claudeStackRows, setClaudeStackRows] = useState<
    ClaudeStackModelRow[] | null
  >(() => initialClaudeStackRows(initialData?.meta?.stackModels));
  // 按行里实际写的映射算（和后端一样），不用 useModelState 回填过的值。
  const claudeSettingsConfig =
    appId === "claude" ? form.watch("settingsConfig") : "";
  const mappedClaudeStackRows = useMemo(() => {
    let env: Record<string, unknown> | undefined;
    try {
      const parsed = JSON.parse(claudeSettingsConfig || "{}") as {
        env?: unknown;
      };
      env =
        parsed.env && typeof parsed.env === "object"
          ? (parsed.env as Record<string, unknown>)
          : undefined;
    } catch {
      env = undefined;
    }
    return claudeStackModelsFromEnv(env).map((model) =>
      createClaudeStackModelRow(model),
    );
  }, [claudeSettingsConfig]);
  const shownClaudeStackRows = claudeStackRows ?? mappedClaudeStackRows;
  // 列表的第一个就是默认模型：它一变（删掉、改名），`ANTHROPIC_MODEL` 当场跟着变；没动第一个
  // 就不碰。删光了也不碰。
  const handleClaudeStackRowsChange = (rows: ClaudeStackModelRow[]) => {
    setClaudeStackRows(rows);
    const next = claudeStackDefaultModel(rows);
    if (next && next !== claudeStackDefaultModel(shownClaudeStackRows)) {
      handleModelChange("ANTHROPIC_MODEL", next);
    }
  };

  // 提交时的校验和身份判断要按 JSON 编辑器里的当前内容，不能用上一次渲染时 hook
  // 里的旧状态。
  const readSubmitTimeCredentials = useCallback(() => {
    const raw = getSettingsConfig() || "{}";
    let parsedBaseUrl: string | null = null;
    try {
      const parsed = JSON.parse(raw) as { env?: Record<string, unknown> };
      const candidate = parsed.env?.ANTHROPIC_BASE_URL;
      parsedBaseUrl = typeof candidate === "string" ? candidate.trim() : "";
    } catch {
      // JSON 校验会提示格式错误；改好之前辅助检查沿用 hook 状态
      parsedBaseUrl = null;
    }
    return {
      baseUrl: parsedBaseUrl ?? baseUrl,
      apiKey: parsedBaseUrl === null ? apiKey : getApiKeyFromConfig(raw, appId),
    };
  }, [apiKey, appId, baseUrl, getSettingsConfig]);

  const [localApiFormat, setLocalApiFormat] = useState<ClaudeApiFormat>(() => {
    if (appId !== "claude") return "anthropic";
    return initialData?.meta?.apiFormat ?? "anthropic";
  });

  const handleApiFormatChange = useCallback((format: ClaudeApiFormat) => {
    setLocalApiFormat(format);
  }, []);

  const handleApiKeyFieldChange = useCallback(
    (field: ClaudeApiKeyField) => {
      const prev = localApiKeyField;
      setLocalApiKeyField(field);

      // Swap the env key name in settingsConfig
      try {
        const raw = form.getValues("settingsConfig");
        const config = JSON.parse(raw || "{}");
        if (config?.env && prev in config.env) {
          const value = config.env[prev];
          delete config.env[prev];
          config.env[field] = value;
          const updated = JSON.stringify(config, null, 2);
          handleSettingsConfigChange(updated);
        }
      } catch {
        // ignore parse errors during editing
      }
    },
    [localApiKeyField, form, handleSettingsConfigChange],
  );

  // Copilot OAuth 认证状态（仅 Claude 应用需要）
  const { isAuthenticated: isCopilotAuthenticated } =
    useManagedAuth("github_copilot");

  const {
    isAuthenticated: isCodexOauthAuthenticated,
    accounts: codexOauthAccounts,
  } = useManagedAuth("codex_oauth");

  const {
    isAuthenticated: isXaiOauthAuthenticated,
    accounts: xaiOauthAccounts,
  } = useManagedAuth("xai_oauth");

  // 选中的 GitHub 账号 ID（多账号支持）
  const [selectedGitHubAccountId, setSelectedGitHubAccountId] = useState<
    string | null
  >(() => resolveManagedAccountId(initialData?.meta, "github_copilot"));

  const [selectedCodexAccountId, setSelectedCodexAccountId] = useState<
    string | null
  >(() => resolveManagedAccountId(initialData?.meta, "codex_oauth"));

  const [selectedXaiAccountId, setSelectedXaiAccountId] = useState<
    string | null
  >(() => resolveManagedAccountId(initialData?.meta, "xai_oauth"));
  // Claude 官方卡绑定的 Claude 官方账号；null = 跟随 Claude Code 登录（~/.claude）
  const [selectedClaudeAccountId] = useState<string | null>(() =>
    resolveManagedAccountId(initialData?.meta, "claude_official"),
  );
  // Antigravity 第三方卡的网关选项（行的 `gateway` 对象：协议、模型 ID、CA 证书）
  const [agyGateway, setAgyGateway] = useState<AgyGatewayDraft>(() =>
    agyGatewayFromSettings(initialData?.settingsConfig),
  );
  // Antigravity 官方卡绑定的授权中心账号；null = 跟着 agy 当前的登录
  const [selectedAgyAccountId, setSelectedAgyAccountId] = useState<
    string | null
  >(() => resolveManagedAccountId(initialData?.meta, "agy_oauth"));
  const agyAccountSupported = useAgyAccountSupported(appId === "agy");
  // 新增官方账号统一在授权中心登录；这台服务端登录不了的（Claude 配置目录在 WSL、没有可用的系统
  // 钥匙串）和 Codex 仍在表单里存一张跟随本机登录的卡
  const claudeBlockedByWsl = useClaudeOfficialAddBlockedByWsl(appId);
  const officialAddTarget: ManagedAuthProvider | null =
    isEditMode || category !== "official"
      ? null
      : appId === "claude" && claudeBlockedByWsl !== true
        ? "claude_official"
        : appId === "agy" && agyAccountSupported
          ? "agy_oauth"
          : null;
  const { showOfficialAccountAdd } = useOfficialAccountAddStep(
    officialAddTarget !== null,
    onAccountLoginChange,
  );

  const {
    codexAuth,
    codexConfig,
    codexApiKey,
    codexBaseUrl,
    codexModelName,
    codexCatalogModels,
    codexAutoReviewModel,
    setCodexAutoReviewModel,
    codexSubagentModel,
    codexSubagentReasoningEffort,
    codexAgentMaxThreads,
    codexMultiAgentV2Total,
    handleCodexSubagentModelChange,
    handleCodexSubagentReasoningEffortChange,
    handleCodexAgentMaxThreadsChange,
    codexAuthError,
    setCodexAuth,
    setCodexConfig,
    setCodexCatalogModels,
    handleCodexApiKeyChange,
    handleCodexBaseUrlChange,
    handleCodexModelNameChange,
    handleCodexConfigChange: originalHandleCodexConfigChange,
    resetCodexConfig,
  } = useCodexConfigState({ initialData });

  // Codex API 格式（跟随上游 cc-switch 1c82b8a3）：优先 meta.apiFormat，
  // 其次从 TOML config 里的 wire_api 推断，回退到 openai_responses。
  const [localCodexApiFormat, setLocalCodexApiFormat] =
    useState<CodexApiFormat>(() => {
      // 托管 Copilot 的协议在 codexCopilotApiFormat 里，旧卡残留的 apiFormat 不再作数
      if (initialData?.meta?.providerType === "github_copilot")
        return "openai_responses";
      if (initialData?.meta?.apiFormat === "openai_chat") return "openai_chat";
      if (initialData?.meta?.apiFormat === "gemini_native")
        return "gemini_native";
      if (initialData?.meta?.apiFormat === "openai_responses")
        return "openai_responses";
      return (
        codexApiFormatFromWireApi(
          extractCodexWireApi(
            typeof initialData?.settingsConfig?.config === "string"
              ? initialData.settingsConfig.config
              : "",
          ),
        ) ?? "openai_responses"
      );
    });
  // Codex → GitHub Copilot 的协议选择：缺省为自动（按模型能力选 Responses / Chat）
  // 原样保留新版本写下的值，用户改了协议才换掉。
  const [codexCopilotApiFormat, setCodexCopilotApiFormat] = useState<string>(
    () => initialData?.meta?.codexCopilotApiFormat ?? "auto",
  );
  const effectiveCodexCopilotApiFormat: CodexCopilotApiFormat =
    codexCopilotApiFormat === "openai_chat" ||
    codexCopilotApiFormat === "openai_responses"
      ? codexCopilotApiFormat
      : "auto";

  const {
    configError: codexConfigError,
    debouncedValidate,
    validateToml: validateCodexToml,
  } = useCodexTomlValidation();

  const handleCodexConfigChange = useCallback(
    (value: string) => {
      originalHandleCodexConfigChange(value);
      // 用户改 TOML 时如果手工写了 wire_api，把表单的 apiFormat 也同步过来
      const nextFormat = codexApiFormatFromWireApi(extractCodexWireApi(value));
      if (nextFormat) {
        setLocalCodexApiFormat(nextFormat);
      }
      debouncedValidate(value);
    },
    [originalHandleCodexConfigChange, debouncedValidate],
  );

  // 用户在 UI 上切 apiFormat：保留 TOML 的 wire_api 为 "responses"（兼容新版 Codex
  // 客户端的 Responses 协议），真实路由由 meta.apiFormat 与代理判定。
  const handleCodexApiFormatChange = useCallback(
    (format: CodexApiFormat) => {
      setLocalCodexApiFormat(format);
      setCodexConfig((prev) => {
        const updated = setCodexWireApi(prev, "responses");
        debouncedValidate(updated);
        return updated;
      });
    },
    [setCodexConfig, debouncedValidate],
  );

  // Copilot 的协议另存（codexCopilotApiFormat），不再借 apiFormat 存一个代表值；
  // Codex 对代理始终说 Responses。
  const handleCodexCopilotApiFormatChange = useCallback(
    (format: CodexCopilotApiFormat) => {
      setCodexCopilotApiFormat(format);
      setCodexConfig((prev) => {
        const updated = setCodexWireApi(prev, "responses");
        debouncedValidate(updated);
        return updated;
      });
    },
    [setCodexConfig, debouncedValidate],
  );

  useEffect(() => {
    if (appId === "codex" && !initialData && selectedPresetId === "custom") {
      const template = getCodexCustomTemplate();
      resetCodexConfig(
        template.auth,
        overlayCodexProviderConfig(providerLiveBase?.config, template.config),
      );
    }
  }, [
    appId,
    initialData,
    selectedPresetId,
    resetCodexConfig,
    providerLiveBase,
  ]);

  // useForm 已经用 defaultValues 初始化过；只在它之后变了时 reset，挂载时 reset 会多渲染一轮
  const formResetFor = useRef(defaultValues);
  useEffect(() => {
    if (formResetFor.current === defaultValues) return;
    formResetFor.current = defaultValues;
    form.reset(defaultValues);
  }, [defaultValues, form]);

  const presetEntries = useMemo(() => {
    // 先编号再过滤 hidden：id 里的序号是原数组下标，AddProviderDialog /
    // useProviderCategory 按它回查预设，先过滤会让隐藏项之后的预设全部错位
    if (appId === "codex") {
      return codexProviderPresets
        .map<PresetEntry>((preset, index) => ({
          id: `codex-${index}`,
          preset,
        }))
        .filter((entry) => !(entry.preset as CodexProviderPreset).hidden);
    } else if (usesGeminiStyleForm(appId)) {
      // Gemini CLI 只会发原生格式，Chat 格式的预设选了也用不了
      return geminiProviderPresets
        .map<PresetEntry>((preset, index) => ({
          id: `gemini-${index}`,
          preset,
        }))
        .filter(
          (entry) =>
            appId === "agy" ||
            !(entry.preset as GeminiProviderPreset).apiFormat,
        );
    } else if (appId === "opencode") {
      return opencodeProviderPresets.map<PresetEntry>((preset, index) => ({
        id: `opencode-${index}`,
        preset,
      }));
    } else if (appId === "openclaw") {
      return openclawProviderPresets.map<PresetEntry>((preset, index) => ({
        id: `openclaw-${index}`,
        preset,
      }));
    } else if (appId === "hermes") {
      return hermesProviderPresets.map<PresetEntry>((preset, index) => ({
        id: `hermes-${index}`,
        preset,
      }));
    } else if (appId === "zcode") {
      return zcodeProviderPresets.map<PresetEntry>((preset, index) => ({
        id: `zcode-${index}`,
        preset,
      }));
    }
    return providerPresets
      .map<PresetEntry>((preset, index) => ({
        id: `claude-${index}`,
        preset,
      }))
      .filter((entry) => !(entry.preset as ProviderPreset).hidden);
  }, [appId]);

  const presetProviderType = useMemo(() => {
    if (!selectedPresetId) return undefined;
    const preset = presetEntries.find(
      (entry) => entry.id === selectedPresetId,
    )?.preset;
    return preset && "providerType" in preset ? preset.providerType : undefined;
  }, [presetEntries, selectedPresetId]);

  const {
    templateValues,
    templateValueEntries,
    selectedPreset: templatePreset,
    handleTemplateValueChange,
    missingTemplateLabels,
  } = useTemplateValues({
    selectedPresetId: appId === "claude" ? selectedPresetId : null,
    presetEntries: appId === "claude" ? presetEntries : [],
    settingsConfig: form.getValues("settingsConfig"),
    getSettingsConfig,
    onConfigChange: handleSettingsConfigChange,
  });

  const {
    useCommonConfig,
    commonConfigSnippet,
    commonConfigError,
    handleCommonConfigToggle,
    handleCommonConfigSnippetChange,
    isExtracting: isClaudeExtracting,
    handleExtract: handleClaudeExtract,
  } = useCommonConfigSnippet({
    settingsConfig: form.getValues("settingsConfig"),
    onConfigChange: handleSettingsConfigChange,
    initialData: appId === "claude" ? initialData : undefined,
    initialEnabled:
      appId === "claude" ? initialData?.meta?.commonConfigEnabled : undefined,
    selectedPresetId: selectedPresetId ?? undefined,
    enabled: false,
  });

  const {
    useCommonConfig: useCodexCommonConfigFlag,
    commonConfigSnippet: codexCommonConfigSnippet,
    commonConfigError: codexCommonConfigError,
    handleCommonConfigToggle: handleCodexCommonConfigToggle,
    handleCommonConfigSnippetChange: handleCodexCommonConfigSnippetChange,
    isExtracting: isCodexExtracting,
    handleExtract: handleCodexExtract,
    clearCommonConfigError: clearCodexCommonConfigError,
  } = useCodexCommonConfig({
    enabled: false,
    codexConfig,
    onConfigChange: handleCodexConfigChange,
    initialData: appId === "codex" ? initialData : undefined,
    initialEnabled:
      appId === "codex" ? initialData?.meta?.commonConfigEnabled : undefined,
    selectedPresetId: selectedPresetId ?? undefined,
  });

  const geminiInitialData = useMemo(
    () =>
      usesGeminiStyleForm(appId)
        ? (initialData ??
          (providerLiveBase ? { settingsConfig: providerLiveBase } : undefined))
        : undefined,
    [appId, initialData, providerLiveBase],
  );

  const {
    geminiEnv,
    geminiConfig,
    geminiApiKey,
    geminiBaseUrl,
    geminiModel,
    envError,
    configError: geminiConfigError,
    handleGeminiApiKeyChange: originalHandleGeminiApiKeyChange,
    handleGeminiBaseUrlChange: originalHandleGeminiBaseUrlChange,
    handleGeminiModelChange: originalHandleGeminiModelChange,
    handleGeminiEnvChange,
    handleGeminiConfigChange,
    resetGeminiConfig,
    envStringToObj,
    envObjToString,
  } = useGeminiConfigState({
    initialData: geminiInitialData,
    // agy 只认 settings.json 里的 model.name（显示名），模型字段读写那里
    preferConfigModel: appId === "agy",
  });

  // Antigravity：表单现在的行（不含编辑器投影），用来重新投影底部的 config.json
  const agyDraftRow = useMemo(() => {
    if (appId !== "agy") return null;
    try {
      const row: Record<string, unknown> = {
        env: envStringToObj(geminiEnv),
        config: geminiConfig.trim() ? JSON.parse(geminiConfig) : {},
      };
      const gateway =
        category !== "official" ? agyGatewayToSettings(agyGateway) : undefined;
      if (gateway) row.gateway = gateway;
      return row;
    } catch {
      return null;
    }
  }, [appId, envStringToObj, geminiEnv, geminiConfig, category, agyGateway]);
  // 编辑时初始是编辑器视图投影好的行；新增时是对话框按空行投影的 live（providerLiveBase）
  const [agyLiveConfig, setAgyLiveConfig] = useAgyLiveConfig({
    enabled: appId === "agy",
    initialSettings: initialData?.settingsConfig ?? providerLiveBase,
    draftRow: agyDraftRow,
    category,
  });
  const agyLiveConfigError =
    agyLiveConfig.trim() && !parseAgyLiveConfig(agyLiveConfig)
      ? t("provider.form.agy.configJsonInvalid")
      : "";

  const updateGeminiEnvField = useCallback(
    (
      key: "GEMINI_API_KEY" | "GOOGLE_GEMINI_BASE_URL" | "GEMINI_MODEL",
      value: string,
    ) => {
      try {
        const config = JSON.parse(form.getValues("settingsConfig") || "{}") as {
          env?: Record<string, unknown>;
        };
        if (!config.env || typeof config.env !== "object") {
          config.env = {};
        }
        config.env[key] = value;
        handleSettingsConfigChange(JSON.stringify(config, null, 2));
      } catch {}
    },
    [form, handleSettingsConfigChange],
  );

  const handleGeminiApiKeyChange = useCallback(
    (key: string) => {
      originalHandleGeminiApiKeyChange(key);
      updateGeminiEnvField("GEMINI_API_KEY", key.trim());
    },
    [originalHandleGeminiApiKeyChange, updateGeminiEnvField],
  );

  const handleGeminiBaseUrlChange = useCallback(
    (url: string) => {
      originalHandleGeminiBaseUrlChange(url);
      updateGeminiEnvField("GOOGLE_GEMINI_BASE_URL", url.trim());
    },
    [originalHandleGeminiBaseUrlChange, updateGeminiEnvField],
  );

  const handleGeminiModelChange = useCallback(
    (model: string) => {
      originalHandleGeminiModelChange(model);
      updateGeminiEnvField("GEMINI_MODEL", model.trim());
    },
    [originalHandleGeminiModelChange, updateGeminiEnvField],
  );

  const {
    useCommonConfig: useGeminiCommonConfigFlag,
    commonConfigSnippet: geminiCommonConfigSnippet,
    commonConfigError: geminiCommonConfigError,
    handleCommonConfigToggle: handleGeminiCommonConfigToggle,
    handleCommonConfigSnippetChange: handleGeminiCommonConfigSnippetChange,
    isExtracting: isGeminiExtracting,
    handleExtract: handleGeminiExtract,
    clearCommonConfigError: clearGeminiCommonConfigError,
  } = useGeminiCommonConfig({
    enabled: false,
    envValue: geminiEnv,
    onEnvChange: handleGeminiEnvChange,
    envStringToObj,
    envObjToString,
    initialData: usesGeminiStyleForm(appId) ? initialData : undefined,
    initialEnabled: usesGeminiStyleForm(appId)
      ? initialData?.meta?.commonConfigEnabled
      : undefined,
    selectedPresetId: selectedPresetId ?? undefined,
  });

  // ── Extracted hooks: OpenCode / OMO / OpenClaw ─────────────────────

  const {
    omoModelOptions,
    omoModelVariantsMap,
    omoPresetMetaMap,
    existingOpencodeKeys,
  } = useOmoModelSource({ isOmoCategory: isAnyOmoCategory, providerId });

  const {
    data: opencodeLiveProviderIds = [],
    isLoading: isOpencodeLiveProviderIdsLoading,
    isSuccess: isOpencodeLiveProviderIdsSuccess,
  } = useQuery({
    queryKey: ["opencodeLiveProviderIds"],
    queryFn: () => providersApi.getOpenCodeLiveProviderIds(),
    enabled: appId === "opencode" && !isAnyOmoCategory,
  });

  const opencodeForm = useOpencodeFormState({
    initialData,
    appId,
    providerId,
    onSettingsConfigChange: handleSettingsConfigChange,
    getSettingsConfig,
  });
  const isNativeOpencode =
    appId === "opencode" &&
    !isAnyOmoCategory &&
    isNativeOpencodeConfig(
      form.watch("settingsConfig"),
      initialData?.meta?.opencodeConfigFormat,
    );
  const keepsOpencodeProviderId =
    isEditMode &&
    !!providerId &&
    opencodeForm.opencodeProviderKey === providerId;
  const canKeepExistingOpencodeOverride =
    keepsOpencodeProviderId &&
    isOpencodeLiveProviderIdsSuccess &&
    opencodeLiveProviderIds.includes(opencodeForm.opencodeProviderKey);
  // Unlike V1, no older version copied native rows without their definition
  // (copies now require one), so a stored native row keeping its ID may stay
  // package-less after removal from the live config.
  const canInheritOpencodeDefinition =
    canKeepExistingOpencodeOverride ||
    (keepsOpencodeProviderId &&
      initialData?.meta?.opencodeConfigFormat === "v2");

  const initialOmoSettings =
    appId === "opencode" &&
    (initialData?.category === "omo" || initialData?.category === "omo-slim")
      ? (initialData.settingsConfig as Record<string, unknown> | undefined)
      : undefined;

  const omoDraft = useOmoDraftState({
    initialOmoSettings,
    isEditMode,
    appId,
    category,
  });

  const openclawForm = useOpenclawFormState({
    initialData,
    appId,
    providerId,
    onSettingsConfigChange: handleSettingsConfigChange,
    getSettingsConfig,
  });
  const {
    data: openclawLiveProviderIds = [],
    isLoading: isOpenclawLiveProviderIdsLoading,
  } = useOpenClawLiveProviderIds(appId === "openclaw");

  const hermesForm = useHermesFormState({
    initialData,
    appId,
    providerId,
    onSettingsConfigChange: handleSettingsConfigChange,
    getSettingsConfig,
  });
  const {
    data: hermesLiveProviderIds = [],
    isLoading: isHermesLiveProviderIdsLoading,
  } = useHermesLiveProviderIds(appId === "hermes");

  // ZCode 表单状态：直接从本地 state 重建配置，不回读 settingsConfig，
  // 避免兄弟 hook 的过期读取问题。
  const zcodeForm = useZcodeFormState({
    initialData,
    appId,
    providerId,
    onSettingsConfigChange: handleSettingsConfigChange,
  });
  const {
    data: zcodeLiveProviderIds = [],
    isLoading: isZcodeLiveProviderIdsLoading,
  } = useZcodeLiveProviderIds(appId === "zcode");

  // JSON 编辑器是 settingsConfig 的另一个写入方：外部改动（粘贴/手改）时把
  // 结构化字段重新对齐，避免之后任一侧的保存覆盖掉另一侧的编辑。
  const settingsText = form.watch("settingsConfig");
  useEffect(() => {
    if (appId === "zcode" && settingsText) {
      zcodeForm.hydrateFromJson(settingsText);
    }
  }, [appId, settingsText, zcodeForm]);

  // ZCode 的查重要同时覆盖数据库已存的 id：从 live 移除过的供应商仍留在数据库里，
  // 只查 live 会漏掉它们，新增同 id 会静默覆盖整行。
  const { data: zcodeProvidersData } = useProvidersQuery("zcode", {
    enabled: appId === "zcode",
  });
  const existingZcodeKeys = useMemo(() => {
    if (appId !== "zcode" || !zcodeProvidersData?.providers) return [];
    return Object.keys(zcodeProvidersData.providers).filter(
      (key) => key !== providerId,
    );
  }, [appId, zcodeProvidersData?.providers, providerId]);

  const additiveExistingProviderKeys = useMemo(() => {
    if (appId === "opencode" && !isAnyOmoCategory) {
      return Array.from(
        new Set(
          [...existingOpencodeKeys, ...opencodeLiveProviderIds].filter(
            (key) => key !== providerId,
          ),
        ),
      );
    }

    if (appId === "openclaw") {
      return Array.from(
        new Set(
          [
            ...openclawForm.existingOpenclawKeys,
            ...openclawLiveProviderIds,
          ].filter((key) => key !== providerId),
        ),
      );
    }

    if (appId === "hermes") {
      return Array.from(
        new Set(
          [...hermesForm.existingHermesKeys, ...hermesLiveProviderIds].filter(
            (key) => key !== providerId,
          ),
        ),
      );
    }

    if (appId === "zcode") {
      // ZCode 的查重要覆盖数据库已存的 id：从 live 移除过的供应商仍留在数据库，
      // 只查 live 会漏掉它们，新增同 id 会静默覆盖整行。
      return Array.from(
        new Set(
          [...existingZcodeKeys, ...zcodeLiveProviderIds].filter(
            (key) => key !== providerId,
          ),
        ),
      );
    }

    return [];
  }, [
    appId,
    existingOpencodeKeys,
    hermesForm.existingHermesKeys,
    hermesLiveProviderIds,
    isAnyOmoCategory,
    openclawForm.existingOpenclawKeys,
    openclawLiveProviderIds,
    opencodeLiveProviderIds,
    providerId,
    existingZcodeKeys,
    zcodeLiveProviderIds,
  ]);

  const isProviderKeyLockStateLoading = useMemo(() => {
    if (!isEditMode) return false;
    if (appId === "opencode" && !isAnyOmoCategory) {
      return isOpencodeLiveProviderIdsLoading;
    }
    if (appId === "openclaw") {
      return isOpenclawLiveProviderIdsLoading;
    }
    if (appId === "hermes") {
      return isHermesLiveProviderIdsLoading;
    }
    if (appId === "zcode") {
      return isZcodeLiveProviderIdsLoading;
    }
    return false;
  }, [
    appId,
    isAnyOmoCategory,
    isEditMode,
    isHermesLiveProviderIdsLoading,
    isOpenclawLiveProviderIdsLoading,
    isOpencodeLiveProviderIdsLoading,
    isZcodeLiveProviderIdsLoading,
  ]);

  const isProviderKeyLocked = useMemo(() => {
    if (!isEditMode || !providerId) return false;
    if (appId === "opencode" && !isAnyOmoCategory) {
      return opencodeLiveProviderIds.includes(providerId);
    }
    if (appId === "openclaw") {
      return openclawLiveProviderIds.includes(providerId);
    }
    if (appId === "hermes") {
      return hermesLiveProviderIds.includes(providerId);
    }
    if (appId === "zcode") {
      // ZCode 卡片的 key 就是数据库行 id，保存时不会改名，编辑时一律锁定
      return true;
    }
    return false;
  }, [
    appId,
    hermesLiveProviderIds,
    isAnyOmoCategory,
    isEditMode,
    openclawLiveProviderIds,
    opencodeLiveProviderIds,
    providerId,
  ]);

  const [isCommonConfigModalOpen, setIsCommonConfigModalOpen] = useState(false);

  const shouldApplyLocalProxyRequestOverrides =
    (appId === "claude" || appId === "codex") && category !== "official";
  const isAgyGateway = appId === "agy" && category !== "official";

  // ---- 保存校验 ----
  // 只关心名称是不是空的：直接 watch 名称会让整张表单每敲一个字渲染一遍
  const isNameEmpty = useWatch({
    control: form.control,
    name: "name",
    compute: (name: string) => !name.trim(),
  });
  const claudeActions = useRef<ClaudeFormFieldsActions>(null);
  const codexActions = useRef<CodexFormFieldsActions>(null);
  const agyActions = useRef<AgyGatewayFieldsActions>(null);
  const omoActions = useRef<OmoFormFieldsActions>(null);

  /** 累加式应用的「供应商标识」；别的应用没有这一栏 */
  const providerKeyField =
    appId === "opencode" && !isAnyOmoCategory
      ? {
          id: "opencode-key",
          value: opencodeForm.opencodeProviderKey,
          onChange: opencodeForm.setOpencodeProviderKey,
          hint: t(
            isProviderKeyLocked
              ? "opencode.providerKeyLockedHint"
              : "opencode.providerKeyHint",
          ),
          pattern: KEBAB_KEY,
        }
      : appId === "openclaw"
        ? {
            id: "openclaw-key",
            value: openclawForm.openclawProviderKey,
            onChange: openclawForm.setOpenclawProviderKey,
            hint: t(
              isProviderKeyLocked
                ? "opencode.providerKeyLockedHint"
                : "opencode.providerKeyHint",
            ),
            pattern: KEBAB_KEY,
          }
        : appId === "hermes"
          ? {
              id: "hermes-key",
              value: hermesForm.hermesProviderKey,
              onChange: hermesForm.setHermesProviderKey,
              hint: isHermesBuiltinProviderId(hermesForm.hermesProviderKey) ? (
                <span
                  className="text-amber-600 dark:text-amber-400"
                  data-testid="hermes-key-builtin-warning"
                >
                  {t(
                    isProviderKeyLocked
                      ? "hermes.form.providerKeyBuiltinLocked"
                      : "hermes.form.providerKeyBuiltin",
                    { key: hermesForm.hermesProviderKey.trim() },
                  )}
                </span>
              ) : (
                t(
                  isProviderKeyLocked
                    ? "hermes.form.providerKeyLockedHint"
                    : "hermes.form.providerKeyHint",
                )
              ),
              pattern: KEBAB_KEY,
            }
          : appId === "zcode"
            ? {
                id: "zcode-key",
                value: zcodeForm.zcodeProviderKey,
                onChange: zcodeForm.setZcodeProviderKey,
                normalize: (v: string) => v.replace(/[^a-zA-Z0-9:_-]/g, ""),
                hint: t(
                  isProviderKeyLocked
                    ? "zcode.providerKeyLockedHint"
                    : "zcode.providerKeyHint",
                ),
                pattern: ZCODE_KEY,
                invalidMessage: t("zcode.providerKeyInvalid"),
              }
            : null;

  // Copilot 的转发不看请求覆盖，表单里没有这几栏；Codex 只按供应商类型认托管 Copilot
  const isCopilotCard =
    presetProviderType === "github_copilot" ||
    initialData?.meta?.providerType === "github_copilot" ||
    (appId === "claude" && baseUrl.includes("githubcopilot.com"));
  const showsRouteOptions = category !== "official" && !isCopilotCard;
  // Claude Code 的 Copilot 卡在完整表单里仍有费用倍率这一栏
  const showsCopilotMultiplier =
    appId === "claude" && isCopilotCard && !useStackLayout;
  const codexTomlBroken = useMemo(
    () => appId === "codex" && codexTomlError(codexConfig ?? "") !== "",
    [appId, codexConfig],
  );
  const showsSettingsEditor =
    !useStackLayout &&
    !isAnyOmoCategory &&
    appId !== "codex" &&
    !usesGeminiStyleForm(appId);
  const settingsBroken = showsSettingsEditor && !isJson(settingsText);

  /** 新标识要有完整定义；只有沿用原标识的已有覆盖项才能继承客户端自带的默认值 */
  const opencodeDefinitionIssues = (): FormIssue[] => {
    if (canInheritOpencodeDefinition || settingsBroken) return [];
    // 看将要保存的 JSON：粘贴进编辑器的声明可能还没同步到上面的字段。
    // V2 声明的包名在 `package`，不是 `npm`。
    const key = opencodeForm.opencodeProviderKey;
    if (
      isNativeOpencode
        ? hasNativeOpencodeDefinition(settingsText, key)
        : hasLegacyOpencodeDefinition(settingsText, key)
    )
      return [];
    if (isNativeOpencode)
      return [
        {
          field: "settingsConfig",
          message: t("opencode.nativeCustomProviderRequired"),
        },
      ];
    const missing: FormIssue[] = [
      ...(opencodeForm.opencodeNpm.trim()
        ? []
        : [
            {
              field: OPENCODE_FIELD_IDS.npm,
              message: t("opencode.customProviderRequired"),
            },
          ]),
      ...(Object.keys(opencodeForm.opencodeModels).length
        ? []
        : modelIssues(t, OPENCODE_FIELD_IDS.addModel, [])),
    ];
    return missing.length
      ? missing
      : [
          {
            field: "settingsConfig",
            message: t("opencode.customProviderRequired"),
          },
        ];
  };

  const omoOtherFieldsError = (): string => {
    const text = omoDraft.omoOtherFieldsStr;
    if (!isAnyOmoCategory || !text.trim()) return "";
    try {
      return parseOmoOtherFieldsObject(text)
        ? ""
        : t("omo.jsonMustBeObject", { field: t("omo.otherFields") });
    } catch {
      return t("omo.invalidJson");
    }
  };

  const listedModelIssues = (
    models: { id: string }[],
    fieldOf: (index: number) => string,
  ) =>
    models.length
      ? modelIssues(
          t,
          "",
          models.map(({ id }, index) => ({
            field: fieldOf(index),
            id: id ?? "",
          })),
        )
      : [];

  // agy 的 genai 不填地址就走 Google 自己的 API；OpenAI 协议没有默认地址
  const agyRequiresEndpoint =
    appId === "agy" &&
    category !== "official" &&
    agyGateway.wireProtocol === "openai";

  const appIssues = (): FormIssue[] => {
    const billingMultiplierIssues = (
      field: string,
      reveal?: () => void,
    ): FormIssue[] =>
      supportsBillingMultiplier && !isValidBillingMultiplier(billingMultiplier)
        ? [{ field, message: "", reveal }]
        : [];
    switch (appId) {
      case "claude":
      case "codex":
        return [
          ...(showsRouteOptions
            ? routeOptionIssues({
                billingMultiplierField: `${appId}-billing-multiplier`,
                billingMultiplier,
                headersOverride: localProxyHeadersOverride,
                bodyOverride: localProxyBodyOverride,
                reveal: () =>
                  (appId === "claude"
                    ? claudeActions
                    : codexActions
                  ).current?.expandAdvanced(),
              })
            : showsCopilotMultiplier
              ? billingMultiplierIssues("claude-billing-multiplier", () =>
                  claudeActions.current?.expandAdvanced(),
                )
              : []),
          ...(codexAuthError && !useStackLayout
            ? [{ field: "codexAuth", message: "" }]
            : []),
          ...(codexTomlBroken && !useStackLayout
            ? [{ field: "codexConfig", message: "" }]
            : []),
        ];
      case "gemini":
        return [
          ...billingMultiplierIssues("gemini-billing-multiplier"),
          ...(geminiConfigError
            ? [{ field: "geminiConfig", message: "" }]
            : []),
        ];
      case "agy": {
        // 空行保存时会去掉；同一个 ID 的选项只存得下一份，重复的要指出来，不能悄悄丢掉后一行
        const rows =
          category === "official"
            ? []
            : agyGateway.models.filter((row) => row.id.trim());
        return [
          ...listedModelIssues(rows, (index) => rows[index].rowId),
          // agy 收到不合要求的上下文 / 输出上限时每次对话都报错
          ...(category === "official" ? [] : agyRowsWithIssue(agyGateway)).map(
            (row) => ({
              field: agyContextField(row),
              message: "",
              reveal: () => agyActions.current?.expandModel(row.rowId),
            }),
          ),
          ...billingMultiplierIssues("agy-billing-multiplier", () =>
            agyActions.current?.expandAdvanced(),
          ),
          ...(agyLiveConfigError
            ? [{ field: "agyConfigJson", message: "" }]
            : []),
        ];
      }
      case "opencode": {
        if (!isAnyOmoCategory) return opencodeDefinitionIssues();
        const message = omoOtherFieldsError();
        return message
          ? [
              {
                field: OMO_OTHER_FIELDS_ID,
                message,
                live: true,
                reveal: () => omoActions.current?.expandOtherFields(),
              },
            ]
          : [];
      }
      // 模型可以一个都不写；写了的每行都要有 ID，Hermes 按 ID 存，重复的会互相盖掉
      case "openclaw":
        return listedModelIssues(
          openclawForm.openclawModels,
          openclawModelIdField,
        );
      case "hermes":
        return listedModelIssues(hermesForm.hermesModels, hermesModelIdField);
      default:
        return [];
    }
  };

  const { modelIdIssues, onModelIdIssue } = useModelIdIssues();
  const issues: FormIssue[] = [
    ...(providerKeyField
      ? providerKeyIssues(t, providerKeyField.id, {
          value: providerKeyField.value.trim(),
          // 已有的标识（包括从客户端文件导入的）不合现在的格式也照样能保存
          valid:
            (isEditMode && providerKeyField.value === providerId) ||
            providerKeyField.pattern.test(providerKeyField.value),
          duplicate:
            !isProviderKeyLocked &&
            additiveExistingProviderKeys.includes(providerKeyField.value),
          invalidMessage: providerKeyField.invalidMessage,
        })
      : []),
    ...nameIssues(t, isNameEmpty ? "" : "-"),
    ...(agyRequiresEndpoint && !geminiBaseUrl.trim()
      ? [
          {
            field: "baseUrl",
            message: t("providerForm.validation.urlRequired"),
          },
        ]
      : []),
    ...appIssues(),
    ...modelIdIssues,
    // 具体的语法错误由编辑器下面的 FormMessage 显示
    ...(settingsBroken ? [{ field: "settingsConfig", message: "" }] : []),
  ];
  const { errorFor, blockSave } = useFormIssues(issues, selectedPresetId ?? "");
  const { confirmSave, dialog: softConfirmDialog } = useSoftSaveConfirm();

  const blockInvalidSave = () => {
    // 编辑器的 TOML 校验有 500ms 防抖，保存时当场补一次，红字才和拦截一起出现
    if (appId === "codex") validateCodexToml(codexConfig ?? "");
    return blockSave();
  };

  const handleSubmit = async (values: ProviderFormData) => {
    // 客户端里有没有这个标识还不知道时，下面的检查会误报
    if (isProviderKeyLockStateLoading) {
      toast.error(t("providerForm.providerKeyStatusLoading"));
      return;
    }
    if (blockInvalidSave()) return;
    // 聚合的简化表单不显示 config.toml，没有地方标红
    if (codexTomlBroken) {
      toast.error(t("providerForm.configTomlError"));
      return;
    }

    // 非官方供应商必填校验：端点和 API Key
    // cloud_provider（如 Bedrock）通过模板变量处理认证，跳过通用校验
    // GitHub Copilot 使用 OAuth 认证，不需要 API Key
    // Codex 只按供应商类型认托管 Copilot：自建中转（地址里带 githubcopilot.com）保留自己的
    // Key 和端点
    const { baseUrl: submitBaseUrl, apiKey: submitApiKey } =
      readSubmitTimeCredentials();
    const isCopilotProvider =
      presetProviderType === "github_copilot" ||
      initialData?.meta?.providerType === "github_copilot" ||
      (appId !== "codex" && submitBaseUrl.includes("githubcopilot.com"));
    // 自动协议可能按请求选 Chat，Chat 专属选项照样保留
    const isCodexChatFormat = isCopilotProvider
      ? effectiveCodexCopilotApiFormat !== "openai_responses"
      : localCodexApiFormat === "openai_chat";
    const isCodexOauthProvider =
      presetProviderType === "codex_oauth" ||
      initialData?.meta?.providerType === "codex_oauth";
    const isCodexOfficialFollowLogin =
      appId === "codex" && category === "official";
    const usesCodexManagedAccount =
      isCodexOauthProvider ||
      (isCodexOfficialFollowLogin && selectedCodexAccountId !== null);
    const isXaiOauthProvider =
      presetProviderType === "xai_oauth" ||
      initialData?.meta?.providerType === "xai_oauth";
    // GitHub Copilot 必须先登录才能添加
    if (isCopilotProvider && !isCopilotAuthenticated) {
      toast.error(
        t("copilot.loginRequired", {
          defaultValue: "请先登录 GitHub Copilot",
        }),
      );
      return;
    }
    // Codex 官方卡的绑定固定不变：账号不在这台电脑上也能改名、备注
    const requiresCodexOauthLogin = isCodexOauthProvider && appId === "claude";
    if (requiresCodexOauthLogin && !isCodexOauthAuthenticated) {
      toast.error(
        t("codexOauth.loginRequired", {
          defaultValue: "请先登录 ChatGPT 账号",
        }),
      );
      return;
    }
    if (
      requiresCodexOauthLogin &&
      selectedCodexAccountId !== null &&
      !codexOauthAccounts.some(
        (account) =>
          account.id === selectedCodexAccountId && !account.reauth_required,
      )
    ) {
      toast.error(
        t("managedAuth.selectedAccountNeedsReauth", {
          defaultValue: "已绑定账号不存在或需要重新登录",
        }),
      );
      return;
    }
    if (isXaiOauthProvider && !isXaiOauthAuthenticated) {
      toast.error(
        t("xaiOauth.loginRequired", {
          defaultValue: "请先登录 xAI 账号",
        }),
      );
      return;
    }
    if (
      isXaiOauthProvider &&
      selectedXaiAccountId !== null &&
      !xaiOauthAccounts.some(
        (account) =>
          account.id === selectedXaiAccountId && !account.requires_reauth,
      )
    ) {
      toast.error(
        t("managedAuth.selectedAccountNeedsReauth", {
          defaultValue: "已绑定账号不存在或需要重新登录",
        }),
      );
      return;
    }

    // 存得下、但多半用不了的问题：问一句，由用户决定是否仍要保存
    const softIssues: string[] = missingTemplateLabels.map((label) =>
      t("providerForm.fillParameter", { label }),
    );
    const askIfMissing = (url: string | undefined, key: string | undefined) => {
      if (url !== undefined && !url.trim())
        softIssues.push(t("providerForm.validation.urlRequired"));
      if (key !== undefined && !key.trim())
        softIssues.push(t("providerForm.validation.apiKeyRequired"));
    };
    if (appId === "openclaw") {
      askIfMissing(openclawForm.openclawBaseUrl, undefined);
    } else if (appId === "hermes") {
      askIfMissing(hermesForm.hermesBaseUrl, undefined);
    } else if (appId === "zcode") {
      askIfMissing(
        zcodeForm.zcodeBaseUrl,
        zcodeForm.zcodeApiKeyRequired ? zcodeForm.zcodeApiKey : undefined,
      );
    } else if (category !== "official" && category !== "cloud_provider") {
      // cloud_provider（如 Bedrock）通过模板变量处理认证，不查地址和 Key
      if (appId === "claude") {
        if (!isCodexOauthProvider && !isXaiOauthProvider)
          askIfMissing(
            submitBaseUrl,
            isCopilotProvider ? undefined : submitApiKey,
          );
      } else if (appId === "codex") {
        // 托管账号预设（Copilot / xAI）：端点由 adapter 硬定向、token 由代理注入
        if (!isCopilotProvider && !isXaiOauthProvider)
          askIfMissing(codexBaseUrl, codexApiKey);
      } else if (usesGeminiStyleForm(appId)) {
        // agy 的 genai 不填地址走 Google 默认 API；OpenAI 协议缺地址已在上面拦下
        askIfMissing(appId === "agy" ? undefined : geminiBaseUrl, geminiApiKey);
      }
      // 聚合布局：一个模型都没有的供应商加进聚合后不会出现在模型选择器里。
      if (
        useStackLayout &&
        (appId === "claude"
          ? normalizeClaudeStackModels(shownClaudeStackRows).length === 0
          : normalizeCodexCatalogModelsForSave(codexCatalogModels).length ===
              0 && !extractCodexModelName(codexConfig ?? ""))
      ) {
        softIssues.push(t("providerForm.stackLayout.noModels"));
      }
    }
    if (!(await confirmSave(softIssues))) return;

    let settingsConfig: string;

    if (appId === "codex") {
      try {
        // 绑了账号的官方卡登录信息在授权中心，卡里不留旧的 OAuth 令牌
        const authJson =
          isCodexOfficialFollowLogin && selectedCodexAccountId !== null
            ? {}
            : JSON.parse(codexAuth.trim() || "{}");
        // 跟随上游 cc-switch 1c82b8a3：第三方 Codex provider 保存时把 TOML 的
        // wire_api 归一为 "responses"——原生 Responses 可直连；
        // 需要协议转换时，代理根据 meta.apiFormat 处理。
        let normalizedCodexConfig =
          category !== "official" && (codexConfig ?? "").trim()
            ? setCodexWireApi(codexConfig ?? "", "responses")
            : (codexConfig ?? "");
        const normalizedCatalogModels =
          category !== "official"
            ? normalizeCodexCatalogModelsForSave(codexCatalogModels)
            : [];
        if (
          normalizedCatalogModels.length > 0 &&
          !extractCodexModelName(normalizedCodexConfig)
        ) {
          normalizedCodexConfig = setCodexModelNameInConfig(
            normalizedCodexConfig,
            normalizedCatalogModels[0].model,
          );
        }
        const configObj = {
          auth: authJson,
          config: normalizedCodexConfig,
        } as {
          auth: unknown;
          config: string;
          modelCatalog?: {
            models: CodexCatalogModel[];
            autoReviewModel?: string;
          };
        };
        if (normalizedCatalogModels.length > 0) {
          configObj.modelCatalog = { models: normalizedCatalogModels };
          // 自动审批模型只能是映射里的（映射里删掉了就不再存，后端也只认目录里的）
          const autoReviewModel = codexAutoReviewModel.trim();
          if (
            autoReviewModel &&
            normalizedCatalogModels.some(
              (model) => model.model === autoReviewModel,
            )
          ) {
            configObj.modelCatalog.autoReviewModel = autoReviewModel;
          }
        }
        settingsConfig = JSON.stringify(configObj);
      } catch (err) {
        settingsConfig = values.settingsConfig.trim();
      }
    } else if (usesGeminiStyleForm(appId)) {
      try {
        const envObj = envStringToObj(geminiEnv);
        const configObj = geminiConfig.trim() ? JSON.parse(geminiConfig) : {};
        const combined: Record<string, unknown> = {
          env: envObj,
          config: configObj,
        };
        // 官方卡没有网关：网关和 Google 登录互斥，不给它留选项
        const gateway = isAgyGateway
          ? agyGatewayToSettings(agyGateway)
          : undefined;
        if (gateway) combined.gateway = gateway;
        // 编辑器显示的 config.json：后端拆出用户改过的全局设置，存行前去掉
        const liveConfig =
          appId === "agy" ? parseAgyLiveConfig(agyLiveConfig) : null;
        if (liveConfig) combined[AGY_LIVE_CONFIG_KEY] = liveConfig;
        settingsConfig = JSON.stringify(combined);
      } catch (err) {
        settingsConfig = values.settingsConfig.trim();
      }
    } else if (
      appId === "opencode" &&
      (category === "omo" || category === "omo-slim")
    ) {
      const omoConfig: Record<string, unknown> = {};
      if (Object.keys(omoDraft.omoAgents).length > 0) {
        omoConfig.agents = omoDraft.omoAgents;
      }
      if (
        category === "omo" &&
        Object.keys(omoDraft.omoCategories).length > 0
      ) {
        omoConfig.categories = omoDraft.omoCategories;
      }
      // 格式在保存前已经校验过
      const otherFields = omoDraft.omoOtherFieldsStr.trim()
        ? parseOmoOtherFieldsObject(omoDraft.omoOtherFieldsStr)
        : undefined;
      if (otherFields) omoConfig.otherFields = otherFields;
      settingsConfig = JSON.stringify(omoConfig);
    } else {
      settingsConfig = values.settingsConfig.trim();
    }

    const payload: ProviderFormValues = {
      ...values,
      name: values.name.trim(),
      websiteUrl: values.websiteUrl?.trim() ?? "",
      settingsConfig,
    };

    if (appId === "opencode") {
      if (isAnyOmoCategory) {
        if (!isEditMode) {
          const prefix = category === "omo" ? "omo" : "omo-slim";
          payload.providerKey = `${prefix}-${crypto.randomUUID().slice(0, 8)}`;
        }
      } else {
        payload.providerKey = opencodeForm.opencodeProviderKey;
      }
    } else if (appId === "openclaw") {
      payload.providerKey = openclawForm.openclawProviderKey;
    } else if (appId === "hermes") {
      payload.providerKey = hermesForm.hermesProviderKey;
    } else if (appId === "zcode") {
      payload.providerKey = zcodeForm.zcodeProviderKey;
    }

    if (isAnyOmoCategory && !payload.presetCategory) {
      payload.presetCategory = category;
    }

    if (activePreset) {
      payload.presetId = activePreset.id;
      if (activePreset.category) {
        payload.presetCategory = activePreset.category;
      }
      // OpenClaw: 传递预设的 suggestedDefaults 到提交数据
      if (activePreset.suggestedDefaults) {
        payload.suggestedDefaults =
          appId === "openclaw" && payload.providerKey
            ? rebaseOpenClawSuggestedDefaults(
                activePreset.suggestedDefaults,
                payload.providerKey,
                savedOpenClawModelIds(payload.settingsConfig),
              )
            : activePreset.suggestedDefaults;
      }
    }

    if (!isEditMode && draftCustomEndpoints.length > 0) {
      const customEndpointsToSave: Record<
        string,
        import("@/types").CustomEndpoint
      > = draftCustomEndpoints.reduce(
        (acc, url) => {
          const now = Date.now();
          acc[url] = { url, addedAt: now, lastUsed: undefined };
          return acc;
        },
        {} as Record<string, import("@/types").CustomEndpoint>,
      );

      const hadEndpoints =
        initialData?.meta?.custom_endpoints &&
        Object.keys(initialData.meta.custom_endpoints).length > 0;
      const needsClearEndpoints =
        hadEndpoints && draftCustomEndpoints.length === 0;

      let mergedMeta = needsClearEndpoints
        ? mergeProviderMeta(initialData?.meta, {})
        : mergeProviderMeta(initialData?.meta, customEndpointsToSave);

      if (mergedMeta !== undefined) {
        payload.meta = mergedMeta;
      }
    }

    const baseMeta: ProviderMeta | undefined =
      payload.meta ?? (initialData?.meta ? { ...initialData.meta } : undefined);

    // 确定 providerType（新建时从预设获取，编辑时从现有数据获取）
    const providerType = presetProviderType || initialData?.meta?.providerType;

    // 供应商级代理：官方账号、OMO 配置、OpenCode 内置供应商没有自己的端点，不存
    const savesProviderProxy =
      category !== "official" && !isAnyOmoCategory && !isNativeOpencode;
    payload.meta = {
      ...(baseMeta ?? {}),
      opencodeConfigFormat: isNativeOpencode ? "v2" : undefined,
      // 动过列表才存；清空了存空列表（什么都不发布），和没配（跟着映射）区分开。
      stackModels:
        appId === "claude" && category !== "official" && claudeStackRows
          ? normalizeClaudeStackModels(claudeStackRows)
          : undefined,
      partnerPromotionKey: activePreset
        ? activePreset.partnerPromotionKey
        : baseMeta?.partnerPromotionKey,
      commonConfigEnabled:
        appId === "claude"
          ? true
          : appId === "codex"
            ? useCodexCommonConfigFlag
            : usesGeminiStyleForm(appId)
              ? true
              : undefined,
      endpointAutoSelect,
      // 保存 providerType（用于识别 Copilot 等特殊供应商）
      providerType,
      authBinding: isCopilotProvider
        ? {
            source: "managed_account",
            authProvider: "github_copilot",
            accountId: selectedGitHubAccountId ?? undefined,
          }
        : usesCodexManagedAccount
          ? {
              source: "managed_account",
              authProvider: "codex_oauth",
              accountId: selectedCodexAccountId ?? undefined,
            }
          : isXaiOauthProvider
            ? {
                source: "managed_account",
                authProvider: "xai_oauth",
                accountId: selectedXaiAccountId ?? undefined,
              }
            : appId === "agy" && category === "official" && selectedAgyAccountId
              ? {
                  source: "managed_account",
                  authProvider: "agy_oauth",
                  accountId: selectedAgyAccountId,
                }
              : appId === "claude" &&
                  category === "official" &&
                  selectedClaudeAccountId
                ? {
                    source: "managed_account",
                    authProvider: "claude_official",
                    accountId: selectedClaudeAccountId,
                  }
                : undefined,
      // GitHub Copilot 多账号：保存关联的账号 ID
      githubAccountId:
        isCopilotProvider && selectedGitHubAccountId
          ? selectedGitHubAccountId
          : undefined,
      codexChatReasoning:
        appId === "codex" && category !== "official" && isCodexChatFormat
          ? normalizeCodexChatReasoningForSave(codexChatReasoning)
          : undefined,
      promptCacheRouting:
        appId === "codex" &&
        category !== "official" &&
        isCodexChatFormat &&
        promptCacheRouting !== "auto"
          ? promptCacheRouting
          : undefined,
      claudeReasoningEffort:
        appId === "claude" &&
        category !== "official" &&
        (localApiFormat === "openai_chat" ||
          localApiFormat === "openai_responses") &&
        claudeReasoningEffort !== "auto"
          ? claudeReasoningEffort
          : undefined,
      customUserAgent:
        (appId === "claude" || appId === "codex") && category !== "official"
          ? customUserAgent.trim() || undefined
          : undefined,
      // 不显示倍率的表单（官方卡、无本地路由的应用）原样保留卡上已有的值；
      // 显示不出来又存着坏值的（部分 Copilot 布局），保存时顺手清掉
      billingMultiplier: supportsBillingMultiplier
        ? (isValidBillingMultiplier(billingMultiplier) &&
            billingMultiplier.trim()) ||
          undefined
        : baseMeta?.billingMultiplier,
      peakPricing: supportsBillingMultiplier
        ? peakPricing
        : baseMeta?.peakPricing,
      proxyUrl: savesProviderProxy ? proxyUrl.trim() || undefined : undefined,
      localProxyRequestOverrides: shouldApplyLocalProxyRequestOverrides
        ? buildLocalProxyRequestOverrides(
            localProxyHeadersOverride,
            localProxyBodyOverride,
          ).overrides
        : undefined,
      upstreamStreamMode:
        shouldApplyLocalProxyRequestOverrides || isAgyGateway
          ? upstreamStreamModeMeta(upstreamStreamMode)
          : undefined,
      testConfig: testConfig.enabled ? testConfig : undefined,
      proxyConfig: undefined,
      apiFormat:
        appId === "claude" && category !== "official"
          ? isXaiOauthProvider
            ? "openai_responses"
            : localApiFormat
          : // 托管 Copilot 不存 apiFormat（旧卡上的代表值随保存去掉）
            appId === "codex" && category !== "official" && !isCopilotProvider
            ? isXaiOauthProvider
              ? "openai_responses"
              : localCodexApiFormat
            : undefined,
      codexCopilotApiFormat:
        appId === "codex" &&
        isCopilotProvider &&
        codexCopilotApiFormat !== "auto"
          ? codexCopilotApiFormat
          : undefined,
      apiKeyField:
        appId === "claude" &&
        category !== "official" &&
        localApiKeyField !== "ANTHROPIC_AUTH_TOKEN"
          ? localApiKeyField
          : undefined,
      isFullUrl:
        supportsFullUrl &&
        category !== "official" &&
        !isCopilotProvider &&
        !isXaiOauthProvider &&
        localIsFullUrl
          ? true
          : undefined,
    };

    await onSubmit(payload);
  };

  const shouldShowSpeedTest =
    category !== "official" && category !== "cloud_provider";

  const {
    shouldShowApiKeyLink: shouldShowClaudeApiKeyLink,
    websiteUrl: claudeWebsiteUrl,
  } = useApiKeyLink({
    appId: "claude",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: baseUrl,
  });

  const {
    shouldShowApiKeyLink: shouldShowCodexApiKeyLink,
    websiteUrl: codexWebsiteUrl,
  } = useApiKeyLink({
    appId: "codex",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: codexBaseUrl,
  });

  const {
    shouldShowApiKeyLink: shouldShowGeminiApiKeyLink,
    websiteUrl: geminiWebsiteUrl,
  } = useApiKeyLink({
    appId: "gemini",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: geminiBaseUrl,
  });

  const {
    shouldShowApiKeyLink: shouldShowOpencodeApiKeyLink,
    websiteUrl: opencodeWebsiteUrl,
  } = useApiKeyLink({
    appId: "opencode",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: opencodeForm.opencodeBaseUrl,
  });

  // 使用 API Key 链接 hook (OpenClaw)
  const {
    shouldShowApiKeyLink: shouldShowOpenclawApiKeyLink,
    websiteUrl: openclawWebsiteUrl,
  } = useApiKeyLink({
    appId: "openclaw",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: openclawForm.openclawBaseUrl,
  });

  const {
    shouldShowApiKeyLink: shouldShowHermesApiKeyLink,
    websiteUrl: hermesWebsiteUrl,
  } = useApiKeyLink({
    appId: "hermes",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: hermesForm.hermesBaseUrl,
  });

  // 使用 API Key 链接 hook (ZCode)
  const {
    shouldShowApiKeyLink: shouldShowZcodeApiKeyLink,
    websiteUrl: zcodeWebsiteUrl,
  } = useApiKeyLink({
    appId: "zcode",
    category,
    selectedPresetId,
    presetEntries,
    formWebsiteUrl: form.watch("websiteUrl") || "",
    formBaseUrl: zcodeForm.zcodeBaseUrl,
  });

  // 使用端点测速候选 hook
  const speedTestEndpoints = useSpeedTestEndpoints({
    appId,
    selectedPresetId,
    presetEntries,
    baseUrl,
    codexBaseUrl,
    initialData,
  });

  const handlePresetChange = (value: string) => {
    setSelectedPresetId(value);
    // 聚合模型是这家自己的：换预设后回到跟着新预设的模型映射。
    setClaudeStackRows(null);
    if (value === "custom") {
      setActivePreset(null);
      form.reset(defaultValues);

      if (appId === "codex") {
        const template = getCodexCustomTemplate();
        resetCodexConfig(
          template.auth,
          overlayCodexProviderConfig(providerLiveBase?.config, template.config),
        );
        setCodexChatReasoning({});
        setPromptCacheRouting("auto");
        setLocalCodexApiFormat(
          codexApiFormatFromWireApi(extractCodexWireApi(template.config)) ??
            "openai_responses",
        );
      }
      if (usesGeminiStyleForm(appId)) {
        const base = overlayGeminiProviderFields(providerLiveBase ?? {}, {});
        resetGeminiConfig(base.env, base.config);
        setAgyGateway(agyGatewayFromSettings(undefined));
      }
      if (appId === "opencode") {
        opencodeForm.resetOpencodeState();
        omoDraft.resetOmoDraftState();
      }
      // OpenClaw 自定义模式：重置为空配置
      if (appId === "openclaw") {
        openclawForm.resetOpenclawState();
      }
      if (appId === "hermes") {
        hermesForm.resetHermesState();
      }
      if (appId === "zcode") {
        zcodeForm.resetZcodeState();
      }
      return;
    }

    const entry = presetEntries.find((item) => item.id === value);
    if (!entry) {
      return;
    }

    setActivePreset({
      id: value,
      category: entry.preset.category,
      partnerPromotionKey: entry.preset.partnerPromotionKey,
    });

    if (appId === "codex") {
      const preset = entry.preset as CodexProviderPreset;
      const auth = preset.auth ?? {};
      const config = overlayCodexProviderConfig(
        providerLiveBase?.config,
        preset.config ?? "",
      );

      resetCodexConfig(auth, config, preset.modelCatalog ?? []);
      setCodexChatReasoning(preset.codexChatReasoning ?? {});
      setPromptCacheRouting(preset.promptCacheRouting ?? "auto");
      setCodexCopilotApiFormat("auto");
      setLocalCodexApiFormat(
        preset.apiFormat ??
          codexApiFormatFromWireApi(extractCodexWireApi(config)) ??
          "openai_responses",
      );

      form.reset({
        name: preset.nameKey ? t(preset.nameKey) : preset.name,
        websiteUrl: preset.websiteUrl ?? "",
        settingsConfig: JSON.stringify(
          preset.modelCatalog?.length
            ? { auth, config, modelCatalog: { models: preset.modelCatalog } }
            : { auth, config },
          null,
          2,
        ),
        icon: preset.icon ?? "",
        iconColor: preset.iconColor ?? "",
      });
      return;
    }

    if (usesGeminiStyleForm(appId)) {
      const preset = entry.preset as GeminiProviderPreset;
      const merged = overlayGeminiProviderFields(
        providerLiveBase ?? {},
        preset.settingsConfig,
      );
      resetGeminiConfig(merged.env, merged.config);
      setAgyGateway(agyGatewayFromSettings(agyPresetSettings(preset)));

      form.reset({
        name: preset.nameKey ? t(preset.nameKey) : preset.name,
        websiteUrl: preset.websiteUrl ?? "",
        settingsConfig: JSON.stringify(merged, null, 2),
        icon: preset.icon ?? "",
        iconColor: preset.iconColor ?? "",
      });
      return;
    }

    if (appId === "opencode") {
      const preset = entry.preset as OpenCodeProviderPreset;
      const config = preset.settingsConfig;

      if (preset.category === "omo" || preset.category === "omo-slim") {
        omoDraft.resetOmoDraftState();
        form.reset({
          name: preset.category === "omo" ? "OMO" : "OMO Slim",
          websiteUrl: preset.websiteUrl ?? "",
          settingsConfig: JSON.stringify({}, null, 2),
          icon: preset.icon ?? "",
          iconColor: preset.iconColor ?? "",
        });
        return;
      }

      opencodeForm.resetOpencodeState(config);

      form.reset({
        name: preset.nameKey ? t(preset.nameKey) : preset.name,
        websiteUrl: preset.websiteUrl ?? "",
        settingsConfig: JSON.stringify(config, null, 2),
        icon: preset.icon ?? "",
        iconColor: preset.iconColor ?? "",
      });
      return;
    }

    // OpenClaw preset handling
    if (appId === "openclaw") {
      const preset = entry.preset as OpenClawProviderPreset;
      const config = preset.settingsConfig;

      // Update activePreset with suggestedDefaults for OpenClaw
      setActivePreset({
        id: value,
        category: preset.category,
        partnerPromotionKey: preset.partnerPromotionKey,
        suggestedDefaults: preset.suggestedDefaults,
      });

      openclawForm.resetOpenclawState(config);

      // Update form fields
      form.reset({
        name: preset.nameKey ? t(preset.nameKey) : preset.name,
        websiteUrl: preset.websiteUrl ?? "",
        settingsConfig: JSON.stringify(config, null, 2),
        icon: preset.icon ?? "",
        iconColor: preset.iconColor ?? "",
      });
      return;
    }

    if (appId === "hermes") {
      const preset = entry.preset as HermesProviderPreset;
      const config = preset.settingsConfig;

      hermesForm.resetHermesState(config, preset.providerKey);
      form.reset({
        name: preset.nameKey ? t(preset.nameKey) : preset.name,
        websiteUrl: preset.websiteUrl ?? "",
        settingsConfig: JSON.stringify(config, null, 2),
        icon: preset.icon ?? "",
        iconColor: preset.iconColor ?? "",
      });
      return;
    }

    // ZCode preset handling
    if (appId === "zcode") {
      const preset = entry.preset as ZCodeProviderPreset;
      const config = preset.settingsConfig;

      zcodeForm.resetZcodeState(config);

      form.reset({
        name: preset.nameKey ? t(preset.nameKey) : preset.name,
        websiteUrl: preset.websiteUrl ?? "",
        settingsConfig: JSON.stringify(config, null, 2),
        icon: preset.icon ?? "",
        iconColor: preset.iconColor ?? "",
      });
      return;
    }

    const preset = entry.preset as ProviderPreset;
    const config = overlayClaudeProviderFields(
      providerLiveBase ?? {},
      withClaudeGatewayDefaults(
        applyTemplateValues(
          preset.settingsConfig,
          preset.templateValues,
        ) as Record<string, unknown>,
        preset.category,
      ),
    );

    if (preset.apiFormat) {
      setLocalApiFormat(preset.apiFormat);
    } else {
      setLocalApiFormat("anthropic");
    }
    setClaudeReasoningEffort("auto");

    setLocalApiKeyField(preset.apiKeyField ?? "ANTHROPIC_AUTH_TOKEN");
    setLocalIsFullUrl(false);

    form.reset({
      name: preset.nameKey ? t(preset.nameKey) : preset.name,
      websiteUrl: preset.websiteUrl ?? "",
      settingsConfig: JSON.stringify(config, null, 2),
      icon: preset.icon ?? "",
      iconColor: preset.iconColor ?? "",
    });
  };

  const settingsConfigErrorField = (
    <FormField
      control={form.control}
      name="settingsConfig"
      render={() => (
        <FormItem className="space-y-0">
          <FormMessage />
        </FormItem>
      )}
    />
  );

  const presetSelector = !initialData && (
    <ProviderPresetSelector
      selectedPresetId={selectedPresetId}
      presetEntries={presetEntries}
      onPresetChange={handlePresetChange}
      onUniversalPresetSelect={onUniversalPresetSelect}
      onManageUniversalProviders={onManageUniversalProviders}
      // 能不能登录还没读到时先进表单：读到后表单里仍有前往授权中心的入口
      officialAuthBlocked={
        appId === "agy" ? !agyAccountSupported : claudeBlockedByWsl !== false
      }
    />
  );

  if (officialAddTarget) {
    return (
      <OfficialAccountAddForm
        form={form}
        presetSelector={presetSelector}
        showPanel={showOfficialAccountAdd}
        authProvider={officialAddTarget}
        onManageAuthAccounts={onManageAuthAccounts}
      />
    );
  }

  return (
    <>
      <Form {...form}>
        <form
          id="provider-form"
          // 网址格式不对时 zod 先拦下，其余没填的也要一起标出来
          onSubmit={form.handleSubmit(handleSubmit, () => {
            blockInvalidSave();
          })}
          className="space-y-6 glass rounded-xl p-6 border border-white/10"
        >
          {presetSelector}

          <BasicFormFields
            form={form}
            nameError={errorFor(NAME_FIELD)}
            beforeNameSlot={
              providerKeyField ? (
                <ProviderKeyField
                  id={providerKeyField.id}
                  value={providerKeyField.value}
                  onChange={providerKeyField.onChange}
                  normalize={providerKeyField.normalize ?? normalizeProviderKey}
                  locked={isProviderKeyLocked || isProviderKeyLockStateLoading}
                  hint={providerKeyField.hint}
                  error={errorFor(providerKeyField.id)}
                />
              ) : undefined
            }
          />

          {appId === "claude" && (
            <ClaudeFormFields
              actionsRef={claudeActions}
              variant={useStackLayout ? "stack" : "classic"}
              directModeFormatNotice={directModeFormatNotice}
              stackModelRows={shownClaudeStackRows}
              onStackModelRowsChange={handleClaudeStackRowsChange}
              providerId={providerId}
              shouldShowApiKey={
                (category !== "cloud_provider" ||
                  hasApiKeyField(form.getValues("settingsConfig"), "claude")) &&
                shouldShowApiKey(form.getValues("settingsConfig"), isEditMode)
              }
              apiKey={apiKey}
              onApiKeyChange={handleApiKeyChange}
              category={category}
              shouldShowApiKeyLink={shouldShowClaudeApiKeyLink}
              websiteUrl={claudeWebsiteUrl}
              isCopilotPreset={
                presetProviderType === "github_copilot" ||
                initialData?.meta?.providerType === "github_copilot" ||
                baseUrl.includes("githubcopilot.com")
              }
              isCodexOauthPreset={
                presetProviderType === "codex_oauth" ||
                initialData?.meta?.providerType === "codex_oauth"
              }
              isXaiOauthPreset={
                presetProviderType === "xai_oauth" ||
                initialData?.meta?.providerType === "xai_oauth"
              }
              usesOAuth={
                templatePreset?.requiresOAuth === true ||
                presetProviderType === "github_copilot" ||
                presetProviderType === "codex_oauth" ||
                presetProviderType === "xai_oauth" ||
                initialData?.meta?.providerType === "github_copilot" ||
                initialData?.meta?.providerType === "codex_oauth" ||
                initialData?.meta?.providerType === "xai_oauth" ||
                baseUrl.includes("githubcopilot.com")
              }
              isCopilotAuthenticated={isCopilotAuthenticated}
              isCodexOauthAuthenticated={isCodexOauthAuthenticated}
              selectedGitHubAccountId={selectedGitHubAccountId}
              onGitHubAccountSelect={setSelectedGitHubAccountId}
              onManageAuthAccounts={onManageAuthAccounts}
              selectedCodexAccountId={selectedCodexAccountId}
              onCodexAccountSelect={setSelectedCodexAccountId}
              selectedXaiAccountId={selectedXaiAccountId}
              onXaiAccountSelect={setSelectedXaiAccountId}
              templateValueEntries={templateValueEntries}
              templateValues={templateValues}
              templatePresetName={templatePreset?.name || ""}
              onTemplateValueChange={handleTemplateValueChange}
              shouldShowSpeedTest={shouldShowSpeedTest}
              baseUrl={baseUrl}
              onBaseUrlChange={handleClaudeBaseUrlChange}
              isEndpointModalOpen={isEndpointModalOpen}
              onEndpointModalToggle={setIsEndpointModalOpen}
              onCustomEndpointsChange={
                isEditMode ? undefined : setDraftCustomEndpoints
              }
              autoSelect={endpointAutoSelect}
              onAutoSelectChange={setEndpointAutoSelect}
              shouldShowModelSelector={category !== "official"}
              claudeModel={claudeModel}
              defaultHaikuModel={defaultHaikuModel}
              defaultHaikuModelName={defaultHaikuModelName}
              defaultSonnetModel={defaultSonnetModel}
              defaultSonnetModelName={defaultSonnetModelName}
              defaultOpusModel={defaultOpusModel}
              defaultOpusModelName={defaultOpusModelName}
              defaultFableModel={defaultFableModel}
              defaultFableModelName={defaultFableModelName}
              subagentModel={subagentModel}
              onModelChange={handleModelChange}
              speedTestEndpoints={speedTestEndpoints}
              apiFormat={localApiFormat}
              onApiFormatChange={handleApiFormatChange}
              reasoningEffort={claudeReasoningEffort}
              onReasoningEffortChange={setClaudeReasoningEffort}
              apiKeyField={localApiKeyField}
              onApiKeyFieldChange={handleApiKeyFieldChange}
              isFullUrl={localIsFullUrl}
              onFullUrlChange={setLocalIsFullUrl}
              customUserAgent={customUserAgent}
              onCustomUserAgentChange={setCustomUserAgent}
              billingMultiplier={billingMultiplier}
              onBillingMultiplierChange={
                supportsBillingMultiplier ? setBillingMultiplier : undefined
              }
              peakPricing={peakPricing}
              onPeakPricingChange={
                supportsBillingMultiplier ? setPeakPricing : undefined
              }
              proxyUrl={proxyUrl}
              onProxyUrlChange={setProxyUrl}
              localProxyHeadersOverride={localProxyHeadersOverride}
              onLocalProxyHeadersOverrideChange={setLocalProxyHeadersOverride}
              localProxyBodyOverride={localProxyBodyOverride}
              onLocalProxyBodyOverrideChange={setLocalProxyBodyOverride}
              upstreamStreamMode={upstreamStreamMode}
              onUpstreamStreamModeChange={
                shouldApplyLocalProxyRequestOverrides
                  ? setUpstreamStreamMode
                  : undefined
              }
            />
          )}

          {appId === "claude" && category === "official" && (
            <OfficialAccountManagedInfo
              authProvider="claude_official"
              accountId={selectedClaudeAccountId}
              onManageAuthAccounts={onManageAuthAccounts}
            />
          )}

          {appId === "codex" && (
            <>
              {category === "official" && (
                <OfficialAccountManagedInfo
                  authProvider="codex_oauth"
                  accountId={selectedCodexAccountId}
                  onManageAuthAccounts={onManageAuthAccounts}
                />
              )}
              <CodexFormFields
                actionsRef={codexActions}
                providerId={providerId}
                isCopilotPreset={
                  presetProviderType === "github_copilot" ||
                  initialData?.meta?.providerType === "github_copilot"
                }
                isCopilotAuthenticated={isCopilotAuthenticated}
                selectedGitHubAccountId={selectedGitHubAccountId}
                onGitHubAccountSelect={setSelectedGitHubAccountId}
                onManageAuthAccounts={onManageAuthAccounts}
                isXaiOauthPreset={
                  presetProviderType === "xai_oauth" ||
                  initialData?.meta?.providerType === "xai_oauth"
                }
                isXaiOauthAuthenticated={isXaiOauthAuthenticated}
                selectedXaiAccountId={selectedXaiAccountId}
                onXaiAccountSelect={setSelectedXaiAccountId}
                codexApiKey={codexApiKey}
                onApiKeyChange={handleCodexApiKeyChange}
                category={category}
                shouldShowApiKeyLink={shouldShowCodexApiKeyLink}
                websiteUrl={codexWebsiteUrl}
                shouldShowSpeedTest={shouldShowSpeedTest}
                codexBaseUrl={codexBaseUrl}
                onBaseUrlChange={handleCodexBaseUrlChange}
                isFullUrl={localIsFullUrl}
                onFullUrlChange={setLocalIsFullUrl}
                isEndpointModalOpen={isCodexEndpointModalOpen}
                onEndpointModalToggle={setIsCodexEndpointModalOpen}
                onCustomEndpointsChange={
                  isEditMode ? undefined : setDraftCustomEndpoints
                }
                autoSelect={endpointAutoSelect}
                onAutoSelectChange={setEndpointAutoSelect}
                variant={useStackLayout ? "stack" : "classic"}
                directModeFormatNotice={directModeFormatNotice}
                apiFormat={localCodexApiFormat}
                onApiFormatChange={handleCodexApiFormatChange}
                copilotApiFormat={effectiveCodexCopilotApiFormat}
                onCopilotApiFormatChange={handleCodexCopilotApiFormatChange}
                shouldShowModelField={category !== "official"}
                modelName={codexModelName}
                onModelNameChange={handleCodexModelNameChange}
                codexChatReasoning={codexChatReasoning}
                onCodexChatReasoningChange={setCodexChatReasoning}
                promptCacheRouting={promptCacheRouting}
                onPromptCacheRoutingChange={setPromptCacheRouting}
                catalogModels={codexCatalogModels}
                onCatalogModelsChange={setCodexCatalogModels}
                autoReviewModel={codexAutoReviewModel}
                onAutoReviewModelChange={setCodexAutoReviewModel}
                subagentModel={codexSubagentModel}
                onSubagentModelChange={handleCodexSubagentModelChange}
                subagentReasoningEffort={codexSubagentReasoningEffort}
                onSubagentReasoningEffortChange={
                  handleCodexSubagentReasoningEffortChange
                }
                agentMaxThreads={codexAgentMaxThreads}
                multiAgentV2Total={codexMultiAgentV2Total}
                onAgentMaxThreadsChange={handleCodexAgentMaxThreadsChange}
                speedTestEndpoints={speedTestEndpoints}
                customUserAgent={customUserAgent}
                onCustomUserAgentChange={setCustomUserAgent}
                billingMultiplier={billingMultiplier}
                onBillingMultiplierChange={
                  supportsBillingMultiplier ? setBillingMultiplier : undefined
                }
                peakPricing={peakPricing}
                onPeakPricingChange={
                  supportsBillingMultiplier ? setPeakPricing : undefined
                }
                proxyUrl={proxyUrl}
                onProxyUrlChange={setProxyUrl}
                localProxyHeadersOverride={localProxyHeadersOverride}
                onLocalProxyHeadersOverrideChange={setLocalProxyHeadersOverride}
                localProxyBodyOverride={localProxyBodyOverride}
                onLocalProxyBodyOverrideChange={setLocalProxyBodyOverride}
                upstreamStreamMode={upstreamStreamMode}
                onUpstreamStreamModeChange={
                  shouldApplyLocalProxyRequestOverrides
                    ? setUpstreamStreamMode
                    : undefined
                }
              />
            </>
          )}

          {usesGeminiStyleForm(appId) && (
            <GeminiFormFields
              appId={appId as "gemini" | "agy"}
              providerId={providerId}
              shouldShowApiKey={shouldShowApiKey(
                form.getValues("settingsConfig"),
                isEditMode,
              )}
              apiKey={geminiApiKey}
              onApiKeyChange={handleGeminiApiKeyChange}
              category={category}
              shouldShowApiKeyLink={shouldShowGeminiApiKeyLink}
              websiteUrl={geminiWebsiteUrl}
              partnerPromotionKey={
                activePreset
                  ? activePreset.partnerPromotionKey
                  : initialData?.meta?.partnerPromotionKey
              }
              shouldShowSpeedTest={shouldShowSpeedTest || agyRequiresEndpoint}
              endpointRequired={appId !== "agy" || agyRequiresEndpoint}
              endpointError={errorFor("baseUrl")}
              baseUrl={geminiBaseUrl}
              onBaseUrlChange={handleGeminiBaseUrlChange}
              isEndpointModalOpen={isEndpointModalOpen}
              onEndpointModalToggle={setIsEndpointModalOpen}
              onCustomEndpointsChange={setDraftCustomEndpoints}
              autoSelect={endpointAutoSelect}
              onAutoSelectChange={setEndpointAutoSelect}
              // Antigravity 第三方卡的模型在网关选项里填模型 ID；这里的是官方卡的显示名
              shouldShowModelField={!isAgyGateway}
              model={geminiModel}
              onModelChange={handleGeminiModelChange}
              speedTestEndpoints={speedTestEndpoints}
              proxyUrl={proxyUrl}
            />
          )}

          {/* Gemini 表单没有高级区，倍率单独放在模型下面 */}
          {appId === "gemini" && supportsBillingMultiplier && (
            <BillingMultiplierField
              id="gemini-billing-multiplier"
              value={billingMultiplier}
              onChange={setBillingMultiplier}
            />
          )}

          {isAgyGateway && (
            <AgyGatewayFields
              actionsRef={agyActions}
              errorFor={errorFor}
              value={agyGateway}
              onChange={setAgyGateway}
              apiKey={geminiApiKey}
              baseUrl={geminiBaseUrl}
              upstreamStreamMode={upstreamStreamMode}
              onUpstreamStreamModeChange={setUpstreamStreamMode}
              billingMultiplier={billingMultiplier}
              onBillingMultiplierChange={
                supportsBillingMultiplier ? setBillingMultiplier : undefined
              }
              peakPricing={peakPricing}
              onPeakPricingChange={
                supportsBillingMultiplier ? setPeakPricing : undefined
              }
              proxyUrl={proxyUrl}
              onProxyUrlChange={setProxyUrl}
            />
          )}

          {appId === "agy" && category === "official" && (
            <OfficialAccountManagedInfo
              authProvider="agy_oauth"
              accountId={selectedAgyAccountId}
              onManageAuthAccounts={
                agyAccountSupported ? onManageAuthAccounts : undefined
              }
              onBind={
                agyAccountSupported &&
                !resolveManagedAccountId(initialData?.meta, "agy_oauth")
                  ? setSelectedAgyAccountId
                  : undefined
              }
            />
          )}

          {appId === "opencode" && !isAnyOmoCategory && !isNativeOpencode && (
            <OpenCodeFormFields
              allowBuiltinDefaults={canKeepExistingOpencodeOverride}
              required={{
                npm: !canInheritOpencodeDefinition,
                models: !canInheritOpencodeDefinition,
              }}
              errorFor={errorFor}
              onModelIdIssue={onModelIdIssue}
              npm={opencodeForm.opencodeNpm}
              onNpmChange={opencodeForm.handleOpencodeNpmChange}
              apiKey={opencodeForm.opencodeApiKey}
              onApiKeyChange={opencodeForm.handleOpencodeApiKeyChange}
              category={category}
              shouldShowApiKeyLink={shouldShowOpencodeApiKeyLink}
              websiteUrl={opencodeWebsiteUrl}
              baseUrl={opencodeForm.opencodeBaseUrl}
              onBaseUrlChange={opencodeForm.handleOpencodeBaseUrlChange}
              headers={opencodeForm.opencodeHeaders}
              onHeadersChange={opencodeForm.handleOpencodeHeadersChange}
              models={opencodeForm.opencodeModels}
              onModelsChange={opencodeForm.handleOpencodeModelsChange}
              extraOptions={opencodeForm.opencodeExtraOptions}
              onExtraOptionsChange={
                opencodeForm.handleOpencodeExtraOptionsChange
              }
              proxyUrl={proxyUrl}
            />
          )}

          {appId === "opencode" &&
            (category === "omo" || category === "omo-slim") && (
              <OmoFormFields
                modelOptions={omoModelOptions}
                modelVariantsMap={omoModelVariantsMap}
                presetMetaMap={omoPresetMetaMap}
                agents={omoDraft.omoAgents}
                onAgentsChange={omoDraft.setOmoAgents}
                categories={
                  category === "omo" ? omoDraft.omoCategories : undefined
                }
                onCategoriesChange={
                  category === "omo" ? omoDraft.setOmoCategories : undefined
                }
                otherFieldsStr={omoDraft.omoOtherFieldsStr}
                onOtherFieldsStrChange={omoDraft.setOmoOtherFieldsStr}
                isSlim={category === "omo-slim"}
                otherFieldsError={errorFor(OMO_OTHER_FIELDS_ID)}
                actionsRef={omoActions}
              />
            )}

          {/* OpenClaw 专属字段 */}
          {appId === "openclaw" && (
            <OpenClawFormFields
              baseUrl={openclawForm.openclawBaseUrl}
              onBaseUrlChange={openclawForm.handleOpenclawBaseUrlChange}
              apiKey={openclawForm.openclawApiKey}
              onApiKeyChange={openclawForm.handleOpenclawApiKeyChange}
              category={category}
              shouldShowApiKeyLink={shouldShowOpenclawApiKeyLink}
              websiteUrl={openclawWebsiteUrl}
              api={openclawForm.openclawApi}
              onApiChange={openclawForm.handleOpenclawApiChange}
              models={openclawForm.openclawModels}
              onModelsChange={openclawForm.handleOpenclawModelsChange}
              userAgent={openclawForm.openclawUserAgent}
              onUserAgentChange={openclawForm.handleOpenclawUserAgentChange}
              errorFor={errorFor}
              proxyUrl={proxyUrl}
            />
          )}

          {appId === "hermes" && (
            <HermesFormFields
              baseUrl={hermesForm.hermesBaseUrl}
              onBaseUrlChange={hermesForm.handleHermesBaseUrlChange}
              apiKey={hermesForm.hermesApiKey}
              onApiKeyChange={hermesForm.handleHermesApiKeyChange}
              category={category}
              shouldShowApiKeyLink={shouldShowHermesApiKeyLink}
              websiteUrl={hermesWebsiteUrl}
              apiMode={hermesForm.hermesApiMode}
              onApiModeChange={hermesForm.handleHermesApiModeChange}
              models={hermesForm.hermesModels}
              onModelsChange={hermesForm.handleHermesModelsChange}
              rateLimitDelay={hermesForm.hermesRateLimitDelay}
              onRateLimitDelayChange={
                hermesForm.handleHermesRateLimitDelayChange
              }
              errorFor={errorFor}
              proxyUrl={proxyUrl}
            />
          )}

          {/* ZCode 专属字段 */}
          {appId === "zcode" && (
            <ZCodeFormFields
              kind={zcodeForm.zcodeKind}
              onKindChange={zcodeForm.handleZcodeKindChange}
              name={zcodeForm.zcodeName}
              onNameChange={zcodeForm.handleZcodeNameChange}
              apiKey={zcodeForm.zcodeApiKey}
              apiKeyRequired={zcodeForm.zcodeApiKeyRequired}
              onApiKeyChange={zcodeForm.handleZcodeApiKeyChange}
              category={category}
              shouldShowApiKeyLink={shouldShowZcodeApiKeyLink}
              websiteUrl={zcodeWebsiteUrl}
              baseUrl={zcodeForm.zcodeBaseUrl}
              onBaseUrlChange={zcodeForm.handleZcodeBaseUrlChange}
              providerId={providerId}
              speedTestEndpoints={speedTestEndpoints}
              isEndpointModalOpen={isEndpointModalOpen}
              onEndpointModalToggle={setIsEndpointModalOpen}
              onCustomEndpointsChange={
                isEditMode ? undefined : setDraftCustomEndpoints
              }
              autoSelect={endpointAutoSelect}
              onAutoSelectChange={setEndpointAutoSelect}
              models={zcodeForm.zcodeModels}
              onModelsChange={zcodeForm.handleZcodeModelsChange}
              errorFor={errorFor}
              onModelIdIssue={onModelIdIssue}
              proxyUrl={proxyUrl}
            />
          )}

          {/* Claude / Codex / Antigravity 第三方卡的代理字段在各自的高级区里；其余应用放在这里 */}
          {appId !== "claude" &&
            appId !== "codex" &&
            appId !== "agy" &&
            category !== "official" &&
            !isAnyOmoCategory &&
            !isNativeOpencode && (
              <ProviderProxyField
                id="provider-proxy-url"
                value={proxyUrl}
                onChange={setProxyUrl}
                directOnly={!appHas(appId, "localProxy")}
              />
            )}

          {/* 配置编辑器：Codex、Claude、Gemini 分别使用不同的编辑器 */}
          {useStackLayout ? (
            settingsConfigErrorField
          ) : appId === "codex" ? (
            <>
              <CodexConfigEditor
                keyFieldMode
                isOfficial={
                  category === "official" ||
                  // 早期绑定托管账号的官方卡没有 official 分类，按身份认
                  (initialData !== undefined &&
                    isOfficialAccount("codex", {
                      id: providerId ?? "",
                      category: initialData.category,
                      meta: initialData.meta,
                      settingsConfig: initialData.settingsConfig ?? {},
                    }))
                }
                authValue={codexAuth}
                configValue={codexConfig}
                onAuthChange={setCodexAuth}
                onConfigChange={handleCodexConfigChange}
                useCommonConfig={useCodexCommonConfigFlag}
                onCommonConfigToggle={handleCodexCommonConfigToggle}
                commonConfigSnippet={codexCommonConfigSnippet}
                onCommonConfigSnippetChange={
                  handleCodexCommonConfigSnippetChange
                }
                onCommonConfigErrorClear={clearCodexCommonConfigError}
                commonConfigError={codexCommonConfigError}
                authError={codexAuthError}
                configError={codexConfigError}
                onExtract={handleCodexExtract}
                isExtracting={isCodexExtracting}
              />
              {settingsConfigErrorField}
            </>
          ) : appId === "agy" ? (
            agyLiveConfig.trim() ? (
              <AgyConfigEditor
                value={agyLiveConfig}
                onChange={setAgyLiveConfig}
                error={agyLiveConfigError}
              />
            ) : null
          ) : usesGeminiStyleForm(appId) ? (
            <>
              <GeminiConfigEditor
                keyFieldMode
                envValue={geminiEnv}
                configValue={geminiConfig}
                onEnvChange={handleGeminiEnvChange}
                onConfigChange={handleGeminiConfigChange}
                useCommonConfig={useGeminiCommonConfigFlag}
                onCommonConfigToggle={handleGeminiCommonConfigToggle}
                commonConfigSnippet={geminiCommonConfigSnippet}
                onCommonConfigSnippetChange={
                  handleGeminiCommonConfigSnippetChange
                }
                onCommonConfigErrorClear={clearGeminiCommonConfigError}
                commonConfigError={geminiCommonConfigError}
                envError={envError}
                configError={geminiConfigError}
                onExtract={handleGeminiExtract}
                isExtracting={isGeminiExtracting}
              />
              {settingsConfigErrorField}
            </>
          ) : appId === "opencode" &&
            (category === "omo" || category === "omo-slim") ? (
            <div className="space-y-2">
              <Label>{t("provider.configJson")}</Label>
              <JsonEditor
                value={omoDraft.mergedOmoJsonPreview}
                onChange={() => {}}
                rows={3}
                showValidation={false}
                language="json"
              />
            </div>
          ) : appId === "opencode" &&
            category !== "omo" &&
            category !== "omo-slim" ? (
            <>
              <div className="space-y-2">
                <Label htmlFor="settingsConfig">
                  {t("provider.configJson")}
                </Label>
                {isNativeOpencode && (
                  <p className="text-sm text-muted-foreground">
                    {t("opencode.nativeConfigHint")}
                  </p>
                )}
                <JsonEditor
                  id="settingsConfig"
                  value={form.getValues("settingsConfig")}
                  onChange={(config) => {
                    handleSettingsConfigChange(config);
                    opencodeForm.syncOpencodeStateFromConfig(config);
                  }}
                  placeholder={
                    isNativeOpencode
                      ? "{}"
                      : `{
  "npm": "@ai-sdk/openai-compatible",
  "options": {
    "baseURL": "https://your-api-endpoint.com",
    "apiKey": "your-api-key-here"
  },
  "models": {}
}`
                  }
                  rows={3}
                  showValidation={true}
                  language="json"
                />
                <FieldError
                  field="settingsConfig"
                  message={errorFor("settingsConfig")}
                />
              </div>
              {settingsConfigErrorField}
            </>
          ) : appId === "openclaw" ||
            appId === "hermes" ||
            appId === "zcode" ? (
            <>
              <div className="space-y-2">
                <Label htmlFor="settingsConfig">
                  {t("provider.configJson")}
                </Label>
                <JsonEditor
                  id="settingsConfig"
                  value={form.getValues("settingsConfig")}
                  onChange={(config) => {
                    handleSettingsConfigChange(config);
                    if (appId === "openclaw") {
                      openclawForm.syncOpenclawUserAgentFromConfig(config);
                    }
                  }}
                  placeholder={
                    appId === "hermes"
                      ? `{
  "name": "my-provider",
  "base_url": "https://api.example.com/v1",
  "api_key": ""
}`
                      : appId === "zcode"
                        ? `{
  "name": "my-provider",
  "kind": "anthropic",
  "enabled": true,
  "source": "custom",
  "options": {
    "baseURL": "https://api.example.com/anthropic",
    "apiKey": "your-api-key-here"
  },
  "models": {}
}`
                        : `{
  "baseUrl": "https://api.example.com/v1",
  "apiKey": "your-api-key-here",
  "api": "openai-completions",
  "models": []
}`
                  }
                  rows={3}
                  showValidation={true}
                  language="json"
                />
              </div>
              {settingsConfigErrorField}
            </>
          ) : (
            <>
              <CommonConfigEditor
                keyFieldMode={appId === "claude"}
                value={form.getValues("settingsConfig")}
                onChange={handleSettingsConfigChange}
                useCommonConfig={useCommonConfig}
                onCommonConfigToggle={handleCommonConfigToggle}
                commonConfigSnippet={commonConfigSnippet}
                onCommonConfigSnippetChange={handleCommonConfigSnippetChange}
                commonConfigError={commonConfigError}
                onEditClick={() => setIsCommonConfigModalOpen(true)}
                isModalOpen={isCommonConfigModalOpen}
                onModalClose={() => setIsCommonConfigModalOpen(false)}
                onExtract={handleClaudeExtract}
                isExtracting={isClaudeExtracting}
              />
              {settingsConfigErrorField}
            </>
          )}

          {!isAnyOmoCategory &&
            appId !== "opencode" &&
            appId !== "openclaw" &&
            appId !== "hermes" && (
              <ProviderAdvancedConfig
                testConfig={testConfig}
                onTestConfigChange={setTestConfig}
              />
            )}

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
      {softConfirmDialog}
    </>
  );
}

export type ProviderFormValues = ProviderFormData & {
  presetId?: string;
  presetCategory?: ProviderCategory;
  meta?: ProviderMeta;
  providerKey?: string; // OpenCode/OpenClaw: user-defined provider key
  suggestedDefaults?: OpenClawSuggestedDefaults; // OpenClaw: suggested default model configuration
};

export function ProviderForm(props: ProviderFormProps) {
  if (props.appId === "mcode" || props.appId === "dsh")
    return <McodeProviderForm {...props} />;
  if (props.appId === "kimi") return <KimiProviderForm {...props} />;
  if (props.appId === "qoder") return <QoderProviderForm {...props} />;
  if (props.appId === "copilot") return <CopilotProviderForm {...props} />;
  if (props.appId === "workbuddy") return <WorkBuddyProviderForm {...props} />;
  if (props.appId === "codebuddy") return <CodebuddyProviderForm {...props} />;
  if (
    props.appId === "pi" ||
    props.appId === "omp" ||
    props.appId === "stepcode"
  ) {
    return <PiProviderForm {...props} />;
  }
  if (props.appId === "claude-desktop") {
    return <ClaudeDesktopProviderForm {...props} />;
  }
  if (props.appId === "grokbuild") {
    return <GrokBuildProviderForm {...props} />;
  }
  return <ProviderFormFull {...props} />;
}
