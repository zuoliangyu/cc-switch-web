import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Trash2,
  ExternalLink,
  Plus,
  FolderGit2,
  GitBranch,
} from "lucide-react";
import { settingsApi } from "@/lib/api";
import { FullScreenPanel } from "@/components/common/FullScreenPanel";
import type {
  DiscoverableSkill,
  SkillRepo,
  SkillRepoFailure,
} from "@/lib/api/skills";
import { skillErrorReason } from "@/lib/errors/skillErrorParser";
import { repoFailureKey } from "./repoFailures";
import {
  RepoTokenSection,
  type RepoTokenSectionProps,
} from "./RepoTokenSection";
import {
  GITHUB_HOST,
  isInsecureRepoUrl,
  parseRepoUrl,
  repoWebUrl,
} from "./repoUrl";

export { parseRepoUrl };

interface RepoManagerPanelProps {
  repos: SkillRepo[];
  skills: DiscoverableSkill[];
  /** 本次发现没读到的仓库：显示「读取失败」而不是「识别到 0 个」 */
  failures?: SkillRepoFailure[];
  onAdd: (repo: SkillRepo) => Promise<void>;
  onRemove: (owner: string, name: string) => Promise<void>;
  /** 勾掉 = 停用（不参与发现），不删除 */
  onToggle?: (repo: SkillRepo, enabled: boolean) => Promise<void>;
  /** 访问令牌区（读私有仓库用）；不传就不显示 */
  tokens?: Omit<RepoTokenSectionProps, "knownHosts">;
  onClose: () => void;
}

/**
 * 发现结果里的 `repoBranch` 是实际下载成功的分支，不一定等于配置的分支：
 * 后端依次试「配置分支 → main → master」（`HEAD` / 空串表示默认分支，直接从
 * main 开始试，见 `try_repo_branches`）。所以按同一张候选表匹配，否则配成 HEAD
 * 或默认分支是 master 的仓库会显示 0 个（#9273）。
 */
function resolvableBranches(branch: string | undefined): string[] {
  const configured = branch ?? "";
  const branches =
    configured && configured.toUpperCase() !== "HEAD" ? [configured] : [];
  for (const fallback of ["main", "master"]) {
    if (!branches.includes(fallback)) branches.push(fallback);
  }
  return branches;
}

function isDefaultBranchSentinel(branch: string | undefined): boolean {
  const trimmed = branch?.trim() ?? "";
  return !trimmed || trimmed.toUpperCase() === "HEAD";
}

function sameRepoOrigin(skill: DiscoverableSkill, repo: SkillRepo): boolean {
  return (
    (skill.repoHost || GITHUB_HOST) === (repo.host || GITHUB_HOST) &&
    skill.repoOwner === repo.owner &&
    skill.repoName === repo.name
  );
}

/**
 * 这个仓库（含分支、主机）在发现结果里有几个 Skill。分支是哨兵值（HEAD / 空串）时，
 * 后端会按远端默认分支解析（不一定是 main / master），所以不按分支过滤。
 */
export function countRepoSkills(skills: DiscoverableSkill[], repo: SkillRepo) {
  if (isDefaultBranchSentinel(repo.branch)) {
    return skills.filter((skill) => sameRepoOrigin(skill, repo)).length;
  }
  const branches = resolvableBranches(repo.branch);
  return skills.filter(
    (skill) =>
      sameRepoOrigin(skill, repo) &&
      branches.includes(skill.repoBranch || "main"),
  ).length;
}

/** 展示用分支名：存量哨兵值 HEAD / 空串优先显示发现结果里的真实分支。 */
export function displayRepoBranch(
  skills: DiscoverableSkill[],
  repo: SkillRepo,
): string {
  const configured = repo.branch?.trim();
  if (configured && configured.toUpperCase() !== "HEAD") return configured;
  const resolved = skills.find(
    (skill) =>
      sameRepoOrigin(skill, repo) &&
      skill.repoBranch &&
      skill.repoBranch.toUpperCase() !== "HEAD",
  )?.repoBranch;
  return resolved || "main";
}

