import { providerUsageKeys } from "./usage";
import { showSuccessWithDesktopRestart } from "@/lib/grokDesktopSync";
import { appHas } from "@/config/appSpecs";
import { qoderEdition } from "@/config/qoder";
import { workbuddyEdition } from "@/config/workbuddy";
import { parseProviderEditorConflict } from "@/utils/providerEditorConflict";
import type { ProviderEditorSave } from "@/lib/api/providers";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { providersApi, sessionsApi, settingsApi, type AppId } from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import type { DeleteSessionOptions } from "@/lib/api/sessions";
import type { ProviderMutationResult, SwitchResult } from "@/lib/api/providers";
import { showDesktopRestartableToast } from "@/utils/desktopRestartToast";
import type { Provider, SessionMeta, Settings } from "@/types";
import type { SubscriptionQuota } from "@/types/subscription";
import {
  extractErrorMessage,
  translateKimiProviderMutationError,
  translatePiProviderMutationError,
} from "@/utils/errorUtils";
import { generateUUID } from "@/utils/uuid";
import { openclawKeys } from "@/hooks/useOpenClaw";
import { invalidateHermesProviderCaches } from "@/hooks/useHermes";
import { invalidateZcodeProviderCaches } from "@/hooks/useZcode";
import {
  CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID,
  CODEX_OFFICIAL_PROVIDER_ID,
  GROKBUILD_OFFICIAL_PROVIDER_ID,
} from "@/utils/providerCapabilities";
import { invalidatePiProviderCaches } from "./pi";
import { CLAUDE_DESKTOP_STATUS_QUERY_KEY } from "./queries";
import {
  invalidateAgyLoginCaches,
  invalidateClaudeOfficialLoginCaches,
  invalidateGrokCliLoginCaches,
} from "./subscription";
import { invalidateWorkBuddyCaches } from "./workbuddy";

/** 没有返回结果对象时看不出有没有改到客户端配置，当作没改 */
function clientConfigChanged(
  result: ProviderMutationResult | boolean | undefined,
): boolean {
  return typeof result === "object" && Boolean(result?.clientConfigChanged);
}

/**
 * 新增、编辑、删除供应商的成功提示。这次改写了客户端配置、而客户端只在启动时读配置时，
 * 装了桌面版的可以在提示里直接重启；只改名称、备注、图标不会出现重启的内容。
 */
function useProviderSavedToast(app: AppId) {
  const queryClient = useQueryClient();
  const { t } = useTranslation();
  return (message: string, configChanged: boolean) => {
    const options = { closeButton: true };
    if (
      configChanged &&
      appHas(app, "desktopApp") &&
      appHas(app, "restartToApply")
    ) {
      showDesktopRestartableToast({
        app,
        message,
        t,
        options,
        queryClient,
        appendRestartHint: true,
      });
    } else {
      showSuccessWithDesktopRestart(app, message, t, options);
    }
  };
}

