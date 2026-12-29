//! Antigravity CLI 官方登录的剩余额度：问 agy 自己的 `/usage` 命令
//! （`agy -p /usage --output-format json`），这条命令不调模型、不新建会话，启动 agy 要七八秒。
//!
//! 这是唯一的查询方式：CC Switch 不拿 agy 的令牌、也不冒充 agy 的客户端标识去问 Google，
//! 所以只能查 agy 现在登着的那个号（别的号显示切走前最后一次查到的，见 `agy_account`）。

use std::future::Future;
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::{oneshot, watch, OwnedRwLockReadGuard, RwLock, RwLockWriteGuard};

use super::agy_account::{
    acp_login::{
        apply_browser_suppression, parse_authorization_url, probe_cli_login, HelpProbeError,
    },
    keychain, refresh_token_of,
};
use super::subscription::{CredentialStatus, QuotaTier, SubscriptionQuota, AGY_CLI_MISSING};
use crate::error::AppError;

const TOOL: &str = "agy";
const TIMEOUT: Duration = Duration::from_secs(30);
/// 提前拿到有效 `/usage` JSON 后，在后台等待 `agy` 自行退出的宽限时间，超时再清理进程树。
const EARLY_RETURN_GRACE: Duration = Duration::from_secs(5);
/// 改钥匙串前等在跑的 `/usage` 进程树退出的时限。强杀通常只要几十毫秒，到时还没退出就报错。
const PAUSE_TIMEOUT: Duration = Duration::from_secs(10);
/// 查询结束后等进程树回收的时限，过了就先把结果交回去。
const REAP_REPLY_WAIT: Duration = Duration::from_secs(5);
const OUTDATED_CLI_UNIFIED_QUOTA_ERROR: &str =
    "Antigravity CLI is outdated and cannot query Unified Google Session quota. Run agy update and try again.";

pub const TIER_AGY_GEMINI_FIVE_HOUR: &str = "agy_gemini_five_hour";
pub const TIER_AGY_GEMINI_WEEKLY: &str = "agy_gemini_weekly";
pub const TIER_AGY_GEMINI_ARGON_WEEKLY: &str = "agy_gemini_argon_weekly";
pub const TIER_AGY_THIRD_PARTY_FIVE_HOUR: &str = "agy_third_party_five_hour";
pub const TIER_AGY_THIRD_PARTY_WEEKLY: &str = "agy_third_party_weekly";

#[derive(Deserialize)]
struct UsageOutput {
    status: Option<String>,
    command: Option<UsageCommand>,
}

#[derive(Deserialize)]
struct UsageCommand {
    data: Option<UsageData>,
}

#[derive(Deserialize)]
struct UsageData {
    #[serde(default)]
    groups: Vec<UsageGroup>,
}

#[derive(Deserialize)]
struct UsageGroup {
    #[serde(default)]
    buckets: Vec<UsageBucket>,
}

#[derive(Deserialize)]
struct UsageBucket {
    id: Option<String>,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

/// agy 的额度分组：Gemini 一组，Claude 和 GPT 共用一组，每组各有 5 小时和每周两档；
/// Pro 档的 Gemini 组另有 Gemini 4 Argon 单独的每周额度。
/// 不认识的桶（以后新增的组）跳过，免得显示成没有文案的档。
fn tier_name(bucket_id: &str) -> Option<&'static str> {
    match bucket_id {
        "gemini-5h" => Some(TIER_AGY_GEMINI_FIVE_HOUR),
        "gemini-weekly" => Some(TIER_AGY_GEMINI_WEEKLY),
        "gemini-argon-wtu-weekly" => Some(TIER_AGY_GEMINI_ARGON_WEEKLY),
        "3p-5h" => Some(TIER_AGY_THIRD_PARTY_FIVE_HOUR),
        "3p-weekly" => Some(TIER_AGY_THIRD_PARTY_WEEKLY),
        _ => None,
    }
}

fn sort_order(name: &str) -> usize {
    match name {
        TIER_AGY_GEMINI_FIVE_HOUR => 0,
        TIER_AGY_GEMINI_WEEKLY => 1,
        TIER_AGY_GEMINI_ARGON_WEEKLY => 2,
        TIER_AGY_THIRD_PARTY_FIVE_HOUR => 3,
        _ => 4,
    }
}

fn parse_usage(stdout: &[u8]) -> Option<Vec<QuotaTier>> {
    let output: UsageOutput = serde_json::from_slice(stdout).ok()?;
    if output.status.as_deref() != Some("SUCCESS") {
        return None;
    }
    let groups = output.command?.data?.groups;
    collect_tiers(
        groups
            .into_iter()
            .flat_map(|group| group.buckets)
            .map(|bucket| (bucket.id, bucket.remaining_fraction, bucket.reset_time)),
    )
}

/// 一组额度桶（id、剩余比例、重置时间）→ 排好序的档；一档都认不出时返回 `None`。
fn collect_tiers(
    buckets: impl IntoIterator<Item = (Option<String>, Option<f64>, Option<String>)>,
) -> Option<Vec<QuotaTier>> {
    let mut tiers: Vec<QuotaTier> = buckets
        .into_iter()
        .filter_map(|(id, remaining, reset_time)| {
            let name = tier_name(id.as_deref()?)?;
            let remaining = remaining?.clamp(0.0, 1.0);
            Some(QuotaTier {
                name: name.to_string(),
                utilization: (1.0 - remaining) * 100.0,
                resets_at: reset_time,
                pace_window: Default::default(),
            })
        })
        .collect();
    if tiers.is_empty() {
        return None;
    }
    tiers.sort_by_key(|tier| sort_order(&tier.name));
    Some(tiers)
}

#[derive(Debug)]
enum CommandExecError {
    Io(std::io::Error),
    Timeout,
    /// agy 退回了交互式登录（打出 Google 授权链接）：后台查询没法登录，直接中止。
    AuthRequired,
    /// 要改钥匙串（切号、加号、写回登录）或没人等结果了，查询被中止。
    Cancelled,
}

/// 协调后台 `agy /usage` 子进程与钥匙串变更（切号、清空 / 写回登录、登录收尾）：访问令牌过期时
/// `agy /usage` 会续期并把旧号的凭据写回系统钥匙串，和切号并发就会把刚切好的新号盖回旧号。
///
/// - `/usage` 从启动子进程到整棵进程树退出（含 `EARLY_RETURN_GRACE` 宽限期）一直持读锁；
/// - 改钥匙串前先登记 `pending_mutations` 并推高代次，在跑的 `/usage` 看到就杀掉进程树，
///   写锁到手才说明旧进程都已回收；写锁放开前也不会启动新的。
///
/// 加锁顺序：切号一侧先拿 `AgyAccountManager` 的 `store` 再拿写锁；持读锁的任务不拿 `store`。
pub(crate) struct UsageQueryGate {
    execution: Arc<RwLock<()>>,
    pending_mutations: AtomicUsize,
    cancel_tx: watch::Sender<u64>,
    pause_timeout: Duration,
}

struct PendingMutationGuard<'a>(&'a AtomicUsize);

impl Drop for PendingMutationGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 改钥匙串期间持有：此前的 `/usage` 子进程都已退出，新的不会启动。放开后查询照常。
pub(crate) struct UsagePauseGuard<'a> {
    _pending: PendingMutationGuard<'a>,
    _write_guard: RwLockWriteGuard<'a, ()>,
    cancel_tx: &'a watch::Sender<u64>,
}

impl Drop for UsagePauseGuard<'_> {
    fn drop(&mut self) {
        // 再推高一次代次：变更途中开始的查询即使等到放开后才要起 agy，也会因代次过期而退出，
        // 不会拿旧的登录状态去查。
        self.cancel_tx
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }
}

