//! WebDAV v2 sync protocol layer with DB compatibility subdirectories.
//!
//! Implements manifest-based synchronization on top of the HTTP transport
//! primitives in [`super::webdav`]. Artifact set: `db.sql` + `skills.zip`.

use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::process::Command;
use std::sync::OnceLock;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::tempdir;

use crate::error::AppError;
use crate::services::skill::{skill_state_read_guard, skill_state_write_guard};
use crate::services::sync_crypto;
use crate::services::webdav::{
    auth_from_credentials, build_remote_url, ensure_remote_directories, get_bytes, head_etag,
    path_segments, put_bytes, test_connection, WebDavAuth,
};
use crate::settings::{update_webdav_sync_status, WebDavSyncSettings, WebDavSyncStatus};

mod archive;

/// Content type for the manifest PUT. Some WebDAV servers (e.g. CSTCloud
/// Data Capsule) reject multi-line bodies sent as `application/json` with a
/// size-mismatch 500, while accepting the same bytes as a generic binary.
/// The bytes are unchanged, so readers of any version are unaffected.
const MANIFEST_CONTENT_TYPE: &str = "application/octet-stream";
use archive::{backup_current_skills, restore_skills_zip, zip_skills_ssot};

// ─── Protocol constants ──────────────────────────────────────

const PROTOCOL_FORMAT: &str = "cc-switch-webdav-sync";
const PROTOCOL_VERSION: u32 = 2;
const DB_COMPAT_VERSION: u32 = 6;
const LEGACY_DB_COMPAT_VERSION: u32 = 5;
const REMOTE_DB_SQL: &str = "db.sql";
const REMOTE_SKILLS_ZIP: &str = "skills.zip";
const REMOTE_MANIFEST: &str = "manifest.json";
const MAX_DEVICE_NAME_LEN: usize = 64;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_SYNC_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024;
/// Download size cap allowing for encryption framing overhead on top of [`MAX_SYNC_ARTIFACT_BYTES`].
const MAX_SYNC_DOWNLOAD_BYTES: usize =
    MAX_SYNC_ARTIFACT_BYTES as usize + sync_crypto::ENCRYPTION_OVERHEAD;

// ─── Transfer timeouts ──────────────────────────────────────

/// Floor of the overall timeout for large transfers (db.sql, skills.zip).
const TRANSFER_BASE_TIMEOUT_SECS: u64 = 300;
/// Slowest throughput the overall timeout still accommodates (16 KiB/s).
const TRANSFER_MIN_BYTES_PER_SEC: u64 = 16 * 1024;
/// A transfer that makes no progress for this long (waiting for response
/// headers, or between two body chunks) is treated as stalled.
pub(crate) const TRANSFER_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Overall timeout for transferring up to `len` bytes.
///
/// reqwest's request timeout covers the whole body, so a fixed 300 s cut off
/// healthy-but-slow downloads of large skills.zip archives mid-stream (#8428).
/// The budget now grows with the payload size; stalls are caught separately by
/// [`TRANSFER_IDLE_TIMEOUT`] where the transport can observe progress.
pub(crate) fn transfer_timeout(len: u64) -> std::time::Duration {
    std::time::Duration::from_secs(
        TRANSFER_BASE_TIMEOUT_SECS.saturating_add(len / TRANSFER_MIN_BYTES_PER_SEC),
    )
}

#[cfg(test)]
mod transfer_timeout_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn transfer_timeout_grows_with_payload_size() {
        assert_eq!(transfer_timeout(0), Duration::from_secs(300));
        // #8428: a ~90 MiB skills.zip took ~927 s at ~99 KiB/s; the budget must
        // cover it with room to spare instead of cutting off at 300 s.
        let skills_zip = transfer_timeout(94_218_061);
        assert!(skills_zip > Duration::from_secs(927 * 2), "{skills_zip:?}");
        assert!(transfer_timeout(MAX_SYNC_ARTIFACT_BYTES) > transfer_timeout(94_218_061));
    }
}

pub fn sync_mutex() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub async fn run_with_sync_lock<T, Fut>(operation: Fut) -> Result<T, AppError>
where
    Fut: Future<Output = Result<T, AppError>>,
{
    let _guard = sync_mutex().lock().await;
    operation.await
}

fn localized(key: &'static str, zh: impl Into<String>, en: impl Into<String>) -> AppError {
    AppError::localized(key, zh, en)
}

fn io_context_localized(
    _key: &'static str,
    zh: impl Into<String>,
    en: impl Into<String>,
    source: std::io::Error,
) -> AppError {
    let zh_msg = zh.into();
    let en_msg = en.into();
    AppError::IoContext {
        context: format!("{zh_msg} ({en_msg})"),
        source,
    }
}

// ─── Cloud-data encryption helpers ───────────────────────────

/// Seal an artifact before upload when an encryption key is configured.
///
/// Returns `(bytes, content_type)`. Encrypted payloads are opaque binary
/// (`application/octet-stream`) because the ciphertext no longer matches the
/// artifact's natural format; when no key is set the plaintext and its
/// original content type pass through unchanged.
fn encrypt_artifact_for_upload(
    plaintext: Vec<u8>,
    plaintext_content_type: &'static str,
    key: &str,
) -> Result<(Vec<u8>, &'static str), AppError> {
    let key = key.trim();
    if key.is_empty() {
        return Ok((plaintext, plaintext_content_type));
    }
    let sealed = sync_crypto::encrypt(&plaintext, key)
        .map_err(|e| AppError::Config(format!("Encryption failed: {e}")))?;
    Ok((sealed, "application/octet-stream"))
}