export const useAddProviderMutation = (appId: AppId) => {
  const queryClient = useQueryClient();
  const { t } = useTranslation();
  const showSaved = useProviderSavedToast(appId);

  return useMutation({
    mutationFn: async (
      providerInput: Omit<Provider, "id"> & {
        providerKey?: string;
        addToLive?: boolean;
        ensureGrokBuildOfficialSeed?: boolean;
        ensureCodexOfficialSeed?: boolean;
        ensureClaudeDesktopOfficialSeed?: boolean;
        editorSave?: ProviderEditorSave;
      },
    ) => {
      const {
        providerKey: _providerKey,
        addToLive,
        ensureGrokBuildOfficialSeed,
        ensureCodexOfficialSeed,
        ensureClaudeDesktopOfficialSeed,
        editorSave,
        ...rest
      } = providerInput;

      if (appId === "grokbuild" && ensureGrokBuildOfficialSeed) {
        // 导入前就有官方卡：这次「添加」什么都没加（带了全局设置改动时照样保存，算更新）
        const existedBefore = Boolean(
          (await providersApi.getAll(appId))[GROKBUILD_OFFICIAL_PROVIDER_ID],
        );
        await providersApi.importDefault(appId);
        const officialProvider = (await providersApi.getAll(appId))[
          GROKBUILD_OFFICIAL_PROVIDER_ID
        ];
        if (!officialProvider) {
          throw new Error("Grok Build official provider was not created");
        }
        const saved = editorSave
          ? await providersApi.update(
              { ...officialProvider, ...rest, id: officialProvider.id },
              appId,
              undefined,
              editorSave,
            )
          : undefined;
        return {
          provider: officialProvider,
          alreadyExisted: existedBefore && !editorSave,
          clientConfigChanged: clientConfigChanged(saved),
        };
      }

      if (appId === "claude-desktop" && ensureClaudeDesktopOfficialSeed) {
        // 官方卡已经有了就不再加第二张（上游 ensure_official_seed_by_id 同样只补缺）
        const existing = (await providersApi.getAll(appId))[
          CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID
        ];
        if (existing)
          return {
            provider: existing,
            alreadyExisted: true,
            clientConfigChanged: false,
          };
      }

      let id: string;
      let liveTarget = addToLive;

      if (appId === "copilot") {
        // Copilot CLI：自带模型卡的 id 就是 providers.json 里的供应商名（表单填的）；官方卡
        // 没有 provider 节点，用随机 id，也从不写进 providers.json
        id = providerInput.providerKey || generateUUID();
        if (!providerInput.providerKey) liveTarget = false;
      } else if (
        appId === "opencode" ||
        appId === "openclaw" ||
        appId === "hermes" ||
        appId === "pi" ||
        appId === "omp" ||
        appId === "mcode" ||
        appId === "kimi" ||
        appId === "dsh" ||
        appId === "workbuddy" ||
        appId === "codebuddy" ||
        appId === "zcode" ||
        appId === "qoder" ||
        appId === "stepcode"
      ) {
        if (
          providerInput.category === "omo" ||
          providerInput.category === "omo-slim"
        ) {
          const prefix = providerInput.category === "omo" ? "omo" : "omo-slim";
          id = `${prefix}-${generateUUID()}`;
        } else {
          if (!providerInput.providerKey) {
            throw new Error(`Provider key is required for ${appId}`);
          }
          id = providerInput.providerKey;
        }
      } else if (appId === "codex" && ensureCodexOfficialSeed) {
        id = CODEX_OFFICIAL_PROVIDER_ID;
      } else if (
        appId === "claude-desktop" &&
        ensureClaudeDesktopOfficialSeed
      ) {
        id = CLAUDE_DESKTOP_OFFICIAL_PROVIDER_ID;
      } else {
        id = generateUUID();
      }

      const newProvider: Provider = {
        ...rest,
        id,
        createdAt: Date.now(),
      };
      delete (newProvider as any).providerKey;

      const saved = editorSave
        ? await providersApi.add(newProvider, appId, liveTarget, editorSave)
        : await providersApi.add(newProvider, appId, liveTarget);
      return {
        provider: newProvider,
        alreadyExisted: false,
        clientConfigChanged: clientConfigChanged(saved),
      };
    },
    onSuccess: async (result) => {
      await queryClient.invalidateQueries({ queryKey: ["providers", appId] });

      if (appId === "opencode") {
        await queryClient.invalidateQueries({
          queryKey: ["omo", "current-provider-id"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo", "provider-count"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo-slim", "current-provider-id"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo-slim", "provider-count"],
        });
      }

      if (appId === "openclaw") {
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.health,
        });
      }

      if (appId === "hermes") {
        await invalidateHermesProviderCaches(queryClient);
      }
      if (appId === "zcode") {
        await invalidateZcodeProviderCaches(queryClient);
      }
      if (appHas(appId, "piFamily")) {
        await invalidatePiProviderCaches(queryClient, appId);
      }

      // 官方卡每个数据库只播一次：重新「添加」已有的官方卡（Claude Desktop / Grok Build）
      // 什么都没加，不能提示「已添加」
      if (result.alreadyExisted) {
        toast.info(
          t("notifications.officialProviderExists", {
            defaultValue: "该官方供应商已存在，无需重复添加",
          }),
          {
            closeButton: true,
          },
        );
      } else {
        showSaved(
          t("notifications.providerAdded", {
            defaultValue: "供应商已添加",
          }),
          result.clientConfigChanged,
        );
      }
    },
    onError: (error: Error) => {
      if (parseProviderEditorConflict(error)) return;
      const rawDetail = extractErrorMessage(error);
      const detail =
        (appHas(appId, "piFamily")
          ? translatePiProviderMutationError(rawDetail, t)
          : appId === "kimi"
            ? translateKimiProviderMutationError(rawDetail, t)
            : "") ||
        rawDetail ||
        t("common.unknown");
      toast.error(
        t("notifications.addFailed", {
          defaultValue: "添加供应商失败: {{error}}",
          error: detail,
        }),
      );
    },
    onSettled: async (_data, _error, variables) => {
      if (appId === "agy") {
        // 添加绑了账号的官方卡会切 agy 的全局登录（失败时也可能已写了一半）
        await invalidateAgyLoginCaches(queryClient, { awaitQuota: false });
      } else if (
        appId === "claude" &&
        (variables.category === "official" ||
          variables.meta?.authBinding?.authProvider === "claude_official")
      ) {
        // 加入生效的 Claude 官方卡可能把默认登录收成新账号（上游 9b6a9a0b）
        await invalidateClaudeOfficialLoginCaches(queryClient);
      } else if (
        appId === "grokbuild" &&
        (variables.category === "official" ||
          variables.ensureGrokBuildOfficialSeed)
      ) {
        await invalidateGrokCliLoginCaches(queryClient);
      }
    },
  });
};

