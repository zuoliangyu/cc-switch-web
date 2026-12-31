import { orderAppIds, resolveVisibleApps } from "@/config/appConfig";
import type { AuthCenterTarget } from "@/lib/api";
import type { AppId } from "@/lib/api/types";
import type { Settings, VisibleApps } from "@/types";

export interface AuthSectionMeta {
  target: AuthCenterTarget;
  name: string;
  iconName: string;
  /**
   * 用到这个账号的应用。没自己排过顺序时，卡片排在其中侧栏最靠前的那个的位置；全部隐藏了才隐藏卡片
   * （Copilot、ChatGPT、xAI 也能在 Claude Code 等应用里当供应商用，只看一个应用会把还在用的卡藏掉）。
   */
  apps: readonly AppId[];
  /** 只在服务端支持时显示（目前只有 Antigravity：要服务端能切 agy 的登录） */
  needsAgySupport?: boolean;
}

/** 没拖过顺序时按这张表的顺序排；排在同一位置的卡片之间也按它排 */
export const AUTH_SECTION_META: readonly AuthSectionMeta[] = [
  {
    target: "claude_official",
    name: "Claude",
    iconName: "claude",
    apps: ["claude"],
  },
  {
    target: "github_copilot",
    name: "GitHub Copilot",
    iconName: "githubcopilot",
    apps: ["copilot", "claude", "claude-desktop", "codex"],
  },
  {
    target: "codex_oauth",
    name: "ChatGPT",
    iconName: "openai",
    apps: ["codex", "claude", "claude-desktop"],
  },
  {
    target: "xai_oauth",
    name: "xAI",
    iconName: "xai",
    apps: ["grokbuild", "claude", "claude-desktop", "codex"],
  },
  {
    target: "grokbuild_desktop_account",
    name: "Grok Build Desktop",
    iconName: "grok",
    apps: ["grokbuild"],
  },
  {
    target: "kimi_oauth",
    name: "Kimi Code",
    iconName: "kimi",
    apps: ["kimi"],
  },
  {
    target: "dsh_account",
    name: "DeepSeek Harness",
    iconName: "deepseek",
    apps: ["dsh"],
  },
  {
    target: "agy_oauth",
    name: "Antigravity",
    iconName: "antigravity",
    apps: ["agy"],
    needsAgySupport: true,
  },
  {
    target: "workbuddy_account",
    name: "WorkBuddy",
    iconName: "workbuddy",
    apps: ["workbuddy"],
  },
  {
    target: "codebuddy_oauth",
    name: "WorkBuddy Code",
    iconName: "codebuddy",
    apps: ["codebuddy"],
  },
  {
    target: "qoder_oauth",
    name: "Qoder",
    iconName: "qoder",
    apps: ["qoder"],
  },
  {
    target: "stepcode_oauth",
    name: "Step Code",
    iconName: "stepfun",
    apps: ["stepcode"],
  },
];

const KNOWN_AUTH_TARGETS = new Set<string>(
  AUTH_SECTION_META.map((section) => section.target),
);

export interface ResolveAuthSectionsOptions {
  visibleApps?: VisibleApps;
  /** 启用名单；停用的应用不算，哪怕没从侧栏隐藏 */
  managedApps?: Settings["managedApps"];
  appOrder?: readonly string[];
  authSectionOrder?: readonly string[];
  hiddenAuthSections?: readonly string[];
  /** 服务端能不能切 agy 的登录（`useAgyAccountSupported`） */
  agySupported: boolean;
  /** 要定位的那张（供应商表单里点「管理账号」进来）：总是显示，免得跳过去扑空 */
  pinned?: AuthCenterTarget | null;
}

export interface ResolvedAuthSections {
  /** 服务端支持、且对应的应用没有全部隐藏的服务，按最终顺序 */
  orderedEligible: AuthSectionMeta[];
  /** 再去掉用户自己隐藏的，就是授权中心里显示的卡片 */
  visibleSections: AuthSectionMeta[];
}

