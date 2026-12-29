import type { SkillRepoFailure } from "@/lib/api/skills";
import { useCallback, useEffect } from "react";
import {
  useIsFetching,
  useIsMutating,
  useMutation,
  useQuery,
  useQueryClient,
  keepPreviousData,
  type QueryClient,
} from "@tanstack/react-query";
import {
  skillsApi,
  type SkillArchiveInstallResult,
  type SkillBackupEntry,
  type DiscoverableSkill,
  type ImportSkillSelection,
  type InstalledSkill,
  type SkillDiscoveryResult,
  type SkillRepo,
  type SkillUpdateCheckResult,
  type SkillUpdateInfo,
} from "@/lib/api/skills";
import type { AppId } from "@/lib/api/types";
import { runSequentialBulkAction } from "@/lib/utils/sequentialBulkAction";
import { subscribeWindowFocus } from "@/lib/windowActivity";
import { replaceRepoDiscovery } from "@/hooks/useSkills.helpers";

function mergeInstalledSkills(
  existing: InstalledSkill[] | undefined,
  incoming: InstalledSkill[],
): InstalledSkill[] {
  const merged = new Map<string, InstalledSkill>();
  existing?.forEach((skill) => {
    merged.set(skill.id, skill);
  });
  incoming.forEach((skill) => {
    merged.set(skill.id, skill);
  });
  return Array.from(merged.values());
}

/**
 * 查询所有已安装的 Skills
 * 使用 staleTime: Infinity 和 placeholderData: keepPreviousData
 * 实现首次进入使用缓存，只有刷新时才重新获取
 */
export function useInstalledSkills() {
  return useQuery({
    queryKey: ["skills", "installed"],
    queryFn: () => skillsApi.getInstalled(),
    staleTime: Infinity,
    placeholderData: keepPreviousData,
  });
}

/**
 * 后台刷新本地 Skill 的过期元数据（手动编辑 SSOT 的 SKILL.md 后同步描述与哈希）。
 *
 * 与列表查询分离：列表只读数据库并立即渲染，目录哈希在后端阻塞线程池里
 * 计算；切换应用开关、安装等导致的列表失效不会重复触发扫描。进入技能页时
 * 自动执行（缓存保持期间不重复扫描），有更新时才刷新列表（issue #7848）。
 */
export function useRefreshLocalSkillMetadata() {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: ["skills", "localMetadataRefresh"],
    queryFn: async () => {
      const refreshed = await skillsApi.refreshLocalMetadata();
      if (refreshed > 0) {
        await queryClient.invalidateQueries({
          queryKey: ["skills", "installed"],
        });
      }
      return refreshed;
    },
    staleTime: Infinity,
    retry: false,
  });
}

export function useSkillBackups() {
  return useQuery({
    queryKey: ["skills", "backups"],
    queryFn: () => skillsApi.getBackups(),
    enabled: false,
  });
}

export function useDeleteSkillBackup() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (backupId: string) => skillsApi.deleteBackup(backupId),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["skills", "backups"] });
    },
  });
}

const DISCOVERABLE_QUERY_KEY = ["skills", "discoverable"];
const DISCOVERABLE_FAILURES_KEY = ["skills", "discoverable-failures"];
const DEFAULT_REPO_HOST = "github.com";
// 下一次发现绕过后端按仓库的缓存（只有手动刷新会置位）
let discoverForceNext = false;
// 凭据变更代次：防止令牌删改前发起的单仓发现把旧身份读到的私有结果写回缓存（上游 df5069cf）
let discoverTokenEpoch = 0;

const isDefaultBranchSentinel = (branch?: string) =>
  !branch || branch.toUpperCase() === "HEAD";

/** 仓库分支是哨兵值（HEAD / 空串）时，发现后端会把解析出的真实分支写回仓库表，重读一次 */
function syncSentinelRepoBranches(queryClient: QueryClient) {
  const repos = queryClient.getQueryData<SkillRepo[]>(["skills", "repos"]);
  if (repos?.some((repo) => isDefaultBranchSentinel(repo.branch))) {
    void queryClient.invalidateQueries({ queryKey: ["skills", "repos"] });
  }
}