/// Open a downloaded artifact when it is encrypted.
///
/// Encrypted artifacts are detected by their header, so plaintext artifacts
/// from older/other clients are returned unchanged. An encrypted artifact
/// without a configured key is a hard error rather than a silent mismatch,
/// since the caller could not verify or apply it anyway.
fn decrypt_artifact_from_download(
    bytes: Vec<u8>,
    key: &str,
    artifact_name: &str,
) -> Result<Vec<u8>, AppError> {
    if !sync_crypto::is_encrypted(&bytes) {
        return Ok(bytes);
    }
    let key = key.trim();
    if key.is_empty() {
        return Err(localized(
            "sync.encryption.missing_key",
            format!(
                "远端 artifact {artifact_name} 已加密，但未配置加密密钥。请在同步设置中填写云数据加密密钥。"
            ),
            format!(
                "Remote artifact {artifact_name} is encrypted but no encryption key is configured. Set the cloud data encryption key in sync settings."
            ),
        ));
    }
    sync_crypto::decrypt(&bytes, key)
        .map_err(|e| AppError::Config(format!("Decryption of {artifact_name} failed: {e}")))
}

/// Result of inspecting a remote manifest's encryption metadata against this device's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteEncryptionStatus {
    Unencrypted,
    Matched,
    MissingKey,
    KeyMismatch,
    UnsupportedVersion(u32),
    Malformed,
}

impl RemoteEncryptionStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unencrypted => "none",
            Self::Matched => "matched",
            Self::MissingKey => "missing_key",
            Self::KeyMismatch => "key_mismatch",
            Self::UnsupportedVersion(_) => "unsupported_version",
            Self::Malformed => "malformed",
        }
    }
}

/// Inspect whether the remote manifest is encrypted and whether `local_key` matches it.
fn inspect_remote_encryption(
    remote_manifest: Option<&SyncManifest>,
    local_key: &str,
) -> RemoteEncryptionStatus {
    let Some(enc) = remote_manifest.and_then(|m| m.encryption.as_ref()) else {
        return RemoteEncryptionStatus::Unencrypted;
    };

    if enc.version != sync_crypto::FORMAT_VERSION {
        return RemoteEncryptionStatus::UnsupportedVersion(enc.version);
    }

    let key = local_key.trim();
    if key.is_empty() {
        return RemoteEncryptionStatus::MissingKey;
    }

    match sync_crypto::verify_key_check(key, enc.version, &enc.salt, &enc.key_check) {
        sync_crypto::KeyCheckResult::Matched => RemoteEncryptionStatus::Matched,
        sync_crypto::KeyCheckResult::Mismatched => RemoteEncryptionStatus::KeyMismatch,
        sync_crypto::KeyCheckResult::UnsupportedVersion => {
            RemoteEncryptionStatus::UnsupportedVersion(enc.version)
        }
        sync_crypto::KeyCheckResult::MalformedMetadata => RemoteEncryptionStatus::Malformed,
    }
}

/// Guard uploads so a device without the encryption key (or with a mismatched key)
/// cannot silently overwrite an encrypted remote snapshot.
///
/// - Mismatched keys and unsupported/malformed encryption metadata are always refused.
/// - Downgrading an encrypted remote back to plaintext (`MissingKey`) is only allowed
///   when `allow_plaintext_overwrite` is explicitly `true` (never in auto-sync).
fn validate_upload_against_remote_encryption(
    remote_manifest: Option<&SyncManifest>,
    local_key: &str,
    allow_plaintext_overwrite: bool,
) -> Result<(), AppError> {
    match inspect_remote_encryption(remote_manifest, local_key) {
        RemoteEncryptionStatus::Unencrypted | RemoteEncryptionStatus::Matched => Ok(()),
        RemoteEncryptionStatus::MissingKey => {
            if allow_plaintext_overwrite {
                Ok(())
            } else {
                Err(localized(
                    "sync.encryption.remote_encrypted_missing_key",
                    "远端同步数据已加密，但当前设备未配置加密密钥，已阻止明文覆盖。请填写与其他设备一致的云数据加密密钥后再上传。",
                    "Remote sync data is encrypted, but this device has no encryption key configured. Enter the same Cloud Data Encryption Key used on your other devices before uploading.",
                ))
            }
        }
        RemoteEncryptionStatus::KeyMismatch => Err(localized(
            "sync.encryption.key_mismatch",
            "当前设备的云数据加密密钥与远端不匹配，已阻止上传。请填写与其他设备一致的云数据加密密钥。",
            "This device's Cloud Data Encryption Key does not match the encrypted remote snapshot. Enter the same key used on your other devices before uploading.",
        )),
        RemoteEncryptionStatus::UnsupportedVersion(version) => Err(localized(
            "sync.encryption.unsupported_version",
            format!("远端同步数据使用了不受支持的加密格式 (v{version})，请升级 CC Switch 后重试。"),
            format!("Remote sync data uses an unsupported encryption format (v{version}). Upgrade CC Switch and try again."),
        )),
        RemoteEncryptionStatus::Malformed => Err(localized(
            "sync.encryption.invalid_metadata",
            "远端 manifest 中的加密校验信息无效，已阻止上传。",
            "Remote manifest contains invalid encryption metadata; upload refused.",
        )),
    }
}

/// Fail-fast check on download before fetching potentially large artifacts.
fn validate_download_against_remote_encryption(
    remote_manifest: &SyncManifest,
    local_key: &str,
) -> Result<(), AppError> {
    match inspect_remote_encryption(Some(remote_manifest), local_key) {
        RemoteEncryptionStatus::Unencrypted | RemoteEncryptionStatus::Matched => Ok(()),
        RemoteEncryptionStatus::MissingKey => Err(localized(
            "sync.encryption.missing_key",
            "远端同步数据已加密，但当前设备未配置加密密钥。请在同步设置中填写云数据加密密钥。",
            "Remote sync data is encrypted, but no encryption key is configured. Set the Cloud Data Encryption Key in sync settings.",
        )),
        RemoteEncryptionStatus::KeyMismatch => Err(localized(
            "sync.encryption.download_key_mismatch",
            "当前设备的云数据加密密钥与远端不匹配，无法解密。请检查密钥是否与其他设备一致。",
            "This device's Cloud Data Encryption Key does not match the remote snapshot. Check that it matches your other devices.",
        )),
        RemoteEncryptionStatus::UnsupportedVersion(version) => Err(localized(
            "sync.encryption.unsupported_version",
            format!("远端同步数据使用了不受支持的加密格式 (v{version})，请升级 CC Switch 后重试。"),
            format!("Remote sync data uses an unsupported encryption format (v{version}). Upgrade CC Switch and try again."),
        )),
        RemoteEncryptionStatus::Malformed => Err(localized(
            "sync.encryption.invalid_metadata",
            "远端 manifest 中的加密校验信息无效，无法解密。",
            "Remote manifest contains invalid encryption metadata.",
        )),
    }
}