export function RepoManagerPanel({
  repos,
  skills,
  failures = [],
  onAdd,
  onRemove,
  onToggle,
  tokens,
  onClose,
}: RepoManagerPanelProps) {
  const { t } = useTranslation();
  const knownHosts = [
    ...new Set(repos.map((repo) => repo.host || GITHUB_HOST)),
  ];
  const failureByRepo = new Map(
    failures.map((failure) => [repoFailureKey(failure), failure]),
  );
  const [repoUrl, setRepoUrl] = useState("");
  const [branch, setBranch] = useState("");
  const [error, setError] = useState("");

  const getSkillCount = (repo: SkillRepo) => countRepoSkills(skills, repo);
  // 发现没读到的仓库显示「读取失败」及原因，而不是「识别到 0 个」
  const renderSkillCount = (repo: SkillRepo) => {
    const failure = repo.enabled
      ? failureByRepo.get(repoFailureKey(repo))
      : undefined;
    return failure ? (
      <span
        className="inline-flex items-center rounded-full px-3 py-1 text-[hsl(var(--warning-soft-foreground))]"
        title={skillErrorReason(failure.error, t)}
      >
        {t("skillsPage.repos.readFailed")}
      </span>
    ) : (
      <span className="theme-chip-primary inline-flex items-center rounded-full px-3 py-1">
        {t("skills.repo.skillCount", {
          count: getSkillCount(repo),
        })}
      </span>
    );
  };

  const handleAdd = async () => {
    setError("");
    if (isInsecureRepoUrl(repoUrl)) {
      setError(t("skills.repo.httpsOnly"));
      return;
    }
    const parsed = parseRepoUrl(repoUrl);
    if (!parsed) {
      setError(t("skills.repo.invalidUrl"));
      return;
    }

    try {
      await onAdd({
        ...(parsed.host ? { host: parsed.host } : {}),
        owner: parsed.owner,
        name: parsed.name,
        branch: branch.trim() || "main",
        enabled: true,
      });

      setRepoUrl("");
      setBranch("");
    } catch (e) {
      setError(e instanceof Error ? e.message : t("skills.repo.addFailed"));
    }
  };

  const handleOpenRepo = async (repo: SkillRepo) => {
    try {
      await settingsApi.openExternal(repoWebUrl(repo));
    } catch (error) {
      console.error("Failed to open URL:", error);
    }
  };

  return (
    <FullScreenPanel
      isOpen={true}
      title={t("skills.repo.title")}
      onClose={onClose}
    >
      <div className="space-y-6">
        <div className="glass-card rounded-[28px] border border-border-default p-5 sm:p-6">
          <div className="flex flex-col gap-4 xl:flex-row xl:items-center xl:justify-between">
            <div className="space-y-3">
              <div className="text-[11px] font-semibold uppercase tracking-[0.22em] text-muted-foreground">
                {t("skills.repo.workspaceLabel", {
                  defaultValue: "Repo Workspace",
                })}
              </div>
              <div className="flex flex-wrap items-center gap-3">
                <h3 className="text-2xl font-semibold tracking-tight text-foreground">
                  {t("skills.repo.title")}
                </h3>
                <span className="theme-chip-neutral inline-flex items-center rounded-full px-3 py-1 text-xs font-medium">
                  {t("skills.count", { count: repos.length })}
                </span>
              </div>
              <p className="max-w-3xl text-sm leading-6 text-muted-foreground">
                {t("skills.repo.workspaceDescription", {
                  defaultValue:
                    "在这里维护 Skills 仓库来源，统一查看每个仓库当前识别到的技能数量和分支信息。",
                })}
              </p>
            </div>
          </div>
        </div>

        <div className="grid gap-6 xl:grid-cols-[minmax(0,420px)_1fr]">
          <div className="space-y-6">
            <div className="glass-card rounded-[28px] border border-border-default p-5 sm:p-6">
              <div className="mb-5 flex items-start gap-4">
                <div className="flex h-12 w-12 items-center justify-center rounded-2xl bg-background/80 shadow-sm">
                  <FolderGit2 className="h-5 w-5 theme-primary-text" />
                </div>
                <div className="space-y-2">
                  <h3 className="text-lg font-semibold text-foreground">
                    {t("skills.addRepo")}
                  </h3>
                  <p className="text-sm leading-6 text-muted-foreground">
                    {t("skills.repo.formDescription", {
                      defaultValue:
                        "支持填入 `owner/name`，或 GitHub / GitLab / Gitea 仓库地址（GitLab / Gitea 只支持 https），新仓库会立即进入发现流程。",
                    })}
                  </p>
                </div>
              </div>

              <div className="space-y-4">
                <div>
                  <Label htmlFor="repo-url" className="text-foreground">
                    {t("skills.repo.url")}
                  </Label>
                  <Input
                    autoCorrect="off"
                    autoCapitalize="off"
                    id="repo-url"
                    placeholder={t("skills.repo.urlPlaceholder")}
                    value={repoUrl}
                    onChange={(e) => setRepoUrl(e.target.value)}
                    className="mt-2 h-11 rounded-2xl border-border-default bg-background/80"
                  />
                </div>
                <div>
                  <Label htmlFor="branch" className="text-foreground">
                    {t("skills.repo.branch")}
                  </Label>
                  <Input
                    autoCorrect="off"
                    autoCapitalize="off"
                    id="branch"
                    placeholder={t("skills.repo.branchPlaceholder")}
                    value={branch}
                    onChange={(e) => setBranch(e.target.value)}
                    className="mt-2 h-11 rounded-2xl border-border-default bg-background/80"
                  />
                </div>
                {error && (
                  <div className="rounded-2xl border border-red-200 bg-red-50 px-3 py-2 text-sm text-red-600 dark:border-red-900/60 dark:bg-red-950/30 dark:text-red-300">
                    {error}
                  </div>
                )}
                <Button
                  onClick={handleAdd}
                  className="theme-primary-solid h-11 w-full rounded-2xl"
                  type="button"
                >
                  <Plus className="mr-2 h-4 w-4" />
                  {t("skills.repo.add")}
                </Button>
              </div>
            </div>
            {tokens && <RepoTokenSection {...tokens} knownHosts={knownHosts} />}
          </div>

          <div className="space-y-4">
            <div className="flex items-center justify-between gap-3">
              <div>
                <h3 className="text-lg font-semibold text-foreground">
                  {t("skills.repo.list")}
                </h3>
                <p className="mt-1 text-sm text-muted-foreground">
                  {t("skills.repo.listDescription", {
                    defaultValue:
                      "每个仓库条目会显示当前分支和已识别技能数量，方便快速判断来源是否生效。",
                  })}
                </p>
              </div>
              <span className="theme-chip-neutral inline-flex items-center rounded-full px-3 py-1 text-xs font-medium">
                {repos.length}
              </span>
            </div>
            {repos.length === 0 ? (
              <div className="glass-card rounded-[24px] border border-dashed border-border-default px-6 py-12 text-center">
                <div className="mx-auto flex h-14 w-14 items-center justify-center rounded-full bg-muted/70">
                  <FolderGit2 className="h-6 w-6 text-muted-foreground" />
                </div>
                <p className="mt-4 text-base font-semibold text-foreground">
                  {t("skills.repo.empty")}
                </p>
              </div>
            ) : (
              <div className="space-y-3">
                {repos.map((repo) => (
                  <div
                    key={`${repo.owner}/${repo.name}`}
                    className="glass-card flex items-center justify-between gap-4 rounded-[24px] border border-border-default px-5 py-4"
                  >
                    {onToggle && (
                      <input
                        type="checkbox"
                        className="h-4 w-4 shrink-0 accent-primary"
                        checked={repo.enabled}
                        aria-label={t("skillsPage.repos.enableAria", {
                          repo: `${repo.owner}/${repo.name}`,
                        })}
                        onChange={(event) =>
                          void onToggle(repo, event.target.checked)
                        }
                      />
                    )}
                    <div className="min-w-0 flex-1">
                      <div className="text-base font-semibold text-foreground">
                        {repo.owner}/{repo.name}
                      </div>
                      <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                        {repo.host && repo.host !== GITHUB_HOST && (
                          <span className="theme-chip-neutral inline-flex items-center rounded-full px-3 py-1 font-mono">
                            {repo.host}
                          </span>
                        )}
                        <span className="theme-chip-neutral inline-flex items-center rounded-full px-3 py-1">
                          <GitBranch className="mr-1.5 h-3 w-3" />
                          {displayRepoBranch(skills, repo)}
                        </span>
                        {renderSkillCount(repo)}
                      </div>
                    </div>
                    <div className="flex gap-2">
                      <Button
                        variant="ghost"
                        size="icon"
                        type="button"
                        onClick={() => void handleOpenRepo(repo)}
                        title={t("common.view", { defaultValue: "查看" })}
                        className="rounded-xl hover:bg-black/5 dark:hover:bg-white/5"
                      >
                        <ExternalLink className="h-4 w-4" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        type="button"
                        onClick={() => onRemove(repo.owner, repo.name)}
                        title={t("common.delete")}
                        className="rounded-xl hover:bg-red-100 hover:text-red-500 dark:hover:bg-red-500/10 dark:hover:text-red-400"
                      >
                        <Trash2 className="h-4 w-4" />
                      </Button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>
    </FullScreenPanel>
  );
}
