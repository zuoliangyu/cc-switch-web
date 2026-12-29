import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, ChevronRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { modelFetchRequestHeaders } from "@/lib/api/model-fetch";
import {
  buildLocalProxyRequestOverrides,
  formatRequestOverrideObject,
} from "@/lib/requestOverrides";
import type { ProviderMeta } from "@/types";
import { CustomUserAgentField } from "./CustomUserAgentField";
import { LocalProxyRequestOverridesField } from "./LocalProxyRequestOverridesField";
import {
  UpstreamStreamModeField,
  toUpstreamStreamModeChoice,
  upstreamStreamModeMeta,
  type UpstreamStreamModeChoice,
} from "./UpstreamStreamModeField";

/** Claude Desktop 表单「高级选项」的状态：自定义 User-Agent、上游流式、请求覆盖。 */
export function useClaudeDesktopAdvancedOptions(
  initialMeta: ProviderMeta | undefined,
) {
  const [customUserAgent, setCustomUserAgent] = useState(
    initialMeta?.customUserAgent ?? "",
  );
  const [headersOverride, setHeadersOverride] = useState(() =>
    formatRequestOverrideObject(
      initialMeta?.localProxyRequestOverrides?.headers,
    ),
  );
  const [bodyOverride, setBodyOverride] = useState(() =>
    formatRequestOverrideObject(initialMeta?.localProxyRequestOverrides?.body),
  );
  const [upstreamStreamMode, setUpstreamStreamMode] =
    useState<UpstreamStreamModeChoice>(() =>
      toUpstreamStreamModeChoice(initialMeta?.upstreamStreamMode),
    );
  // 已经填过才默认展开
  const [expanded, setExpanded] = useState(
    Boolean(
      customUserAgent ||
      headersOverride ||
      bodyOverride ||
      upstreamStreamMode !== "auto",
    ),
  );

  return {
    customUserAgent,
    setCustomUserAgent,
    headersOverride,
    setHeadersOverride,
    bodyOverride,
    setBodyOverride,
    upstreamStreamMode,
    setUpstreamStreamMode,
    expanded,
    setExpanded,
    /** 预设不带这几项：换预设时清空，避免上一个供应商的设置留给下一家。 */
    reset: () => {
      setCustomUserAgent("");
      setHeadersOverride("");
      setBodyOverride("");
      setUpstreamStreamMode("auto");
    },
    /** 获取模型列表时要带上的自定义请求头。 */
    modelFetchHeaders: () => modelFetchRequestHeaders(headersOverride),
    /** 要存进 meta 的几项；请求覆盖格式不对时只返回 error。 */
    buildMeta: (): { error?: string; meta?: Partial<ProviderMeta> } => {
      const { error, overrides } = buildLocalProxyRequestOverrides(
        headersOverride,
        bodyOverride,
      );
      if (error) return { error };
      return {
        meta: {
          customUserAgent: customUserAgent.trim() || undefined,
          localProxyRequestOverrides: overrides,
          upstreamStreamMode: upstreamStreamModeMeta(upstreamStreamMode),
        },
      };
    },
  };
}

interface ClaudeDesktopAdvancedOptionsProps {
  options: ReturnType<typeof useClaudeDesktopAdvancedOptions>;
}

/** Claude Desktop 表单的「高级选项」，字段与 Claude Code 表单相同（#10358）。 */
export function ClaudeDesktopAdvancedOptions({
  options,
}: ClaudeDesktopAdvancedOptionsProps) {
  const { t } = useTranslation();

  return (
    <Collapsible
      open={options.expanded}
      onOpenChange={options.setExpanded}
      className="rounded-lg border border-border-default p-4"
    >
      <CollapsibleTrigger asChild>
        <Button
          type="button"
          variant={null}
          size="sm"
          className="h-8 w-full justify-start gap-1.5 px-0 text-sm font-medium text-foreground hover:opacity-70"
        >
          {options.expanded ? (
            <ChevronDown className="h-4 w-4" />
          ) : (
            <ChevronRight className="h-4 w-4" />
          )}
          {t("providerForm.advancedOptionsToggle")}
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent className="space-y-4 pt-2">
        <p className="text-xs leading-relaxed text-muted-foreground">
          {t("codexConfig.routeOnlySettingsHint")}
        </p>
        <CustomUserAgentField
          id="claude-desktop-custom-user-agent"
          value={options.customUserAgent}
          onChange={options.setCustomUserAgent}
          help={t("providerForm.customUserAgentHelp")}
        />
        <div className="space-y-3 border-t border-border-default pt-3">
          <UpstreamStreamModeField
            id="claude-desktop-upstream-stream-mode"
            value={options.upstreamStreamMode}
            onChange={options.setUpstreamStreamMode}
          />
          <LocalProxyRequestOverridesField
            headersJson={options.headersOverride}
            bodyJson={options.bodyOverride}
            onHeadersJsonChange={options.setHeadersOverride}
            onBodyJsonChange={options.setBodyOverride}
            help={t("providerForm.localProxyRequestOverridesHelp")}
          />
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}
