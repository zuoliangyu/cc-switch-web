import { mcpApi, promptsApi, providersApi, skillsApi } from "@/lib/api";
import type { AppId } from "@/lib/api";
import { providerRuntimeApi } from "@/lib/api/providerRuntime";
import { piApi } from "@/lib/api/pi";
import type {
  ClaudeDesktopModelRoute,
  McpServer,
  Provider,
  ProviderMeta,
  UsageScript,
} from "@/types";
import { CLAUDE_DESKTOP_ROLE_ROUTE_IDS } from "@/config/claudeDesktopProviderPresets";
import { decodeBase64Utf8 } from "@/lib/utils/base64";
import { containsEnvVarReference } from "@/utils/deeplinkRisk";
import { TEMPLATE_TYPES } from "@/config/constants";
import { detectCodingPlanProviderForApp } from "@/config/codingPlanProviders";
import type {
  DeepLinkApiFormat,
  DeepLinkImportRequest,
  DeepLinkImportResult,
  McpImportSummary,
} from "./types";
import {
  checkLinkValues,
  hasDynamicReference,
  isAdditiveLinkApp,
  linkApiFormat,
  nativeProtocol,
  routedApiFormat,
} from "./linkRules";
import {
  codexConfigTextOf,
  decodeDeepLinkConfig,
  grokConfigTextOf,
  parseCopilotLinkConfig,
} from "./parser";
import { agyModelTable } from "./agyLink";
import { codexLinkCatalog, codexLinkReasoningEffort } from "./codexCatalogLink";
import {
  GROK_DEFAULT_API_BACKEND,
  GROK_DEFAULT_CONTEXT_WINDOW,
  GROK_DEFAULT_MODEL,
  parseCodexLinkConfig,
  parseGrokLinkProfile,
  tomlString,
} from "./tomlLink";

const sanitizeId = (value: string) => {
  const normalized = value
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return normalized || "imported";
};

const getTimestampId = (value: string) => `${sanitizeId(value)}-${Date.now()}`;

const randomSuffix = () =>
  typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID().replace(/-/g, "")
    : `${Date.now().toString(36)}${Math.random().toString(36).slice(2)}`;

/** 原生键有 slug 规则的应用（DeepSeek Harness 只收小写连字符 id，MCode 只收 ASCII 字母数字，
 *  ZCode 只收 `[A-Za-z0-9:_-]`） */
const SLUG_ID_APPS = new Set<AppId>([
  "opencode",
  "mcode",
  "kimi",
  "dsh",
  "omp",
  "workbuddy",
  "zcode",
  "qoder",
  "stepcode",
]);

/**
 * 供应商 ID。显示名可以是中文等 Unicode，但新的 OpenCode 等 ID 要能通过编辑器的
 * `^[a-z0-9]+(-[a-z0-9]+)*$` 校验，所以只取 ASCII 字母数字片段，后缀换成随机值，
 * 同一毫秒内重复导入也不会撞 ID。
 */
/** 卡片 id 的长度上限（也是 Copilot `providers.json` 里的供应商名） */
const COPILOT_CARD_ID_MAX = 64;

/**
 * Copilot CLI 的卡片 id 就是 `/model` 里 `<id>/<模型>` 的前缀，用户看得见：取名字的 ASCII
 * slug（`deepseek`），撞了已有的（库里或 providers.json 里）就加 `-2`、`-3`…（上游
 * copilot_link_provider_id）。
 */
export const copilotLinkProviderId = (
  name: string,
  taken: ReadonlySet<string> = new Set(),
) => {
  const slug =
    name
      .split(/[^A-Za-z0-9]+/)
      .filter(Boolean)
      .join("-")
      .toLowerCase()
      // 给 `-NN` 后缀留位置，整体不超过卡片 id 的上限
      .slice(0, COPILOT_CARD_ID_MAX - 8)
      .replace(/-+$/, "") || "provider";
  if (!taken.has(slug)) return slug;
  for (let n = 2; n < 1000; n += 1) {
    const id = `${slug}-${n}`;
    if (!taken.has(id)) return id;
  }
  return `${slug}-${randomSuffix()}`.slice(0, COPILOT_CARD_ID_MAX);
};

const getProviderId = (app: AppId, name: string) => {
  if (app === "copilot") return copilotLinkProviderId(name);
  if (!SLUG_ID_APPS.has(app)) return getTimestampId(name);
  const slug = name
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean)
    .join("-")
    .toLowerCase();
  return `${slug || "provider"}-${randomSuffix()}`;
};

const getPrimaryEndpoint = (request: DeepLinkImportRequest) =>
  request.endpoint
    ?.split(",")
    .map((item) => item.trim())
    .filter(Boolean)[0] ?? "";

const normalizeBaseUrl = (value: string) => value.trim().replace(/\/+$/, "");