// ─── Types ───────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct SyncEncryptionMeta {
    version: u32,
    salt: String,
    key_check: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncManifest {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    db_compat_version: Option<u32>,
    device_name: String,
    created_at: String,
    artifacts: BTreeMap<String, ArtifactMeta>,
    snapshot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encryption: Option<SyncEncryptionMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArtifactMeta {
    sha256: String,
    size: u64,
}

struct LocalSnapshot {
    db_sql: Vec<u8>,
    skills_zip: Vec<u8>,
    manifest_bytes: Vec<u8>,
    manifest_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteLayout {
    Current,
    Legacy,
}

impl RemoteLayout {
    fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Legacy => "legacy",
        }
    }
}

struct RemoteSnapshot {
    layout: RemoteLayout,
    manifest: SyncManifest,
    manifest_bytes: Vec<u8>,
    manifest_etag: Option<String>,
}

// ─── Public API ──────────────────────────────────────────────

/// Check WebDAV connectivity and ensure remote directory structure.
pub async fn check_connection(settings: &WebDavSyncSettings) -> Result<(), AppError> {
    settings.validate()?;
    let auth = auth_for(settings);
    test_connection(&settings.base_url, &auth).await?;
    let dir_segs = remote_dir_segments(settings, RemoteLayout::Current);
    ensure_remote_directories(&settings.base_url, &dir_segs, &auth).await?;
    Ok(())
}

/// Upload local snapshot (db + skills) to remote.
///
/// `allow_plaintext_overwrite` 只在用户手动确认后为真：允许没配加密口令的本机用明文覆盖
/// 远端的加密快照。自动同步永远传 `false`。
pub async fn upload(
    db: &crate::database::Database,
    settings: &mut WebDavSyncSettings,
    allow_plaintext_overwrite: bool,
) -> Result<Value, AppError> {
    settings.validate()?;
    let auth = auth_for(settings);
    let enc_key = settings.encryption_key.trim().to_string();

    // Check existing remote manifest before writing anything so a device without
    // the key (or with a mismatched key) never overwrites an encrypted snapshot.
    let existing_remote = fetch_remote_snapshot(settings, &auth, RemoteLayout::Current).await?;
    validate_upload_against_remote_encryption(
        existing_remote.as_ref().map(|s| &s.manifest),
        &enc_key,
        allow_plaintext_overwrite,
    )?;

    let dir_segs = remote_dir_segments(settings, RemoteLayout::Current);
    ensure_remote_directories(&settings.base_url, &dir_segs, &auth).await?;

    let snapshot = build_local_snapshot(db, &enc_key)?;

    // Optionally encrypt artifacts before upload (content type becomes opaque
    // binary when encryption is active).
    let (db_bytes, db_mime) =
        encrypt_artifact_for_upload(snapshot.db_sql, "application/sql", &enc_key)?;
    let (skills_bytes, skills_mime) =
        encrypt_artifact_for_upload(snapshot.skills_zip, "application/zip", &enc_key)?;

    // Upload order: artifacts first, manifest last (best-effort consistency)
    let db_url = remote_file_url(settings, RemoteLayout::Current, REMOTE_DB_SQL)?;
    put_bytes(&db_url, &auth, db_bytes, db_mime).await?;

    let skills_url = remote_file_url(settings, RemoteLayout::Current, REMOTE_SKILLS_ZIP)?;
    put_bytes(&skills_url, &auth, skills_bytes, skills_mime).await?;

    let manifest_url = remote_file_url(settings, RemoteLayout::Current, REMOTE_MANIFEST)?;
    put_bytes(
        &manifest_url,
        &auth,
        snapshot.manifest_bytes,
        MANIFEST_CONTENT_TYPE,
    )
    .await?;

    // Fetch etag (best-effort, don't fail the upload)
    let etag = match head_etag(&manifest_url, &auth).await {
        Ok(e) => e,
        Err(e) => {
            log::debug!("[WebDAV] Failed to fetch ETag after upload: {e}");
            None
        }
    };

    let _persisted = persist_sync_success_best_effort(
        settings,
        snapshot.manifest_hash,
        etag,
        persist_sync_success,
    );
    Ok(serde_json::json!({ "status": "uploaded" }))
}

/// Download remote snapshot and apply to local database + skills.
pub async fn download(
    db: &crate::database::Database,
    settings: &mut WebDavSyncSettings,
) -> Result<Value, AppError> {
    settings.validate()?;
    let auth = auth_for(settings);
    let snapshot = find_remote_snapshot(settings, &auth)
        .await?
        .ok_or_else(|| {
            localized(
                "webdav.sync.remote_empty",
                "远端没有可下载的同步数据",
                "No downloadable sync data found on the remote.",
            )
        })?;

    validate_manifest_compat(&snapshot.manifest, snapshot.layout)?;
    validate_download_against_remote_encryption(
        &snapshot.manifest,
        settings.encryption_key.trim(),
    )?;

    // Download and verify artifacts
    let db_sql = download_and_verify(
        settings,
        &auth,
        snapshot.layout,
        REMOTE_DB_SQL,
        &snapshot.manifest.artifacts,
    )
    .await?;
    let skills_zip = download_and_verify(
        settings,
        &auth,
        snapshot.layout,
        REMOTE_SKILLS_ZIP,
        &snapshot.manifest.artifacts,
    )
    .await?;

    // Apply snapshot
    apply_snapshot(db, &db_sql, &skills_zip)?;

    let manifest_hash = sha256_hex(&snapshot.manifest_bytes);
    let _persisted = persist_sync_success_best_effort(
        settings,
        manifest_hash,
        snapshot.manifest_etag,
        persist_sync_success,
    );
    Ok(serde_json::json!({
        "status": "downloaded",
        "sourceLayout": snapshot.layout.as_str(),
        "sourcePath": remote_dir_display(settings, snapshot.layout),
    }))
}

