use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};

use super::config::{
    default_output_dir, expand_tilde, is_loopback_url, resolve_image_model, resolve_runtime_config,
    sanitize_text, sanitize_url_for_error, ImageApiConfig,
};

const API_TIMEOUT: Duration = Duration::from_secs(210);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_ERROR_BODY_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub fn as_format_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    pub fn from_output_format(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "png" => Ok(Self::Png),
            "jpeg" | "jpg" => Ok(Self::Jpeg),
            "webp" => Ok(Self::Webp),
            other => Err(format!(
                "Invalid output_format '{other}': expected one of png, jpeg, webp"
            )),
        }
    }
}

/// 通过文件魔数检测图片格式（PNG / JPEG / WEBP）。
pub fn detect_image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        Some(ImageFormat::Png)
    } else if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        Some(ImageFormat::Jpeg)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else {
        None
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedImageFile {
    pub path: String,
    pub format: String,
    pub bytes: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageToolResult {
    pub files: Vec<SavedImageFile>,
    pub revised_prompts: Vec<String>,
    pub instruction: String,
}

#[derive(Debug)]
struct CommonOptions {
    prompt: String,
    output_path: Option<String>,
    output_dir: Option<String>,
    size: Option<String>,
    quality: Option<String>,
    background: Option<String>,
    output_format: Option<String>,
    response_format: Option<String>,
    n: Option<u8>,
    overwrite: bool,
}

fn optional_non_empty_str(
    args: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<String>, String> {
    let Some(val) = args.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(s) = val.as_str() else {
        return Err(format!("Parameter '{key}' must be a string"));
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

fn parse_common_options(args: &Value) -> Result<CommonOptions, String> {
    let obj = args
        .as_object()
        .ok_or_else(|| "Tool arguments must be a JSON object".to_string())?;

    let prompt = obj
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required non-empty 'prompt' parameter".to_string())?
        .to_string();

    let output_path = optional_non_empty_str(obj, "output_path")?;
    let output_dir = optional_non_empty_str(obj, "output_dir")?;
    let size = optional_non_empty_str(obj, "size")?;
    let quality = optional_non_empty_str(obj, "quality")?;
    let background = optional_non_empty_str(obj, "background")?;

    let output_format = match optional_non_empty_str(obj, "output_format")? {
        Some(raw) => Some(
            ImageFormat::from_output_format(&raw)?
                .as_format_str()
                .to_string(),
        ),
        None => None,
    };

    let response_format = match optional_non_empty_str(obj, "response_format")? {
        Some(raw) => {
            let norm = raw.to_ascii_lowercase();
            if !matches!(norm.as_str(), "b64_json" | "url") {
                return Err(format!(
                    "Invalid response_format '{raw}': expected 'b64_json' or 'url'"
                ));
            }
            Some(norm)
        }
        None => None,
    };

    let n = match obj.get("n") {
        None | Some(Value::Null) => None,
        Some(val) => {
            let num = val
                .as_i64()
                .ok_or_else(|| "Parameter 'n' must be an integer between 1 and 10".to_string())?;
            if !(1..=10).contains(&num) {
                return Err(format!("Parameter 'n' must be between 1 and 10, got {num}"));
            }
            Some(num as u8)
        }
    };

    let overwrite = match obj.get("overwrite") {
        None | Some(Value::Null) => false,
        Some(val) => val
            .as_bool()
            .ok_or_else(|| "Parameter 'overwrite' must be a boolean".to_string())?,
    };

    Ok(CommonOptions {
        prompt,
        output_path,
        output_dir,
        size,
        quality,
        background,
        output_format,
        response_format,
        n,
        overwrite,
    })
}

fn build_http_client(timeout: Duration, no_proxy: bool) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder().timeout(timeout);
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

pub async fn generate_image(args: &Value) -> Result<ImageToolResult, String> {
    let opts = parse_common_options(args)?;
    let cfg = resolve_runtime_config()?;
    let result = generate_image_with_config(&opts, &cfg, None).await;
    result.map_err(|err| sanitize_text(&err, &cfg.secrets))
}

async fn generate_image_with_config(
    opts: &CommonOptions,
    cfg: &ImageApiConfig,
    cwd_override: Option<&Path>,
) -> Result<ImageToolResult, String> {
    let model = resolve_image_model();
    let mut body = serde_json::Map::new();
    // 始终使用服务端锁定模型，忽略调用方可能传入的 `model`。
    body.insert("model".to_string(), json!(model));
    body.insert("prompt".to_string(), json!(opts.prompt));
    if let Some(n) = opts.n {
        body.insert("n".to_string(), json!(n));
    }
    if let Some(ref size) = opts.size {
        body.insert("size".to_string(), json!(size));
    }
    if let Some(ref quality) = opts.quality {
        body.insert("quality".to_string(), json!(quality));
    }
    if let Some(ref background) = opts.background {
        body.insert("background".to_string(), json!(background));
    }
    if let Some(ref output_format) = opts.output_format {
        body.insert("output_format".to_string(), json!(output_format));
    }
    if let Some(ref response_format) = opts.response_format {
        body.insert("response_format".to_string(), json!(response_format));
    }

    let client = build_http_client(API_TIMEOUT, cfg.is_loopback)
        .map_err(|e| sanitize_text(&e, &cfg.secrets))?;

    let response = client
        .post(&cfg.generations_url)
        .bearer_auth(&cfg.api_key)
        .json(&Value::Object(body))
        .send()
        .await
        .map_err(|err| {
            let safe_url = sanitize_url_for_error(&cfg.generations_url, &cfg.secrets);
            sanitize_text(
                &format!("Image generation request to {safe_url} failed: {err}"),
                &cfg.secrets,
            )
        })?;

    handle_api_response(response, opts, cfg, cwd_override).await
}

pub async fn edit_image(args: &Value) -> Result<ImageToolResult, String> {
    let opts = parse_common_options(args)?;
    let obj = args
        .as_object()
        .ok_or_else(|| "Tool arguments must be a JSON object".to_string())?;

    let image_paths = obj.get("images").and_then(Value::as_array).ok_or_else(|| {
        "Missing required 'images' parameter (array of local image paths)".to_string()
    })?;
    if image_paths.is_empty() {
        return Err("Parameter 'images' must contain at least one local image path".to_string());
    }
    let mut parsed_images = Vec::with_capacity(image_paths.len());
    for (idx, item) in image_paths.iter().enumerate() {
        let p = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("images[{idx}] must be a non-empty path string"))?;
        parsed_images.push(expand_tilde(p));
    }

    let mask_path = optional_non_empty_str(obj, "mask")?.map(|s| expand_tilde(&s));
    let cfg = resolve_runtime_config()?;
    let result =
        edit_image_with_config(&opts, &parsed_images, mask_path.as_deref(), &cfg, None).await;
    result.map_err(|err| sanitize_text(&err, &cfg.secrets))
}

async fn edit_image_with_config(
    opts: &CommonOptions,
    image_paths: &[PathBuf],
    mask_path: Option<&Path>,
    cfg: &ImageApiConfig,
    cwd_override: Option<&Path>,
) -> Result<ImageToolResult, String> {
    let model = resolve_image_model();
    let boundary = format!("----jimu-image-{}", uuid::Uuid::new_v4().simple());
    let mut multipart_body = Vec::new();

    push_text_part(&mut multipart_body, &boundary, "model", &model);
    push_text_part(&mut multipart_body, &boundary, "prompt", &opts.prompt);
    if let Some(n) = opts.n {
        push_text_part(&mut multipart_body, &boundary, "n", &n.to_string());
    }
    if let Some(ref size) = opts.size {
        push_text_part(&mut multipart_body, &boundary, "size", size);
    }
    if let Some(ref quality) = opts.quality {
        push_text_part(&mut multipart_body, &boundary, "quality", quality);
    }
    if let Some(ref background) = opts.background {
        push_text_part(&mut multipart_body, &boundary, "background", background);
    }
    if let Some(ref output_format) = opts.output_format {
        push_text_part(
            &mut multipart_body,
            &boundary,
            "output_format",
            output_format,
        );
    }
    if let Some(ref response_format) = opts.response_format {
        push_text_part(
            &mut multipart_body,
            &boundary,
            "response_format",
            response_format,
        );
    }

    let image_field_name = if image_paths.len() == 1 {
        "image"
    } else {
        "image[]"
    };

    for path in image_paths {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("Failed to read image '{}': {e}", path.display()))?;
        let fmt = detect_image_format(&bytes).ok_or_else(|| {
            format!(
                "Unsupported image format for '{}': expected PNG, JPEG, or WEBP",
                path.display()
            )
        })?;
        let fallback_name = format!("image.{}", fmt.extension());
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&fallback_name);
        push_file_part(
            &mut multipart_body,
            &boundary,
            image_field_name,
            filename,
            fmt.mime_type(),
            &bytes,
        );
    }

    if let Some(mask_path) = mask_path {
        let bytes = std::fs::read(mask_path)
            .map_err(|e| format!("Failed to read mask '{}': {e}", mask_path.display()))?;
        let fmt = detect_image_format(&bytes).ok_or_else(|| {
            format!(
                "Unsupported mask image format for '{}': expected PNG",
                mask_path.display()
            )
        })?;
        if fmt != ImageFormat::Png {
            return Err(format!(
                "Mask image '{}' must be PNG, detected {}",
                mask_path.display(),
                fmt.as_format_str()
            ));
        }
        let filename = mask_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("mask.png");
        push_file_part(
            &mut multipart_body,
            &boundary,
            "mask",
            filename,
            ImageFormat::Png.mime_type(),
            &bytes,
        );
    }

    multipart_body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let client = build_http_client(API_TIMEOUT, cfg.is_loopback)
        .map_err(|e| sanitize_text(&e, &cfg.secrets))?;

    let response = client
        .post(&cfg.edits_url)
        .bearer_auth(&cfg.api_key)
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(multipart_body)
        .send()
        .await
        .map_err(|err| {
            let safe_url = sanitize_url_for_error(&cfg.edits_url, &cfg.secrets);
            sanitize_text(
                &format!("Image edit request to {safe_url} failed: {err}"),
                &cfg.secrets,
            )
        })?;

    handle_api_response(response, opts, cfg, cwd_override).await
}

fn sanitize_header_param(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n' | '\\'))
        .collect()
}

fn push_text_part(buf: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    let safe_name = sanitize_header_param(name);
    buf.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{safe_name}\"\r\n\r\n")
            .as_bytes(),
    );
    buf.extend_from_slice(value.as_bytes());
    buf.extend_from_slice(b"\r\n");
}