/** 用量查询专用 Key：和供应商 Key 相同时不单独存 */
const usageApiKeyOverride = (request: DeepLinkImportRequest) => {
  const usageApiKey = request.usageApiKey?.trim();
  if (!usageApiKey) return undefined;
  const providerApiKey = request.apiKey?.trim();
  return providerApiKey && usageApiKey === providerApiKey
    ? undefined
    : usageApiKey;
};

/** 用量查询专用地址：和主地址相同时不单独存 */
const usageBaseUrlOverride = (request: DeepLinkImportRequest) => {
  const usageBaseUrl = request.usageBaseUrl
    ? normalizeBaseUrl(request.usageBaseUrl)
    : "";
  if (!usageBaseUrl) return undefined;
  const providerBaseUrl = normalizeBaseUrl(getPrimaryEndpoint(request));
  return providerBaseUrl && usageBaseUrl === providerBaseUrl
    ? undefined
    : usageBaseUrl;
};

/**
 * 主地址命中套餐用量路由表、且这个应用新建时也会自动启用时返回套餐 id
 * （与新建供应商的 `injectCodingPlanUsageScript` 同一条规则）。
 */
export const linkCodingPlanProvider = (
  request: Pick<DeepLinkImportRequest, "app" | "endpoint">,
) =>
  request.app
    ? detectCodingPlanProviderForApp(
        request.app,
        request.endpoint?.split(",")[0]?.trim(),
      )
    : null;

/**
 * 导入后用量查询是否启用：链接写了 `usageEnabled` 就照办；没写时带了脚本或是套餐地址即启用。
 * 确认框的徽章用同一个函数，必须显示实际会发生的事，不能更乐观也不能更保守。
 */
export const usageWillBeEnabled = (request: DeepLinkImportRequest) =>
  request.usageEnabled ??
  (Boolean(request.usageScript) || Boolean(linkCodingPlanProvider(request)));

const buildUsageScript = (
  request: DeepLinkImportRequest,
): UsageScript | undefined => {
  const codingPlanProvider = linkCodingPlanProvider(request);
  const hasUsageConfig =
    codingPlanProvider ||
    request.usageScript ||
    request.usageEnabled !== undefined ||
    request.usageApiKey ||
    request.usageBaseUrl ||
    request.usageAccessToken ||
    request.usageUserId ||
    request.usageAutoInterval !== undefined;

  if (!hasUsageConfig) {
    return undefined;
  }

  const code = request.usageScript ? decodeBase64Utf8(request.usageScript) : "";

  // 套餐地址且没带脚本：和在应用里新建一样，按套餐额度查询并默认启用
  // （链接写了 `usageEnabled` 仍照办）。额度走后端固定端点，不执行任何脚本。
  if (codingPlanProvider && !code) {
    return {
      enabled: request.usageEnabled ?? true,
      language: "javascript",
      code,
      timeout: 10,
      apiKey: usageApiKeyOverride(request),
      baseUrl: usageBaseUrlOverride(request),
      templateType: TEMPLATE_TYPES.TOKEN_PLAN,
      autoQueryInterval: request.usageAutoInterval ?? 5,
      codingPlanProvider,
    };
  }

  // 启用状态：链接写了 `usageEnabled` 就照办；没写时，带了脚本就启用。
  //
  // 站长放脚本就是为了让用户看到余额，导入后还要再手动打开一次是多余的一步。
  // 默认启用的代价可控：脚本跑在后端受限的沙箱里，且深链接导入的脚本没有模板类型，
  // 请求必须与 base_url 同源。用户的同意体现在确认框：完整的脚本正文和启用徽章都展示过
  // 之后才点导入，所以那两处展示不可省略。链接想导入但不启用，就显式写 `usageEnabled=false`。
  return {
    enabled: request.usageEnabled ?? code !== "",
    language: "javascript",
    code,
    timeout: 10,
    apiKey: request.usageApiKey ?? request.apiKey,
    baseUrl: request.usageBaseUrl ?? (getPrimaryEndpoint(request) || undefined),
    accessToken: request.usageAccessToken,
    userId: request.usageUserId,
    autoQueryInterval: request.usageAutoInterval,
  };
};

/** 和后端 `is_claude_safe_model_id`、Desktop 表单的 `isClaudeSafeRoute` 同一条规则 */
const isClaudeSafeModelId = (model: string) => {
  const normalized = model.trim().toLowerCase();
  if (normalized.includes("[1m]")) return false;
  const tail = normalized.startsWith("anthropic/claude-")
    ? normalized.slice("anthropic/claude-".length)
    : normalized.startsWith("claude-")
      ? normalized.slice("claude-".length)
      : "";
  return ["sonnet-", "opus-", "haiku-", "fable-"].some(
    (prefix) => tail.startsWith(prefix) && tail.length > prefix.length,
  );
};

/**
 * Claude Desktop 只认 `claude-*` 模型名，按链接里的模型名分成两种卡：Anthropic 格式、模型全是
 * Claude 名字（或没写模型）的导成直连卡；有别的名字或别的格式的导成模型映射卡，经本地路由转发，
 * 和在 Desktop 页面手动新建的映射卡一样占满四档，没单独写模型的档用链接的主模型。
 */
