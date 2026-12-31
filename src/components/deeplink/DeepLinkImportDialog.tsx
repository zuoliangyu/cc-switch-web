import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, Download, Link2, Wand2 } from "lucide-react";
import { parse as parseToml, stringify as stringifyToml } from "smol-toml";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { Switch } from "@/components/ui/switch";
import { ProviderIcon } from "@/components/ProviderIcon";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { extractErrorMessage } from "@/utils/errorUtils";
import { decodeBase64Utf8 } from "@/lib/utils/base64";
import {
  classifyCommand,
  classifyEndpoint,
  classifyEnvKey,
  classifyMcpField,
  containsEnvVarReference,
  decodeDeeplinkPayload,
  maskConfigSecrets,
  maskValue,
  riskI18nKey,
  type RiskKind,
} from "@/utils/deeplinkRisk";
import {
  decodeDeepLinkConfig,
  extractDeepLinkFromLocation,
  mergeDeepLinkConfig,
  parseCopilotLinkConfig,
  parseDeepLinkUrl,
} from "@/lib/deeplink/parser";
import {
  importFromDeepLink,
  linkCodingPlanProvider,
  usageWillBeEnabled,
} from "@/lib/deeplink/importer";
import { isAdditiveLinkApp } from "@/lib/deeplink/linkRules";
import { agyLinkModels } from "@/lib/deeplink/agyLink";
import { codexLinkModels } from "@/lib/deeplink/codexCatalogLink";
import type {
  DeepLinkApiFormat,
  DeepLinkImportRequest,
} from "@/lib/deeplink/types";
import { getAppLabel } from "@/config/appConfig";
import { appHas } from "@/config/appSpecs";
import { CODING_PLAN_PROVIDERS } from "@/config/codingPlanProviders";
import { refreshAdditiveLiveState } from "@/lib/query/additiveLiveState";

const OPEN_EVENT = "cc-switch-open-deeplink-import";

const API_FORMAT_LABELS: Record<DeepLinkApiFormat, string> = {
  anthropic: "Anthropic Messages",
  openai_chat: "OpenAI Chat Completions",
  openai_responses: "OpenAI Responses",
  gemini_native: "Gemini",
};

/**
 * 「导入后立即生效」开关的初始值：链接里的 `enabled` 只是建议，导入时以开关为准。
 *
 * 累加式应用（OpenCode、OpenClaw、Hermes、Pi）的开关决定写不写进应用配置，旧链接没写时
 * 一直是写进去的，初始值保持打开；切换式应用和提示词默认关闭。
 */
const initialActivation = (request: DeepLinkImportRequest): boolean => {
  if (request.resource === "provider" && isAdditiveLinkApp(request.app)) {
    return request.enabled ?? true;
  }
  return request.enabled === true;
};

type ProviderConfigPreview =
  | { kind: "claude"; env: Record<string, unknown> }
  | {
      kind: "toml";
      app: "codex" | "grokbuild";
      auth: Record<string, unknown>;
      tomlConfig: string;
    }
  | { kind: "gemini"; env: Record<string, unknown> }
  | { kind: "generic"; raw: Record<string, unknown> };

/** MCP 预览里单独成行的字段；其余字段一律作为扩展字段原样列出，不静默丢弃。 */
const KNOWN_MCP_FIELDS = new Set([
  "type",
  "command",
  "args",
  "cwd",
  "url",
  "headers",
  "http_headers",
  "env",
]);

const MCP_URL_FIELDS = new Set(["url", "httpurl", "serverurl"]);

const isPlainObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const classifyMcpUrlValue = (value: unknown): RiskKind | null =>
  containsEnvVarReference(value)
    ? "mcpDangerousField"
    : classifyEndpoint(value);

/** 收集一条 MCP 服务器配置命中的全部风险。 */
const collectMcpServerRisks = (spec: Record<string, unknown>) => {
  const found = new Set<RiskKind>();
  const commandRisk = classifyCommand(spec.command, spec.args);
  if (commandRisk) found.add(commandRisk);
  if (isPlainObject(spec.env)) {
    for (const key of Object.keys(spec.env)) {
      const risk = classifyEnvKey(key);
      if (risk) found.add(risk);
    }
  }
  for (const [key, value] of Object.entries(spec)) {
    const lower = key.toLowerCase();
    const fieldRisk = classifyMcpField(key);
    if (fieldRisk) found.add(fieldRisk);
    if (MCP_URL_FIELDS.has(lower)) {
      const endpointRisk = classifyEndpoint(value);
      if (endpointRisk) found.add(endpointRisk);
      if (containsEnvVarReference(value)) found.add("mcpDangerousField");
    }
    if (
      (lower === "headers" || lower === "http_headers") &&
      isPlainObject(value)
    ) {
      for (const headerValue of Object.values(value)) {
        if (containsEnvVarReference(headerValue)) {
          found.add("mcpDangerousField");
        }
      }
    }
  }
  return found;
};

const formatPreviewValue = (value: unknown) => {
  if (typeof value === "string") {
    return value;
  }
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  if (value === null || value === undefined) {
    return "";
  }
  try {
    return JSON.stringify(value);
  } catch {
    return String(value);
  }
};

/** config.toml 预览：遮住密钥后重新写成文本；解析不了的不显示原文，免得露出密钥 */
const maskTomlSecrets = (text: string): string => {
  if (!text.trim()) return "";
  try {
    const masked = maskConfigSecrets(
      parseToml(text, { integersAsBigInt: true }),
    );
    return stringifyToml(masked as Record<string, unknown>, {
      numbersAsFloat: true,
    }).trim();
  } catch {
    return "";
  }
};

