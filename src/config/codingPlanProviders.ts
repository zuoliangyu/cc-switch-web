/**
 * Coding Plan 供应商的 base_url 路由表（上游 cc-switch 270a4ff3 的 Web 适配）。
 *
 * 与后端 `backend/src/services/coding_plan.rs::detect_provider` 保持一致：
 * 都按 host 标签边界匹配（同后端 `codex_url_host_matches_any`），有的再要求路径前缀；
 * 出现在中转站路径或查询串里的域名、`api.z.ai.example.com` 这类伪造后缀都不认。
 * 前端这里用 RegExp 做同效匹配（见 `urlHostPattern`），两边对同一组地址的识别结果由
 * tests/config/backendConstants.test.ts 校验。Web 后端目前支持 Kimi / 智谱 / MiniMax /
 * OpenCode Go / Command Code / Ollama Cloud / 小米 MiMo Token Plan / OpenKodo / 阶跃星辰 Step Plan
 * 九类，新增供应商时改这一处即可
 * （UsageScriptModal 下拉 + useProviderActions 新建自动注入复用）。
 */
import type { UsageScript } from "@/types";
import { TEMPLATE_TYPES } from "@/config/constants";
import { extractCodexBaseUrl } from "@/utils/codexConfigUtils";
import { extractGrokBuildBaseUrl } from "@/utils/grokBuildConfig";
import { urlHostPattern } from "@/utils/urlHostPattern";

export interface CodingPlanProviderEntry {
  /** 与 `meta.usage_script.codingPlanProvider` 取值对齐 */
  id:
    | "kimi"
    | "zhipu"
    | "minimax"
    | "opencode_go"
    | "command_code"
    | "ollama_cloud"
    | "mimo"
    | "openkodo"
    | "stepfun";
  /** UsageScriptModal 下拉显示用 */
  label: string;
  /** base_url 匹配规则 */
  pattern: RegExp;
}

export const CODING_PLAN_PROVIDERS: readonly CodingPlanProviderEntry[] = [
  // Kimi For Coding 分国内站（kimi.com / api.kimi.com）与海外站（kimi.ai /
  // api.kimi.ai，「Kimi For Coding Global」预设），两套账号体系不互通，
  // 额度端点各自在所属区域的 {host}/coding/v1 下，两个 host 都要认。
  {
    id: "kimi",
    label: "Kimi For Coding",
    pattern: urlHostPattern(String.raw`api\.kimi\.(?:com|ai)`, "/coding"),
  },
  {
    id: "zhipu",
    label: "Zhipu GLM (智谱)",
    pattern: urlHostPattern(String.raw`(?:bigmodel\.cn|api\.z\.ai)`),
  },
  {
    // 国内新推理域名 api.minimax.cn 与旧域名 api.minimaxi.com、国际站 api.minimax.io
    id: "minimax",
    label: "MiniMax",
    pattern: urlHostPattern(
      String.raw`api\.(?:minimaxi\.com|minimax\.(?:io|cn))`,
    ),
  },
  {
    // OpenCode Go（$10/月订阅，三时间窗口美元额度）。用量端点只认
    // Authorization: Bearer；/inference/go/v1/usage 与 /zen/go/v1/usage 返回同一份数据。
    // base 分两个入口：Anthropic 端 /inference/go/anthropic 与旧入口 /zen/go，
    // OpenAI Chat 端分别是 /inference/go/openai/v1 与 /zen/go/v1；
    // Zen 按量版（/zen/v1）没有用量 API，刻意不命中。
    id: "opencode_go",
    label: "OpenCode Go",
    pattern: urlHostPattern(String.raw`opencode\.ai`, "/(?:zen|inference)/go"),
  },
  {
    // Claude 使用 /provider，Codex 使用 /provider/v1。
    id: "command_code",
    label: "Command Code",
    pattern: urlHostPattern(
      String.raw`api\.commandcode\.ai`,
      "/provider(?:[/?#]|\\s*$)",
    ),
  },
  {
    // Ollama Cloud（GET https://ollama.com/api/balance，Bearer Key）。
    // 本地 localhost:11434 不命中。
    id: "ollama_cloud",
    label: "Ollama Cloud",
    pattern: urlHostPattern(String.raw`ollama\.com`),
  },
  {
    // 小米 MiMo Token Plan（GET /v1/platform/token_plan，tp- 专属 Key）。
    // 按量付费的 api.xiaomimimo.com 走余额查询，不在此命中。
    id: "mimo",
    label: "Xiaomi MiMo Token Plan",
    pattern: urlHostPattern(String.raw`token-plan-cn\.xiaomimimo\.com`),
  },
  {
    // OpenKodo（GET https://api.openkodo.ai/api/plugin/usage，Bearer 推理 Key）。
    // 旧域名 api.openkodo.dev 仍在服务，同一套账号。
    id: "openkodo",
    label: "OpenKodo",
    pattern: urlHostPattern(String.raw`api\.openkodo\.(?:ai|dev)`),
  },
  {
    // 阶跃星辰 Step Plan（国内 api.stepfun.com/step_plan，海外 api.stepfun.ai/step_plan）。
    // 按量付费的 /v1 走余额查询，不在此命中；/step_plan 要是完整的一段，同后端。
    id: "stepfun",
    label: "StepFun Step Plan",
    pattern: urlHostPattern(
      String.raw`api\.stepfun\.(?:com|ai)`,
      "/step_plan(?:[/?#]|\\s*$)",
    ),
  },
] as const;

