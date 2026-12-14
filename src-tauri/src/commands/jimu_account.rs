use tauri::State;

use crate::provider::Provider;
use crate::services::jimu_account::{
    JimuAccountManager, JimuAccountStatus, JimuApiKeySummary, JimuLoginResult,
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
) -> Result<Provider, String> {
    manager
        .upsert_codex_provider(state.inner(), keyId, model)
        .await
        .map_err(|e| e.to_string())
}
