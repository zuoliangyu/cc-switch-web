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
import { BillingMultiplierField } from "./BillingMultiplierField";
import { PeakPricingField } from "./PeakPricingField";
import { CustomUserAgentField } from "./CustomUserAgentField";
import { LocalProxyRequestOverridesField } from "./LocalProxyRequestOverridesField";
import {
  UpstreamStreamModeField,
  toUpstreamStreamModeChoice,
  upstreamStreamModeMeta,
  type UpstreamStreamModeChoice,
} from "./UpstreamStreamModeField";

/** 费用倍率输入框的元素 id，保存校验靠它跳过去 */
export const BILLING_MULTIPLIER_FIELD = "claude-desktop-billing-multiplier";

/** Claude Desktop 表单「高级选项」的状态：峰谷计价、费用倍率、自定义 User-Agent、上游流式、请求覆盖。 */
export function useClaudeDesktopAdvancedOptions(
  initialMeta: ProviderMeta | undefined,
) {
  // 路由模式下的请求按它计费（后端 billing_multiplier），和 Claude Code 表单同一字段
  const [billingMultiplier, setBillingMultiplier] = useState(
    initialMeta?.billingMultiplier ?? "",
  );
  const [peakPricing, setPeakPricing] = useState(initialMeta?.peakPricing);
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
      billingMultiplier ||
      peakPricing !== undefined ||
      customUserAgent ||
      headersOverride ||
      bodyOverride ||
      upstreamStreamMode !== "auto",
    ),
  );

  return {
    billingMultiplier,
    setBillingMultiplier,
    peakPricing,
    setPeakPricing,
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
    /**
     * 预设不带这几项：换预设时清空，避免上一个供应商的设置留给下一家。
     * 费用倍率和峰谷计价保留（同上游）。
     */
    reset: () => {
      setCustomUserAgent("");
      setHeadersOverride("");
      setBodyOverride("");
      setUpstreamStreamMode("auto");
    },
    /** 获取模型列表时要带上的自定义请求头。 */
    modelFetchHeaders: () => modelFetchRequestHeaders(headersOverride),
    /** 要存进 meta 的几项；格式不对的已由表单的保存校验（`routeOptionIssues`）拦下。 */
    buildMeta: (): Partial<ProviderMeta> => ({
      billingMultiplier: billingMultiplier.trim() || undefined,
      peakPricing,
      customUserAgent: customUserAgent.trim() || undefined,
      localProxyRequestOverrides: buildLocalProxyRequestOverrides(
        headersOverride,
        bodyOverride,
      ).overrides,
      upstreamStreamMode: upstreamStreamModeMeta(upstreamStreamMode),
    }),
  };
}

interface ClaudeDesktopAdvancedOptionsProps {
  options: ReturnType<typeof useClaudeDesktopAdvancedOptions>;
  /** 峰谷计价没动过时按地址决定默认值 */
  baseUrl: string;
}

/** Claude Desktop 表单的「高级选项」，字段与 Claude Code 表单相同（#10358）。 */
export function ClaudeDesktopAdvancedOptions({
  options,
  baseUrl,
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
        <PeakPricingField
          id="claude-desktop-peak-pricing"
          value={options.peakPricing}
          baseUrl={baseUrl}
          onChange={options.setPeakPricing}
        />
        <p className="text-xs leading-relaxed text-muted-foreground">
          {t("codexConfig.routeOnlySettingsHint")}
        </p>
        <BillingMultiplierField
          id={BILLING_MULTIPLIER_FIELD}
          value={options.billingMultiplier}
          onChange={options.setBillingMultiplier}
        />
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
