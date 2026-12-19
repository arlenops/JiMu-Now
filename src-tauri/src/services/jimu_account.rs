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
pub const JIMU_CODEX_LARGE_TRAFFIC_BASE_URL: &str = "https://api2.jimu88.com/v1";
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JimuPublicSettings {
    pub registration_enabled: bool,
    pub email_verify_enabled: bool,
    pub registration_email_suffix_whitelist: Vec<String>,
    pub invitation_code_enabled: bool,
    pub promo_code_enabled: bool,
    pub requires_captcha: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JimuSendVerifyCodeResult {
    pub message: Option<String>,
    pub countdown: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuPaymentMethod {
    #[serde(rename = "type")]
    pub method_type: String,
    pub display_name: String,
    pub available: bool,
    pub fee_rate: f64,
    pub single_min: f64,
    pub single_max: f64,
    pub currency: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuRechargeBonusTier {
    pub min_amount: f64,
    pub bonus_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuPaymentCheckoutInfo {
    pub balance_disabled: bool,
    pub methods: Vec<JimuPaymentMethod>,
    pub global_min: f64,
    pub global_max: f64,
    pub balance_recharge_multiplier: f64,
    pub recharge_fee_rate: f64,
    pub recharge_bonus_mode: String,
    pub recharge_bonus_notice: String,
    pub recharge_bonus_tiers: Vec<JimuRechargeBonusTier>,
    pub alipay_force_qrcode: bool,
    pub help_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuPaymentOrder {
    pub order_id: i64,
    pub out_trade_no: Option<String>,
    pub amount: f64,
    pub pay_amount: Option<f64>,
    pub currency: String,
    pub status: String,
    pub payment_type: String,
    pub payment_mode: String,
    pub qr_code: Option<String>,
    pub pay_url: Option<String>,
    pub expires_at: Option<String>,
    pub requires_hosted_web: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JimuPaymentOrderStatus {
    pub id: i64,
    pub out_trade_no: Option<String>,
    pub status: String,
    pub amount: f64,
    pub pay_amount: Option<f64>,
    pub bonus_amount: Option<f64>,
    pub currency: String,
    pub expires_at: Option<String>,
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

#[derive(Debug, Deserialize, Default)]
struct RemotePublicSettings {
    #[serde(default)]
    registration_enabled: bool,
    #[serde(default)]
    email_verify_enabled: bool,
    #[serde(default)]
    registration_email_suffix_whitelist: Vec<String>,
    #[serde(default)]
    invitation_code_enabled: bool,
    #[serde(default)]
    promo_code_enabled: bool,
    #[serde(default)]
    turnstile_enabled: bool,
    #[serde(default)]
    tencent_captcha_enabled: bool,
    #[serde(default)]
    aliyun_captcha_enabled: bool,
}

impl From<RemotePublicSettings> for JimuPublicSettings {
    fn from(value: RemotePublicSettings) -> Self {
        Self {
            registration_enabled: value.registration_enabled,
            email_verify_enabled: value.email_verify_enabled,
            registration_email_suffix_whitelist: value.registration_email_suffix_whitelist,
            invitation_code_enabled: value.invitation_code_enabled,
            promo_code_enabled: value.promo_code_enabled,
            requires_captcha: value.turnstile_enabled
                || value.tencent_captcha_enabled
                || value.aliyun_captcha_enabled,
        }
    }
}

#[derive(Debug, Deserialize, Default)]
struct RemoteSendVerifyCodePayload {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    countdown: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
struct RemotePaymentMethodEntry {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    available: Option<bool>,
    #[serde(default)]
    fee_rate: Option<f64>,
    #[serde(default)]
    single_min: Option<f64>,
    #[serde(default)]
    single_max: Option<f64>,
    #[serde(default)]
    currency: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RemoteRechargeBonusTier {
    #[serde(default)]
    min_amount: Option<f64>,
    #[serde(default)]
    bonus_percent: Option<f64>,
}

#[derive(Debug, Deserialize, Default)]
struct RemoteCheckoutInfo {
    #[serde(default)]
    balance_disabled: bool,
    #[serde(default)]
    methods: std::collections::HashMap<String, RemotePaymentMethodEntry>,
    #[serde(default)]
    global_min: f64,
    #[serde(default)]
    global_max: f64,
    #[serde(default)]
    balance_recharge_multiplier: Option<f64>,
    #[serde(default)]
    recharge_fee_rate: f64,
    #[serde(default)]
    recharge_bonus_mode: Option<String>,
    #[serde(default)]
    recharge_bonus_notice: Option<String>,
    #[serde(default)]
    recharge_bonus_tiers: Vec<RemoteRechargeBonusTier>,
    #[serde(default)]
    alipay_force_qrcode: bool,
    #[serde(default)]
    help_text: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RemoteCreateOrderPayload {
    #[serde(default, alias = "id")]
    order_id: i64,
    #[serde(default)]
    out_trade_no: Option<String>,
    #[serde(default)]
    amount: f64,
    #[serde(default)]
    pay_amount: Option<f64>,
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    payment_type: Option<String>,
    #[serde(default)]
    payment_mode: Option<String>,
    #[serde(default)]
    qr_code: Option<String>,
    #[serde(default)]
    pay_url: Option<String>,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    client_secret: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RemoteOrderStatusPayload {
    #[serde(default, alias = "order_id")]
    id: i64,
    #[serde(default)]
    out_trade_no: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    amount: f64,
    #[serde(default)]
    pay_amount: Option<f64>,
    #[serde(default)]
    bonus_amount: Option<f64>,
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    expires_at: Option<String>,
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

    /// 获取 JiMu-API 公开注册配置（是否开放注册、邮箱白名单、是否需要验证码/邀请码/人机校验）。
    pub async fn get_public_settings(&self) -> Result<JimuPublicSettings, AppError> {
        let remote: RemotePublicSettings = request_json(
            reqwest::Method::GET,
            &format!("{JIMU_API_BASE}/settings/public"),
            None,
            None,
        )
        .await?;
        Ok(remote.into())
    }

    /// 发送 JiMu-API 注册邮箱验证码。
    pub async fn send_verify_code(&self, email: &str) -> Result<JimuSendVerifyCodeResult, AppError> {
        let email = validate_register_email(email)?;
        let payload: Option<RemoteSendVerifyCodePayload> = request_json(
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/auth/send-verify-code"),
            None,
            Some(json!({ "email": email })),
        )
        .await?;
        Ok(parse_send_verify_code_result(payload))
    }

    /// 注册 JiMu-API 新账号并在成功后自动保存登录态。
    pub async fn register(
        &self,
        state: &AppState,
        email: &str,
        password: &str,
        verify_code: Option<&str>,
        invitation_code: Option<&str>,
        promo_code: Option<&str>,
    ) -> Result<JimuAccountStatus, AppError> {
        let body =
            build_register_request_body(email, password, verify_code, invitation_code, promo_code)?;

        let _guard = self.op_lock.lock().await;
        let payload: RemoteAuthPayload = request_json(
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/auth/register"),
            None,
            Some(body),
        )
        .await?;

        let path = default_session_path();
        let mut session = session_from_auth_payload(payload)?;
        save_session_to_path(&path, &session)?;
        if let Err(err) = sync_remote_session(&path, &mut session).await {
            log::warn!("JiMu 注册后首次同步密钥失败，已保留登录状态: {err}");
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

    /// 读取 JiMu-API 在线充值通道、限额、汇率与满赠规则。
    pub async fn get_payment_checkout_info(&self) -> Result<JimuPaymentCheckoutInfo, AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;
        let remote: RemoteCheckoutInfo = authorized_request_json(
            &path,
            &mut session,
            reqwest::Method::GET,
            &format!("{JIMU_API_BASE}/payment/checkout-info"),
            None,
        )
        .await?;
        Ok(normalize_checkout_info(remote))
    }

    /// 创建 JiMu-API 在线余额充值订单（返回扫码二维码或收银台跳转链接）。
    pub async fn create_payment_order(
        &self,
        amount: f64,
        payment_type: &str,
    ) -> Result<JimuPaymentOrder, AppError> {
        let body = build_payment_order_request_body(amount, payment_type)?;
        let requested_type = normalize_payment_type(payment_type);

        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;
        let remote: RemoteCreateOrderPayload = authorized_request_json(
            &path,
            &mut session,
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/payment/orders"),
            Some(body),
        )
        .await?;
        Ok(order_from_remote(remote, &requested_type))
    }

    /// 查询 JiMu-API 充值订单当前状态。
    pub async fn get_payment_order(&self, order_id: i64) -> Result<JimuPaymentOrderStatus, AppError> {
        if order_id <= 0 {
            return Err(AppError::localized(
                "jimu.payment.invalid_order",
                "无效的充值订单号",
                "Invalid payment order ID",
            ));
        }
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;
        let remote: RemoteOrderStatusPayload = authorized_request_json(
            &path,
            &mut session,
            reqwest::Method::GET,
            &format!("{JIMU_API_BASE}/payment/orders/{order_id}"),
            None,
        )
        .await?;
        Ok(order_status_from_remote(remote))
    }

    /// 主动向服务端核验商户单号的支付结果。
    pub async fn verify_payment_order(
        &self,
        out_trade_no: &str,
    ) -> Result<JimuPaymentOrderStatus, AppError> {
        let trade_no = out_trade_no.trim();
        if trade_no.is_empty() {
            return Err(AppError::localized(
                "jimu.payment.missing_trade_no",
                "缺少商户订单号，无法核验",
                "Missing out_trade_no for order verification",
            ));
        }
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;
        let remote: RemoteOrderStatusPayload = authorized_request_json(
            &path,
            &mut session,
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/payment/orders/verify"),
            Some(json!({ "out_trade_no": trade_no })),
        )
        .await?;
        Ok(order_status_from_remote(remote))
    }

    /// 取消未支付的 JiMu-API 充值订单。
    pub async fn cancel_payment_order(&self, order_id: i64) -> Result<(), AppError> {
        if order_id <= 0 {
            return Err(AppError::localized(
                "jimu.payment.invalid_order",
                "无效的充值订单号",
                "Invalid payment order ID",
            ));
        }
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;
        let _: Option<Value> = authorized_request_json(
            &path,
            &mut session,
            reqwest::Method::POST,
            &format!("{JIMU_API_BASE}/payment/orders/{order_id}/cancel"),
            Some(json!({})),
        )
        .await?;
        Ok(())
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
        base_url: Option<String>,
    ) -> Result<Provider, AppError> {
        let _guard = self.op_lock.lock().await;
        let path = default_session_path();
        let mut session = require_session(&path)?;

        let normalized_override = match base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => Some(normalize_jimu_codex_base_url(raw)?),
            None => None,
        };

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
                normalized_override,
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

fn validate_register_email(raw: &str) -> Result<&str, AppError> {
    let trimmed = raw.trim();
    let valid = trimmed
        .split_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty() && !domain.contains('@'));
    if !valid {
        return Err(AppError::localized(
            "jimu.auth.invalid_email",
            "请输入有效的邮箱地址",
            "Please enter a valid email address",
        ));
    }
    Ok(trimmed)
}

pub(crate) fn build_register_request_body(
    email: &str,
    password: &str,
    verify_code: Option<&str>,
    invitation_code: Option<&str>,
    promo_code: Option<&str>,
) -> Result<Value, AppError> {
    let email = validate_register_email(email)?;
    if password.chars().count() < 6 {
        return Err(AppError::localized(
            "jimu.auth.password_too_short",
            "密码长度至少需要 6 位",
            "Password must be at least 6 characters",
        ));
    }

    let mut body = serde_json::Map::new();
    body.insert("email".to_string(), Value::String(email.to_string()));
    body.insert("password".to_string(), Value::String(password.to_string()));
    if let Some(code) = verify_code.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert("verify_code".to_string(), Value::String(code.to_string()));
    }
    if let Some(code) = invitation_code.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert(
            "invitation_code".to_string(),
            Value::String(code.to_string()),
        );
    }
    if let Some(code) = promo_code.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert("promo_code".to_string(), Value::String(code.to_string()));
    }
    Ok(Value::Object(body))
}

fn parse_send_verify_code_result(
    payload: Option<RemoteSendVerifyCodePayload>,
) -> JimuSendVerifyCodeResult {
    let (message, countdown) = match payload {
        Some(item) => (
            item.message.filter(|s| !s.trim().is_empty()),
            item.countdown.filter(|c| *c > 0).unwrap_or(60),
        ),
        None => (None, 60),
    };
    JimuSendVerifyCodeResult { message, countdown }
}

pub(crate) fn normalize_payment_type(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    match trimmed.as_str() {
        "alipay_direct" => "alipay".to_string(),
        "wxpay_direct" => "wxpay".to_string(),
        _ => trimmed,
    }
}

fn default_payment_display_name(method_type: &str) -> String {
    match method_type {
        "alipay" => "支付宝".to_string(),
        "wxpay" => "微信支付".to_string(),
        "stripe" => "Stripe".to_string(),
        "airwallex" => "Airwallex".to_string(),
        other => other.to_string(),
    }
}

fn normalize_currency(raw: Option<String>) -> String {
    raw.map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "CNY".to_string())
}

fn payment_method_priority(method_type: &str) -> usize {
    match method_type {
        "alipay" => 0,
        "wxpay" => 1,
        "stripe" => 2,
        "airwallex" => 3,
        _ => 4,
    }
}

fn normalize_checkout_info(remote: RemoteCheckoutInfo) -> JimuPaymentCheckoutInfo {
    let mut merged: std::collections::HashMap<String, (bool, JimuPaymentMethod)> =
        std::collections::HashMap::new();

    for (raw_key, entry) in remote.methods {
        let normalized = normalize_payment_type(&raw_key);
        if normalized.is_empty() {
            continue;
        }
        let is_exact = raw_key.trim().to_ascii_lowercase() == normalized;
        let display_name = entry
            .display_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_payment_display_name(&normalized));
        let method = JimuPaymentMethod {
            method_type: normalized.clone(),
            display_name,
            available: entry.available.unwrap_or(true),
            fee_rate: entry.fee_rate.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0),
            single_min: entry.single_min.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0),
            single_max: entry.single_max.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0),
            currency: normalize_currency(entry.currency),
        };
        match merged.get(&normalized) {
            Some((prev_exact, _)) if *prev_exact && !is_exact => {}
            _ => {
                merged.insert(normalized, (is_exact, method));
            }
        }
    }

    let mut methods: Vec<JimuPaymentMethod> = merged.into_values().map(|(_, m)| m).collect();
    methods.sort_by(|a, b| {
        payment_method_priority(&a.method_type)
            .cmp(&payment_method_priority(&b.method_type))
            .then_with(|| a.method_type.cmp(&b.method_type))
    });

    let mut tiers: Vec<JimuRechargeBonusTier> = remote
        .recharge_bonus_tiers
        .into_iter()
        .filter_map(|t| {
            let min_amount = t.min_amount.filter(|v| v.is_finite() && *v >= 0.0)?;
            let bonus_percent = t.bonus_percent.filter(|v| v.is_finite() && *v >= 0.0)?;
            Some(JimuRechargeBonusTier {
                min_amount,
                bonus_percent,
            })
        })
        .collect();
    tiers.sort_by(|a, b| {
        a.min_amount
            .partial_cmp(&b.min_amount)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let multiplier = remote
        .balance_recharge_multiplier
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let bonus_mode = match remote
        .recharge_bonus_mode
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("discount") => "discount".to_string(),
        _ => "bonus".to_string(),
    };

    JimuPaymentCheckoutInfo {
        balance_disabled: remote.balance_disabled,
        methods,
        global_min: if remote.global_min.is_finite() && remote.global_min >= 0.0 {
            remote.global_min
        } else {
            0.0
        },
        global_max: if remote.global_max.is_finite() && remote.global_max >= 0.0 {
            remote.global_max
        } else {
            0.0
        },
        balance_recharge_multiplier: multiplier,
        recharge_fee_rate: if remote.recharge_fee_rate.is_finite() && remote.recharge_fee_rate >= 0.0
        {
            remote.recharge_fee_rate
        } else {
            0.0
        },
        recharge_bonus_mode: bonus_mode,
        recharge_bonus_notice: remote.recharge_bonus_notice.unwrap_or_default().trim().to_string(),
        recharge_bonus_tiers: tiers,
        alipay_force_qrcode: remote.alipay_force_qrcode,
        help_text: remote.help_text.unwrap_or_default().trim().to_string(),
    }
}

pub(crate) fn build_payment_order_request_body(
    amount: f64,
    payment_type: &str,
) -> Result<Value, AppError> {
    if !amount.is_finite() || amount <= 0.0 {
        return Err(AppError::localized(
            "jimu.payment.invalid_amount",
            "请输入大于 0 的充值金额",
            "Please enter a valid recharge amount greater than 0",
        ));
    }
    let normalized_type = normalize_payment_type(payment_type);
    if normalized_type.is_empty() {
        return Err(AppError::localized(
            "jimu.payment.invalid_method",
            "请选择支付方式",
            "Please select a payment method",
        ));
    }

    Ok(json!({
        "amount": amount,
        "payment_type": normalized_type,
        "order_type": "balance",
        "is_mobile": false,
        "payment_source": "hosted_redirect",
        "return_url": format!("{JIMU_API_ORIGIN}/payment/result"),
    }))
}

fn clean_opt_str(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn order_from_remote(remote: RemoteCreateOrderPayload, requested_payment_type: &str) -> JimuPaymentOrder {
    let qr_code = clean_opt_str(remote.qr_code);
    let pay_url = clean_opt_str(remote.pay_url);
    let client_secret = clean_opt_str(remote.client_secret);
    let requires_hosted_web = client_secret.is_some() && qr_code.is_none() && pay_url.is_none();
    let payment_type = clean_opt_str(remote.payment_type)
        .map(|s| normalize_payment_type(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| requested_payment_type.to_string());
    let status = clean_opt_str(remote.status)
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "PENDING".to_string());

    JimuPaymentOrder {
        order_id: remote.order_id,
        out_trade_no: clean_opt_str(remote.out_trade_no),
        amount: remote.amount,
        pay_amount: remote.pay_amount,
        currency: normalize_currency(remote.currency),
        status,
        payment_type,
        payment_mode: clean_opt_str(remote.payment_mode)
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default(),
        qr_code,
        pay_url,
        expires_at: clean_opt_str(remote.expires_at),
        requires_hosted_web,
    }
}

fn order_status_from_remote(remote: RemoteOrderStatusPayload) -> JimuPaymentOrderStatus {
    JimuPaymentOrderStatus {
        id: remote.id,
        out_trade_no: clean_opt_str(remote.out_trade_no),
        status: clean_opt_str(remote.status)
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| "PENDING".to_string()),
        amount: remote.amount,
        pay_amount: remote.pay_amount,
        bonus_amount: remote.bonus_amount,
        currency: normalize_currency(remote.currency),
        expires_at: clean_opt_str(remote.expires_at),
    }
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

pub(crate) fn normalize_jimu_codex_base_url(raw: &str) -> Result<&'static str, AppError> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| {
        AppError::InvalidInput(
            "仅支持 JiMu-API 节点 (https://api.jimu88.com/v1 或 https://api2.jimu88.com/v1)"
                .to_string(),
        )
    })?;
    if parsed.scheme() != "https" {
        return Err(AppError::InvalidInput(
            "仅支持 HTTPS 的 JiMu-API 节点 (api.jimu88.com / api2.jimu88.com)".to_string(),
        ));
    }
    match parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref() {
        Some("api.jimu88.com") => Ok(JIMU_CODEX_BASE_URL),
        Some("api2.jimu88.com") => Ok(JIMU_CODEX_LARGE_TRAFFIC_BASE_URL),
        _ => Err(AppError::InvalidInput(
            "仅支持 JiMu-API 节点 (https://api.jimu88.com/v1 或 https://api2.jimu88.com/v1)"
                .to_string(),
        )),
    }
}

pub(crate) fn build_jimu_codex_provider(
    provider_id: &str,
    api_key: &str,
    key_name: &str,
    model_override: Option<&str>,
    base_url_override: Option<&str>,
    existing: Option<&Provider>,
) -> Result<Provider, AppError> {
    let existing_config = existing
        .and_then(|p| p.settings_config.get("config"))
        .and_then(Value::as_str);

    let resolved_base_url = match base_url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => normalize_jimu_codex_base_url(raw)?,
        None => existing_config
            .and_then(extract_codex_base_url)
            .and_then(|url| normalize_jimu_codex_base_url(&url).ok())
            .unwrap_or(JIMU_CODEX_BASE_URL),
    };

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
    let base_url_toml = serde_json::to_string(resolved_base_url)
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
            Some(JIMU_CODEX_LARGE_TRAFFIC_BASE_URL),
            Some(&provider),
        )
        .unwrap();
        let updated_cfg = updated
            .settings_config
            .get("config")
            .and_then(Value::as_str)
            .unwrap();
        assert!(updated_cfg.contains("gpt-5.4-codex"));
        assert!(updated_cfg.contains(JIMU_CODEX_LARGE_TRAFFIC_BASE_URL));
        assert!(crate::services::provider::validate_jimu_codex_provider(&updated).is_ok());

        // 切换至大图专线后，后续更换密钥且未显式传入 base_url_override 时仍保留 api2 节点
        let rotated_same_node = build_jimu_codex_provider(
            JIMU_PROVIDER_ID,
            "sk-jimu-third-secret",
            "Third Key",
            None,
            None,
            Some(&updated),
        )
        .unwrap();
        assert!(rotated_same_node
            .settings_config
            .get("config")
            .and_then(Value::as_str)
            .unwrap()
            .contains(JIMU_CODEX_LARGE_TRAFFIC_BASE_URL));
        assert!(normalize_jimu_codex_base_url("https://evil.jimu88.com/v1").is_err());
        assert!(normalize_jimu_codex_base_url("http://api2.jimu88.com/v1").is_err());
    }

    #[test]
    fn jimu_build_codex_provider_preserves_model_catalog() {
        let mut provider = build_jimu_codex_provider(
            JIMU_PROVIDER_ID,
            "sk-jimu-initial-secret",
            "Initial Key",
            None,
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

    #[test]
    fn jimu_public_settings_parses_whitelist_and_captcha_flags() {
        let raw_open = r#"{
            "code": 0,
            "message": "success",
            "data": {
                "registration_enabled": true,
                "email_verify_enabled": true,
                "registration_email_suffix_whitelist": ["@qq.com"],
                "promo_code_enabled": false,
                "invitation_code_enabled": false,
                "turnstile_enabled": false,
                "tencent_captcha_enabled": false,
                "aliyun_captcha_enabled": false
            }
        }"#;
        let parsed_open: RemotePublicSettings = parse_sub2api_envelope(200, raw_open).unwrap();
        let dto_open: JimuPublicSettings = parsed_open.into();
        assert_eq!(
            dto_open,
            JimuPublicSettings {
                registration_enabled: true,
                email_verify_enabled: true,
                registration_email_suffix_whitelist: vec!["@qq.com".to_string()],
                invitation_code_enabled: false,
                promo_code_enabled: false,
                requires_captcha: false,
            }
        );

        let raw_captcha = r#"{
            "code": 0,
            "data": {
                "registration_enabled": true,
                "turnstile_enabled": true
            }
        }"#;
        let parsed_captcha: RemotePublicSettings =
            parse_sub2api_envelope(200, raw_captcha).unwrap();
        let dto_captcha: JimuPublicSettings = parsed_captcha.into();
        assert!(dto_captcha.requires_captcha);
    }

    #[test]
    fn jimu_build_register_request_body_validates_and_trims() {
        assert!(build_register_request_body("", "secret123", None, None, None).is_err());
        assert!(build_register_request_body("invalid-email", "secret123", None, None, None).is_err());
        assert!(build_register_request_body("user@qq.com", "12345", None, None, None).is_err());

        let body = build_register_request_body(
            "  user@qq.com ",
            "secret123",
            Some(" 654321 "),
            Some("   "),
            Some(" PROMO1 "),
        )
        .unwrap();
        assert_eq!(
            body,
            json!({
                "email": "user@qq.com",
                "password": "secret123",
                "verify_code": "654321",
                "promo_code": "PROMO1"
            })
        );
    }

    #[test]
    fn jimu_send_verify_code_parses_null_and_custom_countdown() {
        let null_raw = r#"{"code": 0, "message": "验证码已发送", "data": null}"#;
        let parsed_null: Option<RemoteSendVerifyCodePayload> =
            parse_sub2api_envelope(200, null_raw).unwrap();
        assert_eq!(
            parse_send_verify_code_result(parsed_null),
            JimuSendVerifyCodeResult {
                message: Some("验证码已发送".to_string()),
                countdown: 60,
            }
        );

        let custom_raw = r#"{"code": 0, "data": {"message": "Sent", "countdown": 90}}"#;
        let parsed_custom: Option<RemoteSendVerifyCodePayload> =
            parse_sub2api_envelope(200, custom_raw).unwrap();
        assert_eq!(
            parse_send_verify_code_result(parsed_custom),
            JimuSendVerifyCodeResult {
                message: Some("Sent".to_string()),
                countdown: 90,
            }
        );

        assert_eq!(
            parse_send_verify_code_result(None),
            JimuSendVerifyCodeResult {
                message: None,
                countdown: 60,
            }
        );
    }

    #[test]
    fn jimu_checkout_info_dedups_aliases_and_prioritizes_alipay() {
        let raw = r#"{
            "code": 0,
            "data": {
                "balance_disabled": false,
                "global_min": 5,
                "global_max": 5000,
                "balance_recharge_multiplier": 0.14,
                "recharge_fee_rate": 1.5,
                "recharge_bonus_mode": "bonus",
                "recharge_bonus_notice": "单笔满100送10%",
                "recharge_bonus_tiers": [
                    { "min_amount": 200, "bonus_percent": 15 },
                    { "min_amount": 100, "bonus_percent": 10 }
                ],
                "alipay_force_qrcode": true,
                "methods": {
                    "wxpay": { "display_name": "微信支付", "available": true, "fee_rate": 0, "single_min": 10, "single_max": 1000, "currency": "CNY" },
                    "alipay_direct": { "display_name": "支付宝直连", "available": true, "fee_rate": 0.5, "single_min": 1, "single_max": 500 },
                    "alipay": { "display_name": "支付宝", "available": true, "fee_rate": 0, "single_min": 5, "single_max": 5000, "currency": "CNY" }
                }
            }
        }"#;
        let remote: RemoteCheckoutInfo = parse_sub2api_envelope(200, raw).unwrap();
        let normalized = normalize_checkout_info(remote);

        assert!(!normalized.balance_disabled);
        assert!(normalized.alipay_force_qrcode);
        assert_eq!(normalized.balance_recharge_multiplier, 0.14);
        assert_eq!(normalized.recharge_bonus_tiers.len(), 2);
        assert_eq!(normalized.recharge_bonus_tiers[0].min_amount, 100.0);
        assert_eq!(normalized.methods.len(), 2);
        assert_eq!(normalized.methods[0].method_type, "alipay");
        assert_eq!(normalized.methods[0].display_name, "支付宝");
        assert_eq!(normalized.methods[0].fee_rate, 0.0);
        assert_eq!(normalized.methods[1].method_type, "wxpay");
    }

    #[test]
    fn jimu_build_payment_order_request_body_validates_and_normalizes() {
        assert!(build_payment_order_request_body(0.0, "alipay").is_err());
        assert!(build_payment_order_request_body(-10.0, "alipay").is_err());
        assert!(build_payment_order_request_body(f64::NAN, "alipay").is_err());
        assert!(build_payment_order_request_body(50.0, "   ").is_err());

        let body = build_payment_order_request_body(50.0, " alipay_direct ").unwrap();
        assert_eq!(
            body,
            json!({
                "amount": 50.0,
                "payment_type": "alipay",
                "order_type": "balance",
                "is_mobile": false,
                "payment_source": "hosted_redirect",
                "return_url": "https://api.jimu88.com/payment/result",
            })
        );
    }

    #[test]
    fn jimu_payment_order_and_status_parse_qr_redirect_and_hosted_modes() {
        let qr_raw = r#"{
            "code": 0,
            "data": {
                "order_id": 1001,
                "out_trade_no": "JM20261214001",
                "amount": 50,
                "pay_amount": 50,
                "payment_type": "alipay",
                "payment_mode": "qrcode",
                "qr_code": "https://qr.alipay.com/bax001",
                "expires_at": "2026-12-14T15:00:00Z"
            }
        }"#;
        let qr_remote: RemoteCreateOrderPayload = parse_sub2api_envelope(200, qr_raw).unwrap();
        let qr_order = order_from_remote(qr_remote, "alipay");
        assert_eq!(qr_order.order_id, 1001);
        assert_eq!(qr_order.currency, "CNY");
        assert_eq!(qr_order.status, "PENDING");
        assert_eq!(
            qr_order.qr_code.as_deref(),
            Some("https://qr.alipay.com/bax001")
        );
        assert!(!qr_order.requires_hosted_web);

        let redirect_raw = r#"{
            "code": 0,
            "data": {
                "order_id": 1002,
                "amount": 100,
                "payment_mode": "redirect",
                "pay_url": "https://pay.example.com/checkout"
            }
        }"#;
        let redirect_remote: RemoteCreateOrderPayload =
            parse_sub2api_envelope(200, redirect_raw).unwrap();
        let redirect_order = order_from_remote(redirect_remote, "alipay");
        assert_eq!(
            redirect_order.pay_url.as_deref(),
            Some("https://pay.example.com/checkout")
        );
        assert!(!redirect_order.requires_hosted_web);

        let hosted_raw = r#"{
            "code": 0,
            "data": {
                "order_id": 1003,
                "amount": 20,
                "payment_type": "stripe",
                "client_secret": "pi_secret_123"
            }
        }"#;
        let hosted_remote: RemoteCreateOrderPayload =
            parse_sub2api_envelope(200, hosted_raw).unwrap();
        let hosted_order = order_from_remote(hosted_remote, "stripe");
        assert!(hosted_order.requires_hosted_web);

        let status_raw = r#"{
            "code": 0,
            "data": {
                "order_id": 1001,
                "out_trade_no": "JM20261214001",
                "status": "completed",
                "amount": 50,
                "pay_amount": 50,
                "bonus_amount": 5
            }
        }"#;
        let status_remote: RemoteOrderStatusPayload =
            parse_sub2api_envelope(200, status_raw).unwrap();
        let status = order_status_from_remote(status_remote);
        assert_eq!(status.id, 1001);
        assert_eq!(status.status, "COMPLETED");
        assert_eq!(status.bonus_amount, Some(5.0));
        assert_eq!(status.currency, "CNY");
    }
}