/** 根据 Base URL 自动检测 Coding Plan 供应商；未命中返回 null */
export function detectCodingPlanProvider(
  baseUrl: string | null | undefined,
): CodingPlanProviderEntry["id"] | null {
  if (!baseUrl) return null;
  const hit = CODING_PLAN_PROVIDERS.find((entry) =>
    entry.pattern.test(baseUrl),
  );
  return hit ? hit.id : null;
}

/**
 * MiniMax 按量付费 Key（`sk-api-`，套餐 Key 是 `sk-cp-`）。按量 Key 查套餐额度
 * 也会得到「剩余 100%」，所以后端按前缀改查余额；与后端 `is_minimax_payg_key` 一致。
 */
export function isMinimaxPaygKey(apiKey: string | undefined | null): boolean {
  return apiKey?.trim().startsWith("sk-api-") ?? false;
}

/**
 * 按 app 从 settingsConfig 里取出 base_url，供自动注入检测用。
 * 提取路径与后端 `Provider::resolve_usage_credentials` 的各 app 分支对齐
 * （token_plan 查询最终用的就是那份凭据，两边不一致会注入了却查不到）。
 */
export function extractBaseUrlForUsageDetection(
  appId: string,
  settingsConfig: Record<string, any> | undefined,
): string | null {
  if (!settingsConfig) return null;
  let raw: unknown;
  switch (appId) {
    case "claude":
    case "claude-desktop":
      raw = settingsConfig.env?.ANTHROPIC_BASE_URL;
      break;
    case "codex":
      raw = extractCodexBaseUrl(
        typeof settingsConfig.config === "string"
          ? settingsConfig.config
          : null,
      );
      break;
    case "gemini":
      raw = settingsConfig.env?.GOOGLE_GEMINI_BASE_URL;
      break;
    case "grokbuild":
      raw =
        typeof settingsConfig.config === "string"
          ? extractGrokBuildBaseUrl(settingsConfig.config)
          : null;
      break;
    case "opencode":
    case "mcode":
    case "dsh":
    case "zcode":
      raw = settingsConfig.options?.baseURL;
      break;
    case "pi":
    case "omp":
    case "stepcode":
    case "openclaw":
      raw = settingsConfig.baseUrl;
      break;
    case "kimi":
      raw = settingsConfig.provider?.base_url;
      break;
    case "hermes":
      raw = settingsConfig.base_url;
      break;
    default:
      return null;
  }
  return typeof raw === "string" ? raw : null;
}

/**
 * 按 app 判断某个 base_url 命中的 Coding Plan 套餐能否自动启用额度查询；不能时返回 null。
 *
 * - 所有 app 一视同仁：套餐额度只按 Key（智谱另看 host）查固定端点，与
 *   客户端协议、base_url 路径无关；凭据提取与后端 `resolve_usage_credentials` 对齐
 * - 新建供应商（`injectCodingPlanUsageScript`）和深链接导入共用这条规则
 */
export function detectCodingPlanProviderForApp(
  _appId: string,
  baseUrl: string | null | undefined,
): CodingPlanProviderEntry["id"] | null {
  return detectCodingPlanProvider(baseUrl);
}

/**
 * 新建供应商时，若 base_url 命中 Coding Plan 路由表，自动把
 * `meta.usage_script` 标记为 token_plan 并启用。
 *
 * - 仅在 `meta.usage_script` 完全缺失时注入，不覆盖已有配置
 * - 按 app 的适用范围见 `detectCodingPlanProviderForApp`
 * - code 置空：后端走专用 `coding_plan::get_coding_plan_quota`，不执行 JS 脚本
 */
export function injectCodingPlanUsageScript<
  T extends {
    settingsConfig?: Record<string, any>;
    meta?: Record<string, any>;
  },
>(appId: string, provider: T): T {
  if (provider.meta?.usage_script) return provider;

  const baseUrl = extractBaseUrlForUsageDetection(
    appId,
    provider.settingsConfig,
  );
  const codingPlanProvider = detectCodingPlanProviderForApp(appId, baseUrl);
  if (!codingPlanProvider) return provider;

  const usageScript: UsageScript = {
    enabled: true,
    language: "javascript",
    code: "",
    timeout: 10,
    autoQueryInterval: 5,
    templateType: TEMPLATE_TYPES.TOKEN_PLAN,
    codingPlanProvider,
  };

  return {
    ...provider,
    meta: {
      ...(provider.meta ?? {}),
      usage_script: usageScript,
    },
  };
}
