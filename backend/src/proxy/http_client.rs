//! 全局 HTTP 客户端模块
//!
//! 提供支持全局代理配置的 HTTP 客户端。
//! 所有需要发送 HTTP 请求的模块都应使用此模块提供的客户端。

use crate::provider::ProviderProxyConfig;
use reqwest::Client;
use std::env;
use std::net::IpAddr;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

/// 全局代理 URL、主客户端和辅助客户端缓存共享同一把锁：转发时从同一份快照取代理 URL
/// 与客户端，切换代理时整体替换，不会出现「新 URL + 旧客户端」的中间态。
struct ProxyHttpState {
    proxy_url: Option<String>,
    client: Option<Client>,
    /// 单调代际：每次应用代理加一，懒建辅助客户端时据此丢弃按旧配置建好的实例
    generation: u64,
    no_redirect: Option<Client>,
}

static PROXY_STATE: RwLock<ProxyHttpState> = RwLock::new(ProxyHttpState {
    proxy_url: None,
    client: None,
    generation: 0,
    no_redirect: None,
});

/// 不走任何代理的客户端：上游是本机地址（Ollama、LM Studio 等）时使用
static DIRECT_CLIENT: OnceLock<Client> = OnceLock::new();

/// CC Switch 代理服务器当前监听的端口
static CC_SWITCH_PROXY_PORT: OnceLock<RwLock<u16>> = OnceLock::new();

/// 当前活跃的 CC Switch 代理监听地址与端口（用于防止内部请求回打自身代理）
static ACTIVE_PROXY_LISTENERS: OnceLock<RwLock<Vec<(String, u16)>>> = OnceLock::new();

/// 不跟随重定向的直连客户端：用量脚本请求本机地址时使用
static DIRECT_NO_REDIRECT_CLIENT: OnceLock<Client> = OnceLock::new();

/// 活跃代理监听器的 RAII 注册句柄，释放时自动反注册
pub(crate) struct ActiveProxyListenerGuard {
    address: String,
    port: u16,
}

impl Drop for ActiveProxyListenerGuard {
    fn drop(&mut self) {
        if let Some(lock) = ACTIVE_PROXY_LISTENERS.get() {
            if let Ok(mut list) = lock.write() {
                if let Some(pos) = list
                    .iter()
                    .position(|(addr, port)| addr == &self.address && *port == self.port)
                {
                    list.swap_remove(pos);
                }
            }
        }
    }
}

/// 注册当前正在监听的 CC Switch 代理地址与端口（Web 服务自身的监听也登记在这里）
pub(crate) fn register_active_proxy_listener(
    address: impl Into<String>,
    port: u16,
) -> ActiveProxyListenerGuard {
    let address = address.into();
    let lock = ACTIVE_PROXY_LISTENERS.get_or_init(|| RwLock::new(Vec::new()));
    if let Ok(mut list) = lock.write() {
        list.push((address.clone(), port));
    }
    ActiveProxyListenerGuard { address, port }
}

/// 获取当前活跃的 CC Switch 代理监听地址列表
pub(crate) fn active_proxy_listeners() -> Vec<(String, u16)> {
    ACTIVE_PROXY_LISTENERS
        .get()
        .and_then(|lock| lock.read().ok())
        .map(|list| list.clone())
        .unwrap_or_default()
}

/// 用调用方自己的参数建客户端，代理规则同 [`get_for_url`]：本机地址直连，其余走设置里的
/// 全局代理，没配时跟随系统代理（上游 54d0faae）。
pub(crate) fn build_for_url(builder: reqwest::ClientBuilder, url: &str) -> Result<Client, String> {
    if is_loopback_url(url) {
        return builder
            .no_proxy()
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"));
    }
    build_client_from(builder, get_current_proxy_url().as_deref())
}

/// 不跟随重定向的客户端：本机地址直连，其余同 [`no_redirect`]（继承全局代理配置）
pub(crate) fn no_redirect_for_url(url: &str) -> Result<Client, String> {
    if is_loopback_url(url) {
        return Ok(DIRECT_NO_REDIRECT_CLIENT
            .get_or_init(|| {
                base_builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .unwrap_or_else(|e| {
                        log::warn!("[GlobalProxy] Failed to build direct no-redirect client: {e}");
                        Client::builder()
                            .redirect(reqwest::redirect::Policy::none())
                            .build()
                            .unwrap_or_default()
                    })
            })
            .clone());
    }
    no_redirect()
}

