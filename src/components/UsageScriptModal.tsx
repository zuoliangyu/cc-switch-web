import { providerProxyUrl as getProviderProxyUrl } from "@/lib/proxyUrl";
import React, { useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Play,
  Wand2,
  Eye,
  EyeOff,
  Save,
} from "lucide-react";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { Provider, UsageScript, UsageData } from "@/types";
import { usageApi, settingsApi, type AppId } from "@/lib/api";
import { subscriptionApi } from "@/lib/api/subscription";
import {
  copilotCliSignedInAccount,
  copilotGetUsage,
  copilotGetUsageForAccount,
} from "@/lib/api/copilot";
import { isCopilotByok } from "@/config/copilotConfig";
import { useSettingsQuery } from "@/lib/query";
import { copilotQuotaQueryKey, toCopilotQuota } from "@/lib/query/copilot";
import { providerUsageKeys } from "@/lib/query/usage";
import { resolveManagedAccountId } from "@/lib/authBinding";
import {
  extractCodexBaseUrl,
  extractCodexExperimentalBearerToken,
} from "@/utils/codexConfigUtils";
import { appHas } from "@/config/appSpecs";
import { parseGrokBuildConfig } from "@/utils/grokBuildConfig";
import { resolveCodexOfficialIdentity } from "@/utils/providerCapabilities";
import JsonEditor from "./JsonEditor";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { FullScreenPanel } from "@/components/common/FullScreenPanel";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { cn } from "@/lib/utils";
import {
  TEMPLATE_TYPES,
  PROVIDER_TYPES,
  type TemplateType,
} from "@/config/constants";
import {
  CODING_PLAN_PROVIDERS,
  detectCodingPlanProvider,
  isMinimaxPaygKey,
} from "@/config/codingPlanProviders";
import { detectBalanceProvider } from "@/config/balanceProviders";
// MiniMax Admin Key 创建页，国内站与国际站账号不通用
const MINIMAX_ADMIN_KEY_URL_CN =
  "https://platform.minimax.cn/console/admin-keys";
const MINIMAX_ADMIN_KEY_URL_EN =
  "https://platform.minimax.io/console/admin-keys";

interface UsageScriptModalProps {
  provider: Provider;
  appId: AppId;
  isOpen: boolean;
  onClose: () => void;
  onSave: (script: UsageScript) => void;
}

// 生成预设模板的函数（支持国际化）
const generatePresetTemplates = (
  t: (key: string) => string,
): Record<string, string> => ({
  [TEMPLATE_TYPES.CUSTOM]: `({
  request: {
    url: "",
    method: "GET",
    headers: {}
  },
  extractor: function(response) {
    return {
      remaining: 0,
      unit: "USD"
    };
  }
})`,

  [TEMPLATE_TYPES.GENERAL]: `({
  request: {
    url: "{{baseUrl}}/user/balance",
    method: "GET",
    headers: {
      "Authorization": "Bearer {{apiKey}}",
      "User-Agent": "cc-switch/1.0"
    }
  },
  extractor: function(response) {
    return {
      isValid: response.is_active || true,
      remaining: response.balance,
      unit: "USD"
    };
  }
})`,

  [TEMPLATE_TYPES.NEW_API]: `({
  request: {
    url: "{{baseUrl}}/api/user/self",
    method: "GET",
    headers: {
      "Content-Type": "application/json",
      "Authorization": "Bearer {{accessToken}}",
      "New-Api-User": "{{userId}}"
    },
  },
  extractor: function (response) {
    if (response.success && response.data) {
      return {
        planName: response.data.group || "${t("usageScript.defaultPlan")}",
        remaining: response.data.quota / 500000,
        used: response.data.used_quota / 500000,
        total: (response.data.quota + response.data.used_quota) / 500000,
        unit: "USD",
      };
    }
    return {
      isValid: false,
      invalidMessage: response.message || "${t("usageScript.queryFailedMessage")}"
    };
  },
})`,

  // Sub2API 的 /v1/usage 用 API Key 认证；供应商地址带不带 /v1 都能拼出同一个地址。
  // 订阅分组不限量时 remaining 为 -1，不当作余额显示
  [TEMPLATE_TYPES.SUB2API]: `({
  request: {
    url: "{{baseUrl}}".replace(/\\/+$/, "").replace(/\\/v1$/, "") + "/v1/usage",
    method: "GET",
    headers: {
      "Authorization": "Bearer {{apiKey}}",
      "User-Agent": "cc-switch/1.0"
    }
  },
  extractor: function (response) {
    var quota = response.quota || {};
    var result = {
      isValid: response.isValid !== false,
      unit: response.unit || quota.unit || "USD"
    };
    if (typeof response.planName === "string") result.planName = response.planName;
    if (typeof response.remaining === "number" && response.remaining >= 0) {
      result.remaining = response.remaining;
    }
    if (quota.limit > 0) {
      result.used = quota.used;
      result.total = quota.limit;
    }
    if (!result.isValid) {
      result.invalidMessage = response.status
        ? String(response.status)
        : "${t("usageScript.queryFailedMessage")}";
    }
    return result;
  },
})`,

  // GitHub Copilot 模板不需要脚本，使用专用 API
  [TEMPLATE_TYPES.GITHUB_COPILOT]: "",

  // Coding Plan 模板不需要脚本，使用专用 Rust 查询
  [TEMPLATE_TYPES.TOKEN_PLAN]: "",

  // 官方余额查询模板不需要脚本，使用专用 Rust 查询
  [TEMPLATE_TYPES.BALANCE]: "",

  // 托管 Codex 账号使用 OAuth 凭据查询官方订阅额度
  [TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION]: "",
});

// 模板名称国际化键映射
const TEMPLATE_NAME_KEYS: Record<string, string> = {
  [TEMPLATE_TYPES.CUSTOM]: "usageScript.templateCustom",
  [TEMPLATE_TYPES.GENERAL]: "usageScript.templateGeneral",
  [TEMPLATE_TYPES.NEW_API]: "usageScript.templateNewAPI",
  [TEMPLATE_TYPES.SUB2API]: "usageScript.templateSub2API",
  [TEMPLATE_TYPES.GITHUB_COPILOT]: "usageScript.templateCopilot",
  [TEMPLATE_TYPES.TOKEN_PLAN]: "usageScript.templateTokenPlan",
  [TEMPLATE_TYPES.BALANCE]: "usageScript.templateBalance",
  [TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION]:
    "usageScript.templateOfficialSubscription",
};

const TOKEN_PLAN_PROVIDERS = CODING_PLAN_PROVIDERS;

function detectTokenPlanProvider(baseUrl: string | undefined): string | null {
  return detectCodingPlanProvider(baseUrl);
}

/**
 * 带官方订阅额度能力的官方卡（同 ProviderCard 的 supportsOfficialSubscription）：用量查询只有
 * 官方订阅额度一种模板。grokbuild 只认 category === "official"（官方态在后端按 TOML 判定）。
 */
