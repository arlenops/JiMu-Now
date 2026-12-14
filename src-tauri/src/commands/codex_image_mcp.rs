use tauri::State;

use super::run_db_task;
use crate::app_config::AppType;
use crate::services::codex_image_mcp::{
    fetch_codex_image_models as service_fetch_models,
    get_codex_image_enhancement_status as service_get_status,
    get_codex_image_mcp_config as service_get_config,
    save_codex_image_mcp_config as service_save_config,
    set_codex_image_enhancement_enabled as service_set_enabled, CodexImageEnhancementStatus,
    CodexImageMcpConfigView, FetchCodexImageModelsInput, SaveCodexImageMcpConfigInput,
};
use crate::services::jimu_account::JimuAccountManager;
use crate::services::model_fetch::FetchedModel;
use crate::store::AppState;

/// 获取 Codex 生图增强（`jimu_image` MCP + `jimu-image-gen` Skill）当前状态。
#[tauri::command]
pub async fn get_codex_image_enhancement_status(
    state: State<'_, AppState>,
) -> Result<CodexImageEnhancementStatus, String> {
    run_db_task(&state, service_get_status).await
}

/// 开关 Codex 生图增强主开关：
/// - 开启时确保 `~/.codex` 存在，安装/启用内置 Skill 并强制注册/启用 `jimu_image` MCP；
/// - 关闭时停用二者的 Codex 开关并从 `config.toml` 与 `~/.codex/skills` 同步移除。
#[tauri::command]
pub async fn set_codex_image_enhancement_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<CodexImageEnhancementStatus, String> {
    let _guard = state
        .proxy_service
        .lock_switch_for_app(AppType::Codex.as_str())
        .await;
    run_db_task(&state, move |state| service_set_enabled(state, enabled)).await
}

/// 获取生图 MCP 模型与凭据配置（密钥已脱敏）。
#[tauri::command]
pub async fn get_codex_image_mcp_config() -> Result<CodexImageMcpConfigView, String> {
    service_get_config().map_err(|e| e.to_string())
}

/// 保存生图 MCP 模型与凭据配置（写入独立配置文件，无需重启 Codex 即可生效）。
#[tauri::command]
pub async fn save_codex_image_mcp_config(
    jimu_account: State<'_, JimuAccountManager>,
    input: SaveCodexImageMcpConfigInput,
) -> Result<CodexImageMcpConfigView, String> {
    service_save_config(jimu_account.inner(), input)
        .await
        .map_err(|e| e.to_string())
}

/// 按所选凭据拉取可用模型列表（保留非对话图像模型）。
#[tauri::command]
pub async fn fetch_codex_image_models(
    jimu_account: State<'_, JimuAccountManager>,
    input: FetchCodexImageModelsInput,
) -> Result<Vec<FetchedModel>, String> {
    service_fetch_models(jimu_account.inner(), input)
        .await
        .map_err(|e| e.to_string())
}