/// 设置 CC Switch 代理服务器的监听端口
///
/// 应在代理服务器启动时调用，以便系统代理检测能正确识别自己的端口
pub fn set_proxy_port(port: u16) {
    if let Some(lock) = CC_SWITCH_PROXY_PORT.get() {
        if let Ok(mut current_port) = lock.write() {
            *current_port = port;
            log::debug!("[GlobalProxy] Updated CC Switch proxy port to {port}");
        }
    } else {
        let _ = CC_SWITCH_PROXY_PORT.set(RwLock::new(port));
        log::debug!("[GlobalProxy] Initialized CC Switch proxy port to {port}");
    }
}

/// 获取 CC Switch 代理服务器的监听端口
pub(crate) fn get_proxy_port() -> u16 {
    CC_SWITCH_PROXY_PORT
        .get()
        .and_then(|lock| lock.read().ok())
        .map(|port| *port)
        .unwrap_or(15721) // 默认端口作为回退
}

/// 初始化全局 HTTP 客户端
///
/// 应在应用启动时调用一次。
///
/// # Arguments
/// * `proxy_url` - 代理 URL，如 `http://127.0.0.1:7890` 或 `socks5://127.0.0.1:1080`
///   传入 None 或空字符串表示跟随系统代理（强制直连用 `direct_client()`）
pub fn init(proxy_url: Option<&str>) -> Result<(), String> {
    apply_proxy(proxy_url)
}

/// 验证代理配置（不应用）
///
/// 只验证代理 URL 是否有效，不实际更新全局客户端。
/// 用于在持久化之前验证配置的有效性。
///
/// # Arguments
/// * `proxy_url` - 代理 URL，None 或空字符串表示跟随系统代理
///
/// # Returns
/// 验证成功返回 Ok(())，失败返回错误信息
pub fn validate_proxy(proxy_url: Option<&str>) -> Result<(), String> {
    let effective_url = proxy_url.filter(|s| !s.trim().is_empty());
    // 只调用 build_client 来验证，但不应用
    build_client(effective_url)?;
    Ok(())
}

/// 应用代理配置（假设已验证）
///
/// 直接应用代理配置到全局客户端，不做额外验证。
/// 应在 validate_proxy 成功后调用。
///
/// # Arguments
/// * `proxy_url` - 代理 URL，None 或空字符串表示跟随系统代理
pub fn apply_proxy(proxy_url: Option<&str>) -> Result<(), String> {
    let effective_url = proxy_url.filter(|s| !s.trim().is_empty());
    let client = build_client(effective_url)?;
    let mut state = PROXY_STATE.write().map_err(|e| {
        log::error!("[GlobalProxy] [GP-001] Failed to acquire write lock: {e}");
        "Failed to update proxy: lock poisoned".to_string()
    })?;
    let next = ProxyHttpState {
        proxy_url: effective_url.map(str::to_owned),
        client: Some(client),
        generation: state.generation.wrapping_add(1),
        no_redirect: None,
    };
    let previous = std::mem::replace(&mut *state, next);
    drop(state);
    drop(previous);

    log::info!(
        "[GlobalProxy] Applied: {}",
        effective_url
            .map(mask_url)
            .unwrap_or_else(|| "direct connection".to_string())
    );

    Ok(())
}

/// 按当前系统代理状态新建的候选客户端，不改动全局客户端（上游 #10229）
///
/// reqwest 只在构建客户端时解析一次系统代理：系统代理在服务运行期间退出或更换端口，
/// 全局客户端不会感知，之后每个请求都往旧端口建连接、立刻被拒，直到重启服务。
/// 连接被拒的请求可以用这里的候选客户端重试一次，成功后再用
/// [`adopt_system_proxy_candidate`] 替换全局客户端。
///
/// 配置了显式代理时返回 `None`：显式代理由用户管理，新建只会得到同样的配置。
/// 返回值带新建时看到的全局代际。
pub(crate) fn system_proxy_candidate() -> Option<(Client, u64)> {
    let generation = {
        let state = PROXY_STATE.read().ok()?;
        if state.proxy_url.is_some() {
            return None;
        }
        state.generation
    };
    let client = build_client(None).ok()?;
    Some((client, generation))
}