fn push_file_part(
    buf: &mut Vec<u8>,
    boundary: &str,
    name: &str,
    filename: &str,
    content_type: &str,
    bytes: &[u8],
) {
    let safe_name = sanitize_header_param(name);
    let safe_filename = sanitize_header_param(filename);
    buf.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{safe_name}\"; filename=\"{safe_filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    buf.extend_from_slice(bytes);
    buf.extend_from_slice(b"\r\n");
}

async fn handle_api_response(
    response: reqwest::Response,
    opts: &CommonOptions,
    cfg: &ImageApiConfig,
    cwd_override: Option<&Path>,
) -> Result<ImageToolResult, String> {
    let status = response.status();
    let body_text = response.text().await.map_err(|err| {
        sanitize_text(
            &format!("Failed to read API response body: {err}"),
            &cfg.secrets,
        )
    })?;

    if !status.is_success() {
        let sanitized_body = sanitize_text(&body_text, &cfg.secrets);
        let snippet: String = sanitized_body.chars().take(MAX_ERROR_BODY_CHARS).collect();
        return Err(format!("Images API returned HTTP {status}: {snippet}"));
    }

    let payload: Value = serde_json::from_str(&body_text).map_err(|err| {
        sanitize_text(
            &format!("Failed to parse Images API JSON response: {err}"),
            &cfg.secrets,
        )
    })?;

    let items = payload
        .get("data")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| {
            sanitize_text(
                &format!("Images API response missing non-empty 'data' array: {body_text}"),
                &cfg.secrets,
            )
        })?;

    let batch_tag = format!(
        "image-{}-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S"),
        &uuid::Uuid::new_v4().simple().to_string()[..6]
    );
    let mut used_paths = HashSet::new();
    let mut saved_files = Vec::with_capacity(items.len());
    let mut revised_prompts = Vec::new();

    for (index, item) in items.iter().enumerate() {
        if let Some(rp) = item
            .get("revised_prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            revised_prompts.push(rp.to_string());
        }

        let image_bytes = extract_item_bytes(item, cfg).await?;
        let detected = detect_image_format(&image_bytes);
        let fallback_fmt = opts
            .output_format
            .as_deref()
            .and_then(|s| ImageFormat::from_output_format(s).ok())
            .unwrap_or(ImageFormat::Png);
        let actual_format = detected.unwrap_or(fallback_fmt);

        let target_path = resolve_output_target(
            opts.output_path.as_deref(),
            opts.output_dir.as_deref(),
            &cfg.codex_home,
            cwd_override,
            &batch_tag,
            index,
            opts.overwrite,
            actual_format.extension(),
            &mut used_paths,
        )?;

        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Failed to create output directory '{}': {e}",
                    parent.display()
                )
            })?;
        }
        std::fs::write(&target_path, &image_bytes)
            .map_err(|e| format!("Failed to write image '{}': {e}", target_path.display()))?;

        saved_files.push(SavedImageFile {
            path: target_path.to_string_lossy().to_string(),
            format: actual_format.as_format_str().to_string(),
            bytes: image_bytes.len(),
        });
    }

    Ok(ImageToolResult {
        files: saved_files,
        revised_prompts,
        instruction: "Images saved locally. Immediately call view_image on each returned file path to inspect and show the image(s) to the user, and report the exact local file path(s).".to_string(),
    })
}

