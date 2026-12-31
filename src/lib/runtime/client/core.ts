import {
  resyncWebSkills,
  refreshWebLocalSkillMetadata,
  resyncWebMcp,
  getWebSkillStoragePaths,
  getWebInstalledSkillDir,
  setWebAppManaged,
  setWebFeatureEnabled,
  getWebAppsInUse,
  completeWebInitialSetup,
} from "./web";
import type { AppMode, StackRoleBindings } from "@/types/proxy";
import { getDefaultAppProxyConfig } from "./defaults";
import type { AppId } from "@/lib/api/types";
import type { QoderEdition } from "@/config/qoder";
import type { WorkBuddyEdition } from "@/config/workbuddy";
import {
  manageWebTools,
  getWebToolHostPlatform,
  getWebPreferredToolInstallation,
  setWebPreferredToolInstallation,
  invokeWebPlugins,
  getWebAppMode,
  setWebAppMode,
  setWebAggregationMember,
  setWebStackRoleBindings,
  restartWebProxyService,
  restartWebCodexDaemon,
  adoptWebCodexStackCatalog,
  acknowledgeWebCodexStaleClients,
  getWebCodexForcesMultiAgentV2,
  getWebCodexSessionCompression,
  setWebCodexSessionCompression,
  getWebCodexSessionsDiskUsage,
  addWebProviderToFailoverQueue,
  addWebProvider,
  getWebClaudeEditorView,
  getWebGeminiEditorView,
  getWebCodexEditorView,
  saveWebCodexEditor,
  getWebGrokEditorView,
  saveWebGrokEditor,
  getWebAgyEditorView,
  saveWebAgyEditor,
  saveWebGeminiEditor,
  saveWebClaudeEditor,
  extractWebCommonConfigSnippet,
  getWebCopilotModels,
  getWebCopilotModelsForAccount,
  getWebCopilotUsage,
  getWebCopilotUsageForAccount,
  getWebCopilotCliSignedInAccount,
  getWebCodingPlanQuota,
  getWebCodexOauthQuota,
  getWebXaiOauthQuota,
  getWebSubscriptionQuota,
  getWebBalance,
  createWebDbBackup,
  createWebProfile,
  deleteWebEnvVars,
  deleteWebProfile,
  downloadWebConfigExport,
  downloadWebUsage,
  getWebGrokDesktop,
  updateWebGrokDesktop,
  previewWebPrivacyFilter,
  getWebPrivacyRules,
  deleteWebProvider,
  deleteWebDbBackup,
  getWebEnvConflicts,
  getWebCommonConfigSnippet,
  getWebLiveProviderIds,
  getWebAutoFailoverEnabled,
  getWebAppConfigDir,
  getWebAppConfigDirOverride,
  getWebDefaultAppConfigDir,
  getWebDefaultConfigDir,
  getWebFailoverQueue,
  getWebGlobalProxyConfig,
  getWebProxyClientHost,
  getWebGlobalProxyUrl,
  getWebLogConfig,
  getWebConfigDir,
  getWebLatestReleaseInfo,
  setWebAutoLaunch,
  applyWebClaudePluginConfig,
  applyWebClaudeOnboardingSkip,
  clearWebClaudeOnboardingSkip,
  getWebUniversalProviders,
  getWebCustomIcons,
  addWebCustomIcon,
  renameWebCustomIcon,
  deleteWebCustomIcon,
  getWebOpenClawAgentsDefaults,
  getWebOpenClawDefaultModel,
  getWebOpenClawEnv,
  getWebOpenClawHealth,
  getWebOpenClawLiveProvider,
  getWebOpenClawModelCatalog,
  getWebOpenClawTools,
  getWebHermesHealth,
  getWebHermesLiveProviderIds,
  getWebHermesModelConfig,
  getWebHermesWebUiUrl,
  getWebHermesMemory,
  getWebHermesMemoryLimits,
  getWebOmoLocalFile,
  getWebCurrentOmoProviderId,
  disableWebCurrentOmo,
  getWebOmoSlimLocalFile,
  getWebCurrentOmoSlimProviderId,
  disableWebCurrentOmoSlim,
  getWebPricingModelSource,
  getWebProfiles,
  getWebMcpServers,
  getWebUnreadableMcpServers,
  getWebUnreadableProviders,
  getWebProviderHealth,
  getWebProviderUsage,
  fetchWebProviderModels,
  getWebOpenCodeModels,
  fetchWebWindowsEnvPaths,
  getWebProxyConfigForApp,
  getWebProxyStatus,
  getWebProxyTakeoverStatus,
  getWebClaudeDesktopStatus,
  getWebClaudeDesktopDefaultRoutes,
  getWebPrompts,
  getWebProviders,
  getWebSettings,
  getWebCurrentPromptFileContent,
  getWebCustomEndpoints,
  getWebInstalledSkills,
  checkWebSkillUpdates,
  getWebMissingSkills,
  removeWebMissingSkills,
  getWebLiveProviderSettings,
  getWebStreamCheckConfig,
  getWebSkillRepos,
  getWebSkillBackups,
  getWebManagedAuthStatus,
  getWebXaiOauthModels,
  getWebCodexOauthModels,
  getWebUnmanagedSkills,
  getWebOptimizerConfig,
  getWebPrivacyFilterConfig,
  listWebDbBackups,
  listWebBackupLocations,
  deleteWebBackupLocation,
  logoutWebManagedAuth,
  pollWebManagedAuthAccount,
  cancelWebManagedAuthLogin,
  renameWebDbBackup,
  removeWebProviderFromFailoverQueue,
  removeWebManagedAuthAccount,
  resetWebCircuitBreaker,
  restoreWebDbBackup,
  restoreWebCodexUnifiedHistory,
  saveWebSettings,
  hasWebCodexUnifyHistoryBackup,
  scanWebLocalProxies,
  diagnoseWebIp,
  getWebCopilotVscodeTargets,
  getWebCopilotVscodeSyncStatus,
  syncWebCopilotVscode,
  getWebRectifierConfig,
  setWebAutoFailoverEnabled,
  setWebAppConfigDirOverride,
  setWebCommonConfigSnippet,
  setWebLogConfig,
  setWebManagedAuthDefaultAccount,
  setWebOptimizerConfig,
  setWebPrivacyFilterConfig,
  setWebPricingModelSource,
  setWebGlobalProxyUrl,
  setWebRectifierConfig,
  setWebStreamCheckConfig,
  startWebManagedAuthLogin,
  syncWebCurrentProvidersLive,
  syncWebUniversalProvider,
  testWebProxyUrl,
  toggleWebMcpApp,
  updateWebTomlCommonConfigSnippet,
  launchWebHermesDashboard,
  setWebProxyTakeoverForApp,
  startWebProxyServer,
  stopWebProxyWithRestore,
  openWebProviderTerminal,
  switchWebProvider,
  switchWebProxyProvider,
  importWebMcpFromApps,
  scanWebUnmanagedMcpServers,
  importWebConfigUpload,
  migrateWebFromCcSwitch,
  importWebDefaultProviderConfig,
  streamCheckWebProvider,
  importWebPromptFromFile,
  importWebSkillsFromApps,
  installWebSkillUnified,
  migrateWebSkillStorage,
  updateWebSkill,
  upsertWebMcpServer,
  upsertWebPrompt,
  restoreWebSkillBackup,
  searchWebSkillsSh,
  uninstallWebSkillUnified,
  updateWebGlobalProxyConfig,
  setWebProxyClientHost,
  deleteWebMcpServer,
  deleteWebPrompt,
  deleteWebSkillBackup,
  addWebSkillRepo,
  discoverWebAvailableSkills,
  discoverWebRepoSkills,
  deleteWebDailyMemoryFile,
  getWebDailyMemoryFile,
  getWebSessionMessages,
  getWebSessions,
  syncWebSessionIndex,
  searchWebSessionContent,
  cancelWebSessionContentSearch,
  clearWebSessionIndex,
  launchWebSessionTerminal,
  getWebModelPricing,
  getWebModelsDevSyncConfig,
  getWebModelStats,
  getWebProviderStats,
  getWebRequestDetail,
  getWebRequestLogs,
  getWebUsageSummary,
  getWebUsageSummaryByApp,
  getWebUsageFirstDate,
  getWebSessionUsage,
  fetchWebExchangeRates,
  getWebUsageTrends,
  fetchWebdavRemoteInfo,
  addWebCustomEndpoint,
  getWebWorkspaceDirectoryPath,
  getWebWorkspaceFile,
  importWebProvidersFromLive,
  getWebZCodeConfigStatus,
  installWebSkillArchives,
  downloadWebdavSync,
  listWebDailyMemoryFiles,
  removeWebSkillRepo,
  getWebSkillRepoTokens,
  setWebSkillRepoToken,
  deleteWebSkillRepoToken,
  removeWebCustomEndpoint,
  removeWebProviderFromLiveConfig,
  addWebProviderToLiveConfig,
  kimiOAuthWeb,
  agyWeb,
  desktopAppWeb,
  workbuddyWeb,
  codebuddyWeb,
  stepcodeWeb,
  qoderWeb,
  claudeAccountWeb,
  dshWeb,
  fetchWebModelInfoDev,
  fetchWebModelsDev,
  saveWebDailyMemoryFile,
  setWebHermesMemory,
  setWebHermesMemoryEnabled,
  saveWebdavSyncSettings,
  clearWebdavSyncSettings,
  setWebOpenClawAgentsDefaults,
  setWebOpenClawDefaultModel,
  setWebOpenClawEnv,
  setWebOpenClawModelCatalog,
  setWebOpenClawTools,
  saveWebWorkspaceFile,
  searchWebDailyMemoryFiles,
  deleteWebSession,
  deleteWebSessions,
  deleteWebModelPricing,
  testWebApiEndpoints,
  testWebdavConnection,
  testWebUsageScript,
  toggleWebSkillApp,
  syncWebSessionUsage,
  getWebLastSessionScan,
  rebuildWebCodexUsage,
  recordWebModelsDevSyncResult,
  applyWebProfile,
  clearWebCurrentProfile,
  uploadWebdavSync,
  updateWebModelPricing,
  saveWebModelsDevSyncConfig,
  updateWebProfile,
  updateWebProvider,
  updateWebProxyConfigForApp,
  enableWebPrompt,
  upsertWebUniversalProvider,
  deleteWebUniversalProvider,
  getWebPiState,
  isWebOmpApiKeyReference,
  updateWebPiProviderUsageScript,
  getWebPiPromptFile,
  saveWebPiPromptFile,
  deleteWebPiPromptFile,
  listWebPiPromptTemplates,
  saveWebPiPromptTemplate,
  deleteWebPiPromptTemplate,
  getWebPiSessionDiscovery,
  getWebOpenCodeDefaultModel,
  setWebOpenCodeDefaultModel,
} from "./web";

