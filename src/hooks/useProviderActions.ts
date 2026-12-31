import type { ProviderEditorSave } from "@/lib/api/providers";
import { useCallback } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { showSuccessWithDesktopRestart } from "@/lib/grokDesktopSync";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import { piApi } from "@/lib/api/pi";
import { providersApi, settingsApi, openclawApi, type AppId } from "@/lib/api";
import type {
  Provider,
  UsageScript,
  OpenClawProviderConfig,
  OpenClawDefaultModel,
} from "@/types";
import {
  savedOpenClawModelIds,
  type OpenClawSuggestedDefaults,
} from "@/config/openclawProviderPresets";
import {
  useAddProviderMutation,
  useUpdateProviderMutation,
  useDeleteProviderMutation,
  useSwitchProviderMutation,
} from "@/lib/query";
import { providerUsageKeys } from "@/lib/query/usage";
import {
  extractErrorMessage,
  translatePiProviderMutationError,
} from "@/utils/errorUtils";
import { invalidatePiProviderCaches } from "@/lib/query/pi";
import {
  routeSwitchNeedsRestart,
  routeSwitchNotification,
} from "@/utils/routeSwitchNotification";
import { showDesktopRestartableToast } from "@/utils/desktopRestartToast";
import { injectBalanceUsageScript } from "@/config/balanceProviders";
import { injectCodingPlanUsageScript } from "@/config/codingPlanProviders";
import { getOpencodeDeclaredModels } from "@/components/providers/forms/helpers/opencodeFormUtils";
import { openclawKeys } from "@/hooks/useOpenClaw";
import { qoderApi } from "@/lib/api/qoder";
import { getRoutingReason } from "@/utils/routingReason";
import { supportsOfficialProxyTakeover } from "@/utils/providerCapabilities";
import { codexHistorySplitToastExtras } from "@/utils/codexHistorySplitHint";
import { appHas } from "@/config/appSpecs";

/**
 * Hook for managing provider actions (add, update, delete, switch)
 * Extracts business logic from App.tsx
 */
