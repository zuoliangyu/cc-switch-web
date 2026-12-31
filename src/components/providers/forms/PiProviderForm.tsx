import { ProviderProxyField } from "./ProviderProxyField";
import { providerProxyUrl, withProviderProxy } from "@/lib/proxyUrl";
import { useEffect, useMemo, useRef, useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { ChevronDown, ChevronRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { ImeSafeInput } from "@/components/ui/ime-safe-input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import JsonEditor from "@/components/JsonEditor";
import { useProvidersQuery } from "@/lib/query/queries";
import { usePiCurrentState } from "@/lib/query/pi";
import ApiKeyInput from "./ApiKeyInput";
import { REQUIRED_LABEL } from "./BasicFormFields";
import { PiModelsEditor } from "./PiModelsEditor";
import { RequestHeadersEditor } from "./RequestHeadersEditor";
import {
  NAME_FIELD,
  apiKeyIssues,
  nameIssues,
  providerKeyIssues,
  urlIssues,
  type FormIssue,
} from "./helpers/formIssues";
import {
  parsePiModels,
  piModelIssues,
  piModelsJsonIssue,
  type PiModelRow,
} from "./helpers/piModelIssues";
import { normalizeProviderKey } from "./helpers/providerKey";
import { normalizeRequestHeaders } from "./helpers/requestHeaders";
import { useFormIssues } from "./hooks/useFormIssues";
import { FieldError, fieldErrorProps } from "./shared/FieldError";
import { ProviderKeyField } from "./shared/ProviderKeyField";
import {
  piProviderPresets,
  type PiApiFormat,
  type PiProviderPreset,
} from "@/config/piProviderPresets";
import {
  OMP_API_FORMATS,
  ompProviderPresets,
  type OmpProviderPreset,
} from "@/config/ompProviderPresets";
import {
  STEPCODE_API_FORMATS,
  STEPCODE_OFFICIAL_AUTH_PROVIDER,
  stepcodeProviderPresets,
} from "@/config/stepcodeProviderPresets";
import { resolveManagedAccountId } from "@/lib/authBinding";
import type { ProviderFormData } from "@/lib/schemas/provider";
import {
  OfficialAccountAddForm,
  OfficialAccountManagedInfo,
  useOfficialAccountAddStep,
} from "./shared/OfficialAccountManaged";
import {
  yamlNodeFromText,
  yamlNodeToText,
  type YamlNodeError,
} from "./helpers/yamlNode";
import { NativeConfigEditor } from "./shared/NativeConfigEditor";
import { ProviderPresetSelector } from "./ProviderPresetSelector";
import type { ProviderCategory } from "@/types";
import type { ProviderFormProps, ProviderFormValues } from "./ProviderForm";

const PI_API_FORMATS: readonly PiApiFormat[] = [
  "openai-completions",
  "openai-responses",
  "anthropic-messages",
  "google-generative-ai",
  "bedrock-converse-stream",
  "mistral-conversations",
];

// omp 的供应商在 models.yml 的 `providers.<标识>` 下
const OMP_SECTION = "providers";
// omp 的 `discovery.type`（docs/models.md）：运行时从端点拉模型列表，可以不写 models。
// 值里有点号，不能直接当 i18n key，所以另配一个 key。
const OMP_DISCOVERY_TYPES: ReadonlyArray<{ value: string; labelKey: string }> =
  [
    { value: "openai-models-list", labelKey: "openaiModelsList" },
    { value: "proxy", labelKey: "proxy" },
    { value: "ollama", labelKey: "ollama" },
    { value: "llama.cpp", labelKey: "llamaCpp" },
    { value: "lm-studio", labelKey: "lmStudio" },
    { value: "litellm", labelKey: "litellm" },
    { value: "apple-foundation-models", labelKey: "appleFoundationModels" },
  ];
const OMP_DISCOVERY_OFF = "__off__";

type PiFamilyPreset = PiProviderPreset | OmpProviderPreset;

const getPiPresetDisplayName = (
  preset: PiFamilyPreset,
  t: (key: string, options?: Record<string, unknown>) => string,
) =>
  preset.nameKey
    ? t(preset.nameKey, { defaultValue: preset.name })
    : preset.name;

const asObject = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};

const stringField = (value: unknown) =>
  typeof value === "string" ? value : "";

const headerField = (value: unknown): Record<string, string> =>
  Object.fromEntries(
    Object.entries(asObject(value)).filter(
      (entry): entry is [string, string] => typeof entry[1] === "string",
    ),
  );

const hasOwn = (value: object, key: string) =>
  Object.prototype.hasOwnProperty.call(value, key);

const CONFIG_FIELD = "pi-settings-config";
const BASE_URL_FIELD = "pi-provider-url";
const API_KEY_FIELD = "pi-provider-api-key";

/**
 * 把表单字段并回配置。地址和 Key 留空时不写；编辑已有的卡时，配置里本来没有的
 * `name` / `api` / `models` 也不补（Pi 允许只覆盖内置供应商的几个字段）。
 */
export function mergePiProviderSettings(
  config: Record<string, unknown>,
  fields: {
    name: string;
    baseUrl: string;
    apiKey: string;
    api: string;
    headers: Record<string, string>;
    models: readonly PiModelRow[];
  },
  {
    includeName = true,
    keepPartial = false,
  }: { includeName?: boolean; keepPartial?: boolean } = {},
): Record<string, unknown> {
  const normalizedHeaders = normalizeRequestHeaders(fields.headers);
  const include = (key: string) => !keepPartial || hasOwn(config, key);
  const { baseUrl: _baseUrl, apiKey: _apiKey, ...rest } = config;
  const merged: Record<string, unknown> = {
    ...rest,
    ...(includeName && include("name") ? { name: fields.name.trim() } : {}),
    ...(fields.baseUrl.trim() ? { baseUrl: fields.baseUrl.trim() } : {}),
    ...(fields.apiKey ? { apiKey: fields.apiKey } : {}),
    ...(include("api") ? { api: fields.api } : {}),
    ...(include("models") || fields.models.length > 0
      ? { models: fields.models }
      : {}),
  };
  if (Object.keys(normalizedHeaders).length > 0) {
    merged.headers = normalizedHeaders;
  } else {
    delete merged.headers;
  }
  return merged;
}

export function PiProviderForm({
  appId,
  providerId,
  submitLabel,
  onSubmit,
  onCancel,
  onSubmittingChange,
  onAccountLoginChange,
  onManageAuthAccounts,
  initialData,
  showButtons = true,
}: ProviderFormProps) {
  const { t } = useTranslation();
  // Oh My Pi 是 Pi 的分支：同一张表单，预设、文件格式和几处 schema 规则不同
  const isOmp = appId === "omp";
  // Step Code 的 models.json 和 Pi 同一种写法；另有一种绑定账号的官方卡
  const isStepCode = appId === "stepcode";
  const presets: readonly PiFamilyPreset[] = isOmp
    ? ompProviderPresets
    : isStepCode
      ? stepcodeProviderPresets
      : piProviderPresets;
  // omp 的 models.yml schema 不认 Pi 独有的协议（如 mistral-conversations），下拉里不给；
  // Step Code 只认三种
  const apiFormats = isOmp
    ? PI_API_FORMATS.filter((format) => OMP_API_FORMATS.includes(format))
    : isStepCode
      ? STEPCODE_API_FORMATS
      : PI_API_FORMATS;
  // 预设交给共用的分组选择器（添加页第 1 步）；id 按预设文件里的位置编，与上游一致
  const presetEntries = useMemo(
    () =>
      presets.map((preset, index) => ({
        id: `pi-${index}`,
        preset,
      })),
    [presets],
  );
  const initialConfig = useMemo(
    () => asObject(initialData?.settingsConfig),
    [initialData?.settingsConfig],
  );
  const [providerKey, setProviderKey] = useState(providerId ?? "");
  const [name, setName] = useState(
    initialData?.name ?? stringField(initialConfig.name),
  );
  const [notes, setNotes] = useState(initialData?.notes ?? "");
  const [websiteUrl, setWebsiteUrl] = useState(initialData?.websiteUrl ?? "");
  const [baseUrl, setBaseUrl] = useState(stringField(initialConfig.baseUrl));
  const [apiKey, setApiKey] = useState(stringField(initialConfig.apiKey));
  const [api, setApi] = useState(
    stringField(initialConfig.api) || "openai-completions",
  );
  const [headers, setHeaders] = useState(() =>
    headerField(initialConfig.headers),
  );
  const [modelsText, setModelsText] = useState(() =>
    JSON.stringify(initialConfig.models ?? [], null, 2),
  );
  const [configText, setConfigText] = useState(() =>
    JSON.stringify(initialConfig, null, 2),
  );
  const [submitting, setSubmitting] = useState(false);
  const [selectedPreset, setSelectedPreset] = useState<PiFamilyPreset | null>(
    null,
  );
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(
    initialData ? null : "custom",
  );
  const [proxyUrl, setProxyUrl] = useState(() =>
    providerProxyUrl(initialData?.meta),
  );
  const [advancedOpen, setAdvancedOpen] = useState(!!proxyUrl);
  const isEdit = Boolean(initialData);
  // Step Code 官方卡：不写 models.json，只绑定授权中心的一个账号；新增时去授权中心登录
  const isStepcodeOfficial =
    isStepCode &&
    ((initialData?.category ?? selectedPreset?.category) === "official" ||
      initialData?.meta?.authBinding?.authProvider ===
        STEPCODE_OFFICIAL_AUTH_PROVIDER);
  const isOfficialAccountAdd = !isEdit && isStepcodeOfficial;
  const { showOfficialAccountAdd } = useOfficialAccountAddStep(
    isOfficialAccountAdd,
    onAccountLoginChange,
  );
  // 这张表单自己管字段；只有「前往授权中心」那一页的外壳要一个 form
  const officialAddForm = useForm<ProviderFormData>();
  // 还写在实际配置里的卡不能改标识；从配置里移除后可以改（上游 ceca75fd4）。
  // Step Code 的标识编辑时一律不能改；新建时也要读状态，看这个标识有没有自带的登录
  const { data: piCurrentState, isLoading: isPiCurrentStateLoading } =
    usePiCurrentState(
      isEdit || isStepCode,
      isStepCode ? "stepcode" : isOmp ? "omp" : "pi",
    );
  const isProviderKeyLocked =
    isEdit &&
    (isStepCode ||
      Boolean(
        providerId && piCurrentState?.enabledProviderIds.includes(providerId),
      ));
  const { data: existingProviders } = useProvidersQuery(
    isStepCode ? "stepcode" : isOmp ? "omp" : "pi",
  );
  // `step` 是 Step Code 内置供应商的标识，不分大小写都不能用
  const isReservedStepKey =
    !isEdit && isStepCode && providerKey.trim().toLowerCase() === "step";
  // 预设自带标识；同一家加第二次时会撞上已有的卡，在字段下直接提示（上游 1e2559ef）。
  const isDuplicateProviderKey =
    (!isEdit || providerKey.trim() !== providerId) &&
    hasOwn(existingProviders?.providers ?? {}, providerKey.trim());

  const parsedConfig = useMemo(() => {
    try {
      const value = JSON.parse(configText || "{}");
      return value && typeof value === "object" && !Array.isArray(value)
        ? asObject(value)
        : null;
    } catch {
      return null;
    }
  }, [configText]);

  // 配置读不通时上面的字段都锁着，走不到这里
  const setStructuredConfig = (updates: Record<string, unknown>) => {
    if (!parsedConfig) return;
    setConfigText(JSON.stringify({ ...parsedConfig, ...updates }, null, 2));
  };

  const selectPreset = (id: string) => {
    setSelectedPresetId(id);
    if (id === "custom") {
      // 自定义：回到空白表单
      setSelectedPreset(null);
      setProviderKey("");
      setName("");
      setWebsiteUrl("");
      setBaseUrl("");
      setApiKey("");
      setApi("openai-completions");
      setHeaders({});
      setModelsText("[]");
      setConfigText("{}");
      return;
    }
    const preset = presetEntries.find((entry) => entry.id === id)?.preset;
    if (!preset) return;
    const config = structuredClone(preset.settingsConfig) as Record<
      string,
      unknown
    >;
    const displayName = getPiPresetDisplayName(preset, t);
    setSelectedPreset(preset);
    setProviderKey(preset.providerKey);
    setName(displayName);
    setWebsiteUrl(preset.websiteUrl ?? "");
    setBaseUrl(stringField(config.baseUrl));
    setApiKey(stringField(config.apiKey));
    setApi(stringField(config.api));
    setHeaders(headerField(config.headers));
    setModelsText(JSON.stringify(config.models ?? [], null, 2));
    setConfigText(JSON.stringify(config, null, 2));
  };

  const updateFromJson = (value: string) => {
    setConfigText(value);
    try {
      const parsed: unknown = JSON.parse(value || "{}");
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed))
        return;
      const config = asObject(parsed);
      // omp 的 models.yml 节点没有 name，显示名只存在 CC Switch 里
      if (!isOmp) setName(stringField(config.name) || name);
      setBaseUrl(stringField(config.baseUrl));
      setApiKey(stringField(config.apiKey));
      setApi(stringField(config.api) || "openai-completions");
      setHeaders(headerField(config.headers));
      setModelsText(JSON.stringify(config.models ?? [], null, 2));
    } catch {
      // 编辑中的无效 JSON 保留到提交校验，不打断输入。
    }
  };

  // omp：编辑框按 models.yml 里 `providers.<标识>` 的位置显示 YAML，
  // 表单内部仍以 JSON 的配置文本为准，读通的 YAML 经 updateFromJson 同步回来。
  const ompKey = providerKey.trim() || "custom";
  const [ompText, setOmpText] = useState("");
  const [ompError, setOmpError] = useState<YamlNodeError | null>(null);
  const ompEmittedRef = useRef<{ json: string; key: string } | null>(null);
  useEffect(() => {
    if (!isOmp) return;
    const emitted = ompEmittedRef.current;
    if (emitted?.json === configText && emitted.key === ompKey) return;
    let config: Record<string, unknown>;
    try {
      const value = JSON.parse(configText || "{}");
      if (!value || typeof value !== "object" || Array.isArray(value)) return;
      config = value as Record<string, unknown>;
    } catch {
      return;
    }
    ompEmittedRef.current = { json: configText, key: ompKey };
    setOmpText(yamlNodeToText(OMP_SECTION, ompKey, config));
    setOmpError(null);
  }, [isOmp, ompKey, configText]);
  const ompErrorMessage = !ompError
    ? null
    : ompError.kind === "syntax"
      ? t("providerForm.nativeConfig.invalid", {
          format: "YAML",
          error: ompError.detail,
        })
      : t("providerForm.nativeConfig.scope", {
          section: `${OMP_SECTION}.${ompKey}`,
        });
  const handleOmpTextChange = (text: string) => {
    setOmpText(text);
    const parsed = yamlNodeFromText(text, OMP_SECTION, ompKey);
    if (!parsed.ok) {
      setOmpError(parsed.error);
      return;
    }
    setOmpError(null);
    const json = JSON.stringify(parsed.value, null, 2);
    ompEmittedRef.current = { json, key: ompKey };
    updateFromJson(json);
  };

  // discovery 只改 type，其余子键原样保留；例外是 injectV1：omp 只允许它出现在
  // openai-models-list 上，留着会让整份 models.yml 失效。
  const ompDiscoveryType = stringField(asObject(parsedConfig?.discovery).type);
  const handleOmpDiscoveryChange = (value: string) => {
    // 下拉挂载时 Radix 可能回报一次空串，不能当成「关闭」
    if (!value || !parsedConfig) return;
    const next = { ...parsedConfig };
    const { type: _previous, injectV1, ...extra } = asObject(next.discovery);
    if (value === "openai-models-list" && injectV1 !== undefined) {
      extra.injectV1 = injectV1;
    }
    if (value === OMP_DISCOVERY_OFF) delete next.discovery;
    else next.discovery = { type: value, ...extra };
    setConfigText(JSON.stringify(next, null, 2));
  };

  // 编辑框里没读通的配置不能按上一次读通的内容悄悄保存，先锁住上面的字段等改好
  const isDraftReadable = parsedConfig !== null && !(isOmp && ompError);
  const models = useMemo(() => parsePiModels(modelsText), [modelsText]);
  const initialModels = useMemo(
    () => parsePiModels(JSON.stringify(initialConfig.models ?? [])) ?? [],
    [initialConfig.models],
  );
  // omp 开了模型自动发现时可以不写 models
  const canSkipModels = isEdit || Boolean(isOmp && ompDiscoveryType);
  const hasModels = Boolean(models?.length);
  // omp 的后端要求：写了模型的供应商必须自带地址和 Key，`auth` 为 none / oauth 时不用 Key。
  // Pi 的卡可以只覆盖内置供应商的几个字段，缺的由 Pi 补，所以只在新建时要求填全。
  const baseUrlRequired = !hasModels
    ? !canSkipModels
    : isOmp ||
      (!isEdit &&
        Boolean(models?.some((model) => !stringField(model.baseUrl).trim())));
  const ompNeedsNoKey =
    parsedConfig?.auth === "none" || parsedConfig?.auth === "oauth";
  const apiKeyRequired = isOmp
    ? !ompNeedsNoKey &&
      (hasModels || !canSkipModels || (!isEdit && selectedPreset !== null))
    : isStepCode
      ? // Step Code 要求写了模型的供应商自带 Key；`auth.json` 里已有这家登录的除外
        (!isEdit || hasModels) &&
        !piCurrentState?.nativeAuthProviderIds?.includes(providerKey.trim())
      : !isEdit && selectedPreset !== null;
  const issues: FormIssue[] = isStepcodeOfficial
    ? nameIssues(t, name)
    : !isDraftReadable
      ? [
          {
            field: CONFIG_FIELD,
            // omp 的编辑框自己会显示原因
            message: isOmp ? "" : t("pi.provider.invalidJson"),
            live: true,
          },
        ]
      : [
          ...(isReservedStepKey
            ? [
                {
                  field: "pi-provider-key",
                  message: t("stepcode.errors.reservedStepKey"),
                  live: true,
                },
              ]
            : providerKeyIssues(t, "pi-provider-key", {
                value: providerKey.trim(),
                valid: true,
                duplicate: isDuplicateProviderKey,
              })),
          ...nameIssues(t, name),
          ...(baseUrlRequired || baseUrl.trim()
            ? urlIssues(t, BASE_URL_FIELD, baseUrl)
            : []),
          ...apiKeyIssues(
            t,
            API_KEY_FIELD,
            !apiKeyRequired || (isStepCode ? apiKey.trim() : apiKey).length > 0,
          ),
          ...(models
            ? piModelIssues(t, models, {
                canSkipModels,
                initialModels: isEdit ? initialModels : [],
                checkThinking: !isOmp,
              })
            : [piModelsJsonIssue]),
        ];
  const { errorFor, blockSave } = useFormIssues(issues, selectedPresetId ?? "");

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (submitting || blockSave()) return;
    if (isStepcodeOfficial) {
      setSubmitting(true);
      onSubmittingChange?.(true);
      try {
        await onSubmit({
          name: name.trim(),
          notes: notes.trim() || undefined,
          websiteUrl: websiteUrl.trim() || undefined,
          settingsConfig: "{}",
          icon: initialData?.icon || "stepfun",
          iconColor: initialData?.iconColor || "",
          providerKey: providerId,
          presetCategory: "official",
          meta: withProviderProxy(initialData?.meta, ""),
        });
      } finally {
        setSubmitting(false);
        onSubmittingChange?.(false);
      }
      return;
    }
    if (!parsedConfig || !models) return;
    const key = providerKey.trim();

    const settingsConfig = mergePiProviderSettings(
      parsedConfig,
      {
        name,
        baseUrl,
        apiKey,
        api,
        headers,
        models: models.map((model) => {
          // thinkingLevelMap 是 Pi 独有的字段
          const { thinkingLevelMap, ...rest } = model;
          const next =
            isOmp || thinkingLevelMap === undefined
              ? rest
              : { ...rest, thinkingLevelMap };
          // 新加的模型写明推理与输入类型；导入时就没写的保持不写
          return isEdit && initialModels.some(({ id }) => id === model.id)
            ? next
            : { reasoning: false, input: ["text"], ...next };
        }),
      },
      { includeName: !isOmp, keepPartial: isEdit },
    );

    setSubmitting(true);
    onSubmittingChange?.(true);
    try {
      const values: ProviderFormValues = {
        name: name.trim(),
        notes: notes.trim() || undefined,
        websiteUrl: websiteUrl.trim() || undefined,
        settingsConfig: JSON.stringify(settingsConfig),
        // 无图标时留空，由列表按应用默认图标兜底，避免预设 logo 被固定写成 "pi"。
        icon: initialData?.icon || selectedPreset?.icon || "",
        iconColor: initialData?.iconColor || selectedPreset?.iconColor || "",
        providerKey: key,
        presetCategory: (initialData?.category ??
          selectedPreset?.category ??
          "custom") as ProviderCategory,
        meta: withProviderProxy(initialData?.meta, proxyUrl),
      };
      await onSubmit(values);
    } finally {
      setSubmitting(false);
      onSubmittingChange?.(false);
    }
  };

  const presetSelector = !initialData && (
    <ProviderPresetSelector
      selectedPresetId={selectedPresetId}
      presetEntries={presetEntries}
      onPresetChange={selectPreset}
    />
  );

  const nameField = (
    <div className="space-y-2">
      <Label htmlFor="pi-provider-name" className={REQUIRED_LABEL}>
        {t("provider.name")}
      </Label>
      <ImeSafeInput
        id="pi-provider-name"
        name={NAME_FIELD}
        value={name}
        onValueChange={(value) => {
          setName(value);
          if (!isOmp && !isStepcodeOfficial)
            setStructuredConfig({ name: value });
        }}
        {...fieldErrorProps("pi-provider-name", errorFor(NAME_FIELD))}
      />
      <FieldError field="pi-provider-name" message={errorFor(NAME_FIELD)} />
    </div>
  );
  const websiteField = (
    <div className="space-y-2">
      <Label htmlFor="pi-provider-website">{t("provider.websiteUrl")}</Label>
      <ImeSafeInput
        id="pi-provider-website"
        value={websiteUrl}
        onValueChange={setWebsiteUrl}
      />
    </div>
  );
  const notesField = (
    <div className="space-y-2">
      <Label htmlFor="pi-provider-notes">{t("provider.notes")}</Label>
      <ImeSafeInput
        id="pi-provider-notes"
        value={notes}
        onValueChange={setNotes}
      />
    </div>
  );
  const buttons = showButtons && (
    <div className="flex justify-end gap-2">
      <Button type="button" variant="outline" onClick={onCancel}>
        {t("common.cancel")}
      </Button>
      <Button type="submit" disabled={submitting}>
        {submitLabel}
      </Button>
    </div>
  );

  if (isOfficialAccountAdd) {
    return (
      <OfficialAccountAddForm
        form={officialAddForm}
        presetSelector={presetSelector}
        showPanel={showOfficialAccountAdd}
        authProvider={STEPCODE_OFFICIAL_AUTH_PROVIDER}
        onManageAuthAccounts={onManageAuthAccounts}
      />
    );
  }

  // 官方卡只能改名称、网址和备注；用哪个账号由卡片固定
  if (isStepcodeOfficial) {
    return (
      <form
        id="provider-form"
        onSubmit={handleSubmit}
        className="space-y-5 pb-6"
      >
        <div className="grid min-w-0 gap-4 sm:grid-cols-2">
          {nameField}
          {websiteField}
        </div>
        {notesField}
        <OfficialAccountManagedInfo
          authProvider={STEPCODE_OFFICIAL_AUTH_PROVIDER}
          accountId={resolveManagedAccountId(
            initialData?.meta,
            STEPCODE_OFFICIAL_AUTH_PROVIDER,
          )}
          onManageAuthAccounts={onManageAuthAccounts}
        />
        {buttons}
      </form>
    );
  }

  return (
    <form id="provider-form" onSubmit={handleSubmit} className="space-y-5 pb-6">
      {presetSelector}

      {!isDraftReadable && (
        <p role="alert" className="text-sm text-destructive">
          {t("pi.provider.fixJsonFirst")}
        </p>
      )}
      <fieldset
        disabled={!isDraftReadable}
        className="grid min-w-0 gap-4 border-0 p-0 disabled:opacity-50 sm:grid-cols-2"
      >
        <ProviderKeyField
          id="pi-provider-key"
          value={providerKey}
          onChange={setProviderKey}
          normalize={normalizeProviderKey}
          locked={isProviderKeyLocked || (isEdit && isPiCurrentStateLoading)}
          placeholder="my-provider"
          error={errorFor("pi-provider-key")}
          hint={
            isProviderKeyLocked
              ? t("opencode.providerKeyLockedHint")
              : t("opencode.providerKeyHint")
          }
        />
        {nameField}
        <div className="space-y-2">
          <Label
            htmlFor={BASE_URL_FIELD}
            className={baseUrlRequired ? REQUIRED_LABEL : undefined}
          >
            {t("pi.provider.baseUrl")}
          </Label>
          <ImeSafeInput
            id={BASE_URL_FIELD}
            value={baseUrl}
            onValueChange={(value) => {
              setBaseUrl(value);
              setStructuredConfig({ baseUrl: value });
            }}
            placeholder="https://api.example.com/v1"
            {...fieldErrorProps(BASE_URL_FIELD, errorFor(BASE_URL_FIELD))}
          />
          <FieldError
            field={BASE_URL_FIELD}
            message={errorFor(BASE_URL_FIELD)}
          />
        </div>
        <ApiKeyInput
          id={API_KEY_FIELD}
          label={t("pi.provider.apiKey")}
          value={apiKey}
          onChange={(value) => {
            setApiKey(value);
            setStructuredConfig({ apiKey: value });
          }}
          required={apiKeyRequired}
          error={errorFor(API_KEY_FIELD)}
        />
        <div className="space-y-2">
          <Label>{t("pi.provider.api")}</Label>
          <Select
            value={api}
            onValueChange={(value) => {
              setApi(value);
              setStructuredConfig({ api: value });
            }}
          >
            <SelectTrigger aria-label={t("pi.provider.api")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {apiFormats.map((format) => (
                <SelectItem key={format} value={format}>
                  {format}
                </SelectItem>
              ))}
              {/* 已有配置里列表不再提供的值照样显示，不清空 */}
              {api && !apiFormats.some((format) => format === api) && (
                <SelectItem value={api}>{api}</SelectItem>
              )}
            </SelectContent>
          </Select>
        </div>
        {websiteField}
      </fieldset>

      {notesField}

      <div className="space-y-2">
        <Label className={canSkipModels ? undefined : REQUIRED_LABEL}>
          {t("pi.provider.models")}
        </Label>
        <p className="text-xs text-muted-foreground">
          {t("pi.provider.modelsHint")}
        </p>
        <PiModelsEditor
          proxyUrl={proxyUrl}
          value={modelsText}
          locked={!isDraftReadable}
          errorFor={errorFor}
          apiKey={apiKey}
          headers={headers}
          protocol={{
            api,
            baseUrl,
            providerId: providerKey,
            compat: asObject(parsedConfig?.compat),
          }}
          onChange={(value) => {
            if (!parsedConfig) return;
            setModelsText(value);
            try {
              setConfigText(
                JSON.stringify(
                  { ...parsedConfig, models: JSON.parse(value) },
                  null,
                  2,
                ),
              );
            } catch {
              /* 草稿保留到提交校验 */
            }
          }}
        />
      </div>

      <Collapsible
        open={advancedOpen}
        onOpenChange={setAdvancedOpen}
        className="rounded-lg border border-border-default p-4"
      >
        <CollapsibleTrigger asChild>
          <Button
            type="button"
            variant={null}
            size="sm"
            className="h-8 w-full justify-start gap-1.5 px-0 text-sm font-medium text-foreground hover:opacity-70"
          >
            {advancedOpen ? (
              <ChevronDown className="h-4 w-4" />
            ) : (
              <ChevronRight className="h-4 w-4" />
            )}
            {t("providerForm.advancedOptionsToggle")}
          </Button>
        </CollapsibleTrigger>
        <CollapsibleContent className="space-y-4 pt-2">
          <ProviderProxyField
            id="pi-proxy-url"
            value={proxyUrl}
            onChange={setProxyUrl}
            directOnly
          />
          <fieldset
            disabled={!isDraftReadable}
            className="min-w-0 border-0 p-0 disabled:opacity-50"
          >
            <RequestHeadersEditor
              headers={headers}
              onHeadersChange={(value) => {
                setHeaders(value);
                setStructuredConfig({
                  headers: normalizeRequestHeaders(value),
                });
              }}
            />
          </fieldset>

          {isOmp && (
            <div className="space-y-2">
              <Label htmlFor="omp-discovery-type">
                {t("omp.form.discoveryType")}
              </Label>
              <Select
                value={ompDiscoveryType || OMP_DISCOVERY_OFF}
                onValueChange={handleOmpDiscoveryChange}
                disabled={!isDraftReadable}
              >
                <SelectTrigger id="omp-discovery-type">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={OMP_DISCOVERY_OFF}>
                    {t("omp.form.discoveryOff")}
                  </SelectItem>
                  {OMP_DISCOVERY_TYPES.map(({ value, labelKey }) => (
                    <SelectItem key={value} value={value}>
                      {t(`omp.form.discoveryTypes.${labelKey}`)}
                    </SelectItem>
                  ))}
                  {ompDiscoveryType &&
                    !OMP_DISCOVERY_TYPES.some(
                      ({ value }) => value === ompDiscoveryType,
                    ) && (
                      <SelectItem value={ompDiscoveryType}>
                        {ompDiscoveryType}
                      </SelectItem>
                    )}
                </SelectContent>
              </Select>
              <p className="text-xs text-muted-foreground">
                {t("omp.form.discoveryHint")}
              </p>
            </div>
          )}
        </CollapsibleContent>
      </Collapsible>

      {isOmp ? (
        <NativeConfigEditor
          appId="omp"
          file="models.yml"
          id={CONFIG_FIELD}
          value={ompText}
          onChange={handleOmpTextChange}
          error={ompErrorMessage}
        />
      ) : (
        <div className="space-y-2">
          <Label>{t("pi.provider.rawJson")}</Label>
          <p className="text-xs text-muted-foreground">
            {t("pi.provider.rawJsonHint")}
          </p>
          <JsonEditor
            id={CONFIG_FIELD}
            value={configText}
            onChange={updateFromJson}
            rows={14}
          />
          <FieldError field={CONFIG_FIELD} message={errorFor(CONFIG_FIELD)} />
        </div>
      )}

      {buttons}
    </form>
  );
}