/// 用重试成功的候选客户端替换全局客户端，辅助客户端随之失效、按需重建
///
/// 候选新建后全局代际已变（别的请求先替换了，或用户改了代理设置）就放弃：
/// 全局客户端已经更新，再替换只会白白丢掉它的连接池。
pub(crate) fn adopt_system_proxy_candidate(candidate: Client, generation: u64) {
    let Ok(mut state) = PROXY_STATE.write() else {
        log::warn!("[GlobalProxy] [GP-010] Failed to adopt system-proxy client: lock poisoned");
        return;
    };
    if state.generation != generation {
        return;
    }
    state.client = Some(candidate);
    state.generation = generation.wrapping_add(1);
    state.no_redirect = None;
    drop(state);
    log::info!("[GlobalProxy] [GP-011] System proxy changed, rebuilt client for the current one");
}

/// 全局客户端的代际，每次替换递增
#[cfg(test)]
pub(crate) fn generation() -> u64 {
    PROXY_STATE
        .read()
        .map(|state| state.generation)
        .unwrap_or(0)
}

fn fallback_client() -> Client {
    log::warn!("[GlobalProxy] [GP-004] Client not initialized, using fallback");
    build_client(None).unwrap_or_default()
}

/// 获取配置了代理的客户端。未设置代理时，客户端跟随系统代理。
pub fn get() -> Client {
    PROXY_STATE
        .read()
        .ok()
        .and_then(|state| state.client.clone())
        .unwrap_or_else(fallback_client)
}

/// 按目标地址取客户端：本机地址直连，其余同 [`get`]
///
/// reqwest 不会自动绕开本机地址：配了全局代理时 `Proxy::all` 对所有目标生效，
/// 跟随系统代理时也只认 `NO_PROXY` 环境变量（macOS 不读「不使用代理的主机」）。
/// 本机推理服务因此会被送进代理，代理不能代连本机时请求就失败。
pub fn get_for_url(url: &str) -> Client {
    if is_loopback_url(url) {
        direct_client()
    } else {
        get()
    }
}

/// 从同一份配置读取转发所需的代理 URL 和客户端。本机地址使用直连客户端。
pub(crate) fn upstream_for_url(url: &str) -> (Option<String>, Client) {
    if is_loopback_url(url) {
        return (None, direct_client());
    }
    PROXY_STATE
        .read()
        .ok()
        .and_then(|state| Some((state.proxy_url.clone(), state.client.clone()?)))
        .unwrap_or_else(|| (None, fallback_client()))
}

fn direct_client() -> Client {
    DIRECT_CLIENT
        .get_or_init(|| {
            base_builder().no_proxy().build().unwrap_or_else(|e| {
                log::warn!("[GlobalProxy] Failed to build direct client: {e}");
                Client::new()
            })
        })
        .clone()
}

/// 地址的主机是不是本机：`localhost`、`*.localhost`、`127.0.0.0/8`、`::1`
pub fn is_loopback_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    match parsed.host() {
        Some(url::Host::Domain(domain)) => host_is_loopback(domain),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        None => false,
    }
}

fn host_is_loopback(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// 获取当前代理 URL
///
/// 返回当前配置的代理 URL，None 表示没有显式配置（跟随系统代理）。
pub fn get_current_proxy_url() -> Option<String> {
    PROXY_STATE
        .read()
        .ok()
        .and_then(|state| state.proxy_url.clone())
}

/// 全局客户端与直连客户端共用的参数
fn base_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(10)
        .tcp_keepalive(Duration::from_secs(60))
        // 禁用 reqwest 自动解压：防止 reqwest 覆盖客户端原始 accept-encoding header。
        // 响应解压由 response_processor 根据 content-encoding 手动处理。
        .no_gzip()
        .no_brotli()
        .no_deflate()
}

fn build_no_redirect_client(proxy_url: Option<&str>) -> Result<Client, String> {
    build_client_from(
        base_builder().redirect(reqwest::redirect::Policy::none()),
        proxy_url,
    )
}

/// 不跟随重定向的客户端，代理设置与全局客户端一致。带自定义凭据请求头（如 `x-dsh-auth-token`）
/// 的请求用它：reqwest 跨主机重定向时只剥掉标准认证头，自定义头会被带到新主机。
///
/// 按当前代理配置懒建并缓存（随代理切换失效），避免高频请求反复重建连接池。
pub fn no_redirect() -> Result<Client, String> {
    loop {
        let (generation, proxy_url) = {
            let state = PROXY_STATE
                .read()
                .map_err(|_| "Failed to read HTTP client state: lock poisoned".to_string())?;
            if let Some(client) = state.no_redirect.as_ref() {
                return Ok(client.clone());
            }
            (state.generation, state.proxy_url.clone())
        };

        let client = build_no_redirect_client(proxy_url.as_deref())?;

        let mut state = PROXY_STATE
            .write()
            .map_err(|_| "Failed to update HTTP client state: lock poisoned".to_string())?;
        if state.generation != generation {
            // 构建期间代理配置已变更：丢弃旧实例并按新配置重试，避免暴露过期客户端或覆写新代际
            continue;
        }
        return Ok(state.no_redirect.get_or_insert(client).clone());
    }
}