export function resolveAuthSections({
  visibleApps,
  managedApps,
  appOrder,
  authSectionOrder,
  hiddenAuthSections,
  agySupported,
  pinned,
}: ResolveAuthSectionsOptions): ResolvedAuthSections {
  const visible = resolveVisibleApps({ visibleApps, managedApps });
  const appRank = new Map(orderAppIds(appOrder).map((app, i) => [app, i]));
  const appPosition = (apps: readonly AppId[]) =>
    Math.min(...apps.map((app) => appRank.get(app) ?? Infinity));

  const defaultOrdered = AUTH_SECTION_META.flatMap((section) => {
    if (section.needsAgySupport && !agySupported) return [];
    const shownApps = section.apps.filter((app) => visible[app]);
    if (shownApps.length === 0 && section.target !== pinned) return [];
    return [
      {
        section,
        position: appPosition(shownApps.length ? shownApps : section.apps),
      },
    ];
  })
    .sort((a, b) => a.position - b.position)
    .map(({ section }) => section);

  let orderedEligible = defaultOrdered;
  if (authSectionOrder && authSectionOrder.length > 0) {
    const customRank = new Map<string, number>();
    for (const id of authSectionOrder) {
      if (KNOWN_AUTH_TARGETS.has(id) && !customRank.has(id)) {
        customRank.set(id, customRank.size);
      }
    }
    orderedEligible = defaultOrdered
      .map((section, defaultIndex) => ({
        section,
        customIndex: customRank.get(section.target) ?? Infinity,
        defaultIndex,
      }))
      .sort((a, b) =>
        a.customIndex !== b.customIndex
          ? a.customIndex - b.customIndex
          : a.defaultIndex - b.defaultIndex,
      )
      .map(({ section }) => section);
  }

  const hiddenSet = new Set(hiddenAuthSections ?? []);
  const visibleSections = orderedEligible.filter(
    (section) => !hiddenSet.has(section.target) || section.target === pinned,
  );

  return { orderedEligible, visibleSections };
}

/** 显示或隐藏一个服务后的隐藏名单；没有隐藏的时返回 undefined（设置里不留空数组） */
export function toggleAuthSectionHidden(
  currentHidden: readonly string[] | undefined,
  target: AuthCenterTarget,
  visible: boolean,
): string[] | undefined {
  const next = new Set(
    (currentHidden ?? []).filter((id) => KNOWN_AUTH_TARGETS.has(id)),
  );
  if (visible) {
    next.delete(target);
  } else {
    next.add(target);
  }
  return next.size > 0 ? Array.from(next) : undefined;
}

/**
 * 把 activeTarget 拖到 overTarget 的位置后要存的顺序；没有变化时返回 null。
 * 当前没显示的服务（对应应用隐藏了）留在存下的顺序里原来的位置，重新显示时不会跑到最后。
 */
export function reorderAuthSections(
  visibleOrder: readonly AuthCenterTarget[],
  activeTarget: AuthCenterTarget,
  overTarget: AuthCenterTarget,
  previousSavedOrder?: readonly string[],
): string[] | null {
  const oldIndex = visibleOrder.indexOf(activeTarget);
  const newIndex = visibleOrder.indexOf(overTarget);
  if (oldIndex === -1 || newIndex === -1 || oldIndex === newIndex) {
    return null;
  }

  const reordered = [...visibleOrder];
  const [moved] = reordered.splice(oldIndex, 1);
  reordered.splice(newIndex, 0, moved);

  const inReordered = new Set<string>(reordered);
  const savedSeen = new Set<string>();
  const merged: string[] = [];
  let cursor = 0;

  for (const id of previousSavedOrder ?? []) {
    if (!KNOWN_AUTH_TARGETS.has(id) || savedSeen.has(id)) continue;
    savedSeen.add(id);
    if (!inReordered.has(id)) {
      merged.push(id);
    } else if (cursor < reordered.length) {
      merged.push(reordered[cursor++]);
    }
  }

  return [...merged, ...reordered.slice(cursor)];
}