async fn extract_item_bytes(item: &Value, cfg: &ImageApiConfig) -> Result<Vec<u8>, String> {
    if let Some(b64) = item
        .get("b64_json")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return decode_base64_or_data_url(b64);
    }

    if let Some(raw_url) = item
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if raw_url.starts_with("data:") {
            return decode_data_url(raw_url);
        }
        let parsed = url::Url::parse(raw_url).map_err(|e| {
            sanitize_text(&format!("Invalid image download URL: {e}"), &cfg.secrets)
        })?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(format!(
                "Unsupported image download URL scheme '{}'",
                parsed.scheme()
            ));
        }
        let loopback = is_loopback_url(&parsed);
        let client = build_http_client(DOWNLOAD_TIMEOUT, loopback)?;
        let resp = client.get(parsed).send().await.map_err(|err| {
            let safe_url = sanitize_url_for_error(raw_url, &cfg.secrets);
            sanitize_text(
                &format!("Failed to download image from {safe_url}: {err}"),
                &cfg.secrets,
            )
        })?;
        let status = resp.status();
        if !status.is_success() {
            let safe_url = sanitize_url_for_error(raw_url, &cfg.secrets);
            return Err(format!(
                "Downloading image from {safe_url} returned HTTP {status}"
            ));
        }
        let bytes = resp.bytes().await.map_err(|err| {
            sanitize_text(
                &format!("Failed reading downloaded image bytes: {err}"),
                &cfg.secrets,
            )
        })?;
        return Ok(bytes.to_vec());
    }

    Err("Images API data item contains neither 'b64_json' nor 'url'".to_string())
}

