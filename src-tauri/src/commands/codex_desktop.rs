//! 官方 Codex 桌面端控制与汉化开关的 Tauri 命令。

use crate::services::codex_desktop;
pub use crate::services::codex_desktop::CodexDesktopStatus;

/// 查询官方 Codex 桌面端的安装、运行状态及内存态汉化注入状态。
#[tauri::command]
pub async fn get_codex_desktop_status() -> Result<CodexDesktopStatus, String> {
    codex_desktop::get_codex_desktop_status()
        .await
        .map_err(|e| e.to_string())
}

/// 一键启动官方 Codex 桌面端（若已开启汉化则附带本地 CDP 与中文启动参数）。
#[tauri::command]
pub async fn launch_codex_desktop() -> Result<CodexDesktopStatus, String> {
    codex_desktop::launch_codex_desktop()
        .await
        .map_err(|e| e.to_string())
}

/// 一键重启官方 Codex 桌面端以应用最新配置或汉化状态。
#[tauri::command]
pub async fn restart_codex_desktop() -> Result<CodexDesktopStatus, String> {
    codex_desktop::restart_codex_desktop()
        .await
        .map_err(|e| e.to_string())
}

/// 停止正在运行的官方 Codex 桌面端进程。
#[tauri::command]
pub async fn stop_codex_desktop() -> Result<CodexDesktopStatus, String> {
    codex_desktop::stop_codex_desktop()
        .await
        .map_err(|e| e.to_string())
}

/// 切换官方 Codex 桌面端汉化开关（仅持久化设置，不自动强行重启客户端）。
#[tauri::command]
pub async fn set_codex_chinese_ui_enabled(enabled: bool) -> Result<CodexDesktopStatus, String> {
    codex_desktop::set_codex_chinese_ui_enabled(enabled)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::CodexDesktopStatus;

    #[test]
    fn codex_desktop_status_serializes_as_expected_camel_case() {
        let status = CodexDesktopStatus {
            installed: true,
            running: true,
            app_path: Some("/Applications/ChatGPT.app".to_string()),
            cdp_port: Some(9222),
            chinese_ui_enabled: true,
            chinese_applied_in_session: true,
            last_error: None,
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "installed": true,
                "running": true,
                "appPath": "/Applications/ChatGPT.app",
                "cdpPort": 9222,
                "chineseUiEnabled": true,
                "chineseAppliedInSession": true,
                "lastError": null
            })
        );
    }
}
