import { useState, useCallback } from "react";
import type { OpenCodeModel, OpenCodeProviderConfig } from "@/types";
import { isPlainObject } from "@/lib/requestOverrides";
import {
  OPENCODE_DEFAULT_NPM,
  OPENCODE_DEFAULT_CONFIG,
  OPENCODE_EXTRA_OPTION_DRAFT_PREFIX,
  OPENCODE_HEADER_DRAFT_PREFIX,
  mergeOpencodeExtraOptionRows,
  parseOpencodeConfig,
  toOpencodeExtraOptions,
} from "../helpers/opencodeFormUtils";

interface UseOpencodeFormStateParams {
  initialData?: {
    settingsConfig?: Record<string, unknown>;
  };
  appId: string;
  providerId?: string;
  onSettingsConfigChange: (config: string) => void;
  getSettingsConfig: () => string;
}

export interface OpencodeFormState {
  opencodeProviderKey: string;
  setOpencodeProviderKey: (key: string) => void;
  opencodeNpm: string;
  opencodeApiKey: string;
  opencodeBaseUrl: string;
  opencodeHeaders: Record<string, string>;
  opencodeModels: Record<string, OpenCodeModel>;
  opencodeExtraOptions: Record<string, string>;
  handleOpencodeNpmChange: (npm: string) => void;
  handleOpencodeApiKeyChange: (apiKey: string) => void;
  handleOpencodeBaseUrlChange: (baseUrl: string) => void;
  handleOpencodeHeadersChange: (headers: Record<string, string>) => void;
  handleOpencodeModelsChange: (models: Record<string, OpenCodeModel>) => void;
  handleOpencodeExtraOptionsChange: (options: Record<string, string>) => void;
  resetOpencodeState: (config?: OpenCodeProviderConfig) => void;
  syncOpencodeStateFromConfig: (json: string) => void;
}