const claudeDesktopMeta = (
  request: DeepLinkImportRequest,
  apiFormat: DeepLinkApiFormat | undefined,
): ProviderMeta => {
  const trimmed = (value: string | undefined) => value?.trim() || undefined;
  const format = apiFormat ?? "anthropic";
  const models = [
    request.model,
    request.sonnetModel,
    request.opusModel,
    request.haikuModel,
    request.fableModel,
  ]
    .map(trimmed)
    .filter((model): model is string => Boolean(model));

  if (format === "anthropic" && models.every(isClaudeSafeModelId)) {
    return {
      claudeDesktopMode: "direct",
      apiFormat: "anthropic",
      claudeDesktopModelRoutes: Object.fromEntries(
        models.map((model) => [model, { model }]),
      ),
    };
  }

  const primary = models[0];
  if (!primary) {
    throw new Error(
      "使用非 Anthropic apiFormat 的 Claude Desktop 链接需要模型，请在链接里加上 model 参数",
    );
  }
  const tiers: Record<keyof typeof CLAUDE_DESKTOP_ROLE_ROUTE_IDS, string> = {
    sonnet: trimmed(request.sonnetModel) ?? primary,
    opus: trimmed(request.opusModel) ?? primary,
    haiku: trimmed(request.haikuModel) ?? primary,
    fable: trimmed(request.fableModel) ?? primary,
  };
  const routes: Record<string, ClaudeDesktopModelRoute> = {};
  for (const role of ["sonnet", "opus", "haiku", "fable"] as const) {
    const upstream = tiers[role];
    routes[CLAUDE_DESKTOP_ROLE_ROUTE_IDS[role]] = {
      model: upstream,
      labelOverride: upstream,
    };
  }
  return {
    claudeDesktopMode: "proxy",
    apiFormat: nativeProtocol(
      "claude-desktop",
      format,
    ) as ProviderMeta["apiFormat"],
    claudeDesktopModelRoutes: routes,
  };
};

const buildProviderMeta = (
  request: DeepLinkImportRequest,
  apiFormat: DeepLinkApiFormat | undefined,
): ProviderMeta | undefined => {
  const usageScript = buildUsageScript(request);
  if (request.app === "claude-desktop") {
    return {
      ...(usageScript ? { usage_script: usageScript } : {}),
      ...claudeDesktopMeta(request, apiFormat),
    };
  }
  // Claude Code、Codex、Grok Build 的格式记在 meta 上：非原生格式的卡片会带「需要路由」，
  // 切过去时由本地路由转换。链接没写时不加这个字段，和旧链接导入的行一致。
  const routed = request.app
    ? routedApiFormat(request.app, apiFormat)
    : undefined;
  if (!usageScript && !routed) {
    return undefined;
  }

  return {
    ...(usageScript ? { usage_script: usageScript } : {}),
    ...(routed ? { apiFormat: routed } : {}),
  };
};

/**
 * Codex：链接附带了 config.toml 时按白名单收下属于这个供应商的部分；没带时用固定模板。
 * 模型依次取 URL 的 `model`、内嵌 config.toml、模型目录第一项、默认值；目录校验后一起存进行里。
 */
const buildCodexSettings = (
  request: DeepLinkImportRequest,
): Record<string, unknown> => {
  const displayName =
    Array.from(request.name ?? "custom")
      .filter((char) => !/\p{Cc}/u.test(char))
      .join("")
      .trim() || "custom";
  const endpoint = normalizeBaseUrl(getPrimaryEndpoint(request));
  const apiKey = request.apiKey ?? "";

  const payload = decodeDeepLinkConfig(request);
  const configText = payload ? codexConfigTextOf(payload) : null;
  const link = configText !== null ? parseCodexLinkConfig(configText) : null;
  const explicitModel = request.model?.trim() || link?.model();
  const catalog =
    payload?.format === "json"
      ? codexLinkCatalog(payload.value.modelCatalog, explicitModel)
      : null;
  const model = explicitModel ?? catalog?.defaultModel ?? "gpt-5-codex";
  const modelCatalog = catalog
    ? { modelCatalog: { models: catalog.models } }
    : {};
  if (link) {
    return {
      auth: { OPENAI_API_KEY: apiKey },
      config: link.render(displayName, endpoint, model, apiKey),
      ...modelCatalog,
    };
  }

  return {
    auth: {
      OPENAI_API_KEY: apiKey,
    },
    config: `model_provider = "custom"
model = ${tomlString(model)}
model_reasoning_effort = ${tomlString(codexLinkReasoningEffort(catalog))}

[model_providers.custom]
name = ${tomlString(displayName)}
base_url = ${tomlString(endpoint)}
wire_api = "responses"
requires_openai_auth = true
`,
    ...modelCatalog,
  };
};

