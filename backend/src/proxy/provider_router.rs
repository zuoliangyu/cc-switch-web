//! 供应商路由器模块
//!
//! 负责选择和管理代理目标供应商，实现智能故障转移

use crate::app_config::AppType;
use crate::database::Database;
use crate::error::AppError;
use crate::provider::Provider;
use crate::proxy::circuit_breaker::{CircuitBreaker, HalfOpenPermitGuard};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// 熔断器放行结果。占用了 HalfOpen 探测名额时带着 guard，drop 即归还名额。
pub struct ProviderPermit {
    pub allowed: bool,
    #[cfg_attr(not(test), allow(dead_code))] // Web 的转发只看 allowed，名额由 guard 归还
    pub used_half_open_permit: bool,
    _guard: Option<HalfOpenPermitGuard>,
}

/// 供应商路由器
pub struct ProviderRouter {
    /// 数据库连接
    db: Arc<Database>,
    /// 熔断器管理器 - key 格式: "app_type:provider_id"
    circuit_breakers: Arc<RwLock<HashMap<String, Arc<CircuitBreaker>>>>,
}

impl ProviderRouter {
    /// 创建新的供应商路由器
    pub fn new(db: Arc<Database>) -> Self {
        Self {
            db,
            circuit_breakers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// 应用当前的路由版本号（见 [`Database::route_revision`]）
    pub(crate) fn route_revision(&self, app_type: &AppType) -> u64 {
        self.db.route_revision(app_type)
    }

    /// 选择可用的供应商（支持故障转移）
    ///
    /// 返回按优先级排序的可用供应商列表：
    /// - 故障转移关闭时：仅返回当前供应商
    /// - 故障转移开启时：仅使用故障转移队列，按队列顺序依次尝试（P1 → P2 → ...）
    pub async fn select_providers(&self, app_type: &AppType) -> Result<Vec<Provider>, AppError> {
        let mut result = Vec::new();
        let mut total_providers = 0usize;
        let mut circuit_open_count = 0usize;

        // 检查该应用的自动故障转移开关是否开启（从 proxy_config 表读取）
        let auto_failover_enabled = match self.db.get_proxy_config_for_app(app_type).await {
            Ok(config) => config.auto_failover_enabled,
            Err(e) => {
                log::error!("[{app_type}] 读取 proxy_config 失败: {e}，默认禁用故障转移");
                false
            }
        };

        if auto_failover_enabled {
            // 故障转移开启：仅按队列顺序依次尝试（P1 → P2 → ...）
            // 使用 DAO 返回的排序结果，确保和前端展示一致；只加载队列内的供应商
            let app = app_type.clone();
            let queued = self
                .db
                .run_blocking(move |db| db.get_failover_providers(&app))
                .await?;

            total_providers = queued.len();

            for provider in queued {
                let breaker = self
                    .get_or_create_circuit_breaker(app_type, &provider.id)
                    .await;

                if breaker.is_available().await {
                    result.push(provider);
                } else {
                    circuit_open_count += 1;
                }
            }
        } else {
            // 故障转移关闭：仅使用当前供应商，跳过熔断器检查
            let app = app_type.clone();
            let current = self
                .db
                .run_blocking(move |db| {
                    let current_id = crate::mode::current::provider_for(
                        db,
                        &app,
                        crate::mode::current::Purpose::InUse,
                    )
                    .ok()
                    .flatten()
                    .or_else(|| db.get_current_provider(&app).ok().flatten());
                    match current_id {
                        Some(current_id) => db.get_provider_by_id(&current_id, &app),
                        None => Ok(None),
                    }
                })
                .await?;

            if let Some(current) = current {
                total_providers = 1;
                result.push(current);
            }
        }

        if result.is_empty() {
            if total_providers > 0 && circuit_open_count == total_providers {
                log::warn!("[{app_type}] [FO-004] 所有供应商均已熔断");
                return Err(AppError::AllProvidersCircuitOpen);
            } else {
                log::warn!("[{app_type}] [FO-005] 未配置供应商");
                return Err(AppError::NoProvidersConfigured);
            }
        }

        Ok(result)
    }

    /// 请求执行前获取熔断器“放行许可”
    ///
    /// - Closed：直接放行
    /// - Open：超时到达后切到 HalfOpen 并放行一次探测
    /// - HalfOpen：按限流规则放行探测
    ///
    /// 占用了 HalfOpen 探测名额时，名额由返回值里的 guard 持有：这次尝试结束（或请求
    /// 中途被丢弃）guard 一 drop 就归还，调用方要让它活到尝试结束。
    pub async fn allow_provider_request(
        &self,
        provider_id: &str,
        app_type: &AppType,
    ) -> ProviderPermit {
        let breaker = self
            .get_or_create_circuit_breaker(app_type, provider_id)
            .await;
        let result = breaker.allow_request().await;
        // 拿到名额和交给 guard 之间不能有 await，否则在这里被取消同样会漏还。
        let guard = result
            .used_half_open_permit
            .then(|| HalfOpenPermitGuard::new(breaker, result.half_open_round));
        ProviderPermit {
            allowed: result.allowed,
            used_half_open_permit: result.used_half_open_permit,
            _guard: guard,
        }
    }

    /// 记录供应商请求结果
    pub async fn record_result(
        &self,
        provider_id: &str,
        app_type: &AppType,
        used_half_open_permit: bool,
        success: bool,
        error_msg: Option<String>,
    ) -> Result<(), AppError> {
        // 1. 按应用独立获取熔断器配置
        let failure_threshold = match self.db.get_proxy_config_for_app(app_type).await {
            Ok(app_config) => app_config.circuit_failure_threshold,
            Err(_) => 5, // 默认值
        };

        // 2. 更新熔断器状态
        let breaker = self
            .get_or_create_circuit_breaker(app_type, provider_id)
            .await;

        if success {
            breaker.record_success(used_half_open_permit).await;
        } else {
            breaker.record_failure(used_half_open_permit).await;
        }

        // 3. 更新数据库健康状态（使用配置的阈值）
        self.db
            .update_provider_health_with_threshold(
                provider_id,
                app_type,
                success,
                error_msg.clone(),
                failure_threshold,
            )
            .await?;

        Ok(())
    }

    /// 重置熔断器（手动恢复）
    pub async fn reset_circuit_breaker(&self, circuit_key: &str) {
        let breakers = self.circuit_breakers.read().await;
        if let Some(breaker) = breakers.get(circuit_key) {
            breaker.reset().await;
        }
    }

    /// 重置指定供应商的熔断器
    pub async fn reset_provider_breaker(&self, provider_id: &str, app_type: &AppType) {
        let circuit_key = format!("{app_type}:{provider_id}");
        self.reset_circuit_breaker(&circuit_key).await;
    }

    /// 丢掉熔断器状态（`provider_id` 为 `None` 时丢掉这个应用的全部）。DB 里的健康状态被清掉
    /// 时调用：不丢的话卡片显示健康，路由却还在跳过它，直到熔断超时。
    pub async fn forget(&self, app_type: &AppType, provider_id: Option<&str>) {
        let mut breakers = self.circuit_breakers.write().await;
        match provider_id {
            Some(provider_id) => {
                breakers.remove(&format!("{app_type}:{provider_id}"));
            }
            None => {
                let prefix = format!("{app_type}:");
                breakers.retain(|key, _| !key.starts_with(&prefix));
            }
        }
    }

    /// 获取或创建熔断器（key 格式: "app_type:provider_id"）
    async fn get_or_create_circuit_breaker(
        &self,
        app_type: &AppType,
        provider_id: &str,
    ) -> Arc<CircuitBreaker> {
        let key = format!("{app_type}:{provider_id}");
        // 先尝试读锁获取
        {
            let breakers = self.circuit_breakers.read().await;
            if let Some(breaker) = breakers.get(&key) {
                return breaker.clone();
            }
        }

        // 如果不存在，获取写锁创建
        let mut breakers = self.circuit_breakers.write().await;

        // 双重检查，防止竞争条件
        if let Some(breaker) = breakers.get(&key) {
            return breaker.clone();
        }

        // 按应用独立读取熔断器配置
        let config = match self.db.get_proxy_config_for_app(app_type).await {
            Ok(app_config) => crate::proxy::circuit_breaker::CircuitBreakerConfig {
                failure_threshold: app_config.circuit_failure_threshold,
                success_threshold: app_config.circuit_success_threshold,
                timeout_seconds: app_config.circuit_timeout_seconds as u64,
                error_rate_threshold: app_config.circuit_error_rate_threshold,
                min_requests: app_config.circuit_min_requests,
            },
            Err(_) => crate::proxy::circuit_breaker::CircuitBreakerConfig::default(),
        };

        let breaker = Arc::new(CircuitBreaker::new(config).with_label(key.clone()));
        breakers.insert(key, breaker.clone());

        breaker
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::test_support::TempUserHome;
    use serde_json::json;
    use serial_test::serial;

    fn temp_home() -> TempUserHome {
        let home = TempUserHome::new();
        crate::settings::reload_settings().expect("reload settings");
        home
    }

    #[tokio::test]
    #[serial]
    async fn test_provider_router_creation() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());
        let router = ProviderRouter::new(db);

        let breaker = router
            .get_or_create_circuit_breaker(&AppType::Claude, "test")
            .await;
        assert!(breaker.allow_request().await.allowed);
    }

    #[tokio::test]
    #[serial]
    async fn test_failover_disabled_uses_current_provider() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());

