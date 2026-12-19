use std::collections::HashSet;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};
use serial_test::serial;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use super::api::{
    detect_image_format, edit_image, generate_image, resolve_output_target, ImageFormat,
};
use super::config::{
    normalize_base_url, resolve_codex_home_dir, resolve_image_model, resolve_runtime_config,
    sanitize_text, save_stored_image_mcp_config, ImageAuthSource, StoredImageMcpConfig,
    FIXED_IMAGE_MODEL, LOOPBACK_API_KEY_PLACEHOLDER,
};
use super::protocol::{handle_message, serve_stream, tools_list_value};
use crate::test_support::{EnvVars, TestHome};

const PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
];
const JPEG_BYTES: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46];
const WEBP_BYTES: &[u8] = b"RIFF\x24\x00\x00\x00WEBPVP8 ";

#[derive(Clone, Default)]
struct CapturedRequest {
    path: String,
    auth: Option<String>,
    content_type: Option<String>,
    body: Vec<u8>,
}

async fn spawn_mock_image_server(
    router: Router,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock listener");
    let addr = listener.local_addr().expect("mock local_addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (addr, handle)
}

#[tokio::test]
async fn protocol_handles_ndjson_and_content_length_framing_and_ignores_notifications() {
    // 1) NDJSON request + notification (must not emit response for notification)
    let ndjson_input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\"}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\"}\n"
    );
    let mut ndjson_out = Vec::new();
    serve_stream(Cursor::new(ndjson_input.as_bytes()), &mut ndjson_out)
        .await
        .expect("serve ndjson");

    let out_str = String::from_utf8(ndjson_out).expect("utf8 ndjson out");
    let lines: Vec<&str> = out_str.lines().collect();
    assert_eq!(
        lines.len(),
        3,
        "notification must produce zero output: {out_str}"
    );

    let init_resp: Value = serde_json::from_str(lines[0]).expect("init json");
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "jimu-image");
    assert!(init_resp["result"]["instructions"]
        .as_str()
        .is_some_and(|s| s.contains("preview_image")));

    let ping_resp: Value = serde_json::from_str(lines[1]).expect("ping json");
    assert_eq!(ping_resp["id"], 2);
    assert_eq!(ping_resp["result"], json!({}));

    let tools_resp: Value = serde_json::from_str(lines[2]).expect("tools json");
    assert_eq!(tools_resp["id"], 3);
    let tools = tools_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 3);
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, vec!["generate_image", "edit_image", "preview_image"]);
    for tool in tools {
        let props = tool["inputSchema"]["properties"]
            .as_object()
            .expect("properties");
        assert!(
            !props.contains_key("model"),
            "model must be omitted from inputSchema for {}",
            tool["name"]
        );
    }

    // 2) Content-Length framing (including extra header before Content-Length)
    let ping_body = r#"{"jsonrpc":"2.0","id":"cl-1","method":"ping"}"#;
    let notif_body =
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":99}}"#;
    let framed_input = format!(
        "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}Content-Length: {}\r\n\r\n{}",
        notif_body.len(),
        notif_body,
        ping_body.len(),
        ping_body
    );
    let mut framed_out = Vec::new();
    serve_stream(Cursor::new(framed_input.as_bytes()), &mut framed_out)
        .await
        .expect("serve content-length");

    let framed_str = String::from_utf8(framed_out).expect("utf8 framed out");
    assert!(framed_str.starts_with("Content-Length: "), "{framed_str}");
    let (_, body_part) = framed_str.split_once("\r\n\r\n").expect("header separator");
    let cl_resp: Value = serde_json::from_str(body_part).expect("cl json");
    assert_eq!(cl_resp["id"], "cl-1");
    assert_eq!(cl_resp["result"], json!({}));
}

#[test]
fn base_url_normalization_handles_codex_suffixes_and_root_paths() {
    let cases = [
        (
            "https://api.openai.com",
            "https://api.openai.com/v1/images/generations",
        ),
        (
            "https://api.openai.com/",
            "https://api.openai.com/v1/images/generations",
        ),
        (
            "https://api.openai.com/v1",
            "https://api.openai.com/v1/images/generations",
        ),
        (
            "https://api.openai.com/v1/",
            "https://api.openai.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/responses",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/v1/responses/",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/v1/responses/compact",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/v1/chat/completions",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/v1/images/generations",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/v1/images/edits/",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://relay.example.com/v1/images",
            "https://relay.example.com/v1/images/generations",
        ),
        (
            "https://gateway.example.com/openai/v1/responses?api-version=2026-01",
            "https://gateway.example.com/openai/v1/images/generations?api-version=2026-01",
        ),
    ];
    for (input, expected_gen) in cases {
        let (_, gen_url, edit_url, loopback) =
            normalize_base_url(input).unwrap_or_else(|e| panic!("failed on {input}: {e}"));
        assert_eq!(gen_url, expected_gen, "input={input}");
        assert_eq!(
            edit_url,
            expected_gen.replace("/images/generations", "/images/edits"),
            "input={input}"
        );
        assert!(!loopback);
    }

    for loopback_url in [
        "http://127.0.0.1:15721/v1",
        "http://localhost:8080/responses",
        "http://[::1]:9000",
    ] {
        let (_, _, _, loopback) = normalize_base_url(loopback_url).expect("loopback url");
        assert!(loopback, "expected loopback for {loopback_url}");
    }
}