/**
 * 发现可安装的 Skills（从仓库获取）
 * 使用 staleTime: Infinity 和 placeholderData: keepPreviousData
 * 实现首次进入使用缓存，只有刷新时才重新获取
 */
export function useDiscoverableSkills() {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: DISCOVERABLE_QUERY_KEY,
    queryFn: async () => {
      const force = discoverForceNext;
      discoverForceNext = false;
      const report = await skillsApi.discoverReport(force);
      queryClient.setQueryData(DISCOVERABLE_FAILURES_KEY, report.failures);
      syncSentinelRepoBranches(queryClient);
      return report.skills;
    },
    staleTime: Infinity,
    placeholderData: keepPreviousData,
  });
}

/**
 * 订阅发现查询的加载态，不挂载查询本身（避免停在「已安装」时触发首次拉仓库）。
 */
export function useIsFetchingDiscoverableSkills() {
  return useIsFetching({ queryKey: DISCOVERABLE_QUERY_KEY, exact: true }) > 0;
}

/**
 * 手动刷新发现列表：绕过缓存有效期，后端仍按远端 commit SHA 跳过没变的归档
 */
export function useRefreshDiscoverableSkills() {
  const queryClient = useQueryClient();
  return useCallback(() => {
    discoverForceNext = true;
    return queryClient.refetchQueries({
      queryKey: DISCOVERABLE_QUERY_KEY,
      exact: true,
    });
  }, [queryClient]);
}

/**
 * 手动刷新仓库列表缓存，不挂载 useSkillRepos 查询本身。
 */
export function useRefreshSkillRepos() {
  const queryClient = useQueryClient();
  return useCallback(
    () =>
      queryClient.refetchQueries({
        queryKey: ["skills", "repos"],
        exact: true,
      }),
    [queryClient],
  );
}

/**
 * 只改发现缓存里一个仓库的部分（next 不传就是删掉这个仓库）。
 * 先取消进行中的整体发现：它读的是改动前的仓库表，晚到会把这次改动盖掉。
 */
async function patchRepoDiscovery(
  queryClient: QueryClient,
  repo: { owner: string; name: string },
  next?: SkillDiscoveryResult,
) {
  await queryClient.cancelQueries({
    queryKey: DISCOVERABLE_QUERY_KEY,
    exact: true,
  });
  const updated = replaceRepoDiscovery(
    queryClient.getQueryData<DiscoverableSkill[]>(DISCOVERABLE_QUERY_KEY),
    queryClient.getQueryData<SkillRepoFailure[]>(DISCOVERABLE_FAILURES_KEY),
    repo,
    next,
  );
  // 还没有任何发现结果（首次发现被上面取消了，或压根没开始）：没有底可以
  // 打补丁，重新整体发现一次，此时读到的仓库表已包含这次改动
  if (!updated) {
    void queryClient.invalidateQueries({
      queryKey: DISCOVERABLE_QUERY_KEY,
      exact: true,
    });
    return;
  }
  queryClient.setQueryData(DISCOVERABLE_QUERY_KEY, updated.skills);
  queryClient.setQueryData(DISCOVERABLE_FAILURES_KEY, updated.failures);
}

// 同一仓库的增删改各记一个序号：单仓库发现要下载归档，期间如果又停用 /
// 删除 / 改了分支或改了令牌，晚到的旧结果不能再写回缓存
const repoMutationSeq = new Map<string, number>();
const nextRepoMutation = (repo: { owner: string; name: string }) => {
  const key = `${repo.owner}/${repo.name}`;
  const seq = (repoMutationSeq.get(key) ?? 0) + 1;
  repoMutationSeq.set(key, seq);
  return { key, seq, tokenEpoch: discoverTokenEpoch };
};
const isLatestRepoMutation = (ctx?: {
  key: string;
  seq: number;
  tokenEpoch: number;
}) =>
  !!ctx &&
  repoMutationSeq.get(ctx.key) === ctx.seq &&
  ctx.tokenEpoch === discoverTokenEpoch;

/**
 * 安装 Skill
 * 成功后直接更新缓存，不触发重新加载/刷新
 */