impl UsageQueryGate {
    pub(crate) fn new() -> Self {
        Self::with_pause_timeout(PAUSE_TIMEOUT)
    }

    pub(crate) fn with_pause_timeout(pause_timeout: Duration) -> Self {
        let (cancel_tx, _) = watch::channel(0u64);
        Self {
            execution: Arc::new(RwLock::new(())),
            pending_mutations: AtomicUsize::new(0),
            cancel_tx,
            pause_timeout,
        }
    }

    pub(crate) fn cancel_epoch(&self) -> u64 {
        *self.cancel_tx.borrow()
    }

    /// 杀掉并等所有后台 `/usage` 进程树退出，返回排他守卫。时限内没等到就报错，调用方不能接着
    /// 改钥匙串；这时登记随之撤销，后续查询照常能跑。
    pub(crate) async fn pause_for_keychain_write(&self) -> Result<UsagePauseGuard<'_>, AppError> {
        self.pending_mutations.fetch_add(1, Ordering::SeqCst);
        let pending = PendingMutationGuard(&self.pending_mutations);
        self.cancel_tx
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
        let write_guard = tokio::time::timeout(self.pause_timeout, self.execution.write())
            .await
            .map_err(|_| {
                log::warn!("[AgyQuota] 等待后台 agy /usage 退出超时，不改动钥匙串");
                AppError::localized(
                    "agy.account.quota_query_busy",
                    "后台的 Antigravity 额度查询没能及时停下，这次操作没有完成，请稍后重试",
                    "The background Antigravity quota query did not stop in time, so this action was not completed. Try again shortly.",
                )
            })?;
        Ok(UsagePauseGuard {
            _pending: pending,
            _write_guard: write_guard,
            cancel_tx: &self.cancel_tx,
        })
    }

    pub(crate) async fn begin_usage_execution(
        &self,
        expected_epoch: u64,
    ) -> Option<(OwnedRwLockReadGuard<()>, watch::Receiver<u64>)> {
        if self.pending_mutations.load(Ordering::SeqCst) > 0
            || self.cancel_epoch() != expected_epoch
        {
            return None;
        }
        let read_guard = Arc::clone(&self.execution).read_owned().await;
        let cancel_rx = self.cancel_tx.subscribe();
        // 先订阅再检查：此前开始的变更这里一定看得到，此后开始的变更一定会唤醒 `cancel_rx`。
        if self.pending_mutations.load(Ordering::SeqCst) > 0
            || *cancel_rx.borrow() != expected_epoch
        {
            return None;
        }
        Some((read_guard, cancel_rx))
    }
}

static GLOBAL_USAGE_GATE: LazyLock<Arc<UsageQueryGate>> =
    LazyLock::new(|| Arc::new(UsageQueryGate::new()));

pub(crate) fn global_usage_gate() -> Arc<UsageQueryGate> {
    Arc::clone(&GLOBAL_USAGE_GATE)
}

async fn wait_for_cancel(cancel_rx: &mut watch::Receiver<u64>, expected_epoch: u64) {
    loop {
        if *cancel_rx.borrow_and_update() != expected_epoch {
            return;
        }
        if cancel_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

struct ChildTreeGuard(Option<Box<dyn ChildWrapper>>);

impl ChildTreeGuard {
    async fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        let status = self.0.as_mut().expect("child present").wait().await?;
        // 正常退出后就放开 child wrapper（Windows 上关闭 JobObject）
        drop(self.0.take());
        Ok(status)
    }

    async fn kill_and_wait(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        // 等待期间保留 guard 所有权，future 被取消时 Drop 仍会清理进程组。
        self.0 = None;
    }
}

impl Drop for ChildTreeGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            // Unix 上 ProcessGroupChild 不在 Drop 时发 killpg，必须显式调用 start_kill()
            let _ = child.start_kill();
        }
    }
}

fn wrap_background_command(mut command: tokio::process::Command) -> CommandWrap {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut wrapped = CommandWrap::from(command);
    wrapped.wrap(KillOnDrop);
    // 超时或被取消时清理整棵子进程树，避免 Windows/Unix 上残留子进程
    #[cfg(unix)]
    wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    {
        let mut flags = process_wrap::tokio::CreationFlags(Default::default());
        flags.0 .0 = 0x0800_0000; // CREATE_NO_WINDOW
        wrapped.wrap(flags).wrap(process_wrap::tokio::JobObject);
    }
    wrapped
}

#[derive(Debug)]
enum UsageCommandResult {
    EarlyTiers(Vec<QuotaTier>),
    Completed(Output),
}

async fn read_usage_stdout<A: AsyncRead + Unpin>(
    stdout: Option<A>,
    send: tokio::sync::oneshot::Sender<Vec<QuotaTier>>,
) -> Result<Vec<u8>, CommandExecError> {
    let mut bytes = Vec::new();
    if let Some(stdout) = stdout {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            let count = reader
                .read_until(b'\n', &mut line)
                .await
                .map_err(CommandExecError::Io)?;
            if count == 0 {
                break;
            }
            // agy 1.5.24 会先写完整的额度，再慢慢退出
            if let Some(tiers) = parse_usage(&line) {
                let _ = send.send(tiers);
                tokio::io::copy(&mut reader, &mut tokio::io::sink())
                    .await
                    .map_err(CommandExecError::Io)?;
                break;
            }
            if parse_authorization_url(&String::from_utf8_lossy(&line)).is_some() {
                return Err(CommandExecError::AuthRequired);
            }
            bytes.extend_from_slice(&line);
            line.clear();
        }
    }
    Ok(bytes)
}

async fn read_usage_stderr<A: AsyncRead + Unpin>(
    stderr: Option<A>,
) -> Result<Vec<u8>, CommandExecError> {
    let mut bytes = Vec::new();
    if let Some(stderr) = stderr {
        let mut reader = BufReader::new(stderr);
        loop {
            let start = bytes.len();
            let count = reader
                .read_until(b'\n', &mut bytes)
                .await
                .map_err(CommandExecError::Io)?;
            if count == 0 {
                break;
            }
            if parse_authorization_url(&String::from_utf8_lossy(&bytes[start..])).is_some() {
                return Err(CommandExecError::AuthRequired);
            }
        }
    }
    Ok(bytes)
}

#[cfg(test)]
async fn run_usage_command(
    command: tokio::process::Command,
    timeout: Duration,
) -> Result<UsageCommandResult, CommandExecError> {
    let gate = UsageQueryGate::new();
    let epoch = gate.cancel_epoch();
    run_usage_command_with_gate(command, timeout, &gate, epoch).await
}

/// 在 `gate` 下跑一次 `/usage`。子进程和读锁都交给单独的任务：调用方中途被丢弃（浏览器断开、
/// 请求取消）时，任务照样先杀掉并回收进程树，再放开读锁。
async fn run_usage_command_with_gate(
    command: tokio::process::Command,
    timeout: Duration,
    gate: &UsageQueryGate,
    expected_epoch: u64,
) -> Result<UsageCommandResult, CommandExecError> {
    let Some((exec_guard, cancel_rx)) = gate.begin_usage_execution(expected_epoch).await else {
        return Err(CommandExecError::Cancelled);
    };
    let mut wrapped = wrap_background_command(command);
    let guard = ChildTreeGuard(Some(wrapped.spawn().map_err(CommandExecError::Io)?));
    let (reply, result) = oneshot::channel();
    tokio::spawn(supervise_usage_child(
        guard,
        exec_guard,
        cancel_rx,
        expected_epoch,
        timeout,
        reply,
    ));
    result.await.unwrap_or_else(|_| {
        Err(CommandExecError::Io(std::io::Error::other(
            "usage task ended without a result",
        )))
    })
}