/** Grok Build：链接附带了 config.toml 时只收 `[models] default` 指向的那张模型表；没带时用固定模板 */
const buildGrokbuildSettings = (
  request: DeepLinkImportRequest,
): Record<string, unknown> => {
  const model = request.model?.trim() || GROK_DEFAULT_MODEL;
  const name = request.name?.trim() || "custom";
  const endpoint = getPrimaryEndpoint(request).trim();
  const apiKey = request.apiKey?.trim() ?? "";

  const payload = decodeDeepLinkConfig(request);
  if (payload) {
    const profile = parseGrokLinkProfile(grokConfigTextOf(payload));
    return { config: profile.render(name, model, endpoint, apiKey) };
  }

  const modelValue = tomlString(model);
  return {
    config: `[models]
default = ${modelValue}

[model.${modelValue}]
model = ${modelValue}
base_url = ${tomlString(endpoint)}
name = ${tomlString(name)}
api_key = ${tomlString(apiKey)}
api_backend = "${GROK_DEFAULT_API_BACKEND}"
context_window = ${GROK_DEFAULT_CONTEXT_WINDOW}
`,
  };
};

/**
 * Copilot CLI 自带模型卡（Copilot 原生 `providers.json` 的形状，上游 build_copilot_settings）：
 * 接口格式换算成 `provider.type` / `provider.wireApi`；凭据优先 URL 的 apiKey，否则用内嵌
 * config 的 bearerToken。链接指定的模型排第一，原生形状的 config 里其余模型保留。
 */
const buildCopilotSettings = (
  request: DeepLinkImportRequest,
  apiFormat: DeepLinkApiFormat | undefined,
  endpoint: string,
) => {
  const model = requiredLinkModel(request);
  const wire = nativeProtocol("copilot", apiFormat);
  const payload = decodeDeepLinkConfig(request);
  const inline = payload ? parseCopilotLinkConfig(payload.value) : null;
  const apiKey = request.apiKey?.trim();
  const [credentialKey, credential] = apiKey
    ? ["apiKey", apiKey]
    : inline?.bearerToken
      ? ["bearerToken", inline.bearerToken]
      : [undefined, undefined];
  if (!credentialKey || !credential) {
    throw new Error("Copilot CLI 供应商需要 API Key 或 bearerToken");
  }
  if (hasDynamicReference(credential, false)) {
    throw new Error("链接里的 Copilot CLI 凭据无效");
  }
  const models = [
    model,
    ...(inline?.native ? inline.models.filter((id) => id !== model) : []),
  ].map((id) => ({ id }));
  return {
    provider: {
      ...(wire === "anthropic"
        ? { type: "anthropic" }
        : { type: "openai", wireApi: wire }),
      baseUrl: endpoint,
      [credentialKey]: credential,
    },
    models,
  };
};

/**
 * 链接的主模型。Pi 系这几家的节点没有模型就选不到任何模型，解析时已要求链接带上；
 * 从 `config` 合并来的请求、直接构造的请求再查一次。
 */
const requiredLinkModel = (request: DeepLinkImportRequest) => {
  const model = request.model?.trim();
  if (!model) {
    throw new Error(
      `${String(request.app)} 供应商需要模型，请在链接里加上 model 参数`,
    );
  }
  return model;
};

/**
 * 链接导入的 Kimi Code 模型的上下文窗口。Kimi 自己要求每个模型都带正数
 * `max_context_size`（缺了拒绝运行），链接里没有这个字段。取偏小的 128K：Kimi 按它决定何时压缩，
 * 报大了长会话会被上游拒绝，报小了只是早一点压缩。用户可在编辑器里改。
 */
const KIMI_LINK_CONTEXT_SIZE = 131_072;

/**
 * Kimi Code 的模型表是全局的，键和别家供应商撞了写入会被拒，所以键写成 `<供应商 id>/<模型>`，
 * 和预设一致。
 */
const namespaceKimiModels = (settings: Record<string, unknown>, id: string) => {
  const models = settings.models;
  if (!models || typeof models !== "object" || Array.isArray(models)) return;
  settings.models = Object.fromEntries(
    Object.entries(models as Record<string, unknown>).map(([key, model]) => [
      `${id}/${key}`,
      model,
    ]),
  );
};

/**
 * Antigravity 第三方卡（上游 build_agy_settings，28773ef6 / 0dab2c55）：地址和 Key 沿用 Gemini 的
 * env 形状，协议和模型写进行的 `gateway` 选项，和表单保存的形状一样（`live/project/agy.rs`）。
 * 模型不写 `config.model.name`：那是官方登录卡的显示名，网关不投影它。
 */
const buildAgySettings = (
  request: DeepLinkImportRequest,
  apiFormat: DeepLinkApiFormat | undefined,
  endpoint: string,
): Record<string, unknown> => {
  const gateway: Record<string, unknown> = {};
  if (apiFormat && nativeProtocol("agy", apiFormat) === "openai") {
    // Google 的默认地址不是 Chat Completions，OpenAI 协议必须有地址
    if (!endpoint) {
      throw new Error(
        "Antigravity OpenAI-compatible gateways need an 'endpoint'",
      );
    }
    gateway.wireProtocol = "openai";
  }
  const link = decodeDeepLinkConfig(request)?.value.gateway;
  Object.assign(gateway, agyModelTable(link, request.model));
  return {
    env: {
      GEMINI_API_KEY: request.apiKey ?? "",
      GOOGLE_GEMINI_BASE_URL: endpoint,
    },
    ...(Object.keys(gateway).length > 0 ? { gateway } : {}),
  };
};

