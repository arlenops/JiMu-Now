use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// 服务端锁定的默认图像模型；可通过 `JIMU_IMAGE_MODEL` 环境变量内部覆盖。
pub const FIXED_IMAGE_MODEL: &str = "chatgpt-image";

/// 本地回环代理场景下缺失 API Key 时使用的占位鉴权令牌。
pub const LOOPBACK_API_KEY_PLACEHOLDER: &str = "jimu-local-proxy";

const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageApiConfig {
    pub codex_home: PathBuf,
    pub base_url: String,
    pub generations_url: String,
    pub edits_url: String,
    pub api_key: String,
    pub is_loopback: bool,
    pub secrets: Vec<String>,
}

/// 解析图像模型：优先使用非空 `JIMU_IMAGE_MODEL` 环境变量，否则固定为 `FIXED_IMAGE_MODEL`。
pub fn resolve_image_model() -> String {
    if let Ok(model) = std::env::var("JIMU_IMAGE_MODEL") {
        let trimmed = model.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    FIXED_IMAGE_MODEL.to_string()
}

/// 解析 Codex 主目录：优先读取非空 `$CODEX_HOME`，否则回退到 `~/.codex`。
pub fn resolve_codex_home_dir() -> PathBuf {
    if let Some(raw) = std::env::var_os("CODEX_HOME") {
        let lossy = raw.to_string_lossy();
        let trimmed = lossy.trim();
        if !trimmed.is_empty() {
            return expand_tilde(trimmed);
        }
    }
    crate::config::get_home_dir().join(".codex")
}

pub(crate) fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return crate::config::get_home_dir();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        return rest
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .fold(crate::config::get_home_dir(), |acc, part| acc.join(part));
    }
    PathBuf::from(trimmed)
}

pub fn default_output_dir(codex_home: &Path) -> PathBuf {
    codex_home.join("generated_images")
}

/// 用已知凭据脱敏任意文本：按密钥长度降序精确替换为 `[REDACTED]`。
pub fn sanitize_text(text: &str, secrets: &[String]) -> String {
    let mut unique: Vec<&str> = secrets
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != LOOPBACK_API_KEY_PLACEHOLDER)
        .collect();
    unique.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    unique.dedup();

    let mut out = text.to_string();
    for secret in unique {
        out = out.replace(secret, "[REDACTED]");
    }
    out
}

pub(crate) fn sanitize_url_for_error(raw_url: &str, secrets: &[String]) -> String {
    let redacted_url = crate::redact_url_for_log_with_secrets(raw_url, secrets);
    sanitize_text(&redacted_url, secrets)
}

