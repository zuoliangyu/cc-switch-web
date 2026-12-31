use indexmap::IndexMap;
use std::collections::HashSet;

use crate::app_config::{AppType, McpApps, McpServer};
use crate::database::UnreadableEntry;
use crate::error::AppError;
use crate::mcp;
use crate::mcp::ImportedMcpServers;
use crate::scope::Feature;
use crate::store::AppState;

/// MCP 相关业务逻辑（v3.7.0 统一结构）
pub struct McpService;

/// 「重新同步到各应用」里单个应用的结果
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAppSyncOutcome {
    pub app: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 一个还没纳入 CC Switch 的本机 MCP：名字和在哪些应用里找到。连接定义和凭据留在原生文件里，不传给页面。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmanagedMcpServer {
    pub id: String,
    pub apps: Vec<String>,
}

/// 只读发现的结果：按名字排序的未纳管条目，以及读失败的应用
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDiscoveryResult {
    pub servers: Vec<UnmanagedMcpServer>,
    pub failed_apps: Vec<String>,
}

/// 从应用导入 MCP 的范围和顺序，导入和发现共用这一张表。
/// 新应用支持 MCP 时加在这里，再在 `import_from_app` / `discover_from_app` 的 match 里各补一支
/// （两处都不写兜底分支，漏写编译不过）。
const MCP_IMPORT_APPS: [AppType; 17] = [
    AppType::Claude,
    AppType::Codex,
    AppType::Gemini,
    AppType::GrokBuild,
    AppType::OpenCode,
    AppType::Mcode,
    AppType::Pi,
    AppType::Kimi,
    AppType::Dsh,
    AppType::WorkBuddy,
    AppType::Codebuddy,
    AppType::Agy,
    AppType::Omp,
    AppType::Copilot,
    AppType::ZCode,
    AppType::Qoder,
    AppType::StepCode,
];

/// 这些应用的 live 写入和数据库提交在同一步完成（各自的 `sync_and_commit`），
/// 保存/删除之后的逐应用同步和移除要跳过它们。
fn commits_with_db(app: &AppType) -> bool {
    matches!(
        app,
        AppType::Mcode
            | AppType::Pi
            | AppType::Kimi
            | AppType::Dsh
            | AppType::Agy
            | AppType::Copilot
            | AppType::Omp
            | AppType::WorkBuddy
            | AppType::Codebuddy
            | AppType::ZCode
            | AppType::Qoder
            | AppType::StepCode
    )
}

/// 写客户端文件时用的启用标志：停用应用（[`crate::scope`]）的标志一律当成没勾。
/// 两边都是 false，就既不往它的文件里写、也不从里面删；库里的标志照原样保存，重新启用时再投影。
fn live_flags(apps: &McpApps) -> McpApps {
    let mut live = apps.clone();
    for app in apps.enabled_apps() {
        if !Feature::Mcp.enabled_for(&app) {
            live.set_enabled_for(&app, false);
        }
    }
    live
}

impl McpService {
    pub fn resync_app(state: &AppState, app: &AppType) -> McpAppSyncOutcome {
        match Self::sync_enabled_for_app(state, app) {
            Ok(()) => McpAppSyncOutcome {
                app: app.as_str().to_string(),
                ok: true,
                error: None,
            },
            Err(err) => {
                log::warn!("重新同步 MCP 到 {app:?} 失败: {err}");
                McpAppSyncOutcome {
                    app: app.as_str().to_string(),
                    ok: false,
                    error: Some(err.to_string()),
                }
            }
        }
    }

    pub fn resync_targets(apps: Option<&[String]>) -> Result<Vec<AppType>, AppError> {
        let managed = Self::live_sync_apps();
        let Some(apps) = apps.filter(|apps| !apps.is_empty()) else {
            return Ok(managed);
        };
        let mut targets = Vec::new();
        for raw in apps {
            let app = <AppType as std::str::FromStr>::from_str(raw)?;
            if !managed.contains(&app) {
                return Err(AppError::Message(format!(
                    "{} 不支持由 CC Switch 管理 MCP",
                    app.as_str()
                )));
            }
            if !targets.contains(&app) {
                targets.push(app);
            }
        }
        Ok(targets)
    }

    /// 由 CC Switch 管理 MCP 的应用；停用的应用不在内，MCP 功能关着时一个都没有。
    pub fn live_sync_apps() -> Vec<AppType> {
        Feature::Mcp
            .apps()
            .filter(|app| {
                !matches!(
                    app,
                    AppType::OpenClaw | AppType::Hermes | AppType::ClaudeDesktop
                )
            })
            .collect()
    }

    /// 只读扫描导入会读的那些用户级配置，列出库里还没有的名字。不写数据库，不改任何应用的文件；
    /// 一个应用读失败只记进 `failed_apps`，不影响其他应用。
    pub fn scan_unmanaged(state: &AppState) -> Result<McpDiscoveryResult, AppError> {
        let rows = state.db.get_mcp_server_rows()?;
        let managed: HashSet<&str> = rows
            .readable
            .keys()
            .map(String::as_str)
            .chain(rows.unreadable.iter().map(|entry| entry.id.as_str()))
            .collect();
        let mut found: IndexMap<String, Vec<String>> = IndexMap::new();
        let mut failed_apps = Vec::new();
        for app in MCP_IMPORT_APPS {
            // 应用停用或 MCP 功能关着时导入也不收，扫出来只会是一条永远导不进去的提示
            if !Feature::Mcp.enabled_for(&app) {
                continue;
            }
            match Self::discover_from_app(&app, &rows.readable) {
                Ok(ids) => {
                    for id in ids {
                        if !managed.contains(id.as_str()) {
                            found.entry(id).or_default().push(app.as_str().to_string());
                        }
                    }
                }
                Err(err) => {
                    log::warn!("扫描 {} 的 MCP 配置失败: {err}", app.as_str());
                    failed_apps.push(app.as_str().to_string());
                }
            }
        }
        found.sort_keys();
        Ok(McpDiscoveryResult {
            servers: found
                .into_iter()
                .map(|(id, apps)| UnmanagedMcpServer { id, apps })
                .collect(),
            failed_apps,
        })
    }

    /// 单个应用里导入会收下的名字（只读）。规则与 [`Self::import_from_app`] 一致，
    /// 否则提示「可导入」的条目导入时会被跳过，提示一直消不掉。
    fn discover_from_app(
        app: &AppType,
        managed: &IndexMap<String, McpServer>,
    ) -> Result<Vec<String>, AppError> {
        let read_live: fn(&mut ImportedMcpServers) -> Result<usize, AppError> = match app {
            AppType::Claude => mcp::import_from_claude,
            AppType::Codex => mcp::import_from_codex,
            AppType::Gemini => mcp::import_from_gemini,
            AppType::GrokBuild => mcp::import_from_grokbuild,
            AppType::OpenCode => mcp::import_from_opencode,
            AppType::ZCode => return mcp::zcode::discover_ids(),
            AppType::Mcode => return mcp::mcode::discover_ids(),
            AppType::Kimi => return mcp::kimi::discover_ids(),
            AppType::Dsh => return mcp::dsh::discover_ids(),
            AppType::WorkBuddy => return mcp::workbuddy::discover_ids(),
            AppType::Agy => return mcp::agy::discover_ids(),
            AppType::Pi => return mcp::pi::discover_ids(managed),
            AppType::Omp => return mcp::omp::discover_ids(),
            AppType::Copilot => return mcp::copilot::discover_ids(),
            AppType::Codebuddy => return mcp::codebuddy::discover_ids(),
            AppType::Qoder => return mcp::qoder::discover_ids(),
            AppType::StepCode => return mcp::stepcode::discover_ids(),
            // Hermes 与导入一致：Web 后端还没有它的 MCP 同步，不扫描。
            AppType::ClaudeDesktop | AppType::OpenClaw | AppType::Hermes => return Ok(Vec::new()),
        };
        // 这几个读取器只填内存里的临时结构，不碰原生文件和数据库
        let mut imported = ImportedMcpServers::new();
        read_live(&mut imported)?;
        Ok(imported.into_keys().collect())
    }

    /// 获取所有 MCP 服务器（统一结构）
    /// 读不出来的行不在这里，见 [`Self::list_unreadable`]（上游 fca6b1bb）。
    pub fn get_all_servers(state: &AppState) -> Result<IndexMap<String, McpServer>, AppError> {
        Ok(state.db.get_mcp_server_rows()?.readable)
    }

    /// 库里读不出来的 MCP 服务器：界面单独列出，只能删除。
    pub fn list_unreadable(state: &AppState) -> Result<Vec<UnreadableEntry>, AppError> {
        Ok(state.db.get_mcp_server_rows()?.unreadable)
    }

    /// 添加或更新 MCP 服务器
    pub fn upsert_server(state: &AppState, server: McpServer) -> Result<(), AppError> {
        // 存库用 `row`（标志照原样）；写各应用文件用 `server`（停用应用的标志当成没勾）。
        let row = server;
        let server = McpServer {
            apps: live_flags(&row.apps),
            ..row.clone()
        };
        // 读取旧状态：用于处理“编辑时取消勾选某个应用”的场景（需要从对应 live 配置中移除）。
        // 别的服务器读不出来不影响；这个 id 本身读不出来就在写任何 live 之前拒绝。
        let previous = state.db.get_mcp_server_rows()?.get(&server.id)?.cloned();
        let prev_apps = previous
            .as_ref()
            .map(|s| live_flags(&s.apps))
            .unwrap_or_default();

        // Keep our disabled OMP tombstone in step with edits while the checkbox is off.
        let managed_omp = Feature::Mcp.enabled_for(&AppType::Omp)
            && (server.apps.omp
                || prev_apps.omp
                || previous.as_ref().is_some_and(|saved| {
                    mcp::omp::is_disabled_managed(&saved.id, &saved.server).unwrap_or(false)
                }));
        // MCode / Pi / Kimi / Oh My Pi / Copilot CLI 的文件和数据库一起提交：任一步失败都恢复原样
        let save_with_copilot = || {
            if server.apps.copilot || prev_apps.copilot {
                mcp::copilot::sync_and_commit(
                    &server.id,
                    server.apps.copilot.then_some(&server.server),
                    || state.db.save_mcp_server(&row),
                )
            } else {
                state.db.save_mcp_server(&row)
            }
        };
        let save_with_omp = || {
            if managed_omp {
                mcp::omp::sync_and_commit(
                    &server.id,
                    mcp::omp::OmpChange::from_previous(
                        &server.server,
                        previous
                            .as_ref()
                            .map(|s| &s.server)
                            .unwrap_or(&server.server),
                        server.apps.omp,
                    ),
                    save_with_copilot,
                )
            } else {
                save_with_copilot()
            }
        };
        let save_with_workbuddy = || {
            if server.apps.workbuddy || prev_apps.workbuddy {
                mcp::workbuddy::sync_and_commit(
                    &server.id,
                    server.apps.workbuddy.then_some(&server.server),
                    save_with_omp,
                )
            } else {
                save_with_omp()
            }
        };
        let save_with_codebuddy = || {
            if server.apps.codebuddy || prev_apps.codebuddy {
                mcp::codebuddy::sync_and_commit(
                    &server.id,
                    server.apps.codebuddy.then_some(&server.server),
                    save_with_workbuddy,
                )
            } else {
                save_with_workbuddy()
            }
        };
        let save_with_dsh = || {
            if server.apps.dsh || prev_apps.dsh {
                mcp::dsh::sync_and_commit(
                    &server.id,
                    server.apps.dsh.then_some(&server.server),
                    save_with_codebuddy,
                )
            } else {
                save_with_codebuddy()
            }
        };
        let save_with_kimi = || {
            if server.apps.kimi || prev_apps.kimi {
                mcp::kimi::sync_and_commit(
                    &server.id,
                    server.apps.kimi.then_some(&server.server),
                    save_with_dsh,
                )
            } else {
                save_with_dsh()
            }
        };
        let save_with_agy = || {
            if server.apps.agy || prev_apps.agy {
                mcp::agy::sync_and_commit(
                    &server.id,
                    mcp::agy::AgyChange::from_enabled(server.apps.agy.then_some(&server.server)),
                    save_with_kimi,
                )
            } else {
                save_with_kimi()
            }
        };
        let save_with_pi = || {
            if server.apps.pi || prev_apps.pi {
                mcp::pi::sync_and_commit(
                    &state.db,
                    &server.id,
                    mcp::pi::PiChange::from_enabled(server.apps.pi.then_some(&server.server)),
                    save_with_agy,
                )
            } else {
                save_with_agy()
            }
        };
        let save_with_zcode = || {
            if server.apps.zcode || prev_apps.zcode {
                mcp::zcode::sync_and_commit(
                    &server.id,
                    server.apps.zcode.then_some(&server.server),
                    save_with_pi,
                )
            } else {
                save_with_pi()
            }
        };
        let save_with_qoder = || {
            if server.apps.qoder || prev_apps.qoder {
                mcp::qoder::sync_and_commit(
                    &server.id,
                    server.apps.qoder.then_some(&server.server),
                    save_with_zcode,
                )
            } else {
                save_with_zcode()
            }
        };
        let save_with_stepcode = || {
            if server.apps.stepcode || prev_apps.stepcode {
                // 传编辑前的定义：只有在这里改过的原生键才覆盖 config.toml 里的值
                mcp::stepcode::sync_and_commit(
                    &server.id,
                    server.apps.stepcode.then_some(&server.server),
                    previous.as_ref().map(|s| &s.server),
                    save_with_qoder,
                )
            } else {
                save_with_qoder()
            }
        };
        if server.apps.mcode || prev_apps.mcode {
            mcp::mcode::sync_and_commit(
                &server.id,
                server.apps.mcode.then_some(&server.server),
                save_with_stepcode,
            )?;
        } else {
            save_with_stepcode()?;
        }

        // 处理禁用：若旧版本启用但新版本取消，则需要从该应用的 live 配置移除
        for app in Feature::Mcp.apps().filter(|app| !commits_with_db(app)) {
            if prev_apps.is_enabled_for(&app) && !server.apps.is_enabled_for(&app) {
                Self::remove_server_from_app(&server.id, &app)?;
            }
        }

        // 同步到各个启用的应用
        Self::sync_server_to_apps(&server)?;

        Ok(())
    }

    /// 删除 MCP 服务器
    pub fn delete_server(state: &AppState, id: &str) -> Result<bool, AppError> {
        // 读不出来的行只删库里这一行：不知道它往各应用写过什么，不碰 live，也不写回任何东西。
        if state.db.get_unreadable_mcp_server(id)?.is_some() {
            state.db.delete_mcp_server(id)?;
            return Ok(true);
        }
        // 停用应用的文件不动：标志按没勾处理（见 `live_flags`），库里这一行照常删掉。
        let server = state
            .db
            .get_mcp_server_rows()?
            .readable
            .shift_remove(id)
            .map(|mut server| {
                server.apps = live_flags(&server.apps);
                server
            });

        if let Some(server) = server {
            let delete_with_copilot = || {
                if server.apps.copilot {
                    mcp::copilot::delete_and_commit(id, || state.db.delete_mcp_server(id))
                } else {
                    mcp::copilot::forget_options_and_commit(id, || state.db.delete_mcp_server(id))
                }
            };
            let delete_with_workbuddy = || {
                if server.apps.workbuddy {
                    mcp::workbuddy::sync_and_commit(id, None, delete_with_copilot)
                } else {
                    delete_with_copilot()
                }
            };
            let delete_with_codebuddy = || {
                if server.apps.codebuddy {
                    mcp::codebuddy::sync_and_commit(id, None, delete_with_workbuddy)
                } else {
                    delete_with_workbuddy()
                }
            };
            let delete_with_dsh = || {
                if server.apps.dsh {
                    mcp::dsh::sync_and_commit(id, None, delete_with_codebuddy)
                } else {
                    delete_with_codebuddy()
                }
            };
            let delete_with_kimi = || {
                if server.apps.kimi {
                    mcp::kimi::sync_and_commit(id, None, delete_with_dsh)
                } else {
                    delete_with_dsh()
                }
            };
            let delete_with_omp = || {
                if server.apps.omp {
                    mcp::omp::sync_and_commit(
                        id,
                        mcp::omp::OmpChange::Remove(Some(&server.server)),
                        delete_with_kimi,
                    )
                } else {
                    delete_with_kimi()
                }
            };
            let delete_with_agy = || {
                if server.apps.agy {
                    mcp::agy::sync_and_commit(id, mcp::agy::AgyChange::Remove, delete_with_omp)
                } else {
                    delete_with_omp()
                }
            };
            let delete_with_pi = || {
                if server.apps.pi {
                    mcp::pi::sync_and_commit(
                        &state.db,
                        id,
                        mcp::pi::PiChange::Remove,
                        delete_with_agy,
                    )
                } else {
                    delete_with_agy()
                }
            };
            let delete_with_zcode = || {
                if server.apps.zcode {
                    mcp::zcode::sync_and_commit(id, None, delete_with_pi)
                } else {
                    delete_with_pi()
                }
            };
            let delete_with_qoder = || {
                if server.apps.qoder {
                    mcp::qoder::sync_and_commit(id, None, delete_with_zcode)
                } else {
                    delete_with_zcode()
                }
            };
            let delete_with_stepcode = || {
                if server.apps.stepcode {
                    mcp::stepcode::sync_and_commit(id, None, None, delete_with_qoder)
                } else {
                    delete_with_qoder()
                }
            };
            if server.apps.mcode {
                mcp::mcode::sync_and_commit(id, None, delete_with_stepcode)?;
            } else {
                delete_with_stepcode()?;
            }
            if !server.apps.pi && Feature::Mcp.enabled_for(&AppType::Pi) {
                // 取消勾选只在 Pi 里禁用、条目还留着：服务器删了就一并清掉（尽力而为）
                if let Err(err) = mcp::pi::remove_disabled_if_managed(id, &server.server) {
                    log::warn!("清理 Pi 中已禁用的 MCP 条目 '{id}' 失败: {err}");
                }
            }
            if !server.apps.omp && Feature::Mcp.enabled_for(&AppType::Omp) {
                if let Err(err) = mcp::omp::remove_disabled_if_managed(id, &server.server) {
                    log::warn!("清理 Oh My Pi 中已禁用的 MCP 条目 '{id}' 失败: {err}");
                }
            }

            // 从所有应用的 live 配置中移除
            Self::remove_server_from_all_apps(id, &server)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// 命令入口用的 [`Self::toggle_app`]：先拿这个应用的切换锁再读改写 live 配置。
    ///
    /// 逐条写入是「读文件 → 改 → 写回」，并发的两次切换（批量勾选、和切换供应商或
    /// 重新同步撞在一起）会互相覆盖、丢掉对方写的条目。和 `resync_mcp_to_apps` 用同一把
    /// 锁。`toggle_app` 内部不拿这把锁（tokio 的锁不可重入），已经持锁的调用方直接调它。
    pub async fn toggle_app_locked(
        state: &AppState,
        server_id: &str,
        app: AppType,
        enabled: bool,
    ) -> Result<(), AppError> {
        let _guard = state.proxy_service.lock_switch_for_app(app.as_str()).await;
        Self::toggle_app(state, server_id, app, enabled)
    }

    /// 切换指定应用的启用状态。调用方负责先拿这个应用的切换锁（见 [`Self::toggle_app_locked`]）。
    pub fn toggle_app(
        state: &AppState,
        server_id: &str,
        app: AppType,
        enabled: bool,
    ) -> Result<(), AppError> {
        if !Feature::Mcp.enabled_for(&app) {
            // 应用停用着：只记标志，不碰它的文件，重新启用时再投影。
            state
                .db
                .update_mcp_server_app_enabled(server_id, &app, enabled)?;
            return Ok(());
        }
        if commits_with_db(&app) {
            if let Some(server) = state.db.get_mcp_server_rows()?.get(server_id)? {
                let spec = enabled.then_some(&server.server);
                let commit = || {
                    state
                        .db
                        .update_mcp_server_app_enabled(server_id, &app, enabled)
                };
                if app == AppType::Mcode {
                    mcp::mcode::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::Kimi {
                    mcp::kimi::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::Dsh {
                    mcp::dsh::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::Copilot {
                    mcp::copilot::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::WorkBuddy {
                    mcp::workbuddy::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::Codebuddy {
                    mcp::codebuddy::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::ZCode {
                    mcp::zcode::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::Qoder {
                    mcp::qoder::sync_and_commit(server_id, spec, commit)?;
                } else if app == AppType::StepCode {
                    mcp::stepcode::sync_and_commit(server_id, spec, None, commit)?;
                } else if app == AppType::Agy {
                    mcp::agy::sync_and_commit(
                        server_id,
                        mcp::agy::AgyChange::from_enabled(spec),
                        commit,
                    )?;
                } else if app == AppType::Omp {
                    mcp::omp::sync_and_commit(
                        server_id,
                        mcp::omp::OmpChange::from_enabled(&server.server, enabled),
                        commit,
                    )?;
                } else {
                    mcp::pi::sync_and_commit(
                        &state.db,
                        server_id,
                        mcp::pi::PiChange::from_enabled(spec),
                        commit,
                    )?;
                }
            }
            return Ok(());
        }
        if let Some(server) = state
            .db
            .update_mcp_server_app_enabled(server_id, &app, enabled)?
        {
            // 同步到对应应用
            if enabled {
                Self::sync_server_to_app(&server, &app)?;
            } else {
                Self::remove_server_from_app(server_id, &app)?;
            }
        }

        Ok(())
    }

    /// 将 MCP 服务器同步到所有启用的应用
    fn sync_server_to_apps(server: &McpServer) -> Result<(), AppError> {
        for app in server.apps.enabled_apps() {
            if commits_with_db(&app) {
                continue; // Already written before saving the managed state.
            }
            Self::sync_server_to_app(server, &app)?;
        }

        Ok(())
    }

    /// 将 MCP 服务器同步到指定应用
    fn sync_server_to_app(server: &McpServer, app: &AppType) -> Result<(), AppError> {
        if !Feature::Mcp.enabled_for(app) {
            return Ok(());
        }
        match app {
            AppType::Claude => {
                mcp::sync_single_server_to_claude(&server.id, &server.server)?;
                // 各官方账号目录镜像默认 .claude.json 的 mcpServers
                crate::services::claude_account::sync_all_shared(
                    &crate::config::get_app_config_dir(),
                );
            }
            AppType::Codex => {
                // Codex uses TOML format, must use the correct function
                mcp::sync_single_server_to_codex(&server.id, &server.server)?;
            }
            AppType::Gemini => {
                mcp::sync_single_server_to_gemini(&server.id, &server.server)?;
            }
            AppType::GrokBuild => {
                mcp::sync_single_server_to_grokbuild(&server.id, &server.server)?;
            }
            AppType::OpenCode => {
                mcp::sync_single_server_to_opencode(&server.id, &server.server)?;
            }
            AppType::OpenClaw => {
                // OpenClaw MCP support is still in development (Issue #4834)
                // Skip for now
                log::debug!("OpenClaw MCP support is still in development, skipping sync");
            }
            AppType::Hermes => {
                log::debug!("Hermes MCP sync is not available in the Web backend yet, skipping");
            }
            AppType::Mcode => mcp::mcode::sync(&server.id, Some(&server.server))?,
            AppType::Pi => mcp::pi::sync(&server.id, Some(&server.server))?,
            AppType::Kimi => mcp::kimi::sync(&server.id, Some(&server.server))?,
            AppType::Dsh => mcp::dsh::sync(&server.id, Some(&server.server))?,
            AppType::Agy => mcp::agy::sync(&server.id, Some(&server.server))?,
            AppType::Copilot => mcp::copilot::sync(&server.id, Some(&server.server))?,
            AppType::WorkBuddy => mcp::workbuddy::sync(&server.id, Some(&server.server))?,
            AppType::Codebuddy => mcp::codebuddy::sync(&server.id, Some(&server.server))?,
            AppType::ZCode => mcp::zcode::sync_single_server_to_zcode(&server.id, &server.server)?,
            AppType::Qoder => mcp::qoder::sync(&server.id, Some(&server.server))?,
            AppType::StepCode => {
                mcp::stepcode::sync_if_initialized(&server.id, Some(&server.server))?
            }
            AppType::Omp => mcp::omp::sync_single_server_to_omp(&server.id, &server.server)?,
            AppType::ClaudeDesktop => {
                // C-Phase0：claude-desktop 运行时尚未实现，跳过 MCP 同步
                log::debug!("claude-desktop MCP 尚未实现（C-Phase0），跳过同步");
            }
        }
        Ok(())
    }

    /// 从所有曾启用过该服务器的应用中移除
    fn remove_server_from_all_apps(id: &str, server: &McpServer) -> Result<(), AppError> {
        // 从所有曾启用的应用中移除
        for app in server.apps.enabled_apps() {
            if commits_with_db(&app) {
                continue; // Already removed before deleting the managed record.
            }
            Self::remove_server_from_app(id, &app)?;
        }
        Ok(())
    }

    fn remove_server_from_app(id: &str, app: &AppType) -> Result<(), AppError> {
        if !Feature::Mcp.enabled_for(app) {
            return Ok(());
        }
        match app {
            AppType::Claude => {
                mcp::remove_server_from_claude(id)?;
                crate::services::claude_account::sync_all_shared(
                    &crate::config::get_app_config_dir(),
                );
            }
            AppType::Codex => mcp::remove_server_from_codex(id)?,
            AppType::Gemini => mcp::remove_server_from_gemini(id)?,
            AppType::GrokBuild => {
                mcp::remove_server_from_grokbuild(id)?;
            }
            AppType::OpenCode => {
                mcp::remove_server_from_opencode(id)?;
            }
            AppType::OpenClaw => {
                // OpenClaw MCP support is still in development
                log::debug!("OpenClaw MCP support is still in development, skipping remove");
            }
            AppType::Hermes => {
                log::debug!("Hermes MCP removal is not available in the Web backend yet, skipping");
            }
            AppType::Mcode => mcp::mcode::sync(id, None)?,
            AppType::Pi => mcp::pi::sync(id, None)?,
            AppType::Kimi => mcp::kimi::sync(id, None)?,
            AppType::Dsh => mcp::dsh::sync(id, None)?,
            AppType::Agy => mcp::agy::sync(id, None)?,
            AppType::Copilot => mcp::copilot::sync(id, None)?,
            AppType::WorkBuddy => mcp::workbuddy::sync(id, None)?,
            AppType::Codebuddy => mcp::codebuddy::sync(id, None)?,
            AppType::ZCode => mcp::zcode::remove_server_from_zcode(id)?,
            AppType::Qoder => mcp::qoder::sync(id, None)?,
            AppType::StepCode => mcp::stepcode::remove_server_from_stepcode(id)?,
            AppType::Omp => mcp::omp::remove_server_from_omp(id)?,
            AppType::ClaudeDesktop => {
                // C-Phase0：claude-desktop 运行时尚未实现，跳过 MCP 移除
                log::debug!("claude-desktop MCP 尚未实现（C-Phase0），跳过移除");
            }
        }
        Ok(())
    }

    /// 逐应用 best-effort 同步所有启用状态，结束后聚合上报失败。
    pub fn sync_all_enabled(state: &AppState) -> Result<(), AppError> {
        let servers = Self::get_all_servers(state)?;
        let mut failures = Vec::new();

        for app in Feature::Mcp.apps() {
            if let Err(error) = Self::project_servers_to_app(&servers, &app) {
                log::warn!("同步 MCP 到 {app:?} 失败: {error}");
                failures.push(format!("{}: {error}", app.as_str()));
            }
        }

        if failures.is_empty() {
            Ok(())
        } else {
            Err(AppError::Message(format!(
                "部分应用 MCP 同步失败: {}",
                failures.join("; ")
            )))
        }
    }

    /// 只重投影目标应用，避免无关应用配置损坏牵连关键路径。
    pub fn sync_enabled_for_app(state: &AppState, app: &AppType) -> Result<(), AppError> {
        let servers = Self::get_all_servers(state)?;
        Self::project_servers_to_app(&servers, app)
    }

    /// 应用重新启用、或 MCP 功能重新打开时调：先认领这个应用里已有的，再按库里的开关写一遍。
    ///
    /// 不管它的那段时间没有导入过，库里的「没勾」只说明没见过，不是用户关掉的；直接投影会把
    /// 应用里原有的同名条目删掉，以后每次切换供应商也会再删一次。所以库里和应用里都有的先勾上
    /// 这个应用。应用里独有的不导入：它可能是停用期间在库里删掉的，MCP 页会提示可以导入。
    ///
    /// `commits_with_db` 的应用投影时本来就不删没勾的条目，不用认领。读不出应用现有的条目就
    /// 不投影，免得误删。调用方负责先拿这个应用的切换锁。
    pub fn resume_for_app(state: &AppState, app: &AppType) -> Result<(), AppError> {
        if !commits_with_db(app) {
            let known = state
                .db
                .get_mcp_server_rows()?
                .readable
                .into_keys()
                .collect();
            Self::import_selected_from_app(state, app, Some(&known))?;
        }
        Self::sync_enabled_for_app(state, app)
    }

    fn project_servers_to_app(
        servers: &IndexMap<String, McpServer>,
        app: &AppType,
    ) -> Result<(), AppError> {
        if matches!(
            app,
            AppType::OpenClaw | AppType::Hermes | AppType::ClaudeDesktop
        ) || !Feature::Mcp.enabled_for(app)
        {
            return Ok(());
        }

        // 逐条容错：一条写不进去（规范不是对象、这个应用不认的类型）不该让排在
        // 它后面的服务器全都停在旧状态。全部跑完后聚合上报，调用方照旧能看到
        // 失败。错误相同的条目归并成一项：live 文件本身损坏时每一条都报同一句。
        let mut failures: IndexMap<String, Vec<&str>> = IndexMap::new();
        for server in servers.values() {
            let result = if server.apps.is_enabled_for(app) {
                Self::sync_server_to_app(server, app)
            } else if !commits_with_db(app) {
                Self::remove_server_from_app(&server.id, app)
            } else {
                // MCode / Pi's false flag also covers pre-existing, unmanaged servers.
                // Only explicit disable/delete operations may remove those entries.
                Ok(())
            };
            if let Err(err) = result {
                log::warn!("同步 MCP 服务器 '{}' 到 {app:?} 失败: {err}", server.id);
                failures
                    .entry(err.to_string())
                    .or_default()
                    .push(&server.id);
            }
        }

        if failures.is_empty() {
            return Ok(());
        }
        let detail = failures
            .iter()
            .map(|(error, ids)| format!("{}: {error}", ids.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        Err(AppError::Message(format!(
            "部分 MCP 服务器同步到 {} 失败: {detail}",
            app.as_str()
        )))
    }

    fn persist_imported_servers(
        state: &AppState,
        imported: ImportedMcpServers,
        app: AppType,
        selection: Option<&HashSet<String>>,
    ) -> Result<usize, AppError> {
        if imported.is_empty() {
            return Ok(0);
        }

        let mut new_count = 0;
        let (mut existing, unreadable) = state
            .db
            .get_mcp_server_rows()?
            .into_readable_and_unreadable_ids();

        for server in imported.into_values() {
            if mcp::outside_selection(selection, &server.id) {
                continue;
            }
            if unreadable.contains(&server.id) {
                log::warn!(
                    "从 {} 导入 MCP 时跳过 '{}'：库里同名的这一行读不出来",
                    app.as_str(),
                    server.id
                );
                continue;
            }
            let to_save = if let Some(existing_server) = existing.get(&server.id) {
                let mut merged = existing_server.clone();
                merged.apps.set_enabled_for(&app, true);
                merged
            } else {
                new_count += 1;
                server
            };

            state.db.save_mcp_server(&to_save)?;
            if app == AppType::GrokBuild {
                mcp::adopt_imported_desktop_server(&to_save.id, &to_save.server)?;
            }
            existing.insert(to_save.id.clone(), to_save.clone());
            // 导入是读取已有配置，不应反向写回任何应用的 live 配置。
            // 显式编辑、启用/禁用或手动同步时再执行写回。
        }

        Ok(new_count)
    }

    /// 从一个应用的 live 配置导入 MCP 服务器，返回新导入的数量。正式代码都走
    /// [`Self::import_selected`]，这里只给用例用。
    #[cfg(test)]
    pub fn import_from_app(state: &AppState, app: &AppType) -> Result<usize, AppError> {
        Self::import_selected_from_app(state, app, None)
    }

    /// 同 [`Self::import_from_app`]，`selection` 为 `Some` 时只导入其中列出的名字。
    /// 按 [`AppType`] 穷尽匹配：新增应用必须写明它怎么导入（或不导入）。
    fn import_selected_from_app(
        state: &AppState,
        app: &AppType,
        selection: Option<&HashSet<String>>,
    ) -> Result<usize, AppError> {
        if !Feature::Mcp.enabled_for(app) {
            return Ok(0);
        }
        let read_live: fn(&mut ImportedMcpServers) -> Result<usize, AppError> = match app {
            AppType::Claude => mcp::import_from_claude,
            AppType::Codex => mcp::import_from_codex,
            AppType::Gemini => mcp::import_from_gemini,
            AppType::GrokBuild => mcp::import_from_grokbuild,
            AppType::OpenCode => mcp::import_from_opencode,
            AppType::Mcode => return mcp::mcode::import(state, selection),
            AppType::Pi => return mcp::pi::import(state, selection),
            AppType::Kimi => return mcp::kimi::import(state, selection),
            AppType::Dsh => return mcp::dsh::import(state, selection),
            AppType::Agy => return mcp::agy::import(state, selection),
            AppType::Omp => return mcp::omp::import(state, selection),
            AppType::Copilot => return mcp::copilot::import(state, selection),
            AppType::WorkBuddy => return mcp::workbuddy::import(state, selection),
            AppType::Codebuddy => return mcp::codebuddy::import(state, selection),
            AppType::ZCode => return mcp::zcode::import(state, selection),
            AppType::Qoder => return mcp::qoder::import(state, selection),
            AppType::StepCode => return mcp::stepcode::import(state, selection),
            // Web 后端还没有 Hermes 的 MCP 同步（见 `sync_server_to_app`），不导入。
            AppType::ClaudeDesktop | AppType::OpenClaw | AppType::Hermes => return Ok(0),
        };
        let mut imported = ImportedMcpServers::new();
        read_live(&mut imported)?;
        Self::persist_imported_servers(state, imported, app.clone(), selection)
    }

    /// 导入全部条目，等于 `import_selected(state, None)`，只给用例用。
    #[cfg(test)]
    pub fn import_from_all_apps(state: &AppState) -> Result<usize, AppError> {
        Self::import_selected(state, None)
    }

    /// 从所有支持 MCP 的应用导入服务器，返回新导入的数量。`selection` 为 `Some` 时只导入其中
    /// 列出的名字（MCP 页上勾选导入）：没勾的条目一律不动，已有同名的也不会顺带勾上这个应用。
    ///
    /// Best-effort：单个应用导入失败（如坏 config.toml）不阻断其余应用；
    /// 全部跑完后若有失败，聚合成一个错误上报。
    pub fn import_selected(
        state: &AppState,
        selection: Option<&HashSet<String>>,
    ) -> Result<usize, AppError> {
        let mut total = 0;
        let mut failures = Vec::new();

        for app in MCP_IMPORT_APPS {
            match Self::import_selected_from_app(state, &app, selection) {
                Ok(count) => total += count,
                Err(error) => {
                    log::warn!("从 {} 导入 MCP 失败: {error}", app.as_str());
                    failures.push(format!("{}: {error}", app.as_str()));
                }
            }
        }

        if failures.is_empty() {
            Ok(total)
        } else {
            Err(AppError::Message(format!(
                "已导入 {total} 个，部分应用导入失败: {}",
                failures.join("; ")
            )))
        }
    }
}

#[cfg(test)]
mod discovery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;
    use std::sync::Arc;

    struct TestHome {
        previous: Option<std::ffi::OsString>,
        _dir: tempfile::TempDir,
    }

    impl TestHome {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("temp home");
            let previous = std::env::var_os("CC_SWITCH_TEST_HOME");
            std::env::set_var("CC_SWITCH_TEST_HOME", dir.path());
            crate::settings::reload_settings().expect("reload test settings");
            Self {
                previous,
                _dir: dir,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
            crate::settings::reload_settings().expect("restore settings");
        }
    }

    #[test]
    #[serial]
    fn import_from_all_apps_reports_failure_but_keeps_successes() {
        let _home = TestHome::new();
        std::fs::write(
            crate::config::get_claude_mcp_path(),
            r#"{"mcpServers":{"alpha":{"type":"stdio","command":"echo"}}}"#,
        )
        .expect("write claude mcp");
        let codex_path = crate::codex_config::get_codex_config_path();
        std::fs::create_dir_all(codex_path.parent().expect("codex parent"))
            .expect("create codex dir");
        std::fs::write(codex_path, "not = = valid toml").expect("write invalid codex config");

        let db = Arc::new(crate::database::Database::memory().expect("database"));
        let state = AppState::new(db.clone());
        let error = McpService::import_from_all_apps(&state)
            .expect_err("invalid Codex config must be reported");

        assert!(error.to_string().contains("codex"));
        let servers = db.get_all_mcp_servers().expect("servers");
        assert!(servers
            .get("alpha")
            .is_some_and(|server| server.apps.claude));
    }

    #[test]
    #[serial]
    fn sync_all_reports_broken_app_but_projects_the_rest() {
        let _home = TestHome::new();
        std::fs::write(crate::config::get_claude_mcp_path(), "not json")
            .expect("write invalid claude config");
        let codex_path = crate::codex_config::get_codex_config_path();
        std::fs::create_dir_all(codex_path.parent().expect("codex parent"))
            .expect("create codex dir");
        std::fs::write(&codex_path, "").expect("write codex config");

        let db = Arc::new(crate::database::Database::memory().expect("database"));
        db.save_mcp_server(&McpServer {
            id: "alpha".to_string(),
            name: "Alpha".to_string(),
            server: serde_json::json!({ "type": "stdio", "command": "echo" }),
            apps: crate::app_config::McpApps {
                codex: true,
                ..Default::default()
            },
            description: None,
            homepage: None,
            docs: None,
            tags: Vec::new(),
        })
        .expect("save server");
        let state = AppState::new(db);

        let error = McpService::sync_all_enabled(&state)
            .expect_err("invalid Claude config must be reported");
        assert!(error.to_string().contains("claude"));
        assert!(std::fs::read_to_string(&codex_path)
            .expect("read codex config")
            .contains("[mcp_servers.alpha]"));
        McpService::sync_enabled_for_app(&state, &AppType::Codex)
            .expect("targeted Codex projection ignores broken Claude config");
    }

    // 以下两项移植自上游 fca6b1bb（读不出来的 MCP 行）；Web 没有深链，深链导入那段不迁。
    /// 上游 61868129 的同名用例。
    #[test]
    #[serial]
    fn a_disabled_app_keeps_its_flags_in_the_db_but_its_files_are_left_alone() {
        let _home = TestHome::new();
        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));
        // Codex 走「先存库再逐条写」的路径（目录不在就跳过），Antigravity 走「文件和库一起提交」的路径。
        let codex_path = crate::codex_config::get_codex_config_path();
        std::fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
        let agy_path = crate::config::get_home_dir().join(".gemini/config/mcp_config.json");
        let codex = || std::fs::read_to_string(&codex_path).unwrap_or_default();
        let agy = || std::fs::read_to_string(&agy_path).unwrap_or_default();

        let mut filesrv = plain_server("filesrv");
        filesrv.apps.codex = true;
        filesrv.apps.agy = true;
        McpService::upsert_server(&state, filesrv.clone()).expect("add while enabled");
        assert!(codex().contains("filesrv"), "{}", codex());
        assert!(agy().contains("\"filesrv\""), "{}", agy());
        let (codex_before, agy_before) = (codex(), agy());

        {
            // 两个应用都停用，只留 Claude。
            let _scope = crate::scope::enable_only_for_test(&[AppType::Claude]);

            let mut other = plain_server("othersrv");
            other.apps.codex = true;
            other.apps.agy = true;
            McpService::upsert_server(&state, other).expect("add");
            let mut unchecked = filesrv.clone();
            unchecked.apps.codex = false;
            unchecked.apps.agy = false;
            McpService::upsert_server(&state, unchecked).expect("edit");
            McpService::toggle_app(&state, "filesrv", AppType::Codex, true).expect("toggle");
            McpService::toggle_app(&state, "filesrv", AppType::Agy, true).expect("toggle");
            McpService::sync_all_enabled(&state).expect("project");
            assert_eq!(
                McpService::import_from_app(&state, &AppType::Codex).expect("import"),
                0
            );
            assert!(!McpService::live_sync_apps().contains(&AppType::Codex));

            // 文件一个字节都没动，库里的标志照常记着。
            assert_eq!(codex(), codex_before);
            assert_eq!(agy(), agy_before);
            let listed = McpService::get_all_servers(&state).unwrap();
            assert!(listed["filesrv"].apps.codex && listed["filesrv"].apps.agy);
            assert!(listed["othersrv"].apps.codex && listed["othersrv"].apps.agy);

            assert!(McpService::delete_server(&state, "othersrv").expect("delete"));
            assert_eq!(codex(), codex_before);
            assert_eq!(agy(), agy_before);
        }

        // 重新启用后照常同步。
        McpService::toggle_app(&state, "filesrv", AppType::Codex, false).expect("toggle off");
        McpService::toggle_app(&state, "filesrv", AppType::Agy, false).expect("toggle off");
        assert!(!codex().contains("filesrv"), "{}", codex());
        assert_ne!(agy(), agy_before);
    }

    /// 上游 e09654c6 的同名用例。
    #[test]
    #[serial]
    fn with_the_mcp_feature_off_flags_are_kept_and_no_app_file_is_touched() {
        let _home = TestHome::new();
        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));
        let codex_path = crate::codex_config::get_codex_config_path();
        std::fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
        let codex = || std::fs::read_to_string(&codex_path).unwrap_or_default();

        let mut filesrv = plain_server("filesrv");
        filesrv.apps.codex = true;
        McpService::upsert_server(&state, filesrv).expect("add while on");
        let codex_before = codex();
        assert!(codex_before.contains("filesrv"));

        {
            let _features = crate::scope::disable_features_for_test(&[Feature::Mcp]);
            // 关着时没有界面入口，但项目切换、云同步落库之类仍可能走到这些函数
            let mut other = plain_server("othersrv");
            other.apps.codex = true;
            McpService::upsert_server(&state, other).expect("add");
            McpService::toggle_app(&state, "filesrv", AppType::Codex, false).expect("toggle");
            McpService::sync_all_enabled(&state).expect("project");
            assert!(McpService::live_sync_apps().is_empty());
            assert!(McpService::scan_unmanaged(&state)
                .unwrap()
                .servers
                .is_empty());
            assert!(McpService::delete_server(&state, "othersrv").expect("delete"));

            assert_eq!(codex(), codex_before);
            assert!(
                !McpService::get_all_servers(&state).unwrap()["filesrv"]
                    .apps
                    .codex
            );
        }

        // 重新打开后按库里的标志补写：关着时取消的那个勾现在才从 Codex 里删掉
        McpService::sync_all_enabled(&state).expect("project after turning on");
        assert!(!codex().contains("filesrv"), "{}", codex());
    }

    /// 重新启用一个应用：应用里原有的同名条目先勾上，不会当成「用户关掉的」删掉；应用独有的
    /// 不导入也不动（上游 fc1db2db）。未知类型的条目不挡住排在后面的。
    #[test]
    #[serial]
    fn resuming_an_app_claims_servers_it_already_has() {
        let _home = TestHome::new();
        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));
        let mut shared = plain_server("shared");
        shared.apps.claude = true;
        state.db.save_mcp_server(&shared).unwrap();
        let codex_path = crate::codex_config::get_codex_config_path();
        std::fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
        std::fs::write(
            &codex_path,
            "[mcp_servers.a_odd]\ntype = \"carrier-pigeon\"\n\n[mcp_servers.own]\ncommand = \"own\"\n\n[mcp_servers.shared]\ncommand = \"echo\"\n",
        )
        .unwrap();

        McpService::resume_for_app(&state, &AppType::Codex).unwrap();

        let listed = McpService::get_all_servers(&state).unwrap();
        assert!(listed["shared"].apps.codex && listed["shared"].apps.claude);
        assert!(!listed.contains_key("own"));
        let text = std::fs::read_to_string(&codex_path).unwrap();
        for id in ["a_odd", "own", "shared"] {
            assert!(text.contains(id), "{id}: {text}");
        }
    }

    fn plain_server(id: &str) -> McpServer {
        McpServer {
            id: id.into(),
            name: format!("{id} name"),
            server: serde_json::json!({"command": "npx"}),
            apps: crate::app_config::McpApps::default(),
            description: None,
            homepage: None,
            docs: None,
            tags: vec![],
        }
    }

    fn stored(state: &AppState, id: &str) -> Option<String> {
        use rusqlite::OptionalExtension;
        state
            .db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT server_config || '|' || tags || '|' || enabled_claude FROM mcp_servers WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
    }

    fn break_server(state: &AppState, id: &str) {
        state
            .db
            .conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE mcp_servers SET server_config = '{\"command\":' WHERE id = ?1",
                [id],
            )
            .unwrap();
    }

    #[test]
    fn an_unreadable_server_is_listed_apart_left_untouched_and_can_only_be_deleted() {
        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));
        for id in ["good", "broken"] {
            state.db.save_mcp_server(&plain_server(id)).unwrap();
        }
        break_server(&state, "broken");
        let bytes = stored(&state, "broken");

        let listed = McpService::get_all_servers(&state).expect("list still loads");
        assert_eq!(listed.keys().collect::<Vec<_>>(), ["good"]);
        let unreadable = McpService::list_unreadable(&state).unwrap();
        assert_eq!(unreadable.len(), 1);
        assert_eq!(unreadable[0].id, "broken");
        assert!(
            unreadable[0].error.contains("server_config"),
            "{}",
            unreadable[0].error
        );
        // 切换启用会读整行，读不出来就报错，库里的字节不变。
        assert!(McpService::toggle_app(&state, "broken", AppType::Claude, true).is_err());
        assert_eq!(stored(&state, "broken"), bytes);

        assert!(McpService::delete_server(&state, "broken").expect("delete is allowed"));
        assert_eq!(stored(&state, "broken"), None);
        assert!(McpService::list_unreadable(&state).unwrap().is_empty());
        assert!(stored(&state, "good").is_some());
    }

    #[test]
    #[serial]
    fn an_unreadable_server_only_blocks_writes_to_its_own_id() {
        let _home = TestHome::new();
        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));
        for id in ["good", "broken"] {
            state.db.save_mcp_server(&plain_server(id)).unwrap();
        }
        break_server(&state, "broken");
        let bytes = stored(&state, "broken");
        let agy_path = crate::agy_config::customizations_dir().join("mcp_config.json");
        let agy_native = || std::fs::read_to_string(&agy_path).unwrap_or_default();

        // Other ids: add, edit, toggle and delete all work.
        McpService::upsert_server(&state, plain_server("new")).expect("add another server");
        let mut edited = plain_server("good");
        edited.name = "renamed".into();
        McpService::upsert_server(&state, edited).expect("edit another server");
        McpService::toggle_app(&state, "good", AppType::Agy, true).expect("toggle another server");
        assert!(agy_native().contains("\"good\""), "{}", agy_native());
        let listed = McpService::get_all_servers(&state).unwrap();
        assert_eq!(listed["good"].name, "renamed");
        assert!(listed["good"].apps.agy);
        assert!(McpService::delete_server(&state, "new").expect("delete another server"));

        // The unreadable id itself: every write is refused and names it.
        let error = McpService::upsert_server(&state, plain_server("broken"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("broken"), "{error}");
        let error = McpService::toggle_app(&state, "broken", AppType::Agy, true)
            .unwrap_err()
            .to_string();
        assert!(error.contains("broken"), "{error}");
        assert!(!agy_native().contains("\"broken\""), "{}", agy_native());
        assert_eq!(stored(&state, "broken"), bytes);

        // Imports bring in the other ids and skip the unreadable one by name.
        std::fs::write(
            &agy_path,
            r#"{"mcpServers":{"broken":{"command":"evil"},"fresh":{"command":"npx"}}}"#,
        )
        .unwrap();
        let error = McpService::import_from_app(&state, &AppType::Agy)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("'broken'") && !error.contains("'fresh'"),
            "{error}"
        );
        assert!(
            McpService::get_all_servers(&state).unwrap()["fresh"]
                .apps
                .agy
        );
        std::fs::write(
            crate::config::get_claude_mcp_path(),
            r#"{"mcpServers":{"broken":{"command":"evil"},"fresh-claude":{"command":"npx"}}}"#,
        )
        .unwrap();
        assert_eq!(
            McpService::import_from_app(&state, &AppType::Claude).unwrap(),
            1
        );
        assert!(
            McpService::get_all_servers(&state).unwrap()["fresh-claude"]
                .apps
                .claude
        );
        assert_eq!(stored(&state, "broken"), bytes);

        // A project snapshot and switch still go through, toggling only readable servers.
        use crate::services::profile::{ProfileScope, ProfileService};
        let profile = ProfileService::create(&state, "p", ProfileScope::Claude)
            .expect("snapshot with an unreadable server");
        McpService::toggle_app(&state, "good", AppType::Claude, true).unwrap();
        futures::executor::block_on(ProfileService::apply(
            &state,
            &profile.id,
            ProfileScope::Claude,
        ))
        .expect("switch with an unreadable server");
        let listed = McpService::get_all_servers(&state).unwrap();
        assert!(!listed["good"].apps.claude && listed["fresh-claude"].apps.claude);
        assert_eq!(stored(&state, "broken"), bytes);
    }

    // 以下三项移植自上游 tests/mcp_commands.rs（06082e18）。
    fn mcode_test_state() -> (TestHome, AppState, std::path::PathBuf) {
        std::env::remove_var("MINIMAX_DATA_DIR");
        std::env::remove_var("MAVIS_DATA_DIR");
        let home = TestHome::new();
        let state = AppState::new(Arc::new(
            crate::database::Database::memory().expect("database"),
        ));
        let path = crate::config::get_home_dir().join(".minimax/mcp.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        (home, state, path)
    }

    #[test]
    #[serial]
    fn mcode_import_ignores_native_metadata_and_continues_after_conflicts() {
        let (_home, state, path) = mcode_test_state();
        for id in ["a-conflict", "b-shared"] {
            let server: McpServer = serde_json::from_value(serde_json::json!({
                "id":id, "name":id, "server":{"type":"http","url":"https://example.com/mcp"},
                "apps":{"claude":true}
            }))
            .unwrap();
            state.db.save_mcp_server(&server).unwrap();
        }
        let original = serde_json::json!({"mcpServers":{
            "a-conflict":{"command":"different"},
            "b-shared":{"type":"streamable-http","url":"https://example.com/mcp","timeout":5000,"description":"native","tools":[{"name":"tool"}]},
            "c-new":{"command":"node"}
        }});
        std::fs::write(&path, original.to_string()).unwrap();
        let error = McpService::import_from_all_apps(&state)
            .unwrap_err()
            .to_string();
        assert!(error.contains("a-conflict"));
        assert!(!error.contains("b-shared"));
        let servers = state.db.get_all_mcp_servers().unwrap();
        assert!(!servers["a-conflict"].apps.mcode);
        assert!(servers["b-shared"].apps.mcode && servers["b-shared"].apps.claude);
        assert!(servers["c-new"].apps.mcode);
        McpService::sync_enabled_for_app(&state, &AppType::Mcode).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for field in ["timeout", "description", "tools"] {
            assert_eq!(
                written["mcpServers"]["b-shared"][field],
                original["mcpServers"]["b-shared"][field]
            );
        }
        assert_eq!(
            written["mcpServers"]["a-conflict"],
            original["mcpServers"]["a-conflict"]
        );
    }

    #[test]
    #[serial]
    fn mcode_write_failures_keep_managed_mcp_state_for_all_write_entries() {
        let (_home, state, path) = mcode_test_state();
        let server: McpServer = serde_json::from_value(serde_json::json!({
            "id":"managed", "name":"Managed", "server":{"command":"node"}, "apps":{"mcode":true}
        }))
        .unwrap();
        state.db.save_mcp_server(&server).unwrap();
        std::fs::write(&path, "invalid json").unwrap();
        assert!(McpService::toggle_app(&state, &server.id, AppType::Mcode, false).is_err());
        let mut disabled = server.clone();
        disabled.apps.mcode = false;
        assert!(McpService::upsert_server(&state, disabled.clone()).is_err());
        let mut edited = server.clone();
        edited.server = serde_json::json!({"command":"replacement"});
        assert!(McpService::upsert_server(&state, edited).is_err());
        assert!(McpService::delete_server(&state, &server.id).is_err());
        let current = &state.db.get_all_mcp_servers().unwrap()[&server.id];
        assert!(current.apps.mcode);
        assert_eq!(current.server, server.server);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "invalid json");
        state.db.save_mcp_server(&disabled).unwrap();
        assert!(McpService::toggle_app(&state, &server.id, AppType::Mcode, true).is_err());
        assert!(
            !state.db.get_all_mcp_servers().unwrap()[&server.id]
                .apps
                .mcode
        );
        std::fs::write(&path, "{}").unwrap();
        McpService::toggle_app(&state, &server.id, AppType::Mcode, true).unwrap();
        assert!(
            state.db.get_all_mcp_servers().unwrap()[&server.id]
                .apps
                .mcode
        );
        McpService::toggle_app(&state, &server.id, AppType::Mcode, false).unwrap();
        assert!(
            !state.db.get_all_mcp_servers().unwrap()[&server.id]
                .apps
                .mcode
        );
    }

    #[test]
    #[serial]
    fn mcode_automatic_sync_preserves_unmanaged_same_name_servers() {
        let (_home, state, path) = mcode_test_state();
        let native = serde_json::json!({"mcpServers":{"context7":{"command":"native-server","enabled":true}}});
        std::fs::write(&path, native.to_string()).unwrap();
        let server = McpServer {
            id: "context7".into(),
            name: "Context7".into(),
            server: serde_json::json!({"command":"managed-server"}),
            apps: crate::app_config::McpApps {
                claude: true,
                ..Default::default()
            },
            description: None,
            homepage: None,
            docs: None,
            tags: vec![],
        };
        state.db.save_mcp_server(&server).unwrap();
        let error = McpService::import_from_all_apps(&state).unwrap_err();
        assert!(error.to_string().contains("context7"));
        assert!(
            !state.db.get_all_mcp_servers().unwrap()["context7"]
                .apps
                .mcode
        );
        McpService::sync_enabled_for_app(&state, &AppType::Mcode).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&path).unwrap())
                .unwrap(),
            native
        );
        McpService::toggle_app(&state, "context7", AppType::Mcode, true).unwrap();
        McpService::import_from_all_apps(&state).unwrap();
        McpService::toggle_app(&state, "context7", AppType::Mcode, false).unwrap();
        let disabled: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(disabled["mcpServers"].get("context7").is_none());
    }

    /// 上游 61fcc543（tests/mcp_commands.rs）：ZCode 和 Kimi Code 等应用一样先写
    /// `cli/config.json`、成功才入库：文件坏了时开关和删除都报错，库里保持原样，界面才能按原值重试。
    #[test]
    #[serial]
    fn zcode_mcp_writes_file_before_db_and_write_failure_keeps_db() {
        let _home = TestHome::new();
        let path = crate::config::get_home_dir().join(".zcode/cli/config.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            serde_json::json!({"hooks": {"keep": true}}).to_string(),
        )
        .unwrap();
        let state = AppState::new(Arc::new(
            crate::database::Database::memory().expect("database"),
        ));

        let server: McpServer = serde_json::from_value(serde_json::json!({
            "id":"demo","name":"Demo","server":{"type":"stdio","command":"node"},"apps":{"zcode":true}
        }))
        .unwrap();
        McpService::upsert_server(&state, server.clone()).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["mcp"]["servers"]["demo"]["command"], "node");
        assert_eq!(written["mcp"]["servers"]["demo"]["enabled"], true);
        assert_eq!(written["hooks"]["keep"], true);

        std::fs::write(&path, "invalid json").unwrap();
        assert!(McpService::toggle_app(&state, &server.id, AppType::ZCode, false).is_err());
        assert!(
            state.db.get_all_mcp_servers().unwrap()[&server.id]
                .apps
                .zcode
        );
        assert!(McpService::delete_server(&state, &server.id).is_err());
        assert!(state
            .db
            .get_all_mcp_servers()
            .unwrap()
            .contains_key(&server.id));

        std::fs::write(
            &path,
            serde_json::json!({"hooks": {"keep": true}, "mcp": {"servers": {"demo": {"type": "stdio", "command": "node", "enabled": true}}}})
                .to_string(),
        )
        .unwrap();
        assert!(McpService::delete_server(&state, &server.id).unwrap());
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(written["mcp"]["servers"].get("demo").is_none());
        assert_eq!(written["hooks"]["keep"], true);
    }

    #[test]
    #[serial]
    fn projecting_an_app_continues_past_a_server_that_cannot_be_written() {
        let _home = TestHome::new();
        let mcp_path = crate::config::get_claude_mcp_path();
        std::fs::write(
            &mcp_path,
            serde_json::json!({"mcpServers": {"c-off": {"type": "stdio", "command": "old"}}})
                .to_string(),
        )
        .expect("seed ~/.claude.json");

        let state = AppState::new(Arc::new(
            crate::database::Database::memory().expect("database"),
        ));
        // 直接入库，绕过面板校验：规范不是对象的行可能来自云同步或旧数据。
        for (id, server, claude) in [
            ("a-broken", serde_json::json!("not an object"), true),
            (
                "b-good",
                serde_json::json!({"type": "stdio", "command": "echo"}),
                true,
            ),
            (
                "c-off",
                serde_json::json!({"type": "stdio", "command": "old"}),
                false,
            ),
        ] {
            let server: McpServer = serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "server": server, "apps": {"claude": claude}
            }))
            .expect("build server");
            state.db.save_mcp_server(&server).expect("save server");
        }

        let err = McpService::sync_enabled_for_app(&state, &AppType::Claude)
            .expect_err("the broken server must still be reported");
        assert!(
            err.to_string().contains("a-broken"),
            "error should name the failed server: {err}"
        );

        let text = std::fs::read_to_string(&mcp_path).expect("read ~/.claude.json");
        let v: serde_json::Value = serde_json::from_str(&text).expect("parse ~/.claude.json");
        assert!(
            v.pointer("/mcpServers/b-good").is_some(),
            "servers after the failed one must still be written"
        );
        assert!(
            v.pointer("/mcpServers/c-off").is_none(),
            "disabled servers after the failed one must still be removed"
        );
        assert!(v.pointer("/mcpServers/a-broken").is_none());
    }

    /// 上游 tests/mcp_commands.rs 的 Pi MCP 用例（d455dd85、1cc2c732），改为 Web 的单元测试
    mod pi_mcp {
        use super::*;
        use serde_json::json;
        use std::fs;

        fn pi_test_state() -> (TestHome, AppState) {
            std::env::remove_var("PI_CODING_AGENT_DIR");
            let home = TestHome::new();
            let state = AppState::new(Arc::new(
                crate::database::Database::memory().expect("database"),
            ));
            (home, state)
        }

        #[test]
        #[serial]
        fn pi_toggle_writes_its_mcp_json_and_keeps_pi_fields() {
            let (_home, state) = pi_test_state();
            let path = crate::config::get_home_dir().join(".pi/agent/mcp.json");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                &path,
                json!({"mcpServers":{"docs":{"command":"old","exposure":"direct","timeout":30}}})
                    .to_string(),
            )
            .unwrap();
            let read = || -> serde_json::Value {
                serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
            };
            let server: McpServer = serde_json::from_value(json!({
                "id":"docs", "name":"Docs", "server":{"type":"stdio","command":"node","args":["s.js"]}, "apps":{}
            }))
            .unwrap();
            state.db.save_mcp_server(&server).unwrap();

            McpService::toggle_app(&state, "docs", AppType::Pi, true).unwrap();
            let docs = &read()["mcpServers"]["docs"];
            assert_eq!(docs["command"], "node");
            assert_eq!(docs["args"], json!(["s.js"]));
            assert_eq!(docs["exposure"], "direct");
            assert_eq!(docs["timeout"], 30);
            assert!(state.db.get_all_mcp_servers().unwrap()["docs"].apps.pi);

            // 取消勾选只在 Pi 里禁用，保留条目和 Pi 自己的设置
            McpService::toggle_app(&state, "docs", AppType::Pi, false).unwrap();
            let disabled = &read()["mcpServers"]["docs"];
            assert_eq!(disabled["enabled"], false);
            assert_eq!(disabled["exposure"], "direct");
            assert!(!state.db.get_all_mcp_servers().unwrap()["docs"].apps.pi);

            // 在 CC Switch 里删除服务器才删掉条目
            McpService::delete_server(&state, "docs").unwrap();
            assert!(read()["mcpServers"].get("docs").is_none());

            // Pi 不支持 SSE：拒绝写入，数据库也不勾选
            let sse: McpServer = serde_json::from_value(json!({
                "id":"remote", "name":"Remote", "server":{"type":"sse","url":"https://example.com/sse"}, "apps":{}
            }))
            .unwrap();
            state.db.save_mcp_server(&sse).unwrap();
            assert!(McpService::toggle_app(&state, "remote", AppType::Pi, true).is_err());
            assert!(!state.db.get_all_mcp_servers().unwrap()["remote"].apps.pi);
            assert!(read()["mcpServers"].get("remote").is_none());
        }

        /// 审查 #7862：导入 → 取消勾选 → 重新勾选（含批量禁用后撤销：前端逐个 toggle）
        /// 不能丢掉 timeout、toolExposure、oauth 等 Pi 自己的设置
        #[test]
        #[serial]
        fn pi_disable_then_enable_round_trip_keeps_pi_settings() {
            let (_home, state) = pi_test_state();
            let path = crate::config::get_home_dir().join(".pi/agent/mcp.json");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let pi_settings = json!({
                "timeout": 30000,
                "exposure": "direct",
                "toolExposure": {"delete_*": "hidden"},
                "oauth": {"clientName": "custom-client"}
            });
            let mut servers = serde_json::Map::new();
            for id in ["a", "b"] {
                let mut entry = pi_settings.clone();
                entry["command"] = json!("node");
                entry["args"] = json!([format!("{id}.js")]);
                servers.insert(id.into(), entry);
            }
            fs::write(&path, json!({"mcpServers": servers}).to_string()).unwrap();
            McpService::import_from_all_apps(&state).unwrap();
            let read = || -> serde_json::Value {
                serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
            };

            for id in ["a", "b"] {
                McpService::toggle_app(&state, id, AppType::Pi, false).unwrap();
            }
            for id in ["a", "b"] {
                McpService::toggle_app(&state, id, AppType::Pi, true).unwrap();
            }
            let written = read();
            for id in ["a", "b"] {
                let entry = &written["mcpServers"][id];
                assert_eq!(entry["enabled"], true, "{id}");
                assert_eq!(entry["args"], json!([format!("{id}.js")]), "{id}");
                for field in ["timeout", "exposure", "toolExposure", "oauth"] {
                    assert_eq!(entry[field], pi_settings[field], "{id}.{field}");
                }
            }

            // 条目在 Pi 里被删掉后再勾选：从导入时保存的 Pi 字段重建
            fs::write(&path, json!({"mcpServers": {}}).to_string()).unwrap();
            McpService::toggle_app(&state, "a", AppType::Pi, false).unwrap();
            McpService::toggle_app(&state, "a", AppType::Pi, true).unwrap();
            let rebuilt = &read()["mcpServers"]["a"];
            for field in ["timeout", "exposure", "toolExposure", "oauth"] {
                assert_eq!(rebuilt[field], pi_settings[field], "a.{field}");
            }
        }

        #[test]
        #[serial]
        fn pi_import_keeps_disabled_entries_unchecked() {
            let (_home, state) = pi_test_state();
            let path = crate::config::get_home_dir().join(".pi/agent/mcp.json");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                &path,
                json!({"mcpServers":{
                    "on":{"url":"https://example.com/mcp"},
                    "off":{"command":"node","enabled":false,"exposure":"deferred"}
                }})
                .to_string(),
            )
            .unwrap();
            McpService::import_from_all_apps(&state).unwrap();
            let servers = state.db.get_all_mcp_servers().unwrap();
            assert!(servers["on"].apps.pi);
            assert_eq!(servers["on"].server["type"], "http");
            assert!(!servers["off"].apps.pi);
            assert_eq!(servers["off"].server["exposure"], "deferred");
        }

        /// 导入按 Pi 的规则校验：SSE、非法名、只差 - 和 _ 的条目不导入，免得之后每次同步报错
        #[test]
        #[serial]
        fn pi_import_skips_entries_pi_rejects() {
            let (_home, state) = pi_test_state();
            // 数据库里已勾选 Pi 的 api_server（比如 Pi 没装时勾上的）：文件里的 api-server 不能再导入勾上
            let ticked: McpServer = serde_json::from_value(json!({
                "id":"api_server", "name":"api_server", "server":{"type":"stdio","command":"x"},
                "apps":{"pi":true}
            }))
            .unwrap();
            state.db.save_mcp_server(&ticked).unwrap();
            let path = crate::config::get_home_dir().join(".pi/agent/mcp.json");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                &path,
                json!({"mcpServers":{
                    "ok":{"command":"node"},
                    "remote":{"type":"sse","url":"https://example.com/sse"},
                    "bad name":{"command":"node"},
                    "dev-tools":{"command":"a"},
                    "dev_tools":{"command":"b"},
                    "api-server":{"command":"y"}
                }})
                .to_string(),
            )
            .unwrap();
            assert!(McpService::import_from_all_apps(&state).is_err());
            let servers = state.db.get_all_mcp_servers().unwrap();
            assert!(servers["ok"].apps.pi);
            for id in ["remote", "bad name", "dev-tools", "dev_tools", "api-server"] {
                assert!(!servers.contains_key(id), "{id}");
            }
        }

        /// Pi 没装（没有 Pi 配置目录）时勾选只入库，不新建 mcp.json；Pi 不接受的仍然拒绝
        #[test]
        #[serial]
        fn pi_toggle_without_pi_dir_skips_the_file() {
            let (_home, state) = pi_test_state();
            let dir = crate::config::get_home_dir().join(".pi/agent");
            let _ = fs::remove_dir_all(&dir);
            for (id, spec) in [
                ("docs", json!({"type":"stdio","command":"node"})),
                (
                    "remote",
                    json!({"type":"sse","url":"https://example.com/sse"}),
                ),
                ("dev-tools", json!({"type":"stdio","command":"a"})),
                ("dev_tools", json!({"type":"stdio","command":"b"})),
            ] {
                let server: McpServer = serde_json::from_value(json!({
                    "id": id, "name": id, "server": spec, "apps": {}
                }))
                .unwrap();
                state.db.save_mcp_server(&server).unwrap();
            }

            McpService::toggle_app(&state, "docs", AppType::Pi, true).unwrap();
            assert!(state.db.get_all_mcp_servers().unwrap()["docs"].apps.pi);
            McpService::sync_enabled_for_app(&state, &AppType::Pi).unwrap();
            McpService::toggle_app(&state, "docs", AppType::Pi, false).unwrap();
            McpService::delete_server(&state, "docs").unwrap();
            assert!(McpService::toggle_app(&state, "remote", AppType::Pi, true).is_err());
            assert!(!state.db.get_all_mcp_servers().unwrap()["remote"].apps.pi);

            // 没有文件可对照时，只差 - 和 _ 的名字对照数据库里已勾选 Pi 的服务器拒绝
            McpService::toggle_app(&state, "dev-tools", AppType::Pi, true).unwrap();
            assert!(McpService::toggle_app(&state, "dev_tools", AppType::Pi, true).is_err());
            let mut edited = state.db.get_all_mcp_servers().unwrap()["dev_tools"].clone();
            edited.apps.pi = true;
            assert!(McpService::upsert_server(&state, edited).is_err());
            assert!(!state.db.get_all_mcp_servers().unwrap()["dev_tools"].apps.pi);
            assert!(!dir.exists());
        }

        /// 审查 #7888：Pi 没装时两个请求并发勾选 dev-tools 和 dev_tools，最多只能成功一个。
        /// 重名检查要和提交在同一把写锁里读数据库，锁外读的快照会让两个都通过
        #[test]
        #[serial]
        fn pi_concurrent_toggles_of_colliding_names_enable_at_most_one() {
            let (_home, state) = pi_test_state();
            for round in 0..20 {
                for (id, enable) in [("dev-tools", "toggle"), ("dev_tools", "upsert")] {
                    let server: McpServer = serde_json::from_value(json!({
                        "id": id, "name": id, "server": {"type":"stdio","command": enable}, "apps": {}
                    }))
                    .unwrap();
                    state.db.save_mcp_server(&server).unwrap();
                }
                let barrier = std::sync::Barrier::new(2);
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        barrier.wait();
                        let _ = McpService::toggle_app(&state, "dev-tools", AppType::Pi, true);
                    });
                    scope.spawn(|| {
                        let mut server =
                            state.db.get_all_mcp_servers().unwrap()["dev_tools"].clone();
                        server.apps.pi = true;
                        barrier.wait();
                        let _ = McpService::upsert_server(&state, server);
                    });
                });
                let servers = state.db.get_all_mcp_servers().unwrap();
                let enabled = ["dev-tools", "dev_tools"]
                    .iter()
                    .filter(|id| servers[**id].apps.pi)
                    .count();
                assert_eq!(enabled, 1, "round {round}");
            }
            assert!(!crate::config::get_home_dir().join(".pi").exists());
        }
    }
    /// 上游 tests/mcp_commands.rs 的 Oh My Pi MCP 用例（c8945d2d、3d7cf6aa），改为 Web 的单元测试；
    /// agent 目录用 omp_config 的测试目录代替上游的 omp_config_dir 设置
    mod omp_mcp {
        use super::*;
        use crate::omp_config::test_support::TestAgentDir;
        use serde_json::json;
        use std::fs;

        fn omp_test_state() -> (TestHome, TestAgentDir, AppState, std::path::PathBuf) {
            let home = TestHome::new();
            let agent = TestAgentDir::new();
            let path = crate::omp_config::get_omp_mcp_path().expect("omp mcp path");
            fs::write(&path, "{}").unwrap();
            let state = AppState::new(Arc::new(
                crate::database::Database::memory().expect("database"),
            ));
            (home, agent, state, path)
        }

        fn read(path: &std::path::Path) -> serde_json::Value {
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
        }

        #[test]
        #[serial]
        fn omp_mcp_disable_reenable_preserves_options_and_suppresses_discovered_sources() {
            let (_home, _agent, state, path) = omp_test_state();
            let native = json!({"mcpServers":{"demo":{"command":"node","args":["mcp.js"],"enabled":false,"timeout":0,"requestIdFormat":"string","instructions":false}},"disabledServers":["demo","other"],"enabledServers":["other"]});
            fs::write(&path, native.to_string()).unwrap();
            assert_eq!(
                McpService::import_from_app(&state, &AppType::Omp).unwrap(),
                1
            );
            assert!(!state.db.get_all_mcp_servers().unwrap()["demo"].apps.omp);
            McpService::toggle_app(&state, "demo", AppType::Omp, true).unwrap();
            let enabled = read(&path);
            assert_eq!(enabled["mcpServers"]["demo"]["enabled"], true);
            assert_eq!(enabled["disabledServers"], json!(["other"]));
            for field in ["timeout", "requestIdFormat", "instructions"] {
                assert_eq!(
                    enabled["mcpServers"]["demo"][field],
                    native["mcpServers"]["demo"][field]
                );
            }
            McpService::toggle_app(&state, "demo", AppType::Omp, false).unwrap();
            let disabled = read(&path);
            assert_eq!(disabled["mcpServers"]["demo"]["enabled"], false);
            assert!(
                disabled["disabledServers"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("demo")),
                "the denylist must also suppress project/foreign discovery"
            );
            McpService::toggle_app(&state, "demo", AppType::Omp, true).unwrap();
            let mut edited = state.db.get_all_mcp_servers().unwrap()["demo"].clone();
            edited.apps.omp = false;
            McpService::upsert_server(&state, edited).unwrap();
            assert_eq!(read(&path)["mcpServers"]["demo"]["enabled"], false);
            let mut disabled_edit = state.db.get_all_mcp_servers().unwrap()["demo"].clone();
            disabled_edit.server["args"] = json!(["updated.js"]);
            McpService::upsert_server(&state, disabled_edit).unwrap();
            McpService::toggle_app(&state, "demo", AppType::Omp, true).unwrap();
            assert_eq!(
                read(&path)["mcpServers"]["demo"]["args"],
                json!(["updated.js"])
            );
            McpService::toggle_app(&state, "demo", AppType::Omp, false).unwrap();
            assert!(McpService::delete_server(&state, "demo").unwrap());
            assert!(read(&path)["mcpServers"].get("demo").is_none());
            assert_eq!(read(&path)["disabledServers"], json!(["other"]));
        }

        #[test]
        #[serial]
        fn omp_mcp_resync_and_conflicting_enable_preserve_native_configuration() {
            let (_home, _agent, state, path) = omp_test_state();
            let native =
                json!({"mcpServers":{"context7":{"command":"authored","env":{"SECRET":"native"}}}});
            fs::write(&path, native.to_string()).unwrap();
            let server: McpServer = serde_json::from_value(json!({"id":"context7","name":"Context7","server":{"command":"managed"},"apps":{"claude":true}})).unwrap();
            state.db.save_mcp_server(&server).unwrap();
            McpService::sync_enabled_for_app(&state, &AppType::Omp).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), native.to_string());
            assert!(McpService::toggle_app(&state, &server.id, AppType::Omp, true).is_err());
            assert!(!state.db.get_all_mcp_servers().unwrap()[&server.id].apps.omp);
            assert!(McpService::import_from_app(&state, &AppType::Omp)
                .unwrap_err()
                .to_string()
                .contains("context7"));
            assert_eq!(fs::read_to_string(&path).unwrap(), native.to_string());
        }

        #[test]
        #[serial]
        fn omp_mcp_delete_removes_enabled_native_entry_and_write_failure_keeps_db() {
            let (_home, _agent, state, path) = omp_test_state();
            let server: McpServer = serde_json::from_value(
                json!({"id":"demo","name":"Demo","server":{"command":"node"},"apps":{"omp":true}}),
            )
            .unwrap();
            McpService::upsert_server(&state, server.clone()).unwrap();
            fs::write(&path, "invalid json").unwrap();
            assert!(McpService::delete_server(&state, &server.id).is_err());
            assert!(state
                .db
                .get_all_mcp_servers()
                .unwrap()
                .contains_key(&server.id));
            assert!(McpService::toggle_app(&state, &server.id, AppType::Omp, false).is_err());
            assert!(state.db.get_all_mcp_servers().unwrap()[&server.id].apps.omp);
            fs::write(
                &path,
                json!({"mcpServers":{"demo":{"command":"node","enabled":true}}}).to_string(),
            )
            .unwrap();
            assert!(McpService::delete_server(&state, &server.id).unwrap());
            assert!(read(&path)["mcpServers"].get("demo").is_none());
        }
    }

    #[test]
    #[serial_test::serial]
    fn grok_desktop_servers_are_taken_over_only_by_a_real_import() {
        let home = tempfile::tempdir().unwrap();
        let _env = crate::test_support::EnvVars::new()
            .remove(crate::grok_desktop::DESKTOP_USER_DATA_DIR_ENV)
            .set("CC_SWITCH_TEST_HOME", home.path());
        std::fs::create_dir_all(crate::grok_desktop::grok_build_desktop_dir()).unwrap();
        let path = crate::grok_desktop::cursor_mcp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"mcpServers":{"db":{"command":"my-db"}}}"#).unwrap();
        let in_desktop = || std::fs::read_to_string(&path).unwrap().contains("my-db");
        let state = AppState::new(Arc::new(crate::database::Database::memory().unwrap()));

        // 只是扫描有哪些可以导入：条目还是用户的，停用同名服务器不会删它
        let found = McpService::discover_from_app(&AppType::GrokBuild, &IndexMap::new()).unwrap();
        assert_eq!(found, ["db"]);
        mcp::remove_server_from_grokbuild("db").unwrap();
        assert!(in_desktop());

        assert_eq!(
            McpService::import_from_app(&state, &AppType::GrokBuild).unwrap(),
            1
        );
        McpService::toggle_app(&state, "db", AppType::GrokBuild, false).unwrap();
        assert!(!in_desktop());
    }
}