#[test]
#[serial]
fn config_requires_jimu_key_and_resolves_session_or_loopback() {
    let home = TestHome::new();
    let custom_codex = home.path().join("custom-codex");
    std::fs::create_dir_all(&custom_codex).expect("mkdir");

    // 即使 CODEX_HOME 下存在 config.toml / auth.json，未配置 JiMuKey 时也必须明确报错
    std::fs::write(
        custom_codex.join("config.toml"),
        "base_url = \"https://relay.example.com/v1\"\nexperimental_bearer_token = \"sk-codex-should-not-be-used\"\n",
    )
    .expect("write config.toml");
    std::fs::write(
        custom_codex.join("auth.json"),
        r#"{"OPENAI_API_KEY": "sk-auth-json"}"#,
    )
    .expect("write auth.json");

    let _env = EnvVars::new()
        .set("CODEX_HOME", &custom_codex)
        .remove("JIMU_IMAGE_CONFIG_PATH");

    assert_eq!(resolve_codex_home_dir(), custom_codex);

    let err_missing = resolve_runtime_config().expect_err("missing config must error");
    assert!(err_missing.contains("未配置 JiMu 生图分组密钥"), "{err_missing}");

    // 1. Legacy FollowCodex or Custom configs must also be rejected cleanly
    for legacy_source in [ImageAuthSource::FollowCodex, ImageAuthSource::Custom] {
        save_stored_image_mcp_config(&StoredImageMcpConfig {
            auth_source: legacy_source,
            model: Some("gpt-image-1".into()),
            jimu_key_id: None,
            jimu_key_name: None,
            jimu_group_id: None,
            jimu_group_name: None,
            base_url: Some("https://relay.example.com/v1".into()),
            api_key: Some("sk-legacy-custom".into()),
            return_preview: false,
        })
        .expect("write legacy config");
        let err_legacy = resolve_runtime_config().expect_err("legacy source must error");
        assert!(err_legacy.contains("未配置 JiMu 生图分组密钥"), "{err_legacy}");
    }

    // 2. JimuKey resolves key from jimu-account.json when stored api_key is None
    let session_dir = crate::config::get_app_config_dir();
    std::fs::create_dir_all(&session_dir).expect("mkdir session dir");
    std::fs::write(
        session_dir.join("jimu-account.json"),
        serde_json::to_vec_pretty(&json!({
            "cachedKeys": [
                { "id": 501, "key": "sk-from-session-cache" }
            ]
        }))
        .unwrap(),
    )
    .expect("write jimu session");

    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(501),
        jimu_key_name: Some("img-key".into()),
        jimu_group_id: Some(8),
        jimu_group_name: Some("生图专线".into()),
        base_url: Some("https://relay.example.com/v1/responses".into()),
        api_key: None,
        return_preview: false,
    })
    .expect("write jimu config");

    let cfg = resolve_runtime_config().expect("resolve jimu session key");
    assert_eq!(
        cfg.generations_url,
        "https://relay.example.com/v1/images/generations"
    );
    assert_eq!(cfg.api_key, "sk-from-session-cache");
    assert!(cfg.secrets.contains(&"sk-from-session-cache".to_string()));

    // 3. Loopback base_url fallback without stored/session key (test-only loopback override)
    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(999),
        jimu_key_name: None,
        jimu_group_id: None,
        jimu_group_name: None,
        base_url: Some("http://127.0.0.1:15721/v1".into()),
        api_key: None,
        return_preview: false,
    })
    .expect("write loopback jimu config");
    let cfg = resolve_runtime_config().expect("loopback fallback");
    assert!(cfg.is_loopback);
    assert_eq!(cfg.api_key, LOOPBACK_API_KEY_PLACEHOLDER);

    // 4. Remote host without any resolved key must fail clearly
    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(999),
        jimu_key_name: None,
        jimu_group_id: None,
        jimu_group_name: None,
        base_url: Some("https://api.jimu88.com/v1".into()),
        api_key: None,
        return_preview: false,
    })
    .expect("write missing key jimu config");
    assert!(resolve_runtime_config().is_err());
}

