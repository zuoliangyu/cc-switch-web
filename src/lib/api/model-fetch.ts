import { invoke } from "@/lib/runtime/client/core";
import type { TFunction } from "i18next";
import { toast } from "sonner";
import { parseHeaderOverrideJson } from "@/lib/requestOverrides";

// 矩阵起源 Genesis 的 /v1/models 会混入 embedding / rerank 模型。除 Claude 外
// 的表单不读预设的 modelsUrl，所以在这里按地址补上 ?type=chat。
const GENESIS_ORIGIN = "https://token.moi.matrixorigin.cn";
const GENESIS_CHAT_MODELS_URL = `${GENESIS_ORIGIN}/v1/models?type=chat`;

// 腾讯云 Token Plan 个人版已下线 api.lkeap.cloud.tencent.com/plan/v3/models
// （返回 410001），迁移至 tokenhub.tencentmaas.com/plan/v3/models；
// tokenhub.tencentmaas.com/plan/anthropic 同样未提供 /v1/models（404），
// 仅 /plan/v3 留给后端默认推导。除 Claude Code 外的表单不读预设的 modelsUrl，
// 在此按地址统一映射。
const TENCENT_TOKEN_PLAN_LEGACY_ORIGIN = "https://api.lkeap.cloud.tencent.com";
const TENCENT_TOKEN_PLAN_MODELS_URL =
  "https://tokenhub.tencentmaas.com/plan/v3/models";

export interface FetchedModel {
  id: string;
  ownedBy: string | null;
  billing?: { auto_discount?: number };
  /** Marker for the Copilot virtual Auto entry; it is not an upstream model. */
  isCopilotAuto?: boolean;
}

export interface OpenCodeModelRef {
  providerId: string;
  modelId: string;
}

export async function getOpenCodeModels(): Promise<OpenCodeModelRef[]> {
  return invoke("get_opencode_models");
}

/**
 * Claude / Claude Desktop 卡片的 `meta.apiFormat` 换成取模型列表要用的格式名。
 *
 * - Gemini Native：Google 原生接口只认 `x-goog-api-key` 头里的 AI Studio Key，
 *   按默认的 `Authorization: Bearer` 发会被回 401。
 * - Anthropic 格式且 Key 字段是 `ANTHROPIC_API_KEY`：和 Claude Code 自己一样走
 *   `x-api-key`（后端同时带上 `anthropic-version`）。原生 Anthropic 端点只认
 *   x-api-key（#3738）；`ANTHROPIC_AUTH_TOKEN` 仍走 Bearer。
 *
 * 其余格式沿用默认（Bearer + `/v1/models`），不改变既有行为。
 */
export function claudeModelFetchApiFormat(
  apiFormat: string | undefined,
  apiKeyField?: string,
): string | undefined {
  if (apiFormat === "gemini_native") return "google-generative-ai";
  if (
    (apiFormat === undefined || apiFormat === "anthropic") &&
    apiKeyField === "ANTHROPIC_API_KEY"
  ) {
    return "anthropic-messages";
  }
  return undefined;
}

/**
 * 把表单里的本地代理 Header 覆盖 JSON 解析成取模型列表时要携带的请求头。
 *
 * 与转发路径共用 parseHeaderOverrideJson 的校验规则；解析失败或覆盖为空时
 * 静默返回 undefined（回退到不带覆盖头取模型），格式错误由表单字段本身提示。
 */
export function modelFetchRequestHeaders(
  headersJson: string,
): Record<string, string> | undefined {
  const { headers, error } = parseHeaderOverrideJson(headersJson);
  if (error || !headers || Object.keys(headers).length === 0) {
    return undefined;
  }
  return headers;
}

