use std::io::{BufRead, BufReader, Write};

use serde_json::{json, Value};

use super::api;

const MAX_CONTENT_LENGTH_BYTES: usize = 32 * 1024 * 1024;
const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Ndjson,
    ContentLength,
}

/// 从输入流读取下一条 JSON-RPC 消息并识别其帧格式（NDJSON 或 `Content-Length`）。
pub fn read_frame<R: BufRead>(reader: &mut R) -> Result<Option<(Framing, Vec<u8>)>, String> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("Failed reading MCP input line: {e}"))?;
        if n == 0 {
            return Ok(None);
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            return Ok(Some((Framing::Ndjson, trimmed.as_bytes().to_vec())));
        }

        if looks_like_header(trimmed) {
            let mut content_length = parse_content_length_header(trimmed)?;
            loop {
                line.clear();
                let hn = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("Failed reading MCP header line: {e}"))?;
                if hn == 0 {
                    return Err("Unexpected EOF while reading Content-Length headers".to_string());
                }
                let h_trimmed = line.trim();
                if h_trimmed.is_empty() {
                    break;
                }
                if let Some(len) = parse_content_length_header(h_trimmed)? {
                    content_length = Some(len);
                }
            }

            let len = content_length
                .ok_or_else(|| "Missing Content-Length header in framed MCP message".to_string())?;
            if len > MAX_CONTENT_LENGTH_BYTES {
                return Err(format!(
                    "Content-Length {len} exceeds maximum allowed {MAX_CONTENT_LENGTH_BYTES} bytes"
                ));
            }
            let mut body = vec![0u8; len];
            reader
                .read_exact(&mut body)
                .map_err(|e| format!("Failed reading {len}-byte MCP message body: {e}"))?;
            return Ok(Some((Framing::ContentLength, body)));
        }

        return Ok(Some((Framing::Ndjson, trimmed.as_bytes().to_vec())));
    }
}

fn looks_like_header(line: &str) -> bool {
    let Some((name, _)) = line.split_once(':') else {
        return false;
    };
    let name = name.trim();
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn parse_content_length_header(line: &str) -> Result<Option<usize>, String> {
    let Some((name, val)) = line.split_once(':') else {
        return Ok(None);
    };
    if name.trim().eq_ignore_ascii_case("content-length") {
        let len = val
            .trim()
            .parse::<usize>()
            .map_err(|e| format!("Invalid Content-Length header value '{}': {e}", val.trim()))?;
        Ok(Some(len))
    } else {
        Ok(None)
    }
}

/// 按请求相同的帧格式写回单条 JSON-RPC 响应。
pub fn write_frame<W: Write>(
    writer: &mut W,
    framing: Framing,
    payload: &Value,
) -> Result<(), String> {
    let bytes =
        serde_json::to_vec(payload).map_err(|e| format!("Failed to serialize response: {e}"))?;

    match framing {
        Framing::Ndjson => {
            writer
                .write_all(&bytes)
                .map_err(|e| format!("Failed writing NDJSON frame: {e}"))?;
            writer
                .write_all(b"\n")
                .map_err(|e| format!("Failed writing NDJSON newline: {e}"))?;
        }
        Framing::ContentLength => {
            let header = format!("Content-Length: {}\r\n\r\n", bytes.len());
            writer
                .write_all(header.as_bytes())
                .map_err(|e| format!("Failed writing Content-Length header: {e}"))?;
            writer
                .write_all(&bytes)
                .map_err(|e| format!("Failed writing Content-Length body: {e}"))?;
        }
    }

    writer
        .flush()
        .map_err(|e| format!("Failed flushing MCP output: {e}"))?;
    Ok(())
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        },
    })
}