export const useUpdateProviderMutation = (appId: AppId) => {
  const queryClient = useQueryClient();
  const { t } = useTranslation();
  const showSaved = useProviderSavedToast(appId);

  return useMutation({
    mutationFn: async ({
      provider,
      originalId,
      editorSave,
    }: {
      provider: Provider;
      originalId?: string;
      editorSave?: ProviderEditorSave;
    }) => {
      const saved = editorSave
        ? await providersApi.update(provider, appId, originalId, editorSave)
        : await providersApi.update(provider, appId, originalId);
      return { provider, clientConfigChanged: clientConfigChanged(saved) };
    },
    onSuccess: async (result, variables) => {
      await queryClient.invalidateQueries({ queryKey: ["providers", appId] });
      await queryClient.invalidateQueries({
        queryKey: providerUsageKeys.script(result.provider.id, appId),
      });
      if (variables.originalId && variables.originalId !== result.provider.id) {
        queryClient.removeQueries({
          queryKey: providerUsageKeys.script(variables.originalId, appId),
        });
      }
      if (appId === "openclaw") {
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.health,
        });
      }
      if (appId === "hermes") {
        await invalidateHermesProviderCaches(queryClient);
      }
      if (appId === "zcode") {
        await invalidateZcodeProviderCaches(queryClient);
      }
      if (appHas(appId, "piFamily")) {
        await invalidatePiProviderCaches(queryClient, appId);
      }
      showSaved(
        t("notifications.updateSuccess", {
          defaultValue: "供应商更新成功",
        }),
        result.clientConfigChanged,
      );
    },
    onError: (error: Error) => {
      if (parseProviderEditorConflict(error)) return;
      const rawDetail = extractErrorMessage(error);
      const detail =
        (appHas(appId, "piFamily")
          ? translatePiProviderMutationError(rawDetail, t)
          : appId === "kimi"
            ? translateKimiProviderMutationError(rawDetail, t)
            : "") ||
        rawDetail ||
        t("common.unknown");
      toast.error(
        t("notifications.updateFailed", {
          defaultValue: "更新供应商失败: {{error}}",
          error: detail,
        }),
      );
    },
    onSettled: async (_data, _error, variables) => {
      if (appId === "agy") {
        // 保存官方卡的新绑定会切 agy 的全局登录（失败时也可能已写了一半）
        await invalidateAgyLoginCaches(queryClient, { awaitQuota: false });
      } else if (appId === "grokbuild") {
        // 保存当前绑号的 Grok 官方卡会把原 CLI 登录收进授权中心再写入绑定的号；
        // 写入失败前也可能已经收过：成功失败都重读
        await invalidateGrokCliLoginCaches(queryClient);
      } else if (appId === "kimi" || appId === "qoder") {
        // 默认模型可能在 Kimi Code / Qoder 里改过：失败时也重读，页面上的「默认」才跟得上
        await queryClient.invalidateQueries({
          queryKey: ["providers", appId],
        });
      } else if (
        appId === "claude" &&
        (variables.provider.category === "official" ||
          variables.provider.meta?.authBinding?.authProvider ===
            "claude_official")
      ) {
        // 保存生效的 Claude 官方卡（改了绑定的号）同样可能换掉默认登录（上游 9b6a9a0b）
        await invalidateClaudeOfficialLoginCaches(queryClient);
      }
    },
  });
};