#[test]
fn detect_image_format_and_collision_avoidance_and_non_writable_cwd_fallback() {
    assert_eq!(detect_image_format(PNG_BYTES), Some(ImageFormat::Png));
    assert_eq!(detect_image_format(JPEG_BYTES), Some(ImageFormat::Jpeg));
    assert_eq!(detect_image_format(WEBP_BYTES), Some(ImageFormat::Webp));
    assert_eq!(detect_image_format(b"not-an-image"), None);

    let tmp = tempfile::tempdir().expect("tempdir");
    let codex_home = tmp.path().join(".codex");
    let writable_cwd = tmp.path().join("cwd");
    std::fs::create_dir_all(&writable_cwd).expect("mkdir cwd");

    // Relative path with non-writable cwd ("/") falls back to $CODEX_HOME/generated_images/
    let mut used = HashSet::new();
    let fallback_path = resolve_output_target(
        Some("cat.png"),
        None,
        &codex_home,
        Some(PathBuf::from("/").as_path()),
        "batch-1",
        0,
        false,
        "jpg",
        &mut used,
    )
    .expect("resolve fallback");
    assert_eq!(
        fallback_path,
        codex_home.join("generated_images").join("cat.jpg")
    );

    // Writable cwd collision avoidance (-2, -3) and n > 1
    let existing = writable_cwd.join("hero.png");
    std::fs::write(&existing, PNG_BYTES).expect("seed hero.png");
    let existing_2 = writable_cwd.join("hero-2.png");
    std::fs::write(&existing_2, PNG_BYTES).expect("seed hero-2.png");

    let mut batch_used = HashSet::new();
    let first = resolve_output_target(
        Some("hero.jpg"),
        None,
        &codex_home,
        Some(&writable_cwd),
        "batch-2",
        0,
        false,
        "png",
        &mut batch_used,
    )
    .expect("first");
    assert_eq!(first, writable_cwd.join("hero-3.png"));

    let second = resolve_output_target(
        Some("hero.jpg"),
        None,
        &codex_home,
        Some(&writable_cwd),
        "batch-2",
        1,
        false,
        "png",
        &mut batch_used,
    )
    .expect("second");
    assert_eq!(second, writable_cwd.join("hero-4.png"));

    // Overwrite true replaces index 0 directly
    let mut ow_used = HashSet::new();
    let overwritten = resolve_output_target(
        Some("hero.png"),
        None,
        &codex_home,
        Some(&writable_cwd),
        "batch-3",
        0,
        true,
        "png",
        &mut ow_used,
    )
    .expect("overwrite");
    assert_eq!(overwritten, existing);
}

