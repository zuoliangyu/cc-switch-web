import { useState } from "react";
import { useTranslation } from "react-i18next";
import { KeyRound, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { HelpTip } from "@/components/ui/help-tip";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { skillErrorReason } from "@/lib/errors/skillErrorParser";
import { tokenHostFromInput } from "./repoUrl";

export interface RepoTokenSectionProps {
  /** 已设置令牌的主机 */
  hosts: string[];
  /** 令牌存在系统凭据存储里；false 时存在本机仅自己可读的文件里 */
  secureStorage: boolean;
  /** 已添加仓库用到的主机，作为「站点」输入框的候选 */
  knownHosts: string[];
  onSave: (host: string, token: string) => Promise<unknown>;
  onRemove: (host: string) => Promise<unknown>;
}

const errorText = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

/**
 * 仓库管理里的「访问令牌」区（上游 #9666）：按站点保存，读私有仓库时带上。
 * 令牌只写不读，界面上只列出设置过令牌的站点。令牌存在运行 Web 服务的那台机器上。
 */
export function RepoTokenSection({
  hosts,
  secureStorage,
  knownHosts,
  onSave,
  onRemove,
}: RepoTokenSectionProps) {
  const { t } = useTranslation();
  const [host, setHost] = useState("");
  const [token, setToken] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const suggestions = knownHosts.filter((known) => !hosts.includes(known));

  const handleSave = async () => {
    setError("");
    const normalizedHost = tokenHostFromInput(host);
    if (!normalizedHost || !token.trim()) {
      setError(t("skills.repo.token.missingFields"));
      return;
    }
    setSaving(true);
    try {
      await onSave(normalizedHost, token);
      setHost("");
      setToken("");
    } catch (e) {
      setError(skillErrorReason(errorText(e), t));
    } finally {
      setSaving(false);
    }
  };

  const handleRemove = async (target: string) => {
    setError("");
    try {
      await onRemove(target);
    } catch (e) {
      setError(skillErrorReason(errorText(e), t));
    }
  };

  return (
    <section
      aria-labelledby="sk-repo-token-title"
      className="glass-card rounded-[28px] border border-border-default p-5 sm:p-6"
    >
      <div className="mb-5 flex items-start gap-4">
        <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-2xl bg-background/80 shadow-sm">
          <KeyRound className="h-5 w-5 theme-primary-text" />
        </div>
        <div className="space-y-2">
          <h3
            id="sk-repo-token-title"
            className="text-lg font-semibold text-foreground"
          >
            {t("skills.repo.token.title")}
          </h3>
          <HelpTip title={t("skills.repo.token.title")}>
            {secureStorage
              ? t("skills.repo.token.description")
              : t("skills.repo.token.descriptionFile")}
          </HelpTip>
        </div>
      </div>

      <div className="space-y-4">
        {hosts.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {t("skills.repo.token.empty")}
          </p>
        ) : (
          <ul className="space-y-2">
            {hosts.map((tokenHost) => (
              <li
                key={tokenHost}
                className="flex items-center gap-3 rounded-2xl border border-border-default bg-background/60 px-4 py-2"
              >
                <KeyRound
                  aria-hidden="true"
                  className="h-4 w-4 shrink-0 text-muted-foreground"
                />
                <span className="min-w-0 flex-1 truncate font-mono text-sm text-foreground">
                  {tokenHost}
                </span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  title={t("common.delete")}
                  aria-label={t("skills.repo.token.removeAria", {
                    host: tokenHost,
                  })}
                  className="rounded-xl hover:bg-red-100 hover:text-red-500 dark:hover:bg-red-500/10 dark:hover:text-red-400"
                  onClick={() => void handleRemove(tokenHost)}
                >
                  <Trash2 className="h-4 w-4" />
                </Button>
              </li>
            ))}
          </ul>
        )}

        <div>
          <Label htmlFor="sk-repo-token-host" className="text-foreground">
            {t("skills.repo.token.host")}
          </Label>
          <Input
            id="sk-repo-token-host"
            placeholder={t("skills.repo.token.hostPlaceholder")}
            list={suggestions.length > 0 ? "sk-repo-token-hosts" : undefined}
            value={host}
            autoComplete="off"
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
            onChange={(event) => setHost(event.target.value)}
            className="mt-2 h-11 rounded-2xl border-border-default bg-background/80 font-mono"
          />
          {suggestions.length > 0 && (
            <datalist id="sk-repo-token-hosts">
              {suggestions.map((known) => (
                <option key={known} value={known} />
              ))}
            </datalist>
          )}
        </div>
        <div>
          <Label htmlFor="sk-repo-token-value" className="text-foreground">
            {t("skills.repo.token.value")}
          </Label>
          <Input
            id="sk-repo-token-value"
            type="password"
            placeholder={t("skills.repo.token.valuePlaceholder")}
            value={token}
            aria-invalid={Boolean(error)}
            aria-describedby={error ? "sk-repo-token-error" : undefined}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setToken(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void handleSave();
            }}
            className="mt-2 h-11 rounded-2xl border-border-default bg-background/80 font-mono"
          />
        </div>
        {error && (
          <div
            id="sk-repo-token-error"
            role="alert"
            className="rounded-2xl border border-red-200 bg-red-50 px-3 py-2 text-sm text-red-600 dark:border-red-900/60 dark:bg-red-950/30 dark:text-red-300"
          >
            {error}
          </div>
        )}
        <Button
          type="button"
          variant="outline"
          className="h-11 w-full rounded-2xl"
          disabled={saving}
          onClick={() => void handleSave()}
        >
          <KeyRound className="mr-2 h-4 w-4" />
          {t("skills.repo.token.save")}
        </Button>
      </div>
    </section>
  );
}
