use tauri::State;

use super::run_db_task;
use crate::app_config::AppType;
use crate::services::codex_image_mcp::{
    get_codex_image_enhancement_status as service_get_status,
    set_codex_image_enhancement_enabled as service_set_enabled, CodexImageEnhancementStatus,
};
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