#[tokio::test]
#[serial]
async fn generate_and_edit_image_against_mock_http_server_and_redact_secrets() {
    let home = TestHome::new();
    let codex_home = home.path().join(".codex");
    std::fs::create_dir_all(&codex_home).expect("mkdir codex");

    let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
    let cap_gen = Arc::clone(&captured);
    let cap_edit = Arc::clone(&captured);
    let cap_err = Arc::clone(&captured);

    let router = Router::new()
        .route(
            "/v1/images/generations",
            post(move |headers: HeaderMap, body: Bytes| {
                let cap = Arc::clone(&cap_gen);
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let content_type = headers
                        .get(axum::http::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    cap.lock().await.push(CapturedRequest {
                        path: "/v1/images/generations".to_string(),
                        auth,
                        content_type,
                        body: body.to_vec(),
                    });
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [
                                {
                                    // Return JPEG bytes even though caller asks for .png
                                    "b64_json": STANDARD.encode(JPEG_BYTES),
                                    "revised_prompt": "a cute orange cat"
                                },
                                {
                                    // Return data URL WEBP
                                    "b64_json": format!("data:image/webp;base64,{}", STANDARD.encode(WEBP_BYTES))
                                }
                            ]
                        })),
                    )
                }
            }),
        )
        .route(
            "/v1/images/edits",
            post(move |headers: HeaderMap, body: Bytes| {
                let cap = Arc::clone(&cap_edit);
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let content_type = headers
                        .get(axum::http::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    cap.lock().await.push(CapturedRequest {
                        path: "/v1/images/edits".to_string(),
                        auth,
                        content_type,
                        body: body.to_vec(),
                    });
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [{
                                "b64_json": STANDARD.encode(PNG_BYTES)
                            }]
                        })),
                    )
                }
            }),
        )
        .route(
            "/fail/v1/images/generations",
            post(move |headers: HeaderMap, body: Bytes| {
                let cap = Arc::clone(&cap_err);
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    cap.lock().await.push(CapturedRequest {
                        path: "/fail/v1/images/generations".to_string(),
                        auth: auth.clone(),
                        content_type: None,
                        body: body.to_vec(),
                    });
                    (
                        StatusCode::UNAUTHORIZED,
                        format!("Upstream rejected token sk-secret-999888777: {auth:?}"),
                    )
                }
            }),
        );

    let (addr, server_handle) = spawn_mock_image_server(router).await;
    let secret_key = "sk-secret-999888777";
    let _env = EnvVars::new()
        .set("CODEX_HOME", &codex_home)
        .remove("JIMU_IMAGE_CONFIG_PATH")
        .remove("JIMU_IMAGE_MODEL");

    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(1),
        jimu_key_name: Some("test-image-key".into()),
        jimu_group_id: Some(1),
        jimu_group_name: Some("生图专线".into()),
        base_url: Some(format!("http://{addr}/v1")),
        api_key: Some(secret_key.to_string()),
        return_preview: false,
    })
    .expect("save image mcp config");

    assert_eq!(resolve_image_model(), FIXED_IMAGE_MODEL);

    let out_dir = home.path().join("outputs");
    std::fs::create_dir_all(&out_dir).expect("mkdir out");

    // 1. Test generate_image (also tries passing model override which MUST be ignored)
    let gen_out = out_dir.join("cat.png");
    let gen_res = generate_image(&json!({
        "prompt": "draw a cat",
        "model": "dall-e-3",
        "output_path": gen_out.to_string_lossy(),
        "n": 2
    }))
    .await
    .expect("generate_image ok");

    assert_eq!(gen_res.files.len(), 2);
    assert_eq!(gen_res.files[0].format, "jpeg");
    assert!(gen_res.files[0].path.ends_with("cat.jpg"));
    assert_eq!(std::fs::read(&gen_res.files[0].path).unwrap(), JPEG_BYTES);
    assert_eq!(gen_res.files[1].format, "webp");
    assert!(gen_res.files[1].path.ends_with("cat-2.webp"));
    assert_eq!(std::fs::read(&gen_res.files[1].path).unwrap(), WEBP_BYTES);
    assert_eq!(gen_res.revised_prompts, vec!["a cute orange cat"]);
    assert!(gen_res.instruction.contains("preview_image"));
    assert!(gen_res.instruction.contains("Do NOT call view_image"));

    // 2. Test edit_image with multiple images + PNG mask
    let img1 = out_dir.join("src1.png");
    let img2 = out_dir.join("src2.jpg");
    let mask = out_dir.join("mask.png");
    std::fs::write(&img1, PNG_BYTES).unwrap();
    std::fs::write(&img2, JPEG_BYTES).unwrap();
    std::fs::write(&mask, PNG_BYTES).unwrap();

    let edit_out = out_dir.join("edited.webp");
    let edit_res = edit_image(&json!({
        "prompt": "make background sunset",
        "model": "gpt-image-override",
        "images": [img1.to_string_lossy(), img2.to_string_lossy()],
        "mask": mask.to_string_lossy(),
        "output_path": edit_out.to_string_lossy()
    }))
    .await
    .expect("edit_image ok");

    assert_eq!(edit_res.files.len(), 1);
    assert_eq!(edit_res.files[0].format, "png");
    assert!(edit_res.files[0].path.ends_with("edited.png"));
    assert_eq!(std::fs::read(&edit_res.files[0].path).unwrap(), PNG_BYTES);

    // Verify captured HTTP payloads
    {
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 2);

        let gen_req = &reqs[0];
        assert_eq!(gen_req.path, "/v1/images/generations");
        assert_eq!(gen_req.auth.as_deref(), Some("Bearer sk-secret-999888777"));
        let gen_json: Value = serde_json::from_slice(&gen_req.body).expect("gen json");
        assert_eq!(gen_json["model"], FIXED_IMAGE_MODEL);
        assert_eq!(gen_json["prompt"], "draw a cat");
        assert_eq!(gen_json["n"], 2);

        let edit_req = &reqs[1];
        assert_eq!(edit_req.path, "/v1/images/edits");
        assert_eq!(edit_req.auth.as_deref(), Some("Bearer sk-secret-999888777"));
        let ct = edit_req.content_type.as_deref().unwrap_or("");
        assert!(ct.starts_with("multipart/form-data; boundary="), "{ct}");
        let body_lossy = String::from_utf8_lossy(&edit_req.body);
        assert!(body_lossy.contains("name=\"model\"\r\n\r\nchatgpt-image"));
        assert!(body_lossy.contains("name=\"prompt\"\r\n\r\nmake background sunset"));
        assert!(body_lossy
            .contains("name=\"image[]\"; filename=\"src1.png\"\r\nContent-Type: image/png"));
        assert!(body_lossy
            .contains("name=\"image[]\"; filename=\"src2.jpg\"\r\nContent-Type: image/jpeg"));
        assert!(
            body_lossy.contains("name=\"mask\"; filename=\"mask.png\"\r\nContent-Type: image/png")
        );
    }

    // 3. Test API key redaction in error path via JSON-RPC handle_message
    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(1),
        jimu_key_name: Some("test-image-key".into()),
        jimu_group_id: Some(1),
        jimu_group_name: Some("生图专线".into()),
        base_url: Some(format!("http://{addr}/fail/v1")),
        api_key: Some(secret_key.to_string()),
        return_preview: false,
    })
    .expect("write failing image mcp config");

    let rpc_err_resp = handle_message(
        json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "generate_image",
                "arguments": { "prompt": "trigger 401" }
            }
        })
        .to_string()
        .as_bytes(),
    )
    .await
    .expect("tools/call response");

    assert_eq!(rpc_err_resp["result"]["isError"], true);
    let err_text = rpc_err_resp["result"]["content"][0]["text"]
        .as_str()
        .expect("error text");
    assert!(!err_text.contains(secret_key), "secret leaked: {err_text}");
    assert!(
        err_text.contains("[REDACTED]"),
        "missing [REDACTED]: {err_text}"
    );

    // Also verify sanitize_text directly
    assert_eq!(
        sanitize_text(
            "Bearer sk-secret-999888777 failed",
            &[secret_key.to_string()]
        ),
        "Bearer [REDACTED] failed"
    );

    // Ensure tools_list_value never exposes `model`
    let list = tools_list_value();
    for tool in list["tools"].as_array().unwrap() {
        assert!(tool["inputSchema"]["properties"].get("model").is_none());
    }

    server_handle.abort();
}