        let provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        let provider_b =
            Provider::with_id("b".to_string(), "Provider B".to_string(), json!({}), None);

        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.save_provider(&AppType::Claude, &provider_b).unwrap();
        db.set_current_provider(&AppType::Claude, "a").unwrap();
        db.add_to_failover_queue(&AppType::Claude, "b").unwrap();

        let router = ProviderRouter::new(db.clone());
        let providers = router.select_providers(&AppType::Claude).await.unwrap();

        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].id, "a");
    }

    #[tokio::test]
    #[serial]
    async fn test_failover_enabled_uses_queue_order_ignoring_current() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());

        // 设置 sort_index 来控制顺序：b=1, a=2
        let mut provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        provider_a.sort_index = Some(2);
        let mut provider_b =
            Provider::with_id("b".to_string(), "Provider B".to_string(), json!({}), None);
        provider_b.sort_index = Some(1);

        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.save_provider(&AppType::Claude, &provider_b).unwrap();
        db.set_current_provider(&AppType::Claude, "a").unwrap();

        db.add_to_failover_queue(&AppType::Claude, "b").unwrap();
        db.add_to_failover_queue(&AppType::Claude, "a").unwrap();

        // 启用自动故障转移（使用新的 proxy_config API）
        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = ProviderRouter::new(db.clone());
        let providers = router.select_providers(&AppType::Claude).await.unwrap();

        assert_eq!(providers.len(), 2);
        // 故障转移开启时：仅按队列顺序选择（忽略当前供应商）
        assert_eq!(providers[0].id, "b");
        assert_eq!(providers[1].id, "a");
    }

    #[tokio::test]
    #[serial]
    async fn an_unreadable_queue_member_is_skipped_and_the_rest_still_serve() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());
        for id in ["a", "b"] {
            let provider = Provider::with_id(id.to_string(), id.to_string(), json!({}), None);
            db.save_provider(&AppType::Claude, &provider).unwrap();
            db.add_to_failover_queue(&AppType::Claude, id).unwrap();
        }
        db.conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE providers SET meta = '{' WHERE app_type = 'claude' AND id = 'a'",
                [],
            )
            .unwrap();
        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = ProviderRouter::new(db.clone());
        let providers = router.select_providers(&AppType::Claude).await.unwrap();

        let ids: Vec<&str> = providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["b"]);
    }

    #[tokio::test]
    #[serial]
    async fn test_failover_enabled_uses_queue_only_even_if_current_not_in_queue() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());

        let provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        let mut provider_b =
            Provider::with_id("b".to_string(), "Provider B".to_string(), json!({}), None);
        provider_b.sort_index = Some(1);

        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.save_provider(&AppType::Claude, &provider_b).unwrap();
        db.set_current_provider(&AppType::Claude, "a").unwrap();

        // 只把 b 加入故障转移队列（模拟“当前供应商不在队列里”的常见配置）
        db.add_to_failover_queue(&AppType::Claude, "b").unwrap();

        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = ProviderRouter::new(db.clone());
        let providers = router.select_providers(&AppType::Claude).await.unwrap();

        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].id, "b");
    }

    #[tokio::test]
    #[serial]
    async fn test_select_providers_does_not_consume_half_open_permit() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());

        let mut circuit_config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        circuit_config.circuit_failure_threshold = 1;
        circuit_config.circuit_timeout_seconds = 0;
        db.update_proxy_config_for_app(circuit_config)
            .await
            .unwrap();

        let provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        let provider_b =
            Provider::with_id("b".to_string(), "Provider B".to_string(), json!({}), None);

        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.save_provider(&AppType::Claude, &provider_b).unwrap();

        db.add_to_failover_queue(&AppType::Claude, "a").unwrap();
        db.add_to_failover_queue(&AppType::Claude, "b").unwrap();

        // 启用自动故障转移（使用新的 proxy_config API）
        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = ProviderRouter::new(db.clone());

        router
            .record_result(
                "b",
                &AppType::Claude,
                false,
                false,
                Some("fail".to_string()),
            )
            .await
            .unwrap();

        let providers = router.select_providers(&AppType::Claude).await.unwrap();
        assert_eq!(providers.len(), 2);

        assert!(
            router
                .allow_provider_request("b", &AppType::Claude)
                .await
                .allowed
        );
    }

    #[tokio::test]
    #[serial]
    async fn test_dropping_permit_frees_half_open_slot() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());

        // 配置熔断器：1 次失败即熔断，0 秒超时立即进入 HalfOpen
        let mut circuit_config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        circuit_config.circuit_failure_threshold = 1;
        circuit_config.circuit_timeout_seconds = 0;
        db.update_proxy_config_for_app(circuit_config)
            .await
            .unwrap();

        let provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.add_to_failover_queue(&AppType::Claude, "a").unwrap();

        // 启用自动故障转移
        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = ProviderRouter::new(db.clone());

        // 触发熔断：1 次失败
        router
            .record_result(
                "a",
                &AppType::Claude,
                false,
                false,
                Some("fail".to_string()),
            )
            .await
            .unwrap();

        // 第一次请求：获取 HalfOpen 探测名额
        let first = router.allow_provider_request("a", &AppType::Claude).await;
        assert!(first.allowed);
        assert!(first.used_half_open_permit);

        // 第二次请求应被拒绝（名额已被占用）
        let second = router.allow_provider_request("a", &AppType::Claude).await;
        assert!(!second.allowed);

        // 第一次请求结束（或被中途丢弃）：放行结果一 drop 就归还名额
        drop(first);

        // 第三次请求应被允许（名额已释放）
        let third = router.allow_provider_request("a", &AppType::Claude).await;
        assert!(third.allowed);
        assert!(third.used_half_open_permit);
    }

    /// 拿着探测名额的请求被中途丢弃（客户端断开取消了 future）也要归还名额，
    /// 否则这家一直停在 HalfOpen、所有请求都被拒绝，直到重启（#7206 / #9292）。
    #[tokio::test]
    #[serial]
    async fn test_cancelled_probe_returns_half_open_slot() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());
        // 1 次失败即熔断，0 秒超时立即进入 HalfOpen（Web 按应用存熔断配置）
        let mut circuit_config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        circuit_config.circuit_failure_threshold = 1;
        circuit_config.circuit_timeout_seconds = 0;
        db.update_proxy_config_for_app(circuit_config)
            .await
            .unwrap();
        let provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.add_to_failover_queue(&AppType::Claude, "a").unwrap();
        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = Arc::new(ProviderRouter::new(db.clone()));
        router
            .record_result(
                "a",
                &AppType::Claude,
                false,
                false,
                Some("fail".to_string()),
            )
            .await
            .unwrap();

        // 探测请求拿到名额后卡在上游，然后整个任务被取消，结果一直没记。
        let (acquired_tx, acquired_rx) = tokio::sync::oneshot::channel();
        let probe_router = router.clone();
        let probe = tokio::spawn(async move {
            let permit = probe_router
                .allow_provider_request("a", &AppType::Claude)
                .await;
            let _ = acquired_tx.send((permit.allowed, permit.used_half_open_permit));
            std::future::pending::<()>().await;
            drop(permit);
        });
        assert_eq!(acquired_rx.await.unwrap(), (true, true));
        assert!(
            !router
                .allow_provider_request("a", &AppType::Claude)
                .await
                .allowed
        );

        probe.abort();
        let _ = probe.await;

        let next = router.allow_provider_request("a", &AppType::Claude).await;
        assert!(next.allowed);
        assert!(next.used_half_open_permit);
    }

    /// 上一轮探测的放行结果晚到 drop，不能把新一轮正在进行的探测名额还掉，
    /// 否则同一轮会同时放出两个探测请求。
    #[tokio::test]
    #[serial]
    async fn test_stale_probe_permit_does_not_free_next_round_slot() {
        let _home = temp_home();
        let db = Arc::new(Database::memory().unwrap());
        // 1 次失败即熔断，0 秒超时立即进入 HalfOpen（Web 按应用存熔断配置）
        let mut circuit_config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        circuit_config.circuit_failure_threshold = 1;
        circuit_config.circuit_timeout_seconds = 0;
        db.update_proxy_config_for_app(circuit_config)
            .await
            .unwrap();
        let provider_a =
            Provider::with_id("a".to_string(), "Provider A".to_string(), json!({}), None);
        db.save_provider(&AppType::Claude, &provider_a).unwrap();
        db.add_to_failover_queue(&AppType::Claude, "a").unwrap();
        let mut config = db.get_proxy_config_for_app(&AppType::Claude).await.unwrap();
        config.auto_failover_enabled = true;
        db.update_proxy_config_for_app(config).await.unwrap();

        let router = ProviderRouter::new(db.clone());
        router
            .record_result(
                "a",
                &AppType::Claude,
                false,
                false,
                Some("fail".to_string()),
            )
            .await
            .unwrap();

        // A 拿到第一轮的名额，探测失败 → Open（A 的放行结果还没 drop）
        let a = router.allow_provider_request("a", &AppType::Claude).await;
        assert!(a.used_half_open_permit);
        router
            .record_result(
                "a",
                &AppType::Claude,
                false,
                false,
                Some("fail".to_string()),
            )
            .await
            .unwrap();

        // 超时为 0：B 立刻进入第二轮并拿到名额
        let b = router.allow_provider_request("a", &AppType::Claude).await;
        assert!(b.allowed);
        assert!(b.used_half_open_permit);

        // A 这时才 drop：只能作废自己那一轮的名额，B 的还占着
        drop(a);
        assert!(
            !router
                .allow_provider_request("a", &AppType::Claude)
                .await
                .allowed
        );

        drop(b);
        assert!(
            router
                .allow_provider_request("a", &AppType::Claude)
                .await
                .allowed
        );
    }
}
