import { invoke } from "@/lib/runtime/client/core";
import type { AppId } from "@/lib/api/types";
import type { UsageScript } from "@/types";

/** Oh My Pi、Step Code 沿用 Pi 的供应商表单，供应商状态和用量脚本走同一套命令 */
export type PiFamilyAppId = Extract<AppId, "pi" | "omp" | "stepcode">;

export interface PiCurrentState {
  enabledProviderIds: string[];
  defaultProviderId: string | null;
  /** 只有 Step Code 返回 */
  defaultModel?: string | null;
  /** 只有 Step Code 返回：凭据存在它自己 auth.json 里的供应商（只有标识，没有凭据内容） */
  nativeAuthProviderIds?: string[];
  /** 只有 Step Code 返回：和内置模型路由规则重名、不能设为默认的模型 */
  reservedDefaultModelIds?: string[];
}

export type PiPromptFileKind = "system_override" | "system_append";

export interface PiPromptFileSnapshot {
  exists: boolean;
  revision: string;
  content: string;
}

export interface PiPromptTemplate {
  slug: string;
  content: string;
  revision: string;
}

export type PiSessionDiscovery =
  | { status: "available" }
  | { status: "requires_project_context"; configuredPath: string }
  | { status: "unavailable"; reason: string };

export const piApi = {
  getCurrentState: (app: PiFamilyAppId = "pi") =>
    invoke<PiCurrentState>(`get_${app}_current_state`),
  /** omp 会不会把这个 apiKey 当环境变量名（服务端环境、omp 的 `.env`）解析成别的值 */
  isOmpApiKeyReference: (value: string) =>
    invoke<boolean>("omp_api_key_is_reference", { value }),
  /** 设为 Step Code 的默认供应商（和模型）；官方账号卡会同时切换登录 */
  setStepcodeDefaultModel: (providerId: string, modelId?: string | null) =>
    invoke<boolean>("set_stepcode_default_model", {
      providerId,
      modelId: modelId ?? null,
    }),
  updateProviderUsageScript: (
    id: string,
    usageScript: UsageScript,
    app: PiFamilyAppId = "pi",
  ) =>
    invoke<boolean>("update_pi_provider_usage_script", {
      app,
      id,
      usageScript,
    }),
  getPromptFile: (kind: PiPromptFileKind) =>
    invoke<PiPromptFileSnapshot>("get_pi_prompt_file", { kind }),
  savePromptFile: (
    kind: PiPromptFileKind,
    expectedRevision: string,
    content: string,
  ) =>
    invoke<PiPromptFileSnapshot>("save_pi_prompt_file", {
      kind,
      expectedRevision,
      content,
    }),
  deletePromptFile: (kind: PiPromptFileKind, expectedRevision: string) =>
    invoke<boolean>("delete_pi_prompt_file", { kind, expectedRevision }),
  listPromptTemplates: () =>
    invoke<PiPromptTemplate[]>("list_pi_prompt_templates"),
  savePromptTemplate: (
    slug: string,
    originalSlug: string | undefined,
    expectedRevision: string,
    content: string,
  ) =>
    invoke<PiPromptTemplate>("save_pi_prompt_template", {
      slug,
      originalSlug,
      expectedRevision,
      content,
    }),
  deletePromptTemplate: (slug: string, expectedRevision: string) =>
    invoke<boolean>("delete_pi_prompt_template", {
      slug,
      expectedRevision,
    }),
  getSessionDiscovery: () =>
    invoke<PiSessionDiscovery>("get_pi_session_discovery"),
};
