function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

/**
 * auto mode 的服务端检查只有官方端点支持，经网关时 Claude Code 每个会话都会弹一次需要
 * 确认的提示；设成 "0" 直接用 Claude Code 自己的检查，不用确认。
 *
 * Claude Code 2.1.345 提示它自己的检查在 2027-02-16 前停用，之后 "0" 不起作用：到时删掉
 * 这个默认值和表单里的开关。
 */
export const CLAUDE_AUTO_MODE_SERVER_ENV = "CLAUDE_CODE_AUTO_MODE_SERVER";

/**
 * 新增 Claude 供应商时补上网关默认值：除官方（含直连 https://api.anthropic.com 的 API Key 卡）
 * 和云服务商（Bedrock、Vertex 直连，服务端检查随平台上线）外，默认关掉 auto mode 的服务端检查。
 * 预设自己写了的以预设为准。
 */
export function withClaudeGatewayDefaults(
  fields: Record<string, unknown>,
  category: string | undefined,
): Record<string, unknown> {
  if (category === "official" || category === "cloud_provider") {
    return fields;
  }
  const env = isRecord(fields.env) ? fields.env : {};
  const baseUrl =
    typeof env.ANTHROPIC_BASE_URL === "string"
      ? env.ANTHROPIC_BASE_URL.trim().replace(/\/+$/, "")
      : "";
  if (
    baseUrl === "https://api.anthropic.com" ||
    CLAUDE_AUTO_MODE_SERVER_ENV in env
  ) {
    return fields;
  }
  return { ...fields, env: { ...env, [CLAUDE_AUTO_MODE_SERVER_ENV]: "0" } };
}

/** Presets replace provider fields while retaining the live global baseline. */
export function overlayClaudeProviderFields(
  base: Record<string, unknown>,
  fields: Record<string, unknown>,
) {
  const result = { ...base, ...fields };
  if (isRecord(base.env) || isRecord(fields.env)) {
    result.env = {
      ...(isRecord(base.env) ? base.env : {}),
      ...(isRecord(fields.env) ? fields.env : {}),
    };
  }
  return result;
}
