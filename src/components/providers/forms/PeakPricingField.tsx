import { useTranslation } from "react-i18next";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { HelpTip } from "@/components/ui/help-tip";
import { urlHostPattern } from "@/utils/urlHostPattern";

/** 没动过开关时默认打开的地址，和后端 `peak_pricing::KNOWN_PROVIDERS` 的默认值一致。 */
const ON_BY_DEFAULT = [
  urlHostPattern(
    String.raw`(?:api\.deepseek\.com|aliyuncs\.com|api\.minimax\.(?:cn|io)|api\.minimaxi\.com|api\.cline\.bot|ollama\.com|api\.commandcode\.ai)`,
  ),
  // 同域名的 Zen 是固定价
  urlHostPattern(
    String.raw`opencode\.ai`,
    String.raw`/(?:zen|inference)/go(?:[/?#]|\s*$)`,
  ),
];

export function peakPricingOnByDefault(baseUrl: string): boolean {
  return ON_BY_DEFAULT.some((pattern) => pattern.test(baseUrl));
}

interface PeakPricingFieldProps {
  /** 开关的 id（用于 label htmlFor）；各表单传入各自唯一值。 */
  id: string;
  /** `undefined` = 没动过，跟着地址走 */
  value: boolean | undefined;
  baseUrl: string;
  onChange: (value: boolean | undefined) => void;
}

/**
 * DeepSeek 峰谷计价开关（Claude Code / Claude Desktop / Codex / Grok Build / Antigravity 表单共用）。
 * 直连和路由都生效，所以放在「只在路由、聚合模式下生效」那一组前面。
 */
export function PeakPricingField({
  id,
  value,
  baseUrl,
  onChange,
}: PeakPricingFieldProps) {
  const { t } = useTranslation();
  const automatic = peakPricingOnByDefault(baseUrl);
  const label = t("providerForm.peakPricing");

  return (
    <div className="flex items-center justify-between gap-4">
      <div className="flex items-center gap-0.5">
        <Label htmlFor={id}>{label}</Label>
        <HelpTip title={label}>{t("providerForm.peakPricingHelp")}</HelpTip>
      </div>
      <Switch
        id={id}
        checked={value ?? automatic}
        // 拨回默认状态就不存，换了地址还能跟着变
        onCheckedChange={(checked) =>
          onChange(checked === automatic ? undefined : checked)
        }
      />
    </div>
  );
}