function isOfficialSubscriptionProvider(provider: Provider, appId: AppId) {
  if (!appHas(appId, "officialSubscription")) return false;
  if (provider.category === "official") return true;

  const config = provider.settingsConfig as Record<string, any>;
  if (appId === "claude") {
    const baseUrl = config?.env?.ANTHROPIC_BASE_URL;
    return !baseUrl || (typeof baseUrl === "string" && baseUrl.trim() === "");
  }
  if (appId === "codex") {
    const apiKey = config?.auth?.OPENAI_API_KEY;
    const bearerToken =
      typeof config?.config === "string"
        ? extractCodexExperimentalBearerToken(config.config)
        : undefined;
    return (
      !bearerToken &&
      (!apiKey || (typeof apiKey === "string" && apiKey.trim() === ""))
    );
  }
  if (appId === "gemini") {
    const env = config?.env || {};
    const apiKey = env.GEMINI_API_KEY;
    const baseUrl = env.GOOGLE_GEMINI_BASE_URL;
    return (
      (!apiKey || (typeof apiKey === "string" && apiKey.trim() === "")) &&
      (!baseUrl || (typeof baseUrl === "string" && baseUrl.trim() === ""))
    );
  }
  return false;
}

const UsageScriptModal: React.FC<UsageScriptModalProps> = ({
  provider,
  appId,
  isOpen,
  onClose,
  onSave,
}) => {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: settingsData } = useSettingsQuery();
  const [showUsageConfirm, setShowUsageConfirm] = useState(false);

  // 生成带国际化的预设模板
  const PRESET_TEMPLATES = generatePresetTemplates(t);

  // 供应商级代理：官方供应商只走全局代理（与后端 `Provider::proxy_url` 一致）
  const providerProxyUrl =
    provider.category === "official"
      ? undefined
      : getProviderProxyUrl(provider.meta) || undefined;

  // 从 provider 的 settingsConfig 中提取 API Key 和 Base URL
  const readProviderCredentials = (): {
    apiKey: string | undefined;
    baseUrl: string | undefined;
  } => {
    try {
      const config = provider.settingsConfig;
      if (!config) return { apiKey: undefined, baseUrl: undefined };

      // 处理不同应用的配置格式
      if (appId === "claude" || appId === "claude-desktop") {
        // Claude / Claude Desktop: { env: { ANTHROPIC_AUTH_TOKEN | ANTHROPIC_API_KEY, ANTHROPIC_BASE_URL } }
        const env = (config as any).env || {};
        // Key 的兜底顺序与后端 Provider::resolve_usage_credentials 一致
        return {
          apiKey:
            env.ANTHROPIC_AUTH_TOKEN ||
            env.ANTHROPIC_API_KEY ||
            env.OPENROUTER_API_KEY ||
            env.GOOGLE_API_KEY,
          baseUrl: env.ANTHROPIC_BASE_URL,
        };
      } else if (appId === "codex") {
        // Codex: { auth: { OPENAI_API_KEY }, config: TOML string with base_url }
        const auth = (config as any).auth || {};
        const configToml = (config as any).config || "";
        return {
          apiKey: auth.OPENAI_API_KEY,
          baseUrl: extractCodexBaseUrl(configToml),
        };
      } else if (appId === "gemini" || appId === "agy") {
        // Gemini / Antigravity: { env: { GEMINI_API_KEY, GOOGLE_GEMINI_BASE_URL } }
        const env = (config as any).env || {};
        return {
          apiKey: env.GEMINI_API_KEY || env.GOOGLE_API_KEY,
          baseUrl: env.GOOGLE_GEMINI_BASE_URL,
        };
      } else if (appId === "grokbuild") {
        const grokConfig = parseGrokBuildConfig(
          (config as any).config,
          provider.name,
        );
        return {
          apiKey: grokConfig.apiKey,
          baseUrl: grokConfig.baseUrl,
        };
      } else if (appId === "hermes") {
        // Hermes: settingsConfig 顶层扁平（snake_case，对应 config.yaml）
        return {
          apiKey: (config as any).api_key,
          baseUrl: (config as any).base_url,
        };
      } else if (appId === "kimi") {
        // Kimi Code: 凭据在 provider.{base_url, api_key}（snake_case，对应 config.toml）
        const kimiProvider = (config as any).provider || {};
        return {
          apiKey: kimiProvider.api_key,
          baseUrl: kimiProvider.base_url,
        };
      } else if (appId === "workbuddy") {
        // WorkBuddy models.json: shared url / apiKey, or the first model's overrides.
        // url is the full chat/completions endpoint, same trim as the backend resolver.
        const root = config as any;
        const firstModel = Array.isArray(root.models)
          ? root.models[0]
          : undefined;
        const url: string | undefined = root.url || firstModel?.url;
        return {
          apiKey: root.apiKey || firstModel?.apiKey,
          baseUrl: url?.replace(/\/+$/, "").replace(/\/chat\/completions$/, ""),
        };
      } else if (appId === "codebuddy") {
        // CodeBuddy models.json entry: url is the full chat/completions endpoint,
        // same trim as the backend resolver.
        const root = config as any;
        const url: string | undefined = root.url;
        return {
          apiKey: root.apiKey,
          baseUrl: url?.replace(/\/+$/, "").replace(/\/chat\/completions$/, ""),
        };
      } else if (appId === "openclaw" || appId === "qoder") {
        // OpenClaw / Qoder: settingsConfig 顶层扁平（camelCase，对应 openclaw.json / Qoder settings.json）
        return {
          apiKey: (config as any).apiKey,
          baseUrl: (config as any).baseUrl,
        };
      } else if (appId === "pi" || appId === "omp" || appId === "stepcode") {
        // Pi / Oh My Pi / Step Code: provider values are camelCase; a model may override baseUrl.
        const root = config as any;
        const firstModel = Array.isArray(root.models)
          ? root.models[0]
          : undefined;
        return {
          apiKey: root.apiKey,
          baseUrl: firstModel?.baseUrl || root.baseUrl,
        };
      } else if (
        appId === "opencode" ||
        appId === "dsh" ||
        appId === "mcode" ||
        appId === "zcode"
      ) {
        // OpenCode / DeepSeek Harness / MiniMax Code / ZCode: 凭据嵌在 options.{baseURL, apiKey}
        const options = (config as any).options || {};
        return {
          apiKey: options.apiKey,
          baseUrl: options.baseURL,
        };
      }
      return { apiKey: undefined, baseUrl: undefined };
    } catch (error) {
      console.error("Failed to extract provider credentials:", error);
      return { apiKey: undefined, baseUrl: undefined };
    }
  };
  // 去掉末尾斜杠，与后端 resolve_usage_credentials 一致：哪条路径查询都不会拼出
  // `{{baseUrl}}//path`
  const getProviderCredentials = () => {
    const raw = readProviderCredentials();
    return {
      apiKey: raw.apiKey,
      baseUrl:
        typeof raw.baseUrl === "string"
          ? raw.baseUrl.replace(/\/+$/, "")
          : raw.baseUrl,
    };
  };

  const providerCredentials = getProviderCredentials();
  const balanceProvider = detectBalanceProvider(providerCredentials.baseUrl);
  const isBoundCodexOfficial =
    resolveCodexOfficialIdentity(appId, provider) === "managed_account";
  // 绑了授权中心账号的 Claude 官方卡：额度按这个号查（同 ProviderCard 的 claudeBoundAccountId）
  const claudeBoundAccountId =
    appId === "claude" && provider.category === "official"
      ? resolveManagedAccountId(provider.meta, "claude_official")?.trim() ||
        null
      : null;
  // 绑了授权中心 xAI 账号的 Grok 官方卡：额度按这个号查（同 ProviderCard 的 grokBoundAccountId）
  const grokBoundAccountId =
    appId === "grokbuild" && provider.category === "official"
      ? resolveManagedAccountId(
          provider.meta,
          PROVIDER_TYPES.XAI_OAUTH,
        )?.trim() || null
      : null;
  // 绑了账号的官方卡（Codex / Claude / Grok）没保存过开关时默认开
  const isBoundOfficial =
    isBoundCodexOfficial ||
    Boolean(claudeBoundAccountId) ||
    Boolean(grokBoundAccountId);
  // 带官方订阅额度能力的官方卡只用官方订阅额度模板（绑号卡也在内）
  const isOfficialSubscription =
    isBoundOfficial || isOfficialSubscriptionProvider(provider, appId);
  // Copilot CLI 官方卡：只有 Copilot 额度一种查询；没设置过时，绑了授权中心账号的卡默认打开
  // （和卡片上的显示一致）。
  const isCopilotCliOfficial =
    appId === "copilot" && !isCopilotByok(provider.settingsConfig);
  const copilotBoundAccountId = resolveManagedAccountId(
    provider.meta,
    PROVIDER_TYPES.GITHUB_COPILOT,
  );

  const [script, setScript] = useState<UsageScript>(() => {
    const savedScript = provider.meta?.usage_script;
    if (isCopilotCliOfficial) {
      return {
        language: "javascript",
        code: "",
        timeout: 10,
        autoQueryInterval: 5,
        ...savedScript,
        templateType: TEMPLATE_TYPES.GITHUB_COPILOT,
        enabled: savedScript?.enabled ?? Boolean(copilotBoundAccountId),
      };
    }
    if (isOfficialSubscription) {
      // 绑号卡按保存的开关（没存过默认开）；没绑号的官方卡与卡片一致（同上游）：只有存了官方
      // 订阅模板且开着才算开，没配置过或存的是别的模板都算关
      const savedOfficial =
        savedScript?.templateType === TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION
          ? savedScript
          : undefined;
      if (appId === "agy") {
        // 与卡片一致：没配置过默认查额度；每次查询都要冷启 agy，所以默认不定时查（间隔 0），
        // 免得打开弹窗原样保存就开始轮询
        return {
          enabled: savedScript ? (savedOfficial?.enabled ?? false) : true,
          language: "javascript",
          code: "",
          timeout: savedScript?.timeout ?? 10,
          autoQueryInterval:
            savedOfficial?.autoQueryInterval ??
            savedOfficial?.autoIntervalMinutes ??
            0,
          templateType: TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION,
        };
      }
      return {
        enabled: isBoundOfficial
          ? (savedScript?.enabled ?? true)
          : (savedOfficial?.enabled ?? false),
        language: "javascript",
        code: "",
        timeout: savedScript?.timeout ?? 10,
        autoQueryInterval: isBoundOfficial
          ? (savedScript?.autoQueryInterval ?? 5)
          : (savedOfficial?.autoQueryInterval ?? 5),
        templateType: TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION,
      };
    }
    if (savedScript) {
      if (
        savedScript.templateType === TEMPLATE_TYPES.TOKEN_PLAN &&
        !savedScript.codingPlanProvider
      ) {
        return {
          ...savedScript,
          codingPlanProvider:
            detectTokenPlanProvider(providerCredentials.baseUrl) || "kimi",
        };
      }
      return savedScript;
    }

    const autoDetected = detectTokenPlanProvider(providerCredentials.baseUrl);
    if (autoDetected) {
      return {
        enabled: false,
        language: "javascript" as const,
        code: "",
        timeout: 10,
        autoQueryInterval: 5,
        codingPlanProvider: autoDetected,
      };
    }

    if (detectBalanceProvider(providerCredentials.baseUrl)) {
      return {
        enabled: false,
        language: "javascript" as const,
        code: "",
        timeout: 10,
        autoQueryInterval: 5,
      };
    }

    return {
      enabled: false,
      language: "javascript" as const,
      code: PRESET_TEMPLATES[TEMPLATE_TYPES.GENERAL],
      timeout: 10,
      autoQueryInterval: 5,
    };
  });

  const [testing, setTesting] = useState(false);

  // 🔧 失焦时的验证（严格）- 仅确保有效整数
  const validateTimeout = (value: string): number => {
    const num = Number(value);
    if (isNaN(num) || value.trim() === "") {
      return 10;
    }
    if (!Number.isInteger(num)) {
      toast.warning(
        t("usageScript.timeoutMustBeInteger") || "超时时间必须为整数",
      );
    }
    if (num < 0) {
      toast.error(
        t("usageScript.timeoutCannotBeNegative") || "超时时间不能为负数",
      );
      return 10;
    }
    return Math.floor(num);
  };

  // 🔧 失焦时的验证（严格）- 自动查询间隔
  const validateAndClampInterval = (value: string): number => {
    const num = Number(value);
    if (isNaN(num) || value.trim() === "") {
      return 0;
    }
    if (!Number.isInteger(num)) {
      toast.warning(
        t("usageScript.intervalMustBeInteger") || "自动查询间隔必须为整数",
      );
    }
    if (num < 0) {
      toast.error(
        t("usageScript.intervalCannotBeNegative") || "自动查询间隔不能为负数",
      );
      return 0;
    }
    const clamped = Math.max(0, Math.min(1440, Math.floor(num)));
    if (clamped !== num && num > 0) {
      toast.info(
        t("usageScript.intervalAdjusted", { value: clamped }) ||
          `自动查询间隔已调整为 ${clamped} 分钟`,
      );
    }
    return clamped;
  };

  const [selectedTemplate, setSelectedTemplate] = useState<string | null>(
    () => {
      const existingScript = provider.meta?.usage_script;
      // Copilot 供应商默认使用 Copilot 模板
      if (
        isCopilotCliOfficial ||
        provider.meta?.providerType === PROVIDER_TYPES.GITHUB_COPILOT
      ) {
        return TEMPLATE_TYPES.GITHUB_COPILOT;
      }
      if (isOfficialSubscription) {
        return TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION;
      }
      // 优先使用保存的 templateType
      if (existingScript?.templateType) {
        return existingScript.templateType as string;
      }
      // 向后兼容：根据字段推断模板类型
      // 检测 NEW_API 模板（有 accessToken 或 userId）
      if (existingScript?.accessToken || existingScript?.userId) {
        return TEMPLATE_TYPES.NEW_API;
      }
      // 检测 GENERAL 模板（有 apiKey 或 baseUrl）
      if (existingScript?.apiKey || existingScript?.baseUrl) {
        return TEMPLATE_TYPES.GENERAL;
      }
      if (detectTokenPlanProvider(providerCredentials.baseUrl)) {
        return TEMPLATE_TYPES.TOKEN_PLAN;
      }
      if (detectBalanceProvider(providerCredentials.baseUrl)) {
        return TEMPLATE_TYPES.BALANCE;
      }
      return TEMPLATE_TYPES.GENERAL;
    },
  );

  // MiniMax 按量付费：查的是余额，要另填 Admin Key（存 accessToken）。套餐模板下只有
  // 按量 Key 走这条，与后端 query_coding_plan 的分流一致。
  const isMinimax = balanceProvider?.id === "minimax";
  const usesMinimaxAdminKey =
    isMinimax &&
    (selectedTemplate === TEMPLATE_TYPES.BALANCE ||
      (selectedTemplate === TEMPLATE_TYPES.TOKEN_PLAN &&
        script.codingPlanProvider === "minimax" &&
        isMinimaxPaygKey(providerCredentials.apiKey)));
  const minimaxAdminKeyUrl = /minimax\.io/i.test(
    providerCredentials.baseUrl ?? "",
  )
    ? MINIMAX_ADMIN_KEY_URL_EN
    : MINIMAX_ADMIN_KEY_URL_CN;

  // 脚本说明默认收起，只有「自定义」模板（要自己从头写）默认展开；手动点过之后以手动为准
  const [scriptHelpToggled, setScriptHelpToggled] = useState<boolean | null>(
    null,
  );
  const scriptHelpOpen =
    scriptHelpToggled ?? selectedTemplate === TEMPLATE_TYPES.CUSTOM;
  const [showApiKey, setShowApiKey] = useState(false);
  const [showAccessToken, setShowAccessToken] = useState(false);

  const handleEnableToggle = (checked: boolean) => {
    if (checked && !settingsData?.usageConfirmed) {
      setShowUsageConfirm(true);
    } else {
      setScript({ ...script, enabled: checked });
    }
  };

  const handleUsageConfirm = async () => {
    setShowUsageConfirm(false);
    try {
      if (settingsData) {
        const { webdavSync: _, ...rest } = settingsData;
        await settingsApi.save({ ...rest, usageConfirmed: true });
        await queryClient.invalidateQueries({ queryKey: ["settings"] });
      }
    } catch (error) {
      console.error("Failed to save usage confirmed:", error);
    }
    setScript({ ...script, enabled: true });
  };

  const handleSave = () => {
    if (
      selectedTemplate !== TEMPLATE_TYPES.GITHUB_COPILOT &&
      selectedTemplate !== TEMPLATE_TYPES.TOKEN_PLAN &&
      selectedTemplate !== TEMPLATE_TYPES.BALANCE &&
      selectedTemplate !== TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION
    ) {
      if (script.enabled && !script.code.trim()) {
        toast.error(t("usageScript.scriptEmpty"));
        return;
      }
      if (script.enabled && !script.code.includes("return")) {
        toast.error(t("usageScript.mustHaveReturn"), { duration: 5000 });
        return;
      }
    }
    // 保存时记录当前选择的模板类型。数值再归整一次：已存的配置可能缺值，或带小数、负数、
    // 超上限的值，后端按无符号整数解析会整份拒收。缺间隔按输入框显示的 0 保存
    const scriptWithTemplate = {
      ...script,
      timeout:
        script.timeout == null ? 10 : validateTimeout(String(script.timeout)),
      autoQueryInterval: validateAndClampInterval(
        String(script.autoQueryInterval ?? script.autoIntervalMinutes ?? 0),
      ),
      templateType: (selectedTemplate ?? undefined) as TemplateType | undefined,
    };
    onSave(scriptWithTemplate);
    onClose();
  };

  const handleTest = async () => {
    setTesting(true);
    try {
      if (selectedTemplate === TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION) {
        const accountId = isBoundCodexOfficial
          ? (resolveManagedAccountId(
              provider.meta,
              PROVIDER_TYPES.CODEX_OAUTH,
            ) ?? null)
          : null;
        // 没绑号的官方卡按 CLI 当前登录查（同卡片上的 SubscriptionQuotaFooter）
        const quota = isBoundCodexOfficial
          ? await subscriptionApi.getCodexOauthQuota(accountId)
          : claudeBoundAccountId
            ? await subscriptionApi.getClaudeAccountQuota(claudeBoundAccountId)
            : grokBoundAccountId
              ? await subscriptionApi.getXaiOauthQuota(grokBoundAccountId)
              : await subscriptionApi.getQuota(
                  appId,
                  appId === "agy" ? { force: true } : undefined,
                );
        if (quota.success && quota.tiers.length > 0) {
          const summary = quota.tiers
            .map((tier) => `${tier.name}: ${Math.round(tier.utilization)}%`)
            .join(", ");
          toast.success(`${t("usageScript.testSuccess")}${summary}`, {
            duration: 3000,
            closeButton: true,
          });
          queryClient.setQueryData(
            isBoundCodexOfficial
              ? ["codex_oauth", "quota", accountId ?? "default"]
              : claudeBoundAccountId
                ? ["claude_official", "quota", claudeBoundAccountId]
                : grokBoundAccountId
                  ? ["xai_oauth", "quota", grokBoundAccountId]
                  : ["subscription", "quota", appId],
            quota,
          );
        } else {
          toast.error(
            `${t("usageScript.testFailed")}: ${quota.error || t("endpointTest.noResult")}`,
            { duration: 5000 },
          );
        }
        return;
      }

      const scriptKey = providerUsageKeys.script(provider.id, appId);

      if (selectedTemplate === TEMPLATE_TYPES.BALANCE || usesMinimaxAdminKey) {
        const baseUrl = providerCredentials.baseUrl ?? "";
        const apiKey = usesMinimaxAdminKey
          ? (script.accessToken?.trim() ?? "")
          : (providerCredentials.apiKey ?? "");
        if (usesMinimaxAdminKey && !apiKey) {
          toast.error(t("usageScript.minimaxAdminKeyHint"), { duration: 5000 });
          return;
        }
        const result = await subscriptionApi.getBalance(
          baseUrl,
          apiKey,
          providerProxyUrl,
        );
        if (result.success && result.data && result.data.length > 0) {
          const summary = result.data
            .map((item) => {
              const name = item.planName ? `[${item.planName}] ` : "";
              return `${name}${t("usage.remaining")} ${item.remaining?.toFixed(2)} ${item.unit || ""}`;
            })
            .join(", ");
          toast.success(`${t("usageScript.testSuccess")}${summary}`, {
            duration: 3000,
            closeButton: true,
          });
          queryClient.setQueryData(scriptKey, result);
        } else {
          toast.error(
            `${t("usageScript.testFailed")}: ${result.error || t("endpointTest.noResult")}`,
            { duration: 5000 },
          );
        }
        return;
      }

      if (selectedTemplate === TEMPLATE_TYPES.TOKEN_PLAN) {
        const baseUrl = providerCredentials.baseUrl ?? "";
        const apiKey = providerCredentials.apiKey ?? "";
        const quota = await subscriptionApi.getCodingPlanQuota(
          baseUrl,
          apiKey,
          providerProxyUrl,
        );
        if (quota.success && quota.tiers.length > 0) {
          const summary = quota.tiers
            .map((tier) => `${tier.name}: ${Math.round(tier.utilization)}%`)
            .join(", ");
          toast.success(`${t("usageScript.testSuccess")}${summary}`, {
            duration: 3000,
            closeButton: true,
          });
          queryClient.setQueryData(scriptKey, {
            success: true,
            data: quota.tiers.map((tier) => ({
              planName: tier.name,
              remaining: 100 - tier.utilization,
              total: 100,
              used: tier.utilization,
              unit: "%",
            })),
          });
        } else {
          toast.error(
            `${t("usageScript.testFailed")}: ${quota.error || t("endpointTest.noResult")}`,
            { duration: 5000 },
          );
        }
        return;
      }

      // Copilot 模板使用专用 API
      if (selectedTemplate === TEMPLATE_TYPES.GITHUB_COPILOT) {
        let accountId = copilotBoundAccountId;
        if (isCopilotCliOfficial && !accountId) {
          // 没绑账号的 Copilot CLI 官方卡跟着 CLI 当前登录的账号查，和卡片一致。
          const signedIn = await copilotCliSignedInAccount();
          if (!signedIn?.accountId) {
            toast.error(
              signedIn
                ? t("copilot.quota.accountNotInAuthCenter", {
                    login: signedIn.login,
                  })
                : t("copilot.quota.notSignedIn"),
              { duration: 5000 },
            );
            return;
          }
          accountId = signedIn.accountId;
        }
        const usage = accountId
          ? await copilotGetUsageForAccount(accountId)
          : await copilotGetUsage();
        const premium = usage.quota_snapshots.premium_interactions;
        const summary = `[${usage.copilot_plan}] ${t("usage.remaining")} ${premium.remaining}/${premium.entitlement} (${t("usageScript.resetDate")}: ${usage.quota_reset_date})`;
        toast.success(`${t("usageScript.testSuccess")}${summary}`, {
          duration: 3000,
          closeButton: true,
        });
        queryClient.setQueryData(
          copilotQuotaQueryKey(accountId),
          toCopilotQuota(usage),
        );
        return;
      }

      const result = await usageApi.testScript(
        provider.id,
        appId,
        script.code,
        script.timeout,
        script.apiKey,
        script.baseUrl,
        script.accessToken,
        script.userId,
        (selectedTemplate ?? undefined) as TemplateType | undefined,
      );
      if (result.success && result.data && result.data.length > 0) {
        const summary = result.data
          .map((plan: UsageData) => {
            const planInfo = plan.planName ? `[${plan.planName}]` : "";
            return `${planInfo} ${t("usage.remaining")} ${plan.remaining} ${plan.unit}`;
          })
          .join(", ");
        toast.success(`${t("usageScript.testSuccess")}${summary}`, {
          duration: 3000,
          closeButton: true,
        });

        // 🔧 测试成功后，更新主界面列表的用量查询缓存
        queryClient.setQueryData(scriptKey, result);
      } else {
        toast.error(
          `${t("usageScript.testFailed")}: ${result.error || t("endpointTest.noResult")}`,
          {
            duration: 5000,
          },
        );
      }
    } catch (error: any) {
      toast.error(
        `${t("usageScript.testFailed")}: ${error?.message || t("common.unknown")}`,
        {
          duration: 5000,
        },
      );
    } finally {
      setTesting(false);
    }
  };

  const handleFormat = async () => {
    try {
      // Prettier 体积较大且只用于格式化脚本，按需加载，不进入首屏包
      const [prettier, parserBabel, pluginEstree] = await Promise.all([
        import("prettier/standalone"),
        import("prettier/parser-babel"),
        import("prettier/plugins/estree"),
      ]);
      const formatted = await prettier.format(script.code, {
        parser: "babel",
        plugins: [parserBabel as any, pluginEstree as any],
        semi: true,
        singleQuote: false,
        tabWidth: 2,
        printWidth: 80,
      });
      setScript({ ...script, code: formatted.trim() });
      toast.success(t("usageScript.formatSuccess"), {
        duration: 1000,
        closeButton: true,
      });
    } catch (error: any) {
      toast.error(
        `${t("usageScript.formatFailed")}: ${error?.message || t("jsonEditor.invalidJson")}`,
        {
          duration: 3000,
        },
      );
    }
  };

  const handleUsePreset = (presetName: string) => {
    const preset = PRESET_TEMPLATES[presetName];
    if (preset !== undefined) {
      if (presetName === TEMPLATE_TYPES.CUSTOM) {
        // 🔧 自定义模式：用户应该在脚本中直接写完整 URL 和凭证，而不是依赖变量替换
        // 这样可以避免同源检查导致的问题
        // 如果用户想使用变量，需要手动在配置中设置 baseUrl/apiKey
        setScript({
          ...script,
          code: preset,
          // 清除凭证，用户可选择手动输入或保持空
          apiKey: undefined,
          baseUrl: undefined,
          accessToken: undefined,
          userId: undefined,
        });
      } else if (
        presetName === TEMPLATE_TYPES.GENERAL ||
        presetName === TEMPLATE_TYPES.SUB2API
      ) {
        setScript({
          ...script,
          code: preset,
          accessToken: undefined,
          userId: undefined,
        });
      } else if (presetName === TEMPLATE_TYPES.NEW_API) {
        setScript({
          ...script,
          code: preset,
          apiKey: undefined,
        });
      } else if (presetName === TEMPLATE_TYPES.GITHUB_COPILOT) {
        // Copilot 模板不需要脚本和凭证，使用专用 API
        setScript({
          ...script,
          code: "",
          apiKey: undefined,
          baseUrl: undefined,
          accessToken: undefined,
          userId: undefined,
        });
      } else if (presetName === TEMPLATE_TYPES.TOKEN_PLAN) {
        const autoDetected = detectTokenPlanProvider(
          providerCredentials.baseUrl,
        );
        setScript({
          ...script,
          code: "",
          apiKey: undefined,
          baseUrl: undefined,
          accessToken: usesMinimaxAdminKey ? script.accessToken : undefined,
          userId: undefined,
          codingPlanProvider:
            script.codingPlanProvider || autoDetected || "kimi",
        });
      } else if (presetName === TEMPLATE_TYPES.BALANCE) {
        setScript({
          ...script,
          code: "",
          apiKey: undefined,
          baseUrl: undefined,
          accessToken: usesMinimaxAdminKey ? script.accessToken : undefined,
          userId: undefined,
        });
      } else if (presetName === TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION) {
        setScript({
          ...script,
          code: "",
          apiKey: undefined,
          baseUrl: undefined,
          accessToken: undefined,
          userId: undefined,
        });
      }
      setSelectedTemplate(presetName);
    }
  };

  const shouldShowCredentialsConfig =
    selectedTemplate === TEMPLATE_TYPES.GENERAL ||
    selectedTemplate === TEMPLATE_TYPES.SUB2API ||
    selectedTemplate === TEMPLATE_TYPES.NEW_API;

  const footer = (
    <>
      <div className="flex gap-2">
        <Button
          variant="secondary"
          size="sm"
          onClick={handleTest}
          disabled={!script.enabled || testing}
        >
          <Play size={14} className="mr-1" />
          {testing ? t("usageScript.testing") : t("usageScript.testScript")}
        </Button>
        <Button
          variant="outline"
          size="sm"
          onClick={handleFormat}
          disabled={!script.enabled}
          title={t("usageScript.format")}
        >
          <Wand2 size={14} className="mr-1" />
          {t("usageScript.format")}
        </Button>
      </div>

      <div className="flex gap-2">
        <Button
          variant="outline"
          onClick={onClose}
          className="border-border/20 hover:bg-accent hover:text-accent-foreground"
        >
          {t("common.cancel")}
        </Button>
        <Button
          onClick={handleSave}
          className="bg-primary text-primary-foreground hover:bg-primary/90"
        >
          <Save size={16} className="mr-2" />
          {t("usageScript.saveConfig")}
        </Button>
      </div>
    </>
  );

  return (
    <FullScreenPanel
      isOpen={isOpen}
      trackUnsavedChanges
      title={`${t("usageScript.title")} - ${provider.name}`}
      onClose={onClose}
      footer={footer}
    >
      <div className="glass rounded-xl border border-white/10 px-6 py-4 flex items-center justify-between gap-4">
        <p className="text-base font-medium leading-none text-foreground">
          {t("usageScript.enableUsageQuery")}
        </p>
        <Switch
          checked={script.enabled}
          onCheckedChange={handleEnableToggle}
          aria-label={t("usageScript.enableUsageQuery")}
        />
      </div>

      {script.enabled && (
        <div className="space-y-6">
          {/* 预设模板选择 */}
          <div className="space-y-4 glass rounded-xl border border-white/10 p-6">
            <Label className="text-base font-medium">
              {t("usageScript.presetTemplate")}
            </Label>
            <div className="flex gap-2 flex-wrap">
              {Object.keys(PRESET_TEMPLATES)
                .filter((name) => {
                  const isCopilotProvider =
                    isCopilotCliOfficial ||
                    provider.meta?.providerType === "github_copilot";
                  if (isCopilotProvider) {
                    return name === TEMPLATE_TYPES.GITHUB_COPILOT;
                  }
                  if (isOfficialSubscription) {
                    return name === TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION;
                  }
                  return (
                    name !== TEMPLATE_TYPES.GITHUB_COPILOT &&
                    name !== TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION
                  );
                })
                .map((name) => {
                  const isSelected = selectedTemplate === name;
                  return (
                    <Button
                      key={name}
                      type="button"
                      variant={isSelected ? "default" : "outline"}
                      size="sm"
                      className={cn(
                        "rounded-lg border",
                        isSelected
                          ? "shadow-sm"
                          : "bg-background text-muted-foreground hover:bg-accent hover:text-accent-foreground",
                      )}
                      onClick={() => handleUsePreset(name)}
                    >
                      {t(TEMPLATE_NAME_KEYS[name])}
                    </Button>
                  );
                })}
            </div>

            {/* 自定义模式：变量提示和具体值 */}
            {selectedTemplate === TEMPLATE_TYPES.CUSTOM && (
              <div className="space-y-2 border-t border-white/10 pt-3">
                <h4 className="text-sm font-medium text-foreground">
                  {t("usageScript.supportedVariables")}
                </h4>
                <div className="space-y-1 text-xs">
                  {/* baseUrl */}
                  <div className="flex items-center gap-2 py-1">
                    <code className="text-emerald-500 dark:text-emerald-400 font-mono shrink-0">
                      {"{{baseUrl}}"}
                    </code>
                    <span className="text-muted-foreground/50">=</span>
                    {providerCredentials.baseUrl ? (
                      <code className="text-foreground/70 break-all font-mono">
                        {providerCredentials.baseUrl}
                      </code>
                    ) : (
                      <span className="text-muted-foreground/50 italic">
                        {t("common.notSet") || "未设置"}
                      </span>
                    )}
                  </div>

                  {/* apiKey */}
                  <div className="flex items-center gap-2 py-1">
                    <code className="text-emerald-500 dark:text-emerald-400 font-mono shrink-0">
                      {"{{apiKey}}"}
                    </code>
                    <span className="text-muted-foreground/50">=</span>
                    {providerCredentials.apiKey ? (
                      <>
                        {showApiKey ? (
                          <code className="text-foreground/70 break-all font-mono">
                            {providerCredentials.apiKey}
                          </code>
                        ) : (
                          <code className="text-foreground/70 font-mono">
                            ••••••••
                          </code>
                        )}
                        <button
                          type="button"
                          onClick={() => setShowApiKey(!showApiKey)}
                          className="text-muted-foreground hover:text-foreground transition-colors ml-1"
                          aria-label={
                            showApiKey
                              ? t("apiKeyInput.hide")
                              : t("apiKeyInput.show")
                          }
                        >
                          {showApiKey ? (
                            <EyeOff size={12} />
                          ) : (
                            <Eye size={12} />
                          )}
                        </button>
                      </>
                    ) : (
                      <span className="text-muted-foreground/50 italic">
                        {t("common.notSet") || "未设置"}
                      </span>
                    )}
                  </div>
                </div>
              </div>
            )}

            {/* Copilot 模式：自动认证提示 */}
            {selectedTemplate === TEMPLATE_TYPES.GITHUB_COPILOT && (
              <div className="space-y-2 border-t border-white/10 pt-3">
                <p className="text-sm text-muted-foreground">
                  {t("usageScript.copilotAutoAuth")}
                </p>
              </div>
            )}

            {selectedTemplate === TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION && (
              <div className="space-y-2 border-t border-white/10 pt-3">
                <p className="text-sm text-muted-foreground">
                  {appId === "agy"
                    ? t("usageScript.officialSubscriptionHintAgy")
                    : t("usageScript.officialSubscriptionHint")}
                </p>
              </div>
            )}

            {selectedTemplate === TEMPLATE_TYPES.BALANCE && (
              <div className="space-y-3 border-t border-white/10 pt-3">
                {!usesMinimaxAdminKey && (
                  <p className="text-sm text-muted-foreground">
                    {t("usageScript.balanceHint")}
                  </p>
                )}
                <div className="flex gap-2 flex-wrap">
                  {balanceProvider && (
                    <span className="inline-flex items-center px-2.5 py-1 rounded-md bg-primary/10 text-primary text-xs font-medium">
                      {balanceProvider.label}
                    </span>
                  )}
                </div>
              </div>
            )}

            {selectedTemplate === TEMPLATE_TYPES.TOKEN_PLAN && (
              <div className="space-y-3 border-t border-white/10 pt-3">
                {!usesMinimaxAdminKey && (
                  <p className="text-sm text-muted-foreground">
                    {t("usageScript.tokenPlanHint")}
                  </p>
                )}
                <div className="flex gap-2 flex-wrap">
                  {TOKEN_PLAN_PROVIDERS.map((provider) => (
                    <Button
                      key={provider.id}
                      type="button"
                      variant={
                        script.codingPlanProvider === provider.id
                          ? "default"
                          : "outline"
                      }
                      size="sm"
                      className={cn(
                        "rounded-lg border",
                        script.codingPlanProvider === provider.id
                          ? "shadow-sm"
                          : "bg-background text-muted-foreground hover:bg-accent hover:text-accent-foreground",
                      )}
                      onClick={() =>
                        setScript({
                          ...script,
                          codingPlanProvider: provider.id,
                        })
                      }
                    >
                      {provider.label}
                    </Button>
                  ))}
                </div>
              </div>
            )}

            {/* 凭证配置 */}
            {shouldShowCredentialsConfig && (
              <div className="space-y-4">
                <div className="flex items-start justify-between">
                  <h4 className="text-sm font-medium text-foreground">
                    {t("usageScript.credentialsConfig")}
                  </h4>
                  {/* 通用 / Sub2API 的输入框占位符已经写了「留空则使用供应商的…」 */}
                  {selectedTemplate !== TEMPLATE_TYPES.GENERAL &&
                    selectedTemplate !== TEMPLATE_TYPES.SUB2API && (
                      <p className="text-xs text-muted-foreground">
                        {t("usageScript.credentialsHint")}
                      </p>
                    )}
                </div>

                <div className="grid gap-4 md:grid-cols-2">
                  {(selectedTemplate === TEMPLATE_TYPES.GENERAL ||
                    selectedTemplate === TEMPLATE_TYPES.SUB2API) && (
                    <>
                      <div className="space-y-2">
                        <Label htmlFor="usage-api-key">
                          API Key{" "}
                          <span className="text-xs text-muted-foreground font-normal">
                            ({t("usageScript.optional")})
                          </span>
                        </Label>
                        <div className="relative">
                          <Input
                            id="usage-api-key"
                            type={showApiKey ? "text" : "password"}
                            value={script.apiKey || ""}
                            onChange={(e) =>
                              setScript({ ...script, apiKey: e.target.value })
                            }
                            placeholder={t("usageScript.apiKeyPlaceholder")}
                            autoComplete="off"
                            className="border-white/10"
                          />
                          {script.apiKey && (
                            <button
                              type="button"
                              onClick={() => setShowApiKey(!showApiKey)}
                              className="absolute inset-y-0 right-0 flex items-center pr-3 text-muted-foreground hover:text-foreground transition-colors"
                              aria-label={
                                showApiKey
                                  ? t("apiKeyInput.hide")
                                  : t("apiKeyInput.show")
                              }
                            >
                              {showApiKey ? (
                                <EyeOff size={16} />
                              ) : (
                                <Eye size={16} />
                              )}
                            </button>
                          )}
                        </div>
                      </div>

                      <div className="space-y-2">
                        <Label htmlFor="usage-base-url">
                          {t("usageScript.baseUrl")}{" "}
                          <span className="text-xs text-muted-foreground font-normal">
                            ({t("usageScript.optional")})
                          </span>
                        </Label>
                        <Input
                          id="usage-base-url"
                          type="text"
                          value={script.baseUrl || ""}
                          onChange={(e) =>
                            setScript({ ...script, baseUrl: e.target.value })
                          }
                          placeholder={t("usageScript.baseUrlPlaceholder")}
                          autoComplete="off"
                          className="border-white/10"
                        />
                      </div>
                    </>
                  )}

                  {selectedTemplate === TEMPLATE_TYPES.NEW_API && (
                    <>
                      <div className="space-y-2">
                        <Label htmlFor="usage-newapi-base-url">
                          {t("usageScript.baseUrl")}
                        </Label>
                        <Input
                          id="usage-newapi-base-url"
                          type="text"
                          value={script.baseUrl || ""}
                          onChange={(e) =>
                            setScript({ ...script, baseUrl: e.target.value })
                          }
                          placeholder="https://api.newapi.com"
                          autoComplete="off"
                          className="border-white/10"
                        />
                      </div>

                      <div className="space-y-2">
                        <Label htmlFor="usage-access-token">
                          {t("usageScript.accessToken")}
                        </Label>
                        <div className="relative">
                          <Input
                            id="usage-access-token"
                            type={showAccessToken ? "text" : "password"}
                            value={script.accessToken || ""}
                            onChange={(e) =>
                              setScript({
                                ...script,
                                accessToken: e.target.value,
                              })
                            }
                            placeholder={t(
                              "usageScript.accessTokenPlaceholder",
                            )}
                            autoComplete="off"
                            className="border-white/10"
                          />
                          {script.accessToken && (
                            <button
                              type="button"
                              onClick={() =>
                                setShowAccessToken(!showAccessToken)
                              }
                              className="absolute inset-y-0 right-0 flex items-center pr-3 text-muted-foreground hover:text-foreground transition-colors"
                              aria-label={
                                showAccessToken
                                  ? t("apiKeyInput.hide")
                                  : t("apiKeyInput.show")
                              }
                            >
                              {showAccessToken ? (
                                <EyeOff size={16} />
                              ) : (
                                <Eye size={16} />
                              )}
                            </button>
                          )}
                        </div>
                      </div>

                      <div className="space-y-2">
                        <Label htmlFor="usage-user-id">
                          {t("usageScript.userId")}
                        </Label>
                        <Input
                          id="usage-user-id"
                          type="text"
                          value={script.userId || ""}
                          onChange={(e) =>
                            setScript({ ...script, userId: e.target.value })
                          }
                          placeholder={t("usageScript.userIdPlaceholder")}
                          autoComplete="off"
                          className="border-white/10"
                        />
                      </div>
                    </>
                  )}
                </div>
              </div>
            )}

            {/* MiniMax 按量付费：余额接口只认 Admin Key */}
            {usesMinimaxAdminKey && (
              <div className="space-y-4">
                <div>
                  <h4 className="text-sm font-medium text-foreground">
                    {t("usageScript.credentialsConfig")}
                  </h4>
                  <p className="text-xs text-muted-foreground mt-1 leading-relaxed">
                    {t("usageScript.minimaxAdminKeyHint")}
                  </p>
                  <p className="text-xs text-muted-foreground mt-1.5">
                    {t("usageScript.volcengineKeyConsoleLink")}{" "}
                    <button
                      type="button"
                      onClick={() =>
                        settingsApi.openExternal(minimaxAdminKeyUrl)
                      }
                      className="inline-flex items-center gap-1 text-foreground hover:text-foreground transition-colors break-all align-baseline underline-offset-2 hover:underline"
                    >
                      {minimaxAdminKeyUrl}
                      <ExternalLink size={12} className="shrink-0" />
                    </button>
                  </p>
                </div>

                <div className="space-y-2">
                  <Label htmlFor="usage-minimax-admin-key">
                    Admin Key{" "}
                    <span className="text-xs text-muted-foreground font-normal">
                      ({t("usageScript.optional")})
                    </span>
                  </Label>
                  <div className="relative">
                    <Input
                      id="usage-minimax-admin-key"
                      type={showAccessToken ? "text" : "password"}
                      value={script.accessToken || ""}
                      onChange={(e) =>
                        setScript({ ...script, accessToken: e.target.value })
                      }
                      autoComplete="off"
                      className="border-white/10"
                    />
                    {script.accessToken && (
                      <button
                        type="button"
                        onClick={() => setShowAccessToken(!showAccessToken)}
                        className="absolute inset-y-0 right-0 flex items-center pr-3 text-muted-foreground hover:text-foreground transition-colors"
                        aria-label={
                          showAccessToken
                            ? t("apiKeyInput.hide")
                            : t("apiKeyInput.show")
                        }
                      >
                        {showAccessToken ? (
                          <EyeOff size={16} />
                        ) : (
                          <Eye size={16} />
                        )}
                      </button>
                    )}
                  </div>
                </div>
              </div>
            )}

            {/* 通用配置（始终显示） */}
            <div className="grid gap-4 md:grid-cols-2 pt-4 border-t border-white/10">
              {/* 超时时间 */}
              {selectedTemplate !== TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION && (
                <div className="space-y-2">
                  <Label htmlFor="usage-timeout">
                    {t("usageScript.timeoutSeconds")}
                  </Label>
                  <Input
                    id="usage-timeout"
                    type="number"
                    min={0}
                    value={script.timeout ?? 10}
                    onChange={(e) =>
                      setScript({
                        ...script,
                        timeout: validateTimeout(e.target.value),
                      })
                    }
                    onBlur={(e) =>
                      setScript({
                        ...script,
                        timeout: validateTimeout(e.target.value),
                      })
                    }
                    className="border-white/10"
                  />
                </div>
              )}

              {/* 自动查询间隔 */}
              <div className="space-y-2">
                <Label htmlFor="usage-interval">
                  {t("usageScript.autoIntervalMinutes")}
                </Label>
                <Input
                  id="usage-interval"
                  type="number"
                  min={0}
                  max={1440}
                  value={
                    script.autoQueryInterval ?? script.autoIntervalMinutes ?? 0
                  }
                  onChange={(e) =>
                    setScript({
                      ...script,
                      autoQueryInterval: validateAndClampInterval(
                        e.target.value,
                      ),
                    })
                  }
                  onBlur={(e) =>
                    setScript({
                      ...script,
                      autoQueryInterval: validateAndClampInterval(
                        e.target.value,
                      ),
                    })
                  }
                  className="border-white/10"
                />
              </div>
            </div>
          </div>

          {/* 提取器代码 - Copilot 模板不需要 */}
          {selectedTemplate !== TEMPLATE_TYPES.GITHUB_COPILOT &&
            selectedTemplate !== TEMPLATE_TYPES.TOKEN_PLAN &&
            selectedTemplate !== TEMPLATE_TYPES.BALANCE &&
            selectedTemplate !== TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION && (
              <div className="space-y-4 glass rounded-xl border border-white/10 p-6">
                <div className="flex items-center justify-between">
                  <Label className="text-base font-medium">
                    {t("usageScript.extractorCode")}
                  </Label>
                  <div className="text-xs text-muted-foreground">
                    {t("usageScript.extractorHint")}
                  </div>
                </div>
                <JsonEditor
                  id="usage-code"
                  value={script.code || ""}
                  onChange={(value) => setScript({ ...script, code: value })}
                  height={480}
                  language="javascript"
                  showMinimap={false}
                />
              </div>
            )}

          {/* 帮助信息 - Copilot 模板不需要 */}
          {selectedTemplate !== TEMPLATE_TYPES.GITHUB_COPILOT &&
            selectedTemplate !== TEMPLATE_TYPES.TOKEN_PLAN &&
            selectedTemplate !== TEMPLATE_TYPES.BALANCE &&
            selectedTemplate !== TEMPLATE_TYPES.OFFICIAL_SUBSCRIPTION && (
              <Collapsible
                open={scriptHelpOpen}
                onOpenChange={setScriptHelpToggled}
                className="glass rounded-xl border border-white/10 px-6 py-3 text-sm text-foreground"
              >
                <CollapsibleTrigger asChild>
                  <Button
                    type="button"
                    variant={null}
                    size="sm"
                    className="h-8 w-full justify-start gap-1.5 px-0 text-sm font-medium text-foreground hover:opacity-70 active:scale-100"
                  >
                    {scriptHelpOpen ? (
                      <ChevronDown className="h-4 w-4" />
                    ) : (
                      <ChevronRight className="h-4 w-4" />
                    )}
                    {t("usageScript.scriptHelp")}
                  </Button>
                </CollapsibleTrigger>
                <CollapsibleContent className="space-y-3 pb-3 pt-2 text-xs">
                  <div>
                    <strong>{t("usageScript.configFormat")}</strong>
                    <pre className="mt-1 p-2 bg-black/20 text-foreground rounded border border-white/10 text-[10px] overflow-x-auto">
                      {`({
  request: {
    url: "{{baseUrl}}/api/usage",
    method: "POST",
    headers: {
      "Authorization": "Bearer {{apiKey}}",
      "User-Agent": "cc-switch/1.0"
    }
  },
  extractor: function(response) {
    return {
      isValid: !response.error,
      remaining: response.balance,
      unit: "USD"
    };
  }
})`}
                    </pre>
                  </div>

                  <div>
                    <strong>{t("usageScript.extractorFormat")}</strong>
                    <ul className="mt-1 space-y-0.5 ml-2">
                      <li>{t("usageScript.fieldIsValid")}</li>
                      <li>{t("usageScript.fieldInvalidMessage")}</li>
                      <li>{t("usageScript.fieldRemaining")}</li>
                      <li>{t("usageScript.fieldUnit")}</li>
                      <li>{t("usageScript.fieldPlanName")}</li>
                      <li>{t("usageScript.fieldTotal")}</li>
                      <li>{t("usageScript.fieldUsed")}</li>
                      <li>{t("usageScript.fieldExtra")}</li>
                    </ul>
                  </div>

                  <div className="text-muted-foreground">
                    <strong>{t("usageScript.tips")}</strong>
                    <ul className="mt-1 space-y-0.5 ml-2">
                      <li>
                        {t("usageScript.tip1", {
                          apiKey: "{{apiKey}}",
                          baseUrl: "{{baseUrl}}",
                        })}
                      </li>
                      <li>{t("usageScript.tip2")}</li>
                      <li>{t("usageScript.tip3")}</li>
                    </ul>
                  </div>
                </CollapsibleContent>
              </Collapsible>
            )}
        </div>
      )}

      <ConfirmDialog
        isOpen={showUsageConfirm}
        variant="info"
        title={t("confirm.usage.title")}
        message={t("confirm.usage.message")}
        confirmText={t("confirm.usage.confirm")}
        onConfirm={() => void handleUsageConfirm()}
        onCancel={() => setShowUsageConfirm(false)}
      />
    </FullScreenPanel>
  );
};

export default UsageScriptModal;
