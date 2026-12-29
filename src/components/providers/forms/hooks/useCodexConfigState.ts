import { useState, useCallback, useEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import {
  extractCodexAgentsMaxThreads,
  extractCodexAgentsString,
  extractCodexBaseUrl,
  extractCodexMultiAgentV2Total,
  setCodexAgentsMaxThreads,
  setCodexAgentsString,
  setCodexBaseUrl as setCodexBaseUrlInConfig,
  extractCodexModelName,
  setCodexModelName as setCodexModelNameInConfig,
} from "@/utils/codexConfigUtils";
import { normalizeTomlText } from "@/utils/textNormalization";
import type { CodexCatalogModel } from "@/types";
import { isGptModelId } from "@/lib/modelMetadata";

interface UseCodexConfigStateProps {
  initialData?: {
    settingsConfig?: Record<string, unknown>;
  };
}

/** 已保存的 modelCatalog.models 一项转成表单里的模型行（兼容 snake_case 旧字段） */
export function mapCodexCatalogModelForForm(item: any): CodexCatalogModel {
  const supportsParallelToolCalls =
    typeof item?.supportsParallelToolCalls === "boolean"
      ? item.supportsParallelToolCalls
      : typeof item?.supports_parallel_tool_calls === "boolean"
        ? item.supports_parallel_tool_calls
        : undefined;
  const inputModalities = Array.isArray(item?.inputModalities)
    ? item.inputModalities
    : Array.isArray(item?.input_modalities)
      ? item.input_modalities
      : undefined;
  const baseInstructions =
    typeof item?.baseInstructions === "string"
      ? item.baseInstructions
      : typeof item?.base_instructions === "string"
        ? item.base_instructions
        : undefined;
  const reasoningLevels = Array.isArray(item?.reasoningLevels)
    ? item.reasoningLevels
    : Array.isArray(item?.reasoning_levels)
      ? item.reasoning_levels
      : undefined;
  const defaultReasoningLevel =
    typeof item?.defaultReasoningLevel === "string"
      ? item.defaultReasoningLevel
      : typeof item?.default_reasoning_level === "string"
        ? item.default_reasoning_level
        : undefined;
  const toolMode = item?.toolMode ?? item?.tool_mode;
  return {
    model: typeof item?.model === "string" ? item.model : "",
    displayName:
      typeof item?.displayName === "string"
        ? item.displayName
        : typeof item?.display_name === "string"
          ? item.display_name
          : "",
    contextWindow:
      typeof item?.contextWindow === "string" ||
      typeof item?.contextWindow === "number"
        ? item.contextWindow
        : typeof item?.context_window === "string" ||
            typeof item?.context_window === "number"
          ? item.context_window
          : "",
    ...(typeof item?.fast === "boolean" ? { fast: item.fast } : {}),
    ...(typeof item?.lite === "boolean" ? { lite: item.lite } : {}),
    ...(toolMode === "direct" || toolMode === "code_mode_only"
      ? { toolMode }
      : {}),
    ...(supportsParallelToolCalls !== undefined
      ? { supportsParallelToolCalls }
      : {}),
    ...(inputModalities ? { inputModalities } : {}),
    ...(baseInstructions ? { baseInstructions } : {}),
    ...(reasoningLevels?.length ? { reasoningLevels } : {}),
    ...(defaultReasoningLevel ? { defaultReasoningLevel } : {}),
  };
}

/**
 * 卡上旧的「保留官方 Fast 档」（`modelCatalog.officialSpeedTiers`）已由逐行的 Fast 取代：
 * 打开过的卡，给没单独设过 Fast 的 GPT 模型补上 Fast=开启，保存时只存逐行的值。
 * 后端对没重新保存过的卡仍按旧开关生成目录，所以升级后不保存也不变。
 */
export function migrateLegacyOfficialSpeedTiers(
  models: CodexCatalogModel[],
  officialSpeedTiers: boolean,
): CodexCatalogModel[] {
  if (!officialSpeedTiers) return models;
  return models.map((model) =>
    model.fast === undefined && isGptModelId(model.model)
      ? { ...model, fast: true }
      : model,
  );
}

/** 编辑已有供应商时，从它的 settingsConfig 读出表单的初始值；没有可用的配置时为 null */
function readCodexInitialState(
  initialData: UseCodexConfigStateProps["initialData"],
) {
  const config = initialData?.settingsConfig;
  if (typeof config !== "object" || config === null) return null;
  const configStr =
    typeof (config as any).config === "string" ? (config as any).config : "";
  const auth = (config as any).auth || {};
  const modelCatalog = (config as any).modelCatalog;
  const rawCatalogModels = Array.isArray(modelCatalog?.models)
    ? modelCatalog.models
    : [];
  return {
    config: configStr as string,
    auth: JSON.stringify(auth, null, 2),
    catalogModels: migrateLegacyOfficialSpeedTiers(
      rawCatalogModels
        .map(mapCodexCatalogModelForForm)
        .filter((item: CodexCatalogModel) =>
          item.model.trim(),
        ) as CodexCatalogModel[],
      modelCatalog?.officialSpeedTiers === true,
    ),
    autoReviewModel:
      typeof modelCatalog?.autoReviewModel === "string"
        ? (modelCatalog.autoReviewModel.trim() as string)
        : "",
    baseUrl: extractCodexBaseUrl(configStr) || "",
    modelName: extractCodexModelName(configStr) || "",
    apiKey:
      auth && typeof auth.OPENAI_API_KEY === "string"
        ? (auth.OPENAI_API_KEY as string)
        : undefined,
  };
}

/**
 * 管理 Codex 配置状态
 * Codex 配置包含两部分：auth.json (JSON) 和 config.toml (TOML 字符串)
 */
export function useCodexConfigState({ initialData }: UseCodexConfigStateProps) {
  const { t } = useTranslation();
  // 初始值直接按 initialData 算好，不在挂载后的 effect 里再设一遍：那样每次打开编辑页
  // 整张表单都要多渲染几轮（上游 d0e47b2d）。
  const [initial] = useState(() => readCodexInitialState(initialData));
  const [codexAuth, setCodexAuthState] = useState(initial?.auth ?? "");
  const [codexConfig, setCodexConfigState] = useState(initial?.config ?? "");
  const [codexApiKey, setCodexApiKey] = useState(initial?.apiKey ?? "");
  const [codexBaseUrl, setCodexBaseUrl] = useState(initial?.baseUrl ?? "");
  const [codexModelName, setCodexModelName] = useState(
    initial?.modelName ?? "",
  );
  const [codexCatalogModels, setCodexCatalogModels] = useState<
    CodexCatalogModel[]
  >(initial?.catalogModels ?? []);
  // 自动审批（Auto Review）用的模型：`modelCatalog.autoReviewModel`，空串 = 用 Codex 的默认
  const [codexAutoReviewModel, setCodexAutoReviewModel] = useState(
    initial?.autoReviewModel ?? "",
  );
  const [codexAuthError, setCodexAuthError] = useState("");

  const isUpdatingCodexBaseUrlRef = useRef(false);
  const isUpdatingCodexModelNameRef = useRef(false);

  // initialData 之后换了（编辑模式）：重新读一遍。挂载时的那份已经用作初始值。
  const initializedFor = useRef(initialData);
  useEffect(() => {
    if (initializedFor.current === initialData) return;
    initializedFor.current = initialData;
    const next = readCodexInitialState(initialData);
    if (!next) return;
    setCodexAuthState(next.auth);
    setCodexConfigState(next.config);
    setCodexAutoReviewModel(next.autoReviewModel);
    setCodexCatalogModels(next.catalogModels);
    if (next.baseUrl) {
      setCodexBaseUrl(next.baseUrl);
    }
    if (next.modelName) {
      setCodexModelName(next.modelName);
    }
    if (next.apiKey !== undefined) {
      setCodexApiKey(next.apiKey);
    }
  }, [initialData]);

  // 与 TOML 配置保持基础 URL 同步
  useEffect(() => {
    if (isUpdatingCodexBaseUrlRef.current) {
      return;
    }
    const extracted = extractCodexBaseUrl(codexConfig) || "";
    setCodexBaseUrl((prev) => (prev === extracted ? prev : extracted));
  }, [codexConfig]);

  // 与 TOML 配置保持模型名称同步
  useEffect(() => {
    if (isUpdatingCodexModelNameRef.current) {
      return;
    }
    const extracted = extractCodexModelName(codexConfig) || "";
    setCodexModelName((prev) => (prev === extracted ? prev : extracted));
  }, [codexConfig]);

  // 获取 API Key（从 auth JSON）
  const getCodexAuthApiKey = useCallback((authString: string): string => {
    try {
      const auth = JSON.parse(authString || "{}");
      return typeof auth.OPENAI_API_KEY === "string" ? auth.OPENAI_API_KEY : "";
    } catch {
      return "";
    }
  }, []);

  // 从 codexAuth 中提取并同步 API Key
  useEffect(() => {
    const extractedKey = getCodexAuthApiKey(codexAuth);
    if (extractedKey !== codexApiKey) {
      setCodexApiKey(extractedKey);
    }
  }, [codexAuth, codexApiKey]);

  // 验证 Codex Auth JSON
  const validateCodexAuth = useCallback(
    (value: string): string => {
      if (!value.trim()) return "";
      try {
        const parsed = JSON.parse(value);
        if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
          return t("jsonEditor.mustBeObject");
        }
        return "";
      } catch {
        return t("jsonEditor.invalidJson");
      }
    },
    [t],
  );

  // 设置 auth 并验证
  const setCodexAuth = useCallback(
    (value: string) => {
      setCodexAuthState(value);
      setCodexAuthError(validateCodexAuth(value));
    },
    [validateCodexAuth],
  );

  // 设置 config (支持函数更新)
  const setCodexConfig = useCallback(
    (value: string | ((prev: string) => string)) => {
      setCodexConfigState((prev) =>
        typeof value === "function"
          ? (value as (input: string) => string)(prev)
          : value,
      );
    },
    [],
  );

  // 处理 Codex API Key 输入并写回 auth.json
  const handleCodexApiKeyChange = useCallback(
    (key: string) => {
      const trimmed = key.trim();
      setCodexApiKey(trimmed);
      try {
        const auth = JSON.parse(codexAuth || "{}");
        auth.OPENAI_API_KEY = trimmed;
        setCodexAuth(JSON.stringify(auth, null, 2));
      } catch {
        // ignore
      }
    },
    [codexAuth, setCodexAuth],
  );

  // 处理 Codex Base URL 变化
  const handleCodexBaseUrlChange = useCallback(
    (url: string) => {
      const sanitized = url.trim();
      setCodexBaseUrl(sanitized);

      isUpdatingCodexBaseUrlRef.current = true;
      setCodexConfig((prev) => setCodexBaseUrlInConfig(prev, sanitized));
      setTimeout(() => {
        isUpdatingCodexBaseUrlRef.current = false;
      }, 0);
    },
    [setCodexConfig],
  );

  // 处理 Codex Model Name 变化
  const handleCodexModelNameChange = useCallback(
    (modelName: string) => {
      const sanitized = modelName.replace(/[\u0000-\u001f\u007f]/g, "").trim();
      setCodexModelName(sanitized);

      isUpdatingCodexModelNameRef.current = true;
      setCodexConfig((prev) => setCodexModelNameInConfig(prev, sanitized));
      setTimeout(() => {
        isUpdatingCodexModelNameRef.current = false;
      }, 0);
    },
    [setCodexConfig],
  );

  // 处理 config 变化（同步 Base URL 和 Model Name）
  const handleCodexConfigChange = useCallback(
    (value: string) => {
      // 归一化中文/全角/弯引号，避免 TOML 解析报错
      const normalized = normalizeTomlText(value);
      setCodexConfig(normalized);

      if (!isUpdatingCodexBaseUrlRef.current) {
        const extracted = extractCodexBaseUrl(normalized) || "";
        if (extracted !== codexBaseUrl) {
          setCodexBaseUrl(extracted);
        }
      }

      if (!isUpdatingCodexModelNameRef.current) {
        const extractedModel = extractCodexModelName(normalized) || "";
        if (extractedModel !== codexModelName) {
          setCodexModelName(extractedModel);
        }
      }
    },
    [setCodexConfig, codexBaseUrl, codexModelName],
  );

  // 子代理的默认模型和推理强度（`[agents]` 表）：直接从 TOML 读，改动实时写回，清空则删键
  const codexSubagentModel = useMemo(
    () => extractCodexAgentsString(codexConfig, "default_subagent_model") || "",
    [codexConfig],
  );
  const codexSubagentReasoningEffort = useMemo(
    () =>
      extractCodexAgentsString(
        codexConfig,
        "default_subagent_reasoning_effort",
      ) || "",
    [codexConfig],
  );

  const handleCodexSubagentModelChange = useCallback(
    (model: string) => {
      const sanitized = model.replace(/[\u0000-\u001f\u007f]/g, "").trim();
      setCodexConfig((prev) =>
        setCodexAgentsString(prev, "default_subagent_model", sanitized),
      );
    },
    [setCodexConfig],
  );

  const handleCodexSubagentReasoningEffortChange = useCallback(
    (effort: string) => {
      setCodexConfig((prev) =>
        setCodexAgentsString(prev, "default_subagent_reasoning_effort", effort),
      );
    },
    [setCodexConfig],
  );

  // 子代理并发上限（`[agents] max_threads`）：Codex 的全局设置，保存时写进 live，不随供应商切换。
  // 只收数字，清空或 0 删键，回到 Codex 默认值
  const codexAgentMaxThreads = useMemo(
    () => extractCodexAgentsMaxThreads(codexConfig)?.toString() ?? "",
    [codexConfig],
  );
  const codexMultiAgentV2Total = useMemo(
    () => extractCodexMultiAgentV2Total(codexConfig),
    [codexConfig],
  );

  const handleCodexAgentMaxThreadsChange = useCallback(
    (value: string) => {
      const digits = value.replace(/\D/g, "").slice(0, 4);
      setCodexConfig((prev) =>
        setCodexAgentsMaxThreads(prev, digits ? Number(digits) : undefined),
      );
    },
    [setCodexConfig],
  );

  // 重置配置（用于预设切换）
  const resetCodexConfig = useCallback(
    (
      auth: Record<string, unknown>,
      config: string,
      modelCatalogModels: CodexCatalogModel[] = [],
    ) => {
      const authString = JSON.stringify(auth, null, 2);
      setCodexAuth(authString);
      setCodexConfig(config);
      setCodexCatalogModels(modelCatalogModels);
      setCodexAutoReviewModel("");

      const baseUrl = extractCodexBaseUrl(config);
      if (baseUrl) {
        setCodexBaseUrl(baseUrl);
      }

      const modelName = extractCodexModelName(config);
      if (modelName) {
        setCodexModelName(modelName);
      } else {
        setCodexModelName("");
      }

      // 提取 API Key
      try {
        if (auth && typeof auth.OPENAI_API_KEY === "string") {
          setCodexApiKey(auth.OPENAI_API_KEY);
        } else {
          setCodexApiKey("");
        }
      } catch {
        setCodexApiKey("");
      }
    },
    [setCodexAuth, setCodexConfig],
  );

  return {
    codexAuth,
    codexConfig,
    codexApiKey,
    codexBaseUrl,
    codexModelName,
    codexCatalogModels,
    codexAutoReviewModel,
    codexSubagentModel,
    codexSubagentReasoningEffort,
    codexAgentMaxThreads,
    codexMultiAgentV2Total,
    codexAuthError,
    setCodexAuth,
    setCodexConfig,
    setCodexCatalogModels,
    setCodexAutoReviewModel,
    handleCodexApiKeyChange,
    handleCodexBaseUrlChange,
    handleCodexModelNameChange,
    handleCodexSubagentModelChange,
    handleCodexSubagentReasoningEffortChange,
    handleCodexAgentMaxThreadsChange,
    handleCodexConfigChange,
    resetCodexConfig,
    getCodexAuthApiKey,
    validateCodexAuth,
  };
}