export function useInstallSkill() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      skill,
      currentApp,
    }: {
      skill: DiscoverableSkill;
      currentApp: AppId;
    }) => skillsApi.installUnified(skill, currentApp),
    onSuccess: (installedSkill, _vars, _ctx) => {
      const { skill } = _vars;
      // 直接更新 installed 缓存
      queryClient.setQueryData<InstalledSkill[]>(
        ["skills", "installed"],
        (oldData) => {
          if (!oldData) return [installedSkill];
          return [...oldData, installedSkill];
        },
      );

      // 更新 discoverable 缓存中对应技能的 installed 状态
      const installName =
        skill.directory.split(/[/\\]/).pop()?.toLowerCase() ||
        skill.directory.toLowerCase();
      const skillKey = `${installName}:${skill.repoOwner.toLowerCase()}:${skill.repoName.toLowerCase()}`;

      queryClient.setQueryData<DiscoverableSkill[]>(
        ["skills", "discoverable"],
        (oldData) => {
          if (!oldData) return oldData;
          return oldData.map((s) => {
            if (s.key === skillKey) {
              return { ...s, installed: true };
            }
            return s;
          });
        },
      );
    },
  });
}

/**
 * 卸载 Skill
 * 成功后直接更新缓存，不触发重新加载/刷新
 */
export function useUninstallSkill() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, skillKey }: { id: string; skillKey: string }) =>
      skillsApi
        .uninstallUnified(id)
        .then((result) => ({ ...result, skillKey })),
    onSuccess: ({ skillKey }, _vars) => {
      // 直接更新 installed 缓存，移除该 skill
      queryClient.setQueryData<InstalledSkill[]>(
        ["skills", "installed"],
        (oldData) => {
          if (!oldData) return oldData;
          return oldData.filter((s) => s.id !== _vars.id);
        },
      );

      // 更新 discoverable 缓存中对应技能的 installed 状态
      queryClient.setQueryData<DiscoverableSkill[]>(
        ["skills", "discoverable"],
        (oldData) => {
          if (!oldData) return oldData;
          return oldData.map((s) => {
            if (s.key === skillKey) {
              return { ...s, installed: false };
            }
            return s;
          });
        },
      );
    },
  });
}

/**
 * 主副本已经不在的 Skill（ID）。key 挂在 installed 下面：安装、恢复、导入等让列表失效时，
 * 这里跟着重查。Query 自带的回焦刷新只在窗口隐藏过才触发，所以另外订阅窗口焦点：
 * 在文件管理器里删完文件切回来就能看到。
 */
export function useMissingSkills() {
  const queryClient = useQueryClient();
  useEffect(
    () =>
      subscribeWindowFocus(
        () =>
          void queryClient.invalidateQueries({
            queryKey: ["skills", "installed", "missing"],
          }),
      ),
    [queryClient],
  );
  return useQuery({
    queryKey: ["skills", "installed", "missing"],
    queryFn: () => skillsApi.getMissing(),
  });
}

export function useRemoveMissingSkills() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (ids: string[]) => skillsApi.removeMissing(ids),
    onSuccess: (removed) => {
      // 检查更新会把缺文件的也列为可更新；不清掉的话，重新安装后会显示假的更新
      queryClient.setQueryData<SkillUpdateCheckResult>(
        ["skills", "updates"],
        (oldData) =>
          oldData && {
            ...oldData,
            updates: oldData.updates.filter(
              (update) => !removed.includes(update.id),
            ),
          },
      );
    },
    // 中途失败也可能已经移除了一部分；应用目录里留下的副本会变成「未管理」
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: ["skills", "installed"] }),
        queryClient.invalidateQueries({ queryKey: ["skills", "unmanaged"] }),
      ]),
  });
}

export function useRestoreSkillBackup() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      backupId,
      currentApp,
    }: {
      backupId: string;
      currentApp: AppId;
    }) => skillsApi.restoreBackup(backupId, currentApp),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["skills", "installed"] });
      queryClient.invalidateQueries({ queryKey: ["skills", "backups"] });
    },
  });
}

/**
 * 切换 Skill 在特定应用的启用状态
 */
