//! Codex 桌面端内存态 CDP 汉化激活器（零新增依赖）。
//!
//! 通过官方 Codex 内置的 Chromium DevTools Protocol（localhost `/json/list` +
//! RFC 6455 WebSocket）在内存中下发中文环境覆写与 Statsig Layer `"72216192"`
//! (`enable_i18n = true`, `locale_source = "SYSTEM"`)，不修改桌面端磁盘上的任何文件。

use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;

use crate::error::AppError;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const HTTP_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(2);
const CDP_IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HANDSHAKE_BYTES: usize = 64 * 1024;
const MAX_WS_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// 注入到 Codex WebView 的幂等中文激活脚本：
/// 1. 在 `navigator.language` / `navigator.languages` 提供安全的 `zh-CN` 兜底；
/// 2. 拦截现有及后续创建的 `window.__STATSIG__` 实例（`firstInstance` / `instances`），
///    覆写 `getLayer` 与 `_getLayerImpl` 对 Layer `"72216192"` 返回 `enable_i18n: true`
///    与 `locale_source: "SYSTEM"`；
/// 3. 清理 `_memoCache` 并触发 `$emt({ name: "values_updated" })` 通知 React 重渲染；
/// 4. 若 `__STATSIG__` 异步初始化，短暂轮询至多 ~10 秒直到挂钩完成。
pub const CODEX_I18N_INJECT_SCRIPT: &str = r#"(() => {
  const LAYER_ID = "72216192";
  const OVERRIDES = {
    enable_i18n: true,
    locale_source: "SYSTEM",
  };
  const HOOK_FLAG = "__jimuCodexZhI18nHooked";

  function wrapLayer(layer) {
    if (!layer || typeof layer !== "object") {
      return {
        name: LAYER_ID,
        ruleID: "jimu_zh_cn",
        groupName: null,
        __value: { ...OVERRIDES },
        get(key, fallback) {
          if (Object.prototype.hasOwnProperty.call(OVERRIDES, key)) {
            return OVERRIDES[key];
          }
          return fallback;
        },
      };
    }
    const origGet = typeof layer.get === "function" ? layer.get.bind(layer) : null;
    const baseValue =
      layer.__value && typeof layer.__value === "object" ? layer.__value : {};
    const wrapped = Object.create(Object.getPrototypeOf(layer));
    Object.assign(wrapped, layer);
    wrapped.__value = { ...baseValue, ...OVERRIDES };
    wrapped.get = function (key, fallback) {
      if (Object.prototype.hasOwnProperty.call(OVERRIDES, key)) {
        return OVERRIDES[key];
      }
      return origGet ? origGet(key, fallback) : fallback;
    };
    return wrapped;
  }

  function hookClient(client) {
    if (!client || typeof client !== "object") return false;
    let newlyHooked = false;
    if (!client[HOOK_FLAG]) {
      if (typeof client._getLayerImpl === "function") {
        const origGetLayerImpl = client._getLayerImpl.bind(client);
        client._getLayerImpl = function (name, options) {
          const res = origGetLayerImpl(name, options);
          return name === LAYER_ID ? wrapLayer(res) : res;
        };
      }
      if (typeof client.getLayer === "function") {
        const origGetLayer = client.getLayer.bind(client);
        client.getLayer = function (name, options) {
          const res = origGetLayer(name, options);
          return name === LAYER_ID ? wrapLayer(res) : res;
        };
      }
      try {
        Object.defineProperty(client, HOOK_FLAG, {
          value: true,
          configurable: true,
        });
      } catch (_) {
        client[HOOK_FLAG] = true;
      }
      newlyHooked = true;
    }

    try {
      if (client._memoCache && typeof client._memoCache === "object") {
        client._memoCache = {};
      }
    } catch (_) {}

    if (newlyHooked && typeof client.$emt === "function") {
      try {
        client.$emt({ name: "values_updated" });
      } catch (_) {}
    }
    return true;
  }

  function wrapInstancesMap(map) {
    if (!map || typeof map !== "object") return map;
    let count = 0;
    for (const key of Object.keys(map)) {
      if (hookClient(map[key])) count += 1;
    }
    try {
      return new Proxy(map, {
        set(target, prop, value, receiver) {
          hookClient(value);
          return Reflect.set(target, prop, value, receiver);
        },
      });
    } catch (_) {
      return map;
    }
  }

  function hookGlobal(statsig) {
    if (!statsig || typeof statsig !== "object") return 0;
    let hookedCount = 0;
    if (statsig.firstInstance && hookClient(statsig.firstInstance)) {
      hookedCount += 1;
    }
    if (statsig.instances && typeof statsig.instances === "object") {
      for (const key of Object.keys(statsig.instances)) {
        if (hookClient(statsig.instances[key])) {
          hookedCount += 1;
        }
      }
    }
    if (!statsig[HOOK_FLAG]) {
      try {
        Object.defineProperty(statsig, HOOK_FLAG, {
          value: true,
          configurable: true,
        });
        let currentFirst = statsig.firstInstance;
        const firstDesc = Object.getOwnPropertyDescriptor(statsig, "firstInstance");
        if (!firstDesc || firstDesc.configurable) {
          Object.defineProperty(statsig, "firstInstance", {
            configurable: true,
            enumerable: true,
            get() {
              return currentFirst;
            },
            set(next) {
              currentFirst = next;
              hookClient(next);
            },
          });
        }
        let currentInstances = statsig.instances;
        const instDesc = Object.getOwnPropertyDescriptor(statsig, "instances");
        if (!instDesc || instDesc.configurable) {
          currentInstances = wrapInstancesMap(currentInstances);
          Object.defineProperty(statsig, "instances", {
            configurable: true,
            enumerable: true,
            get() {
              return currentInstances;
            },
            set(next) {
              currentInstances = wrapInstancesMap(next);
            },
          });
        }
      } catch (_) {}
    }
    return hookedCount;
  }

  function ensureNavigatorLocaleFallback() {
    try {
      if (navigator.language !== "zh-CN") {
        const desc = Object.getOwnPropertyDescriptor(navigator, "language");
        if (!desc || desc.configurable) {
          Object.defineProperty(navigator, "language", {
            configurable: true,
            get: () => "zh-CN",
          });
        }
      }
    } catch (_) {}
    try {
      const langs = Array.isArray(navigator.languages) ? navigator.languages : [];
      if (langs[0] !== "zh-CN") {
        const desc = Object.getOwnPropertyDescriptor(navigator, "languages");
        if (!desc || desc.configurable) {
          Object.defineProperty(navigator, "languages", {
            configurable: true,
            get: () => ["zh-CN", "zh"],
          });
        }
      }
    } catch (_) {}
  }

  ensureNavigatorLocaleFallback();
  const totalHooked = hookGlobal(window.__STATSIG__);

  if (!window.__jimuCodexStatsigTrapInstalled) {
    try {
      window.__jimuCodexStatsigTrapInstalled = true;
      let currentGlobal = window.__STATSIG__;
      const desc = Object.getOwnPropertyDescriptor(window, "__STATSIG__");
      if (!desc || desc.configurable) {
        Object.defineProperty(window, "__STATSIG__", {
          configurable: true,
          enumerable: true,
          get() {
            return currentGlobal;
          },
          set(next) {
            currentGlobal = next;
            hookGlobal(next);
          },
        });
      }
    } catch (_) {}
  }

  if (totalHooked === 0 && !window.__jimuCodexStatsigPoller) {
    let attempts = 0;
    window.__jimuCodexStatsigPoller = window.setInterval(() => {
      attempts += 1;
      const count = hookGlobal(window.__STATSIG__);
      if (count > 0 || attempts >= 200) {
        window.clearInterval(window.__jimuCodexStatsigPoller);
        window.__jimuCodexStatsigPoller = null;
      }
    }, 50);
  }

  return { hooked: totalHooked };
})();"#;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CdpTarget {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "type", default)]
    pub target_type: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(rename = "webSocketDebuggerUrl", default)]
    pub web_socket_debugger_url: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CdpApplyOutcome {
    pub targets_total: usize,
    pub page_targets_matched: usize,
    pub applied_targets: usize,
}