type InvokeArgs = Record<string, unknown> | undefined;

const webUnsupportedError = (command: string): Error =>
  new Error(`[runtime:web] command not available in web runtime: ${command}`);

export async function invoke<T>(
  command: string,
  args?: InvokeArgs,
): Promise<T> {
  switch (command) {
    case "export_usage_data":
      return (await downloadWebUsage(args?.format as string, args)) as T;
    case "get_privacy_filter_builtin_rules":
      return (await getWebPrivacyRules()) as T;
    case "preview_privacy_filter":
      return (await previewWebPrivacyFilter(args)) as T;
    case "get_grokbuild_desktop_status":
      return (await getWebGrokDesktop("status")) as T;
    case "get_grok_desktop_usage_status":
      return (await getWebGrokDesktop("usage")) as T;
    case "set_grok_desktop_usage_enabled":
      return (await updateWebGrokDesktop("usage", args)) as T;
    case "grokbuild_desktop_account_live_state":
      return (await getWebGrokDesktop("live-state")) as T;
    case "grokbuild_desktop_account_import_current":
      return (await updateWebGrokDesktop("import-current")) as T;
    case "grokbuild_desktop_account_prepare_new_login":
      return (await updateWebGrokDesktop("prepare-new-login")) as T;
    case "grokbuild_desktop_account_open_app":
      return (await updateWebGrokDesktop("open-app")) as T;
    case "retry_grok_desktop_sync":
      return (await updateWebGrokDesktop("retry-sync")) as T;
    case "get_settings":
      return (await getWebSettings()) as T;
    case "save_settings":
      return (await saveWebSettings(args?.settings as any)) as T;
    case "set_app_managed":
      return (await setWebAppManaged(
        args?.app as string,
        Boolean(args?.managed),
      )) as T;
    case "set_feature_enabled":
      return (await setWebFeatureEnabled(
        args?.feature as string,
        Boolean(args?.enabled),
      )) as T;
    case "get_apps_in_use":
      return (await getWebAppsInUse()) as T;
    case "complete_initial_setup":
      return (await completeWebInitialSetup(
        (args?.apps as string[] | null | undefined) ?? null,
        (args?.disabledFeatures as string[] | undefined) ?? [],
        args?.language as string | undefined,
      )) as T;
    case "has_codex_unify_history_backup":
      return (await hasWebCodexUnifyHistoryBackup()) as T;
    case "codex_forces_multi_agent_v2":
      return (await getWebCodexForcesMultiAgentV2()) as T;
    case "get_codex_session_compression":
      return (await getWebCodexSessionCompression()) as T;
    case "set_codex_session_compression":
      return (await setWebCodexSessionCompression(Boolean(args?.enabled))) as T;
    case "get_codex_sessions_disk_usage":
      return (await getWebCodexSessionsDiskUsage()) as T;
    case "restore_codex_unified_history":
      return (await restoreWebCodexUnifiedHistory()) as T;
    case "get_common_config_snippet":
      return (await getWebCommonConfigSnippet(args?.appType as string)) as T;
    case "set_common_config_snippet":
      return (await setWebCommonConfigSnippet(
        args?.appType as string,
        (args?.snippet as string | undefined) ?? "",
      )) as T;
    case "extract_common_config_snippet":
      return (await extractWebCommonConfigSnippet(
        args?.appType as string,
        args?.settingsConfig as string | undefined,
      )) as T;
    case "update_toml_common_config_snippet":
      return (await updateWebTomlCommonConfigSnippet(
        (args?.configToml as string | undefined) ?? "",
        (args?.snippetToml as string | undefined) ?? "",
        args?.enabled === true,
      )) as T;
    case "sync_current_providers_live":
      return (await syncWebCurrentProvidersLive()) as T;
    case "webdav_test_connection":
      return (await testWebdavConnection(
        args?.settings as any,
        (args?.preserveEmptyPassword as boolean | undefined) ?? true,
      )) as T;
    case "webdav_sync_upload":
      return (await uploadWebdavSync(
        args?.allowPlaintextOverwrite === true,
      )) as T;
    case "webdav_sync_download":
      return (await downloadWebdavSync()) as T;
    case "webdav_sync_save_settings":
      return (await saveWebdavSyncSettings(
        args?.settings as any,
        (args?.passwordTouched as boolean | undefined) ?? false,
        args?.encryptionKeyTouched === true,
      )) as T;
    case "webdav_sync_clear_settings":
      return (await clearWebdavSyncSettings()) as T;
    case "webdav_sync_fetch_remote_info":
      return (await fetchWebdavRemoteInfo()) as T;
    case "export_config_download":
      return (await downloadWebConfigExport(args?.defaultName as string)) as T;
    case "import_config_upload":
      return (await importWebConfigUpload(args?.file as File)) as T;
    case "migrate_from_cc_switch":
      return (await migrateWebFromCcSwitch()) as T;
    case "get_rectifier_config":
      return (await getWebRectifierConfig()) as T;
    case "set_rectifier_config":
      return (await setWebRectifierConfig(args?.config as any)) as T;
    case "get_optimizer_config":
      return (await getWebOptimizerConfig()) as T;
    case "set_optimizer_config":
      return (await setWebOptimizerConfig(args?.config as any)) as T;
    case "get_privacy_filter_config":
      return (await getWebPrivacyFilterConfig()) as T;
    case "set_privacy_filter_config":
      return (await setWebPrivacyFilterConfig(args?.config as any)) as T;
    case "get_log_config":
      return (await getWebLogConfig()) as T;
    case "set_log_config":
      return (await setWebLogConfig(args?.config as any)) as T;
    case "get_stream_check_config":
      return (await getWebStreamCheckConfig()) as T;
    case "save_stream_check_config":
      return (await setWebStreamCheckConfig(args?.config as any)) as T;
    case "read_omo_local_file":
      return (await getWebOmoLocalFile()) as T;
    case "get_current_omo_provider_id":
      return (await getWebCurrentOmoProviderId()) as T;
    case "disable_current_omo":
      return (await disableWebCurrentOmo()) as T;
    case "read_omo_slim_local_file":
      return (await getWebOmoSlimLocalFile()) as T;
    case "get_current_omo_slim_provider_id":
      return (await getWebCurrentOmoSlimProviderId()) as T;
    case "disable_current_omo_slim":
      return (await disableWebCurrentOmoSlim()) as T;
    case "stream_check_provider":
      return (await streamCheckWebProvider(
        args?.appType as AppId,
        args?.providerId as string,
      )) as T;
    case "queryProviderUsage":
      return (await getWebProviderUsage(
        args?.app as AppId,
        args?.providerId as string,
      )) as T;
    case "get_managed_tool_versions":
      return manageWebTools<T>("versions", args ?? {});
    case "probe_tool_installations":
      return manageWebTools<T>("installations", args ?? {});
    case "list_tool_installations":
      return manageWebTools<T>("install-locations", args ?? {});
    case "run_tool_lifecycle_action":
      return manageWebTools<T>("action", args ?? {});
    case "prepare_tool_uninstall":
      return manageWebTools<T>("uninstall-plan", args ?? {});
    case "get_tool_installation_reports":
      return manageWebTools<T>("installation-reports", args ?? {});
    case "get_tool_installation_updates":
      return manageWebTools<T>("installation-updates", args ?? {});
    case "get_install_manager_availability":
      return manageWebTools<T>("install-managers", args ?? {});
    case "get_tool_host_platform":
      return getWebToolHostPlatform<T>();
    case "get_preferred_tool_installation":
      return getWebPreferredToolInstallation<T>(args?.tool as string);
    case "set_preferred_tool_installation":
      return setWebPreferredToolInstallation<T>(args ?? {});
    case "list_installed_plugins":
    case "list_plugin_catalog":
    case "list_plugin_marketplaces":
    case "install_plugin":
    case "uninstall_plugin":
    case "set_plugin_enabled":
    case "update_plugin":
    case "add_plugin_marketplace":
    case "remove_plugin_marketplace":
    case "refresh_plugin_marketplaces":
      return invokeWebPlugins<T>(command, args ?? {});
    case "fetch_models_for_config":
      return (await fetchWebProviderModels(
        args?.baseUrl as string,
        args?.apiKey as string,
        args?.isFullUrl as boolean | undefined,
        args?.modelsUrl as string | undefined,
        args?.customUserAgent as string | undefined,
        args?.apiFormat as string | undefined,
        args?.requestHeaders as Record<string, string> | undefined,
        args?.includeNonChatModels as boolean | undefined,
        args?.proxyUrl as string | undefined,
      )) as T;
    case "get_opencode_models":
      return (await getWebOpenCodeModels()) as T;
    case "get_codex_oauth_models":
      return (await getWebCodexOauthModels(
        args?.accountId as string | null | undefined,
      )) as T;
    case "get_xai_oauth_models":
      return (await getWebXaiOauthModels(
        args?.accountId as string | null | undefined,
      )) as T;
    case "get_windows_env_paths":
      return (await fetchWebWindowsEnvPaths()) as T;
    case "testUsageScript":
      return (await testWebUsageScript(
        args?.app as AppId,
        args?.providerId as string,
        {
          scriptCode: args?.scriptCode as string,
          timeout: args?.timeout as number | undefined,
          apiKey: args?.apiKey as string | undefined,
          baseUrl: args?.baseUrl as string | undefined,
          accessToken: args?.accessToken as string | undefined,
          userId: args?.userId as string | undefined,
          templateType: args?.templateType as string | undefined,
        },
      )) as T;
    case "read_live_provider_settings":
      return (await getWebLiveProviderSettings(args?.app as AppId)) as T;
    case "test_api_endpoints":
      return (await testWebApiEndpoints(
        (args?.urls as string[]) ?? [],
        args?.timeoutSecs as number | undefined,
        args?.proxyUrl as string | undefined,
      )) as T;
    case "get_custom_endpoints":
      return (await getWebCustomEndpoints(
        args?.app as AppId,
        args?.providerId as string,
      )) as T;
    case "add_custom_endpoint":
      return (await addWebCustomEndpoint(
        args?.app as AppId,
        args?.providerId as string,
        args?.url as string,
      )) as T;
    case "remove_custom_endpoint":
      return (await removeWebCustomEndpoint(
        args?.app as AppId,
        args?.providerId as string,
        args?.url as string,
      )) as T;
    case "create_db_backup":
      return (await createWebDbBackup()) as T;
    case "list_db_backups":
      return (await listWebDbBackups()) as T;
    case "restore_db_backup":
      return (await restoreWebDbBackup(args?.filename as string)) as T;
    case "rename_db_backup":
      return (await renameWebDbBackup(
        args?.oldFilename as string,
        args?.newName as string,
      )) as T;
    case "delete_db_backup":
      return (await deleteWebDbBackup(args?.filename as string)) as T;
    case "list_backup_locations":
      return (await listWebBackupLocations()) as T;
    case "delete_backup_location":
      return (await deleteWebBackupLocation(args?.id as string)) as T;
    case "get_providers": {
      const appId = args?.app as AppId | undefined;
      if (!appId) {
        return {} as T;
      }
      const result = await getWebProviders(appId);
      return result.providers as T;
    }
    case "get_unreadable_providers":
      return (await getWebUnreadableProviders(args?.app as AppId)) as T;
    case "get_current_provider": {
      const appId = args?.app as AppId | undefined;
      if (!appId) {
        return "" as T;
      }
      const result = await getWebProviders(appId);
      return result.currentProviderId as T;
    }
    case "get_codex_editor_view":
      return (await getWebCodexEditorView(args)) as T;
    case "save_codex_editor":
      return (await saveWebCodexEditor(args)) as T;
    case "get_grok_editor_view":
      return (await getWebGrokEditorView(args)) as T;
    case "save_grok_editor":
      return (await saveWebGrokEditor(args)) as T;
    case "get_agy_editor_view":
      return (await getWebAgyEditorView(args)) as T;
    case "save_agy_editor":
      return (await saveWebAgyEditor(args)) as T;
    case "get_gemini_editor_view":
      return (await getWebGeminiEditorView(args)) as T;
    case "save_gemini_editor":
      return (await saveWebGeminiEditor(args)) as T;
    case "get_claude_editor_view":
      return (await getWebClaudeEditorView(
        args?.settings as Record<string, unknown>,
      )) as T;
    case "save_claude_editor":
      return (await saveWebClaudeEditor(args)) as T;
    case "save_stepcode_editor":
      return stepcodeWeb.saveEditor<T>(args);
    case "add_provider":
      return (await addWebProvider(
        args?.app as AppId,
        args?.provider as any,
        args?.addToLive as boolean | undefined,
      )) as T;
    case "add_provider_without_switching":
      return (await addWebProvider(
        args?.app as AppId,
        args?.provider as any,
        undefined,
        true,
      )) as T;
    case "update_provider":
      return (await updateWebProvider(
        args?.app as AppId,
        args?.provider as any,
        args?.originalId as string | undefined,
      )) as T;
    case "delete_provider":
      return (await deleteWebProvider(
        args?.app as AppId,
        args?.id as string,
      )) as T;
    case "switch_provider":
      return (await switchWebProvider(
        args?.app as AppId,
        args?.id as string,
      )) as T;
    case "open_provider_terminal":
      return (await openWebProviderTerminal(
        args?.app as AppId,
        args?.providerId as string,
        args?.cwd as string | undefined,
        args?.skipPermissions as boolean | undefined,
        args?.extraArgs as string | undefined,
        args?.agyUseCurrentLogin as boolean | undefined,
      )) as T;
    case "get_universal_providers":
      return (await getWebUniversalProviders()) as T;
    case "upsert_universal_provider":
      return (await upsertWebUniversalProvider(args?.provider as any)) as T;
    case "delete_universal_provider":
      return (await deleteWebUniversalProvider(args?.id as string)) as T;
    case "sync_universal_provider":
      return (await syncWebUniversalProvider(args?.id as string)) as T;
    case "get_custom_icons":
      return (await getWebCustomIcons()) as T;
    case "add_custom_icon":
      return (await addWebCustomIcon(
        args?.name as string,
        args?.data as string,
      )) as T;
    case "rename_custom_icon":
      return (await renameWebCustomIcon(
        args?.id as string,
        args?.name as string,
      )) as T;
    case "delete_custom_icon":
      return (await deleteWebCustomIcon(args?.id as string)) as T;
    case "get_opencode_default_model":
      return (await getWebOpenCodeDefaultModel()) as T;
    case "set_opencode_default_model":
      return (await setWebOpenCodeDefaultModel(args?.model as string)) as T;
    case "get_opencode_live_provider_ids":
      return (await getWebLiveProviderIds("opencode")) as T;
    case "get_openclaw_live_provider_ids":
      return (await getWebLiveProviderIds("openclaw")) as T;
    case "get_pi_live_provider_ids":
      return (await getWebLiveProviderIds("pi")) as T;
    case "get_zcode_live_provider_ids":
      return (await getWebLiveProviderIds("zcode")) as T;
    case "import_zcode_providers_from_live":
      return (await importWebProvidersFromLive("zcode")) as T;
    case "get_zcode_config_status":
      return (await getWebZCodeConfigStatus()) as T;
    case "import_omp_providers_from_live":
      return (await importWebProvidersFromLive("omp")) as T;
    case "import_stepcode_providers_from_live":
      return (await importWebProvidersFromLive("stepcode")) as T;
    case "import_opencode_providers_from_live":
      return (await importWebProvidersFromLive("opencode")) as T;
    case "import_openclaw_providers_from_live":
      return (await importWebProvidersFromLive("openclaw")) as T;
    case "import_pi_providers_from_live":
      return (await importWebProvidersFromLive("pi")) as T;
    case "import_default_config":
      return (await importWebDefaultProviderConfig(args?.app as AppId)) as T;
    case "add_provider_to_live_config":
      return (await addWebProviderToLiveConfig(
        args?.app as AppId,
        args?.id as string,
      )) as T;
    case "agy_account_quota":
      return agyWeb.quota<T>(
        args?.accountId as string,
        args?.force === true,
        args?.maxAgeSecs as number | undefined,
      );
    case "agy_account_last_quota":
      return agyWeb.lastQuota<T>(args?.accountId as string);
    case "agy_account_open_login_terminal":
      return agyWeb.openLoginTerminal<T>();
    case "agy_account_open_desktop":
      return agyWeb.openDesktop<T>();
    case "agy_account_import_current":
      return agyWeb.importCurrent<T>();
    case "agy_account_submit_paste":
      return agyWeb.submitPaste<T>(
        args?.flowId as string,
        args?.value as string,
      );
    case "claude_account_submit_paste":
      return claudeAccountWeb.submitPaste<T>(
        args?.flowId as string,
        args?.pasted as string,
      );
    case "get_claude_account_quota":
      return claudeAccountWeb.quota<T>(args?.accountId as string);
    case "get_claude_default_plan":
      return claudeAccountWeb.defaultPlan<T>();
    case "get_claude_login_switch":
      return claudeAccountWeb.loginSwitch<T>();
    case "get_agy_desktop_status":
      return agyWeb.desktopStatus<T>();
    case "get_dsh_desktop_status":
      return agyWeb.dshDesktopStatus<T>();
    case "get_opencode_desktop_status":
      return agyWeb.opencodeDesktopStatus<T>();
    case "get_desktop_app_status":
      return desktopAppWeb.status<T>(
        args?.app as AppId,
        args?.forceRefresh as boolean | undefined,
      );
    case "restart_desktop_app":
      return desktopAppWeb.restart<T>(args?.app as AppId);
    case "get_official_claude_desktop_installation":
      return agyWeb.officialClaudeDesktop<T>();
    case "get_agy_admin_gateway_path":
      return agyWeb.adminGatewayPath<T>();
    case "get_official_workbuddy_installation":
      return workbuddyWeb.officialInstallation<T>(
        args?.edition as WorkBuddyEdition,
      );
    case "is_desktop_app_installed":
      return agyWeb.desktopAppInstalled<T>(
        args?.app as string,
        args?.workbuddyEdition as WorkBuddyEdition | undefined,
      );
    case "agy_account_supported":
      return agyWeb.supported<T>();
    case "workbuddy_account_live_state":
      return workbuddyWeb.liveState<T>();
    case "workbuddy_account_import_current":
      return workbuddyWeb.importCurrent<T>(
        args?.edition as WorkBuddyEdition | null | undefined,
      );
    case "workbuddy_account_prepare_new_login":
      return workbuddyWeb.prepareNewLogin<T>(
        (args?.reauthAccountId as string | null | undefined) ?? null,
        (args?.edition as WorkBuddyEdition | null | undefined) ?? null,
      );
    case "workbuddy_account_open_app":
      return workbuddyWeb.openApp<T>(
        args?.edition as WorkBuddyEdition | null | undefined,
      );
    case "workbuddy_account_quota":
      return workbuddyWeb.quota<T>(
        args?.accountId as string,
        Boolean(args?.force),
      );
    case "workbuddy_model_owners":
      return workbuddyWeb.modelOwners<T>();
    case "get_workbuddy_config_status":
      return workbuddyWeb.configStatus<T>(
        args?.edition as WorkBuddyEdition | null | undefined,
      );
    case "codebuddy_account_live":
      return codebuddyWeb.live<T>();
    case "codebuddy_account_import_current":
      return codebuddyWeb.importCurrent<T>();
    case "codebuddy_account_open_login_terminal":
      return codebuddyWeb.openLoginTerminal<T>();
    case "codebuddy_account_switch_provider":
      return codebuddyWeb.switchProvider<T>(args?.providerId as string);
    case "codebuddy_account_quota":
      return codebuddyWeb.quota<T>(
        args?.accountId as string,
        (args?.lang as string | undefined) ?? "zh",
        Boolean(args?.force),
      );
    case "get_codebuddy_config_status":
      return codebuddyWeb.configStatus<T>();
    case "stepcode_account_live":
      return stepcodeWeb.live<T>();
    case "stepcode_account_import_current":
      return stepcodeWeb.importCurrent<T>();
    case "stepcode_account_switch_provider":
      return stepcodeWeb.switchProvider<T>(args?.providerId as string);
    case "stepcode_account_quota":
      return stepcodeWeb.quota<T>(
        args?.accountId as string,
        Boolean(args?.force),
      );
    case "get_qoder_auth_status":
      return qoderWeb.authStatus<T>();
    case "import_current_qoder_account":
      return qoderWeb.importCurrent<T>();
    case "start_qoder_login":
      return qoderWeb.startLogin<T>(
        (args?.accountId as string | null | undefined) ?? null,
      );
    case "poll_qoder_login":
      return qoderWeb.pollLogin<T>(args?.flowId as string);
    case "cancel_qoder_login":
      return qoderWeb.cancelLogin<T>(args?.flowId as string);
    case "use_qoder_account":
      return qoderWeb.useAccount<T>(args?.accountId as string);
    case "delete_qoder_account":
      return qoderWeb.deleteAccount<T>(args?.accountId as string);
    case "set_qoder_default_model":
      return qoderWeb.setDefaultModel<T>(
        args?.providerId as string,
        (args?.model as string | null | undefined) ?? null,
      );
    case "get_qoder_config_status":
      return qoderWeb.configStatus<T>();
    case "get_agy_models":
      return agyWeb.models<T>(args ?? {});
    case "dsh_account_status":
      return dshWeb.status<T>(args?.remote !== false);
    case "dsh_account_sign_out":
      return dshWeb.signOut<T>();
    case "dsh_account_login_start":
      return dshWeb.loginStart<T>();
    case "dsh_account_login_poll":
      return dshWeb.loginPoll<T>(args?.flowId as string);
    case "dsh_account_login_cancel":
      return dshWeb.loginCancel<T>(args?.flowId as string);
    case "kimi_oauth_status":
      return kimiOAuthWeb.status<T>(args?.identify !== false);
    case "kimi_oauth_start":
      return kimiOAuthWeb.start<T>(args ?? {});
    case "kimi_oauth_poll":
      return kimiOAuthWeb.poll<T>(args ?? {});
    case "kimi_oauth_cancel":
      return kimiOAuthWeb.cancel<T>(args ?? {});
    case "kimi_oauth_remove":
      return kimiOAuthWeb.remove<T>(args ?? {});
    case "kimi_oauth_quota":
      return kimiOAuthWeb.quota<T>(args?.accountId as string);
    case "kimi_oauth_models":
      return kimiOAuthWeb.models<T>(args?.accountId as string);
    case "kimi_oauth_use_account":
      return kimiOAuthWeb.useAccount<T>(args ?? {});
    case "remove_provider_from_live_config":
      return (await removeWebProviderFromLiveConfig(
        args?.app as AppId,
        args?.id as string,
      )) as T;
    case "get_openclaw_default_model":
      return (await getWebOpenClawDefaultModel()) as T;
    case "set_openclaw_default_model":
      return (await setWebOpenClawDefaultModel(args?.model as any)) as T;
    case "get_openclaw_model_catalog":
      return (await getWebOpenClawModelCatalog()) as T;
    case "set_openclaw_model_catalog":
      return (await setWebOpenClawModelCatalog(args?.catalog as any)) as T;
    case "get_openclaw_agents_defaults":
      return (await getWebOpenClawAgentsDefaults()) as T;
    case "set_openclaw_agents_defaults":
      return (await setWebOpenClawAgentsDefaults(args?.defaults as any)) as T;
    case "get_openclaw_env":
      return (await getWebOpenClawEnv()) as T;
    case "set_openclaw_env":
      return (await setWebOpenClawEnv(args?.env as any)) as T;
    case "get_openclaw_tools":
      return (await getWebOpenClawTools()) as T;
    case "set_openclaw_tools":
      return (await setWebOpenClawTools(args?.tools as any)) as T;
    case "scan_openclaw_config_health":
      return (await getWebOpenClawHealth()) as T;
    case "get_openclaw_live_provider":
      return (await getWebOpenClawLiveProvider(
        args?.providerId as string,
      )) as T;
    case "scan_hermes_config_health":
      return (await getWebHermesHealth()) as T;
    case "get_hermes_live_provider_ids":
      return (await getWebHermesLiveProviderIds()) as T;
    case "get_hermes_model_config":
      return (await getWebHermesModelConfig()) as T;
    case "get_hermes_web_ui_url":
      return (await getWebHermesWebUiUrl(
        args?.path as string | null | undefined,
      )) as T;
    case "launch_hermes_dashboard":
      return (await launchWebHermesDashboard()) as T;
    case "get_hermes_memory":
      return (await getWebHermesMemory(args?.kind as any)) as T;
    case "set_hermes_memory":
      return (await setWebHermesMemory(
        args?.kind as any,
        args?.content as string,
      )) as T;
    case "get_hermes_memory_limits":
      return (await getWebHermesMemoryLimits()) as T;
    case "set_hermes_memory_enabled":
      return (await setWebHermesMemoryEnabled(
        args?.kind as any,
        Boolean(args?.enabled),
      )) as T;
    case "get_latest_release_info":
      return (await getWebLatestReleaseInfo(
        args?.currentVersion as string | undefined,
      )) as T;
    case "set_auto_launch":
      return (await setWebAutoLaunch(Boolean(args?.enabled))) as T;
    case "apply_claude_plugin_config":
      return (await applyWebClaudePluginConfig(Boolean(args?.official))) as T;
    case "apply_claude_onboarding_skip":
      return (await applyWebClaudeOnboardingSkip()) as T;
    case "clear_claude_onboarding_skip":
      return (await clearWebClaudeOnboardingSkip()) as T;
    case "auth_start_login":
      return (await startWebManagedAuthLogin(
        args?.authProvider as string,
        (args?.targetAccountId as string | null | undefined) ?? null,
        args?.loginMethod as string | undefined,
        args?.githubDomain as string | undefined,
      )) as T;
    case "auth_poll_for_account":
      return (await pollWebManagedAuthAccount(
        args?.authProvider as string,
        args?.deviceCode as string,
      )) as T;
    case "auth_cancel_login":
      return (await cancelWebManagedAuthLogin(
        args?.authProvider as string,
        args?.deviceCode as string,
      )) as T;
    case "auth_get_status":
      return (await getWebManagedAuthStatus(args?.authProvider as string)) as T;
    case "auth_remove_account":
      return (await removeWebManagedAuthAccount(
        args?.authProvider as string,
        args?.accountId as string,
      )) as T;
    case "auth_set_default_account":
      return (await setWebManagedAuthDefaultAccount(
        args?.authProvider as string,
        args?.accountId as string,
      )) as T;
    case "auth_logout":
      return (await logoutWebManagedAuth(args?.authProvider as string)) as T;
    case "copilot_get_models":
      return (await getWebCopilotModels()) as T;
    case "copilot_get_models_for_account":
      return (await getWebCopilotModelsForAccount(
        args?.accountId as string,
      )) as T;
    case "copilot_get_usage":
      return (await getWebCopilotUsage()) as T;
    case "copilot_get_usage_for_account":
      return (await getWebCopilotUsageForAccount(
        args?.accountId as string,
      )) as T;
    case "copilot_cli_signed_in_account":
      return (await getWebCopilotCliSignedInAccount()) as T;
    case "get_copilot_vscode_targets":
      return (await getWebCopilotVscodeTargets()) as T;
    case "get_copilot_vscode_sync_status":
      return (await getWebCopilotVscodeSyncStatus()) as T;
    case "sync_copilot_vscode":
      return (await syncWebCopilotVscode()) as T;
    case "get_subscription_quota":
      return (await getWebSubscriptionQuota(args?.tool as string, {
        force: args?.force === true,
        maxAgeSecs: args?.maxAgeSecs as number | undefined,
      })) as T;
    case "get_codex_oauth_quota":
      return (await getWebCodexOauthQuota(
        (args?.accountId as string | null | undefined) ?? null,
      )) as T;
    case "get_xai_oauth_quota":
      return (await getWebXaiOauthQuota(
        (args?.accountId as string | null | undefined) ?? null,
      )) as T;
    case "get_coding_plan_quota":
      return (await getWebCodingPlanQuota(
        args?.baseUrl as string,
        args?.apiKey as string,
        args?.proxyUrl as string | undefined,
      )) as T;
    case "get_balance":
      return (await getWebBalance(
        args?.baseUrl as string,
        args?.apiKey as string,
        args?.proxyUrl as string | undefined,
      )) as T;
    case "check_env_conflicts":
      return (await getWebEnvConflicts(args?.app as string)) as T;
    case "delete_env_vars":
      return (await deleteWebEnvVars(
        (args?.conflicts as import("@/types/env").EnvConflict[]) ?? [],
      )) as T;
    case "get_mcp_servers":
      return (await getWebMcpServers()) as T;
    case "get_unreadable_mcp_servers":
      return (await getWebUnreadableMcpServers()) as T;
    case "list_profiles":
      return (await getWebProfiles()) as T;
    case "create_profile":
      return (await createWebProfile(
        args?.name as string,
        args?.scope as import("@/lib/api/profiles").ProfileScope,
      )) as T;
    case "update_profile":
      return (await updateWebProfile(args?.id as string, {
        name: args?.name as string | undefined,
        resnapshot: args?.resnapshot as boolean | undefined,
        scope: args?.scope as
          | import("@/lib/api/profiles").ProfileScope
          | undefined,
      })) as T;
    case "delete_profile":
      return (await deleteWebProfile(args?.id as string)) as T;
    case "apply_profile":
      return (await applyWebProfile(
        args?.id as string,
        args?.scope as import("@/lib/api/profiles").ProfileScope,
      )) as T;
    case "clear_current_profile":
      return (await clearWebCurrentProfile(
        args?.scope as import("@/lib/api/profiles").ProfileScope,
      )) as T;
    case "upsert_mcp_server":
      return (await upsertWebMcpServer(args?.server as any)) as T;
    case "delete_mcp_server":
      return (await deleteWebMcpServer(args?.id as string)) as T;
    case "toggle_mcp_app":
      return (await toggleWebMcpApp(
        args?.serverId as string,
        args?.app as AppId,
        Boolean(args?.enabled),
      )) as T;
    case "import_mcp_from_apps":
      return (await importWebMcpFromApps(
        args?.ids as string[] | undefined,
      )) as T;
    case "scan_unmanaged_mcp_servers":
      return (await scanWebUnmanagedMcpServers()) as T;
    case "get_prompts":
      return (await getWebPrompts(args?.app as AppId)) as T;
    case "upsert_prompt":
      return (await upsertWebPrompt(
        args?.app as AppId,
        args?.id as string,
        args?.prompt as any,
      )) as T;
    case "delete_prompt":
      return (await deleteWebPrompt(
        args?.app as AppId,
        args?.id as string,
      )) as T;
    case "enable_prompt":
      return (await enableWebPrompt(
        args?.app as AppId,
        args?.id as string,
      )) as T;
    case "import_prompt_from_file":
      return (await importWebPromptFromFile(args?.app as AppId)) as T;
    case "get_current_prompt_file_content":
      return (await getWebCurrentPromptFileContent(args?.app as AppId)) as T;
    case "get_installed_skills":
      return (await getWebInstalledSkills()) as T;
    case "refresh_local_skill_metadata":
      return (await refreshWebLocalSkillMetadata()) as T;
    case "resync_mcp_to_apps":
      return (await resyncWebMcp(args?.apps as any)) as T;
    case "skill_storage_paths":
      return (await getWebSkillStoragePaths()) as T;
    case "get_installed_skill_dir":
      return (await getWebInstalledSkillDir(args?.directory as string)) as T;
    case "resync_skills":
      return (await resyncWebSkills()) as T;
    case "get_skill_backups":
      return (await getWebSkillBackups()) as T;
    case "discover_available_skills":
      return (await discoverWebAvailableSkills(
        Boolean(args?.forceRefresh),
      )) as T;
    case "discover_repo_skills":
      return (await discoverWebRepoSkills(
        args?.owner as string,
        args?.name as string,
      )) as T;
    case "check_skill_updates":
      return (await checkWebSkillUpdates(
        args?.ids as string[] | undefined,
      )) as T;
    case "get_missing_skills":
      return (await getWebMissingSkills()) as T;
    case "remove_missing_skills":
      return (await removeWebMissingSkills(args?.ids as string[])) as T;
    case "install_skill_unified":
      return (await installWebSkillUnified(
        args?.skill as any,
        args?.currentApp as AppId,
      )) as T;
    case "update_skill":
      return (await updateWebSkill(args?.id as string)) as T;
    case "migrate_skill_storage":
      return (await migrateWebSkillStorage(args?.target as any)) as T;
    case "search_skills_sh":
      return (await searchWebSkillsSh(
        args?.query as string,
        args?.limit as number,
      )) as T;
    case "restore_skill_backup":
      return (await restoreWebSkillBackup(
        args?.backupId as string,
        args?.currentApp as AppId,
      )) as T;
    case "scan_unmanaged_skills":
      return (await getWebUnmanagedSkills()) as T;
    case "import_skills_from_apps":
      return (await importWebSkillsFromApps(args?.imports as any[])) as T;
    case "get_skill_repos":
      return (await getWebSkillRepos()) as T;
    case "add_skill_repo":
      return (await addWebSkillRepo(args?.repo as any)) as T;
    case "remove_skill_repo":
      return (await removeWebSkillRepo(
        args?.owner as string,
        args?.name as string,
      )) as T;
    case "get_skill_repo_tokens":
      return (await getWebSkillRepoTokens()) as T;
    case "set_skill_repo_token":
      return (await setWebSkillRepoToken(
        args?.host as string,
        args?.token as string,
      )) as T;
    case "delete_skill_repo_token":
      return (await deleteWebSkillRepoToken(args?.host as string)) as T;
    case "delete_skill_backup":
      return (await deleteWebSkillBackup(args?.backupId as string)) as T;
    case "install_skills_from_archives":
      return (await installWebSkillArchives(
        (args?.files as File[]) ?? [],
        args?.currentApp as AppId,
      )) as T;
    case "uninstall_skill_unified":
      return (await uninstallWebSkillUnified(args?.id as string)) as T;
    case "toggle_skill_app":
      return (await toggleWebSkillApp(
        args?.id as string,
        args?.app as AppId,
        Boolean(args?.enabled),
      )) as T;
    case "read_workspace_file":
      return (await getWebWorkspaceFile(args?.filename as string)) as T;
    case "write_workspace_file":
      return (await saveWebWorkspaceFile(
        args?.filename as string,
        args?.content as string,
      )) as T;
    case "list_daily_memory_files":
      return (await listWebDailyMemoryFiles()) as T;
    case "read_daily_memory_file":
      return (await getWebDailyMemoryFile(args?.filename as string)) as T;
    case "write_daily_memory_file":
      return (await saveWebDailyMemoryFile(
        args?.filename as string,
        args?.content as string,
      )) as T;
    case "delete_daily_memory_file":
      return (await deleteWebDailyMemoryFile(args?.filename as string)) as T;
    case "search_daily_memory_files":
      return (await searchWebDailyMemoryFiles(args?.query as string)) as T;
    case "get_workspace_directory_path":
      return (await getWebWorkspaceDirectoryPath(
        args?.subdir as "workspace" | "memory",
      )) as T;
    case "list_sessions":
      return (await getWebSessions()) as T;
    case "sync_session_index":
      return (await syncWebSessionIndex()) as T;
    case "search_session_content":
      return (await searchWebSessionContent(
        args?.query as string,
        args?.providerIds as string[] | undefined,
        args?.limit as number | undefined,
        args?.requestId as string | undefined,
      )) as T;
    case "cancel_session_content_search":
      return (await cancelWebSessionContentSearch(
        args?.requestId as string,
      )) as T;
    case "clear_session_index":
      return (await clearWebSessionIndex()) as T;
    case "get_session_messages":
      return (await getWebSessionMessages(
        args?.providerId as string,
        args?.sourcePath as string,
      )) as T;
    case "launch_session_terminal":
      return (await launchWebSessionTerminal({
        command: args?.command as string,
        cwd: args?.cwd as string | null | undefined,
        customConfig: args?.customConfig as string | null | undefined,
      })) as T;
    case "delete_session":
      return (await deleteWebSession({
        providerId: args?.providerId as string,
        sessionId: args?.sessionId as string,
        sourcePath: args?.sourcePath as string,
      })) as T;
    case "delete_sessions":
      return (await deleteWebSessions(
        (args?.items as {
          providerId: string;
          sessionId: string;
          sourcePath: string;
        }[]) ?? [],
      )) as T;
    case "get_pi_current_state":
      return (await getWebPiState("pi")) as T;
    case "get_omp_current_state":
      return (await getWebPiState("omp")) as T;
    case "get_stepcode_current_state":
      return (await getWebPiState("stepcode")) as T;
    case "set_stepcode_default_model":
      return stepcodeWeb.setDefaultModel<T>(
        args?.providerId as string,
        (args?.modelId as string | null | undefined) ?? null,
      );
    case "omp_api_key_is_reference":
      return (await isWebOmpApiKeyReference(String(args?.value ?? ""))) as T;
    case "update_pi_provider_usage_script":
      return (await updateWebPiProviderUsageScript(
        args?.app as "pi" | "omp" | "stepcode",
        args?.id as string,
        args?.usageScript,
      )) as T;
    case "get_pi_prompt_file":
      return (await getWebPiPromptFile(args?.kind as any)) as T;
    case "save_pi_prompt_file":
      return (await saveWebPiPromptFile(
        args?.kind as any,
        args?.expectedRevision as string,
        args?.content as string,
      )) as T;
    case "delete_pi_prompt_file":
      return (await deleteWebPiPromptFile(
        args?.kind as any,
        args?.expectedRevision as string,
      )) as T;
    case "list_pi_prompt_templates":
      return (await listWebPiPromptTemplates()) as T;
    case "save_pi_prompt_template":
      return (await saveWebPiPromptTemplate(
        args?.slug as string,
        args?.originalSlug as string | undefined,
        args?.expectedRevision as string,
        args?.content as string,
      )) as T;
    case "delete_pi_prompt_template":
      return (await deleteWebPiPromptTemplate(
        args?.slug as string,
        args?.expectedRevision as string,
      )) as T;
    case "get_pi_session_discovery":
      return (await getWebPiSessionDiscovery()) as T;
    case "get_usage_summary":
      return (await getWebUsageSummary(
        args?.startDate as number | undefined,
        args?.endDate as number | undefined,
        args?.appType as string | undefined,
        args?.providerName as string | undefined,
        args?.model as string | undefined,
      )) as T;
    case "get_usage_summary_by_app":
      return (await getWebUsageSummaryByApp(
        args?.startDate as number | undefined,
        args?.endDate as number | undefined,
        args?.providerName as string | undefined,
        args?.model as string | undefined,
      )) as T;
    case "get_session_usage_summary":
      return (await getWebSessionUsage(
        args?.appType as string,
        args?.sessionId as string,
      )) as T;
    case "get_usage_first_date":
      return (await getWebUsageFirstDate(
        args?.appType as string | undefined,
        args?.providerName as string | undefined,
        args?.model as string | undefined,
      )) as T;
    case "get_usage_trends":
      return (await getWebUsageTrends(
        args?.startDate as number | undefined,
        args?.endDate as number | undefined,
        args?.appType as string | undefined,
        args?.providerName as string | undefined,
        args?.model as string | undefined,
      )) as T;
    case "get_provider_stats":
      return (await getWebProviderStats(
        args?.startDate as number | undefined,
        args?.endDate as number | undefined,
        args?.appType as string | undefined,
        args?.providerName as string | undefined,
        args?.model as string | undefined,
      )) as T;
    case "get_model_stats":
      return (await getWebModelStats(
        args?.startDate as number | undefined,
        args?.endDate as number | undefined,
        args?.appType as string | undefined,
        args?.providerName as string | undefined,
        args?.model as string | undefined,
      )) as T;
    case "get_request_logs":
      return (await getWebRequestLogs(
        args?.filters as any,
        (args?.page as number | undefined) ?? 0,
        (args?.pageSize as number | undefined) ?? 20,
      )) as T;
    case "get_request_detail":
      return (await getWebRequestDetail(args?.requestId as string)) as T;
    case "get_model_pricing":
      return (await getWebModelPricing()) as T;
    case "update_model_pricing":
      return (await updateWebModelPricing(
        args?.modelId as string,
        args?.displayName as string,
        args?.inputCost as string,
        args?.outputCost as string,
        args?.cacheReadCost as string,
        args?.cacheCreationCost as string,
      )) as T;
    case "fetch_models_dev":
      return (await fetchWebModelsDev()) as T;
    case "fetch_modelinfo_dev":
      return (await fetchWebModelInfoDev()) as T;
    case "get_models_dev_sync_config":
      return (await getWebModelsDevSyncConfig()) as T;
    case "save_models_dev_sync_config":
      return (await saveWebModelsDevSyncConfig(args?.config as any)) as T;
    case "record_models_dev_sync_result":
      return (await recordWebModelsDevSyncResult(
        args?.expectedSource as any,
        args?.force as boolean,
        args?.result as any,
      )) as T;
    case "delete_model_pricing":
      return (await deleteWebModelPricing(args?.modelId as string)) as T;
    case "get_session_usage_last_sync":
      return (await getWebLastSessionScan()) as T;
    case "fetch_exchange_rates":
      return (await fetchWebExchangeRates()) as T;
    case "sync_session_usage":
      return (await syncWebSessionUsage()) as T;
    case "rebuild_codex_usage":
      return (await rebuildWebCodexUsage()) as T;
    case "get_app_mode":
      return (await getWebAppMode(args?.appType as AppId)) as T;
    case "restart_codex_daemon":
      return (await restartWebCodexDaemon()) as T;
    case "adopt_codex_stack_catalog":
      return (await adoptWebCodexStackCatalog()) as T;
    case "acknowledge_codex_stale_clients":
      return (await acknowledgeWebCodexStaleClients()) as T;
    case "set_app_mode":
      return (await setWebAppMode(
        args?.appType as AppId,
        args?.mode as AppMode,
        args?.routeProviderId as string | undefined,
      )) as T;
    case "set_aggregation_member":
      return (await setWebAggregationMember(
        args?.appType as AppId,
        args?.providerId as string,
        Boolean(args?.enabled),
      )) as T;
    case "set_stack_role_bindings":
      return (await setWebStackRoleBindings(
        args?.appType as AppId,
        (args?.bindings ?? {}) as StackRoleBindings,
      )) as T;
    case "restart_proxy_service":
      return (await restartWebProxyService(
        args?.config as import("@/types/proxy").GlobalProxyConfig,
      )) as T;
    case "start_proxy_server":
      return (await startWebProxyServer()) as T;
    case "stop_proxy_with_restore":
      return (await stopWebProxyWithRestore()) as T;
    case "get_proxy_status":
      return (await getWebProxyStatus()) as T;
    case "get_proxy_takeover_status":
      return (await getWebProxyTakeoverStatus()) as T;
    case "get_claude_desktop_status":
      return (await getWebClaudeDesktopStatus()) as T;
    case "get_claude_desktop_default_routes":
      return (await getWebClaudeDesktopDefaultRoutes()) as T;
    case "set_proxy_takeover_for_app":
      return (await setWebProxyTakeoverForApp(
        args?.appType as AppId,
        Boolean(args?.enabled),
      )) as T;
    case "get_global_proxy_url":
      return (await getWebGlobalProxyUrl()) as T;
    case "set_global_proxy_url":
      return (await setWebGlobalProxyUrl(
        (args?.url as string | undefined) ?? "",
      )) as T;
    case "test_proxy_url":
      return (await testWebProxyUrl(
        (args?.url as string | undefined) ?? "",
      )) as T;
    case "scan_local_proxies":
      return (await scanWebLocalProxies()) as T;
    case "diagnose_ip":
      return (await diagnoseWebIp(
        (args?.url as string | undefined) ?? "",
      )) as T;
    case "get_global_proxy_config":
      return (await getWebGlobalProxyConfig()) as T;
    case "update_global_proxy_config":
      return (await updateWebGlobalProxyConfig(args?.config as any)) as T;
    case "get_proxy_client_host":
      return (await getWebProxyClientHost()) as T;
    case "set_proxy_client_host":
      return (await setWebProxyClientHost(args?.host as string)) as T;
    case "get_proxy_config_for_app": {
      const appType = args?.appType as AppId | undefined;
      return (
        appType
          ? await getWebProxyConfigForApp(appType)
          : getDefaultAppProxyConfig()
      ) as T;
    }
    case "update_proxy_config_for_app":
      return (await updateWebProxyConfigForApp(args?.config as any)) as T;
    case "get_pricing_model_source":
      return (await getWebPricingModelSource(args?.appType as AppId)) as T;
    case "set_pricing_model_source":
      return (await setWebPricingModelSource(
        args?.appType as AppId,
        args?.value as string,
      )) as T;
    case "switch_proxy_provider":
      return (await switchWebProxyProvider(
        args?.appType as AppId,
        args?.providerId as string,
      )) as T;
    case "get_provider_health":
      return (await getWebProviderHealth(
        args?.appType as AppId,
        args?.providerId as string,
      )) as T;
    case "reset_circuit_breaker":
      return (await resetWebCircuitBreaker(
        args?.appType as AppId,
        args?.providerId as string,
      )) as T;
    case "get_failover_queue":
      return (await getWebFailoverQueue(args?.appType as AppId)) as T;
    case "add_to_failover_queue":
      return (await addWebProviderToFailoverQueue(
        args?.appType as AppId,
        args?.providerId as string,
      )) as T;
    case "remove_from_failover_queue":
      return (await removeWebProviderFromFailoverQueue(
        args?.appType as AppId,
        args?.providerId as string,
      )) as T;
    case "get_auto_failover_enabled":
      return (await getWebAutoFailoverEnabled(args?.appType as AppId)) as T;
    case "set_auto_failover_enabled":
      return (await setWebAutoFailoverEnabled(
        args?.appType as AppId,
        Boolean(args?.enabled),
      )) as T;
    case "get_app_config_dir_override":
      return (await getWebAppConfigDirOverride()) as T;
    case "get_app_config_dir":
      return (await getWebAppConfigDir()) as T;
    case "get_default_app_config_dir":
      return (await getWebDefaultAppConfigDir()) as T;
    case "set_app_config_dir_override":
      return (await setWebAppConfigDirOverride(
        (args?.path as string | null | undefined) ?? null,
      )) as T;
    case "get_config_dir":
      return (await getWebConfigDir(
        args?.app as AppId,
        args?.qoderEdition as QoderEdition | undefined,
        args?.workbuddyEdition as WorkBuddyEdition | undefined,
      )) as T;
    case "get_default_config_dir":
      return (await getWebDefaultConfigDir(
        args?.app as AppId,
        args?.qoderEdition as QoderEdition | undefined,
        args?.workbuddyEdition as WorkBuddyEdition | undefined,
      )) as T;
    case "open_external": {
      const url = typeof args?.url === "string" ? args.url : undefined;
      if (typeof window !== "undefined" && url) {
        window.open(url, "_blank", "noopener,noreferrer");
      }
      return undefined as T;
    }
    default:
      throw webUnsupportedError(command);
  }
}