export const useDeleteProviderMutation = (appId: AppId) => {
  const queryClient = useQueryClient();
  const { t } = useTranslation();
  const showSaved = useProviderSavedToast(appId);

  return useMutation({
    mutationFn: async (providerId: string) =>
      clientConfigChanged(await providersApi.delete(providerId, appId)),
    onSuccess: async (configChanged) => {
      await queryClient.invalidateQueries({ queryKey: ["providers", appId] });

      if (appId === "opencode") {
        await queryClient.invalidateQueries({
          queryKey: ["omo", "current-provider-id"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo", "provider-count"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo-slim", "current-provider-id"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo-slim", "provider-count"],
        });
      }

      if (appId === "openclaw") {
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.health,
        });
      }

      if (appId === "hermes") {
        await invalidateHermesProviderCaches(queryClient);
      }
      if (appId === "zcode") {
        await invalidateZcodeProviderCaches(queryClient);
      }

      if (appHas(appId, "piFamily")) {
        await invalidatePiProviderCaches(queryClient, appId);
      }

      showSaved(
        t("notifications.deleteSuccess", {
          defaultValue: "供应商已删除",
        }),
        configChanged,
      );
    },
    onError: (error: Error) => {
      const rawDetail = extractErrorMessage(error);
      const detail =
        (appHas(appId, "piFamily")
          ? translatePiProviderMutationError(rawDetail, t)
          : appId === "kimi"
            ? translateKimiProviderMutationError(rawDetail, t)
            : "") ||
        rawDetail ||
        t("common.unknown");
      toast.error(
        t("notifications.deleteFailed", {
          defaultValue: "删除供应商失败: {{error}}",
          error: detail,
        }),
      );
    },
    onSettled: async () => {
      if (appId === "kimi" || appId === "qoder") {
        // 默认模型可能在 Kimi Code / Qoder 里改过：失败时也重读，页面上的「默认」才跟得上
        await queryClient.invalidateQueries({
          queryKey: ["providers", appId],
        });
      }
    },
  });
};

export const useSwitchProviderMutation = (appId: AppId) => {
  const queryClient = useQueryClient();
  const { t } = useTranslation();

  return useMutation({
    mutationFn: async (providerId: string): Promise<SwitchResult> => {
      return await providersApi.switch(providerId, appId);
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["providers", appId] });
      if (appId === "claude") {
        // 切到绑了账号的官方卡时，后端可能把原来的默认登录收成了新账号：授权中心和套餐缓存要重读
        // （额度在后台重查，不拖住切换）
        await invalidateClaudeOfficialLoginCaches(queryClient);
      }
      if (appId === "claude-desktop") {
        await queryClient.invalidateQueries({
          queryKey: CLAUDE_DESKTOP_STATUS_QUERY_KEY,
        });
      }

      // OpenCode/OpenClaw: also invalidate live provider IDs cache to update button state
      if (appId === "opencode") {
        await queryClient.invalidateQueries({
          queryKey: ["opencodeLiveProviderIds"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo", "current-provider-id"],
        });
        await queryClient.invalidateQueries({
          queryKey: ["omo-slim", "current-provider-id"],
        });
      }
      if (appId === "openclaw") {
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.liveProviderIds,
        });
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.defaultModel,
        });
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.health,
        });
      }
      if (appId === "hermes") {
        await invalidateHermesProviderCaches(queryClient);
      }
      if (appId === "zcode") {
        await invalidateZcodeProviderCaches(queryClient);
      }
      if (appHas(appId, "piFamily")) {
        await invalidatePiProviderCaches(queryClient, appId);
      }
      // 切换会顺带刷新托管 ChatGPT 账号的令牌：重查停在失败上的账号额度，
      // 免得主界面一直显示旧的「登录过期」
      await queryClient.invalidateQueries({
        predicate: (query) =>
          query.queryKey[0] === "codex_oauth" &&
          query.queryKey[1] === "quota" &&
          (query.state.status === "error" ||
            (query.state.data as SubscriptionQuota | undefined)?.success ===
              false),
      });
    },
    onError: (error: Error) => {
      const detail = extractErrorMessage(error) || t("common.unknown");

      toast.error(
        t("notifications.switchFailedTitle", { defaultValue: "切换失败" }),
        {
          description: t("notifications.switchFailed", {
            defaultValue: "切换失败：{{error}}",
            error: detail,
          }),
          duration: 6000,
          action: {
            label: t("common.copy", { defaultValue: "复制" }),
            onClick: () => {
              void copyText(detail).catch(() => undefined);
            },
          },
        },
      );
    },
    onSettled: async () => {
      if (appId === "agy") {
        // 切卡可能切换 Antigravity 网关或绑定账号；只等快速的登录状态，额度后台异步刷新，不阻塞切卡
        await invalidateAgyLoginCaches(queryClient, { awaitQuota: false });
      }
      if (appId === "grokbuild") {
        // 切到绑号的 Grok 官方卡时，后端可能把原 CLI 登录收成了新账号；
        // 切换失败前也可能已经收过，所以成功失败都重读授权中心和 CLI 额度
        await invalidateGrokCliLoginCaches(queryClient);
      }
    },
  });
};