/// 仅对可注入的 `type == "page"` 目标执行 CDP 注入，排除 `devtools://` 检查器页面。
pub fn is_injectable_page_target(target: &CdpTarget) -> bool {
    target.target_type == "page"
        && !target.url.starts_with("devtools://")
        && target
            .web_socket_debugger_url
            .as_deref()
            .is_some_and(|url| !url.trim().is_empty())
}

/// 查询 `http://127.0.0.1:<port>/json/list` 获取 CDP 目标列表。
///
/// 强制禁用系统代理（`.no_proxy()`），防止本地调试端口流量被全局代理劫持。
pub async fn fetch_cdp_targets(port: u16) -> Result<Vec<CdpTarget>, AppError> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(HTTP_DISCOVERY_TIMEOUT)
        .build()
        .map_err(|e| AppError::Message(format!("构建本地 CDP HTTP 客户端失败: {e}")))?;

    let url = format!("http://127.0.0.1:{port}/json/list");
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| AppError::Message(format!("请求 CDP 目标列表失败 ({url}): {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::HttpStatus { status, body });
    }

    resp.json::<Vec<CdpTarget>>()
        .await
        .map_err(|e| AppError::Message(format!("解析 CDP `/json/list` 响应失败: {e}")))
}

/// 连接到指定 CDP 端口并向所有符合条件的页面目标注入简体中文激活脚本。
pub async fn apply_chinese_ui_to_port(port: u16) -> Result<CdpApplyOutcome, AppError> {
    let targets = fetch_cdp_targets(port).await?;
    let targets_total = targets.len();
    let page_targets: Vec<&CdpTarget> = targets
        .iter()
        .filter(|target| is_injectable_page_target(target))
        .collect();
    let page_targets_matched = page_targets.len();

    if page_targets.is_empty() {
        return Ok(CdpApplyOutcome {
            targets_total,
            page_targets_matched: 0,
            applied_targets: 0,
        });
    }

    let mut applied_targets = 0usize;
    let mut last_error: Option<AppError> = None;

    for target in page_targets {
        let Some(ws_url) = target.web_socket_debugger_url.as_deref() else {
            continue;
        };
        match apply_chinese_ui_to_target(ws_url).await {
            Ok(()) => applied_targets += 1,
            Err(err) => {
                log::warn!(
                    "对 Codex CDP 页面目标 {} ({}) 注入中文失败: {err}",
                    target.id,
                    target.url
                );
                last_error = Some(err);
            }
        }
    }

    if applied_targets == 0 {
        if let Some(err) = last_error {
            return Err(err);
        }
    }

    Ok(CdpApplyOutcome {
        targets_total,
        page_targets_matched,
        applied_targets,
    })
}