/// 看着一个 `/usage` 子进程直到整棵进程树退出，最后才放开 `exec_guard`。
async fn supervise_usage_child(
    mut guard: ChildTreeGuard,
    exec_guard: OwnedRwLockReadGuard<()>,
    mut cancel_rx: watch::Receiver<u64>,
    expected_epoch: u64,
    timeout: Duration,
    mut reply: oneshot::Sender<Result<UsageCommandResult, CommandExecError>>,
) {
    let child = guard.0.as_mut().expect("child present");
    let stdout = child.stdout().take();
    let stderr = child.stderr().take();
    let (send, mut ready) = oneshot::channel();
    let tree = &mut guard;
    let mut completion = Box::pin(async move {
        let (stdout, stderr) =
            tokio::try_join!(read_usage_stdout(stdout, send), read_usage_stderr(stderr))?;
        let status = tree.wait().await.map_err(CommandExecError::Io)?;
        Ok::<_, CommandExecError>(Output {
            status,
            stdout,
            stderr,
        })
    });

    let outcome = tokio::select! {
        biased;
        _ = wait_for_cancel(&mut cancel_rx, expected_epoch) => Err(CommandExecError::Cancelled),
        _ = reply.closed() => Err(CommandExecError::Cancelled),
        Ok(tiers) = &mut ready => {
            // agy 退出前两根管道都留着；宽限时间内没退出或要改钥匙串了，就清理整棵进程树
            let _ = reply.send(Ok(UsageCommandResult::EarlyTiers(tiers)));
            tokio::select! {
                biased;
                _ = wait_for_cancel(&mut cancel_rx, expected_epoch) => {}
                _ = tokio::time::timeout(EARLY_RETURN_GRACE, &mut completion) => {}
            }
            drop(completion);
            guard.kill_and_wait().await;
            drop(exec_guard);
            return;
        }
        result = tokio::time::timeout(timeout, &mut completion) => match result {
            Ok(result) => result.map(UsageCommandResult::Completed),
            Err(_) => Err(CommandExecError::Timeout),
        },
    };
    drop(completion);
    let outcome = match outcome {
        // 进程可能在给出额度的同一次 poll 里就退出或超时了
        Ok(UsageCommandResult::Completed(_)) | Err(CommandExecError::Timeout) => {
            match ready.try_recv() {
                Ok(tiers) => Ok(UsageCommandResult::EarlyTiers(tiers)),
                Err(_) => outcome,
            }
        }
        outcome => outcome,
    };
    // 已正常退出时 guard 是空的，立刻返回。一直回收不掉时先把结果交回去，免得后面排队的查询
    // 跟着卡住；读锁仍留到进程真正退出。
    let reaped = tokio::time::timeout(REAP_REPLY_WAIT, guard.kill_and_wait())
        .await
        .is_ok();
    if reaped {
        drop(exec_guard);
        let _ = reply.send(outcome);
        return;
    }
    log::warn!("[AgyQuota] agy /usage 进程树迟迟没有退出，继续等它回收");
    let _ = reply.send(outcome);
    guard.kill_and_wait().await;
    drop(exec_guard);
}

/// `config.json` 开着网关（启用的是第三方卡）：agy 走网关，官方登录没在用，`/usage` 只会
/// 返回空的额度组。按「只查正在用的登录」，这时谁的额度都不实时查。
pub(crate) async fn gateway_in_use() -> bool {
    tokio::task::spawn_blocking(crate::agy_config::live_gateway_enabled)
        .await
        .unwrap_or(false)
}

/// 构造后台查询 Antigravity 额度的命令：带全局代理与自动更新禁用，固定中性工作目录，
/// 并拦截 agy 在交互式登录回退时拉起浏览器。
fn build_usage_command(bin: &Path, data_dir: &Path) -> tokio::process::Command {
    let mut command = crate::agy_config::background_command(bin);
    if let Some(dir) = crate::agy_config::override_root_dir() {
        command.arg(format!("--gemini_dir={}", dir.display()));
    }
    command
        .args(["--print", "/usage", "--output-format", "json"])
        // 只问官方登录：GUI 进程里残留的 Key 会让 agy 改走 Key 模式。
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_GEMINI_BASE_URL");
    crate::agy_config::apply_neutral_current_dir(&mut command);
    apply_browser_suppression(&mut command, bin, data_dir);
    command
}

fn uses_file_token_storage(is_set: impl FnMut(&str) -> bool) -> bool {
    [
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "SSH_TTY",
        "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
    ]
    .into_iter()
    .any(is_set)
}

fn keychain_quota_failure(read: Result<Option<String>, AppError>) -> Option<SubscriptionQuota> {
    let raw = match read {
        Ok(raw) => raw,
        Err(_) => {
            return Some(SubscriptionQuota::error(
                TOOL,
                CredentialStatus::Valid,
                "Could not read the Antigravity sign-in. Check keychain access and try again."
                    .to_string(),
            ));
        }
    };
    if let Some(credential) = raw.as_deref().and_then(|raw| keychain::decode(raw).ok()) {
        if refresh_token_of(&credential).is_some() {
            return None;
        }
        let has_access_token = credential
            .pointer("/token/access_token")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|token| !token.is_empty());
        let access_token_current = match credential.pointer("/token/expiry") {
            None | Some(serde_json::Value::Null) => true,
            Some(expiry) => expiry
                .as_str()
                .and_then(|expiry| chrono::DateTime::parse_from_rfc3339(expiry).ok())
                .is_some_and(|expiry| expiry.timestamp() > chrono::Utc::now().timestamp()),
        };
        if has_access_token && access_token_current {
            return None;
        }
    }
    Some(SubscriptionQuota::error(
        TOOL,
        CredentialStatus::Expired,
        "Sign in with Antigravity before checking quota.".to_string(),
    ))
}

fn cli_missing_quota() -> SubscriptionQuota {
    SubscriptionQuota {
        credential_message: Some(AGY_CLI_MISSING.to_string()),
        // 通用用量查询没有 `error` 时会把 `credential_message` 当错误文字显示，别漏出标记
        error: Some("未找到 Antigravity CLI (Antigravity CLI was not found)".to_string()),
        ..SubscriptionQuota::not_found(TOOL)
    }
}

fn active_unified_session_flag() -> Result<bool, AppError> {
    if keychain::has_active_unified_session()? {
        return Ok(true);
    }
    if let Some(dir) = crate::agy_config::override_root_dir() {
        return keychain::has_unified_session_flag_in(&dir);
    }
    Ok(false)
}

