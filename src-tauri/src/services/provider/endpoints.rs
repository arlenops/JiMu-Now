//! Custom endpoints management
//!
//! Handles CRUD operations for provider custom endpoints.

use crate::app_config::AppType;
use crate::error::AppError;
use crate::settings::CustomEndpoint;
use crate::store::AppState;

/// Get custom endpoints list for a provider
pub fn get_custom_endpoints(
    state: &AppState,
    app_type: AppType,
    provider_id: &str,
) -> Result<Vec<CustomEndpoint>, AppError> {
    let providers = state.db.get_provider_rows(&app_type)?;
    let Some(provider) = providers.get(provider_id)? else {
        return Ok(vec![]);
    };
    let Some(meta) = provider.meta.as_ref() else {
        return Ok(vec![]);
    };
    if meta.custom_endpoints.is_empty() {
        return Ok(vec![]);
    }

    let mut result: Vec<_> = meta.custom_endpoints.values().cloned().collect();
    result.sort_by_key(|ep| std::cmp::Reverse(ep.added_at));
    Ok(result)
}

/// Add a custom endpoint to a provider
pub fn add_custom_endpoint(
    state: &AppState,
    app_type: AppType,
    provider_id: &str,
    url: String,
) -> Result<(), AppError> {
    let normalized = url.trim().trim_end_matches('/').to_string();
    if normalized.is_empty() {
        return Err(AppError::localized(
            "provider.endpoint.url_required",
            "URL 不能为空",
            "URL cannot be empty",
        ));
    }

    #[cfg(not(test))]
    if matches!(app_type, AppType::Codex) && !super::is_allowed_jimu_api_url(&normalized) {
        return Err(AppError::localized(
            "provider.codex.jimu_only",
            "JiMu_Now 仅支持 OpenAI 官方和 JiMu-API (api.jimu88.com / api2.jimu88.com) 节点",
            "JiMu_Now only supports OpenAI Official and JiMu-API (api.jimu88.com / api2.jimu88.com)",
        ));
    }

    state
        .db
        .add_custom_endpoint(&app_type, provider_id, &normalized)?;
    Ok(())
}

/// Remove a custom endpoint from a provider
pub fn remove_custom_endpoint(
    state: &AppState,
    app_type: AppType,
    provider_id: &str,
    url: String,
) -> Result<(), AppError> {
    let normalized = url.trim().trim_end_matches('/').to_string();
    state
        .db
        .remove_custom_endpoint(&app_type, provider_id, &normalized)?;
    Ok(())
}