/// 通过 RFC 6455 WebSocket 向单个 CDP 页面目标顺序下发 4 条命令启用简体中文。
pub async fn apply_chinese_ui_to_target(ws_url: &str) -> Result<(), AppError> {
    let mut ws = CdpWebSocket::connect(ws_url).await?;

    ws.call("Page.enable", json!({})).await?;

    if let Err(err) = ws
        .call("Emulation.setLocaleOverride", json!({ "locale": "zh-CN" }))
        .await
    {
        // 个别页面上下文或状态可能暂不支持覆写，不阻断后续脚本注入。
        log::debug!("CDP Emulation.setLocaleOverride 返回警告: {err}");
    }

    ws.call(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": CODEX_I18N_INJECT_SCRIPT }),
    )
    .await?;

    let eval_result = ws
        .call(
            "Runtime.evaluate",
            json!({
                "expression": CODEX_I18N_INJECT_SCRIPT,
                "returnByValue": true,
            }),
        )
        .await?;

    if let Some(exc) = eval_result.get("exceptionDetails") {
        let _ = ws.send_close(1000, "error").await;
        return Err(AppError::Message(format!(
            "CDP Runtime.evaluate 执行异常: {exc}"
        )));
    }

    let _ = ws.send_close(1000, "done").await;
    Ok(())
}

/// 根据 RFC 6455 计算 `Sec-WebSocket-Accept` 响应头值。
pub fn compute_websocket_accept(client_key: &str) -> String {
    let input = format!("{}{}", client_key.trim(), WS_GUID);
    let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, input.as_bytes());
    BASE64_STANDARD.encode(hash.as_ref())
}

/// 按 RFC 6455 编码客户端 WebSocket 帧（必须带 MASK 位与 4 字节掩码）。
pub fn encode_client_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let len = payload.len();
    let header_extra = if len < 126 {
        0
    } else if len <= u16::MAX as usize {
        2
    } else {
        8
    };

    let mut frame = Vec::with_capacity(2 + header_extra + 4 + len);
    frame.push(0x80 | (opcode & 0x0f));

    if len < 126 {
        frame.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }

    frame.extend_from_slice(&mask);
    for (idx, byte) in payload.iter().enumerate() {
        frame.push(byte ^ mask[idx % 4]);
    }
    frame
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    let rng = SystemRandom::new();
    if rng.fill(&mut buf).is_err() {
        let fallback = uuid::Uuid::new_v4();
        let bytes = fallback.as_bytes();
        for (i, slot) in buf.iter_mut().enumerate() {
            *slot = bytes[i % bytes.len()];
        }
    }
    buf
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// 基于 `tokio::net::TcpStream` 的轻量本地 RFC 6455 WebSocket 客户端。
pub struct CdpWebSocket {
    stream: TcpStream,
    read_buf: Vec<u8>,
    next_id: u64,
    closed: bool,
}

