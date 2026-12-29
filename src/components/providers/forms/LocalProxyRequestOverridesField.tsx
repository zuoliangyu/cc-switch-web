import { useTranslation } from "react-i18next";
import { FormLabel } from "@/components/ui/form";
import { Textarea } from "@/components/ui/textarea";
import { HelpTip } from "@/components/ui/help-tip";
import {
  parseBodyOverrideJson,
  parseHeaderOverrideJson,
} from "@/lib/requestOverrides";

/** 两个输入框的元素 id：一页只有一处请求覆盖 */
export const HEADERS_OVERRIDE_FIELD = "local-proxy-headers-override";
export const BODY_OVERRIDE_FIELD = "local-proxy-body-override";

interface LocalProxyRequestOverridesFieldProps {
  headersJson: string;
  bodyJson: string;
  onHeadersJsonChange: (value: string) => void;
  onBodyJsonChange: (value: string) => void;
  /** 字段名后「?」里的说明；「只在路由、聚合模式下生效」由调用方在分组开头说一次。 */
  help: string;
}

export function LocalProxyRequestOverridesField({
  headersJson,
  bodyJson,
  onHeadersJsonChange,
  onBodyJsonChange,
  help,
}: LocalProxyRequestOverridesFieldProps) {
  const { t } = useTranslation();
  const label = t("providerForm.localProxyRequestOverrides");
  const headerError = parseHeaderOverrideJson(headersJson).error;
  const bodyError = parseBodyOverrideJson(bodyJson).error;

  return (
    <div className="space-y-3">
      <div className="flex items-center gap-0.5">
        <FormLabel>{label}</FormLabel>
        <HelpTip title={label}>{help}</HelpTip>
      </div>
      <div className="grid gap-3 md:grid-cols-2">
        <div className="space-y-2">
          <FormLabel
            htmlFor={HEADERS_OVERRIDE_FIELD}
            className="text-xs text-muted-foreground"
          >
            {t("providerForm.localProxyHeaderOverrides")}
          </FormLabel>
          <Textarea
            id={HEADERS_OVERRIDE_FIELD}
            value={headersJson}
            onChange={(event) => onHeadersJsonChange(event.target.value)}
            placeholder={'{\n  "X-Provider": "cc-switch"\n}'}
            className="min-h-[132px] resize-y font-mono text-xs"
            aria-invalid={Boolean(headerError)}
          />
          {headerError && (
            <p className="text-xs text-destructive">
              {t("providerForm.localProxyHeaderOverridesInvalidDetail", {
                error: headerError,
              })}
            </p>
          )}
        </div>
        <div className="space-y-2">
          <FormLabel
            htmlFor={BODY_OVERRIDE_FIELD}
            className="text-xs text-muted-foreground"
          >
            {t("providerForm.localProxyBodyOverrides")}
          </FormLabel>
          <Textarea
            id={BODY_OVERRIDE_FIELD}
            value={bodyJson}
            onChange={(event) => onBodyJsonChange(event.target.value)}
            placeholder={'{\n  "temperature": 0.2\n}'}
            className="min-h-[132px] resize-y font-mono text-xs"
            aria-invalid={Boolean(bodyError)}
          />
          {bodyError && (
            <p className="text-xs text-destructive">
              {t("providerForm.localProxyBodyOverridesInvalidDetail", {
                error: bodyError,
              })}
            </p>
          )}
        </div>
      </div>
    </div>
  );
}