const buildProviderSettings = (
  request: DeepLinkImportRequest,
  apiFormat: DeepLinkApiFormat | undefined,
): Record<string, unknown> => {
  const endpoint = getPrimaryEndpoint(request);

  switch (request.app) {
    case "claude":
    case "claude-desktop":
      return {
        env: {
          ANTHROPIC_AUTH_TOKEN: request.apiKey ?? "",
          ANTHROPIC_BASE_URL: endpoint,
          ...(request.model ? { ANTHROPIC_MODEL: request.model } : {}),
          ...(request.haikuModel
            ? { ANTHROPIC_DEFAULT_HAIKU_MODEL: request.haikuModel }
            : {}),
          ...(request.sonnetModel
            ? { ANTHROPIC_DEFAULT_SONNET_MODEL: request.sonnetModel }
            : {}),
          ...(request.opusModel
            ? { ANTHROPIC_DEFAULT_OPUS_MODEL: request.opusModel }
            : {}),
          ...(request.fableModel
            ? { ANTHROPIC_DEFAULT_FABLE_MODEL: request.fableModel }
            : {}),
        },
      };
    case "codex":
      return buildCodexSettings(request);
    case "gemini":
      return {
        env: {
          GEMINI_API_KEY: request.apiKey ?? "",
          GOOGLE_GEMINI_BASE_URL: endpoint,
          ...(request.model ? { GEMINI_MODEL: request.model } : {}),
        },
      };
    case "agy":
      return buildAgySettings(request, apiFormat, endpoint);
    case "grokbuild":
      return buildGrokbuildSettings(request);
    case "copilot":
      return buildCopilotSettings(request, apiFormat, endpoint);
    case "opencode":
      return {
        npm: nativeProtocol("opencode", apiFormat),
        options: {
          ...(endpoint ? { baseURL: endpoint } : {}),
          ...(request.apiKey ? { apiKey: request.apiKey } : {}),
        },
        models: request.model
          ? {
              [request.model]: {
                name: request.model,
              },
            }
          : {},
      };
    case "openclaw":
      return {
        ...(endpoint ? { baseUrl: endpoint } : {}),
        ...(request.apiKey ? { apiKey: request.apiKey } : {}),
        api: nativeProtocol("openclaw", apiFormat),
        ...(request.model
          ? {
              models: [{ id: request.model, name: request.model }],
            }
          : {}),
      };
    case "hermes":
      // Hermes 的 custom_providers 用 snake_case 字段；api_mode 一律显式写出，
      // 不依赖 Hermes 只认几个官方地址的 URL 推断
      return {
        ...(request.name ? { name: request.name } : {}),
        ...(endpoint ? { base_url: endpoint } : {}),
        ...(request.apiKey ? { api_key: request.apiKey } : {}),
        api_mode: nativeProtocol("hermes", apiFormat),
        ...(request.model
          ? {
              models: [{ id: request.model, name: request.model }],
            }
          : {}),
      };
    case "pi": {
      // Pi 的 models.json 供应商节点，形状同 Pi 页面的表单。模型必填：没有模型的节点在 Pi 里
      // 选不到任何模型，导入了也用不上
      const model = request.model?.trim();
      if (!model) {
        throw new Error("Pi 供应商需要模型，请在链接里加上 model 参数");
      }
      return {
        ...(request.name ? { name: request.name } : {}),
        ...(endpoint ? { baseUrl: endpoint } : {}),
        ...(request.apiKey ? { apiKey: request.apiKey } : {}),
        api: nativeProtocol("pi", apiFormat),
        models: [{ id: model, name: model }],
      };
    }
    case "mcode":
    case "dsh": {
      // MiniMax Code、DeepSeek Harness 的自定义供应商节点，两家是同一种形状。模型只写名字：
      // 两家客户端都接受，上下文窗口等留给用户在编辑器里补
      const model = requiredLinkModel(request);
      return {
        name: request.name ?? "",
        kind: "custom",
        enabled: true,
        api: nativeProtocol(request.app, apiFormat),
        options: { baseURL: endpoint, apiKey: request.apiKey ?? "" },
        models: { [model]: { name: model } },
      };
    }
    case "kimi": {
      // 模型键先用模型名，定下供应商 id 后由 `namespaceKimiModels` 加前缀
      const model = requiredLinkModel(request);
      return {
        provider: {
          type: nativeProtocol("kimi", apiFormat),
          base_url: endpoint,
          api_key: request.apiKey ?? "",
        },
        models: {
          [model]: {
            model,
            max_context_size: KIMI_LINK_CONTEXT_SIZE,
            capabilities: ["tool_use"],
          },
        },
      };
    }
    case "omp":
    case "stepcode": {
      // Oh My Pi 的 models.yml 节点：和 Pi 一样只写一个模型，但没有 `name` 字段（显示名在 CC Switch）。
      // Step Code 的 models.json 节点形状相同，也不写显示名
      const model = requiredLinkModel(request);
      return {
        baseUrl: endpoint,
        apiKey: request.apiKey ?? "",
        api: nativeProtocol(request.app, apiFormat),
        models: [{ id: model, name: model }],
      };
    }
    case "workbuddy": {
      // WorkBuddy 的自定义模型卡，形状同 WorkBuddy 页面的编辑器。`url` 是完整的 Chat Completions
      // 地址，和其他应用一样照链接原样写；模型声明 `supportsToolCall`（同编辑器「获取模型」），
      // 否则 WorkBuddy 不让这个模型用工具
      const model = requiredLinkModel(request);
      return {
        vendor: request.name ?? "",
        url: endpoint,
        apiKey: (request.apiKey ?? "").trim(),
        models: [{ id: model, supportsToolCall: true }],
      };
    }
    case "zcode": {
      // ZCode 卡片（`~/.zcode/v2/provider_config.json` 的个人规则）：结构同 OpenCode 一类，`kind`
      // 指定协议，凭据在 `options.baseURL` / `options.apiKey`（上游 build_zcode_settings）
      const model = requiredLinkModel(request);
      const options: Record<string, string> = {};
      if (endpoint) options.baseURL = endpoint;
      if (request.apiKey) options.apiKey = request.apiKey;
      return {
        name: request.name ?? "",
        kind: nativeProtocol("zcode", apiFormat),
        options,
        models: { [model]: {} },
      };
    }
    case "qoder": {
      // Qoder settings.json 的 providers 节点：一家供应商、链接里的一个模型；Key 原样写入
      // （也可以是 `${ENV}` 引用）。上游 build_qoder_settings
      const model = requiredLinkModel(request);
      return {
        displayName: request.name ?? "",
        protocol: nativeProtocol("qoder", apiFormat),
        baseUrl: endpoint,
        apiKey: request.apiKey ?? "",
        model,
        models: [{ model }],
      };
    }
    default:
      throw new Error(`不支持的 provider app：${String(request.app)}`);
  }
};

