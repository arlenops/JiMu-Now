//! JiMu-API (`https://api.jimu88.com`) 账号登录、密钥拉取/创建与 Codex 一键应用服务。
//!
//! 会话凭据单独存放在 `~/.jimu-now/jimu-account.json`（Unix 下 0600 权限），
//! 不写入 SQLite 供应商数据库，避免数据库导出或备份泄露登录 Token。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::app_config::AppType;
use crate::codex_config::{extract_codex_api_key, extract_codex_base_url};
use crate::config::{atomic_write_private, get_app_config_dir};
use crate::error::AppError;
use crate::provider::Provider;
use crate::services::provider::{is_allowed_jimu_api_url, ProviderService};
use crate::store::AppState;

pub const JIMU_API_ORIGIN: &str = "https://api.jimu88.com";
const JIMU_API_BASE: &str = "https://api.jimu88.com/api/v1";
pub const JIMU_CODEX_BASE_URL: &str = "https://api.jimu88.com/v1";
pub const JIMU_PROVIDER_ID: &str = "jimu-api";
const SESSION_FILE: &str = "jimu-account.json";
const DEFAULT_CODEX_MODEL: &str = "gpt-5.4";
const DEFAULT_CODEX_REASONING_EFFORT: &str = "high";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const REFRESH_MARGIN_SECS: i64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuUser {
    pub id: i64,
    pub email: String,
    #[serde(default, alias = "user_name")]
    pub username: Option<String>,
    #[serde(default)]
    pub balance: f64,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuGroup {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub platform: String,
    #[serde(default, alias = "rate_multiplier")]
    pub rate_multiplier: Option<f64>,
    #[serde(default, alias = "subscription_type")]
    pub subscription_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuApiKeySummary {
    pub id: i64,
    pub name: String,
    pub key_masked: String,
    pub status: String,
    pub group_id: Option<i64>,
    pub group_name: Option<String>,
    pub platform: Option<String>,
    pub rate_multiplier: Option<f64>,
    pub quota: Option<f64>,
    pub quota_used: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedJimuKey {
    pub id: i64,
    pub name: String,
    pub key: String,
    pub group_id: Option<i64>,
    pub group_name: Option<String>,
    pub platform: Option<String>,
    pub rate_multiplier: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JimuAccountStatus {
    pub logged_in: bool,
    pub user: Option<JimuUser>,
    pub keys: Vec<JimuApiKeySummary>,
    pub groups: Vec<JimuGroup>,
    pub selected_key_id: Option<i64>,
    pub applied_key_id: Option<i64>,
    pub applied_key_masked: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JimuLoginResult {
    pub requires_2fa: bool,
    pub temp_token: Option<String>,
    pub user_email_masked: Option<String>,
    pub status: Option<JimuAccountStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredJimuKey {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    group_id: Option<i64>,
    #[serde(default)]
    group_name: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    rate_multiplier: Option<f64>,
    #[serde(default)]
    quota: Option<f64>,
    #[serde(default)]
    quota_used: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StoredJimuSession {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at: Option<i64>,
    #[serde(default)]
    user: Option<JimuUser>,
    #[serde(default)]
    selected_key_id: Option<i64>,
    #[serde(default)]
    cached_keys: Vec<StoredJimuKey>,
    #[serde(default)]
    cached_groups: Vec<JimuGroup>,
}

#[derive(Debug, Deserialize)]
struct RemoteEnvelope {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    data: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct RemoteAuthPayload {
    #[serde(default)]
    requires_2fa: bool,
    #[serde(default)]
    temp_token: Option<String>,
    #[serde(default)]
    user_email_masked: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    user: Option<RemoteUser>,
}

#[derive(Debug, Deserialize)]
struct RemoteUser {
    id: i64,
    #[serde(default)]
    email: String,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    balance: f64,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    role: Option<String>,
}

impl From<RemoteUser> for JimuUser {
    fn from(value: RemoteUser) -> Self {
        Self {
            id: value.id,
            email: value.email,
            username: value.username,
            balance: value.balance,
            status: value.status,
            role: value.role,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RemoteGroupNested {
    id: Option<i64>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    rate_multiplier: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct RemoteKeyItem {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    group_id: Option<i64>,
    #[serde(default)]
    group: Option<RemoteGroupNested>,
    #[serde(default)]
    quota: Option<f64>,
    #[serde(default)]
    quota_used: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RemoteKeysPage {
    Paged {
        #[serde(default)]
        items: Vec<RemoteKeyItem>,
    },
    List(Vec<RemoteKeyItem>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RemoteGroupsPayload {
    List(Vec<JimuGroup>),
    Paged {
        #[serde(default)]
        items: Vec<JimuGroup>,
    },
}

impl RemoteKeyItem {
    fn into_stored(self) -> StoredJimuKey {
        let group_id = self.group_id.or_else(|| self.group.as_ref().and_then(|g| g.id));
        let group_name = self.group.as_ref().and_then(|g| g.name.clone());
        let platform = self.group.as_ref().and_then(|g| g.platform.clone());
        let rate_multiplier = self.group.as_ref().and_then(|g| g.rate_multiplier);
        StoredJimuKey {
            id: self.id,
            name: self.name,
            key: self.key,
            status: self.status,
            group_id,
            group_name,
            platform,
            rate_multiplier,
            quota: self.quota,
            quota_used: self.quota_used,
        }
    }
}

impl StoredJimuKey {
    fn to_summary(&self) -> JimuApiKeySummary {
        JimuApiKeySummary {
            id: self.id,
            name: self.name.clone(),
            key_masked: mask_api_key(&self.key),
            status: self.status.clone(),
            group_id: self.group_id,
            group_name: self.group_name.clone(),
            platform: self.platform.clone(),
            rate_multiplier: self.rate_multiplier,
            quota: self.quota,
            quota_used: self.quota_used,
        }
    }
}

/// JiMu-API 账号会话管理器。
#[derive(Default)]
pub struct JimuAccountManager {
    op_lock: Mutex<()>,
}

impl JimuAccountManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// 获取 JiMu 账号状态及自动排序后的可用密钥清单。
    pub async fn get_status(
        &self,
        state: &AppState,
        refresh_remote: bool,
    ) -> Result<JimuAccountStatus, AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let Some(mut session) = load_session_from_path(&path)? else {
            let applied_key_masked = inspect_applied_jimu_key(state).await?;
            return Ok(JimuAccountStatus {
                logged_in: false,
                user: None,
                keys: Vec::new(),
                groups: Vec::new(),
                selected_key_id: None,
                applied_key_id: None,
                applied_key_masked: applied_key_masked.map(|k| mask_api_key(&k)),
            });
        };

        if refresh_remote {
            if let Err(err) = sync_remote_session(&path, &mut session).await {
                if !session_file_exists(&path) {
                    return Err(err);
                }
                log::warn!("刷新 JiMu 账号远端数据失败，将回退本地缓存: {err}");
            }
        }

        build_status_from_session(state, &session).await
    }

    /// 使用邮箱和密码登录 JiMu-API。
    pub async fn login(
        &self,
        state: &AppState,
        email: &str,
        password: &str,
    ) -> Result<JimuLoginResult, AppError> {
        let email = email.trim();
        if email.is_empty() || password.is_empty() {
            return Err(AppError::localized(
                "jimu.auth.empty_credentials",
                "请输入 JiMu 账号邮箱和密码",
                "Please enter your JiMu account email and password",
            ));
        }

        let _guard = self.op_lock.lock().await;
        let payload: RemoteAuthPayload = request_json(
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/auth/login"),
            None,
            Some(json!({
                "email": email,
                "password": password,
            })),
        )
        .await?;

        if payload.requires_2fa {
            return Ok(JimuLoginResult {
                requires_2fa: true,
                temp_token: payload.temp_token,
                user_email_masked: payload.user_email_masked,
                status: None,
            });
        }

        let path = default_session_path();
        let mut session = session_from_auth_payload(payload)?;
        save_session_to_path(&path, &session)?;
        if let Err(err) = sync_remote_session(&path, &mut session).await {
            log::warn!("JiMu 登录后首次同步密钥失败，已保留登录状态: {err}");
        }
        let status = build_status_from_session(state, &session).await?;
        Ok(JimuLoginResult {
            requires_2fa: false,
            temp_token: None,
            user_email_masked: None,
            status: Some(status),
        })
    }

    /// 完成 JiMu-API 两步验证登录。
    pub async fn login_2fa(
        &self,
        state: &AppState,
        temp_token: &str,
        totp_code: &str,
    ) -> Result<JimuAccountStatus, AppError> {
        let temp_token = temp_token.trim();
        let totp_code = totp_code.trim();
        if temp_token.is_empty() || totp_code.is_empty() {
            return Err(AppError::localized(
                "jimu.auth.empty_2fa",
                "请输入两步验证码",
                "Please enter the two-factor verification code",
            ));
        }

        let _guard = self.op_lock.lock().await;
        let payload: RemoteAuthPayload = request_json(
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/auth/login/2fa"),
            None,
            Some(json!({
                "temp_token": temp_token,
                "totp_code": totp_code,
            })),
        )
        .await?;

        let path = default_session_path();
        let mut session = session_from_auth_payload(payload)?;
        save_session_to_path(&path, &session)?;
        if let Err(err) = sync_remote_session(&path, &mut session).await {
            log::warn!("JiMu 2FA 登录后首次同步密钥失败，已保留登录状态: {err}");
        }
        build_status_from_session(state, &session).await
    }

    /// 退出 JiMu-API 登录并删除本地会话文件。
    pub async fn logout(&self) -> Result<(), AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        if let Some(session) = load_session_from_path(&path)? {
            if let Some(refresh_token) = session.refresh_token.as_deref() {
                let _: Result<Value, AppError> = request_json(
                    reqwest::Method::POST,
                    &format!("{JIMU_API_BASE}/auth/logout"),
                    Some(session.access_token.as_str()),
                    Some(json!({ "refresh_token": refresh_token })),
                )
                .await;
            }
        }
        clear_session_at_path(&path)
    }

    /// 在当前已登录 JiMu 账号下自动创建一个 Codex 可用 API Key。
    pub async fn create_key(
        &self,
        _state: &AppState,
        name: Option<String>,
        group_id: Option<i64>,
    ) -> Result<JimuApiKeySummary, AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;
        ensure_fresh_access_token(&path, &mut session).await?;

        let resolved_group_id = match group_id {
            Some(id) => Some(id),
            None => {
                let groups = fetch_groups_with_retry(&path, &mut session).await?;
                session.cached_groups = groups.clone();
                pick_preferred_openai_group(&groups).map(|g| g.id)
            }
        };

        let key_name = name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("JiMu_Now Codex")
            .to_string();

        let mut body = serde_json::Map::new();
        body.insert("name".to_string(), Value::String(key_name));
        if let Some(gid) = resolved_group_id {
            body.insert("group_id".to_string(), json!(gid));
        }

        let created: RemoteKeyItem = authorized_request_json(
            &path,
            &mut session,
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/keys"),
            Some(Value::Object(body)),
        )
        .await?;

        let stored = created.into_stored();
        let created_id = stored.id;
        let summary = stored.to_summary();

        if let Ok(keys) = fetch_keys_with_retry(&path, &mut session).await {
            session.cached_keys = keys;
        }
        if !session.cached_keys.iter().any(|k| k.id == created_id) {
            session.cached_keys.insert(0, stored);
        }
        session.selected_key_id = Some(created_id);
        save_session_to_path(&path, &session)?;

        Ok(summary)
    }

    /// 用指定 JiMu 密钥创建或更新 Codex 的 `JiMu-API` 供应商配置（不切换其他已启用供应商，由调用方触发切换）。
    pub async fn upsert_codex_provider(
        &self,
        state: &AppState,
        key_id: i64,
        model: Option<String>,
    ) -> Result<Provider, AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;

        let mut target_key = session.cached_keys.iter().find(|k| k.id == key_id).cloned();
        if target_key.as_ref().is_none_or(|k| k.key.trim().is_empty()) {
            let keys = fetch_keys_with_retry(&path, &mut session).await?;
            session.cached_keys = keys;
            target_key = session.cached_keys.iter().find(|k| k.id == key_id).cloned();
        }

        let target_key = target_key.ok_or_else(|| {
            AppError::localized(
                "jimu.key.not_found",
                "未在 JiMu 账号下找到该密钥，请刷新列表后重试",
                "API key was not found in your JiMu account; please refresh and retry",
            )
        })?;
        if target_key.key.trim().is_empty() {
            return Err(AppError::localized(
                "jimu.key.empty",
                "所选密钥内容为空，请在网页端或新建密钥后重试",
                "Selected API key is empty; please create a new key and retry",
            ));
        }

        let key_name = target_key.name.clone();
        let full_key = target_key.key.clone();
        let state_clone = state.clone();
        let saved = tokio::task::spawn_blocking(move || -> Result<Provider, AppError> {
            let existing = find_existing_jimu_provider(&state_clone)?;
            let target_id = existing
                .as_ref()
                .map(|p| p.id.clone())
                .unwrap_or_else(|| JIMU_PROVIDER_ID.to_string());

            let next_provider = build_jimu_codex_provider(
                &target_id,
                &full_key,
                &key_name,
                model.as_deref(),
                existing.as_ref(),
            )?;

            if existing.is_some() {
                ProviderService::update(
                    &state_clone,
                    AppType::Codex,
                    Some(&target_id),
                    next_provider,
                )?;
            } else {
                ProviderService::add(&state_clone, AppType::Codex, next_provider, false)?;
            }

            state_clone
                .db
                .get_provider_by_id(&target_id, &AppType::Codex)?
                .ok_or_else(|| AppError::Database("保存 JiMu-API 供应商后未能读回数据".into()))
        })
        .await
        .map_err(|e| AppError::Message(format!("写入 JiMu-API 供应商任务失败: {e}")))??;

        session.selected_key_id = Some(key_id);
        save_session_to_path(&path, &session)?;

        Ok(saved)
    }

    /// 根据密钥 ID 解析完整的 JiMu-API 密钥详情（跨所有分组，不限制平台，不写入 Codex 供应商）。
    pub async fn resolve_key_by_id(&self, key_id: i64) -> Result<ResolvedJimuKey, AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;

        let mut target = session
            .cached_keys
            .iter()
            .find(|k| k.id == key_id)
            .cloned();

        if target.as_ref().is_none_or(|k| k.key.trim().is_empty()) {
            let keys = fetch_keys_with_retry(&path, &mut session).await?;
            session.cached_keys = keys;
            let _ = save_session_to_path(&path, &session);
            target = session
                .cached_keys
                .iter()
                .find(|k| k.id == key_id)
                .cloned();
        }

        extract_resolved_jimu_key(target.as_ref(), key_id)
    }
}

fn extract_resolved_jimu_key(
    matched: Option<&StoredJimuKey>,
    key_id: i64,
) -> Result<ResolvedJimuKey, AppError> {
    let matched = matched
        .ok_or_else(|| AppError::Message(format!("未找到 ID 为 {key_id} 的 JiMu-API 密钥")))?;
    let raw_key = matched.key.trim().to_string();
    if raw_key.is_empty() {
        return Err(AppError::Message(format!(
            "密钥「{}」未返回有效密钥值",
            matched.name
        )));
    }

    Ok(ResolvedJimuKey {
        id: matched.id,
        name: matched.name.clone(),
        key: raw_key,
        group_id: matched.group_id,
        group_name: matched.group_name.clone(),
        platform: matched.platform.clone(),
        rate_multiplier: matched.rate_multiplier,
    })
}

fn default_session_path() -> PathBuf {
    get_app_config_dir().join(SESSION_FILE)
}

fn session_file_exists(path: &Path) -> bool {
    path.exists()
}

fn load_session_from_path(path: &Path) -> Result<Option<StoredJimuSession>, AppError> {
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(path).map_err(|e| AppError::io(path, e))?;
    match serde_json::from_str::<StoredJimuSession>(&content) {
        Ok(session) if !session.access_token.trim().is_empty() => Ok(Some(session)),
        Ok(_) => Ok(None),
        Err(e) => {
            log::warn!("JiMu 会话文件损坏，已重置: {e}");
            Ok(None)
        }
    }
}

fn save_session_to_path(path: &Path, session: &StoredJimuSession) -> Result<(), AppError> {
    let serialized = serde_json::to_vec_pretty(session)
        .map_err(|source| AppError::JsonSerialize { source })?;
    atomic_write_private(path, &serialized)
}

fn clear_session_at_path(path: &Path) -> Result<(), AppError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(AppError::io(path, err)),
    }
}

fn require_session(path: &Path) -> Result<StoredJimuSession, AppError> {
    load_session_from_path(path)?.ok_or_else(|| {
        AppError::localized(
            "jimu.auth.not_logged_in",
            "请先登录 JiMu-API 账号",
            "Please sign in to your JiMu-API account first",
        )
    })
}

fn session_from_auth_payload(payload: RemoteAuthPayload) -> Result<StoredJimuSession, AppError> {
    let access_token = payload
        .access_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AppError::localized(
                "jimu.auth.missing_token",
                "JiMu 服务未返回访问令牌",
                "JiMu server did not return an access token",
            )
        })?;
    let now = chrono::Utc::now().timestamp();
    let expires_at = payload
        .expires_in
        .filter(|secs| *secs > 0)
        .map(|secs| now + secs);
    Ok(StoredJimuSession {
        access_token,
        refresh_token: payload.refresh_token.filter(|s| !s.trim().is_empty()),
        expires_at,
        user: payload.user.map(Into::into),
        selected_key_id: None,
        cached_keys: Vec::new(),
        cached_groups: Vec::new(),
    })
}

async fn ensure_fresh_access_token(
    path: &Path,
    session: &mut StoredJimuSession,
) -> Result<(), AppError> {
    let now = chrono::Utc::now().timestamp();
    let needs_refresh = session
        .expires_at
        .is_some_and(|exp| exp <= now + REFRESH_MARGIN_SECS);
    if needs_refresh {
        refresh_session_token(path, session).await?;
    }
    Ok(())
}

async fn refresh_session_token(
    path: &Path,
    session: &mut StoredJimuSession,
) -> Result<(), AppError> {
    let Some(refresh_token) = session.refresh_token.clone() else {
        let _ = clear_session_at_path(path);
        return Err(AppError::localized(
            "jimu.auth.expired",
            "JiMu 登录已过期，请重新登录",
            "Your JiMu session has expired, please sign in again",
        ));
    };

    match request_json::<RemoteAuthPayload>(
        reqwest::Method::POST,
        &format!("{JIMU_API_BASE}/auth/refresh"),
        None,
        Some(json!({ "refresh_token": refresh_token })),
    )
    .await
    {
        Ok(payload) => {
            let next_access = payload
                .access_token
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::localized(
                        "jimu.auth.expired",
                        "JiMu 登录刷新失败，请重新登录",
                        "Failed to refresh JiMu session, please sign in again",
                    )
                })?;
            session.access_token = next_access;
            if let Some(rt) = payload.refresh_token.filter(|s| !s.trim().is_empty()) {
                session.refresh_token = Some(rt);
            }
            if let Some(exp) = payload.expires_in.filter(|secs| *secs > 0) {
                session.expires_at = Some(chrono::Utc::now().timestamp() + exp);
            }
            if let Some(user) = payload.user {
                session.user = Some(user.into());
            }
            save_session_to_path(path, session)?;
            Ok(())
        }
        Err(err) => {
            if matches!(err, AppError::HttpStatus { status: 401 | 403, .. }) {
                let _ = clear_session_at_path(path);
                return Err(AppError::localized(
                    "jimu.auth.expired",
                    "JiMu 登录已失效，请重新登录",
                    "Your JiMu session is no longer valid, please sign in again",
                ));
            }
            Err(err)
        }
    }
}

async fn sync_remote_session(path: &Path, session: &mut StoredJimuSession) -> Result<(), AppError> {
    ensure_fresh_access_token(path, session).await?;
    let user: RemoteUser = authorized_request_json(
        path,
        session,
        reqwest::Method::GET,
        &format!("{JIMU_API_BASE}/auth/me"),
        None,
    )
    .await?;
    session.user = Some(user.into());

    let keys = fetch_keys_with_retry(path, session).await?;
    session.cached_keys = keys;
    match fetch_groups_with_retry(path, session).await {
        Ok(groups) => session.cached_groups = groups,
        Err(err) => log::warn!("获取 JiMu 可用分组失败，保留现有分组缓存: {err}"),
    }
    save_session_to_path(path, session)?;
    Ok(())
}

async fn fetch_keys_with_retry(
    path: &Path,
    session: &mut StoredJimuSession,
) -> Result<Vec<StoredJimuKey>, AppError> {
    let page: RemoteKeysPage = authorized_request_json(
        path,
        session,
        reqwest::Method::GET,
        &format!("{JIMU_API_BASE}/keys?page=1&page_size=100"),
        None,
    )
    .await?;
    let items = match page {
        RemoteKeysPage::Paged { items } => items,
        RemoteKeysPage::List(items) => items,
    };
    let mut stored: Vec<StoredJimuKey> = items.into_iter().map(RemoteKeyItem::into_stored).collect();
    sort_keys_for_codex(&mut stored);
    Ok(stored)
}

async fn fetch_groups_with_retry(
    path: &Path,
    session: &mut StoredJimuSession,
) -> Result<Vec<JimuGroup>, AppError> {
    let payload: RemoteGroupsPayload = authorized_request_json(
        path,
        session,
        reqwest::Method::GET,
        &format!("{JIMU_API_BASE}/groups/available"),
        None,
    )
    .await?;
    Ok(match payload {
        RemoteGroupsPayload::List(items) => items,
        RemoteGroupsPayload::Paged { items } => items,
    })
}

async fn authorized_request_json<T: DeserializeOwned>(
    path: &Path,
    session: &mut StoredJimuSession,
    method: reqwest::Method,
    url: &str,
    body: Option<Value>,
) -> Result<T, AppError> {
    match request_json(method.clone(), url, Some(session.access_token.as_str()), body.clone()).await
    {
        Ok(res) => Ok(res),
        Err(AppError::HttpStatus { status: 401, .. }) => {
            refresh_session_token(path, session).await?;
            request_json(method, url, Some(session.access_token.as_str()), body).await
        }
        Err(err) => Err(err),
    }
}

async fn request_json<T: DeserializeOwned>(
    method: reqwest::Method,
    url: &str,
    bearer_token: Option<&str>,
    body: Option<Value>,
) -> Result<T, AppError> {
    let client = crate::proxy::http_client::get();
    let mut req = client
        .request(method, url)
        .timeout(REQUEST_TIMEOUT)
        .header(reqwest::header::ACCEPT, "application/json");
    if let Some(token) = bearer_token {
        req = req.bearer_auth(token);
    }
    if let Some(json_body) = body {
        req = req.json(&json_body);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Message(format!("请求 JiMu 服务失败: {e}")))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Message(format!("读取 JiMu 响应失败: {e}")))?;

    parse_sub2api_envelope(status, &text)
}

pub(crate) fn parse_sub2api_envelope<T: DeserializeOwned>(
    status: u16,
    body: &str,
) -> Result<T, AppError> {
    let parsed_value: Value = serde_json::from_str(body).map_err(|_| {
        if !(200..300).contains(&status) {
            AppError::HttpStatus {
                status,
                body: body.chars().take(240).collect(),
            }
        } else {
            AppError::Message("JiMu 返回了无法解析的数据格式".to_string())
        }
    })?;

    if let Ok(env) = serde_json::from_value::<RemoteEnvelope>(parsed_value.clone()) {
        if let Some(code) = env.code {
            if code != 0 || !(200..300).contains(&status) {
                let msg = env
                    .detail
                    .or(env.message)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("JiMu 接口错误 (HTTP {status}, code={code})"));
                return Err(if status == 401 || status == 403 {
                    AppError::HttpStatus { status, body: msg }
                } else {
                    AppError::Message(msg)
                });
            }
            if let Some(data) = env.data {
                return serde_json::from_value(data)
                    .map_err(|e| AppError::Message(format!("解析 JiMu 响应数据失败: {e}")));
            }
        }
    }

    if !(200..300).contains(&status) {
        let msg = parsed_value
            .get("detail")
            .or_else(|| parsed_value.get("message"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(AppError::HttpStatus { status, body: msg });
    }

    serde_json::from_value(parsed_value)
        .map_err(|e| AppError::Message(format!("解析 JiMu 响应失败: {e}")))
}

async fn inspect_applied_jimu_key(state: &AppState) -> Result<Option<String>, AppError> {
    let state_clone = state.clone();
    tokio::task::spawn_blocking(move || -> Result<Option<String>, AppError> {
        let Some(provider) = find_existing_jimu_provider(&state_clone)? else {
            return Ok(None);
        };
        let cfg_text = provider.settings_config.get("config").and_then(Value::as_str);
        Ok(extract_codex_api_key(
            provider.settings_config.get("auth"),
            cfg_text,
        ))
    })
    .await
    .map_err(|e| AppError::Message(format!("读取本地 JiMu 配置失败: {e}")))?
}

fn find_existing_jimu_provider(state: &AppState) -> Result<Option<Provider>, AppError> {
    if let Some(exact) = state
        .db
        .get_provider_by_id(JIMU_PROVIDER_ID, &AppType::Codex)?
    {
        return Ok(Some(exact));
    }

    let all = state.db.get_all_providers(&AppType::Codex)?;
    Ok(all.into_values().find(|provider| {
        if provider.has_official_category() {
            return false;
        }
        provider
            .settings_config
            .get("config")
            .and_then(Value::as_str)
            .and_then(extract_codex_base_url)
            .is_some_and(|url| is_allowed_jimu_api_url(&url))
    }))
}

async fn build_status_from_session(
    state: &AppState,
    session: &StoredJimuSession,
) -> Result<JimuAccountStatus, AppError> {
    let applied_raw = inspect_applied_jimu_key(state).await?;
    let mut keys = session.cached_keys.clone();
    sort_keys_for_codex(&mut keys);

    let applied_key_id = applied_raw.as_deref().and_then(|raw| {
        keys.iter()
            .find(|k| !k.key.trim().is_empty() && k.key.trim() == raw.trim())
            .map(|k| k.id)
    });

    Ok(JimuAccountStatus {
        logged_in: true,
        user: session.user.clone(),
        keys: keys.iter().map(StoredJimuKey::to_summary).collect(),
        groups: session.cached_groups.clone(),
        selected_key_id: session.selected_key_id,
        applied_key_id,
        applied_key_masked: applied_raw.as_deref().map(mask_api_key),
    })
}

pub(crate) fn mask_api_key(raw: &str) -> String {
    let trimmed = raw.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 10 {
        if chars.is_empty() {
            return String::new();
        }
        return format!("{}***", chars[0]);
    }
    let prefix: String = chars.iter().take(6).collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}...{suffix}")
}

fn is_active_status(status: &str) -> bool {
    status.trim().eq_ignore_ascii_case("active")
}

fn key_sort_rank(key: &StoredJimuKey) -> (u8, i64) {
    let active_rank = if is_active_status(&key.status) { 0 } else { 3 };
    let platform_rank = match key.platform.as_deref().map(str::trim) {
        Some(p) if p.eq_ignore_ascii_case("openai") => 0,
        None | Some("") => 1,
        Some(_) => 2,
    };
    (active_rank + platform_rank, -key.id)
}

fn sort_keys_for_codex(keys: &mut [StoredJimuKey]) {
    keys.sort_by_key(key_sort_rank);
}

pub(crate) fn pick_preferred_openai_group(groups: &[JimuGroup]) -> Option<&JimuGroup> {
    let openai_groups: Vec<&JimuGroup> = groups
        .iter()
        .filter(|g| g.platform.trim().eq_ignore_ascii_case("openai"))
        .collect();
    openai_groups
        .iter()
        .copied()
        .find(|g| g.name.to_ascii_lowercase().contains("codex"))
        .or_else(|| {
            openai_groups
                .iter()
                .copied()
                .find(|g| g.name.to_ascii_lowercase().contains("openai"))
        })
        .or_else(|| openai_groups.into_iter().next())
        .or_else(|| groups.first())
}

pub(crate) fn build_jimu_codex_provider(
    provider_id: &str,
    api_key: &str,
    key_name: &str,
    model_override: Option<&str>,
    existing: Option<&Provider>,
) -> Result<Provider, AppError> {
    let existing_config = existing
        .and_then(|p| p.settings_config.get("config"))
        .and_then(Value::as_str);

    let (existing_model, existing_effort) = existing_config
        .and_then(|cfg| cfg.parse::<toml::Value>().ok())
        .map(|doc| {
            let model = doc
                .get("model")
                .and_then(toml::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let effort = doc
                .get("model_reasoning_effort")
                .and_then(toml::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            (model, effort)
        })
        .unwrap_or((None, None));

    let existing_catalog_first_model = existing
        .and_then(|p| p.settings_config.get("modelCatalog"))
        .and_then(|cat| cat.get("models"))
        .and_then(Value::as_array)
        .and_then(|models| models.first())
        .and_then(|row| row.get("model"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let model = model_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(existing_model)
        .or(existing_catalog_first_model)
        .unwrap_or_else(|| DEFAULT_CODEX_MODEL.to_string());
    let effort = existing_effort.unwrap_or_else(|| DEFAULT_CODEX_REASONING_EFFORT.to_string());

    let model_toml = serde_json::to_string(&model)
        .map_err(|source| AppError::JsonSerialize { source })?;
    let effort_toml = serde_json::to_string(&effort)
        .map_err(|source| AppError::JsonSerialize { source })?;
    let base_url_toml = serde_json::to_string(JIMU_CODEX_BASE_URL)
        .map_err(|source| AppError::JsonSerialize { source })?;

    let config_toml = format!(
        "model_provider = \"custom\"\n\
         model = {model_toml}\n\
         model_reasoning_effort = {effort_toml}\n\n\
         [model_providers.custom]\n\
         name = \"JiMu-API\"\n\
         base_url = {base_url_toml}\n\
         wire_api = \"responses\"\n\
         requires_openai_auth = true"
    );

    let mut settings_map = serde_json::Map::new();
    settings_map.insert(
        "auth".to_string(),
        json!({
            "OPENAI_API_KEY": api_key.trim()
        }),
    );
    settings_map.insert("config".to_string(), Value::String(config_toml));
    if let Some(catalog) = existing
        .and_then(|p| p.settings_config.get("modelCatalog"))
        .filter(|v| !v.is_null())
    {
        settings_map.insert("modelCatalog".to_string(), catalog.clone());
    }
    let settings_config = Value::Object(settings_map);

    let mut provider = Provider::with_id(
        provider_id.to_string(),
        "JiMu-API".to_string(),
        settings_config,
        Some(JIMU_API_ORIGIN.to_string()),
    );
    provider.category = Some("third_party".to_string());
    provider.icon = Some("jimu".to_string());
    provider.notes = Some(if key_name.trim().is_empty() {
        "JiMu-API".to_string()
    } else {
        format!("JiMu 密钥: {}", key_name.trim())
    });

    if let Some(prev) = existing {
        provider.created_at = prev.created_at;
        provider.sort_index = prev.sort_index;
        provider.in_failover_queue = prev.in_failover_queue;
        provider.meta = prev.meta.clone();
        provider.icon_color = prev.icon_color.clone();
    } else {
        provider.created_at = Some(chrono::Utc::now().timestamp_millis());
    }

    Ok(provider)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn jimu_mask_api_key_formats_safely() {
        assert_eq!(mask_api_key("sk-1234567890abcdef"), "sk-123...cdef");
        assert_eq!(mask_api_key("short"), "s***");
        assert_eq!(mask_api_key(""), "");
    }

    #[test]
    fn jimu_parse_sub2api_envelope_handles_normal_2fa_and_error() {
        let ok_body = r#"{
            "code": 0,
            "message": "success",
            "data": {
                "access_token": "acc_123",
                "refresh_token": "ref_456",
                "expires_in": 3600,
                "user": { "id": 7, "email": "a@qq.com", "balance": 12.5 }
            }
        }"#;
        let parsed: RemoteAuthPayload = parse_sub2api_envelope(200, ok_body).unwrap();
        assert_eq!(parsed.access_token.as_deref(), Some("acc_123"));
        assert_eq!(parsed.user.unwrap().balance, 12.5);

        let two_fa_body = r#"{
            "code": 0,
            "data": {
                "requires_2fa": true,
                "temp_token": "tmp_xyz",
                "user_email_masked": "a***@qq.com"
            }
        }"#;
        let parsed_2fa: RemoteAuthPayload = parse_sub2api_envelope(200, two_fa_body).unwrap();
        assert!(parsed_2fa.requires_2fa);
        assert_eq!(parsed_2fa.temp_token.as_deref(), Some("tmp_xyz"));

        let err_body = r#"{"code": 40101, "message": "邮箱或密码错误"}"#;
        let err = parse_sub2api_envelope::<RemoteAuthPayload>(401, err_body).unwrap_err();
        assert!(err.to_string().contains("邮箱或密码错误"));
    }

    #[test]
    fn jimu_group_selection_and_key_sorting_prefer_active_openai() {
        let groups = vec![
            JimuGroup {
                id: 1,
                name: "Claude Group".into(),
                description: None,
                platform: "anthropic".into(),
                rate_multiplier: Some(1.0),
                subscription_type: None,
            },
            JimuGroup {
                id: 2,
                name: "OpenAI Default".into(),
                description: None,
                platform: "openai".into(),
                rate_multiplier: Some(1.0),
                subscription_type: None,
            },
            JimuGroup {
                id: 3,
                name: "Codex Dedicated".into(),
                description: None,
                platform: "openai".into(),
                rate_multiplier: Some(0.8),
                subscription_type: None,
            },
        ];
        assert_eq!(pick_preferred_openai_group(&groups).map(|g| g.id), Some(3));

        let mut keys = vec![
            StoredJimuKey {
                id: 10,
                name: "claude".into(),
                key: "sk-claude".into(),
                status: "active".into(),
                group_id: Some(1),
                group_name: Some("Claude".into()),
                platform: Some("anthropic".into()),
                rate_multiplier: None,
                quota: None,
                quota_used: None,
            },
            StoredJimuKey {
                id: 11,
                name: "disabled-openai".into(),
                key: "sk-dis".into(),
                status: "inactive".into(),
                group_id: Some(2),
                group_name: Some("OpenAI".into()),
                platform: Some("openai".into()),
                rate_multiplier: None,
                quota: None,
                quota_used: None,
            },
            StoredJimuKey {
                id: 12,
                name: "codex-active".into(),
                key: "sk-codex".into(),
                status: "active".into(),
                group_id: Some(3),
                group_name: Some("Codex".into()),
                platform: Some("openai".into()),
                rate_multiplier: None,
                quota: None,
                quota_used: None,
            },
        ];
        sort_keys_for_codex(&mut keys);
        assert_eq!(keys.iter().map(|k| k.id).collect::<Vec<_>>(), vec![12, 10, 11]);
    }

    #[test]
    fn jimu_build_codex_provider_passes_jimu_validation() {
        let provider = build_jimu_codex_provider(
            JIMU_PROVIDER_ID,
            "sk-jimu-test-secret",
            "My Codex Key",
            None,
            None,
        )
        .unwrap();
        assert_eq!(provider.id, JIMU_PROVIDER_ID);
        assert_eq!(provider.icon.as_deref(), Some("jimu"));
        assert!(crate::services::provider::validate_jimu_codex_provider(&provider).is_ok());

        let updated = build_jimu_codex_provider(
            JIMU_PROVIDER_ID,
            "sk-jimu-new-secret",
            "Rotated Key",
            Some("gpt-5.4-codex"),
            Some(&provider),
        )
        .unwrap();
        assert!(updated
            .settings_config
            .get("config")
            .and_then(Value::as_str)
            .unwrap()
            .contains("gpt-5.4-codex"));
        assert!(crate::services::provider::validate_jimu_codex_provider(&updated).is_ok());
    }

    #[test]
    fn jimu_build_codex_provider_preserves_model_catalog() {
        let mut provider = build_jimu_codex_provider(
            JIMU_PROVIDER_ID,
            "sk-jimu-initial-secret",
            "Initial Key",
            None,
            None,
        )
        .unwrap();

        let catalog = json!({
            "models": [
                {
                    "model": "gpt-6-astra",
                    "displayName": "GPT-6 Astra",
                    "contextWindow": 272000,
                    "reasoningLevels": ["low", "medium", "high", "xhigh", "max"]
                },
                {
                    "model": "gpt-5.4",
                    "displayName": "gpt-5.4",
                    "fast": true
                }
            ],
            "autoReviewModel": "gpt-5.4"
        });
        provider.settings_config["modelCatalog"] = catalog.clone();

        // 若旧 config 缺少 model 字段，也应优先从 modelCatalog 第一行提取默认模型
        provider.settings_config["config"] = Value::String(
            "model_provider = \"custom\"\n\
             [model_providers.custom]\n\
             name = \"JiMu-API\"\n\
             base_url = \"https://api.jimu88.com/v1\"\n\
             wire_api = \"responses\"\n\
             requires_openai_auth = true"
                .to_string(),
        );

        let updated = build_jimu_codex_provider(
            JIMU_PROVIDER_ID,
            "sk-jimu-rotated-secret",
            "Rotated Key",
            None,
            Some(&provider),
        )
        .unwrap();

        assert_eq!(updated.settings_config.get("modelCatalog"), Some(&catalog));
        assert!(updated
            .settings_config
            .get("config")
            .and_then(Value::as_str)
            .unwrap()
            .contains("gpt-6-astra"));
        assert!(crate::services::provider::validate_jimu_codex_provider(&updated).is_ok());
    }

    #[test]
    fn jimu_session_round_trip_writes_private_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(SESSION_FILE);
        let session = StoredJimuSession {
            access_token: "token_abc".into(),
            refresh_token: Some("refresh_def".into()),
            expires_at: Some(9_999_999_999),
            user: Some(JimuUser {
                id: 1,
                email: "test@qq.com".into(),
                username: Some("test".into()),
                balance: 88.5,
                status: Some("active".into()),
                role: Some("user".into()),
            }),
            selected_key_id: Some(42),
            cached_keys: Vec::new(),
            cached_groups: Vec::new(),
        };

        save_session_to_path(&path, &session).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = load_session_from_path(&path).unwrap().unwrap();
        assert_eq!(loaded.access_token, "token_abc");
        assert_eq!(loaded.selected_key_id, Some(42));
        clear_session_at_path(&path).unwrap();
        assert!(load_session_from_path(&path).unwrap().is_none());
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn resolve_key_by_id_returns_dedicated_non_openai_group_key_without_touching_provider() {
        let _home = crate::test_support::TestHome::new();
        let path = default_session_path();
        let session = StoredJimuSession {
            access_token: "token_img".into(),
            refresh_token: None,
            expires_at: Some(9_999_999_999),
            user: None,
            selected_key_id: Some(11),
            cached_keys: vec![
                StoredJimuKey {
                    id: 11,
                    name: "codex-main".into(),
                    key: "sk-codex-main".into(),
                    status: "active".into(),
                    group_id: Some(1),
                    group_name: Some("codex-pro".into()),
                    platform: Some("openai".into()),
                    rate_multiplier: Some(0.88),
                    quota: None,
                    quota_used: None,
                },
                StoredJimuKey {
                    id: 22,
                    name: "image-dedicated".into(),
                    key: "sk-jimu-image-secret".into(),
                    status: "active".into(),
                    group_id: Some(9),
                    group_name: Some("image-group".into()),
                    platform: Some("gemini".into()),
                    rate_multiplier: Some(1.0),
                    quota: None,
                    quota_used: None,
                },
            ],
            cached_groups: Vec::new(),
        };
        save_session_to_path(&path, &session).unwrap();

        let mgr = JimuAccountManager::new();
        let resolved = mgr.resolve_key_by_id(22).await.expect("resolve image key");
        assert_eq!(resolved.id, 22);
        assert_eq!(resolved.name, "image-dedicated");
        assert_eq!(resolved.key, "sk-jimu-image-secret");
        assert_eq!(resolved.group_id, Some(9));
        assert_eq!(resolved.group_name.as_deref(), Some("image-group"));
        assert_eq!(resolved.platform.as_deref(), Some("gemini"));

        let missing = extract_resolved_jimu_key(None, 999);
        assert!(missing.is_err());

        let empty_key = StoredJimuKey {
            id: 33,
            name: "empty".into(),
            key: "   ".into(),
            status: "active".into(),
            group_id: Some(9),
            group_name: Some("image-group".into()),
            platform: None,
            rate_multiplier: None,
            quota: None,
            quota_used: None,
        };
        let empty_res = extract_resolved_jimu_key(Some(&empty_key), 33);
        assert!(empty_res.is_err());
    }
}