const buildProviderConfigPreview = (
  request: DeepLinkImportRequest | null,
  parsedConfig: Record<string, unknown> | null,
  rawConfigText: string | null,
): ProviderConfigPreview | null => {
  if (!request || request.resource !== "provider" || !parsedConfig) {
    return null;
  }

  switch (request.app) {
    case "claude": {
      const env =
        parsedConfig.env &&
        typeof parsedConfig.env === "object" &&
        !Array.isArray(parsedConfig.env)
          ? (parsedConfig.env as Record<string, unknown>)
          : null;
      return env && Object.keys(env).length > 0
        ? { kind: "claude", env }
        : { kind: "generic", raw: parsedConfig };
    }
    case "codex":
    case "grokbuild": {
      const auth =
        parsedConfig.auth &&
        typeof parsedConfig.auth === "object" &&
        !Array.isArray(parsedConfig.auth)
          ? (parsedConfig.auth as Record<string, unknown>)
          : {};
      // 整份就是 config.toml 时展示全文；密钥先遮住
      const tomlSource =
        typeof parsedConfig.config === "string"
          ? parsedConfig.config
          : request.configFormat === "toml"
            ? (rawConfigText ?? "")
            : "";
      const tomlConfig = maskTomlSecrets(tomlSource);
      if (Object.keys(auth).length > 0 || tomlConfig) {
        return { kind: "toml", app: request.app, auth, tomlConfig };
      }
      // 解析不了的 TOML 不退回显示原文；只带模型目录的 Codex 链接没有别的配置，模型在主列表里
      // 逐个列出
      if (
        tomlSource.trim() ||
        (request.app === "codex" && "modelCatalog" in parsedConfig)
      ) {
        return null;
      }
      return {
        kind: "generic",
        raw: maskConfigSecrets(parsedConfig) as Record<string, unknown>,
      };
    }
    case "gemini":
      return Object.keys(parsedConfig).length > 0
        ? { kind: "gemini", env: parsedConfig }
        : { kind: "generic", raw: parsedConfig };
    case "copilot": {
      // 原生 `{provider, models}` 或旧版 `{env:{…}}` / 扁平 COPILOT_*：只预览会导入的地址、
      // 凭据和模型（同上游 deepLinkConfigPreview）
      let inline: ReturnType<typeof parseCopilotLinkConfig>;
      try {
        inline = parseCopilotLinkConfig(parsedConfig);
      } catch {
        return { kind: "generic", raw: parsedConfig };
      }
      const env = Object.fromEntries(
        (
          [
            ["baseUrl", inline.endpoint],
            ["apiKey", inline.apiKey],
            ["bearerToken", inline.bearerToken],
            ["models", inline.models.join(", ") || undefined],
          ] as Array<[string, string | undefined]>
        ).filter((entry): entry is [string, string] => !!entry[1]),
      );
      return Object.keys(env).length > 0
        ? { kind: "gemini", env }
        : { kind: "generic", raw: parsedConfig };
    }
    default:
      return { kind: "generic", raw: parsedConfig };
  }
};

const getTitleKey = (request: DeepLinkImportRequest | null) => {
  switch (request?.resource) {
    case "prompt":
      return "deeplink.importPrompt";
    case "mcp":
      return "deeplink.importMcp";
    case "skill":
      return "deeplink.importSkill";
    default:
      return "deeplink.confirmImport";
  }
};

const getDescriptionKey = (request: DeepLinkImportRequest | null) => {
  switch (request?.resource) {
    case "prompt":
      return "deeplink.importPromptDescription";
    case "mcp":
      return "deeplink.importMcpDescription";
    case "skill":
      return "deeplink.importSkillDescription";
    default:
      return "deeplink.confirmImportDescription";
  }
};