fn common_option_properties() -> serde_json::Map<String, Value> {
    let mut props = serde_json::Map::new();
    props.insert(
        "output_path".to_string(),
        json!({
            "type": "string",
            "description": "Optional output file path. Relative paths resolve against current working directory if writable, otherwise $CODEX_HOME/generated_images/. Extensions (.png/.jpg/.webp) are auto-corrected from image magic bytes."
        }),
    );
    props.insert(
        "output_dir".to_string(),
        json!({
            "type": "string",
            "description": "Optional output directory when output_path is omitted or relative. Defaults to $CODEX_HOME/generated_images/."
        }),
    );
    props.insert(
        "size".to_string(),
        json!({
            "type": "string",
            "description": "Optional target image dimensions, e.g. 1024x1024, 1536x1024, 1024x1536, or auto."
        }),
    );
    props.insert(
        "quality".to_string(),
        json!({
            "type": "string",
            "description": "Optional rendering quality, e.g. auto, high, medium, low, standard, or hd."
        }),
    );
    props.insert(
        "background".to_string(),
        json!({
            "type": "string",
            "description": "Optional background mode: transparent, opaque, or auto."
        }),
    );
    props.insert(
        "output_format".to_string(),
        json!({
            "type": "string",
            "enum": ["png", "jpeg", "webp"],
            "description": "Optional output image format: png, jpeg, or webp."
        }),
    );
    props.insert(
        "response_format".to_string(),
        json!({
            "type": "string",
            "enum": ["b64_json", "url"],
            "description": "Optional upstream API response encoding: b64_json or url."
        }),
    );
    props.insert(
        "n".to_string(),
        json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 10,
            "description": "Optional number of images to generate (1-10)."
        }),
    );
    props.insert(
        "overwrite".to_string(),
        json!({
            "type": "boolean",
            "default": false,
            "description": "Whether to overwrite an existing file at output_path (default false; adds -2, -3 suffix on collision)."
        }),
    );
    props.insert(
        "return_preview".to_string(),
        json!({
            "type": "boolean",
            "description": "Optional override controlling whether a lightweight JPEG preview (<=150 KB, long side <=1024px) is attached to the MCP response. Saved disk output is always lossless. Defaults to user setting (false)."
        }),
    );
    props.insert(
        "preview_max_side".to_string(),
        json!({
            "type": "integer",
            "minimum": 256,
            "maximum": 1536,
            "default": 1024,
            "description": "Optional maximum long-edge pixels for attached JPEG preview (256-1536, default 1024)."
        }),
    );
    props.insert(
        "preview_quality".to_string(),
        json!({
            "type": "integer",
            "minimum": 40,
            "maximum": 90,
            "default": 78,
            "description": "Optional initial JPEG quality for attached preview (40-90, default 78; auto-lowered if needed to stay <=150 KB)."
        }),
    );
    props
}

pub fn tools_list_value() -> Value {
    let mut gen_props = serde_json::Map::new();
    gen_props.insert(
        "prompt".to_string(),
        json!({
            "type": "string",
            "description": "Detailed text description of the image to generate."
        }),
    );
    gen_props.extend(common_option_properties());

    let mut edit_props = serde_json::Map::new();
    edit_props.insert(
        "prompt".to_string(),
        json!({
            "type": "string",
            "description": "Detailed text description of the edits to apply to the input image(s)."
        }),
    );
    edit_props.insert(
        "images".to_string(),
        json!({
            "type": "array",
            "items": { "type": "string" },
            "minItems": 1,
            "description": "Local file path(s) of original high-resolution source image(s) (PNG, JPEG, or WEBP) to edit or combine."
        }),
    );
    edit_props.insert(
        "mask".to_string(),
        json!({
            "type": "string",
            "description": "Optional local PNG file path whose transparent regions indicate where the image should be edited."
        }),
    );
    edit_props.extend(common_option_properties());

    let preview_props = json!({
        "paths": {
            "type": "array",
            "items": { "type": "string" },
            "minItems": 1,
            "maxItems": 4,
            "description": "Local/NAS image file path(s) to preview (at most 4 per call to keep context compact)."
        },
        "path": {
            "type": "string",
            "description": "Optional single local/NAS image file path to preview when 'paths' is omitted."
        },
        "max_side": {
            "type": "integer",
            "minimum": 256,
            "maximum": 1536,
            "default": 1024,
            "description": "Optional maximum long-edge pixels for the JPEG preview (256-1536, default 1024)."
        },
        "quality": {
            "type": "integer",
            "minimum": 40,
            "maximum": 90,
            "default": 78,
            "description": "Optional initial JPEG quality for the preview (40-90, default 78; auto-lowered to stay <=150 KB)."
        }
    });

    // 刻意不暴露 `model` 字段：模型由服务端锁定，防止模型幻觉覆盖。
    json!({
        "tools": [
            {
                "name": "generate_image",
                "description": "Generate one or more new images from a text prompt and save them losslessly as local files. Returns file metadata by default (path, format, bytes, width, height) to avoid inflating context; pass return_preview: true or call preview_image afterwards if visual inspection is needed instead of calling view_image on large full-resolution files.",
                "inputSchema": {
                    "type": "object",
                    "properties": gen_props,
                    "required": ["prompt"]
                }
            },
            {
                "name": "edit_image",
                "description": "Edit, retouch, restyle, or change the background of one or more local images using a text prompt and optional PNG mask. Always pass the original high-resolution source path(s) in `images`; outputs are saved losslessly to disk. Pass return_preview: true or call preview_image afterwards if visual inspection is needed instead of calling view_image on large full-resolution files.",
                "inputSchema": {
                    "type": "object",
                    "properties": edit_props,
                    "required": ["prompt", "images"]
                }
            },
            {
                "name": "preview_image",
                "description": "Read-only lightweight preview tool for local/NAS images (max 4 images per call). Returns original dimensions/size plus compressed JPEG preview(s) (long side <=1024px, <=150 KB each) without modifying source files. Use this instead of view_image when browsing multiple high-resolution source or output images.",
                "inputSchema": {
                    "type": "object",
                    "properties": preview_props
                }
            }
        ]
    })
}