/// Fetch remote manifest info without downloading artifacts.
pub async fn fetch_remote_info(settings: &WebDavSyncSettings) -> Result<Option<Value>, AppError> {
    settings.validate()?;
    let auth = auth_for(settings);
    let Some(snapshot) = find_remote_snapshot(settings, &auth).await? else {
        return Ok(None);
    };
    let compatible = validate_manifest_compat(&snapshot.manifest, snapshot.layout).is_ok();
    let db_compat_version = effective_db_compat_version(&snapshot.manifest, snapshot.layout);
    let encryption_status =
        inspect_remote_encryption(Some(&snapshot.manifest), settings.encryption_key.trim());

    let payload = serde_json::json!({
        "deviceName": snapshot.manifest.device_name,
        "createdAt": snapshot.manifest.created_at,
        "snapshotId": snapshot.manifest.snapshot_id,
        "version": snapshot.manifest.version,
        "protocolVersion": snapshot.manifest.version,
        "dbCompatVersion": db_compat_version,
        "compatible": compatible,
        "artifacts": snapshot.manifest.artifacts.keys().collect::<Vec<_>>(),
        "layout": snapshot.layout.as_str(),
        "remotePath": remote_dir_display(settings, snapshot.layout),
        "encrypted": snapshot.manifest.encryption.is_some(),
        "encryptionStatus": encryption_status.as_str(),
    });

    Ok(Some(payload))
}

// ─── Sync status persistence (I3: deduplicated) ─────────────

fn persist_sync_success(
    settings: &mut WebDavSyncSettings,
    manifest_hash: String,
    etag: Option<String>,
) -> Result<(), AppError> {
    let status = WebDavSyncStatus {
        last_sync_at: Some(Utc::now().timestamp()),
        last_error: None,
        last_error_source: None,
        last_local_manifest_hash: Some(manifest_hash.clone()),
        last_remote_manifest_hash: Some(manifest_hash),
        last_remote_etag: etag,
    };
    settings.status = status.clone();
    update_webdav_sync_status(status)
}

fn persist_sync_success_best_effort<F>(
    settings: &mut WebDavSyncSettings,
    manifest_hash: String,
    etag: Option<String>,
    persist_fn: F,
) -> bool
where
    F: FnOnce(&mut WebDavSyncSettings, String, Option<String>) -> Result<(), AppError>,
{
    match persist_fn(settings, manifest_hash, etag) {
        Ok(()) => true,
        Err(err) => {
            log::warn!("[WebDAV] Persist sync status failed, keep operation success: {err}");
            false
        }
    }
}

// ─── Snapshot building ───────────────────────────────────────

fn build_local_snapshot(
    db: &crate::database::Database,
    encryption_key: &str,
) -> Result<LocalSnapshot, AppError> {
    let _skill_state_guard = skill_state_read_guard();

    // Export database to SQL string
    let sql_string = db.export_sql_string_for_sync()?;
    let db_sql = sql_string.into_bytes();

    // Pack skills into deterministic ZIP
    let tmp = tempdir().map_err(|e| {
        io_context_localized(
            "webdav.sync.snapshot_tmpdir_failed",
            "创建 WebDAV 快照临时目录失败",
            "Failed to create temporary directory for WebDAV snapshot",
            e,
        )
    })?;
    let skills_zip_path = tmp.path().join(REMOTE_SKILLS_ZIP);
    zip_skills_ssot(&skills_zip_path)?;
    let skills_zip = fs::read(&skills_zip_path).map_err(|e| AppError::io(&skills_zip_path, e))?;

    // Build artifact map and compute hashes
    let mut artifacts = BTreeMap::new();
    artifacts.insert(
        REMOTE_DB_SQL.to_string(),
        ArtifactMeta {
            sha256: sha256_hex(&db_sql),
            size: db_sql.len() as u64,
        },
    );
    artifacts.insert(
        REMOTE_SKILLS_ZIP.to_string(),
        ArtifactMeta {
            sha256: sha256_hex(&skills_zip),
            size: skills_zip.len() as u64,
        },
    );

    let encryption_key = encryption_key.trim();
    let encryption = if encryption_key.is_empty() {
        None
    } else {
        let (salt, key_check) = sync_crypto::compute_key_check(encryption_key).map_err(|e| {
            AppError::Config(format!("Failed to compute encryption key check: {e}"))
        })?;
        Some(SyncEncryptionMeta {
            version: sync_crypto::FORMAT_VERSION,
            salt,
            key_check,
        })
    };

    let snapshot_id = compute_snapshot_id(&artifacts);
    let manifest = SyncManifest {
        format: PROTOCOL_FORMAT.to_string(),
        version: PROTOCOL_VERSION,
        db_compat_version: Some(DB_COMPAT_VERSION),
        device_name: detect_system_device_name().unwrap_or_else(|| "Unknown Device".to_string()),
        created_at: Utc::now().to_rfc3339(),
        artifacts,
        snapshot_id,
        encryption,
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| AppError::JsonSerialize { source: e })?;
    let manifest_hash = sha256_hex(&manifest_bytes);

    Ok(LocalSnapshot {
        db_sql,
        skills_zip,
        manifest_bytes,
        manifest_hash,
    })
}