/// 只走 https 的客户端（跳转到 http 直接报错），代理设置与全局客户端一致。
/// 带 `Authorization` 的请求用它：reqwest 只在换主机或换端口时去掉认证头，同主机
/// 同端口从 https 跳到 http（非默认端口时会发生）会把凭据明文发出去。
pub fn https_only() -> Result<Client, String> {
    build_client_from(
        base_builder().https_only(true),
        get_current_proxy_url().as_deref(),
    )
}

/// A one-off no-redirect client for an explicit proxy (`None` follows the system
/// proxy), leaving the saved global proxy untouched.
pub(crate) fn no_redirect_with_proxy(
    proxy_url: Option<&str>,
    timeout: Duration,
) -> Result<Client, String> {
    build_client_from(
        base_builder()
            .timeout(timeout)
            .connect_timeout(timeout.min(Duration::from_secs(5)))
            .redirect(reqwest::redirect::Policy::none()),
        proxy_url,
    )
}

/// 按指定代理地址和超时构建一次性客户端（设置页“测试连接”使用），
/// 代理校验与 `socks5` 远程解析语义和全局客户端保持一致。
pub(crate) fn temporary_client_with_proxy(
    proxy_url: &str,
    timeout: Duration,
) -> Result<Client, String> {
    build_client_from(
        base_builder().timeout(timeout).connect_timeout(timeout),
        Some(proxy_url),
    )
}

/// 构建 HTTP 客户端
fn build_client(proxy_url: Option<&str>) -> Result<Client, String> {
    build_client_from(base_builder(), proxy_url)
}