#[tokio::test]
#[serial]
async fn generate_image_downloads_remote_url_and_honors_jimu_image_model_env() {
    let home = TestHome::new();
    let codex_home = home.path().join(".codex");
    std::fs::create_dir_all(&codex_home).expect("mkdir codex");

    let captured_models = Arc::new(Mutex::new(Vec::<String>::new()));
    let cap_models = Arc::clone(&captured_models);

    let addr_holder = Arc::new(Mutex::new(String::new()));
    let addr_for_route = Arc::clone(&addr_holder);

    let router = Router::new()
        .route(
            "/v1/images/generations",
            post(move |body: Bytes| {
                let cap_models = Arc::clone(&cap_models);
                let addr_for_route = Arc::clone(&addr_for_route);
                async move {
                    let json_body: Value = serde_json::from_slice(&body).expect("json body");
                    if let Some(m) = json_body["model"].as_str() {
                        cap_models.lock().await.push(m.to_string());
                    }
                    let base = addr_for_route.lock().await.clone();
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [{
                                "url": format!("http://{base}/files/generated.webp")
                            }]
                        })),
                    )
                }
            }),
        )
        .route(
            "/files/generated.webp",
            get(|| async { (StatusCode::OK, WEBP_BYTES) }),
        );

    let (addr, server_handle) = spawn_mock_image_server(router).await;
    *addr_holder.lock().await = addr.to_string();

    let _env = EnvVars::new()
        .set("CODEX_HOME", &codex_home)
        .remove("JIMU_IMAGE_CONFIG_PATH")
        .set("JIMU_IMAGE_MODEL", "custom-internal-image-model");

    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(1),
        jimu_key_name: Some("test-loopback-key".into()),
        jimu_group_id: None,
        jimu_group_name: None,
        base_url: Some(format!("http://{addr}/v1")),
        api_key: None,
        return_preview: false,
    })
    .expect("save image mcp config");

    let out_file = home.path().join("remote.png");
    let res = generate_image(&json!({
        "prompt": "download remote image",
        "model": "should-be-ignored",
        "output_path": out_file.to_string_lossy()
    }))
    .await
    .expect("remote url download succeeds");

    assert_eq!(res.files.len(), 1);
    assert_eq!(res.files[0].format, "webp");
    assert!(res.files[0].path.ends_with("remote.webp"));
    assert_eq!(std::fs::read(&res.files[0].path).unwrap(), WEBP_BYTES);

    let models = captured_models.lock().await;
    assert_eq!(models.as_slice(), &["custom-internal-image-model"]);

    server_handle.abort();
}