export function useToggleSkillApp() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      id,
      app,
      enabled,
    }: {
      id: string;
      app: AppId;
      enabled: boolean;
    }) => skillsApi.toggleApp(id, app, enabled),
    // 乐观更新：点了格子立刻翻过来，不等写完再刷新；失败时只回滚这一格。
    // 不能整份还原发起前的列表：几次开关可能同时在途（如发现页并发安装到多个应用），
    // 整份还原会把别人已成功的格子也翻回去。
    onMutate: async ({ id, app, enabled }) => {
      await queryClient.cancelQueries({ queryKey: ["skills", "installed"] });
      const skill = queryClient
        .getQueryData<InstalledSkill[]>(["skills", "installed"])
        ?.find((item) => item.id === id);
      const previous = skill
        ? Boolean((skill.apps as Partial<Record<AppId, boolean>>)[app])
        : undefined;
      setInstalledSkillApp(queryClient, id, app, enabled);
      return { previous };
    },
    onError: (_error, { id, app }, context) => {
      if (context?.previous !== undefined) {
        setInstalledSkillApp(queryClient, id, app, context.previous);
      }
    },
    // 失败也重新拉一次：后端已按自己的状态回滚，以它为准
    onSettled: () =>
      queryClient.invalidateQueries({ queryKey: ["skills", "installed"] }),
  });
}

function setInstalledSkillApp(
  queryClient: QueryClient,
  id: string,
  app: AppId,
  enabled: boolean,
) {
  queryClient.setQueryData<InstalledSkill[]>(["skills", "installed"], (list) =>
    list?.map((skill) =>
      skill.id === id
        ? { ...skill, apps: { ...skill.apps, [app]: enabled } }
        : skill,
    ),
  );
}

export function useBulkToggleSkillApp() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      ids,
      app,
      enabled,
    }: {
      ids: string[];
      app: AppId;
      enabled: boolean;
    }) =>
      runSequentialBulkAction(ids, (id) =>
        skillsApi.toggleApp(id, app, enabled),
      ),
    onSettled: () =>
      queryClient.invalidateQueries({ queryKey: ["skills", "installed"] }),
  });
}

/**
 * 扫描未管理的 Skills
 *
 * - 传 { enabled: true }（Skill 面板挂载时）会在进入页面时自动静默扫描一次，
 *   30s 内复用结果，避免来回切页时重复磁盘 IO。
 * - 默认 enabled: false：只订阅共享缓存，不主动触发扫描。
 */
export function useScanUnmanagedSkills(options?: { enabled?: boolean }) {
  return useQuery({
    queryKey: ["skills", "unmanaged"],
    queryFn: () => skillsApi.scanUnmanaged(),
    enabled: options?.enabled ?? false,
    staleTime: 30 * 1000,
  });
}

/**
 * 从应用目录导入 Skills
 * 成功后先合并缓存，结束后再重读已安装与可导入列表（按名称排好序、以服务端为准）
 */
export function useImportSkillsFromApps() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (imports: ImportSkillSelection[]) =>
      skillsApi.importFromApps(imports),
    onSuccess: (importedSkills) => {
      queryClient.setQueryData<InstalledSkill[]>(
        ["skills", "installed"],
        (oldData) => mergeInstalledSkills(oldData, importedSkills),
      );
    },
    // 导入可能在后面某项失败前已写入部分 Skills 或 lock 文件里的仓库，相关列表都要重读；
    // 弹窗只等已安装与可导入两个列表，不等「发现」重拉（要从 GitHub 下载仓库，等它会让弹窗一直锁着）
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: ["skills", "repos"] });
      void queryClient.invalidateQueries({
        queryKey: ["skills", "discoverable"],
      });
      return Promise.all([
        queryClient.invalidateQueries({ queryKey: ["skills", "installed"] }),
        queryClient.invalidateQueries({ queryKey: ["skills", "unmanaged"] }),
      ]);
    },
  });
}

/**
 * 获取仓库列表
 */
export function useSkillRepos() {
  return useQuery({
    queryKey: ["skills", "repos"],
    queryFn: () => skillsApi.getRepos(),
  });
}

/**
 * 添加仓库
 */