export function useProviderActions(
  activeApp: AppId,
  isProxyRunning?: boolean,
  isProxyTakeover?: boolean,
) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();

  const addProviderMutation = useAddProviderMutation(activeApp);
  const updateProviderMutation = useUpdateProviderMutation(activeApp);
  const deleteProviderMutation = useDeleteProviderMutation(activeApp);
  const switchProviderMutation = useSwitchProviderMutation(activeApp);

  const syncClaudePlugin = useCallback(
    async (provider: Provider) => {
      if (activeApp !== "claude") return;

      try {
        const settings = await settingsApi.get();
        if (!settings?.enableClaudePluginIntegration) {
          return;
        }

        const isOfficial = provider.category === "official";
        await settingsApi.applyClaudePluginConfig({ official: isOfficial });
      } catch (error) {
        const detail =
          extractErrorMessage(error) ||
          t("notifications.syncClaudePluginFailed", {
            defaultValue: "同步 Claude 插件失败",
          });
        toast.error(detail, { duration: 4200 });
      }
    },
    [activeApp, t],
  );

  // 添加供应商
  const addProvider = useCallback(
    async (
      provider: Omit<Provider, "id"> & {
        providerKey?: string;
        suggestedDefaults?: OpenClawSuggestedDefaults;
        addToLive?: boolean;
        ensureGrokBuildOfficialSeed?: boolean;
        ensureCodexOfficialSeed?: boolean;
        ensureClaudeDesktopOfficialSeed?: boolean;
        editorSave?: ProviderEditorSave;
      },
    ) => {
      // 命中 Coding Plan 路由表的新供应商自动启用套餐用量查询（上游 cc-switch 270a4ff3）；
      // 不是套餐时，88API 这类默认启用的余额供应商自动启用余额查询
      const enhanced = injectBalanceUsageScript(
        activeApp,
        injectCodingPlanUsageScript(activeApp, provider),
      );
      await addProviderMutation.mutateAsync(enhanced);

      // OpenClaw: register models to allowlist after adding provider
      if (activeApp === "openclaw" && provider.suggestedDefaults) {
        const { model, modelCatalog } = provider.suggestedDefaults;
        let modelsRegistered = false;

        try {
          // 1. Merge model catalog (allowlist)
          if (modelCatalog && Object.keys(modelCatalog).length > 0) {
            const existingCatalog = (await openclawApi.getModelCatalog()) || {};
            // 新补的空条目不覆盖已有条目（别名、手加的字段）；预设条目照旧覆盖
            const mergedCatalog = { ...existingCatalog };
            for (const [ref, entry] of Object.entries(modelCatalog)) {
              if (Object.keys(entry).length > 0 || !(ref in mergedCatalog)) {
                mergedCatalog[ref] = entry;
              }
            }
            await openclawApi.setModelCatalog(mergedCatalog);
            await queryClient.invalidateQueries({
              queryKey: openclawKeys.health,
            });
            modelsRegistered = true;
          }

          // 2. Set default model (only if not already set)
          if (model) {
            const existingDefault = await openclawApi.getDefaultModel();
            if (!existingDefault?.primary) {
              await openclawApi.setDefaultModel(model);
              await queryClient.invalidateQueries({
                queryKey: openclawKeys.health,
              });
            }
          }

          // Show success toast if models were registered
          if (modelsRegistered) {
            toast.success(
              t("notifications.openclawModelsRegistered", {
                defaultValue: "模型已注册到 /model 列表",
              }),
              { closeButton: true },
            );
          }
        } catch (error) {
          // Log warning but don't block main flow - provider config is already saved
          console.warn(
            "[OpenClaw] Failed to register models to allowlist:",
            error,
          );
        }
      }
    },
    [addProviderMutation, activeApp, queryClient, t],
  );

  // 更新供应商
  const updateProvider = useCallback(
    async (
      provider: Provider,
      originalId?: string,
      editorSave?: ProviderEditorSave,
    ) => {
      await updateProviderMutation.mutateAsync({
        provider,
        originalId,
        ...(editorSave ? { editorSave } : {}),
      });

      // OpenClaw: 编辑时新加的模型也登记到 /model 列表。只写进配置的供应商才登记，
      // 目录未设置时不新建，已有条目（别名、手加的字段）原样保留（上游 84dd0638）
      if (activeApp === "openclaw") {
        try {
          const live = await openclawApi.getLiveProvider(provider.id);
          const catalog = live && (await openclawApi.getModelCatalog());
          const added = catalog
            ? savedOpenClawModelIds(JSON.stringify(live))
                .map((id) => `${provider.id}/${id}`)
                .filter((ref) => !(ref in catalog))
            : [];
          if (catalog && added.length > 0) {
            await openclawApi.setModelCatalog({
              ...catalog,
              ...Object.fromEntries(added.map((ref) => [ref, {}])),
            });
            await queryClient.invalidateQueries({ queryKey: openclawKeys.all });
          }
        } catch (error) {
          console.warn(
            "[OpenClaw] Failed to register edited models to allowlist:",
            error,
          );
        }
      }
    },
    [updateProviderMutation, activeApp, queryClient],
  );

  // 切换供应商
  const switchProvider = useCallback(
    /** `acknowledgedRouting`：「需要路由」确认框里选了「仍然直连切换」，不再拦 */
    async (provider: Provider, options?: { acknowledgedRouting?: boolean }) => {
      const isCopilotProvider =
        activeApp === "claude" &&
        provider.meta?.providerType === "github_copilot";
      const routingReady =
        activeApp === "claude-desktop"
          ? isProxyRunning === true
          : isProxyTakeover === true;

      // 路由没就绪时，要经路由的卡不能直连切换（原因和卡片上「需要路由」徽标的说明同一份）
      const proxyRequiredReason =
        routingReady || options?.acknowledgedRouting
          ? null
          : getRoutingReason(activeApp, provider, t);

      if (proxyRequiredReason) {
        toast.warning(
          t("notifications.proxyRequiredForSwitch", {
            reason: proxyRequiredReason,
            defaultValue:
              "此供应商{{reason}}，需要代理服务才能正常使用，请先启动代理",
          }),
        );
        return;
      }

      if (
        isProxyTakeover &&
        provider.category === "official" &&
        !supportsOfficialProxyTakeover(activeApp, provider)
      ) {
        toast.error(
          t("notifications.officialBlockedByProxy", {
            defaultValue:
              "Routing 激活时不能切换到官方供应商，经由本地代理访问官方 API 可能导致账号风险",
          }),
          { duration: 6000 },
        );
        return;
      }

      try {
        const result = await switchProviderMutation.mutateAsync(provider.id);
        await syncClaudePlugin(provider);
        // 路由下的切换：路由当场换上游，客户端文件改写了才需要重启（提示里会说）
        if (activeApp === "gemini" && !result?.route)
          toast.info(t("notifications.geminiRestart"), {
            duration: 6000,
            closeButton: true,
          });

        // 按警告代码分别提示：auth 清理失败若显示为通用“回填失败”会误导用户。
        if (result?.warnings?.length) {
          const coded = [
            {
              code: "codex_auth_cleanup_failed",
              message: t("notifications.codexAuthCleanupFailed", {
                defaultValue:
                  "切换成功，但未能删除 auth.json，官方登录凭据仍留在磁盘上；如需彻底移除请手动删除 Codex 配置目录中的 auth.json",
              }),
            },
            {
              code: "omo_variant_cleanup_failed",
              message: t("notifications.omoVariantCleanupFailed", {
                defaultValue:
                  "切换成功，但未能删除另一个 OMO 变体（OMO / OMO Slim）的配置文件，OpenCode 可能同时加载两者；请在 OpenCode 配置目录中手动删除它",
              }),
            },
          ];
          for (const { code, message } of coded) {
            if (result.warnings.some((warning) => warning.startsWith(code))) {
              toast.warning(message, { duration: 6000 });
            }
          }
          const hasOtherWarnings = result.warnings.some(
            (warning) => !coded.some(({ code }) => warning.startsWith(code)),
          );
          if (hasOtherWarnings) {
            toast.warning(
              t("notifications.backfillWarning", {
                defaultValue:
                  "切换成功，但旧供应商配置回填失败，您手动修改的配置可能未保存",
              }),
              { duration: 5000 },
            );
          }
        }

        // Codex 会话分组的提醒并进「切换成功」那条，不另弹
        const splitExtras = result?.codexHistorySplit
          ? codexHistorySplitToastExtras(result.codexHistorySplit, t)
          : undefined;
        const toastOptions = { closeButton: true, ...splitExtras };
        // 客户端要重启才看得到这次切换时，装了桌面版的可以在提示里直接重启
        const showSwitched = (message: string) => {
          if (
            appHas(activeApp, "desktopApp") &&
            (!result?.route || routeSwitchNeedsRestart(result.route, activeApp))
          ) {
            showDesktopRestartableToast({
              app: activeApp,
              message,
              t,
              options: toastOptions,
              queryClient,
            });
          } else {
            showSuccessWithDesktopRestart(activeApp, message, t, toastOptions);
          }
        };

        // 根据供应商类型显示不同的成功提示
        if (result?.route) {
          showSwitched(
            routeSwitchNotification(result.route, activeApp, provider.name, t),
          );
        } else if (
          activeApp === "claude" &&
          provider.category !== "official" &&
          (isCopilotProvider ||
            provider.meta?.apiFormat === "openai_chat" ||
            provider.meta?.apiFormat === "openai_responses" ||
            provider.meta?.apiFormat === "gemini_native")
        ) {
          // OpenAI format provider: show proxy hint
          toast.info(
            isCopilotProvider
              ? t("notifications.copilotProxyHint")
              : provider.meta?.apiFormat === "gemini_native"
                ? t("notifications.geminiNativeFormatHint", {
                    defaultValue:
                      "此供应商使用 Gemini Native generateContent 格式，需要开启代理服务才能正常使用",
                  })
                : t("notifications.openAIFormatHint"),
            {
              duration: 5000,
              closeButton: true,
            },
          );
        } else if (activeApp === "agy") {
          // CLI 每次启动都读 config.json；桌面版只在启动时读（上游 28a4dfc4）
          showSwitched(
            t("notifications.agyRestartRequired", {
              defaultValue:
                "切换成功。新开的 agy 立即生效，Antigravity 桌面版重启后生效",
            }),
          );
        } else {
          // 普通供应商：显示切换成功
          // 共存式应用走到这里是「添加」，显示“已添加到配置”；
          // Hermes、Kimi 用同一个动作设默认，仍算「切换」（上游 ce30437e）
          const isMultiProviderApp =
            appHas(activeApp, "additive") &&
            activeApp !== "hermes" &&
            activeApp !== "kimi";
          const messageKey = isMultiProviderApp
            ? "notifications.addToConfigSuccess"
            : "notifications.switchSuccess";
          const defaultMessage = isMultiProviderApp
            ? "已添加到配置"
            : "切换成功！";

          showSwitched(t(messageKey, { defaultValue: defaultMessage }));
        }
      } catch {
        // 错误提示由 mutation 处理
      }
    },
    [
      switchProviderMutation,
      syncClaudePlugin,
      activeApp,
      isProxyRunning,
      isProxyTakeover,
      queryClient,
      t,
    ],
  );

  // 删除供应商
  const deleteProvider = useCallback(
    async (id: string) => {
      await deleteProviderMutation.mutateAsync(id);
    },
    [deleteProviderMutation],
  );

  // 保存用量脚本
  const saveUsageScript = useCallback(
    async (provider: Provider, script: UsageScript) => {
      try {
        const updatedProvider: Provider = {
          ...provider,
          meta: {
            ...provider.meta,
            usage_script: script,
          },
        };

        // Pi / Oh My Pi / Step Code 的用量脚本只存在数据库元数据里，不重写原生配置文件
        if (appHas(activeApp, "piFamily")) {
          await piApi.updateProviderUsageScript(provider.id, script, activeApp);
        } else {
          await providersApi.update(updatedProvider, activeApp);
        }
        await queryClient.invalidateQueries({
          queryKey: ["providers", activeApp],
        });
        // 🔧 保存用量脚本后，也应该失效该 provider 的用量查询缓存
        // 这样主页列表会使用新配置重新查询，而不是使用测试时的缓存
        await queryClient.invalidateQueries({
          queryKey: providerUsageKeys.script(provider.id, activeApp),
        });
        toast.success(
          t("provider.usageSaved", {
            defaultValue: "用量查询配置已保存",
          }),
          { closeButton: true },
        );
      } catch (error) {
        const detail =
          extractErrorMessage(error) ||
          t("provider.usageSaveFailed", {
            defaultValue: "用量查询配置保存失败",
          });
        toast.error(detail);
      }
    },
    [activeApp, queryClient, t],
  );

  // Set provider as default model (OpenClaw only)
  // OpenCode：只写 opencode.json 顶层 model，small_model 不动
  const setOpenCodeDefaultModel = useCallback(
    async (provider: Provider, modelId?: string) => {
      const modelIds = getOpencodeDeclaredModels(
        provider.id,
        provider.settingsConfig,
      ).map((model) => model.id);
      if (modelIds.length === 0) {
        toast.error(
          t("notifications.openclawNoModels", {
            defaultValue: "该供应商没有配置模型",
          }),
        );
        return;
      }
      const selected = modelId ?? modelIds[0];
      if (!modelIds.includes(selected)) {
        toast.error(
          t("notifications.openclawModelNotFound", {
            defaultValue: "所选模型已不存在，请刷新后重试",
          }),
        );
        return;
      }

      try {
        await providersApi.setOpenCodeDefaultModel(
          `${provider.id}/${selected}`,
        );
        await queryClient.invalidateQueries({
          queryKey: ["opencodeDefaultModel"],
        });
        toast.success(
          t("notifications.openclawDefaultModelSet", {
            defaultValue: "已设为默认模型",
          }),
          { closeButton: true },
        );
      } catch (error) {
        toast.error(
          extractErrorMessage(error) ||
            t("notifications.openclawDefaultModelSetFailed", {
              defaultValue: "设置默认模型失败",
            }),
        );
      }
    },
    [queryClient, t],
  );

  // Set provider as default model (OpenClaw / OpenCode)
  const setAsDefaultModel = useCallback(
    async (provider: Provider, modelId?: string) => {
      if (activeApp === "opencode") {
        await setOpenCodeDefaultModel(provider, modelId);
        return;
      }
      if (activeApp === "qoder") {
        // 自定义卡把 model.name 指到它的模型（没选就用它自己的默认模型），官方卡改成 auto
        try {
          await qoderApi.setDefaultModel(provider.id, modelId);
          toast.success(
            t("notifications.openclawDefaultModelSet", {
              defaultValue: "已设为默认模型",
            }),
            { closeButton: true },
          );
        } catch (error) {
          toast.error(
            extractErrorMessage(error) ||
              t("notifications.openclawDefaultModelSetFailed", {
                defaultValue: "设置默认模型失败",
              }),
          );
        } finally {
          await queryClient.invalidateQueries({
            queryKey: ["providers", "qoder"],
          });
        }
        return;
      }
      if (activeApp === "stepcode") {
        // 供应商和模型一起写进 Step Code 的 config.toml；没选就由后端用这家的第一个可用模型
        try {
          await piApi.setStepcodeDefaultModel(provider.id, modelId ?? null);
          toast.success(
            t("notifications.openclawDefaultModelSet", {
              defaultValue: "已设为默认模型",
            }),
            { closeButton: true },
          );
        } catch (error) {
          const detail = extractErrorMessage(error);
          toast.error(
            translatePiProviderMutationError(detail, t) ||
              detail ||
              t("notifications.openclawDefaultModelSetFailed", {
                defaultValue: "设置默认模型失败",
              }),
          );
        } finally {
          await invalidatePiProviderCaches(queryClient, "stepcode");
        }
        return;
      }
      const config = provider.settingsConfig as OpenClawProviderConfig;
      if (!config.models || config.models.length === 0) {
        toast.error(
          t("notifications.openclawNoModels", {
            defaultValue: "该供应商没有配置模型",
          }),
        );
        return;
      }
      const selectedIndex = modelId
        ? config.models.findIndex((model) => model.id === modelId)
        : 0;
      if (selectedIndex < 0) {
        toast.error(
          t("notifications.openclawModelNotFound", {
            defaultValue: "所选模型已不存在，请刷新后重试",
          }),
        );
        return;
      }

      // 选中的模型作主模型，这家其余模型依次作备选
      const model: OpenClawDefaultModel = {
        primary: `${provider.id}/${config.models[selectedIndex].id}`,
        fallbacks: config.models
          .filter((_, index) => index !== selectedIndex)
          .map((m) => `${provider.id}/${m.id}`),
      };

      try {
        await openclawApi.setDefaultModel(model);
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.defaultModel,
        });
        await queryClient.invalidateQueries({
          queryKey: openclawKeys.health,
        });
        toast.success(
          t("notifications.openclawDefaultModelSet", {
            defaultValue: "已设为默认模型",
          }),
          { closeButton: true },
        );
      } catch (error) {
        const detail =
          extractErrorMessage(error) ||
          t("notifications.openclawDefaultModelSetFailed", {
            defaultValue: "设置默认模型失败",
          });
        toast.error(detail);
      }
    },
    [activeApp, queryClient, setOpenCodeDefaultModel, t],
  );

  return {
    addProvider,
    updateProvider,
    switchProvider,
    deleteProvider,
    saveUsageScript,
    setAsDefaultModel,
  };
}