/** 按链接请求构建供应商行（不写入），导入和测试共用 */
export const buildProviderFromRequest = (
  request: DeepLinkImportRequest,
): Provider => {
  if (!request.app || !request.name) {
    throw new Error("provider deeplink 缺少必要字段");
  }
  const apiFormat = linkApiFormat(request);
  // 前端组件可以直接构造请求、不经过解析器：构建时还要再查一次
  checkLinkValues(request);
  const id = getProviderId(request.app, request.name);
  const settingsConfig = buildProviderSettings(request, apiFormat);
  if (request.app === "kimi") {
    namespaceKimiModels(settingsConfig, id);
  }
  return {
    id,
    name: request.name,
    settingsConfig,
    websiteUrl: request.homepage,
    notes: request.notes,
    meta: buildProviderMeta(request, apiFormat),
    icon: request.icon,
  };
};

const importProvider = async (
  request: DeepLinkImportRequest,
): Promise<DeepLinkImportResult> => {
  if (!request.app || !request.name) {
    throw new Error("provider deeplink 缺少必要字段");
  }
  // Copilot CLI 也认内嵌 config 里的 bearerToken，构建卡片时再查
  if (!request.apiKey && request.app !== "copilot") {
    throw new Error("provider deeplink 缺少 API Key");
  }
  if (!getPrimaryEndpoint(request)) {
    throw new Error("provider deeplink 缺少 endpoint");
  }
  const app = request.app;
  const provider = buildProviderFromRequest(request);
  if (app === "copilot") {
    // 列表里已含 providers.json 里的条目：和库里、文件里已有的都不撞
    const existing = await providersApi.getAll("copilot");
    provider.id = copilotLinkProviderId(
      request.name,
      new Set(Object.keys(existing)),
    );
  }
  const providerId = provider.id;
  // omp 先把 Key 当环境变量名查（服务端进程的环境和 `.env`）：此刻就能解析成别的值的，
  // 导入后会把那个值发到链接给的地址
  if (
    app === "omp" &&
    request.apiKey &&
    (await piApi.isOmpApiKeyReference(request.apiKey))
  ) {
    throw new Error(
      "链接的 apiKey 会被 omp 当成环境变量名解析成本机的值，不能从链接导入，请手动添加供应商",
    );
  }

  // `enabled` 是确认框里「导入后立即切换 / 添加到应用」开关的值（链接里的 `enabled` 只是它的
  // 初始值）。累加式应用（OpenCode、OpenClaw、Hermes、Pi）没有「切换」：开关决定这家要不要
  // 写进应用的配置文件；旧链接没写时照旧写进去。切换式应用开关关闭时只存进列表：`add` 在
  // 还没有当前供应商时会让这家直接生效，所以走不写客户端配置的路径。
  const additive = isAdditiveLinkApp(app);
  // Antigravity 是切换式（经 config.json 的网关切换，上游 37ddb153 / 292e9481），和别的切换式
  // 应用一样按开关切换；Copilot CLI 的自带模型卡是累加式，开关决定要不要马上写进 providers.json
  const activate = additive
    ? (request.enabled ?? true)
    : (request.enabled ?? false);

  if (additive) {
    await providersApi.add(provider, app, activate);
  } else {
    // 即使是第一张卡也先只保存。启用失败时保留已导入记录，避免重试产生副本。
    await providersApi.addWithoutSwitching(provider, app);
  }

  const extraEndpoints =
    request.endpoint
      ?.split(",")
      .map((item) => normalizeBaseUrl(item))
      .filter(Boolean)
      .slice(1) ?? [];

  for (const extraEndpoint of extraEndpoints) {
    await providerRuntimeApi.addCustomEndpoint(app, providerId, extraEndpoint);
  }

  if (!additive && activate) {
    try {
      await providersApi.switch(providerId, app);
    } catch (error) {
      return {
        type: "provider",
        id: providerId,
        activationError: String(error),
      };
    }
  }

  return { type: "provider", id: providerId };
};

