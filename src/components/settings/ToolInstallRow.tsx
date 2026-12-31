import { useTranslation } from "react-i18next";
import type { ToolInstallation } from "@/lib/api/settings";
import { cn } from "@/lib/utils";

const INSTALL_SOURCE_LABELS: Record<string, string> = {
  official: "Official",
  homebrew: "Homebrew",
  npm: "npm",
  curl: "curl",
  powershell: "PowerShell",
  nix: "Nix",
  nvm: "nvm",
  volta: "Volta",
  fnm: "fnm",
  mise: "mise",
  bun: "Bun",
  pnpm: "pnpm",
  yarn: "Yarn",
  vite: "Vite+",
  scoop: "Scoop",
  winget: "WinGet",
  choco: "Chocolatey",
  macports: "MacPorts",
  msi: "MSI",
  pip: "pip",
  wsl: "WSL",
};

/** 安装来源的显示名；认不出的来源返回 undefined，由调用方写「来源未知」。 */
export function getToolInstallSourceLabel(source: string): string | undefined {
  return Object.prototype.hasOwnProperty.call(INSTALL_SOURCE_LABELS, source)
    ? INSTALL_SOURCE_LABELS[source]
    : undefined;
}

/**
 * 单处工具安装的信息行：来源徽章、可选路径与版本。
 * 冲突诊断列表与升级确认对话框共用，升级确认标注实际目标。
 */
export function ToolInstallRow({
  inst,
  packageVersion,
  updateTarget,
  hidePath,
  badgeClassName,
  unknownSourceLabel,
}: {
  inst: ToolInstallation;
  packageVersion?: string | null;
  updateTarget?: boolean;
  hidePath?: boolean;
  /** 来源徽章默认是卡片底色；放在同色底上时用它换一个，否则看不出来 */
  badgeClassName?: string;
  unknownSourceLabel?: string;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-xs">
      <span
        className={cn(
          "shrink-0 rounded bg-card px-1 py-0.5 font-mono text-muted-foreground",
          badgeClassName,
        )}
      >
        {inst.source === "desktop"
          ? t("appsPage.desktopInstallation")
          : (getToolInstallSourceLabel(inst.source) ??
            unknownSourceLabel ??
            t("appsPage.installSourceUnknown"))}
      </span>
      {!hidePath && (
        <span
          className="min-w-0 flex-1 truncate font-mono text-muted-foreground"
          title={inst.path}
        >
          {inst.path}
        </span>
      )}
      <span
        className={
          inst.runnable
            ? "shrink-0 font-mono text-foreground"
            : "shrink-0 text-amber-600"
        }
      >
        {inst.runnable ? (
          inst.version
        ) : (
          <>
            {packageVersion && (
              <span className="me-1 font-mono text-foreground">
                {packageVersion}
              </span>
            )}
            {t("settings.toolConflictNotRunnable")}
          </>
        )}
      </span>
      {updateTarget && (
        <span className="shrink-0 rounded bg-muted px-1 py-0.5 text-muted-foreground">
          {t("appsPage.updateTarget")}
        </span>
      )}
    </div>
  );
}