#[tokio::test]
#[serial]
async fn stored_image_mcp_config_dynamically_switches_group_key_and_model_without_restart() {
    let home = TestHome::new();
    let codex_home = home.path().join(".codex");
    std::fs::create_dir_all(&codex_home).expect("mkdir codex");

    // Codex config uses a completely different chat key/url to prove dedicated image config wins
    std::fs::write(
        codex_home.join("config.toml"),
        "model_provider = \"chat\"\n[model_providers.chat]\nbase_url = \"http://127.0.0.1:9/v1\"\nexperimental_bearer_token = \"sk-codex-chat-only\"\n",
    )
    .expect("write codex config.toml");

    let captured_gens = Arc::new(Mutex::new(Vec::<(Option<String>, String)>::new()));
    let cap_gens = Arc::clone(&captured_gens);
    let captured_edits = Arc::new(Mutex::new(Vec::<(Option<String>, String)>::new()));
    let cap_edits = Arc::clone(&captured_edits);

    let router = Router::new()
        .route(
            "/v1/images/generations",
            post(move |headers: HeaderMap, body: Bytes| {
                let cap = Arc::clone(&cap_gens);
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let json_body: Value = serde_json::from_slice(&body).expect("json body");
                    let model = json_body["model"].as_str().unwrap_or("").to_string();
                    cap.lock().await.push((auth, model));
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [{ "b64_json": STANDARD.encode(PNG_BYTES) }]
                        })),
                    )
                }
            }),
        )
        .route(
            "/v1/images/edits",
            post(move |headers: HeaderMap, body: Bytes| {
                let cap = Arc::clone(&cap_edits);
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    let body_str = String::from_utf8_lossy(&body).to_string();
                    cap.lock().await.push((auth, body_str));
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [{ "b64_json": STANDARD.encode(PNG_BYTES) }]
                        })),
                    )
                }
            }),
        )
        .route(
            "/custom/v1/images/generations",
            post(|headers: HeaderMap| async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                (
                    StatusCode::UNAUTHORIZED,
                    format!("Upstream rejected key for auth={auth:?}"),
                )
            }),
        );

    let (addr, server_handle) = spawn_mock_image_server(router).await;
    let config_file = home.path().join("custom-image-mcp.json");
    let _env = EnvVars::new()
        .set("CODEX_HOME", &codex_home)
        .set("JIMU_IMAGE_CONFIG_PATH", &config_file)
        .remove("JIMU_IMAGE_MODEL");

    // Before saving JiMuKey config, Codex config.toml alone must NOT be used for image MCP
    assert!(resolve_runtime_config().is_err());

    // 1. JimuKey config pointing to dedicated image group + model = gpt-image-1
    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: Some("gpt-image-1".into()),
        jimu_key_id: Some(77),
        jimu_key_name: Some("img-group".into()),
        jimu_group_id: Some(9),
        jimu_group_name: Some("生图分组".into()),
        base_url: Some(format!("http://{addr}/v1")),
        api_key: Some("sk-jimu-image-group-secret".into()),
        return_preview: false,
    })
    .expect("save jimu config");

    // tools/list must still omit `model` so LLM doesn't hallucinate an incompatible model
    let tools = tools_list_value();
    let gen_props = tools["tools"][0]["inputSchema"]["properties"]
        .as_object()
        .expect("generate_image props");
    assert!(!gen_props.contains_key("model"));

    let out1 = home.path().join("img1.png");
    let res1 = generate_image(&json!({
        "prompt": "sunflower",
        "model": "caller-must-be-ignored",
        "output_path": out1.to_string_lossy()
    }))
    .await
    .expect("generate with gpt-image-1");
    assert_eq!(res1.model, "gpt-image-1");

    // 2. Dynamically update saved JSON to gpt-image-1.5 + test edit_image (no process restart!)
    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: Some("gpt-image-1.5".into()),
        jimu_key_id: Some(77),
        jimu_key_name: Some("img-group".into()),
        jimu_group_id: Some(9),
        jimu_group_name: Some("生图分组".into()),
        base_url: Some(format!("http://{addr}/v1")),
        api_key: Some("sk-jimu-image-group-secret".into()),
        return_preview: false,
    })
    .expect("update jimu config");

    let out2 = home.path().join("img2.png");
    let edit_res = edit_image(&json!({
        "prompt": "add sunglasses",
        "images": [res1.files[0].path],
        "output_path": out2.to_string_lossy()
    }))
    .await
    .expect("edit with gpt-image-1.5");
    assert_eq!(edit_res.model, "gpt-image-1.5");

    {
        let gens = captured_gens.lock().await;
        assert_eq!(gens.len(), 1);
        assert_eq!(
            gens[0].0.as_deref(),
            Some("Bearer sk-jimu-image-group-secret")
        );
        assert_eq!(gens[0].1, "gpt-image-1");

        let edits = captured_edits.lock().await;
        assert_eq!(edits.len(), 1);
        assert_eq!(
            edits[0].0.as_deref(),
            Some("Bearer sk-jimu-image-group-secret")
        );
        assert!(edits[0].1.contains("gpt-image-1.5"));
    }

    // 3. Env JIMU_IMAGE_MODEL still overrides stored model cleanly
    {
        let _override_env = EnvVars::new().set("JIMU_IMAGE_MODEL", "env-priority-image-model");
        let cfg = resolve_runtime_config().expect("runtime cfg with env override");
        assert_eq!(cfg.model, "env-priority-image-model");
    }

    // 4. Legacy Custom mode is rejected, while JimuKey error still redacts secret ([REDACTED])
    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::Custom,
        model: Some("dall-e-3".into()),
        jimu_key_id: None,
        jimu_key_name: None,
        jimu_group_id: None,
        jimu_group_name: None,
        base_url: Some(format!("http://{addr}/custom/v1")),
        api_key: Some("sk-custom-super-secret-888".into()),
        return_preview: false,
    })
    .expect("save legacy custom config");
    assert!(resolve_runtime_config().is_err());

    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: Some("dall-e-3".into()),
        jimu_key_id: Some(77),
        jimu_key_name: Some("img-group".into()),
        jimu_group_id: Some(9),
        jimu_group_name: Some("生图分组".into()),
        base_url: Some(format!("http://{addr}/custom/v1")),
        api_key: Some("sk-jimu-super-secret-888".into()),
        return_preview: false,
    })
    .expect("save failing jimu config");

    let err = generate_image(&json!({
        "prompt": "trigger 401"
    }))
    .await
    .expect_err("jimu 401 should fail cleanly");
    assert!(err.contains("[REDACTED]"), "expected redacted error: {err}");
    assert!(
        !err.contains("sk-jimu-super-secret-888"),
        "secret leaked: {err}"
    );

    server_handle.abort();
}