/// Compute a deterministic snapshot identity from artifact hashes.
///
/// BTreeMap iteration order is sorted by key, ensuring stability.
fn compute_snapshot_id(artifacts: &BTreeMap<String, ArtifactMeta>) -> String {
    let parts: Vec<String> = artifacts
        .iter()
        .map(|(name, meta)| format!("{}:{}", name, meta.sha256))
        .collect();
    sha256_hex(parts.join("|").as_bytes())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn detect_system_device_name() -> Option<String> {
    let env_name = ["CC_SWITCH_DEVICE_NAME", "COMPUTERNAME", "HOSTNAME"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find_map(|value| normalize_device_name(&value));

    if env_name.is_some() {
        return env_name;
    }

    let output = Command::new("hostname").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let hostname = String::from_utf8(output.stdout).ok()?;
    normalize_device_name(&hostname)
}

fn normalize_device_name(raw: &str) -> Option<String> {
    let compact = raw
        .chars()
        .fold(String::with_capacity(raw.len()), |mut acc, ch| {
            if ch.is_whitespace() {
                acc.push(' ');
            } else if !ch.is_control() {
                acc.push(ch);
            }
            acc
        });
    let normalized = compact.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return None;
    }

    let limited = trimmed
        .chars()
        .take(MAX_DEVICE_NAME_LEN)
        .collect::<String>();
    if limited.is_empty() {
        None
    } else {
        Some(limited)
    }
}

fn effective_db_compat_version(manifest: &SyncManifest, layout: RemoteLayout) -> Option<u32> {
    manifest
        .db_compat_version
        .or_else(|| (layout == RemoteLayout::Legacy).then_some(LEGACY_DB_COMPAT_VERSION))
}

fn validate_manifest_compat(manifest: &SyncManifest, layout: RemoteLayout) -> Result<(), AppError> {
    if manifest.format != PROTOCOL_FORMAT {
        return Err(localized(
            "webdav.sync.manifest_format_incompatible",
            format!("远端 manifest 格式不兼容: {}", manifest.format),
            format!(
                "Remote manifest format is incompatible: {}",
                manifest.format
            ),
        ));
    }
    if manifest.version != PROTOCOL_VERSION {
        return Err(localized(
            "webdav.sync.manifest_version_incompatible",
            format!(
                "远端 manifest 协议版本不兼容: v{} (本地 v{PROTOCOL_VERSION})",
                manifest.version
            ),
            format!(
                "Remote manifest protocol version is incompatible: v{} (local v{PROTOCOL_VERSION})",
                manifest.version
            ),
        ));
    }
    let Some(db_compat_version) = effective_db_compat_version(manifest, layout) else {
        return Err(localized(
            "webdav.sync.manifest_db_version_missing",
            "远端 manifest 缺少数据库兼容版本",
            "Remote manifest is missing the database compatibility version.",
        ));
    };
    match layout {
        RemoteLayout::Current if db_compat_version != DB_COMPAT_VERSION => {
            return Err(localized(
                "webdav.sync.manifest_db_version_incompatible",
                format!(
                    "远端数据库快照版本不兼容: db-v{db_compat_version} (本地 db-v{DB_COMPAT_VERSION})"
                ),
                format!(
                    "Remote database snapshot version is incompatible: db-v{db_compat_version} (local db-v{DB_COMPAT_VERSION})"
                ),
            ));
        }
        RemoteLayout::Legacy if db_compat_version > DB_COMPAT_VERSION => {
            return Err(localized(
                "webdav.sync.manifest_db_version_incompatible",
                format!(
                    "远端数据库快照版本不兼容: db-v{db_compat_version} (本地最高支持 db-v{DB_COMPAT_VERSION})"
                ),
                format!(
                    "Remote database snapshot version is incompatible: db-v{db_compat_version} (local supports up to db-v{DB_COMPAT_VERSION})"
                ),
            ));
        }
        _ => {}
    }
    Ok(())
}

async fn find_remote_snapshot(
    settings: &WebDavSyncSettings,
    auth: &WebDavAuth,
) -> Result<Option<RemoteSnapshot>, AppError> {
    if let Some(snapshot) = fetch_remote_snapshot(settings, auth, RemoteLayout::Current).await? {
        return Ok(Some(snapshot));
    }
    fetch_remote_snapshot(settings, auth, RemoteLayout::Legacy).await
}

async fn fetch_remote_snapshot(
    settings: &WebDavSyncSettings,
    auth: &WebDavAuth,
    layout: RemoteLayout,
) -> Result<Option<RemoteSnapshot>, AppError> {
    let manifest_url = remote_file_url(settings, layout, REMOTE_MANIFEST)?;
    let Some((manifest_bytes, manifest_etag)) =
        get_bytes(&manifest_url, auth, MAX_MANIFEST_BYTES).await?
    else {
        return Ok(None);
    };

    let manifest: SyncManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|e| AppError::Json {
            path: REMOTE_MANIFEST.to_string(),
            source: e,
        })?;

    Ok(Some(RemoteSnapshot {
        layout,
        manifest,
        manifest_bytes,
        manifest_etag,
    }))
}

// ─── Download & verify ───────────────────────────────────────

async fn download_and_verify(
    settings: &WebDavSyncSettings,
    auth: &WebDavAuth,
    layout: RemoteLayout,
    artifact_name: &str,
    artifacts: &BTreeMap<String, ArtifactMeta>,
) -> Result<Vec<u8>, AppError> {
    let meta = artifacts.get(artifact_name).ok_or_else(|| {
        localized(
            "webdav.sync.manifest_missing_artifact",
            format!("manifest 中缺少 artifact: {artifact_name}"),
            format!("Manifest missing artifact: {artifact_name}"),
        )
    })?;
    validate_artifact_size_limit(artifact_name, meta.size)?;

    let url = remote_file_url(settings, layout, artifact_name)?;
    let (bytes, _) = get_bytes(&url, auth, MAX_SYNC_DOWNLOAD_BYTES)
        .await?
        .ok_or_else(|| {
            localized(
                "webdav.sync.remote_missing_artifact",
                format!("远端缺少 artifact 文件: {artifact_name}"),
                format!("Remote artifact file missing: {artifact_name}"),
            )
        })?;

    // Decrypt if encrypted and key is configured
    let bytes =
        decrypt_artifact_from_download(bytes, settings.encryption_key.trim(), artifact_name)?;

    // Quick size check before expensive hash
    if bytes.len() as u64 != meta.size {
        return Err(localized(
            "webdav.sync.artifact_size_mismatch",
            format!(
                "artifact {artifact_name} 大小不匹配 (expected: {}, got: {})",
                meta.size,
                bytes.len(),
            ),
            format!(
                "Artifact {artifact_name} size mismatch (expected: {}, got: {})",
                meta.size,
                bytes.len(),
            ),
        ));
    }

    let actual_hash = sha256_hex(&bytes);
    if actual_hash != meta.sha256 {
        return Err(localized(
            "webdav.sync.artifact_hash_mismatch",
            format!(
                "artifact {artifact_name} SHA256 校验失败 (expected: {}..., got: {}...)",
                meta.sha256.get(..8).unwrap_or(&meta.sha256),
                actual_hash.get(..8).unwrap_or(&actual_hash),
            ),
            format!(
                "Artifact {artifact_name} SHA256 verification failed (expected: {}..., got: {}...)",
                meta.sha256.get(..8).unwrap_or(&meta.sha256),
                actual_hash.get(..8).unwrap_or(&actual_hash),
            ),
        ));
    }
    Ok(bytes)
}