fn initialize_result(params: Option<&Value>) -> Value {
    let protocol_version = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);

    json!({
        "protocolVersion": protocol_version,
        "capabilities": {
            "tools": {
                "listChanged": false
            }
        },
        "serverInfo": {
            "name": "jimu-image",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Image generation, editing, and lightweight preview MCP server (`jimu_image`). Whenever the user asks to draw, paint, illustrate, generate an image, create artwork/posters/icons, or edit/retouch/modify/change background of an image (画, 画一只, 画一张, 画个, 帮我画, 画图, 生图, 出图, 配图, 改图, 修图, P图, 换背景, draw, paint, illustrate, generate image, edit image), call `generate_image` or `edit_image` directly instead of writing ad-hoc scripts. Do NOT pass a `model` parameter; the backend enforces the configured image model. Context-bandwidth rules: (1) Saved outputs are always lossless on disk. When browsing local/NAS originals or inspecting generated outputs, prefer `preview_image` (max 4 per call, <=150 KB JPEG) or `return_preview: true` instead of calling `view_image` repeatedly on multi-MB full-resolution files. (2) Always pass the original high-resolution source file path(s) to `edit_image`. (3) For batch tasks with more than 5 images, split into small batches and keep `return_preview: false` unless inspecting key outputs."
    })
}

/// 处理单条 JSON-RPC 消息；若无需响应（如 `notifications/*` 或无 `id` 的通知）返回 `None`。
pub async fn handle_message(raw: &[u8]) -> Option<Value> {
    let msg: Value = match serde_json::from_slice(raw) {
        Ok(val) => val,
        Err(err) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                format!("Parse error: {err}"),
            ));
        }
    };

    let Some(obj) = msg.as_object() else {
        return Some(jsonrpc_error(
            Value::Null,
            -32600,
            "Invalid Request: expected JSON object",
        ));
    };

    let Some(id) = obj.get("id").cloned() else {
        // 没有 `id` 的通知消息按规范静默忽略、不回包。
        return None;
    };

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Some(jsonrpc_error(
            id,
            -32600,
            "Invalid Request: missing 'method'",
        ));
    };

    if method.starts_with("notifications/") {
        return None;
    }

    if let Some(version) = obj.get("jsonrpc").and_then(Value::as_str) {
        if version != "2.0" {
            return Some(jsonrpc_error(
                id,
                -32600,
                "Invalid Request: 'jsonrpc' must be '2.0'",
            ));
        }
    }

    let params = obj.get("params");

    match method {
        "initialize" => Some(jsonrpc_result(id, initialize_result(params))),
        "ping" => Some(jsonrpc_result(id, json!({}))),
        "tools/list" => Some(jsonrpc_result(id, tools_list_value())),
        "tools/call" => {
            let Some(params_obj) = params.and_then(Value::as_object) else {
                return Some(jsonrpc_error(
                    id,
                    -32602,
                    "Invalid params: 'params' must be an object",
                ));
            };
            let Some(tool_name) = params_obj.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_error(
                    id,
                    -32602,
                    "Invalid params: missing tool 'name'",
                ));
            };
            let empty_args = Value::Object(serde_json::Map::new());
            let args = params_obj.get("arguments").unwrap_or(&empty_args);

            let outcome: Result<(String, Vec<api::McpImageBlock>), String> = match tool_name {
                "generate_image" => api::generate_image(args).await.map(|mut res| {
                    let images = std::mem::take(&mut res.preview_images);
                    let text = serde_json::to_string_pretty(&res)
                        .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
                    (text, images)
                }),
                "edit_image" => api::edit_image(args).await.map(|mut res| {
                    let images = std::mem::take(&mut res.preview_images);
                    let text = serde_json::to_string_pretty(&res)
                        .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
                    (text, images)
                }),
                "preview_image" => api::preview_image(args).await.map(|mut res| {
                    let images = std::mem::take(&mut res.preview_images);
                    let text = serde_json::to_string_pretty(&res)
                        .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
                    (text, images)
                }),
                other => {
                    return Some(jsonrpc_error(
                        id,
                        -32602,
                        format!("Unknown tool: '{other}'"),
                    ));
                }
            };

            match outcome {
                Ok((text, images)) => {
                    let mut content = vec![json!({ "type": "text", "text": text })];
                    for img in images {
                        content.push(json!({
                            "type": "image",
                            "data": img.data,
                            "mimeType": img.mime_type,
                        }));
                    }
                    Some(jsonrpc_result(
                        id,
                        json!({
                            "content": content,
                            "isError": false
                        }),
                    ))
                }
                Err(err_text) => {
                    eprintln!("[jimu-image] tool '{tool_name}' failed: {err_text}");
                    Some(jsonrpc_result(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": err_text }],
                            "isError": true
                        }),
                    ))
                }
            }
        }
        other => Some(jsonrpc_error(
            id,
            -32601,
            format!("Method not found: '{other}'"),
        )),
    }
}

pub async fn serve_stream<R, W>(mut reader: R, mut writer: W) -> Result<(), String>
where
    R: BufRead,
    W: Write,
{
    while let Some((framing, payload)) = read_frame(&mut reader)? {
        if let Some(response) = handle_message(&payload).await {
            write_frame(&mut writer, framing, &response)?;
        }
    }
    Ok(())
}

pub async fn serve_stdio() -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = stdout.lock();
    serve_stream(reader, writer).await
}