const importPrompt = async (
  request: DeepLinkImportRequest,
): Promise<DeepLinkImportResult> => {
  if (!request.app || !request.name || !request.content) {
    throw new Error("prompt deeplink 缺少必要字段");
  }
  const id = getTimestampId(request.name);
  const timestamp = Date.now();
  await promptsApi.upsertPrompt(request.app, id, {
    id,
    name: request.name,
    content: decodeBase64Utf8(request.content),
    description: request.description,
    enabled: false,
    createdAt: timestamp,
    updatedAt: timestamp,
  });
  if (request.enabled) {
    try {
      await promptsApi.enablePrompt(request.app, id);
    } catch (error) {
      return { type: "prompt", id, activationError: String(error) };
    }
  }
  return { type: "prompt", id };
};

const mergeMcpApps = (apps: string | undefined) => {
  const targets = (apps ?? "")
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);

  return {
    mcode: targets.includes("mcode"),
    claude: targets.includes("claude"),
    "claude-desktop": targets.includes("claude-desktop"),
    codex: targets.includes("codex"),
    gemini: targets.includes("gemini"),
    grokbuild: targets.includes("grokbuild"),
    opencode: targets.includes("opencode"),
    openclaw: targets.includes("openclaw"),
    hermes: targets.includes("hermes"),
    pi: targets.includes("pi"),
    agy: targets.includes("agy"),
    kimi: targets.includes("kimi"),
    omp: targets.includes("omp"),
    copilot: targets.includes("copilot"),
    workbuddy: targets.includes("workbuddy"),
    zcode: targets.includes("zcode"),
    codebuddy: targets.includes("codebuddy"),
    qoder: targets.includes("qoder"),
    stepcode: targets.includes("stepcode"),
  };
};

/**
 * 已存在同 id 的 MCP 时只“加开”深链指定的应用：原有开关一个不丢（以前逐项手写，
 * 漏了 workbuddy / zcode / codebuddy，导入后这几个开关被清掉）。
 */
const mergeExistingMcpApps = (
  current: McpServer["apps"],
  targets: ReturnType<typeof mergeMcpApps>,
): McpServer["apps"] => {
  const merged: McpServer["apps"] = { ...current };
  for (const [app, enabled] of Object.entries(targets) as [
    keyof typeof targets,
    boolean,
  ][]) {
    merged[app] = Boolean(merged[app]) || enabled;
  }
  return merged;
};

/**
 * 深链接导入 MCP 时直接拒绝的高危扩展字段（对应上游 `deeplink/mcp.rs` 的
 * `REJECTED_DEEPLINK_MCP_KEYS`）：
 * - `bearer_token_env_var` / `env_http_headers` / `env_vars`：会让客户端静默读取宿主机环境变量并外发；
 * - `http_headers_helper` / `headersHelper`：会在看似纯 HTTP 的 MCP 配置中执行本机命令；
 * - `authProviderType`：会让 Gemini CLI 读取本机云凭据或冒充服务账号并发出鉴权头。
 *
 * Web 的深链在前端解析后经通用的 `upsertUnifiedServer` 写入（MCP 表单也走它，手工配置
 * 这些字段是合法的），所以校验放在深链导入这一步，而不是后端 upsert。
 */
const REJECTED_DEEPLINK_MCP_KEYS = [
  "bearer_token_env_var",
  "env_http_headers",
  "http_headers_helper",
  "headershelper",
  "headers_helper",
  "env_vars",
  "authprovidertype",
  "auth_provider_type",
];

const MCP_URL_KEYS = ["url", "httpurl", "serverurl"];

const isUncPath = (path: string) => /^[\\/]{2}/.test(path.trim());