fn non_empty_str(val: Option<&toml::Value>) -> Option<String> {
    val.and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn is_loopback_url(url: &url::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let bare = host.trim_matches(['[', ']']);
    bare.eq_ignore_ascii_case("localhost")
        || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// 规范化 `base_url` 并派生 `/images/generations` 与 `/images/edits` 完整地址。
pub fn normalize_base_url(raw: &str) -> Result<(String, String, String, bool), String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|err| format!("Invalid base_url: {err}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
        return Err("Invalid base_url: must be an http or https URL with host".to_string());
    }

    let loopback = is_loopback_url(&parsed);
    let mut path = parsed.path().to_string();
    while path.ends_with('/') {
        path.pop();
    }

    const SUFFIXES: &[&str] = &[
        "/responses/compact",
        "/responses",
        "/chat/completions",
        "/images/generations",
        "/images/edits",
        "/images",
    ];
    let lower = path.to_ascii_lowercase();
    for suffix in SUFFIXES {
        if lower.ends_with(suffix) {
            path.truncate(path.len() - suffix.len());
            break;
        }
    }
    while path.ends_with('/') {
        path.pop();
    }
    if path.is_empty() || path == "/" {
        path = "/v1".to_string();
    }

    let mut base = parsed.clone();
    base.set_path(&path);

    let mut generations = parsed.clone();
    generations.set_path(&format!("{path}/images/generations"));

    let mut edits = parsed;
    edits.set_path(&format!("{path}/images/edits"));

    Ok((
        base.to_string(),
        generations.to_string(),
        edits.to_string(),
        loopback,
    ))
}

/// 每次工具调用时动态读取 Codex `config.toml` / `auth.json` 与环境变量。
pub fn resolve_runtime_config() -> Result<ImageApiConfig, String> {
    let codex_home = resolve_codex_home_dir();
    let mut secrets: Vec<String> = Vec::new();

    if let Some(env_openai) = non_empty_env("OPENAI_API_KEY") {
        secrets.push(env_openai);
    }

    let config_path = codex_home.join("config.toml");
    let config_doc: Option<toml::Table> = if config_path.is_file() {
        let text = std::fs::read_to_string(&config_path)
            .map_err(|e| format!("Failed to read Codex config.toml: {e}"))?;
        if text.trim().is_empty() {
            None
        } else {
            let parsed = toml::from_str::<toml::Table>(&text).map_err(|e| {
                let msg = format!(
                    "Failed to parse Codex config.toml: {}",
                    crate::error_for_log(&e.to_string())
                );
                sanitize_text(&msg, &secrets)
            })?;
            Some(parsed)
        }
    } else {
        None
    };

    let active_provider_id = config_doc
        .as_ref()
        .and_then(|doc| non_empty_str(doc.get("model_provider")));

    let active_provider_table = active_provider_id.as_deref().and_then(|id| {
        config_doc
            .as_ref()?
            .get("model_providers")?
            .as_table()?
            .get(id)?
            .as_table()
    });

    // 收集配置中可能存在的所有密钥，保证错误路径也会脱敏。
    if let Some(tbl) = active_provider_table {
        if let Some(tok) = non_empty_str(tbl.get("experimental_bearer_token")) {
            secrets.push(tok);
        }
        if let Some(env_name) = non_empty_str(tbl.get("env_key")) {
            if let Some(val) = non_empty_env(&env_name) {
                secrets.push(val);
            }
        }
    }
    if let Some(doc) = config_doc.as_ref() {
        if let Some(tok) = non_empty_str(doc.get("experimental_bearer_token")) {
            secrets.push(tok);
        }
        if let Some(env_name) = non_empty_str(doc.get("env_key")) {
            if let Some(val) = non_empty_env(&env_name) {
                secrets.push(val);
            }
        }
    }

    let auth_path = codex_home.join("auth.json");
    let auth_openai_key: Option<String> = if auth_path.is_file() {
        let text = std::fs::read_to_string(&auth_path).map_err(|e| {
            sanitize_text(&format!("Failed to read Codex auth.json: {e}"), &secrets)
        })?;
        if text.trim().is_empty() {
            None
        } else {
            let val: serde_json::Value = serde_json::from_str(&text)
                .map_err(|_| "Failed to parse Codex auth.json".to_string())?;
            val.get("OPENAI_API_KEY")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let owned = s.to_string();
                    secrets.push(owned.clone());
                    owned
                })
        }
    } else {
        None
    };

    let raw_base_url = active_provider_table
        .and_then(|tbl| non_empty_str(tbl.get("base_url")))
        .or_else(|| {
            config_doc
                .as_ref()
                .and_then(|doc| non_empty_str(doc.get("base_url")))
        })
        .or_else(|| {
            if matches!(active_provider_id.as_deref(), None | Some("openai")) {
                config_doc
                    .as_ref()
                    .and_then(|doc| non_empty_str(doc.get("openai_base_url")))
            } else {
                None
            }
        })
        .or_else(|| non_empty_env("OPENAI_BASE_URL"))
        .unwrap_or_else(|| DEFAULT_OPENAI_BASE_URL.to_string());

    if let Ok(parsed_raw) = url::Url::parse(raw_base_url.trim()) {
        if let Some(pass) = parsed_raw.password() {
            if !pass.is_empty() {
                secrets.push(pass.to_string());
            }
        }
    }

    let (base_url, generations_url, edits_url, is_loopback) =
        normalize_base_url(&raw_base_url).map_err(|e| sanitize_text(&e, &secrets))?;

    let env_key_token = active_provider_table
        .and_then(|tbl| non_empty_str(tbl.get("env_key")))
        .or_else(|| {
            config_doc
                .as_ref()
                .and_then(|doc| non_empty_str(doc.get("env_key")))
        })
        .and_then(|env_name| non_empty_env(&env_name));

    let bearer_token = active_provider_table
        .and_then(|tbl| non_empty_str(tbl.get("experimental_bearer_token")))
        .or_else(|| {
            config_doc
                .as_ref()
                .and_then(|doc| non_empty_str(doc.get("experimental_bearer_token")))
        });

    let api_key = bearer_token
        .or(env_key_token)
        .or(auth_openai_key)
        .or_else(|| non_empty_env("OPENAI_API_KEY"))
        .or_else(|| is_loopback.then(|| LOOPBACK_API_KEY_PLACEHOLDER.to_string()))
        .ok_or_else(|| {
            "No API key found in Codex config.toml (experimental_bearer_token / env_key), auth.json (OPENAI_API_KEY), or OPENAI_API_KEY environment variable".to_string()
        })?;

    if api_key != LOOPBACK_API_KEY_PLACEHOLDER {
        secrets.push(api_key.clone());
    }

    Ok(ImageApiConfig {
        codex_home,
        base_url,
        generations_url,
        edits_url,
        api_key,
        is_loopback,
        secrets,
    })
}