export const useDeleteSessionMutation = () => {
  const queryClient = useQueryClient();
  const { t } = useTranslation();

  return useMutation({
    mutationFn: async (input: DeleteSessionOptions) => {
      await sessionsApi.delete(input);
      return input;
    },
    onSuccess: async (input) => {
      queryClient.setQueryData<SessionMeta[]>(["sessions"], (current) =>
        (current ?? []).filter(
          (session) =>
            !(
              session.providerId === input.providerId &&
              session.sessionId === input.sessionId &&
              session.sourcePath === input.sourcePath
            ),
        ),
      );
      queryClient.removeQueries({
        queryKey: ["sessionMessages", input.providerId, input.sourcePath],
      });

      await queryClient.invalidateQueries({ queryKey: ["sessions"] });

      toast.success(
        t("sessionManager.sessionDeleted", {
          defaultValue: "会话已删除",
        }),
      );
    },
    onError: (error: Error) => {
      const detail = extractErrorMessage(error) || t("common.unknown");
      toast.error(
        t("sessionManager.deleteFailed", {
          defaultValue: "删除会话失败: {{error}}",
          error: detail,
        }),
      );
    },
  });
};

export const useSaveSettingsMutation = () => {
  const queryClient = useQueryClient();
  const { i18n } = useTranslation();

  return useMutation({
    mutationFn: async (settings: Settings) => {
      // 保存前的版本要在保存前从缓存里取：没选版本时改界面语言也会换版本
      const previous = queryClient.getQueryData<Settings>(["settings"]);
      await settingsApi.save(settings);
      // 保存后的版本以后端给的为准（effectiveQoderEdition / effectiveWorkbuddyEdition）：
      // 没选版本时后端的回落前端猜不准；顺手把新设置放进缓存
      const saved = await settingsApi.get();
      queryClient.setQueryData(["settings"], saved);
      return {
        qoderEditionChanged:
          qoderEdition(previous, i18n.language) !==
          qoderEdition(saved, i18n.language),
        workbuddyEditionChanged:
          workbuddyEdition(previous, i18n.language) !==
          workbuddyEdition(saved, i18n.language),
      };
    },
    onSuccess: async ({ qoderEditionChanged, workbuddyEditionChanged }) => {
      await queryClient.invalidateQueries({ queryKey: ["settings"] });
      // 供应商列表的键不带版本：换了版本不重读，就还显示上一个版本的「已添加 / 默认」
      if (qoderEditionChanged) {
        await queryClient.invalidateQueries({
          queryKey: ["providers", "qoder"],
        });
      }
      if (workbuddyEditionChanged) {
        await invalidateWorkBuddyCaches(queryClient);
      }
    },
  });
};