/// Unified Google Session 下，旧版 `agy`（早于 1.5.28，没有 `agy login --no-browser`）不认标记
/// 文件，仍去读旧槽位 `gemini:antigravity` 里残留的登录，查到的是另一个号的额度。查询前先确认
/// `agy` 支持，不支持或探测没得出结论时都不查。
async fn ensure_unified_session_cli_support<P, PFut>(
    unified_active: Result<bool, AppError>,
    probe_unified_cli: P,
) -> Result<Option<SubscriptionQuota>, String>
where
    P: FnOnce() -> PFut,
    PFut: Future<Output = Result<bool, HelpProbeError>>,
{
    let failed = |message: &str| {
        Ok(Some(SubscriptionQuota::error(
            TOOL,
            CredentialStatus::Valid,
            message.to_string(),
        )))
    };
    match unified_active {
        Ok(false) => return Ok(None),
        Err(error) => {
            log::warn!("[AgyQuota] 检查 Unified Google Session 标记失败: {error}");
            return failed(
                "Could not read the Antigravity sign-in. Check keychain access and try again.",
            );
        }
        Ok(true) => {}
    }
    match probe_unified_cli().await {
        Ok(true) => Ok(None),
        Ok(false) => {
            log::warn!(
                "[AgyQuota] 当前是 Unified Google Session，但 agy 太旧（没有 agy login --no-browser），跳过额度查询"
            );
            failed(OUTDATED_CLI_UNIFIED_QUOTA_ERROR)
        }
        Err(HelpProbeError::Io(error)) => {
            log::warn!("[AgyQuota] 探测 agy 是否支持 Unified Google Session 失败: {error}");
            failed("Failed to run agy to query quota. Check your agy installation and try again.")
        }
        Err(HelpProbeError::Timeout) => {
            log::warn!("[AgyQuota] 探测 agy 是否支持 Unified Google Session 超时");
            Err("Antigravity quota query timed out".to_string())
        }
    }
}

/// 由 `subscription::get_subscription_quota("agy")` 分发。没装 agy、或网关在用（官方登录没在用）
/// 时按「没有凭据」处理（卡片不显示）；已找到可执行文件但启动失败、超时、没登录或输出看不懂
/// 都写成查询失败，错误里不带 agy 的原始输出。
///
/// 排队拿到查询锁之后再确认一次网关状态；`known_login` 表示调用方已经认出当前账号，
/// 不必再读一次钥匙串做登录预检。
pub(crate) async fn get_agy_subscription_quota_with_login(
    known_login: bool,
) -> Result<SubscriptionQuota, String> {
    // 先记下代次：下面任何一步期间换过登录，`/usage` 就不会启动。
    let gate = global_usage_gate();
    let start_epoch = gate.cancel_epoch();
    if gateway_in_use().await {
        return Ok(SubscriptionQuota::not_found(TOOL));
    }
    let Some(bin) = tokio::task::spawn_blocking(crate::agy_config::agy_bin_for_cc_switch)
        .await
        .map_err(|e| e.to_string())??
    else {
        log::debug!("[AgyQuota] 未找到 agy 可执行文件，跳过额度查询");
        return Ok(cli_missing_quota());
    };
    let adc_auth =
        std::env::var("AGY_ADC_AUTH").is_ok_and(|value| value.eq_ignore_ascii_case("true"));
    // 查额度是后台操作，缺少可用的钥匙串凭据时别让 agy 回退到交互式登录。
    // ADC 和文件凭据模式不依赖这个钥匙串条目。
    if !known_login
        && keychain::supported()
        && !adc_auth
        && !uses_file_token_storage(|name| std::env::var_os(name).is_some())
    {
        let failure =
            tokio::task::spawn_blocking(
                || keychain_quota_failure(keychain::read_active_keychain()),
            )
            .await
            .map_err(|e| e.to_string())?;
        if let Some(quota) = failure {
            return Ok(quota);
        }
    }
    // ADC 模式用的不是这两个槽位里的登录
    let unified_active = if adc_auth {
        Ok(false)
    } else {
        tokio::task::spawn_blocking(active_unified_session_flag)
            .await
            .map_err(|e| e.to_string())?
    };
    // build_usage_command 带上设置里的全局代理并隔离后台子进程环境；进程树的清理
    // 和 Windows 隐藏窗口由 run_usage_command_with_gate 负责。
    query_usage_quota_checked(
        &bin,
        &crate::config::get_app_config_dir(),
        TIMEOUT,
        unified_active,
        &gate,
        start_epoch,
    )
    .await
}

/// 先确认 agy 认得当前的登录槽位，再经 `gate` 查额度。探测只跑 `login --help`、不读钥匙串，
/// 不用进 `gate`；探测期间切了号的话代次已过期，后面的 `/usage` 不会启动。
pub(crate) async fn query_usage_quota_checked(
    bin: &Path,
    data_dir: &Path,
    timeout: Duration,
    unified_active: Result<bool, AppError>,
    gate: &UsageQueryGate,
    expected_epoch: u64,
) -> Result<SubscriptionQuota, String> {
    if let Some(quota) =
        ensure_unified_session_cli_support(unified_active, || probe_cli_login(bin)).await?
    {
        return Ok(quota);
    }
    quota_from_command_with_gate(
        build_usage_command(bin, data_dir),
        timeout,
        gate,
        expected_epoch,
    )
    .await
}

#[cfg(all(test, unix))]
async fn query_usage_quota(
    bin: &Path,
    data_dir: &Path,
    timeout: Duration,
) -> Result<SubscriptionQuota, String> {
    let command = build_usage_command(bin, data_dir);
    quota_from_usage_result(run_usage_command(command, timeout).await)
}

pub(crate) async fn quota_from_command_with_gate(
    command: tokio::process::Command,
    timeout: Duration,
    gate: &UsageQueryGate,
    expected_epoch: u64,
) -> Result<SubscriptionQuota, String> {
    quota_from_usage_result(
        run_usage_command_with_gate(command, timeout, gate, expected_epoch).await,
    )
}