pub(crate) fn decode_base64_or_data_url(raw: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("data:") {
        decode_data_url(trimmed)
    } else {
        decode_base64_payload(trimmed)
    }
}

fn decode_data_url(raw: &str) -> Result<Vec<u8>, String> {
    let Some(rest) = raw.strip_prefix("data:") else {
        return Err("Invalid data URL".to_string());
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return Err("Malformed data URL: missing comma separator".to_string());
    };
    if !meta.to_ascii_lowercase().contains(";base64") {
        return Err("Unsupported data URL encoding: expected base64".to_string());
    }
    decode_base64_payload(payload)
}

fn decode_base64_payload(payload: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Err("Empty base64 image payload".to_string());
    }
    STANDARD
        .decode(&cleaned)
        .or_else(|_| STANDARD_NO_PAD.decode(&cleaned))
        .map_err(|e| format!("Failed to decode base64 image payload: {e}"))
}

pub(crate) fn is_dir_writable(dir: &Path) -> bool {
    dir.is_dir() && tempfile::NamedTempFile::new_in(dir).is_ok()
}

fn resolve_relative_base(cwd_override: Option<&Path>, default_dir: &Path) -> PathBuf {
    let cwd = cwd_override
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    match cwd {
        Some(dir) if is_dir_writable(&dir) => dir,
        _ => default_dir.to_path_buf(),
    }
}