export async function fetchModelsForConfig(
  baseUrl: string,
  apiKey: string,
  isFullUrl?: boolean,
  modelsUrlOverride?: string,
  customUserAgent?: string,
  options?: {
    proxyUrl?: string;
    apiFormat?: string;
    requestHeaders?: Record<string, string>;
    /** 保留中转标成图片 / 视频 / 向量的模型（默认滤掉，见 #10026）。 */
    includeNonChatModels?: boolean;
  },
): Promise<FetchedModel[]> {
  let modelsUrl = modelsUrlOverride;
  if (!modelsUrl) {
    try {
      const endpoint = new URL(baseUrl);
      if (
        endpoint.origin === GENESIS_ORIGIN &&
        (endpoint.pathname === "/" ||
          endpoint.pathname === "/v1" ||
          endpoint.pathname === "/v1/")
      ) {
        modelsUrl = GENESIS_CHAT_MODELS_URL;
      } else if (endpoint.origin === TENCENT_TOKEN_PLAN_LEGACY_ORIGIN) {
        const normalizedPath = endpoint.pathname.replace(/\/+$/, "");
        if (
          normalizedPath === "/plan/anthropic" ||
          normalizedPath === "/plan/v3"
        ) {
          modelsUrl = TENCENT_TOKEN_PLAN_MODELS_URL;
        }
      } else if (
        endpoint.origin === "https://tokenhub.tencentmaas.com" &&
        endpoint.pathname.replace(/\/+$/, "") === "/plan/anthropic"
      ) {
        modelsUrl = TENCENT_TOKEN_PLAN_MODELS_URL;
      }
    } catch {
      // Keep the native fetcher's normal validation for malformed URLs.
    }
  }
  return invoke<FetchedModel[]>("fetch_models_for_config", {
    baseUrl,
    apiKey,
    isFullUrl,
    modelsUrl,
    customUserAgent,
    ...options,
    proxyUrl: options?.proxyUrl?.trim() || undefined,
  });
}

export async function fetchXaiOauthModels(
  accountId?: string | null,
): Promise<FetchedModel[]> {
  return invoke("get_xai_oauth_models", { accountId: accountId || null });
}

export function showFetchModelsError(
  err: unknown,
  t: TFunction,
  opts?: { hasApiKey: boolean; hasBaseUrl: boolean },
): void {
  if (opts && !opts.hasBaseUrl && !opts.hasApiKey) {
    toast.error(t("providerForm.fetchModelsNeedConfig"));
    return;
  }
  if (opts && !opts.hasApiKey) {
    toast.error(t("providerForm.fetchModelsNeedApiKey"));
    return;
  }
  if (opts && !opts.hasBaseUrl) {
    toast.error(t("providerForm.fetchModelsNeedEndpoint"));
    return;
  }

  // 解析后端错误字符串
  const message = err instanceof Error ? err.message : String(err);

  // 网关拦截页也会返回 401/403，仅按状态码会误报密钥错误（#10494）。
  const deniedPage = message.match(
    /^HTTP (401|403)\b[^:]*:\s*<(?:!doctype\s+html|html|head|body|title)\b/i,
  );
  if (deniedPage) {
    toast.error(
      t("providerForm.fetchModelsAccessDenied", { status: deniedPage[1] }),
    );
    return;
  }

  // Google 对无效的 AI Studio Key 回 400 + reason API_KEY_INVALID，而不是 401
  if (
    message.includes("HTTP 401") ||
    message.includes("HTTP 403") ||
    message.includes("API_KEY_INVALID")
  ) {
    toast.error(t("providerForm.fetchModelsAuthFailed"));
    return;
  }
  if (message.includes("HTTP 404") || message.includes("HTTP 405")) {
    toast.error(t("providerForm.fetchModelsEndpointNotFound"));
    return;
  }
  if (message.includes("All candidates failed")) {
    toast.error(t("providerForm.fetchModelsEndpointNotFound"));
    return;
  }
  if (message.includes("timeout") || message.includes("timed out")) {
    toast.error(t("providerForm.fetchModelsTimeout"));
    return;
  }
  if (message.includes("Failed to parse")) {
    toast.error(t("providerForm.fetchModelsNotSupported"));
    return;
  }

  toast.error(t("providerForm.fetchModelsFailed"));
}

export async function fetchCodexOauthModels(
  accountId?: string | null,
): Promise<FetchedModel[]> {
  return invoke("get_codex_oauth_models", { accountId: accountId || null });
}

/**
 * Models reported by the Antigravity runtime installed on the server. With an API key it asks agy's
 * API-key mode, which only accepts its built-in Gemini models (by display name).
 */
export async function getAgyModels(options?: {
  apiKey?: string;
  baseUrl?: string;
}): Promise<FetchedModel[]> {
  return invoke("get_agy_models", {
    apiKey: options?.apiKey || null,
    baseUrl: options?.baseUrl || null,
  });
}