export function useOpencodeFormState({
  initialData,
  appId,
  providerId,
  onSettingsConfigChange,
  getSettingsConfig,
}: UseOpencodeFormStateParams): OpencodeFormState {
  const initialOpencodeConfig =
    appId === "opencode"
      ? parseOpencodeConfig(initialData?.settingsConfig)
      : null;
  const initialOpencodeOptions = initialOpencodeConfig?.options || {};

  const [opencodeProviderKey, setOpencodeProviderKey] = useState<string>(() => {
    if (appId !== "opencode") return "";
    return providerId || "";
  });

  const [opencodeNpm, setOpencodeNpm] = useState<string>(() => {
    if (appId !== "opencode") return OPENCODE_DEFAULT_NPM;
    return initialOpencodeConfig?.npm ?? OPENCODE_DEFAULT_NPM;
  });

  const [opencodeApiKey, setOpencodeApiKey] = useState<string>(() => {
    if (appId !== "opencode") return "";
    const value = initialOpencodeOptions.apiKey;
    return typeof value === "string" ? value : "";
  });

  const [opencodeBaseUrl, setOpencodeBaseUrl] = useState<string>(() => {
    if (appId !== "opencode") return "";
    const value = initialOpencodeOptions.baseURL;
    return typeof value === "string" ? value : "";
  });

  const [opencodeHeaders, setOpencodeHeaders] = useState<
    Record<string, string>
  >(() => {
    if (appId !== "opencode") return {};
    const headers = initialOpencodeOptions.headers;
    return headers && typeof headers === "object"
      ? (headers as Record<string, string>)
      : {};
  });

  const [opencodeModels, setOpencodeModels] = useState<
    Record<string, OpenCodeModel>
  >(() => {
    if (appId !== "opencode") return {};
    return renderableModels(initialOpencodeConfig?.models);
  });

  const [opencodeExtraOptions, setOpencodeExtraOptions] = useState<
    Record<string, string>
  >(() => {
    if (appId !== "opencode") return {};
    return toOpencodeExtraOptions(initialOpencodeOptions);
  });

  const updateOpencodeSettings = useCallback(
    (updater: (config: Record<string, any>) => void) => {
      try {
        const config = JSON.parse(
          getSettingsConfig() || OPENCODE_DEFAULT_CONFIG,
        ) as Record<string, any>;
        updater(config);
        onSettingsConfigChange(JSON.stringify(config, null, 2));
      } catch {}
    },
    [getSettingsConfig, onSettingsConfigChange],
  );

  const handleOpencodeNpmChange = useCallback(
    (npm: string) => {
      setOpencodeNpm(npm);
      updateOpencodeSettings((config) => {
        config.npm = npm;
      });
    },
    [updateOpencodeSettings],
  );

  const handleOpencodeApiKeyChange = useCallback(
    (apiKey: string) => {
      setOpencodeApiKey(apiKey);
      updateOpencodeSettings((config) => {
        if (!config.options) config.options = {};
        config.options.apiKey = apiKey;
      });
    },
    [updateOpencodeSettings],
  );

  const handleOpencodeBaseUrlChange = useCallback(
    (baseUrl: string) => {
      setOpencodeBaseUrl(baseUrl);
      updateOpencodeSettings((config) => {
        if (!config.options) config.options = {};
        config.options.baseURL = baseUrl.trim().replace(/\/+$/, "");
      });
    },
    [updateOpencodeSettings],
  );

  const handleOpencodeModelsChange = useCallback(
    (models: Record<string, OpenCodeModel>) => {
      setOpencodeModels(models);
      updateOpencodeSettings((config) => {
        config.models = models;
      });
    },
    [updateOpencodeSettings],
  );

  const handleOpencodeHeadersChange = useCallback(
    (headers: Record<string, string>) => {
      setOpencodeHeaders(headers);
      updateOpencodeSettings((config) => {
        if (!config.options) config.options = {};
        const nextHeaders = Object.fromEntries(
          Object.entries(headers)
            .map(([key, value]) => [key.trim(), value] as const)
            .filter(
              ([key]) => key && !key.startsWith(OPENCODE_HEADER_DRAFT_PREFIX),
            ),
        );
        if (Object.keys(nextHeaders).length > 0) {
          config.options.headers = nextHeaders;
        } else {
          delete config.options.headers;
        }
      });
    },
    [updateOpencodeSettings],
  );

  const handleOpencodeExtraOptionsChange = useCallback(
    (options: Record<string, string>) => {
      setOpencodeExtraOptions(options);
      updateOpencodeSettings((config) => {
        if (!config.options) config.options = {};
        mergeOpencodeExtraOptionRows(config.options, options);
      });
    },
    [updateOpencodeSettings],
  );

  const resetOpencodeState = useCallback((config?: OpenCodeProviderConfig) => {
    setOpencodeProviderKey("");
    setOpencodeNpm(config?.npm ?? OPENCODE_DEFAULT_NPM);
    setOpencodeBaseUrl(config?.options?.baseURL || "");
    setOpencodeApiKey(config?.options?.apiKey || "");
    setOpencodeHeaders(config?.options?.headers || {});
    setOpencodeModels(config?.models || {});
    setOpencodeExtraOptions(toOpencodeExtraOptions(config?.options || {}));
  }, []);

  // JSON 编辑框直接写 settingsConfig。把手改或粘贴的声明同步回结构化字段，否则它们
  // 一直显示旧值，下一次结构化编辑（比如加模型）会把粘贴的内容盖掉。
  // 完整配置（`provider.<id>`）不是结构化字段能显示的，原样不动。
  const syncOpencodeStateFromConfig = useCallback((json: string) => {
    let parsed: unknown;
    try {
      parsed = JSON.parse(json);
    } catch {
      return;
    }
    if (
      !isPlainObject(parsed) ||
      ["provider", "providers"].some((key) => key in parsed)
    ) {
      return;
    }
    const config = parseOpencodeConfig(parsed);
    const options = config.options || {};
    setOpencodeNpm(typeof config.npm === "string" ? config.npm : "");
    setOpencodeBaseUrl(
      typeof options.baseURL === "string" ? options.baseURL : "",
    );
    setOpencodeApiKey(typeof options.apiKey === "string" ? options.apiKey : "");
    // 还没填键名的行只存在于结构化状态里，保留
    setOpencodeHeaders((prev) => ({
      ...(isPlainObject(options.headers)
        ? (options.headers as Record<string, string>)
        : {}),
      ...keepDraftRows(prev, OPENCODE_HEADER_DRAFT_PREFIX),
    }));
    setOpencodeModels(renderableModels(config.models));
    setOpencodeExtraOptions((prev) => ({
      ...toOpencodeExtraOptions(options),
      ...keepDraftRows(prev, OPENCODE_EXTRA_OPTION_DRAFT_PREFIX),
    }));
  }, []);

  return {
    opencodeProviderKey,
    setOpencodeProviderKey,
    opencodeNpm,
    opencodeApiKey,
    opencodeBaseUrl,
    opencodeHeaders,
    opencodeModels,
    opencodeExtraOptions,
    handleOpencodeNpmChange,
    handleOpencodeApiKeyChange,
    handleOpencodeBaseUrlChange,
    handleOpencodeHeadersChange,
    handleOpencodeModelsChange,
    handleOpencodeExtraOptionsChange,
    resetOpencodeState,
    syncOpencodeStateFromConfig,
  };
}

function keepDraftRows(
  rows: Record<string, string>,
  prefix: string,
): Record<string, string> {
  return Object.fromEntries(
    Object.entries(rows).filter(([key]) => key.startsWith(prefix)),
  );
}

// 结构化编辑器把每个模型当对象渲染
function renderableModels(models: unknown): Record<string, OpenCodeModel> {
  if (!isPlainObject(models)) return {};
  return Object.fromEntries(
    Object.entries(models).filter(([, model]) => isPlainObject(model)),
  ) as Record<string, OpenCodeModel>;
}
