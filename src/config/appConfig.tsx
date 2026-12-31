import React from "react";
import type { AppId } from "@/lib/api/types";
import type { Settings, VisibleApps } from "@/types";
import { APP_IDS } from "./appSpecs";
import {
  ClaudeIcon,
  CodexIcon,
  GeminiIcon,
  OpenClawIcon,
} from "@/components/BrandIcons";
import { ProviderIcon } from "@/components/ProviderIcon";

export interface AppConfig {
  label: string;
  icon: React.ReactNode;
  activeClass: string;
  badgeClass: string;
}

export function getAppLabel(appId: string): string {
  return APP_ICON_MAP[appId as AppId]?.label ?? appId;
}

export const APP_ICON_MAP: Record<AppId, AppConfig> = {
  claude: {
    label: "Claude",
    icon: <ClaudeIcon size={14} />,
    activeClass: "theme-chip-warm",
    badgeClass: "theme-chip-warm border-0 gap-1.5",
  },
  "claude-desktop": {
    label: "Claude Desktop",
    icon: <ClaudeIcon size={14} />,
    activeClass: "theme-chip-warm",
    badgeClass: "theme-chip-warm border-0 gap-1.5",
  },
  codex: {
    label: "Codex",
    icon: <CodexIcon size={14} />,
    activeClass: "theme-chip-success",
    badgeClass: "theme-chip-success border-0 gap-1.5",
  },
  gemini: {
    label: "Gemini",
    icon: <GeminiIcon size={14} />,
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  grokbuild: {
    label: "Grok Build",
    icon: (
      <ProviderIcon
        icon="grok"
        name="Grok Build"
        size={14}
        showFallback={false}
      />
    ),
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
  opencode: {
    label: "OpenCode",
    icon: (
      <ProviderIcon
        icon="opencode"
        name="OpenCode"
        size={14}
        showFallback={false}
      />
    ),
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
  openclaw: {
    label: "OpenClaw",
    icon: <OpenClawIcon size={14} />,
    activeClass: "theme-chip-warning",
    badgeClass: "theme-chip-warning border-0 gap-1.5",
  },
  hermes: {
    label: "Hermes",
    icon: <ProviderIcon icon="hermes" name="Hermes" size={14} />,
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  mcode: {
    label: "MiniMax Code",
    icon: <ProviderIcon icon="minimax" name="MiniMax Code" size={14} />,
    activeClass: "theme-chip-warning",
    badgeClass: "theme-chip-warning border-0 gap-1.5",
  },
  pi: {
    label: "Pi",
    icon: <ProviderIcon icon="pi" name="Pi" size={14} />,
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  agy: {
    label: "Antigravity",
    icon: <ProviderIcon icon="antigravity" name="Antigravity" size={14} />,
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  dsh: {
    label: "DeepSeek Harness",
    icon: <ProviderIcon icon="deepseek" name="DeepSeek Harness" size={14} />,
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  kimi: {
    label: "Kimi Code",
    icon: <ProviderIcon icon="kimi" name="Kimi Code" size={14} />,
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  omp: {
    label: "Oh My Pi",
    icon: (
      <ProviderIcon icon="omp" name="Oh My Pi" size={14} showFallback={false} />
    ),
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
  copilot: {
    label: "Copilot CLI",
    icon: (
      <ProviderIcon
        icon="githubcopilot"
        name="GitHub Copilot CLI"
        size={14}
        showFallback={false}
      />
    ),
    activeClass: "theme-chip-neutral",
    badgeClass: "theme-chip-neutral border-0 gap-1.5",
  },
  workbuddy: {
    label: "WorkBuddy",
    icon: <ProviderIcon icon="workbuddy" name="WorkBuddy" size={14} />,
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
  codebuddy: {
    label: "WorkBuddy Code",
    icon: (
      <ProviderIcon
        icon="codebuddy"
        name="WorkBuddy Code"
        size={14}
        showFallback={false}
      />
    ),
    activeClass: "theme-chip-primary",
    badgeClass: "theme-chip-primary border-0 gap-1.5",
  },
  zcode: {
    label: "ZCode",
    icon: <ProviderIcon icon="zcode" name="ZCode" size={14} />,
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
  qoder: {
    label: "Qoder CLI",
    icon: <ProviderIcon icon="qoder" name="Qoder CLI" size={14} />,
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
  stepcode: {
    label: "Step Code",
    icon: (
      <ProviderIcon
        icon="stepfun"
        name="Step Code"
        size={14}
        showFallback={false}
      />
    ),
    activeClass: "theme-chip-tertiary",
    badgeClass: "theme-chip-tertiary border-0 gap-1.5",
  },
};

export const DEFAULT_VISIBLE_APPS = Object.fromEntries(
  APP_IDS.map((app) => [app, true]),
) as VisibleApps;

type AppScopeSettings = Pick<Settings, "visibleApps" | "managedApps">;

/** 这个应用是否启用（归 CC Switch 管）。没有名单时全部启用，和后端 `scope::app_enabled` 一致。 */
export function isAppManaged(
  settings: AppScopeSettings | null | undefined,
  app: AppId,
): boolean {
  return settings?.managedApps?.includes(app) ?? true;
}

/**
 * 界面上显示哪些应用：启用着、也没从侧栏隐藏的。侧栏、MCP / Skills 的应用列、提示词和会话的
 * 下拉、用量筛选、授权中心都用它，不要各自拿 `visibleApps` 合并默认值（会把停用的应用显示出来）。
 * 要写回 `visibleApps` 时别用这里的结果：停用的应用在这里是 false，写回去就成了「隐藏」。
 */
export function resolveVisibleApps(
  settings: AppScopeSettings | null | undefined,
): VisibleApps {
  const visible = { ...DEFAULT_VISIBLE_APPS, ...settings?.visibleApps };
  for (const app of APP_IDS) {
    if (!isAppManaged(settings, app)) visible[app] = false;
  }
  return visible;
}

/**
 * 提示词、会话这类页面打开时选哪个应用：`preferred` 里第一个在 `candidates` 中且启用着的
 * （从侧栏隐藏的也算，Claude Desktop 借用 Claude Code 的内容靠这一条）；都不行就取侧栏里
 * 第一个显示着的候选应用。一个可用的都没有时返回 null。
 */
export function resolveFeatureApp<T extends AppId>(
  settings: (AppScopeSettings & Pick<Settings, "appOrder">) | null | undefined,
  preferred: readonly AppId[],
  candidates: readonly T[],
): T | null {
  const isCandidate = (app: AppId): app is T =>
    (candidates as readonly AppId[]).includes(app);
  for (const app of preferred) {
    if (isCandidate(app) && isAppManaged(settings, app)) return app;
  }
  const visible = resolveVisibleApps(settings);
  for (const app of orderAppIds(settings?.appOrder)) {
    if (isCandidate(app) && visible[app]) return app;
  }
  return null;
}

/**
 * 应用页和侧栏的应用顺序：先按用户拖出来的顺序（`settings.appOrder`，不认识的 ID 忽略），
 * 没在里面的应用（比如新版本加的）插回默认顺序里它前一个应用的后面。
 */
export function orderAppIds(
  saved: readonly string[] | undefined,
  defaults: readonly AppId[] = APP_IDS,
): AppId[] {
  if (!saved?.length) return [...defaults];
  const known = new Set<string>(APP_IDS);
  const ordered: AppId[] = [];
  for (const id of saved) {
    if (known.has(id) && !ordered.includes(id as AppId)) {
      ordered.push(id as AppId);
    }
  }
  defaults.forEach((app, index) => {
    if (ordered.includes(app)) return;
    const previous = defaults
      .slice(0, index)
      .reverse()
      .find((id) => ordered.includes(id));
    ordered.splice(previous ? ordered.indexOf(previous) + 1 : 0, 0, app);
  });
  return ordered;
}

/** 用 Gemini 那套表单（env + settings.json）的应用：Antigravity 的卡与 Gemini 同形 */
export function usesGeminiStyleForm(appId: string): boolean {
  return appId === "gemini" || appId === "agy";
}
