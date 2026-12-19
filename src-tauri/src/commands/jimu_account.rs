use tauri::State;

use crate::provider::Provider;
use crate::services::jimu_account::{
    JimuAccountManager, JimuAccountStatus, JimuApiKeySummary, JimuLoginResult,
    JimuPaymentCheckoutInfo, JimuPaymentOrder, JimuPaymentOrderStatus, JimuPublicSettings,
    JimuSendVerifyCodeResult,
};
use crate::store::AppState;

#[tauri::command]
pub async fn jimu_account_status(
    manager: State<'_, JimuAccountManager>,
    state: State<'_, AppState>,
    refresh: Option<bool>,
) -> Result<JimuAccountStatus, String> {
    manager
        .get_status(state.inner(), refresh.unwrap_or(true))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_login(
    manager: State<'_, JimuAccountManager>,
    state: State<'_, AppState>,
    email: String,
    password: String,
) -> Result<JimuLoginResult, String> {
    manager
        .login(state.inner(), &email, &password)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_login_2fa(
    manager: State<'_, JimuAccountManager>,
    state: State<'_, AppState>,
    #[allow(non_snake_case)] tempToken: String,
    #[allow(non_snake_case)] totpCode: String,
) -> Result<JimuAccountStatus, String> {
    manager
        .login_2fa(state.inner(), &tempToken, &totpCode)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_public_settings(
    manager: State<'_, JimuAccountManager>,
) -> Result<JimuPublicSettings, String> {
    manager
        .get_public_settings()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_send_verify_code(
    manager: State<'_, JimuAccountManager>,
    email: String,
) -> Result<JimuSendVerifyCodeResult, String> {
    manager
        .send_verify_code(&email)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_register(
    manager: State<'_, JimuAccountManager>,
    state: State<'_, AppState>,
    email: String,
    password: String,
    #[allow(non_snake_case)] verifyCode: Option<String>,
    #[allow(non_snake_case)] invitationCode: Option<String>,
    #[allow(non_snake_case)] promoCode: Option<String>,
) -> Result<JimuAccountStatus, String> {
    manager
        .register(
            state.inner(),
            &email,
            &password,
            verifyCode.as_deref(),
            invitationCode.as_deref(),
            promoCode.as_deref(),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_logout(
    manager: State<'_, JimuAccountManager>,
) -> Result<(), String> {
    manager.logout().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_create_key(
    manager: State<'_, JimuAccountManager>,
    state: State<'_, AppState>,
    name: Option<String>,
    #[allow(non_snake_case)] groupId: Option<i64>,
) -> Result<JimuApiKeySummary, String> {
    manager
        .create_key(state.inner(), name, groupId)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_upsert_provider(
    manager: State<'_, JimuAccountManager>,
    state: State<'_, AppState>,
    #[allow(non_snake_case)] keyId: i64,
    model: Option<String>,
    #[allow(non_snake_case)] baseUrl: Option<String>,
) -> Result<Provider, String> {
    manager
        .upsert_codex_provider(state.inner(), keyId, model, baseUrl)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_payment_checkout_info(
    manager: State<'_, JimuAccountManager>,
) -> Result<JimuPaymentCheckoutInfo, String> {
    manager
        .get_payment_checkout_info()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_create_payment_order(
    manager: State<'_, JimuAccountManager>,
    amount: f64,
    #[allow(non_snake_case)] paymentType: String,
) -> Result<JimuPaymentOrder, String> {
    manager
        .create_payment_order(amount, &paymentType)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_get_payment_order(
    manager: State<'_, JimuAccountManager>,
    #[allow(non_snake_case)] orderId: i64,
) -> Result<JimuPaymentOrderStatus, String> {
    manager
        .get_payment_order(orderId)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_verify_payment_order(
    manager: State<'_, JimuAccountManager>,
    #[allow(non_snake_case)] outTradeNo: String,
) -> Result<JimuPaymentOrderStatus, String> {
    manager
        .verify_payment_order(&outTradeNo)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn jimu_account_cancel_payment_order(
    manager: State<'_, JimuAccountManager>,
    #[allow(non_snake_case)] orderId: i64,
) -> Result<(), String> {
    manager
        .cancel_payment_order(orderId)
        .await
        .map_err(|e| e.to_string())
}