fn resolve_output_dir_path(
    output_dir: Option<&str>,
    default_dir: &Path,
    cwd_override: Option<&Path>,
) -> PathBuf {
    let Some(raw) = output_dir.map(str::trim).filter(|s| !s.is_empty()) else {
        return default_dir.to_path_buf();
    };
    let path = expand_tilde(raw);
    if path.is_absolute() {
        path
    } else {
        resolve_relative_base(cwd_override, default_dir).join(path)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_output_target(
    output_path: Option<&str>,
    output_dir: Option<&str>,
    codex_home: &Path,
    cwd_override: Option<&Path>,
    batch_tag: &str,
    index: usize,
    overwrite: bool,
    actual_ext: &str,
    used_paths: &mut HashSet<PathBuf>,
) -> Result<PathBuf, String> {
    let default_dir = default_output_dir(codex_home);

    let (dir, stem, final_ext) = if let Some(raw_out) =
        output_path.map(str::trim).filter(|s| !s.is_empty())
    {
        let expanded = expand_tilde(raw_out);
        let looks_like_dir = raw_out.ends_with('/') || raw_out.ends_with('\\') || expanded.is_dir();

        if looks_like_dir {
            let resolved_dir = if expanded.is_absolute() {
                expanded
            } else if output_dir.is_some() {
                resolve_output_dir_path(output_dir, &default_dir, cwd_override).join(expanded)
            } else {
                resolve_relative_base(cwd_override, &default_dir).join(expanded)
            };
            (resolved_dir, batch_tag.to_string(), actual_ext.to_string())
        } else {
            let resolved_file = if expanded.is_absolute() {
                expanded
            } else if output_dir.is_some() {
                resolve_output_dir_path(output_dir, &default_dir, cwd_override).join(expanded)
            } else {
                resolve_relative_base(cwd_override, &default_dir).join(expanded)
            };

            let parent = resolved_file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| default_dir.clone());

            let raw_name = resolved_file
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(batch_tag);

            let (stem, ext) = match resolved_file.extension().and_then(|e| e.to_str()) {
                Some(e)
                    if matches!(
                        e.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "webp"
                    ) =>
                {
                    let s = resolved_file
                        .file_stem()
                        .and_then(|st| st.to_str())
                        .filter(|st| !st.is_empty())
                        .unwrap_or(batch_tag);
                    (s.to_string(), actual_ext.to_string())
                }
                _ => (raw_name.to_string(), actual_ext.to_string()),
            };

            (parent, stem, ext)
        }
    } else {
        let dir = resolve_output_dir_path(output_dir, &default_dir, cwd_override);
        (dir, batch_tag.to_string(), actual_ext.to_string())
    };

    let chosen = if index == 0 {
        let first = dir.join(format!("{stem}.{final_ext}"));
        if (overwrite || !first.exists()) && !used_paths.contains(&first) {
            first
        } else {
            let mut k = 2usize;
            loop {
                let candidate = dir.join(format!("{stem}-{k}.{final_ext}"));
                if !candidate.exists() && !used_paths.contains(&candidate) {
                    break candidate;
                }
                k += 1;
            }
        }
    } else {
        let mut k = index + 1;
        loop {
            let candidate = dir.join(format!("{stem}-{k}.{final_ext}"));
            if (overwrite || !candidate.exists()) && !used_paths.contains(&candidate) {
                break candidate;
            }
            k += 1;
        }
    };

    used_paths.insert(chosen.clone());
    Ok(chosen)
}