export function useAddSkillRepo() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (repo: SkillRepo) => {
      await skillsApi.addRepo(repo);
      // 写库后马上刷新仓库列表：勾选框读的是它，不能等下面的归档下载完
      void queryClient.invalidateQueries({ queryKey: ["skills", "repos"] });
      if (!repo.enabled) return { skills: [], failures: [] };
      try {
        const result = await skillsApi.discoverRepo(repo.owner, repo.name);
        // 分支填的是 HEAD / 空串：后端发现时把解析出的默认分支写回了仓库表
        if (isDefaultBranchSentinel(repo.branch)) {
          void queryClient.invalidateQueries({ queryKey: ["skills", "repos"] });
        }
        return result;
      } catch (error) {
        console.error("[useAddSkillRepo] discover repo failed", error);
        return null;
      }
    },
    onMutate: nextRepoMutation,
    onSuccess: async (discovery, repo, ctx) => {
      if (!isLatestRepoMutation(ctx)) return;
      if (discovery) {
        await patchRepoDiscovery(queryClient, repo, discovery);
      } else {
        void queryClient.invalidateQueries({
          queryKey: DISCOVERABLE_QUERY_KEY,
        });
      }
    },
  });
}

const REPO_TOKENS_QUERY_KEY = ["skills", "repoTokens"];

/**
 * 设置了访问令牌的主机（上游 #9666；令牌本身不回前端）
 */
export function useSkillRepoTokens() {
  return useQuery({
    queryKey: REPO_TOKENS_QUERY_KEY,
    queryFn: () => skillsApi.getRepoTokens(),
  });
}

/**
 * 保存或删除一台主机的访问令牌。
 *
 * 成功后先把这台主机的发现结果从缓存里拿掉（旧身份读到的私有仓库内容不能留着），
 * 令牌代次加一（进行中的单仓发现晚到不再写回），再重新发现一次：后端按 commit SHA
 * 判重，读成功过且没变的仓库不会再下一遍。
 */
export function useSkillRepoTokenActions() {
  const queryClient = useQueryClient();
  const onSuccess = async (host: string) => {
    discoverTokenEpoch += 1;
    await queryClient.cancelQueries({
      queryKey: DISCOVERABLE_QUERY_KEY,
      exact: true,
    });
    queryClient.setQueryData<DiscoverableSkill[]>(
      DISCOVERABLE_QUERY_KEY,
      (old) =>
        old?.filter((skill) => (skill.repoHost || DEFAULT_REPO_HOST) !== host),
    );
    void queryClient.invalidateQueries({ queryKey: REPO_TOKENS_QUERY_KEY });
    void queryClient.invalidateQueries({
      queryKey: DISCOVERABLE_QUERY_KEY,
      exact: true,
    });
  };
  const setToken = useMutation({
    mutationFn: ({ host, token }: { host: string; token: string }) =>
      skillsApi.setRepoToken(host, token),
    onSuccess,
  });
  const deleteToken = useMutation({
    mutationFn: (host: string) => skillsApi.deleteRepoToken(host),
    onSuccess,
  });
  return {
    setToken: (host: string, token: string) =>
      setToken.mutateAsync({ host, token }),
    deleteToken: (host: string) => deleteToken.mutateAsync(host),
  };
}

/**
 * 删除仓库
 */
export function useRemoveSkillRepo() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ owner, name }: { owner: string; name: string }) =>
      skillsApi.removeRepo(owner, name),
    onMutate: nextRepoMutation,
    onSuccess: async (_result, repo, ctx) => {
      void queryClient.invalidateQueries({ queryKey: ["skills", "repos"] });
      if (!isLatestRepoMutation(ctx)) return;
      await patchRepoDiscovery(queryClient, repo);
    },
  });
}

/**
 * Web 模式下从上传的多个 ZIP 归档安装 Skills
 * 成功后直接更新缓存，不触发重新加载/刷新
 */
export function useInstallSkillArchives() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ files, currentApp }: { files: File[]; currentApp: AppId }) =>
      skillsApi.installFromArchives(files, currentApp),
    onSuccess: (results) => {
      const installedSkills = results.flatMap((result) => result.installed);
      if (installedSkills.length === 0) {
        return;
      }

      queryClient.setQueryData<InstalledSkill[]>(
        ["skills", "installed"],
        (oldData) => mergeInstalledSkills(oldData, installedSkills),
      );
    },
  });
}

/**
 * 检查 Skills 更新（手动触发）
 */