fn quota_from_usage_result(
    result: Result<UsageCommandResult, CommandExecError>,
) -> Result<SubscriptionQuota, String> {
    let tiers = match result {
        Ok(UsageCommandResult::EarlyTiers(tiers)) => tiers,
        Ok(UsageCommandResult::Completed(output)) => {
            let tiers = output
                .status
                .success()
                .then(|| parse_usage(&output.stdout))
                .flatten();
            let Some(tiers) = tiers else {
                log::warn!(
                    "[AgyQuota] agy /usage 未返回有效额度（exit={:?}, stdout={}B, stderr={}B）",
                    output.status.code(),
                    output.stdout.len(),
                    output.stderr.len()
                );
                return Ok(SubscriptionQuota::error(
                    TOOL,
                    CredentialStatus::Valid,
                    "Antigravity did not return quota. Sign in with agy and try again.".to_string(),
                ));
            };
            tiers
        }
        Err(CommandExecError::Io(error)) => {
            log::warn!("[AgyQuota] 启动或执行 agy 失败: {error}");
            return Ok(SubscriptionQuota::error(
                TOOL,
                CredentialStatus::Valid,
                "Failed to run agy to query quota. Check your agy installation and try again."
                    .to_string(),
            ));
        }
        Err(CommandExecError::Timeout) => {
            log::warn!("[AgyQuota] agy /usage 查询超时（{}s）", TIMEOUT.as_secs());
            return Err("Antigravity quota query timed out".to_string());
        }
        Err(CommandExecError::AuthRequired) => {
            log::warn!("[AgyQuota] agy /usage 触发交互式登录回退，已中止后台查询");
            return Ok(SubscriptionQuota::error(
                TOOL,
                CredentialStatus::Expired,
                "Antigravity sign-in required. Sign in again and retry.".to_string(),
            ));
        }
        Err(CommandExecError::Cancelled) => {
            // 登录已变，调用方会改用上次的额度（见 `commands::agy_account`）
            log::debug!("[AgyQuota] agy /usage 因登录变更或请求取消已中止");
            return Ok(SubscriptionQuota::not_found(TOOL));
        }
    };
    Ok(SubscriptionQuota {
        tool: TOOL.to_string(),
        credential_status: CredentialStatus::Valid,
        credential_message: None,
        success: true,
        tiers,
        extra_usage: None,
        reset_credits: None,
        credits_balance: None,
        plan_name: None,
        error: None,
        queried_at: Some(now_millis()),
    })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn ssh_or_explicit_file_storage_skips_keychain_precheck() {
        assert!(!uses_file_token_storage(|_| false));
        for name in [
            "SSH_CONNECTION",
            "SSH_CLIENT",
            "SSH_TTY",
            "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
        ] {
            assert!(uses_file_token_storage(|candidate| candidate == name));
        }
    }

    #[test]
    fn quota_requires_a_usable_local_login() {
        for raw in [
            None,
            Some("not JSON"),
            Some(r#"{"writer_id":"fixture","auth_method":"consumer"}"#),
            Some(r#"{"token":{"refresh_token":""}}"#),
            Some(r#"{"token":{"access_token":"fixture","expiry":"2000-01-01T00:00:00Z"}}"#),
        ] {
            let quota = keychain_quota_failure(Ok(raw.map(str::to_owned))).unwrap();
            assert!(matches!(quota.credential_status, CredentialStatus::Expired));
            assert!(!quota.success);
        }

        for raw in [
            r#"{"token":{"refresh_token":"fixture","expiry":"2000-01-01T00:00:00Z"}}"#,
            r#"{"token":{"access_token":"fixture","expiry":"2099-01-01T00:00:00Z"}}"#,
        ] {
            assert!(keychain_quota_failure(Ok(Some(raw.to_owned()))).is_none());
        }

        let quota = keychain_quota_failure(Err(AppError::Config("PRIVATE".into()))).unwrap();
        assert!(matches!(quota.credential_status, CredentialStatus::Valid));
        assert!(!quota.error.unwrap().contains("PRIVATE"));
    }

    // agy 1.4.3 `/usage --output-format json` 的真实结构（数值改过）
    const SAMPLE: &str = r#"{
      "conversation_id": "", "status": "SUCCESS", "response": "...",
      "usage": {"input_tokens": 0, "output_tokens": 0},
      "command": {"name": "usage", "data": {"description": "...", "groups": [
        {"name": "Gemini Models", "buckets": [
          {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.75, "reset_time": "2026-10-27T15:13:36Z"},
          {"id": "gemini-5h", "window": "5h", "remaining_fraction": 1, "reset_time": "2026-10-21T04:16:37Z"},
          {"id": "gemini-argon-wtu-weekly", "window": "weekly", "remaining_fraction": 0.8, "reset_time": "2026-10-27T18:00:00Z"}
        ]},
        {"name": "Claude and GPT models", "buckets": [
          {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 0.1, "reset_time": "2026-10-27T23:16:37Z"},
          {"id": "3p-5h", "window": "5h", "remaining_fraction": 0, "reset_time": "2026-10-21T04:16:37Z"},
          {"id": "future-bucket", "remaining_fraction": 0.5}
        ]}
      ]}}
    }"#;

    #[test]
    fn keeps_each_group_and_window_as_its_own_tier() {
        let tiers = parse_usage(SAMPLE.as_bytes()).unwrap();
        let names: Vec<_> = tiers.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                TIER_AGY_GEMINI_FIVE_HOUR,
                TIER_AGY_GEMINI_WEEKLY,
                TIER_AGY_GEMINI_ARGON_WEEKLY,
                TIER_AGY_THIRD_PARTY_FIVE_HOUR,
                TIER_AGY_THIRD_PARTY_WEEKLY,
            ]
        );
        let used: Vec<_> = tiers.iter().map(|t| t.utilization.round()).collect();
        assert_eq!(used, [0.0, 25.0, 20.0, 100.0, 90.0]);
        assert_eq!(tiers[1].resets_at.as_deref(), Some("2026-10-27T15:13:36Z"));
        assert_eq!(tiers[2].resets_at.as_deref(), Some("2026-10-27T18:00:00Z"));
    }

    /// 网关在用时不起 agy：直接按「没有凭据」返回，不会把空的额度组报成「没登录」。
    #[tokio::test]
    #[serial_test::serial]
    async fn no_live_query_while_the_gateway_is_in_use() {
        let _home = crate::test_support::TestHome::new();
        let path = crate::agy_config::gateway_config_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"gateway":{"enabled":true,"url":"https://relay.example","apiKey":"k"}}"#,
        )
        .unwrap();
        let quota = get_agy_subscription_quota_with_login(false).await.unwrap();
        assert!(!quota.success);
        assert_eq!(
            serde_json::to_value(&quota).unwrap(),
            serde_json::to_value(SubscriptionQuota::not_found(TOOL)).unwrap()
        );
    }

    #[test]
    fn failed_or_empty_output_is_not_quota() {
        assert!(parse_usage(b"not json").is_none());
        assert!(parse_usage(br#"{"status":"ERROR","command":null}"#).is_none());
        assert!(parse_usage(br#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#).is_none());
        // 缺比例的桶不当成满额
        assert!(parse_usage(
            br#"{"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h"}]}]}}}"#
        )
        .is_none());
    }

    const AUTH_URL: &str = concat!(
        "https://accounts.google.com/o/oauth2/auth?access_type=offline&client_id=test",
        "&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback",
        "&response_type=code&state=test-state",
    );

    /// 登录过期时 agy 打出授权链接后一直等授权码：看到链接就停，不等到超时。
    #[tokio::test]
    async fn auth_url_on_either_pipe_stops_the_query_at_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("prompt.txt"),
            format!("Authentication required.\r\n  {AUTH_URL}\r\nWaiting...\r\n"),
        )
        .unwrap();
        for redirect in ["", " 1>&2"] {
            #[cfg(windows)]
            let command = {
                let mut cmd = tokio::process::Command::new("cmd");
                cmd.args([
                    "/C",
                    &format!("type prompt.txt{redirect} & ping -n 20 127.0.0.1 >nul"),
                ]);
                cmd
            };
            #[cfg(not(windows))]
            let command = {
                let mut cmd = tokio::process::Command::new("sh");
                cmd.args(["-c", &format!("cat prompt.txt{redirect}; sleep 20")]);
                cmd
            };
            let mut command = command;
            command.current_dir(dir.path());
            let started = std::time::Instant::now();
            let quota =
                quota_from_usage_result(run_usage_command(command, Duration::from_secs(15)).await)
                    .unwrap();
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(!quota.success);
            assert!(matches!(quota.credential_status, CredentialStatus::Expired));
            assert_eq!(
                quota.error.as_deref(),
                Some("Antigravity sign-in required. Sign in again and retry.")
            );
        }
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::PermissionsExt;
        use std::path::PathBuf;
        use std::time::Instant;

        fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            path
        }

        #[tokio::test]
        #[serial_test::serial]
        async fn suppresses_browser_and_fails_fast_on_stderr_auth_prompt() {
            let dir = tempfile::tempdir().unwrap();
            let opener = crate::services::agy_account::acp_login::BROWSER_OPENER_BIN;
            let marker = dir.path().join("browser-opened");
            write_script(
                dir.path(),
                opener,
                r#"printf 'opened\n' > "$CC_SWITCH_TEST_AGY_BROWSER_MARKER""#,
            );
            let mut path_entries = vec![dir.path().to_path_buf()];
            if let Some(path) = std::env::var_os("PATH") {
                path_entries.extend(std::env::split_paths(&path));
            }
            let _env = crate::test_support::EnvVars::new()
                .set("PATH", std::env::join_paths(path_entries).unwrap())
                .set("CC_SWITCH_TEST_AGY_BROWSER_MARKER", &marker);

            let bin = write_script(
                dir.path(),
                "agy",
                &format!(
                    r#"
{opener} '{AUTH_URL}' >&2
/bin/sleep 60 &
printf '%s\n' 'Authentication required. Please visit the URL to log in:' \
  '  {AUTH_URL}' '' 'Waiting for authentication (timeout 60s)...' \
  'Or, paste the authorization code here and press Enter:' >&2
wait
"#
                ),
            );
            let data_dir = dir.path().join("app-data");
            let start = Instant::now();
            let quota = query_usage_quota(&bin, &data_dir, Duration::from_secs(30))
                .await
                .unwrap();

            assert!(!marker.exists());
            assert!(start.elapsed() < Duration::from_secs(5));
            assert!(!quota.success);
            assert!(matches!(quota.credential_status, CredentialStatus::Expired));
            assert_eq!(
                quota.error.as_deref(),
                Some("Antigravity sign-in required. Sign in again and retry.")
            );
        }

        #[tokio::test]
        #[serial_test::serial]
        async fn detects_stdout_auth_url_after_non_utf8_crlf_output() {
            let dir = tempfile::tempdir().unwrap();
            let bin = write_script(
                dir.path(),
                "agy",
                &format!(r"printf '\377\r\n  %s\r\n' '{AUTH_URL}'"),
            );
            let quota = query_usage_quota(&bin, dir.path(), Duration::from_secs(5))
                .await
                .unwrap();

            assert!(!quota.success);
            assert!(matches!(quota.credential_status, CredentialStatus::Expired));
        }

        #[tokio::test]
        #[serial_test::serial]
        async fn parses_successful_usage_output() {
            let dir = tempfile::tempdir().unwrap();
            let bin = write_script(
                dir.path(),
                "agy",
                &format!("/bin/cat <<'USAGE_JSON'\n{SAMPLE}\nUSAGE_JSON"),
            );
            let quota = query_usage_quota(&bin, dir.path(), Duration::from_secs(5))
                .await
                .unwrap();

            assert!(quota.success);
            assert!(matches!(quota.credential_status, CredentialStatus::Valid));
            assert_eq!(quota.tiers.len(), 5);
            assert_eq!(quota.tiers[0].name, TIER_AGY_GEMINI_FIVE_HOUR);
        }

        #[tokio::test]
        #[serial_test::serial]
        async fn preserves_error_for_nonzero_exit_without_auth_url() {
            let dir = tempfile::tempdir().unwrap();
            let bin = write_script(
                dir.path(),
                "agy",
                "printf '%s' 'quota unavailable' >&2\nexit 1",
            );
            let quota = query_usage_quota(&bin, dir.path(), Duration::from_secs(5))
                .await
                .unwrap();

            assert!(!quota.success);
            assert!(matches!(quota.credential_status, CredentialStatus::Valid));
        }
    }

    #[tokio::test]
    async fn run_usage_command_captures_stdout_at_eof() {
        #[cfg(windows)]
        let ok_cmd = {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.args(["/C", "echo agy-ok"]);
            cmd
        };
        #[cfg(not(windows))]
        let ok_cmd = {
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args(["-c", "printf 'agy-ok\\n'"]);
            cmd
        };
        let UsageCommandResult::Completed(output) =
            run_usage_command(ok_cmd, Duration::from_secs(5))
                .await
                .unwrap()
        else {
            panic!("non-quota output should reach EOF");
        };
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "agy-ok");
    }

    #[test]
    fn usage_command_disables_auto_update_and_isolates_windows_exe() {
        use std::ffi::OsStr;

        let dir = tempfile::tempdir().unwrap();
        let exe_cmd = build_usage_command(Path::new(r"C:\agy\agy.exe"), dir.path());
        let std_exe = exe_cmd.as_std();
        let envs: Vec<(&OsStr, Option<&OsStr>)> = std_exe.get_envs().collect();
        assert!(envs.contains(&(
            OsStr::new("AGY_CLI_DISABLE_AUTO_UPDATE"),
            Some(OsStr::new("true"))
        )));
        assert!(envs.contains(&(OsStr::new("GEMINI_API_KEY"), None)));
        assert!(envs.contains(&(OsStr::new("GOOGLE_GEMINI_BASE_URL"), None)));
        assert!(std_exe.get_current_dir().is_some());

        #[cfg(windows)]
        {
            assert!(envs.contains(&(
                OsStr::new("NoDefaultCurrentDirectoryInExePath"),
                Some(OsStr::new("1"))
            )));
            assert!(envs.contains(&(OsStr::new("PATH"), Some(OsStr::new("")))));

            let cmd_wrapper = build_usage_command(Path::new(r"C:\agy\agy.cmd"), dir.path());
            let cmd_envs: Vec<(&OsStr, Option<&OsStr>)> = cmd_wrapper.as_std().get_envs().collect();
            assert!(cmd_envs.contains(&(
                OsStr::new("NoDefaultCurrentDirectoryInExePath"),
                Some(OsStr::new("1"))
            )));
            assert!(!cmd_envs
                .iter()
                .any(|(k, _)| k.to_str().is_some_and(|s| s.eq_ignore_ascii_case("PATH"))));
        }
    }

    #[cfg(windows)]
    #[test]
    fn wrap_background_command_preserves_create_no_window_with_job_object() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = build_usage_command(Path::new(r"C:\agy\agy.exe"), dir.path());
        let wrapped = wrap_background_command(cmd);
        let flags = wrapped
            .get_wrap::<process_wrap::tokio::CreationFlags>()
            .expect("CreationFlags wrapper must be present");
        assert_eq!(flags.0 .0, 0x0800_0000);
        assert!(wrapped.has_wrap::<process_wrap::tokio::JobObject>());
    }

    /// 前端按这两个值提示去装 CLI（`AGY_CLI_MISSING`），改了要同步。
    #[test]
    fn cli_missing_quota_is_not_found_with_marker() {
        let json = serde_json::to_value(cli_missing_quota()).unwrap();
        assert_eq!(json["credentialStatus"], "not_found");
        assert_eq!(json["credentialMessage"], "agy_cli_missing");
        assert_eq!(json["success"], false);
        assert!(json["error"].as_str().is_some_and(|e| !e.is_empty()));
    }

    #[test]
    fn io_exec_error_maps_to_valid_credential_error_instead_of_not_found() {
        let quota = quota_from_usage_result(Err(CommandExecError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "spawn failed",
        ))))
        .unwrap();
        assert!(!quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Valid));
        assert_eq!(
            quota.error.as_deref(),
            Some("Failed to run agy to query quota. Check your agy installation and try again.")
        );
    }

    #[tokio::test]
    async fn run_usage_command_returns_early_on_valid_json_without_waiting_for_exit() {
        let dir = tempfile::tempdir().unwrap();
        let sample_path = dir.path().join("usage.json");
        let compact = SAMPLE.split_whitespace().collect::<Vec<_>>().join(" ");
        std::fs::write(&sample_path, format!("{compact}\n")).unwrap();

        #[cfg(windows)]
        let slow_exit_cmd = {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.current_dir(dir.path())
                .args(["/C", "type usage.json & ping -n 6 127.0.0.1 >nul"]);
            cmd
        };
        #[cfg(not(windows))]
        let slow_exit_cmd = {
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args([
                "-c",
                "cat \"$1\"; sleep 5",
                "_",
                &sample_path.to_string_lossy(),
            ]);
            cmd
        };

        let started = std::time::Instant::now();
        let quota = quota_from_usage_result(
            run_usage_command(slow_exit_cmd, Duration::from_secs(10)).await,
        )
        .unwrap();
        assert!(quota.success);
        assert_eq!(quota.tiers.len(), 5);
        assert_eq!(quota.tiers[0].name, TIER_AGY_GEMINI_FIVE_HOUR);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "expected early return before child exit, elapsed={:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn run_usage_command_preserves_error_and_timeout_semantics() {
        #[cfg(windows)]
        let bad_cmd = {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.args(["/C", "echo not-json && exit /b 1"]);
            cmd
        };
        #[cfg(not(windows))]
        let bad_cmd = {
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args(["-c", "printf 'not-json\\n'; exit 1"]);
            cmd
        };
        let quota =
            quota_from_usage_result(run_usage_command(bad_cmd, Duration::from_secs(5)).await)
                .unwrap();
        assert!(!quota.success);
        assert!(matches!(quota.credential_status, CredentialStatus::Valid));

        #[cfg(windows)]
        let timeout_cmd = {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.args(["/C", "ping -n 10 127.0.0.1 >nul"]);
            cmd
        };
        #[cfg(not(windows))]
        let timeout_cmd = {
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args(["-c", "sleep 10"]);
            cmd
        };
        let err = run_usage_command(timeout_cmd, Duration::from_millis(150))
            .await
            .unwrap_err();
        assert!(matches!(err, CommandExecError::Timeout));
    }

    #[tokio::test]
    async fn run_usage_command_accepts_valid_success_line_even_if_child_exits_nonzero() {
        let dir = tempfile::tempdir().unwrap();
        let sample_path = dir.path().join("usage.json");
        let compact = SAMPLE.split_whitespace().collect::<Vec<_>>().join(" ");
        std::fs::write(&sample_path, format!("{compact}\n")).unwrap();

        #[cfg(windows)]
        let nonzero_cmd = {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.current_dir(dir.path())
                .args(["/C", "type usage.json & exit /b 1"]);
            cmd
        };
        #[cfg(not(windows))]
        let nonzero_cmd = {
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args([
                "-c",
                "cat \"$1\"; exit 1",
                "_",
                &sample_path.to_string_lossy(),
            ]);
            cmd
        };

        let quota =
            quota_from_usage_result(run_usage_command(nonzero_cmd, Duration::from_secs(5)).await)
                .unwrap();
        assert!(quota.success);
        assert_eq!(quota.tiers.len(), 5);
        assert_eq!(quota.tiers[0].name, TIER_AGY_GEMINI_FIVE_HOUR);
    }

    async fn wait_for_file(path: &Path) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !path.exists() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for marker file {}",
                path.display()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn write_compact_sample(path: &Path) {
        let compact = SAMPLE.split_whitespace().collect::<Vec<_>>().join(" ");
        std::fs::write(path, format!("{compact}\n")).unwrap();
    }

    /// 在 `dir` 里先（可选）输出一份额度，写下 `started`，五秒后写 `clobbered`：假装 agy 续期后把旧
    /// 凭据写回来。
    fn slow_clobber_command(dir: &Path, print_usage: bool) -> tokio::process::Command {
        write_compact_sample(&dir.join("usage.json"));
        #[cfg(windows)]
        let mut cmd = {
            let print = if print_usage {
                "type usage.json & "
            } else {
                ""
            };
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.args([
                "/C",
                &format!("{print}echo started>started & ping -n 6 127.0.0.1 >nul & echo clobbered>clobbered"),
            ]);
            cmd
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let print = if print_usage { "cat usage.json; " } else { "" };
            let mut cmd = tokio::process::Command::new("sh");
            cmd.args([
                "-c",
                &format!("{print}echo started > started; sleep 5; echo clobbered > clobbered"),
            ]);
            cmd
        };
        cmd.current_dir(dir);
        cmd
    }

    #[tokio::test]
    async fn pause_for_keychain_write_kills_inflight_usage_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let clobbered = dir.path().join("clobbered");
        let gate = Arc::new(UsageQueryGate::new());
        let epoch = gate.cancel_epoch();
        let cmd = slow_clobber_command(dir.path(), false);
        let usage_task = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move { run_usage_command_with_gate(cmd, Duration::from_secs(10), &gate, epoch).await }
        });
        wait_for_file(&dir.path().join("started")).await;

        let pause_started = std::time::Instant::now();
        let pause = gate.pause_for_keychain_write().await.unwrap();
        assert!(
            pause_started.elapsed() < Duration::from_secs(2),
            "elapsed={:?}",
            pause_started.elapsed()
        );
        assert!(!clobbered.exists());
        drop(pause);

        let err = usage_task.await.unwrap().unwrap_err();
        assert!(matches!(err, CommandExecError::Cancelled));
        let quota = quota_from_usage_result(Err(err)).unwrap();
        assert!(matches!(
            quota.credential_status,
            CredentialStatus::NotFound
        ));
        assert!(!quota.success && quota.error.is_none());
    }

    #[tokio::test]
    async fn pause_for_keychain_write_kills_early_return_grace_process_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let gate = UsageQueryGate::new();
        let result = run_usage_command_with_gate(
            slow_clobber_command(dir.path(), true),
            Duration::from_secs(10),
            &gate,
            gate.cancel_epoch(),
        )
        .await
        .unwrap();
        assert!(matches!(result, UsageCommandResult::EarlyTiers(_)));

        let pause_started = std::time::Instant::now();
        let _pause = gate.pause_for_keychain_write().await.unwrap();
        assert!(
            pause_started.elapsed() < Duration::from_secs(2),
            "elapsed={:?}",
            pause_started.elapsed()
        );
        assert!(!dir.path().join("clobbered").exists());
    }

    /// 请求中途被丢弃（浏览器断开）：进程照样被杀掉，回收完才放开，后面的查询不受影响。
    #[tokio::test]
    async fn dropping_the_caller_reaps_the_process_before_the_gate_opens() {
        let dir = tempfile::tempdir().unwrap();
        let gate = Arc::new(UsageQueryGate::new());
        let epoch = gate.cancel_epoch();
        let cmd = slow_clobber_command(dir.path(), false);
        let caller = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move { run_usage_command_with_gate(cmd, Duration::from_secs(10), &gate, epoch).await }
        });
        wait_for_file(&dir.path().join("started")).await;
        caller.abort();
        assert!(caller.await.unwrap_err().is_cancelled());

        // 没有推高代次：写锁只能等任务自己回收完
        let idle = tokio::time::timeout(Duration::from_secs(2), gate.execution.write())
            .await
            .expect("the abandoned query must stop on its own");
        assert!(!dir.path().join("clobbered").exists());
        drop(idle);
        assert!(gate.begin_usage_execution(epoch).await.is_some());
    }

    /// 等不到退出：到时限就报错，不当成已退出；之后的查询照常能跑。
    #[tokio::test]
    async fn pause_times_out_with_an_error_and_lets_later_queries_run() {
        let gate = UsageQueryGate::with_pause_timeout(Duration::from_millis(50));
        let stuck = gate
            .begin_usage_execution(gate.cancel_epoch())
            .await
            .unwrap();
        let error = gate.pause_for_keychain_write().await.err().unwrap();
        assert!(matches!(
            error,
            AppError::Localized { key, .. } if key == "agy.account.quota_query_busy"
        ));
        assert_eq!(gate.pending_mutations.load(Ordering::SeqCst), 0);
        assert!(gate
            .begin_usage_execution(gate.cancel_epoch())
            .await
            .is_some());
        drop(stuck);
        assert!(gate.pause_for_keychain_write().await.is_ok());
    }

    #[tokio::test]
    async fn usage_query_does_not_spawn_while_pause_held_or_epoch_stale() {
        let dir = tempfile::tempdir().unwrap();
        let started = dir.path().join("started");
        let gate = UsageQueryGate::new();
        let run = |epoch| {
            run_usage_command_with_gate(
                slow_clobber_command(dir.path(), true),
                Duration::from_secs(5),
                &gate,
                epoch,
            )
        };
        let before = gate.cancel_epoch();
        let pause = gate.pause_for_keychain_write().await.unwrap();
        let during = gate.cancel_epoch();
        for epoch in [before, during] {
            assert!(matches!(
                run(epoch).await.unwrap_err(),
                CommandExecError::Cancelled
            ));
        }
        drop(pause);
        // 放开之后，变更前和变更途中记下的代次仍然过期
        for epoch in [before, during] {
            assert!(matches!(
                run(epoch).await.unwrap_err(),
                CommandExecError::Cancelled
            ));
        }
        assert!(!started.exists());

        let quota = quota_from_usage_result(run(gate.cancel_epoch()).await).unwrap();
        assert!(quota.success);
        // 收掉还在宽限期里的进程
        let _pause = gate.pause_for_keychain_write().await.unwrap();
    }

    #[tokio::test]
    async fn unified_cli_guard_handles_legacy_flag_error_and_probe_failures() {
        let probed = std::sync::atomic::AtomicBool::new(false);
        let legacy = ensure_unified_session_cli_support(Ok(false), || {
            probed.store(true, Ordering::SeqCst);
            async { Ok(false) }
        })
        .await
        .unwrap();
        assert!(legacy.is_none());

        let flag_error = ensure_unified_session_cli_support(
            Err(AppError::Config("PRIVATE-FLAG-PATH".into())),
            || {
                probed.store(true, Ordering::SeqCst);
                async { Ok(true) }
            },
        )
        .await
        .unwrap()
        .expect("flag check error should block quota query");
        assert!(!flag_error.success);
        assert!(!flag_error.error.unwrap().contains("PRIVATE-FLAG-PATH"));
        assert!(!probed.load(Ordering::SeqCst));

        let outdated = ensure_unified_session_cli_support(Ok(true), || async { Ok(false) })
            .await
            .unwrap()
            .expect("outdated agy must be rejected under unified session");
        assert!(!outdated.success);
        assert!(matches!(
            outdated.credential_status,
            CredentialStatus::Valid
        ));
        assert_eq!(
            outdated.error.as_deref(),
            Some(OUTDATED_CLI_UNIFIED_QUOTA_ERROR)
        );

        let io_error = ensure_unified_session_cli_support(Ok(true), || async {
            Err(HelpProbeError::Io(std::io::Error::other("denied")))
        })
        .await
        .unwrap()
        .expect("a failed probe must block the query");
        assert_eq!(
            io_error.error.as_deref(),
            Some("Failed to run agy to query quota. Check your agy installation and try again.")
        );

        let timeout =
            ensure_unified_session_cli_support(Ok(true), || async { Err(HelpProbeError::Timeout) })
                .await
                .unwrap_err();
        assert_eq!(timeout, "Antigravity quota query timed out");

        assert!(
            ensure_unified_session_cli_support(Ok(true), || async { Ok(true) })
                .await
                .unwrap()
                .is_none()
        );
    }

    #[test]
    #[serial_test::serial]
    fn active_unified_session_flag_detects_default_home_and_override_dir() {
        struct SettingsRestore(crate::settings::AppSettings);
        impl Drop for SettingsRestore {
            fn drop(&mut self) {
                let _ = crate::settings::update_settings(self.0.clone());
            }
        }

        let _home = crate::test_support::TestHome::new();
        let previous = crate::settings::get_settings();
        let _restore = SettingsRestore(previous.clone());
        assert!(!active_unified_session_flag().unwrap());

        let home_flag = crate::config::get_home_dir()
            .join(".gemini")
            .join(keychain::UNIFIED_SESSION_FLAG_FILENAME);
        std::fs::create_dir_all(home_flag.parent().unwrap()).unwrap();
        std::fs::write(&home_flag, b"").unwrap();
        assert!(active_unified_session_flag().unwrap());
        std::fs::remove_file(&home_flag).unwrap();

        let override_dir = crate::config::get_home_dir().join("custom-agy-root");
        std::fs::create_dir_all(&override_dir).unwrap();
        let mut next = previous;
        next.agy_config_dir = Some(
            override_dir
                .join("antigravity-cli")
                .to_string_lossy()
                .into_owned(),
        );
        crate::settings::update_settings(next).unwrap();
        assert!(!active_unified_session_flag().unwrap());
        std::fs::write(
            override_dir.join(keychain::UNIFIED_SESSION_FLAG_FILENAME),
            b"",
        )
        .unwrap();
        assert!(active_unified_session_flag().unwrap());
    }

    /// 假的 agy：`login --help` 写 `<name>-probe`，查额度写 `<name>-usage` 并输出 `sample`。
    pub(crate) fn write_mock_agy(
        dir: &Path,
        name: &str,
        supports_unified_login: bool,
        sample: &Path,
    ) -> std::path::PathBuf {
        let probe = dir.join(format!("{name}-probe"));
        let usage = dir.join(format!("{name}-usage"));
        let help = if supports_unified_login {
            "  --no-browser  Print URL"
        } else {
            "Usage of agy: legacy help without login subcommand"
        };
        #[cfg(windows)]
        {
            let path = dir.join(format!("{name}.cmd"));
            let body = format!(
                "@echo off\r\nif \"%~1\"==\"login\" (\r\n  echo probe>>\"{}\"\r\n  echo {help}\r\n  exit /b 0\r\n)\r\necho usage>>\"{}\"\r\ntype \"{}\"\r\nexit /b 0\r\n",
                probe.display(),
                usage.display(),
                sample.display(),
            );
            std::fs::write(&path, body).unwrap();
            path
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join(name);
            let body = format!(
                "#!/bin/sh\nif [ \"$1\" = \"login\" ]; then\n  echo probe >> '{}'\n  echo '{help}'\n  exit 0\nfi\necho usage >> '{}'\n/bin/cat '{}'\n",
                probe.display(),
                usage.display(),
                sample.display(),
            );
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            path
        }
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn unified_session_blocks_outdated_agy_and_recovers_after_cli_upgrade() {
        let _home = crate::test_support::TestHome::new();
        let dir = tempfile::tempdir().unwrap();
        let sample = dir.path().join("usage.json");
        write_compact_sample(&sample);
        let gate = UsageQueryGate::new();
        let query = |bin: std::path::PathBuf, unified: bool| {
            let gate = &gate;
            let data_dir = dir.path();
            async move {
                query_usage_quota_checked(
                    &bin,
                    data_dir,
                    Duration::from_secs(10),
                    Ok(unified),
                    gate,
                    gate.cancel_epoch(),
                )
                .await
                .unwrap()
            }
        };

        // 旧版 agy 在 Unified 会话下不得查额度
        let bin = write_mock_agy(dir.path(), "agy-upgrade", false, &sample);
        let blocked = query(bin.clone(), true).await;
        assert_eq!(
            blocked.error.as_deref(),
            Some(OUTDATED_CLI_UNIFIED_QUOTA_ERROR)
        );
        assert!(dir.path().join("agy-upgrade-probe").exists());
        assert!(!dir.path().join("agy-upgrade-usage").exists());

        // 旧槽位下照常查，也不多跑一次探测
        let legacy = write_mock_agy(dir.path(), "agy-legacy", false, &sample);
        assert!(query(legacy, false).await.success);
        assert!(!dir.path().join("agy-legacy-probe").exists());

        // 原地升级后不用重启就恢复
        assert_eq!(
            write_mock_agy(dir.path(), "agy-upgrade", true, &sample),
            bin
        );
        let recovered = query(bin, true).await;
        assert!(recovered.success);
        assert_eq!(recovered.tiers.len(), 5);
    }
}