export function DeepLinkImportDialog() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [isImporting, setIsImporting] = useState(false);
  const [isParsing, setIsParsing] = useState(false);
  const [rawValue, setRawValue] = useState("");
  const [request, setRequest] = useState<DeepLinkImportRequest | null>(null);
  const [parseError, setParseError] = useState<string | null>(null);
  // 「导入后立即切换 / 添加到应用 / 启用」开关：链接里的 enabled 只是初始值
  const [activateAfterImport, setActivateAfterImport] = useState(false);
  // 当前显示的请求：导入是异步的，期间可能来了新链接把确认框换掉，
  // 导入结束时只在确认框仍显示这条请求时才关闭，否则新链接的确认框会被一起关掉
  const shownRequestRef = useRef<DeepLinkImportRequest | null>(null);
  // 每次解析递增：合并配置完成时如果已经来了更新的链接，旧结果不能把新的换掉
  const parseSeqRef = useRef(0);

  const showRequest = (next: DeepLinkImportRequest | null) => {
    shownRequestRef.current = next;
    setRequest(next);
  };

  const resetState = () => {
    parseSeqRef.current += 1;
    setRawValue("");
    showRequest(null);
    setParseError(null);
    setActivateAfterImport(false);
    setIsImporting(false);
    setIsParsing(false);
  };

  const parseAndOpen = async (value: string) => {
    const trimmed = value.trim();
    if (!trimmed) {
      setOpen(true);
      return;
    }

    const seq = ++parseSeqRef.current;
    setIsParsing(true);
    try {
      const parsed = parseDeepLinkUrl(trimmed);
      setRawValue(trimmed);
      setParseError(null);
      // 与请求一起初始化，避免弹窗先显示旧开关状态
      setActivateAfterImport(initialActivation(parsed));
      showRequest(parsed);
      setOpen(true);

      try {
        const merged = await mergeDeepLinkConfig(parsed);
        if (seq === parseSeqRef.current) showRequest(merged);
      } catch (error) {
        if (seq === parseSeqRef.current) {
          toast.error(t("deeplink.configMergeError"), {
            description: extractErrorMessage(error),
            closeButton: true,
          });
        }
      }
    } catch (error) {
      const message = extractErrorMessage(error);
      setRawValue(trimmed);
      showRequest(null);
      setParseError(message);
      setOpen(true);
      toast.error(t("deeplink.parseError"), {
        description: message,
        closeButton: true,
      });
    } finally {
      if (seq === parseSeqRef.current) setIsParsing(false);
    }
  };

  useEffect(() => {
    const autoDeepLink = extractDeepLinkFromLocation(window.location);
    if (!autoDeepLink) {
      return;
    }

    void parseAndOpen(autoDeepLink);

    const nextUrl = new URL(window.location.href);
    nextUrl.searchParams.delete("deeplink");
    window.history.replaceState(
      {},
      "",
      `${nextUrl.pathname}${nextUrl.search}${nextUrl.hash}`,
    );
  }, []);

  useEffect(() => {
    const handler = (event: Event) => {
      const detail = (event as CustomEvent<{ deeplink?: string }>).detail;
      void parseAndOpen(detail?.deeplink ?? "");
    };
    window.addEventListener(OPEN_EVENT, handler as EventListener);
    return () =>
      window.removeEventListener(OPEN_EVENT, handler as EventListener);
  }, []);

  const configPayload = useMemo(() => {
    if (!request) {
      return null;
    }

    try {
      return decodeDeepLinkConfig(request);
    } catch {
      return null;
    }
  }, [request]);
  const parsedConfig = configPayload?.value ?? null;

  // Antigravity 的链接可以带多个模型（config 的 gateway 模型表），确认框逐个列出（上游 0dab2c55）
  const agyModels = useMemo(
    () =>
      request?.resource === "provider" && request.app === "agy"
        ? agyLinkModels(parsedConfig?.gateway, request.model)
        : [],
    [parsedConfig, request],
  );
  // Codex 的链接可以带模型目录（config 的 modelCatalog），同样逐个列出（上游 fa97fce7d）
  const codexModels = useMemo(
    () =>
      request?.resource === "provider" &&
      request.app === "codex" &&
      configPayload?.format === "json"
        ? codexLinkModels(configPayload.value.modelCatalog, request.model)
        : [],
    [configPayload, request],
  );
  const decodedPromptContent = useMemo(() => {
    return decodeDeeplinkPayload(request?.content, decodeBase64Utf8);
  }, [request?.content]);

  const mcpServers = useMemo(() => {
    if (request?.resource !== "mcp" || !parsedConfig) {
      return {};
    }
    if (
      "mcpServers" in parsedConfig &&
      parsedConfig.mcpServers &&
      typeof parsedConfig.mcpServers === "object"
    ) {
      return parsedConfig.mcpServers as Record<string, unknown>;
    }
    return parsedConfig;
  }, [parsedConfig, request?.resource]);

  const mcpRisks = useMemo(() => {
    const found = new Set<RiskKind>();
    for (const spec of Object.values(mcpServers)) {
      if (!isPlainObject(spec)) continue;
      for (const risk of collectMcpServerRisks(spec)) found.add(risk);
    }
    return [...found];
  }, [mcpServers]);

  const targetApps = useMemo(() => {
    if (request?.resource !== "mcp") {
      return [];
    }
    return (request.apps ?? "")
      .split(",")
      .map((app) => app.trim())
      .filter(Boolean);
  }, [request?.apps, request?.resource]);

  const providerConfigPreview = useMemo(
    () =>
      buildProviderConfigPreview(
        request,
        parsedConfig,
        configPayload?.text ?? null,
      ),
    [configPayload, parsedConfig, request],
  );

  // 主地址是套餐地址且链接没带脚本时，按套餐额度查询（与导入逻辑同一条规则）
  const codingPlan = useMemo(() => {
    if (request?.resource !== "provider" || request.usageScript) {
      return undefined;
    }
    const id = linkCodingPlanProvider(request);
    return id ? CODING_PLAN_PROVIDERS.find((cp) => cp.id === id) : undefined;
  }, [request]);
  const usageEnabledAfterImport = request ? usageWillBeEnabled(request) : false;
  const additiveApp = isAdditiveLinkApp(request?.app);

  const handleParse = () => {
    void parseAndOpen(rawValue);
  };

  const handleImport = async () => {
    if (!request) {
      return;
    }

    setIsImporting(true);
    try {
      // 供应商和提示词的「立即生效」由用户在确认框里决定，覆盖链接里的值
      const payload =
        request.resource === "provider" || request.resource === "prompt"
          ? { ...request, enabled: activateAfterImport }
          : request;
      const result = await importFromDeepLink(payload);

      if (result.type === "provider") {
        await queryClient.invalidateQueries({
          queryKey: ["providers"],
          refetchType: "all",
        });
        // 累加式应用导入后会写进应用配置，「已添加」状态要跟着重读（上游 96113d13）
        if (request.app && appHas(request.app, "additive")) {
          await refreshAdditiveLiveState(queryClient, request.app);
        }
        // OpenCode 的运行时模型列表也要重新读
        if (request.app === "opencode") {
          await queryClient.invalidateQueries({
            queryKey: ["opencode", "runtime-models"],
          });
        }
        if (result.activationError !== undefined) {
          toast.warning(t("deeplink.importedNotSwitched"), {
            description: result.activationError,
            closeButton: true,
          });
        } else
          toast.success(t("deeplink.importSuccess"), {
            description: t("deeplink.importSuccessDescription", {
              name: request.name,
            }),
            closeButton: true,
          });
      } else if (result.type === "prompt") {
        window.dispatchEvent(
          new CustomEvent("prompt-imported", {
            detail: { app: request.app, id: result.id },
          }),
        );
        if (result.activationError !== undefined) {
          toast.warning(t("deeplink.promptImportedNotEnabled"), {
            description: result.activationError,
            closeButton: true,
          });
        } else
          toast.success(t("deeplink.promptImportSuccess"), {
            description: t("deeplink.promptImportSuccessDescription", {
              name: request.name,
            }),
            closeButton: true,
          });
      } else if (result.type === "mcp") {
        await queryClient.invalidateQueries({
          queryKey: ["mcp", "all"],
          refetchType: "all",
        });
        if (result.failed.length > 0) {
          toast.warning(t("deeplink.mcpPartialSuccess"), {
            description: t("deeplink.mcpPartialSuccessDescription", {
              success: result.importedCount,
              failed: result.failed.length,
            }),
            closeButton: true,
          });
        } else {
          toast.success(t("deeplink.mcpImportSuccess"), {
            description: t("deeplink.mcpImportSuccessDescription", {
              count: result.importedCount,
            }),
            closeButton: true,
          });
        }
      } else if (result.type === "skill") {
        await queryClient.invalidateQueries({
          queryKey: ["skills"],
          refetchType: "all",
        });
        toast.success(t("deeplink.skillImportSuccess"), {
          description: t("deeplink.skillImportSuccessDescription", {
            repo: result.key,
          }),
          closeButton: true,
        });
      }

      // 导入期间来了新链接把确认框换掉时，不能把新链接的确认框一起关掉
      if (shownRequestRef.current === request) {
        setOpen(false);
        resetState();
      }
    } catch (error) {
      toast.error(t("deeplink.importError"), {
        description: extractErrorMessage(error),
      });
    } finally {
      setIsImporting(false);
    }
  };

  const handleOpenChange = (nextOpen: boolean) => {
    setOpen(nextOpen);
    if (!nextOpen) {
      resetState();
    }
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader className="text-left">
          <DialogTitle>{t(getTitleKey(request))}</DialogTitle>
          <DialogDescription>{t(getDescriptionKey(request))}</DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          <div className="space-y-2">
            <label className="text-sm font-medium text-foreground">
              {t("deeplink.manualInput")}
            </label>
            <Textarea
              value={rawValue}
              onChange={(event) => setRawValue(event.target.value)}
              rows={4}
              placeholder="ccswitch://v1/import?resource=provider&app=claude&name=..."
              className="font-mono text-xs"
            />
            <div className="flex flex-wrap items-center gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={handleParse}
                disabled={isParsing}
              >
                <Wand2 className="mr-2 h-4 w-4" />
                {t("deeplink.parse")}
              </Button>
              <p className="text-xs text-muted-foreground">
                {t("deeplink.manualInputHint")}
              </p>
            </div>
          </div>

          {parseError && (
            <div className="rounded-lg border border-destructive/30 bg-destructive/10 p-3 text-sm text-destructive">
              {parseError}
            </div>
          )}

          {request && (
            <div className="max-h-[52vh] space-y-4 overflow-y-auto rounded-xl border border-border bg-muted/30 p-4">
              {request.resource === "provider" && (
                <div className="space-y-3">
                  {request.icon && (
                    <div className="flex justify-center pb-1 pt-2">
                      <ProviderIcon
                        icon={request.icon}
                        name={request.name || request.icon}
                        size={80}
                        className="drop-shadow-sm"
                      />
                    </div>
                  )}
                  <InfoRow
                    label={t("deeplink.app")}
                    value={request.app ? getAppLabel(request.app) : "-"}
                  />
                  <InfoRow
                    label={t("deeplink.providerName")}
                    value={request.name ?? "-"}
                  />
                  <InfoRow
                    label={t("deeplink.homepage")}
                    value={request.homepage ?? "-"}
                    mono
                  />
                  <div className="grid gap-1 sm:grid-cols-[120px_1fr] sm:gap-3">
                    <div className="text-sm font-medium text-muted-foreground">
                      {t("deeplink.endpoint")}
                    </div>
                    <div className="space-y-1 text-sm font-mono break-all">
                      {(request.endpoint ?? "-")
                        .split(",")
                        .map((endpoint) => endpoint.trim())
                        .filter(Boolean)
                        .map((endpoint, index, items) => (
                          <div
                            key={`${endpoint}-${index}`}
                            className={`${
                              index === 0
                                ? "font-medium"
                                : "text-muted-foreground"
                            } ${
                              classifyEndpoint(endpoint)
                                ? "text-yellow-700 dark:text-yellow-400"
                                : ""
                            }`}
                          >
                            {classifyEndpoint(endpoint) && "⚠ "}
                            {index === 0 ? "🔹 " : "└ "}
                            {endpoint}
                            {index === 0 && items.length > 1 && (
                              <span className="ml-2 text-xs text-muted-foreground">
                                ({t("deeplink.primaryEndpoint")})
                              </span>
                            )}
                          </div>
                        ))}
                    </div>
                  </div>
                  <InfoRow
                    label={t("deeplink.apiKey")}
                    value={
                      request.apiKey
                        ? maskValue("apiKey", request.apiKey)
                        : "****"
                    }
                    mono
                  />
                  {agyModels.length > 0 ? (
                    // Antigravity 的链接可以带多个模型，第一个是默认模型
                    <div className="grid gap-1 sm:grid-cols-[120px_1fr] sm:gap-3">
                      <div className="text-sm font-medium text-muted-foreground">
                        {t("deeplink.model")}
                      </div>
                      <ul className="space-y-2 text-sm">
                        {agyModels.map((model) => (
                          <li key={model.id}>
                            <div className="font-mono break-all">
                              {model.id}
                            </div>
                            {model.displayName && (
                              <div className="text-xs text-muted-foreground break-all">
                                {model.displayName}
                              </div>
                            )}
                            {model.levels.length > 0 && (
                              <div className="text-xs text-muted-foreground">
                                {t("provider.form.agy.effortVariants")}:{" "}
                                {model.levels.join(" / ")}
                              </div>
                            )}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ) : codexModels.length > 0 ? (
                    // Codex 的模型目录，第一个是默认模型
                    <div className="grid gap-1 sm:grid-cols-[120px_1fr] sm:gap-3">
                      <div className="text-sm font-medium text-muted-foreground">
                        {t("deeplink.model")}
                      </div>
                      <ul className="space-y-2 text-sm">
                        {codexModels.map((row) => (
                          <li key={row.model}>
                            <div className="font-mono break-all">
                              {row.model}
                            </div>
                            {row.displayName &&
                              row.displayName !== row.model && (
                                <div className="text-xs text-muted-foreground break-all">
                                  {row.displayName}
                                </div>
                              )}
                            {row.reasoningLevels && (
                              <div className="text-xs text-muted-foreground">
                                {t("codexConfig.catalogColumnReasoning")}:{" "}
                                {row.reasoningLevels.join(" / ")}
                              </div>
                            )}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ) : (
                    request.model && (
                      <InfoRow
                        label={t(
                          request.app === "claude" ||
                            request.app === "claude-desktop"
                            ? "deeplink.multiModel"
                            : "deeplink.model",
                        )}
                        value={request.model}
                        mono
                      />
                    )
                  )}
                  {request.haikuModel && (
                    <InfoRow
                      label={t("deeplink.haikuModel")}
                      value={request.haikuModel}
                      mono
                    />
                  )}
                  {request.sonnetModel && (
                    <InfoRow
                      label={t("deeplink.sonnetModel")}
                      value={request.sonnetModel}
                      mono
                    />
                  )}
                  {request.opusModel && (
                    <InfoRow
                      label={t("deeplink.opusModel")}
                      value={request.opusModel}
                      mono
                    />
                  )}
                  {request.fableModel && (
                    <InfoRow
                      label={t("deeplink.fableModel")}
                      value={request.fableModel}
                      mono
                    />
                  )}
                  {request.apiFormat && (
                    <InfoRow
                      label={t("deeplink.apiFormat")}
                      value={
                        API_FORMAT_LABELS[request.apiFormat] ??
                        request.apiFormat
                      }
                    />
                  )}
                  {request.notes && (
                    <InfoRow
                      label={t("deeplink.notes")}
                      value={request.notes}
                    />
                  )}
                  {(request.config || request.configUrl) && (
                    <InfoRow
                      label={t("deeplink.configSource")}
                      value={`${request.configUrl ? t("deeplink.configRemote") : t("deeplink.configEmbedded")}${
                        request.configFormat
                          ? ` (${request.configFormat.toUpperCase()})`
                          : ""
                      }`}
                    />
                  )}
                  {request.configUrl && (
                    <InfoRow
                      label={t("deeplink.configUrl")}
                      value={request.configUrl}
                      mono
                    />
                  )}
                  {providerConfigPreview && (
                    <PreviewCard title={t("deeplink.configDetails")}>
                      {providerConfigPreview.kind === "toml" ? (
                        <div className="space-y-3">
                          {Object.keys(providerConfigPreview.auth).length >
                            0 && (
                            <div className="space-y-2">
                              <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                                {t("deeplink.configAuth")}
                              </div>
                              <ConfigEntryList
                                entries={Object.entries(
                                  providerConfigPreview.auth,
                                )}
                              />
                            </div>
                          )}
                          {providerConfigPreview.tomlConfig && (
                            <div className="space-y-2">
                              <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                                {t("deeplink.configToml")}
                              </div>
                              <pre className="max-h-24 overflow-x-auto whitespace-pre-wrap rounded bg-background p-2 font-mono text-xs">
                                {providerConfigPreview.tomlConfig.slice(0, 300)}
                                {providerConfigPreview.tomlConfig.length > 300
                                  ? "..."
                                  : ""}
                              </pre>
                              {/* 导入时按白名单收（lib/deeplink/tomlLink.ts），原文不会整份导入 */}
                              <p className="text-xs text-muted-foreground">
                                {providerConfigPreview.app === "codex"
                                  ? t("deeplink.codexConfigScopeHint")
                                  : t("deeplink.grokConfigScopeHint")}
                              </p>
                            </div>
                          )}
                        </div>
                      ) : providerConfigPreview.kind === "claude" ||
                        providerConfigPreview.kind === "gemini" ? (
                        <ConfigEntryList
                          entries={Object.entries(providerConfigPreview.env)}
                        />
                      ) : (
                        <pre className="overflow-x-auto whitespace-pre-wrap text-xs">
                          {JSON.stringify(
                            providerConfigPreview.raw,
                            null,
                            2,
                          ).slice(0, 1200)}
                        </pre>
                      )}
                    </PreviewCard>
                  )}
                  {(request.usageScript ||
                    codingPlan ||
                    request.usageEnabled !== undefined ||
                    request.usageApiKey ||
                    request.usageBaseUrl ||
                    request.usageAccessToken ||
                    request.usageUserId ||
                    request.usageAutoInterval !== undefined) && (
                    <PreviewCard title={t("deeplink.usageScript")}>
                      <div className="space-y-3">
                        {/*
                          与导入逻辑 `usageWillBeEnabled` 严格对齐：链接写了就照办，
                          没写时带脚本或是套餐地址即启用。徽章必须显示实际会发生的事。
                        */}
                        <InfoRow
                          label={t("deeplink.usageScript")}
                          value={`${
                            usageEnabledAfterImport
                              ? t("deeplink.usageScriptEnabled")
                              : t("deeplink.usageScriptDisabled")
                          }${
                            codingPlan
                              ? ` · ${t("deeplink.usageCodingPlan", {
                                  name: codingPlan.label,
                                })}`
                              : ""
                          }`}
                        />
                        {request.usageScript && (
                          <div className="space-y-1">
                            <div className="text-sm font-medium text-muted-foreground">
                              {t("deeplink.usageScriptCode")}
                            </div>
                            <pre className="max-h-48 overflow-auto whitespace-pre-wrap break-all rounded border border-border bg-muted/40 p-2 font-mono text-xs">
                              {decodeDeeplinkPayload(
                                request.usageScript,
                                decodeBase64Utf8,
                              )}
                            </pre>
                            <div className="flex items-start gap-2 text-sm text-yellow-700 dark:text-yellow-300">
                              <span aria-hidden="true">⚠️</span>
                              <span>{t("deeplink.usageScriptWarning")}</span>
                            </div>
                          </div>
                        )}
                        {request.usageApiKey &&
                          request.usageApiKey !== request.apiKey && (
                            <InfoRow
                              label={t("deeplink.usageApiKey")}
                              value={maskValue(
                                "usageApiKey",
                                request.usageApiKey,
                              )}
                              mono
                            />
                          )}
                        {request.usageBaseUrl?.trim() &&
                          request.usageBaseUrl.trim() !==
                            request.endpoint?.trim() && (
                            <InfoRow
                              label={t("deeplink.usageBaseUrl")}
                              value={request.usageBaseUrl.trim()}
                              mono
                              risk={classifyEndpoint(
                                request.usageBaseUrl.trim(),
                              )}
                            />
                          )}
                        {request.usageAccessToken && (
                          <InfoRow
                            label={t("deeplink.usageAccessToken")}
                            value={maskValue(
                              "usageAccessToken",
                              request.usageAccessToken,
                            )}
                            mono
                          />
                        )}
                        {request.usageUserId && (
                          <InfoRow
                            label={t("deeplink.usageUserId")}
                            value={request.usageUserId}
                            mono
                          />
                        )}
                        {request.usageAutoInterval &&
                          request.usageAutoInterval > 0 && (
                            <InfoRow
                              label={t("deeplink.usageAutoInterval")}
                              value={t("deeplink.usageAutoIntervalValue", {
                                minutes: request.usageAutoInterval,
                              })}
                            />
                          )}
                      </div>
                    </PreviewCard>
                  )}
                  {/*
                    导入后是否立即生效由用户决定，链接里的 enabled 只是初始值。切换式应用打开后
                    会立即切到这家，客户端流量随之改走链接里的地址，所以打开时要给出提示。
                  */}
                  <ActivationSwitch
                    id="deeplink-activate-after-import"
                    label={
                      additiveApp && request.app
                        ? request.app === "pi"
                          ? t("deeplink.enableInPiAfterImport")
                          : t("deeplink.addToAppAfterImport", {
                              app: getAppLabel(request.app),
                            })
                        : t("deeplink.switchAfterImport")
                    }
                    checked={activateAfterImport}
                    onCheckedChange={setActivateAfterImport}
                  />
                  {activateAfterImport && !additiveApp && (
                    <div className="rounded-lg border border-yellow-500/30 bg-yellow-500/10 p-3 text-sm text-yellow-700 dark:text-yellow-300">
                      {t("deeplink.providerEnabledWarning")}
                    </div>
                  )}
                </div>
              )}

              {request.resource === "prompt" && (
                <div className="space-y-3">
                  <div className="text-lg font-semibold">
                    {t("deeplink.prompt.title")}
                  </div>
                  <InfoRow
                    label={t("deeplink.prompt.app")}
                    value={request.app ? getAppLabel(request.app) : "-"}
                  />
                  <InfoRow
                    label={t("deeplink.prompt.name")}
                    value={request.name ?? "-"}
                  />
                  {request.description && (
                    <InfoRow
                      label={t("deeplink.prompt.description")}
                      value={request.description}
                    />
                  )}
                  <PreviewCard title={t("deeplink.prompt.contentPreview")}>
                    <pre className="overflow-x-auto whitespace-pre-wrap text-xs">
                      {decodedPromptContent.slice(0, 1200)}
                      {decodedPromptContent.length > 1200 ? "..." : ""}
                    </pre>
                  </PreviewCard>
                  <ActivationSwitch
                    id="deeplink-prompt-enable-after-import"
                    label={t("deeplink.prompt.enableAfterImport")}
                    checked={activateAfterImport}
                    onCheckedChange={setActivateAfterImport}
                  />
                  {activateAfterImport && (
                    <div className="rounded-lg border border-yellow-500/30 bg-yellow-500/10 p-3 text-sm text-yellow-700 dark:text-yellow-300">
                      {t("deeplink.prompt.enabledWarning")}
                    </div>
                  )}
                </div>
              )}

              {request.resource === "mcp" && (
                <div className="space-y-3">
                  <div className="text-lg font-semibold">
                    {t("deeplink.mcp.title")}
                  </div>
                  <div className="space-y-2">
                    <div className="text-sm font-medium text-muted-foreground">
                      {t("deeplink.mcp.targetApps")}
                    </div>
                    <div className="flex flex-wrap gap-2">
                      {targetApps.length > 0 ? (
                        targetApps.map((app) => (
                          <span
                            key={app}
                            className="rounded-full bg-primary/10 px-2.5 py-1 text-xs text-primary"
                          >
                            {getAppLabel(app)}
                          </span>
                        ))
                      ) : (
                        <span className="text-sm text-muted-foreground">-</span>
                      )}
                    </div>
                  </div>
                  <div className="text-sm text-muted-foreground">
                    {t("deeplink.mcp.serverCount", {
                      count: Object.keys(mcpServers).length,
                    })}
                  </div>
                  {Object.keys(mcpServers).length > 0 && (
                    <PreviewCard title={t("deeplink.mcp.serverPreview")}>
                      <div className="space-y-2">
                        {Object.entries(mcpServers).map(([id, spec]) => {
                          const server =
                            spec &&
                            typeof spec === "object" &&
                            !Array.isArray(spec)
                              ? (spec as Record<string, unknown>)
                              : null;
                          const args = Array.isArray(server?.args)
                            ? server.args
                            : [];
                          const env =
                            server?.env && typeof server.env === "object"
                              ? (server.env as Record<string, unknown>)
                              : {};
                          const commandRisk = classifyCommand(
                            server?.command,
                            server?.args,
                          );
                          const headerGroups: Array<
                            [string, Array<[string, unknown]>]
                          > = server
                            ? (["headers", "http_headers"] as const)
                                .filter((field) => isPlainObject(server[field]))
                                .map((field) => [
                                  field === "headers"
                                    ? t("deeplink.mcp.headers")
                                    : "http_headers",
                                  Object.entries(
                                    server[field] as Record<string, unknown>,
                                  ),
                                ])
                            : [];
                          const extraEntries = server
                            ? Object.entries(server).filter(
                                ([key]) => !KNOWN_MCP_FIELDS.has(key),
                              )
                            : [];
                          return (
                            <div
                              key={id}
                              className="rounded-lg border border-border bg-background/70 p-3"
                            >
                              <div className="mb-1 text-sm font-medium">
                                {id}
                              </div>
                              <div className="space-y-1">
                                {server?.type !== undefined && (
                                  <McpRow
                                    label={t("deeplink.mcp.type")}
                                    value={formatPreviewValue(server.type)}
                                  />
                                )}
                                {server?.command !== undefined && (
                                  <McpRow
                                    label={t("deeplink.mcp.command")}
                                    value={formatPreviewValue(server.command)}
                                    risk={commandRisk}
                                  />
                                )}
                                {args.map((arg, index) => (
                                  <McpRow
                                    key={index}
                                    label={
                                      index === 0 ? t("deeplink.mcp.args") : ""
                                    }
                                    value={formatPreviewValue(arg)}
                                    risk={commandRisk}
                                  />
                                ))}
                                {server?.args !== undefined &&
                                  !Array.isArray(server.args) && (
                                    <McpRow
                                      label={t("deeplink.mcp.args")}
                                      value={formatPreviewValue(server.args)}
                                    />
                                  )}
                                {server?.cwd !== undefined && (
                                  <McpRow
                                    label={t("deeplink.mcp.cwd")}
                                    value={formatPreviewValue(server.cwd)}
                                    risk={classifyMcpField("cwd")}
                                  />
                                )}
                                {server?.url !== undefined && (
                                  <McpRow
                                    label={t("deeplink.mcp.url")}
                                    value={formatPreviewValue(server.url)}
                                    risk={classifyMcpUrlValue(server.url)}
                                  />
                                )}
                                {headerGroups.map(([groupLabel, entries]) =>
                                  entries.map(([key, value], index) => {
                                    const envRefRisk: RiskKind | null =
                                      containsEnvVarReference(value)
                                        ? "mcpDangerousField"
                                        : null;
                                    const display = formatPreviewValue(value);
                                    return (
                                      <McpRow
                                        key={`${groupLabel}-${key}`}
                                        label={index === 0 ? groupLabel : ""}
                                        value={`${key}=${
                                          envRefRisk
                                            ? display
                                            : maskValue(key, display)
                                        }`}
                                        risk={envRefRisk}
                                      />
                                    );
                                  }),
                                )}
                                {Object.entries(env).map(
                                  ([key, value], index) => (
                                    <McpRow
                                      key={key}
                                      label={
                                        index === 0 ? t("deeplink.mcp.env") : ""
                                      }
                                      value={`${key}=${maskValue(
                                        key,
                                        formatPreviewValue(value),
                                      )}`}
                                      risk={classifyEnvKey(key)}
                                    />
                                  ),
                                )}
                                {/* 其余扩展 / 未知字段完整展示，绝不静默丢弃；命中高危字段时原样展示（不脱敏环境变量名）并标红。 */}
                                {extraEntries.map(([key, value]) => {
                                  const fieldRisk =
                                    classifyMcpField(key) ??
                                    (MCP_URL_FIELDS.has(key.toLowerCase())
                                      ? classifyMcpUrlValue(value)
                                      : null);
                                  const display = formatPreviewValue(value);
                                  return (
                                    <McpRow
                                      key={`extra-${key}`}
                                      label={key}
                                      value={
                                        fieldRisk === "mcpDangerousField" ||
                                        typeof value !== "string"
                                          ? display
                                          : maskValue(key, display)
                                      }
                                      risk={fieldRisk}
                                    />
                                  );
                                })}
                                {!server && (
                                  <McpRow
                                    value={formatPreviewValue(spec)}
                                    label=""
                                  />
                                )}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    </PreviewCard>
                  )}
                  {!parsedConfig && request.config && (
                    <PreviewCard title={t("deeplink.mcp.rawPayload")}>
                      <pre className="max-h-48 overflow-auto whitespace-pre-wrap break-all font-mono text-xs text-yellow-700 dark:text-yellow-300">
                        {decodeDeeplinkPayload(
                          request.config,
                          decodeBase64Utf8,
                        )}
                      </pre>
                    </PreviewCard>
                  )}
                  {mcpRisks.length > 0 && (
                    <div className="space-y-1 rounded-lg border border-yellow-500/30 bg-yellow-500/10 p-3">
                      {mcpRisks.map((risk) => (
                        <div
                          key={risk}
                          className="flex items-start gap-2 text-sm text-yellow-700 dark:text-yellow-300"
                        >
                          <span aria-hidden="true">⚠️</span>
                          <span>{t(riskI18nKey(risk))}</span>
                        </div>
                      ))}
                    </div>
                  )}
                  <div className="rounded-lg border border-yellow-500/30 bg-yellow-500/10 p-3 text-sm text-yellow-700 dark:text-yellow-300">
                    {t("deeplink.mcp.enabledWarning")}
                  </div>
                </div>
              )}

              {request.resource === "skill" && (
                <div className="space-y-3">
                  <div className="text-lg font-semibold">
                    {t("deeplink.skill.title")}
                  </div>
                  <InfoRow
                    label={t("deeplink.skill.repo")}
                    value={request.repo ?? "-"}
                    mono
                  />
                  <InfoRow
                    label={t("deeplink.skill.directory")}
                    value={request.directory ?? "-"}
                    mono
                  />
                  <InfoRow
                    label={t("deeplink.skill.branch")}
                    value={request.branch || "main"}
                    mono
                  />
                  <div className="rounded-lg border border-blue-200 bg-blue-50 p-3 text-sm text-blue-700 dark:border-blue-800 dark:bg-blue-950/30 dark:text-blue-300">
                    <p>{t("deeplink.skill.hint")}</p>
                    <p className="mt-1">{t("deeplink.skill.hintDetail")}</p>
                  </div>
                </div>
              )}

              <div className="rounded-lg border border-yellow-500/30 bg-yellow-500/10 p-3 text-sm text-yellow-700 dark:text-yellow-300">
                <div className="flex items-start gap-2">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                  <span>{t("deeplink.warning")}</span>
                </div>
              </div>
            </div>
          )}
        </div>

        <DialogFooter>
          <Button
            variant="outline"
            onClick={() => handleOpenChange(false)}
            disabled={isImporting || isParsing}
          >
            {t("common.cancel")}
          </Button>
          <Button
            onClick={handleImport}
            disabled={!request || isImporting || isParsing}
          >
            {isImporting ? (
              <>
                <Download className="mr-2 h-4 w-4 animate-pulse" />
                {t("deeplink.importing")}
              </>
            ) : (
              <>
                <Link2 className="mr-2 h-4 w-4" />
                {t("deeplink.import")}
              </>
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function InfoRow({
  label,
  value,
  mono = false,
  risk = null,
}: {
  label: string;
  value: string;
  mono?: boolean;
  risk?: RiskKind | null;
}) {
  const { t } = useTranslation();
  return (
    <div className="grid gap-1 sm:grid-cols-[120px_1fr] sm:gap-3">
      <div className="text-sm font-medium text-muted-foreground">{label}</div>
      <div
        className={`${mono ? "break-all font-mono text-sm" : "break-words text-sm"}${
          risk ? " font-semibold text-yellow-700 dark:text-yellow-400" : ""
        }`}
      >
        {risk && <span aria-hidden="true">⚠ </span>}
        {value}
        {risk && (
          <div className="mt-0.5 font-sans text-xs font-normal">
            {t(riskI18nKey(risk))}
          </div>
        )}
      </div>
    </div>
  );
}

function ActivationSwitch({
  id,
  label,
  checked,
  onCheckedChange,
}: {
  id: string;
  label: string;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-4 border-t border-border pt-3">
      <label htmlFor={id} className="text-sm font-medium text-foreground">
        {label}
      </label>
      <Switch id={id} checked={checked} onCheckedChange={onCheckedChange} />
    </div>
  );
}

function PreviewCard({
  title,
  children,
}: {
  title: string;
  children: ReactNode;
}) {
  return (
    <div className="space-y-2 rounded-lg border border-border bg-background/80 p-3">
      <div className="text-sm font-medium text-muted-foreground">{title}</div>
      {children}
    </div>
  );
}

function McpRow({
  label,
  value,
  risk,
}: {
  label: string;
  value: string;
  risk?: RiskKind | null;
}) {
  const riskClass =
    risk === "mcpDangerousField"
      ? "font-semibold text-red-600 dark:text-red-400"
      : risk
        ? "font-semibold text-yellow-700 dark:text-yellow-400"
        : "";
  return (
    <div className="grid grid-cols-[minmax(4rem,auto)_1fr] gap-2 text-xs">
      <span className={`break-all ${riskClass || "text-muted-foreground"}`}>
        {label}
      </span>
      <span className={`break-all font-mono ${riskClass}`}>
        {risk && <span aria-hidden="true">⚠ </span>}
        {value}
      </span>
    </div>
  );
}

function ConfigEntryList({ entries }: { entries: Array<[string, unknown]> }) {
  return (
    <div className="space-y-1.5">
      {entries.map(([key, value]) => (
        <div key={key} className="grid grid-cols-2 gap-2 text-xs">
          <span
            className={`break-all font-mono ${
              classifyEnvKey(key)
                ? "font-semibold text-yellow-700 dark:text-yellow-400"
                : "text-muted-foreground"
            }`}
          >
            {classifyEnvKey(key) && <span aria-hidden="true">⚠ </span>}
            {key}
          </span>
          <span className="break-all font-mono">
            {maskValue(key, formatPreviewValue(value))}
          </span>
        </div>
      ))}
    </div>
  );
}