fn apply_snapshot(
    db: &crate::database::Database,
    db_sql: &[u8],
    skills_zip: &[u8],
) -> Result<(), AppError> {
    let sql_str = std::str::from_utf8(db_sql).map_err(|e| {
        localized(
            "webdav.sync.sql_not_utf8",
            format!("SQL 非 UTF-8: {e}"),
            format!("SQL is not valid UTF-8: {e}"),
        )
    })?;
    let _skill_state_guard = skill_state_write_guard();
    let skills_backup = backup_current_skills()?;

    // 先替换 skills，再导入数据库；若导入失败则回滚 skills，避免“半恢复”。
    restore_skills_zip(skills_zip)?;

    if let Err(db_err) = db.import_sql_string_for_sync(sql_str) {
        return Err(skills_backup.rollback_after_import_error(db_err));
    }

    Ok(())
}

// ─── Remote path helpers ─────────────────────────────────────

fn remote_dir_segments(settings: &WebDavSyncSettings, layout: RemoteLayout) -> Vec<String> {
    let mut segs = Vec::new();
    segs.extend(path_segments(&settings.remote_root).map(str::to_string));
    segs.push(format!("v{PROTOCOL_VERSION}"));
    if layout == RemoteLayout::Current {
        segs.push(format!("db-v{DB_COMPAT_VERSION}"));
    }
    segs.extend(path_segments(&settings.profile).map(str::to_string));
    segs
}

fn remote_file_url(
    settings: &WebDavSyncSettings,
    layout: RemoteLayout,
    file_name: &str,
) -> Result<String, AppError> {
    let mut segs = remote_dir_segments(settings, layout);
    segs.extend(path_segments(file_name).map(str::to_string));
    build_remote_url(&settings.base_url, &segs)
}

fn remote_dir_display(settings: &WebDavSyncSettings, layout: RemoteLayout) -> String {
    let segs = remote_dir_segments(settings, layout);
    format!("/{}", segs.join("/"))
}

fn auth_for(settings: &WebDavSyncSettings) -> WebDavAuth {
    auth_from_credentials(&settings.username, &settings.password)
}

fn validate_artifact_size_limit(artifact_name: &str, size: u64) -> Result<(), AppError> {
    if size > MAX_SYNC_ARTIFACT_BYTES {
        let max_mb = MAX_SYNC_ARTIFACT_BYTES / 1024 / 1024;
        return Err(localized(
            "webdav.sync.artifact_too_large",
            format!("artifact {artifact_name} 超过下载上限（{max_mb} MB）"),
            format!("Artifact {artifact_name} exceeds download limit ({max_mb} MB)"),
        ));
    }
    Ok(())
}