export function useCheckSkillUpdates() {
  // 可更新的 Skill 和没读到的仓库一起返回（同上游）
  return useQuery({
    queryKey: ["skills", "updates"],
    queryFn: () => skillsApi.checkUpdates(),
    enabled: false,
    staleTime: 5 * 60 * 1000,
  });
}

export function useCheckSelectedSkillUpdates() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (ids: string[]) => skillsApi.checkUpdates(ids),
    onSuccess: (checked, ids) => {
      const updatesKey = ["skills", "updates"];
      const checkedRepos = new Set(
        queryClient
          .getQueryData<InstalledSkill[]>(["skills", "installed"])
          ?.filter(({ id }) => ids.includes(id))
          .map(({ repoOwner, repoName }) => `${repoOwner}/${repoName}`),
      );
      queryClient.setQueryData<SkillUpdateCheckResult>(
        updatesKey,
        (known) => ({
          updates: [
            ...(known?.updates ?? []).filter(({ id }) => !ids.includes(id)),
            ...checked.updates,
          ],
          failures: [
            ...(known?.failures ?? []).filter(
              ({ owner, name }) => !checkedRepos.has(`${owner}/${name}`),
            ),
            ...checked.failures,
          ],
        }),
        {
          updatedAt: queryClient.getQueryState(updatesKey)?.dataUpdatedAt ?? 0,
        },
      );
    },
  });
}

/**
 * 更新单个 Skill
 */
export function useUpdateSkill() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => skillsApi.updateSkill(id),
    onSuccess: (updatedSkill) => {
      queryClient.setQueryData<InstalledSkill[]>(
        ["skills", "installed"],
        (oldData) => {
          if (!oldData) return [updatedSkill];
          return oldData.map((skill) =>
            skill.id === updatedSkill.id ? updatedSkill : skill,
          );
        },
      );
      queryClient.setQueryData<SkillUpdateCheckResult>(
        ["skills", "updates"],
        (oldData) =>
          oldData && {
            ...oldData,
            updates: oldData.updates.filter(
              (update) => update.id !== updatedSkill.id,
            ),
          },
      );
    },
    // 更新会重新下载文件，原来缺文件的不再缺；失败时也可能已经替换了文件。
    onSettled: () =>
      queryClient.invalidateQueries({
        queryKey: ["skills", "installed", "missing"],
      }),
  });
}

/**
 * 搜索 skills.sh 公共目录
 * 同一查询 5 分钟内直接复用缓存，换查询时先保留上一次结果直到新结果返回
 */
export function useSearchSkillsSh(query: string, limit: number) {
  return useQuery({
    queryKey: ["skills", "skillssh", query, limit],
    queryFn: () => skillsApi.searchSkillsSh(query, limit),
    enabled: query.length >= 2,
    staleTime: 5 * 60 * 1000,
    placeholderData: keepPreviousData,
  });
}

// ========== 辅助类型 ==========

export type {
  InstalledSkill,
  DiscoverableSkill,
  ImportSkillSelection,
  SkillBackupEntry,
  SkillArchiveInstallResult,
  SkillUpdateInfo,
  AppId,
};

/**
 * 发现时没读到的仓库（发现请求写进缓存，这里只订阅）
 */
export function useDiscoverableSkillsFailures() {
  return useSkillRepoFailures("discoverable");
}

export function useSkillRepoFailures(kind: "discoverable" | "updates") {
  return useQuery<SkillRepoFailure[]>({
    queryKey: ["skills", `${kind}-failures`],
    queryFn: async () => [],
    enabled: false,
  });
}
const SKILLS_RESYNC_MUTATION_KEY = ["skills", "resyncToApps"] as const;

/**
 * 立即重新同步：按开关和当前同步方式把 Skill 重新投影到各应用目录
 */
export function useResyncSkillsToApps() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: SKILLS_RESYNC_MUTATION_KEY,
    mutationFn: () => skillsApi.resync(),
    onSettled: () =>
      queryClient.invalidateQueries({ queryKey: ["skills", "installed"] }),
  });
}

/** 任一入口（⋯ 菜单或「存储与同步」对话框）的重新同步是否在进行：两处共用，避免并发重建同一目录 */
export function useIsResyncingSkills() {
  return useIsMutating({ mutationKey: SKILLS_RESYNC_MUTATION_KEY }) > 0;
}