fn build_high_entropy_png(width: u32, height: u32) -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add((x as u64).wrapping_mul(31) ^ (y as u64).wrapping_mul(131) ^ 1442695040888963407);
        let r = ((state >> 24) as u8).wrapping_add((x / 3) as u8);
        let g = ((state >> 16) as u8).wrapping_add((y / 5) as u8);
        let b = (state >> 8) as u8;
        image::Rgb([r, g, b])
    });
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

#[tokio::test]
#[serial]
async fn large_image_saved_losslessly_and_preview_is_under_150kb() {
    use super::preview::{encode_lightweight_preview, DEFAULT_PREVIEW_MAX_SIDE, DEFAULT_PREVIEW_QUALITY, MAX_PREVIEW_BYTES};

    let home = TestHome::new();
    let codex_home = home.path().join(".codex");
    std::fs::create_dir_all(&codex_home).expect("mkdir codex");

    // 构造真实高熵大图 PNG（> 300 KB，尺寸 2400x1800）
    let raw_png = build_high_entropy_png(2400, 1800);
    assert!(raw_png.len() > 300 * 1024, "expected large PNG, got {}", raw_png.len());
    let encoded_png_b64 = STANDARD.encode(&raw_png);

    let router = Router::new().route(
        "/v1/images/generations",
        post(move || {
            let b64 = encoded_png_b64.clone();
            async move {
                (
                    StatusCode::OK,
                    Json(json!({ "data": [{ "b64_json": b64 }] })),
                )
            }
        }),
    );

    let (addr, server_handle) = spawn_mock_image_server(router).await;
    let _env = EnvVars::new()
        .set("CODEX_HOME", &codex_home)
        .remove("JIMU_IMAGE_CONFIG_PATH")
        .remove("JIMU_IMAGE_MODEL");

    save_stored_image_mcp_config(&StoredImageMcpConfig {
        auth_source: ImageAuthSource::JimuKey,
        model: None,
        jimu_key_id: Some(1),
        jimu_key_name: Some("test-img".into()),
        jimu_group_id: Some(1),
        jimu_group_name: Some("生图".into()),
        base_url: Some(format!("http://{addr}/v1")),
        api_key: Some("sk-test-lossless".into()),
        return_preview: false,
    })
    .expect("save config");

    // 1. 默认 return_preview=false：无损落盘 + 仅返回文本元数据（无 image 块）
    let out1 = home.path().join("hero-no-preview.png");
    let resp1 = handle_message(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "generate_image",
                "arguments": {
                    "prompt": "product shot",
                    "output_path": out1.to_string_lossy()
                }
            }
        })
        .to_string()
        .as_bytes(),
    )
    .await
    .expect("rpc resp1");
    assert_eq!(resp1["result"]["isError"], false);
    let content1 = resp1["result"]["content"].as_array().unwrap();
    assert_eq!(content1.len(), 1);
    let meta1: Value = serde_json::from_str(content1[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(meta1["files"][0]["width"], 2400);
    assert_eq!(meta1["files"][0]["height"], 1800);
    assert_eq!(meta1["files"][0]["bytes"], raw_png.len());
    assert_eq!(std::fs::read(&out1).unwrap(), raw_png);

    // 2. return_preview=true：落盘字节仍然无损，响应附带 <=150KB 且长边 <=1024px 的 JPEG 预览块
    let out2 = home.path().join("hero-with-preview.png");
    let resp2 = handle_message(
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "generate_image",
                "arguments": {
                    "prompt": "product shot with preview",
                    "output_path": out2.to_string_lossy(),
                    "return_preview": true
                }
            }
        })
        .to_string()
        .as_bytes(),
    )
    .await
    .expect("rpc resp2");
    assert_eq!(resp2["result"]["isError"], false);
    assert_eq!(std::fs::read(&out2).unwrap(), raw_png);

    let content2 = resp2["result"]["content"].as_array().unwrap();
    assert_eq!(content2.len(), 2);
    assert_eq!(content2[1]["type"], "image");
    assert_eq!(content2[1]["mimeType"], "image/jpeg");
    let preview_jpeg = STANDARD
        .decode(content2[1]["data"].as_str().unwrap())
        .expect("decode preview base64");
    assert!(
        preview_jpeg.len() <= MAX_PREVIEW_BYTES,
        "preview exceeded 150KB: {} bytes",
        preview_jpeg.len()
    );
    let decoded_preview = image::load_from_memory(&preview_jpeg).expect("decode preview jpeg");
    assert!(decoded_preview.width().max(decoded_preview.height()) <= DEFAULT_PREVIEW_MAX_SIDE);

    // 3. 透明 RGBA PNG 预览必须铺白底，不能发黑
    let rgba = image::RgbaImage::from_fn(400, 400, |x, y| {
        if (150..250).contains(&x) && (150..250).contains(&y) {
            image::Rgba([220, 40, 40, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    let mut rgba_png = Vec::new();
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut Cursor::new(&mut rgba_png), image::ImageFormat::Png)
        .unwrap();
    let white_bg_preview = encode_lightweight_preview(
        &rgba_png,
        DEFAULT_PREVIEW_MAX_SIDE,
        DEFAULT_PREVIEW_QUALITY,
        MAX_PREVIEW_BYTES,
    )
    .expect("encode rgba preview");
    let decoded_rgba_preview = image::load_from_memory(&white_bg_preview.jpeg_bytes)
        .unwrap()
        .to_rgb8();
    let corner = decoded_rgba_preview.get_pixel(10, 10);
    assert!(
        corner[0] >= 250 && corner[1] >= 250 && corner[2] >= 250,
        "expected white background on transparent corner, got {corner:?}"
    );

    server_handle.abort();
}

#[tokio::test]
#[serial]
async fn preview_image_tool_is_readonly_enforces_batch_limit_and_compresses_payload() {
    use super::preview::{DEFAULT_PREVIEW_MAX_SIDE, MAX_PREVIEW_BYTES};

    let tools = tools_list_value();
    let tool_list = tools["tools"].as_array().unwrap();
    assert!(tool_list.iter().any(|t| t["name"] == "preview_image"));
    for tool in tool_list {
        assert!(tool["inputSchema"]["properties"].get("model").is_none());
    }

    let temp = tempfile::tempdir().unwrap();
    let src_path = temp.path().join("nas-original.png");
    let raw_png = build_high_entropy_png(2000, 1500);
    std::fs::write(&src_path, &raw_png).unwrap();

    // 正常预览 1 张：只读不改源文件，体积 <=150KB，长边 <=1024px
    let ok_resp = handle_message(
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "preview_image",
                "arguments": {
                    "paths": [src_path.to_string_lossy()]
                }
            }
        })
        .to_string()
        .as_bytes(),
    )
    .await
    .expect("preview_image resp");
    assert_eq!(ok_resp["result"]["isError"], false);
    assert_eq!(std::fs::read(&src_path).unwrap(), raw_png);

    let content = ok_resp["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 2);
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["mimeType"], "image/jpeg");
    let jpeg_bytes = STANDARD
        .decode(content[1]["data"].as_str().unwrap())
        .unwrap();
    assert!(jpeg_bytes.len() <= MAX_PREVIEW_BYTES);
    let preview_img = image::load_from_memory(&jpeg_bytes).unwrap();
    assert!(preview_img.width().max(preview_img.height()) <= DEFAULT_PREVIEW_MAX_SIDE);

    let meta: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(meta["files"][0]["originalWidth"], 2000);
    assert_eq!(meta["files"][0]["originalHeight"], 1500);
    assert_eq!(meta["files"][0]["originalBytes"], raw_png.len());
    assert!(meta["files"][0]["previewBytes"].as_u64().unwrap() <= MAX_PREVIEW_BYTES as u64);

    // 超过 4 张应返回明确错误提示分批预览
    let too_many_resp = handle_message(
        json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "preview_image",
                "arguments": {
                    "paths": ["a.png", "b.png", "c.png", "d.png", "e.png"]
                }
            }
        })
        .to_string()
        .as_bytes(),
    )
    .await
    .expect("too many preview resp");
    assert_eq!(too_many_resp["result"]["isError"], true);
    let err_text = too_many_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(err_text.contains("at most 4"), "{err_text}");
}