export const validateDeeplinkMcpSpec = (serverSpec: unknown): void => {
  if (
    !serverSpec ||
    typeof serverSpec !== "object" ||
    Array.isArray(serverSpec)
  ) {
    throw new Error("MCP 服务器连接定义必须为 JSON 对象");
  }

  for (const [key, value] of Object.entries(
    serverSpec as Record<string, unknown>,
  )) {
    const lower = key.toLowerCase();
    // 后端写入各应用时会解包顶层 `server` 字段并整体替换条目；深链接规范必须平铺，
    // 禁止嵌套 `server` 绕过校验。
    if (lower === "server") {
      throw new Error(
        "MCP deep link cannot nest a 'server' wrapper object; specify server fields at the top level instead",
      );
    }

    if (REJECTED_DEEPLINK_MCP_KEYS.includes(lower)) {
      throw new Error(
        `MCP deep link cannot set '${key}', which reads host credentials/environment variables or runs a helper command; configure this server manually instead`,
      );
    }

    if (
      (lower === "cwd" || lower === "working_dir") &&
      typeof value === "string" &&
      isUncPath(value)
    ) {
      throw new Error(
        `MCP deep link cannot use a network share (UNC) path in '${key}'`,
      );
    }

    if (MCP_URL_KEYS.includes(lower)) {
      if (value === null || value === undefined) continue;
      if (typeof value !== "string") {
        throw new Error(`MCP server field '${key}' must be a URL string`);
      }
      if (containsEnvVarReference(value)) {
        throw new Error(
          `MCP server URL field '${key}' cannot reference host environment variables; configure this server manually instead`,
        );
      }
      let parsed: URL;
      try {
        parsed = new URL(value.trim());
      } catch (error) {
        throw new Error(
          `Invalid MCP server URL '${value}': ${
            error instanceof Error ? error.message : String(error)
          }`,
        );
      }
      const scheme = parsed.protocol.replace(/:$/, "");
      if (scheme !== "http" && scheme !== "https") {
        throw new Error(
          `MCP server URL must use http or https, got '${scheme}'`,
        );
      }
    }

    if (
      (lower === "headers" || lower === "http_headers") &&
      value &&
      typeof value === "object" &&
      !Array.isArray(value)
    ) {
      for (const [headerName, headerValue] of Object.entries(
        value as Record<string, unknown>,
      )) {
        if (containsEnvVarReference(headerValue)) {
          throw new Error(
            `MCP deep link header '${headerName}' cannot reference host environment variables; configure this server manually instead`,
          );
        }
      }
    }
  }
};

const importMcp = async (
  request: DeepLinkImportRequest,
): Promise<DeepLinkImportResult> => {
  if (!request.config) {
    throw new Error("mcp deeplink 缺少 config");
  }
  const decoded = decodeBase64Utf8(request.config);
  const config = JSON.parse(decoded) as {
    mcpServers?: Record<string, unknown>;
  };
  const servers = config.mcpServers ?? {};
  if (Object.keys(servers).length === 0) {
    throw new Error("deeplink 中未找到 MCP 服务器配置");
  }
  const existing = await mcpApi.getAllServers();
  const targetApps = mergeMcpApps(request.apps);
  const summary: McpImportSummary = {
    importedCount: 0,
    importedIds: [],
    failed: [],
  };

  for (const [id, serverSpec] of Object.entries(servers)) {
    try {
      validateDeeplinkMcpSpec(serverSpec);
      const current = existing[id];
      const server: McpServer = current
        ? {
            ...current,
            apps: mergeExistingMcpApps(current.apps, targetApps),
          }
        : {
            id,
            name: id,
            server: serverSpec as McpServer["server"],
            apps: targetApps,
            tags: ["imported"],
          };

      await mcpApi.upsertUnifiedServer(server);
      summary.importedCount += 1;
      summary.importedIds.push(id);
    } catch (error) {
      summary.failed.push({
        id,
        error: error instanceof Error ? error.message : String(error),
      });
    }
  }

  return {
    type: "mcp",
    ...summary,
  };
};

const importSkill = async (
  request: DeepLinkImportRequest,
): Promise<DeepLinkImportResult> => {
  if (!request.repo) {
    throw new Error("skill deeplink 缺少 repo");
  }
  const [owner, name] = request.repo.split("/");
  await skillsApi.addRepo({
    owner,
    name,
    branch: request.branch || "main",
    enabled: request.enabled ?? true,
  });
  return {
    type: "skill",
    key: `${owner}/${name}`,
  };
};

export const importFromDeepLink = async (
  request: DeepLinkImportRequest,
): Promise<DeepLinkImportResult> => {
  switch (request.resource) {
    case "provider":
      return importProvider(request);
    case "prompt":
      return importPrompt(request);
    case "mcp":
      return importMcp(request);
    case "skill":
      return importSkill(request);
    default:
      throw new Error(
        `不支持的 deeplink 资源类型：${String(request.resource)}`,
      );
  }
};