impl CdpWebSocket {
    pub async fn connect(ws_url: &str) -> Result<Self, AppError> {
        let parsed = Url::parse(ws_url).map_err(|e| {
            AppError::InvalidInput(format!("无效的 CDP WebSocket URL ({ws_url}): {e}"))
        })?;

        if parsed.scheme() != "ws" {
            return Err(AppError::InvalidInput(format!(
                "仅支持本地 ws:// CDP 连接，收到: {}",
                parsed.scheme()
            )));
        }

        let raw_host = parsed
            .host_str()
            .ok_or_else(|| AppError::InvalidInput(format!("CDP URL 缺少主机: {ws_url}")))?;
        let connect_host = raw_host.trim_start_matches('[').trim_end_matches(']');
        let port = parsed.port_or_known_default().unwrap_or(80);
        let host_header = match parsed.port() {
            Some(p) => format!("{raw_host}:{p}"),
            None => raw_host.to_string(),
        };
        let path_and_query = match parsed.query() {
            Some(q) => format!("{}?{}", parsed.path(), q),
            None => parsed.path().to_string(),
        };

        let mut stream =
            tokio::time::timeout(CDP_IO_TIMEOUT, TcpStream::connect((connect_host, port)))
                .await
                .map_err(|_| {
                    AppError::Message(format!("连接 CDP WebSocket 超时 ({connect_host}:{port})"))
                })?
                .map_err(|e| {
                    AppError::Message(format!(
                        "连接 CDP WebSocket 失败 ({connect_host}:{port}): {e}"
                    ))
                })?;

        let key_bytes: [u8; 16] = random_bytes();
        let sec_key = BASE64_STANDARD.encode(key_bytes);
        let expected_accept = compute_websocket_accept(&sec_key);

        let request = format!(
            "GET {path_and_query} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {sec_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\
             \r\n"
        );

        tokio::time::timeout(CDP_IO_TIMEOUT, async {
            stream.write_all(request.as_bytes()).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| AppError::Message("发送 CDP WebSocket 握手请求超时".to_string()))?
        .map_err(|e| AppError::Message(format!("发送 CDP WebSocket 握手请求失败: {e}")))?;

        let mut read_buf = Vec::with_capacity(2048);
        let header_end = tokio::time::timeout(CDP_IO_TIMEOUT, async {
            let mut chunk = [0u8; 2048];
            loop {
                if let Some(pos) = find_header_end(&read_buf) {
                    return Ok::<usize, AppError>(pos);
                }
                if read_buf.len() >= MAX_HANDSHAKE_BYTES {
                    return Err(AppError::Message(
                        "CDP WebSocket 握手响应头过大".to_string(),
                    ));
                }
                let n = stream
                    .read(&mut chunk)
                    .await
                    .map_err(|e| AppError::Message(format!("读取 CDP 握手响应失败: {e}")))?;
                if n == 0 {
                    return Err(AppError::Message(
                        "CDP WebSocket 握手期间连接提前关闭".to_string(),
                    ));
                }
                read_buf.extend_from_slice(&chunk[..n]);
            }
        })
        .await
        .map_err(|_| AppError::Message("等待 CDP WebSocket 握手响应超时".to_string()))??;

        let header_bytes: Vec<u8> = read_buf.drain(..header_end + 4).collect();
        let header_str = String::from_utf8_lossy(&header_bytes);
        validate_handshake_response(&header_str, &expected_accept)?;

        Ok(Self {
            stream,
            read_buf,
            next_id: 1,
            closed: false,
        })
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, AppError> {
        let id = self.next_id;
        self.next_id += 1;

        let payload = serde_json::to_string(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|source| AppError::JsonSerialize { source })?;

        self.send_text(&payload).await?;

        tokio::time::timeout(CDP_IO_TIMEOUT, async {
            loop {
                let Some(text) = self.read_text_message().await? else {
                    return Err(AppError::Message(format!(
                        "等待 CDP 方法 {method} 响应时 WebSocket 已关闭"
                    )));
                };
                let value: Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(err) => {
                        log::debug!("忽略无法解析的 CDP 消息: {err}");
                        continue;
                    }
                };
                if value.get("id").and_then(Value::as_u64) != Some(id) {
                    // 跳过异步 CDP 事件或其它请求 ID。
                    continue;
                }
                if let Some(error) = value.get("error") {
                    return Err(AppError::Message(format!(
                        "CDP 调用 {method} 返回错误: {error}"
                    )));
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
        })
        .await
        .map_err(|_| AppError::Message(format!("等待 CDP 调用 {method} 响应超时")))?
    }

    pub async fn send_text(&mut self, text: &str) -> Result<(), AppError> {
        self.send_frame(0x1, text.as_bytes()).await
    }

    pub async fn send_close(&mut self, code: u16, reason: &str) -> Result<(), AppError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let reason_bytes = reason.as_bytes();
        let mut payload = Vec::with_capacity(2 + reason_bytes.len());
        payload.extend_from_slice(&code.to_be_bytes());
        payload.extend_from_slice(reason_bytes);
        self.send_frame(0x8, &payload).await
    }

    async fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), AppError> {
        let mask: [u8; 4] = random_bytes();
        let frame = encode_client_frame(opcode, payload, mask);
        tokio::time::timeout(CDP_IO_TIMEOUT, async {
            self.stream.write_all(&frame).await?;
            self.stream.flush().await
        })
        .await
        .map_err(|_| AppError::Message("发送 CDP WebSocket 帧超时".to_string()))?
        .map_err(|e| AppError::Message(format!("发送 CDP WebSocket 帧失败: {e}")))
    }

    async fn read_exact_buffered(&mut self, len: usize) -> Result<Vec<u8>, AppError> {
        while self.read_buf.len() < len {
            let mut tmp = [0u8; 4096];
            let n = self
                .stream
                .read(&mut tmp)
                .await
                .map_err(|e| AppError::Message(format!("读取 CDP WebSocket 数据失败: {e}")))?;
            if n == 0 {
                return Err(AppError::Message(
                    "读取 CDP WebSocket 帧时遇到 EOF".to_string(),
                ));
            }
            self.read_buf.extend_from_slice(&tmp[..n]);
        }
        Ok(self.read_buf.drain(..len).collect())
    }

    async fn read_single_frame(&mut self) -> Result<(bool, u8, Vec<u8>), AppError> {
        let head = self.read_exact_buffered(2).await?;
        let fin = (head[0] & 0x80) != 0;
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        let len7 = head[1] & 0x7f;

        let payload_len: usize = match len7 {
            0..=125 => len7 as usize,
            126 => {
                let ext = self.read_exact_buffered(2).await?;
                u16::from_be_bytes([ext[0], ext[1]]) as usize
            }
            127 => {
                let ext = self.read_exact_buffered(8).await?;
                let raw = u64::from_be_bytes([
                    ext[0], ext[1], ext[2], ext[3], ext[4], ext[5], ext[6], ext[7],
                ]);
                usize::try_from(raw)
                    .map_err(|_| AppError::Message("WebSocket 帧长度超出平台范围".to_string()))?
            }
            _ => unreachable!(),
        };

        if payload_len > MAX_WS_FRAME_BYTES {
            return Err(AppError::Message(format!(
                "WebSocket 帧过大: {payload_len} 字节"
            )));
        }

        let mask_key = if masked {
            let m = self.read_exact_buffered(4).await?;
            Some([m[0], m[1], m[2], m[3]])
        } else {
            None
        };

        let mut payload = if payload_len > 0 {
            self.read_exact_buffered(payload_len).await?
        } else {
            Vec::new()
        };

        if let Some(mask) = mask_key {
            for (i, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[i % 4];
            }
        }

        Ok((fin, opcode, payload))
    }

    /// 读取下一条完整的文本消息；自动处理控制帧（Ping/Pong/Close）与分片帧（126/127）。
    pub async fn read_text_message(&mut self) -> Result<Option<String>, AppError> {
        let mut fragmented_payload: Option<Vec<u8>> = None;
        let mut fragmented_is_text = false;

        loop {
            let (fin, opcode, payload) = self.read_single_frame().await?;
            match opcode {
                // Close
                0x8 => {
                    if !self.closed {
                        let close_payload = if payload.len() >= 2 {
                            &payload[..2]
                        } else {
                            &[]
                        };
                        let _ = self.send_frame(0x8, close_payload).await;
                        self.closed = true;
                    }
                    return Ok(None);
                }
                // Ping -> 立即回复 Pong（可出现在分片帧中间）
                0x9 => {
                    self.send_frame(0xA, &payload).await?;
                }
                // Pong
                0xA => {}
                // Text / Binary
                0x1 | 0x2 => {
                    let is_text = opcode == 0x1;
                    if fin {
                        if is_text {
                            let text = String::from_utf8(payload).map_err(|e| {
                                AppError::Message(format!("CDP 文本帧包含无效 UTF-8: {e}"))
                            })?;
                            return Ok(Some(text));
                        }
                        // 忽略二进制消息并继续读取文本消息。
                        fragmented_payload = None;
                    } else {
                        fragmented_is_text = is_text;
                        fragmented_payload = Some(payload);
                    }
                }
                // Continuation
                0x0 => {
                    if let Some(buf) = fragmented_payload.as_mut() {
                        if buf.len().saturating_add(payload.len()) > MAX_WS_FRAME_BYTES {
                            return Err(AppError::Message(
                                "WebSocket 分片消息总大小超出限制".to_string(),
                            ));
                        }
                        buf.extend_from_slice(&payload);
                        if fin {
                            let full = fragmented_payload.take().unwrap_or_default();
                            if fragmented_is_text {
                                let text = String::from_utf8(full).map_err(|e| {
                                    AppError::Message(format!(
                                        "CDP 分片文本消息包含无效 UTF-8: {e}"
                                    ))
                                })?;
                                return Ok(Some(text));
                            }
                        }
                    } else {
                        return Err(AppError::Message(
                            "收到未开始的 WebSocket Continuation 帧".to_string(),
                        ));
                    }
                }
                other => {
                    return Err(AppError::Message(format!(
                        "收到未知 WebSocket opcode: 0x{other:x}"
                    )));
                }
            }
        }
    }
}

fn validate_handshake_response(header_text: &str, expected_accept: &str) -> Result<(), AppError> {
    let mut lines = header_text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status_code = status_line.split_whitespace().nth(1).unwrap_or_default();
    if status_code != "101" {
        return Err(AppError::Message(format!(
            "CDP WebSocket 握手状态码异常: {status_line}"
        )));
    }

    let mut has_upgrade = false;
    let mut has_connection = false;
    let mut accept_value: Option<&str> = None;

    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("upgrade") && value.eq_ignore_ascii_case("websocket") {
            has_upgrade = true;
        } else if name.eq_ignore_ascii_case("connection")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("upgrade"))
        {
            has_connection = true;
        } else if name.eq_ignore_ascii_case("sec-websocket-accept") {
            accept_value = Some(value);
        }
    }

    if !has_upgrade || !has_connection {
        return Err(AppError::Message(
            "CDP WebSocket 握手缺少 Upgrade/Connection 响应头".to_string(),
        ));
    }

    match accept_value {
        Some(actual) if actual == expected_accept => Ok(()),
        Some(actual) => Err(AppError::Message(format!(
            "CDP WebSocket Sec-WebSocket-Accept 校验失败: 期望 {expected_accept}，收到 {actual}"
        ))),
        None => Err(AppError::Message(
            "CDP WebSocket 握手缺少 Sec-WebSocket-Accept 响应头".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::net::TcpListener;
    use tokio::sync::Mutex as AsyncMutex;

    fn encode_server_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let len = payload.len();
        let first = if fin { 0x80 } else { 0x00 } | (opcode & 0x0f);
        let mut frame = Vec::new();
        frame.push(first);
        if len < 126 {
            frame.push(len as u8);
        } else if len <= u16::MAX as usize {
            frame.push(126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(payload);
        frame
    }

    async fn read_masked_client_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head).await.unwrap();
        assert_ne!(head[1] & 0x80, 0, "client frames must be masked");
        let opcode = head[0] & 0x0f;
        let len7 = head[1] & 0x7f;
        let len = match len7 {
            0..=125 => len7 as usize,
            126 => {
                let mut ext = [0u8; 2];
                stream.read_exact(&mut ext).await.unwrap();
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                stream.read_exact(&mut ext).await.unwrap();
                u64::from_be_bytes(ext) as usize
            }
            _ => unreachable!(),
        };
        let mut mask = [0u8; 4];
        stream.read_exact(&mut mask).await.unwrap();
        let mut payload = vec![0u8; len];
        if len > 0 {
            stream.read_exact(&mut payload).await.unwrap();
        }
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i % 4];
        }
        (opcode, payload)
    }

    #[test]
    fn websocket_accept_matches_rfc6455_test_vector() {
        assert_eq!(
            compute_websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn client_frame_encoding_covers_small_126_and_127_lengths() {
        let mask = [0x12, 0x34, 0x56, 0x78];

        let small = encode_client_frame(0x1, b"hi", mask);
        assert_eq!(small[0], 0x81);
        assert_eq!(small[1], 0x82);
        assert_eq!(&small[2..6], &mask);
        assert_eq!(small[6], b'h' ^ mask[0]);
        assert_eq!(small[7], b'i' ^ mask[1]);

        let medium_payload = vec![b'a'; 200];
        let medium = encode_client_frame(0x1, &medium_payload, mask);
        assert_eq!(medium[1], 0x80 | 126);
        assert_eq!(&medium[2..4], &(200u16).to_be_bytes());
        assert_eq!(medium.len(), 2 + 2 + 4 + 200);

        let large_payload = vec![b'z'; 70_000];
        let large = encode_client_frame(0x1, &large_payload, mask);
        assert_eq!(large[1], 0x80 | 127);
        assert_eq!(&large[2..10], &(70_000u64).to_be_bytes());
        assert_eq!(large.len(), 2 + 8 + 4 + 70_000);
    }

    #[test]
    fn page_target_filter_skips_devtools_and_non_page_targets() {
        let valid_page = CdpTarget {
            id: "1".into(),
            target_type: "page".into(),
            title: "Codex".into(),
            url: "app://-/index.html".into(),
            web_socket_debugger_url: Some("ws://127.0.0.1:9222/devtools/page/1".into()),
        };
        let devtools_page = CdpTarget {
            id: "2".into(),
            target_type: "page".into(),
            title: "DevTools".into(),
            url: "devtools://devtools/bundled/inspector.html".into(),
            web_socket_debugger_url: Some("ws://127.0.0.1:9222/devtools/page/2".into()),
        };
        let worker = CdpTarget {
            id: "3".into(),
            target_type: "service_worker".into(),
            title: "SW".into(),
            url: "app://-/sw.js".into(),
            web_socket_debugger_url: Some("ws://127.0.0.1:9222/devtools/page/3".into()),
        };
        let missing_ws = CdpTarget {
            id: "4".into(),
            target_type: "page".into(),
            title: "NoWS".into(),
            url: "https://example.com".into(),
            web_socket_debugger_url: None,
        };

        assert!(is_injectable_page_target(&valid_page));
        assert!(!is_injectable_page_target(&devtools_page));
        assert!(!is_injectable_page_target(&worker));
        assert!(!is_injectable_page_target(&missing_ws));
    }

    #[tokio::test]
    async fn mock_cdp_server_executes_handshake_ping_fragmented_frames_and_i18n_sequence() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let recorded_calls: Arc<AsyncMutex<Vec<(String, Value)>>> =
            Arc::new(AsyncMutex::new(Vec::new()));
        let recorded_pong: Arc<AsyncMutex<Option<Vec<u8>>>> = Arc::new(AsyncMutex::new(None));

        let server_calls = Arc::clone(&recorded_calls);
        let server_pong = Arc::clone(&recorded_pong);

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut req_buf = Vec::new();
                let mut tmp = [0u8; 2048];
                let header_end = loop {
                    let n = stream.read(&mut tmp).await.unwrap();
                    assert!(n > 0, "unexpected EOF reading mock CDP request");
                    req_buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = find_header_end(&req_buf) {
                        break pos;
                    }
                };
                let req_text = String::from_utf8_lossy(&req_buf[..header_end]);
                let first_line = req_text.lines().next().unwrap_or_default();

                if first_line.starts_with("GET /json/list ") {
                    let body = serde_json::to_string(&json!([
                        {
                            "id": "devtools-1",
                            "type": "page",
                            "title": "DevTools",
                            "url": "devtools://devtools/bundled/inspector.html",
                            "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/devtools-1")
                        },
                        {
                            "id": "main-page",
                            "type": "page",
                            "title": "Codex",
                            "url": "app://-/index.html",
                            "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/main-page")
                        }
                    ]))
                    .unwrap();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    stream.write_all(resp.as_bytes()).await.unwrap();
                    stream.flush().await.unwrap();
                } else if first_line.starts_with("GET /devtools/page/main-page ") {
                    let client_key = req_text
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("sec-websocket-key")
                                .then(|| v.trim().to_string())
                        })
                        .expect("missing Sec-WebSocket-Key");
                    let accept = compute_websocket_accept(&client_key);
                    let handshake = format!(
                        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                    );
                    // 将一个异步 CDP 事件粘包在 101 响应后面，验证 handshake drain 不会丢帧。
                    let event = encode_server_frame(
                        true,
                        0x1,
                        br#"{"method":"Runtime.executionContextCreated","params":{}}"#,
                    );
                    stream.write_all(handshake.as_bytes()).await.unwrap();
                    stream.write_all(&event).await.unwrap();
                    stream.flush().await.unwrap();

                    loop {
                        let (opcode, payload) = read_masked_client_frame(&mut stream).await;
                        if opcode == 0x8 {
                            let close_resp = encode_server_frame(true, 0x8, &payload);
                            let _ = stream.write_all(&close_resp).await;
                            break;
                        }
                        assert_eq!(opcode, 0x1, "expected text CDP frame");
                        let msg: Value = serde_json::from_slice(&payload).unwrap();
                        let id = msg["id"].as_u64().unwrap();
                        let method = msg["method"].as_str().unwrap().to_string();
                        let params = msg["params"].clone();
                        server_calls.lock().await.push((method.clone(), params));

                        if method == "Runtime.evaluate" {
                            // 测试分片（>125 字节）+ 中间穿插 Ping 控制帧。
                            let padding = "x".repeat(200);
                            let full_json = serde_json::to_string(&json!({
                                "id": id,
                                "result": {
                                    "result": {
                                        "type": "object",
                                        "value": { "hooked": 1, "pad": padding }
                                    }
                                }
                            }))
                            .unwrap();
                            let mid = full_json.len() / 2;
                            let part1 =
                                encode_server_frame(false, 0x1, &full_json.as_bytes()[..mid]);
                            let ping = encode_server_frame(true, 0x9, b"hb-ping");
                            let part2 =
                                encode_server_frame(true, 0x0, &full_json.as_bytes()[mid..]);
                            stream.write_all(&part1).await.unwrap();
                            stream.write_all(&ping).await.unwrap();
                            stream.write_all(&part2).await.unwrap();
                            stream.flush().await.unwrap();

                            let (pong_opcode, pong_payload) =
                                read_masked_client_frame(&mut stream).await;
                            assert_eq!(pong_opcode, 0xA, "client must reply Pong to Ping");
                            *server_pong.lock().await = Some(pong_payload);
                        } else {
                            let resp = serde_json::to_string(&json!({
                                "id": id,
                                "result": {}
                            }))
                            .unwrap();
                            let frame = encode_server_frame(true, 0x1, resp.as_bytes());
                            stream.write_all(&frame).await.unwrap();
                            stream.flush().await.unwrap();
                        }
                    }
                } else {
                    panic!("unexpected HTTP request line: {first_line}");
                }
            }
        });

        let outcome = apply_chinese_ui_to_port(port).await.unwrap();
        server.await.unwrap();

        assert_eq!(
            outcome,
            CdpApplyOutcome {
                targets_total: 2,
                page_targets_matched: 1,
                applied_targets: 1,
            }
        );
        assert_eq!(recorded_pong.lock().await.as_deref(), Some(&b"hb-ping"[..]));

        let calls = recorded_calls.lock().await;
        let methods: Vec<&str> = calls.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(
            methods,
            vec![
                "Page.enable",
                "Emulation.setLocaleOverride",
                "Page.addScriptToEvaluateOnNewDocument",
                "Runtime.evaluate",
            ]
        );
        assert_eq!(calls[1].1, json!({ "locale": "zh-CN" }));
        let new_doc_src = calls[2].1["source"].as_str().unwrap();
        assert!(new_doc_src.contains("72216192"));
        assert!(new_doc_src.contains("enable_i18n"));
        assert!(new_doc_src.contains("locale_source"));
        assert!(new_doc_src.contains("SYSTEM"));
        assert!(new_doc_src.contains("values_updated"));
        assert_eq!(calls[3].1["returnByValue"], json!(true));
    }
}