// ─── Tests ───────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::skill::SkillStorageLocation;
    use serial_test::serial;

    struct TestSkillHome {
        _dir: tempfile::TempDir,
        previous_home: Option<std::ffi::OsString>,
        previous_storage: SkillStorageLocation,
    }

    impl TestSkillHome {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let previous_home = std::env::var_os("CC_SWITCH_TEST_HOME");
            let previous_storage = crate::settings::get_skill_storage_location();
            std::env::set_var("CC_SWITCH_TEST_HOME", dir.path());
            crate::settings::set_skill_storage_location(SkillStorageLocation::CcSwitch).unwrap();
            Self {
                _dir: dir,
                previous_home,
                previous_storage,
            }
        }
    }

    impl Drop for TestSkillHome {
        fn drop(&mut self) {
            let _ = crate::settings::set_skill_storage_location(self.previous_storage);
            match self.previous_home.as_ref() {
                Some(value) => std::env::set_var("CC_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("CC_SWITCH_TEST_HOME"),
            }
        }
    }

    fn artifact(sha256: &str, size: u64) -> ArtifactMeta {
        ArtifactMeta {
            sha256: sha256.to_string(),
            size,
        }
    }

    #[test]
    fn snapshot_id_is_stable() {
        let mut artifacts = BTreeMap::new();
        artifacts.insert("db.sql".to_string(), artifact("abc123", 100));
        artifacts.insert("skills.zip".to_string(), artifact("def456", 200));

        let id1 = compute_snapshot_id(&artifacts);
        let id2 = compute_snapshot_id(&artifacts);
        assert_eq!(id1, id2);
    }

    #[test]
    #[serial]
    fn failed_database_import_rolls_back_skills() {
        let _home = TestSkillHome::new();
        let ssot = crate::services::skill::SkillService::get_ssot_dir().unwrap();
        let old_skill = ssot.join("old-skill");
        fs::create_dir_all(&old_skill).unwrap();
        fs::write(old_skill.join("SKILL.md"), "old").unwrap();

        fs::remove_dir_all(&old_skill).unwrap();
        let new_skill = ssot.join("new-skill");
        fs::create_dir_all(&new_skill).unwrap();
        fs::write(new_skill.join("SKILL.md"), "new").unwrap();
        let zip_dir = tempfile::tempdir().unwrap();
        let zip_path = zip_dir.path().join("skills.zip");
        zip_skills_ssot(&zip_path).unwrap();
        let replacement_zip = fs::read(zip_path).unwrap();

        fs::remove_dir_all(&new_skill).unwrap();
        fs::create_dir_all(&old_skill).unwrap();
        fs::write(old_skill.join("SKILL.md"), "old").unwrap();

        let db = crate::database::Database::memory().unwrap();
        assert!(apply_snapshot(&db, b"not a valid SQL export", &replacement_zip).is_err());
        assert!(old_skill.join("SKILL.md").exists());
        assert!(!new_skill.exists());
    }

    #[test]
    fn snapshot_id_changes_with_artifacts() {
        let mut a1 = BTreeMap::new();
        a1.insert("db.sql".to_string(), artifact("hash-a", 1));

        let mut a2 = BTreeMap::new();
        a2.insert("db.sql".to_string(), artifact("hash-b", 1));

        assert_ne!(compute_snapshot_id(&a1), compute_snapshot_id(&a2));
    }

    #[test]
    fn remote_dir_segments_uses_current_layout() {
        let settings = WebDavSyncSettings {
            remote_root: "cc-switch-sync".to_string(),
            profile: "default".to_string(),
            ..WebDavSyncSettings::default()
        };
        let segs = remote_dir_segments(&settings, RemoteLayout::Current);
        assert_eq!(segs, vec!["cc-switch-sync", "v2", "db-v6", "default"]);
    }

    #[test]
    fn remote_dir_segments_uses_legacy_layout() {
        let settings = WebDavSyncSettings {
            remote_root: "cc-switch-sync".to_string(),
            profile: "default".to_string(),
            ..WebDavSyncSettings::default()
        };
        let segs = remote_dir_segments(&settings, RemoteLayout::Legacy);
        assert_eq!(segs, vec!["cc-switch-sync", "v2", "default"]);
    }

    #[test]
    fn sha256_hex_is_correct() {
        let hash = sha256_hex(b"hello");
        assert_eq!(
            hash,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn persist_best_effort_returns_true_on_success() {
        let mut settings = WebDavSyncSettings::default();
        let ok = persist_sync_success_best_effort(
            &mut settings,
            "hash".to_string(),
            Some("etag".to_string()),
            |_settings, _hash, _etag| Ok(()),
        );
        assert!(ok);
    }

    #[test]
    fn persist_best_effort_returns_false_on_error() {
        let mut settings = WebDavSyncSettings::default();
        let ok = persist_sync_success_best_effort(
            &mut settings,
            "hash".to_string(),
            None,
            |_settings, _hash, _etag| Err(AppError::Config("boom".to_string())),
        );
        assert!(!ok);
    }

    fn manifest_with(format: &str, version: u32, db_compat_version: Option<u32>) -> SyncManifest {
        let mut artifacts = BTreeMap::new();
        artifacts.insert("db.sql".to_string(), artifact("abc", 1));
        artifacts.insert("skills.zip".to_string(), artifact("def", 2));
        SyncManifest {
            format: format.to_string(),
            version,
            db_compat_version,
            device_name: "My MacBook".to_string(),
            created_at: "2026-02-12T00:00:00Z".to_string(),
            artifacts,
            snapshot_id: "snap-1".to_string(),
            encryption: None,
        }
    }

    #[test]
    fn validate_manifest_compat_accepts_supported_manifest() {
        let manifest = manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, Some(DB_COMPAT_VERSION));
        assert!(validate_manifest_compat(&manifest, RemoteLayout::Current).is_ok());
    }

    #[test]
    fn validate_manifest_compat_rejects_wrong_format() {
        let manifest = manifest_with("other-format", PROTOCOL_VERSION, Some(DB_COMPAT_VERSION));
        assert!(validate_manifest_compat(&manifest, RemoteLayout::Current).is_err());
    }

    #[test]
    fn validate_manifest_compat_rejects_wrong_version() {
        let manifest = manifest_with(
            PROTOCOL_FORMAT,
            PROTOCOL_VERSION + 1,
            Some(DB_COMPAT_VERSION),
        );
        assert!(validate_manifest_compat(&manifest, RemoteLayout::Current).is_err());
    }

    #[test]
    fn validate_manifest_compat_accepts_legacy_manifest_without_db_compat() {
        let manifest = manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, None);
        assert!(validate_manifest_compat(&manifest, RemoteLayout::Legacy).is_ok());
    }

    #[test]
    fn validate_manifest_compat_rejects_current_manifest_with_wrong_db_compat() {
        let manifest = manifest_with(
            PROTOCOL_FORMAT,
            PROTOCOL_VERSION,
            Some(LEGACY_DB_COMPAT_VERSION),
        );
        assert!(validate_manifest_compat(&manifest, RemoteLayout::Current).is_err());
    }

    #[test]
    fn validate_manifest_compat_rejects_legacy_manifest_from_newer_db_generation() {
        let manifest = manifest_with(
            PROTOCOL_FORMAT,
            PROTOCOL_VERSION,
            Some(DB_COMPAT_VERSION + 1),
        );
        assert!(validate_manifest_compat(&manifest, RemoteLayout::Legacy).is_err());
    }

    #[test]
    fn effective_db_compat_version_defaults_legacy_layout_to_v5() {
        let manifest = manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, None);
        assert_eq!(
            effective_db_compat_version(&manifest, RemoteLayout::Legacy),
            Some(LEGACY_DB_COMPAT_VERSION)
        );
        assert_eq!(
            effective_db_compat_version(&manifest, RemoteLayout::Current),
            None
        );
    }

    #[test]
    fn normalize_device_name_returns_none_for_blank_input() {
        assert_eq!(normalize_device_name("   \n\t  "), None);
    }

    #[test]
    fn normalize_device_name_collapses_whitespace_and_drops_control_chars() {
        assert_eq!(
            normalize_device_name("  Mac\tBook \n Pro\u{0007} "),
            Some("Mac Book Pro".to_string())
        );
    }

    #[test]
    fn normalize_device_name_truncates_to_max_len() {
        let long = "a".repeat(80);
        assert_eq!(normalize_device_name(&long).map(|s| s.len()), Some(64));
    }

    #[test]
    fn manifest_serialization_uses_device_name_only() {
        let manifest = manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, Some(DB_COMPAT_VERSION));
        let value = serde_json::to_value(&manifest).expect("serialize manifest");
        assert!(
            value.get("deviceName").is_some(),
            "manifest should contain deviceName"
        );
        assert_eq!(
            value.get("dbCompatVersion").and_then(|v| v.as_u64()),
            Some(DB_COMPAT_VERSION as u64)
        );
        assert!(
            value.get("deviceId").is_none(),
            "manifest should not contain deviceId"
        );
    }

    #[test]
    fn validate_artifact_size_limit_rejects_oversized_artifacts() {
        let err = validate_artifact_size_limit("skills.zip", MAX_SYNC_ARTIFACT_BYTES + 1)
            .expect_err("artifact larger than limit should be rejected");
        assert!(
            err.to_string().contains("too large") || err.to_string().contains("超过"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn validate_artifact_size_limit_accepts_limit_boundary() {
        assert!(validate_artifact_size_limit("skills.zip", MAX_SYNC_ARTIFACT_BYTES).is_ok());
    }

    #[test]
    fn encrypt_artifact_passthrough_when_key_blank() {
        let (bytes, mime) =
            encrypt_artifact_for_upload(b"plain sql".to_vec(), "application/sql", "   ").unwrap();
        assert_eq!(bytes, b"plain sql");
        assert_eq!(mime, "application/sql");
        let opened = decrypt_artifact_from_download(bytes, "", "db.sql").unwrap();
        assert_eq!(opened, b"plain sql");
    }

    #[test]
    fn encrypt_and_decrypt_artifact_roundtrip() {
        let (bytes, mime) =
            encrypt_artifact_for_upload(b"secret sql".to_vec(), "application/sql", " my-key ")
                .unwrap();
        assert_eq!(mime, "application/octet-stream");
        assert!(sync_crypto::is_encrypted(&bytes));
        assert_ne!(bytes, b"secret sql");

        let opened = decrypt_artifact_from_download(bytes, "my-key", "db.sql").unwrap();
        assert_eq!(opened, b"secret sql");
    }

    #[test]
    fn decrypt_artifact_requires_key_when_encrypted() {
        let (bytes, _) =
            encrypt_artifact_for_upload(b"secret sql".to_vec(), "application/sql", "my-key")
                .unwrap();
        let err = decrypt_artifact_from_download(bytes, "", "db.sql").unwrap_err();
        assert!(
            err.to_string().contains("encryption key") || err.to_string().contains("加密密钥"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn decrypt_artifact_rejects_wrong_key() {
        let (bytes, _) =
            encrypt_artifact_for_upload(b"secret sql".to_vec(), "application/sql", "right-key")
                .unwrap();
        assert!(decrypt_artifact_from_download(bytes, "wrong-key", "db.sql").is_err());
    }

    fn encrypted_manifest(passphrase: &str) -> SyncManifest {
        let (salt, key_check) = sync_crypto::compute_key_check(passphrase).unwrap();
        let mut manifest =
            manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, Some(DB_COMPAT_VERSION));
        manifest.encryption = Some(SyncEncryptionMeta {
            version: sync_crypto::FORMAT_VERSION,
            salt,
            key_check,
        });
        manifest
    }

    #[test]
    fn manifest_omits_encryption_field_when_unencrypted() {
        let plain = manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, Some(DB_COMPAT_VERSION));
        let val = serde_json::to_value(&plain).unwrap();
        assert!(val.get("encryption").is_none());

        let enc = encrypted_manifest("my-key");
        let enc_val = serde_json::to_value(&enc).unwrap();
        assert_eq!(
            enc_val
                .pointer("/encryption/version")
                .and_then(|v| v.as_u64()),
            Some(sync_crypto::FORMAT_VERSION as u64)
        );
        assert!(enc_val.pointer("/encryption/salt").is_some());
        assert!(enc_val.pointer("/encryption/keyCheck").is_some());
        // manifest 只记盐和校验值，口令本身不进同步内容
        assert!(!serde_json::to_string(&enc).unwrap().contains("my-key"));
    }

    #[test]
    fn upload_guard_allows_unencrypted_or_empty_remote() {
        assert!(validate_upload_against_remote_encryption(None, "", false).is_ok());
        assert!(validate_upload_against_remote_encryption(None, "new-key", false).is_ok());

        let plain = manifest_with(PROTOCOL_FORMAT, PROTOCOL_VERSION, Some(DB_COMPAT_VERSION));
        assert!(validate_upload_against_remote_encryption(Some(&plain), "", false).is_ok());
        assert!(validate_upload_against_remote_encryption(Some(&plain), "new-key", false).is_ok());
    }

    #[test]
    fn upload_guard_blocks_plaintext_overwrite_unless_explicitly_confirmed() {
        let remote = encrypted_manifest("shared-key");

        // Auto-sync / unconfirmed upload without key is refused
        assert!(validate_upload_against_remote_encryption(Some(&remote), "", false).is_err());
        assert!(validate_upload_against_remote_encryption(Some(&remote), "   ", false).is_err());

        // Explicit manual confirmation allows going back to plaintext
        assert!(validate_upload_against_remote_encryption(Some(&remote), "", true).is_ok());
    }

    #[test]
    fn upload_guard_always_refuses_mismatched_key_even_when_flag_set() {
        let remote = encrypted_manifest("device-a-key");

        assert!(
            validate_upload_against_remote_encryption(Some(&remote), "device-a-key", false).is_ok()
        );
        assert!(
            validate_upload_against_remote_encryption(Some(&remote), "device-b-key", false)
                .is_err()
        );
        assert!(
            validate_upload_against_remote_encryption(Some(&remote), "device-b-key", true).is_err()
        );
    }

    #[test]
    fn upload_guard_refuses_unsupported_encryption_version() {
        let mut remote = encrypted_manifest("shared-key");
        remote.encryption.as_mut().unwrap().version = sync_crypto::FORMAT_VERSION + 1;

        assert!(
            validate_upload_against_remote_encryption(Some(&remote), "shared-key", false).is_err()
        );
        assert!(validate_upload_against_remote_encryption(Some(&remote), "", true).is_err());
    }

    #[test]
    fn download_guard_validates_key_before_fetching_artifacts() {
        let remote = encrypted_manifest("shared-key");
        assert!(validate_download_against_remote_encryption(&remote, "shared-key").is_ok());
        assert!(validate_download_against_remote_encryption(&remote, "").is_err());
        assert!(validate_download_against_remote_encryption(&remote, "wrong-key").is_err());
    }
}