fn build_client_from(
    mut builder: reqwest::ClientBuilder,
    proxy_url: Option<&str>,
) -> Result<Client, String> {
    // 有代理地址则使用代理，否则跟随系统代理
    if let Some(url) = proxy_url {
        // 先验证 URL 格式和 scheme
        let parsed = url::Url::parse(url).map_err(|e| format!("Invalid proxy URL: {e}"))?;

        let scheme = parsed.scheme();
        if !["http", "https", "socks5", "socks5h"].contains(&scheme) {
            return Err(format!(
                "Invalid proxy scheme '{}' in URL '{}'. Supported: http, https, socks5, socks5h",
                scheme,
                mask_url(url)
            ));
        }

        // socks5 语义下 reqwest 在本地解析目标域名，只把 IP 字面量交给代理；
        // http(s):// 的 CONNECT 与 socks5h:// 都把域名交给代理。同一代理端口因 scheme
        // 不同会走出两种分流结果，因此统一按远程解析发出（保存的 URL 保持原样）。
        let effective = with_remote_dns(parsed);
        let proxy = reqwest::Proxy::all(effective.as_str())
            .map_err(|e| format!("Invalid proxy URL '{}': {}", mask_url(url), e))?;
        builder = builder.proxy(proxy);
        log::debug!(
            "[GlobalProxy] Proxy configured: {}",
            mask_url(effective.as_str())
        );
    } else {
        // 未设置全局代理时，让 reqwest 自动检测系统代理（环境变量）
        // 若系统代理指向本机，禁用系统代理避免自环
        if system_proxy_points_to_loopback() {
            builder = builder.no_proxy();
            log::warn!(
                "[GlobalProxy] System proxy points to localhost, bypassing to avoid recursion"
            );
        } else {
            log::debug!("[GlobalProxy] Following system proxy (no explicit proxy configured)");
        }
    }

    builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

/// 把 `socks5://` 改写为 `socks5h://`（目标域名交给代理解析），其余 scheme 原样返回。
///
/// 只影响交给 reqwest 的地址，不改变保存的原始代理配置。
fn with_remote_dns(mut proxy: url::Url) -> url::Url {
    if proxy.scheme() == "socks5" {
        let _ = proxy.set_scheme("socks5h");
    }
    proxy
}

fn system_proxy_points_to_loopback() -> bool {
    const KEYS: [&str; 6] = [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ];

    KEYS.iter()
        .filter_map(|key| env::var(key).ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .any(|value| proxy_points_to_loopback(&value))
}

fn proxy_points_to_loopback(value: &str) -> bool {
    // 检查是否指向 CC Switch 自己的代理端口
    // 只有指向自己的代理才需要跳过，避免递归
    fn is_cc_switch_proxy_port(port: Option<u16>) -> bool {
        let cc_switch_port = get_proxy_port();
        port == Some(cc_switch_port)
    }

    if let Ok(parsed) = url::Url::parse(value) {
        if let Some(host) = parsed.host_str() {
            // 只有当主机是 loopback 且端口是 CC Switch 的端口时才返回 true
            return host_is_loopback(host) && is_cc_switch_proxy_port(parsed.port());
        }
        return false;
    }

    let with_scheme = format!("http://{value}");
    if let Ok(parsed) = url::Url::parse(&with_scheme) {
        if let Some(host) = parsed.host_str() {
            return host_is_loopback(host) && is_cc_switch_proxy_port(parsed.port());
        }
    }

    false
}

/// 隐藏 URL 中的敏感信息（用于日志）
pub fn mask_url(url: &str) -> String {
    if let Ok(parsed) = url::Url::parse(url) {
        // 隐藏用户名和密码，保留 scheme、host 和端口
        let host = parsed.host_str().unwrap_or("?");
        match parsed.port() {
            Some(port) => format!("{}://{}:{}", parsed.scheme(), host, port),
            None => format!("{}://{}", parsed.scheme(), host),
        }
    } else {
        // 无法定位凭据边界时，连 URL 前缀也不能写入日志。
        "<invalid URL>".to_string()
    }
}

/// 根据供应商单独代理配置构建代理 URL
///
/// 将 ProviderProxyConfig 转换为代理 URL 字符串
pub fn build_proxy_url_from_config(config: &ProviderProxyConfig) -> Option<String> {
    let proxy_type = config.proxy_type.as_deref().unwrap_or("http");
    let host = config.proxy_host.as_deref()?;
    let port = config.proxy_port?;

    // 构建带认证的代理 URL
    if let (Some(username), Some(password)) = (&config.proxy_username, &config.proxy_password) {
        if !username.is_empty() && !password.is_empty() {
            return Some(format!(
                "{proxy_type}://{username}:{password}@{host}:{port}"
            ));
        }
    }

    Some(format!("{proxy_type}://{host}:{port}"))
}

/// 根据供应商单独代理配置构建 HTTP 客户端
///
/// 如果供应商配置了单独代理（enabled = true），则使用该代理构建客户端；
/// 否则返回 None，调用方应使用全局客户端。
///
/// # Arguments
/// * `proxy_config` - 供应商的代理配置
///
/// # Returns
/// 如果配置有效则返回 Some(Client)，否则返回 None
pub fn build_client_for_provider(proxy_config: Option<&ProviderProxyConfig>) -> Option<Client> {
    let config = proxy_config.filter(|c| c.enabled)?;

    let proxy_url = build_proxy_url_from_config(config)?;

    log::debug!(
        "[ProviderProxy] Building client with proxy: {}",
        mask_url(&proxy_url)
    );

    // 构建带代理的客户端。供应商单独代理和全局代理一样，SOCKS5 的目标域名交给代理解析
    let effective = url::Url::parse(&proxy_url)
        .map(|parsed| String::from(with_remote_dns(parsed)))
        .unwrap_or_else(|_| proxy_url.clone());
    let proxy = match reqwest::Proxy::all(&effective) {
        Ok(p) => p,
        Err(e) => {
            log::error!(
                "[ProviderProxy] Failed to create proxy from '{}': {}",
                mask_url(&proxy_url),
                e
            );
            return None;
        }
    };

    match Client::builder()
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(10)
        .tcp_keepalive(Duration::from_secs(60))
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .proxy(proxy)
        .build()
    {
        Ok(client) => {
            log::info!(
                "[ProviderProxy] Client built with proxy: {}",
                mask_url(&proxy_url)
            );
            Some(client)
        }
        Err(e) => {
            log::error!("[ProviderProxy] Failed to build client: {e}");
            None
        }
    }
}

/// 获取供应商专用的 HTTP 客户端
///
/// 优先使用供应商单独代理配置，如果未启用则返回全局客户端。
///
/// # Arguments
/// * `proxy_config` - 供应商的代理配置
///
/// # Returns
/// 返回适合该供应商的 HTTP 客户端
pub fn get_for_provider(proxy_config: Option<&ProviderProxyConfig>) -> Client {
    // 优先使用供应商单独代理
    if let Some(client) = build_client_for_provider(proxy_config) {
        return client;
    }

    // 回退到全局客户端
    get()
}

/// 供应商单独代理优先；未启用时按目标地址取客户端（本机地址直连，见 [`get_for_url`]）
pub fn get_for_provider_url(proxy_config: Option<&ProviderProxyConfig>, url: &str) -> Client {
    build_client_for_provider(proxy_config).unwrap_or_else(|| get_for_url(url))
}

/// 代理环境变量是进程级的：改它的测试要拿这把锁，并标记 `#[serial_test::serial]`
#[cfg(test)]
pub(crate) fn lock_proxy_env() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 代理相关测试的夹具
#[cfg(test)]
pub(crate) mod test_support {
    use super::{apply_proxy, get_current_proxy_url, lock_proxy_env};
    use crate::test_support::EnvVars;
    use std::sync::MutexGuard;

    const PROXY_KEYS: [&str; 6] = [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ];
    const BYPASS_KEYS: [&str; 2] = ["NO_PROXY", "no_proxy"];

    /// 用环境变量模拟系统代理的来去：reqwest 优先读环境变量里的代理，其次才是系统设置
    ///
    /// Drop 时还原环境变量和全局代理配置。
    pub(crate) struct SystemProxyEnv {
        _lock: MutexGuard<'static, ()>,
        vars: Option<EnvVars>,
        previous_proxy_url: Option<String>,
    }

    impl SystemProxyEnv {
        /// 进入「没有系统代理」的状态
        pub(crate) fn enter() -> Self {
            let env = Self {
                _lock: lock_proxy_env(),
                vars: Some(
                    PROXY_KEYS
                        .iter()
                        .chain(BYPASS_KEYS.iter())
                        .fold(EnvVars::new(), |vars, key| vars.remove(key)),
                ),
                previous_proxy_url: get_current_proxy_url(),
            };
            env.set(None);
            env
        }

        /// 切换「系统代理」：`None` 表示代理已退出
        ///
        /// 没有代理时把所有地址放进 NO_PROXY：测试机上可能真开着系统代理，这样请求一定直连。
        pub(crate) fn set(&self, proxy: Option<&str>) {
            std::env::remove_var("NO_PROXY");
            match proxy {
                Some(proxy) => std::env::set_var("HTTP_PROXY", proxy),
                None => std::env::set_var("NO_PROXY", "0.0.0.0/0,::/0"),
            }
        }
    }

    impl Drop for SystemProxyEnv {
        fn drop(&mut self) {
            // 先还原环境变量再重建全局客户端，别把测试里的代理状态带出去
            drop(self.vars.take());
            let _ = apply_proxy(self.previous_proxy_url.as_deref());
        }
    }

    /// 起一个只回 200 的一次性本机 HTTP 服务（最多 4 个连接），返回它的地址
    pub(crate) fn spawn_ok_server() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        });
        format!("http://{addr}")
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::spawn_ok_server;
    use super::*;
    use crate::proxy::error::{classify_reqwest_error, NetworkErrorKind};

    #[test]
    fn test_mask_url() {
        assert_eq!(mask_url("http://127.0.0.1:7890"), "http://127.0.0.1:7890");
        assert_eq!(
            mask_url("http://user:pass@127.0.0.1:7890"),
            "http://127.0.0.1:7890"
        );
        assert_eq!(
            mask_url("socks5://admin:secret@proxy.example.com:1080"),
            "socks5://proxy.example.com:1080"
        );
        // 无端口的 URL 不应显示 ":?"
        assert_eq!(
            mask_url("http://proxy.example.com"),
            "http://proxy.example.com"
        );
        assert_eq!(
            mask_url("https://user:pass@proxy.example.com"),
            "https://proxy.example.com"
        );
    }

    #[test]
    fn test_mask_url_hides_unparseable_input() {
        // 包括曾在截断时切到多字节字符中间的输入。
        for bad in [
            "这是一个无效的代理地址不能解析",
            "http://user:pass@",
            "socks5://user:pass@host:bad",
        ] {
            assert_eq!(mask_url(bad), "<invalid URL>");
        }
    }

    #[test]
    fn test_is_loopback_url() {
        for url in [
            "http://localhost:11434",
            "http://LOCALHOST",
            "http://localhost./v1",
            "http://127.0.0.1:1234/v1",
            "http://127.1.2.3",
            "http://[::1]:8000",
            "http://[::ffff:127.0.0.1]:8000",
            "http://foo.localhost",
            "https://Api.LocalHost:8443/v1",
        ] {
            assert!(is_loopback_url(url), "{url} should be loopback");
        }
        for url in [
            "http://192.168.1.10:11434",
            "http://10.0.0.2",
            "https://example.com",
            "https://localhost.evil.com",
            "https://evillocalhost",
            "http://[::2]",
            "localhost:11434",
            "",
        ] {
            assert!(!is_loopback_url(url), "{url} should not be loopback");
        }
    }

    #[test]
    fn test_no_redirect_client_is_cached_until_proxy_changes() {
        no_redirect().expect("no_redirect client builds");
        let state = PROXY_STATE.read().unwrap();
        // 懒建后缓存在共享状态里，后续调用复用同一连接池；apply_proxy 换代时清空
        assert!(state.no_redirect.is_some());
    }

    #[tokio::test]
    async fn test_loopback_target_bypasses_unreachable_proxy() {
        let url = spawn_ok_server();
        // 代理指向一个连不上的端口：经代理的客户端连本机服务也会失败（缺口本身）
        let proxied = build_client(Some("http://127.0.0.1:1")).unwrap();
        assert!(proxied
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .is_err());
        // 本机地址选到的直连客户端不受代理影响
        assert!(is_loopback_url(&url));
        let (proxy_url, client) = upstream_for_url(&url);
        assert!(proxy_url.is_none());
        let resp = client
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .expect("direct client should reach the local server");
        assert_eq!(resp.status().as_u16(), 200);
    }

    #[test]
    fn test_with_remote_dns_rewrites_socks5() {
        let url = url::Url::parse("socks5://127.0.0.1:1080").unwrap();
        assert_eq!(with_remote_dns(url).as_str(), "socks5h://127.0.0.1:1080");

        // 凭据等其他部分保持不变
        let url = url::Url::parse("socks5://user:pass@proxy.example.com:1080").unwrap();
        assert_eq!(
            with_remote_dns(url).as_str(),
            "socks5h://user:pass@proxy.example.com:1080"
        );
    }

    #[test]
    fn test_with_remote_dns_keeps_other_schemes() {
        for raw in [
            "socks5h://127.0.0.1:1080",
            "http://127.0.0.1:7890",
            "https://proxy.example.com:443",
        ] {
            let url = url::Url::parse(raw).unwrap();
            assert_eq!(with_remote_dns(url), url::Url::parse(raw).unwrap());
        }
    }

    #[tokio::test]
    async fn socks5_clients_send_target_hostname_to_proxy() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let proxy = format!("socks5://{address}");
        let timeout = Duration::from_secs(5);
        // Web 特有：供应商单独代理也走远程解析
        let provider_proxy = ProviderProxyConfig {
            enabled: true,
            proxy_type: Some("socks5".to_string()),
            proxy_host: Some(address.ip().to_string()),
            proxy_port: Some(address.port()),
            ..Default::default()
        };
        for client in [
            build_client(Some(&proxy)).unwrap(),
            temporary_client_with_proxy(&proxy, timeout).unwrap(),
            build_client_for_provider(Some(&provider_proxy)).unwrap(),
        ] {
            // localhost 本地可解析；若退回本地 DNS，CONNECT 里会是 IP 而不是域名。
            let request = client.head("https://localhost/").timeout(timeout).send();
            let check_connect = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut greeting = [0; 3];
                stream.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                stream.write_all(&[5, 0]).await.unwrap();

                let mut header = [0; 4];
                stream.read_exact(&mut header).await.unwrap();
                assert_eq!(header, [5, 1, 0, 3], "expected a domain in SOCKS5 CONNECT");
                let mut host = vec![0; stream.read_u8().await.unwrap() as usize];
                stream.read_exact(&mut host).await.unwrap();
                assert_eq!(host, b"localhost");
            };
            // 只检查握手，不建立到目标的连接。
            tokio::select! {
                () = check_connect => {}
                result = request => panic!("request ended before SOCKS5 CONNECT: {result:?}"),
            }
        }
    }

    #[test]
    fn malformed_proxy_url_does_not_expose_credentials() {
        let url = "socks5://user:pass@127.0.0.1:invalid";
        let error = build_client(Some(url)).expect_err("invalid port should be rejected");
        assert!(error.contains("Invalid proxy URL"));
        assert!(!error.contains("user") && !error.contains("pass"));
    }

    #[test]
    fn test_build_client_direct() {
        let result = build_client(None);
        assert!(result.is_ok());
    }

    #[test]
    fn test_build_client_invalid_url() {
        // reqwest::Proxy::all 对某些无效 URL 不会立即报错
        // 使用明确无效的 scheme 来触发错误
        let result = build_client(Some("invalid-scheme://127.0.0.1:7890"));
        assert!(result.is_err(), "Should reject invalid proxy scheme");
    }

    #[test]
    fn test_proxy_points_to_loopback() {
        // 设置 CC Switch 代理端口为 15721（默认值）
        set_proxy_port(15721);

        // 只有指向 CC Switch 自己端口的 loopback 地址才返回 true
        assert!(proxy_points_to_loopback("http://127.0.0.1:15721"));
        assert!(proxy_points_to_loopback("socks5://localhost:15721"));
        assert!(proxy_points_to_loopback("127.0.0.1:15721"));

        // 其他 loopback 端口不应该被跳过（允许使用其他本地代理工具）
        assert!(!proxy_points_to_loopback("http://127.0.0.1:7890"));
        assert!(!proxy_points_to_loopback("socks5://localhost:1080"));

        // 非 loopback 地址不应该被跳过
        assert!(!proxy_points_to_loopback("http://192.168.1.10:7890"));
        assert!(!proxy_points_to_loopback("http://192.168.1.10:15721"));
    }

    #[test]
    fn test_system_proxy_points_to_loopback() {
        let _guard = lock_proxy_env();

        // 设置 CC Switch 代理端口
        set_proxy_port(15721);

        let keys = [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
        ];

        for key in &keys {
            std::env::remove_var(key);
        }

        // 指向 CC Switch 端口的代理应该被跳过
        std::env::set_var("HTTP_PROXY", "http://127.0.0.1:15721");
        assert!(system_proxy_points_to_loopback());

        // 指向其他端口的本地代理不应该被跳过
        std::env::set_var("HTTP_PROXY", "http://127.0.0.1:7890");
        assert!(!system_proxy_points_to_loopback());

        // 非 loopback 地址不应该被跳过
        std::env::set_var("HTTP_PROXY", "http://10.0.0.2:7890");
        assert!(!system_proxy_points_to_loopback());

        for key in &keys {
            std::env::remove_var(key);
        }
    }

    /// 客户端在构建时读一次系统代理：之后代理退出，已构建的客户端还往代理端口连，新建的才直连
    #[tokio::test]
    #[serial_test::serial]
    async fn test_system_proxy_is_resolved_when_client_is_built() {
        let env = test_support::SystemProxyEnv::enter();
        let url = spawn_ok_server();

        env.set(Some("http://127.0.0.1:1"));
        let while_proxy_running = build_client(None).expect("build client while proxy is running");
        let error = while_proxy_running
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .expect_err("client built with the proxy keeps tunneling to it");
        assert_eq!(classify_reqwest_error(&error), NetworkErrorKind::Refused);

        env.set(None);
        let after_proxy_quit = build_client(None).expect("build client after proxy quits");
        let response = after_proxy_quit
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .expect("client built afterwards connects directly");
        assert_eq!(response.status().as_u16(), 200);
    }

    #[test]
    #[serial_test::serial]
    fn test_system_proxy_candidate_not_offered_for_explicit_proxy() {
        let _env = test_support::SystemProxyEnv::enter();
        apply_proxy(Some("http://127.0.0.1:1")).expect("apply explicit proxy");

        // 显式代理由用户管理：新建客户端只会得到同样的配置，没有候选可言
        assert!(system_proxy_candidate().is_none());
    }

    /// 候选客户端重试成功后替换全局客户端，之后所有调用方都不再经过期的代理
    #[tokio::test]
    #[serial_test::serial]
    async fn test_adopted_system_proxy_candidate_replaces_global_client() {
        let env = test_support::SystemProxyEnv::enter();
        let url = spawn_ok_server();

        env.set(Some("http://127.0.0.1:1"));
        apply_proxy(None).expect("build global client while proxy is running");
        env.set(None);
        assert!(
            get()
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .is_err(),
            "global client still tunnels to the quit proxy"
        );

        let (candidate, seen) = system_proxy_candidate().expect("no explicit proxy");
        assert_eq!(
            candidate
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .expect("candidate follows the current system proxy")
                .status()
                .as_u16(),
            200
        );

        // 新建之后全局代际已变（别的请求先替换了）：过期候选不覆盖新的全局客户端
        adopt_system_proxy_candidate(candidate.clone(), seen.wrapping_sub(1));
        assert_eq!(generation(), seen);
        assert!(get()
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .is_err());

        adopt_system_proxy_candidate(candidate, seen);
        assert_eq!(generation(), seen.wrapping_add(1));
        assert_eq!(
            get()
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .expect("global client replaced by the candidate")
                .status()
                .as_u16(),
            200
        );
    }
}
