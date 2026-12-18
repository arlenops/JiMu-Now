//! 官方 Codex 桌面端发现、进程检测、启停重启与中文 CDP 会话管理。
//!
//! 约束：绝不修改官方 Codex 桌面端磁盘上的任何文件（`ChatGPT.app`、`Codex.app`、
//! `WindowsApps`、`app.asar`、`webview.asar`、`Info.plist` 等），所有汉化注入
//! 均通过启动参数与内存态 CDP 完成。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::sync_utils::MutexExt;

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
const OFFICIAL_CODEX_BUNDLE_ID: &str = "com.openai.codex";
const PREFERRED_CDP_PORT: u16 = 9222;
const STOP_GRACEFUL_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_KILL_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(target_os = "windows")]
const LAUNCH_PID_WAIT_TIMEOUT: Duration = Duration::from_secs(8);
#[cfg(not(target_os = "windows"))]
const LAUNCH_PID_WAIT_TIMEOUT: Duration = Duration::from_secs(4);
const CDP_ATTACH_TIMEOUT: Duration = Duration::from_secs(25);

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodexDesktopStatus {
    pub installed: bool,
    pub running: bool,
    pub app_path: Option<String>,
    pub cdp_port: Option<u16>,
    pub chinese_ui_enabled: bool,
    pub chinese_applied_in_session: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscoveredCodexApp {
    /// 展示与启动路径：macOS 为 `.app` bundle 路径；Windows 为可执行文件路径。
    pub display_path: PathBuf,
    /// 主进程可执行文件路径（用于精确进程匹配）。
    pub executable_path: PathBuf,
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub is_msix: bool,
    /// MSIX AppUserModelId（`<PackageFamilyName>!<AppId>`），用于 `IApplicationActivationManager` 激活。
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub msix_aumid: Option<String>,
    /// `AppxManifest.xml` 中声明的 `ExecutionAlias` 文件名列表。
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub msix_execution_aliases: Vec<String>,
}

#[derive(Debug, Default)]
struct SessionState {
    generation: u64,
    cdp_port: Option<u16>,
    chinese_applied_in_session: bool,
    last_error: Option<String>,
    launching: bool,
}

static SESSION_GENERATION: AtomicU64 = AtomicU64::new(0);
static SESSION_STATE: LazyLock<Mutex<SessionState>> = LazyLock::new(Default::default);
static OP_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

fn read_chinese_ui_enabled() -> bool {
    crate::settings::get_settings().codex_chinese_ui
}

fn spawn_async_task<F>(future: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(future);
    } else {
        tauri::async_runtime::spawn(future);
    }
}

async fn run_blocking_app<T, F>(task: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, AppError> + Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|e| AppError::Message(format!("Codex 桌面端后台任务失败: {e}")))?
}

fn build_status_snapshot(
    discovered: Option<&DiscoveredCodexApp>,
    running_procs: &[(u32, Option<u16>)],
    chinese_ui_enabled: bool,
) -> CodexDesktopStatus {
    let running = !running_procs.is_empty();
    let detected_cdp_port = running_procs.iter().find_map(|(_, port)| *port);

    let mut state = SESSION_STATE.lock_recover();
    if !running && !state.launching {
        state.cdp_port = None;
        state.chinese_applied_in_session = false;
    }

    let cdp_port = if running {
        state.cdp_port.or(detected_cdp_port)
    } else {
        None
    };

    let chinese_applied_in_session = running && state.chinese_applied_in_session;

    CodexDesktopStatus {
        installed: discovered.is_some(),
        running,
        app_path: discovered.map(|app| app.display_path.to_string_lossy().into_owned()),
        cdp_port,
        chinese_ui_enabled,
        chinese_applied_in_session,
        last_error: state.last_error.clone(),
    }
}

fn collect_status_blocking(chinese_ui_enabled: bool) -> Result<CodexDesktopStatus, AppError> {
    let discovered = discover_official_codex();
    let running_procs = match discovered.as_ref() {
        Some(app) => find_running_codex_processes(app)?,
        None => Vec::new(),
    };
    Ok(build_status_snapshot(
        discovered.as_ref(),
        &running_procs,
        chinese_ui_enabled,
    ))
}

/// 获取官方 Codex 桌面端当前状态。
pub async fn get_codex_desktop_status() -> Result<CodexDesktopStatus, AppError> {
    let chinese_ui_enabled = read_chinese_ui_enabled();
    run_blocking_app(move || collect_status_blocking(chinese_ui_enabled)).await
}

/// 一键启动官方 Codex 桌面端。若已运行则返回当前状态，不重复打开第二个实例。
pub async fn launch_codex_desktop() -> Result<CodexDesktopStatus, AppError> {
    let _op_guard = OP_LOCK.lock().await;
    let chinese_ui_enabled = read_chinese_ui_enabled();

    let (app, running_procs) = run_blocking_app(|| {
        let app = discover_official_codex().ok_or_else(not_installed_error)?;
        let procs = find_running_codex_processes(&app)?;
        Ok((app, procs))
    })
    .await?;

    if !running_procs.is_empty() {
        return Ok(build_status_snapshot(
            Some(&app),
            &running_procs,
            chinese_ui_enabled,
        ));
    }

    launch_fresh_locked(app, chinese_ui_enabled).await
}

/// 一键重启官方 Codex 桌面端（先温和退出再兜底强杀，随后按当前设置拉起）。
pub async fn restart_codex_desktop() -> Result<CodexDesktopStatus, AppError> {
    let _op_guard = OP_LOCK.lock().await;
    let chinese_ui_enabled = read_chinese_ui_enabled();

    let (app, had_running) = run_blocking_app(|| {
        let app = discover_official_codex().ok_or_else(not_installed_error)?;
        let procs = find_running_codex_processes(&app)?;
        let had_running = !procs.is_empty();
        if had_running {
            stop_codex_processes_blocking(&app)?;
        }
        Ok((app, had_running))
    })
    .await?;

    {
        SESSION_GENERATION.fetch_add(1, Ordering::SeqCst);
        let mut state = SESSION_STATE.lock_recover();
        state.cdp_port = None;
        state.chinese_applied_in_session = false;
        state.last_error = None;
    }

    if had_running {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    launch_fresh_locked(app, chinese_ui_enabled).await
}

/// 停止正在运行的官方 Codex 桌面端。未安装或未运行时幂等返回未运行状态。
pub async fn stop_codex_desktop() -> Result<CodexDesktopStatus, AppError> {
    let _op_guard = OP_LOCK.lock().await;
    let chinese_ui_enabled = read_chinese_ui_enabled();

    SESSION_GENERATION.fetch_add(1, Ordering::SeqCst);

    let (discovered, procs) = run_blocking_app(|| {
        let discovered = discover_official_codex();
        if let Some(app) = discovered.as_ref() {
            stop_codex_processes_blocking(app)?;
        }
        let procs = match discovered.as_ref() {
            Some(app) => find_running_codex_processes(app)?,
            None => Vec::new(),
        };
        Ok((discovered, procs))
    })
    .await?;

    {
        let mut state = SESSION_STATE.lock_recover();
        state.cdp_port = None;
        state.chinese_applied_in_session = false;
        state.last_error = None;
        state.launching = false;
    }

    Ok(build_status_snapshot(
        discovered.as_ref(),
        &procs,
        chinese_ui_enabled,
    ))
}

/// 持久化设置 `settings.codex_chinese_ui`（不主动重启 Codex，由用户确认重启生效）。
pub async fn set_codex_chinese_ui_enabled(enabled: bool) -> Result<CodexDesktopStatus, AppError> {
    let _op_guard = OP_LOCK.lock().await;

    run_blocking_app(move || {
        let mut settings = crate::settings::get_settings();
        settings.codex_chinese_ui = enabled;
        crate::settings::update_settings(settings)?;
        collect_status_blocking(enabled)
    })
    .await
}

async fn launch_fresh_locked(
    app: DiscoveredCodexApp,
    chinese_ui_enabled: bool,
) -> Result<CodexDesktopStatus, AppError> {
    let cdp_port = if chinese_ui_enabled {
        Some(pick_cdp_port()?)
    } else {
        None
    };

    let generation = SESSION_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut state = SESSION_STATE.lock_recover();
        state.generation = generation;
        state.cdp_port = cdp_port;
        state.chinese_applied_in_session = false;
        state.last_error = None;
        state.launching = true;
    }

    let app_for_spawn = app.clone();
    let launch_result = run_blocking_app(move || {
        spawn_codex_process_blocking(&app_for_spawn, cdp_port, chinese_ui_enabled)?;
        wait_for_codex_startup_blocking(&app_for_spawn, LAUNCH_PID_WAIT_TIMEOUT)
    })
    .await;

    let running_procs = match launch_result {
        Ok(procs) => {
            let mut state = SESSION_STATE.lock_recover();
            state.launching = false;
            procs
        }
        Err(err) => {
            let mut state = SESSION_STATE.lock_recover();
            state.launching = false;
            state.cdp_port = None;
            state.chinese_applied_in_session = false;
            state.last_error = Some(err.to_string());
            return Err(err);
        }
    };

    if chinese_ui_enabled {
        if let Some(port) = cdp_port {
            spawn_cdp_session_watcher(generation, port);
        }
    }

    Ok(build_status_snapshot(
        Some(&app),
        &running_procs,
        chinese_ui_enabled,
    ))
}

fn spawn_cdp_session_watcher(generation: u64, port: u16) {
    spawn_async_task(async move {
        let started_at = Instant::now();
        let deadline = started_at + CDP_ATTACH_TIMEOUT;
        let mut last_error: Option<String> = None;

        while Instant::now() < deadline {
            if SESSION_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }

            match crate::services::codex_cdp_i18n::apply_chinese_ui_to_port(port).await {
                Ok(outcome) if outcome.applied_targets > 0 => {
                    if SESSION_GENERATION.load(Ordering::SeqCst) != generation {
                        return;
                    }
                    {
                        let mut state = SESSION_STATE.lock_recover();
                        if state.generation == generation {
                            state.chinese_applied_in_session = true;
                            state.last_error = None;
                        }
                    }
                    log::info!(
                        "已通过 CDP (127.0.0.1:{port}) 为 Codex 注入简体中文（目标 {}/{}）",
                        outcome.applied_targets,
                        outcome.page_targets_matched
                    );
                    return;
                }
                Ok(_) => {
                    // CDP 调试服务已监听，但页面渲染器尚未就绪。
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(err) => {
                    last_error = Some(err.to_string());
                    if started_at.elapsed() >= Duration::from_secs(2) {
                        let still_running = run_blocking_app(|| {
                            Ok(discover_official_codex()
                                .and_then(|app| find_running_codex_processes(&app).ok())
                                .is_some_and(|procs| !procs.is_empty()))
                        })
                        .await
                        .unwrap_or(true);
                        if !still_running {
                            return;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
            }
        }

        if SESSION_GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let message = last_error.unwrap_or_else(|| "等待 Codex CDP 调试端口就绪超时".to_string());
        log::warn!("Codex 中文 CDP 注入未完成 (port={port}): {message}");
        let mut state = SESSION_STATE.lock_recover();
        if state.generation == generation && !state.chinese_applied_in_session {
            state.last_error = Some(message);
        }
    });
}

fn not_installed_error() -> AppError {
    AppError::localized(
        "codex_desktop.not_installed",
        "未在本机检测到官方 Codex 桌面端",
        "Official Codex desktop app is not installed on this device.",
    )
}

/// 优先尝试绑定 `127.0.0.1:9222`，被占用时回退到系统分配的可用回环端口。
pub fn pick_cdp_port() -> Result<u16, AppError> {
    if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", PREFERRED_CDP_PORT)) {
        let port = listener
            .local_addr()
            .map(|addr| addr.port())
            .unwrap_or(PREFERRED_CDP_PORT);
        drop(listener);
        return Ok(port);
    }

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| AppError::Message(format!("分配本地 CDP 调试端口失败: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| AppError::Message(format!("读取本地 CDP 调试端口失败: {e}")))?
        .port();
    drop(listener);
    Ok(port)
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn build_macos_open_args(
    bundle_path: &Path,
    cdp_port: Option<u16>,
    chinese_ui: bool,
) -> Vec<String> {
    let mut args = vec![
        "-n".to_string(),
        "-a".to_string(),
        bundle_path.to_string_lossy().into_owned(),
    ];

    if chinese_ui {
        args.push("--env".to_string());
        args.push("LANG=zh_CN.UTF-8".to_string());
        args.push("--env".to_string());
        args.push("LC_ALL=zh_CN.UTF-8".to_string());
    }

    if chinese_ui || cdp_port.is_some() {
        args.push("--args".to_string());
        if let Some(port) = cdp_port {
            args.push(format!("--remote-debugging-port={port}"));
            args.push("--remote-debugging-address=127.0.0.1".to_string());
        }
        if chinese_ui {
            args.push("--lang=zh-CN".to_string());
            args.push("-AppleLanguages".to_string());
            args.push("(zh-Hans-CN)".to_string());
        }
    }

    args
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn build_windows_launch_args(cdp_port: Option<u16>, chinese_ui: bool) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(port) = cdp_port {
        args.push(format!("--remote-debugging-port={port}"));
        args.push("--remote-debugging-address=127.0.0.1".to_string());
    }
    if chinese_ui {
        args.push("--lang=zh-CN".to_string());
    }
    args
}

#[cfg_attr(not(any(target_os = "macos", windows, test)), allow(dead_code))]
fn is_chromium_helper_args(args: &str) -> bool {
    args.split_whitespace()
        .any(|token| token == "--type" || token.starts_with("--type="))
}

#[cfg_attr(not(any(target_os = "macos", windows, test)), allow(dead_code))]
fn extract_cdp_port_from_args(args: &str) -> Option<u16> {
    let mut iter = args.split_whitespace();
    while let Some(token) = iter.next() {
        if let Some(raw) = token.strip_prefix("--remote-debugging-port=") {
            if let Ok(port) = raw.trim().parse::<u16>() {
                if port > 0 {
                    return Some(port);
                }
            }
        } else if token == "--remote-debugging-port" {
            if let Some(next) = iter.next() {
                if let Ok(port) = next.trim().parse::<u16>() {
                    if port > 0 {
                        return Some(port);
                    }
                }
            }
        }
    }
    None
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn matches_exec_prefix(args: &str, exec_prefix: &str) -> bool {
    let Some(rest) = args.strip_prefix(exec_prefix) else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let next_token = rest.split_whitespace().next().unwrap_or_default();
    if next_token.is_empty() {
        return true;
    }
    next_token.starts_with('-') || next_token.starts_with('/') || next_token.contains("://")
}

/// 纯函数：从 `ps -ax -o pid=,args=` 输出中匹配官方 Codex 主进程，
/// 严格排除 `--type=` 子进程、`ChatGPT for Chrome` 插件宿主与第三方 fork。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn parse_macos_codex_processes(
    ps_output: &str,
    executable_path: &Path,
) -> Vec<(u32, Option<u16>)> {
    let mut candidates = vec![executable_path.to_string_lossy().into_owned()];
    if let Ok(canonical) = std::fs::canonicalize(executable_path) {
        let canonical_str = canonical.to_string_lossy().into_owned();
        if !candidates.contains(&canonical_str) {
            candidates.push(canonical_str);
        }
    }

    let mut matched = Vec::new();
    for line in ps_output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(split_idx) = trimmed.find(char::is_whitespace) else {
            continue;
        };
        let (pid_str, rest) = trimmed.split_at(split_idx);
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        let args = rest.trim_start();
        if is_chromium_helper_args(args) {
            continue;
        }
        if !candidates
            .iter()
            .any(|exec| matches_exec_prefix(args, exec))
        {
            continue;
        }
        let cdp_port = extract_cdp_port_from_args(args);
        matched.push((pid, cdp_port));
    }
    matched
}

#[cfg(test)]
pub(crate) fn parse_macos_codex_pids(ps_output: &str, executable_path: &Path) -> Vec<u32> {
    parse_macos_codex_processes(ps_output, executable_path)
        .into_iter()
        .map(|(pid, _)| pid)
        .collect()
}

/// 从 XML `Info.plist` 根 `<dict>` 中提取顶层 `<key>target_key</key>` 对应的 `<string>` 值。
/// 会跳过嵌套 `<dict>` / `<array>` 与 XML 注释，避免误读子配置里的同名键。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn extract_plist_top_level_string(xml: &str, target_key: &str) -> Option<String> {
    let mut dict_depth: usize = 0;
    let mut array_depth: usize = 0;
    let mut pending_match = false;
    let mut pos = 0;
    let bytes = xml.as_bytes();

    while pos < bytes.len() {
        let Some(rel_lt) = xml[pos..].find('<') else {
            break;
        };
        let tag_start = pos + rel_lt;

        if xml[tag_start..].starts_with("<!--") {
            let Some(end_comment) = xml[tag_start + 4..].find("-->") else {
                break;
            };
            pos = tag_start + 4 + end_comment + 3;
            continue;
        }

        let Some(rel_gt) = xml[tag_start + 1..].find('>') else {
            break;
        };
        let tag_end = tag_start + 1 + rel_gt;
        let tag_raw = xml[tag_start + 1..tag_end].trim();
        pos = tag_end + 1;

        if tag_raw.starts_with('?') || tag_raw.starts_with('!') {
            continue;
        }

        let self_closing = tag_raw.ends_with('/');
        let tag_clean = tag_raw.trim_end_matches('/').trim();
        let is_closing = tag_clean.starts_with('/');
        let tag_name = tag_clean
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or_default();

        match (tag_name, is_closing, self_closing) {
            ("dict", false, false) => {
                pending_match = false;
                dict_depth += 1;
            }
            ("dict", true, _) => {
                pending_match = false;
                dict_depth = dict_depth.saturating_sub(1);
            }
            ("array", false, false) => {
                pending_match = false;
                array_depth += 1;
            }
            ("array", true, _) => {
                pending_match = false;
                array_depth = array_depth.saturating_sub(1);
            }
            ("key", false, false) => {
                let Some(close_rel) = xml[pos..].find("</key>") else {
                    break;
                };
                let key_text = unescape_xml(&xml[pos..pos + close_rel]);
                pos += close_rel + "</key>".len();
                pending_match =
                    dict_depth == 1 && array_depth == 0 && key_text.trim() == target_key;
            }
            ("string", false, false) => {
                let Some(close_rel) = xml[pos..].find("</string>") else {
                    break;
                };
                let val_text = unescape_xml(&xml[pos..pos + close_rel]);
                pos += close_rel + "</string>".len();
                if pending_match && dict_depth == 1 && array_depth == 0 {
                    return Some(val_text.trim().to_string());
                }
                pending_match = false;
            }
            ("string", false, true) => {
                if pending_match && dict_depth == 1 && array_depth == 0 {
                    return Some(String::new());
                }
                pending_match = false;
            }
            (_, false, _) => {
                if dict_depth == 1 && array_depth == 0 {
                    pending_match = false;
                }
            }
            _ => {}
        }
    }

    None
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn unescape_xml(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn read_plist_bundle_metadata(plist_path: &Path) -> Option<(String, String)> {
    let bytes = std::fs::read(plist_path).ok()?;
    let xml = if bytes.starts_with(b"bplist") {
        let output = Command::new("/usr/bin/plutil")
            .args(["-convert", "xml1", "-o", "-"])
            .arg(plist_path)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()?
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => {
                let output = Command::new("/usr/bin/plutil")
                    .args(["-convert", "xml1", "-o", "-"])
                    .arg(plist_path)
                    .output()
                    .ok()?;
                if !output.status.success() {
                    return None;
                }
                String::from_utf8(output.stdout).ok()?
            }
        }
    };

    let bundle_id = extract_plist_top_level_string(&xml, "CFBundleIdentifier")?;
    let executable = extract_plist_top_level_string(&xml, "CFBundleExecutable")?;
    Some((bundle_id, executable))
}

/// 在指定的 Applications 目录列表下查找官方 Codex 桌面端（`CFBundleIdentifier == "com.openai.codex"`）。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn discover_macos_codex_in_dirs(dirs: &[PathBuf]) -> Option<DiscoveredCodexApp> {
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }

        let mut candidates = vec![dir.join("Codex.app"), dir.join("ChatGPT.app")];
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut others: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                })
                .filter(|path| !candidates.contains(path))
                .collect();
            others.sort();
            candidates.extend(others);
        }

        for bundle_path in candidates {
            let plist_path = bundle_path.join("Contents/Info.plist");
            if !plist_path.is_file() {
                continue;
            }
            let Some((bundle_id, executable_name)) = read_plist_bundle_metadata(&plist_path) else {
                continue;
            };
            if bundle_id != OFFICIAL_CODEX_BUNDLE_ID || executable_name.is_empty() {
                continue;
            }
            let executable_path = bundle_path.join("Contents/MacOS").join(&executable_name);
            if !executable_path.is_file() {
                continue;
            }
            return Some(DiscoveredCodexApp {
                display_path: bundle_path,
                executable_path,
                is_msix: false,
                msix_aumid: None,
                msix_execution_aliases: Vec::new(),
            });
        }
    }

    None
}

#[cfg(target_os = "macos")]
fn discover_official_codex() -> Option<DiscoveredCodexApp> {
    let dirs = [
        PathBuf::from("/Applications"),
        crate::config::get_home_dir().join("Applications"),
    ];
    discover_macos_codex_in_dirs(&dirs)
}

#[cfg(target_os = "macos")]
fn find_running_codex_processes(
    app: &DiscoveredCodexApp,
) -> Result<Vec<(u32, Option<u16>)>, AppError> {
    let output = Command::new("/bin/ps")
        .args(["-ax", "-o", "pid=,args="])
        .output()
        .map_err(|e| AppError::Message(format!("执行 ps 检测 Codex 进程失败: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Message(format!(
            "ps 检测 Codex 进程失败: {}",
            stderr.trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_macos_codex_processes(&stdout, &app.executable_path))
}

#[cfg(target_os = "macos")]
fn send_posix_signal(pid: u32, signal: libc::c_int) {
    // SAFETY: `pid` 来自 `ps` 枚举到的正整数进程 ID，`libc::kill` 为线程安全系统调用。
    unsafe {
        libc::kill(pid as libc::pid_t, signal);
    }
}

#[cfg(target_os = "macos")]
fn stop_codex_processes_blocking(app: &DiscoveredCodexApp) -> Result<(), AppError> {
    let initial = find_running_codex_processes(app)?;
    if initial.is_empty() {
        return Ok(());
    }

    // 1. 尝试通过 AppleScript 温和退出官方 app（按 bundle id 寻址，限时防卡死）。
    if let Ok(mut child) = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!(
                "with timeout of 1 seconds\ntell application id \"{OFFICIAL_CODEX_BUNDLE_ID}\" to quit\nend timeout"
            ),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let script_deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < script_deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
    }

    std::thread::sleep(Duration::from_millis(250));

    // 2. 向仍存活的主进程发 SIGTERM，最多轮询 5 秒。
    let remaining = find_running_codex_processes(app)?;
    for (pid, _) in &remaining {
        send_posix_signal(*pid, libc::SIGTERM);
    }

    let graceful_deadline = Instant::now() + STOP_GRACEFUL_TIMEOUT;
    loop {
        let alive = find_running_codex_processes(app)?;
        if alive.is_empty() {
            return Ok(());
        }
        if Instant::now() >= graceful_deadline {
            // 3. 超时兜底 SIGKILL，并再等待最多 2 秒确认退出。
            for (pid, _) in &alive {
                send_posix_signal(*pid, libc::SIGKILL);
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    let kill_deadline = Instant::now() + STOP_KILL_TIMEOUT;
    loop {
        let alive = find_running_codex_processes(app)?;
        if alive.is_empty() {
            return Ok(());
        }
        if Instant::now() >= kill_deadline {
            let pids: Vec<String> = alive.iter().map(|(pid, _)| pid.to_string()).collect();
            return Err(AppError::Message(format!(
                "停止 Codex 超时，仍有主进程存活: {}",
                pids.join(", ")
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(target_os = "macos")]
fn spawn_codex_process_blocking(
    app: &DiscoveredCodexApp,
    cdp_port: Option<u16>,
    chinese_ui: bool,
) -> Result<(), AppError> {
    let args = build_macos_open_args(&app.display_path, cdp_port, chinese_ui);
    let output = Command::new("/usr/bin/open")
        .args(&args)
        .output()
        .map_err(|e| AppError::Message(format!("启动 Codex 失败: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(AppError::Message(format!(
            "启动 Codex 失败（open 返回 {}）: {detail}",
            output.status
        )));
    }
    Ok(())
}

// ===== Windows 发现、进程匹配与启停 =====

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn resolve_windows_app_from_install_dir(dir: &Path) -> Option<PathBuf> {
    let candidates = [
        dir.join("app").join("Codex.exe"),
        dir.join("app").join("ChatGPT.exe"),
        dir.join("Codex.exe"),
        dir.join("ChatGPT.exe"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn parse_display_icon_exe(raw: &str) -> Option<PathBuf> {
    let mut trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('"') {
        if let Some(end_quote) = trimmed[1..].find('"') {
            trimmed = &trimmed[1..1 + end_quote];
        }
    } else if let Some(comma_idx) = trimmed.rfind(',') {
        let suffix = trimmed[comma_idx + 1..].trim();
        if suffix.parse::<i32>().is_ok() {
            trimmed = trimmed[..comma_idx].trim();
        }
    }
    let trimmed = trimmed.trim_matches('"').trim();
    if trimmed.to_ascii_lowercase().ends_with(".exe") {
        Some(PathBuf::from(trimmed))
    } else {
        None
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn is_official_windows_uninstall_entry(
    display_name: &str,
    publisher: Option<&str>,
) -> bool {
    let name = display_name.trim().to_ascii_lowercase();
    if name.is_empty() || name.contains("oioi") || name.contains("unofficial") {
        return false;
    }
    let matches_codex_name = ["codex", "openai codex"].iter().any(|prefix| {
        let Some(rest) = name.strip_prefix(prefix) else {
            return false;
        };
        rest.is_empty()
            || rest.strip_prefix(' ').is_some_and(|ver| {
                let ver = ver.trim_start();
                ver.strip_prefix('v')
                    .unwrap_or(ver)
                    .starts_with(|c: char| c.is_ascii_digit())
            })
    });
    if matches_codex_name {
        return true;
    }
    let is_chatgpt = name == "chatgpt"
        || name
            .strip_prefix("chatgpt ")
            .is_some_and(|v| v.trim_start().starts_with(|c: char| c.is_ascii_digit()));
    is_chatgpt
        && publisher
            .map(|p| p.to_ascii_lowercase().contains("openai"))
            .unwrap_or(false)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn normalize_win_path_key(path: &str) -> String {
    path.trim().replace('/', "\\").to_ascii_lowercase()
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn windows_path_file_name(raw: &str) -> Option<&str> {
    raw.trim()
        .rsplit(['\\', '/'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) struct WindowsMsixPackageInfo {
    pub install_location: PathBuf,
    pub package_family_name: String,
    pub app_id: Option<String>,
    pub manifest_executable: Option<String>,
    pub execution_aliases: Vec<String>,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl WindowsMsixPackageInfo {
    pub(crate) fn aumid(&self) -> Option<String> {
        let pfn = self.package_family_name.trim();
        if pfn.is_empty() {
            return None;
        }
        let app_id = self
            .app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("App");
        Some(format!("{pfn}!{app_id}"))
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn push_unique_alias(aliases: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, raw: &str) {
    if let Some(name) = windows_path_file_name(raw) {
        let key = name.to_ascii_lowercase();
        if seen.insert(key) {
            aliases.push(name.to_string());
        }
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn parse_windows_msix_discovery_output(output: &str) -> Vec<WindowsMsixPackageInfo> {
    let mut results = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(5, '|');
        let Some(install_raw) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let pfn = parts.next().map(str::trim).unwrap_or_default().to_string();
        let app_id = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let manifest_executable = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let aliases_csv = parts.next().unwrap_or_default();

        let mut aliases = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for item in aliases_csv.split(',') {
            push_unique_alias(&mut aliases, &mut seen, item);
        }

        results.push(WindowsMsixPackageInfo {
            install_location: PathBuf::from(install_raw),
            package_family_name: pfn,
            app_id,
            manifest_executable,
            execution_aliases: aliases,
        });
    }
    results
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn find_xml_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (idx, ch) in s.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '>' {
            return Some(idx);
        }
    }
    None
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn unescape_xml_attr(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn extract_xml_attr(tag: &str, attr_name: &str) -> Option<String> {
    let mut i = 0;
    let bytes = tag.as_bytes();
    if bytes.first() == Some(&b'<') {
        i = 1;
        while i < tag.len() {
            let ch = tag[i..].chars().next()?;
            if ch.is_ascii_whitespace() || ch == '>' || ch == '/' {
                break;
            }
            i += ch.len_utf8();
        }
    }

    while i < tag.len() {
        while i < tag.len() {
            let ch = tag[i..].chars().next()?;
            if !ch.is_ascii_whitespace() {
                break;
            }
            i += ch.len_utf8();
        }
        if i >= tag.len() {
            break;
        }
        let ch = tag[i..].chars().next()?;
        if ch == '>' || ch == '/' {
            break;
        }

        let name_start = i;
        while i < tag.len() {
            let c = tag[i..].chars().next()?;
            if c.is_ascii_whitespace() || c == '=' || c == '>' || c == '/' {
                break;
            }
            i += c.len_utf8();
        }
        let name = &tag[name_start..i];

        while i < tag.len() {
            let c = tag[i..].chars().next()?;
            if !c.is_ascii_whitespace() {
                break;
            }
            i += c.len_utf8();
        }
        if i >= tag.len() || tag[i..].chars().next() != Some('=') {
            continue;
        }
        i += 1;

        while i < tag.len() {
            let c = tag[i..].chars().next()?;
            if !c.is_ascii_whitespace() {
                break;
            }
            i += c.len_utf8();
        }
        if i >= tag.len() {
            break;
        }

        let quote_char = tag[i..].chars().next()?;
        let val = if quote_char == '"' || quote_char == '\'' {
            i += 1;
            let val_start = i;
            let mut val_end = tag.len();
            while i < tag.len() {
                let c = tag[i..].chars().next()?;
                if c == quote_char {
                    val_end = i;
                    i += 1;
                    break;
                }
                i += c.len_utf8();
            }
            &tag[val_start..val_end]
        } else {
            let val_start = i;
            while i < tag.len() {
                let c = tag[i..].chars().next()?;
                if c.is_ascii_whitespace() || c == '>' || c == '/' {
                    break;
                }
                i += c.len_utf8();
            }
            &tag[val_start..i]
        };

        if name == attr_name {
            let trimmed = unescape_xml_attr(val).trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
            return None;
        }
    }

    None
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn parse_appx_manifest_metadata(
    xml: &str,
) -> (Option<String>, Option<String>, Vec<String>) {
    let clean = strip_xml_comments(xml);
    let mut app_id: Option<String> = None;
    let mut manifest_exe: Option<String> = None;
    let mut saw_application = false;
    let mut aliases = Vec::new();
    let mut seen_aliases = std::collections::HashSet::new();

    let mut pos = 0;
    while let Some(rel) = clean[pos..].find('<') {
        let lt_pos = pos + rel;
        let after_lt = &clean[lt_pos + 1..];
        let tag_name_end = after_lt
            .char_indices()
            .find(|(_, c)| c.is_ascii_whitespace() || *c == '>' || *c == '/')
            .map(|(idx, _)| idx)
            .unwrap_or(after_lt.len());
        let tag_name = &after_lt[..tag_name_end];

        let Some(tag_end_rel) = find_xml_tag_end(&clean[lt_pos..]) else {
            break;
        };
        let tag = &clean[lt_pos..=lt_pos + tag_end_rel];
        pos = lt_pos + tag_end_rel + 1;

        if tag_name.is_empty()
            || tag_name.starts_with('/')
            || tag_name.starts_with('!')
            || tag_name.starts_with('?')
        {
            continue;
        }

        if !saw_application && (tag_name == "Application" || tag_name.ends_with(":Application")) {
            saw_application = true;
            app_id = extract_xml_attr(tag, "Id");
            manifest_exe = extract_xml_attr(tag, "Executable");
        } else if tag_name == "ExecutionAlias" || tag_name.ends_with(":ExecutionAlias") {
            if let Some(alias_raw) = extract_xml_attr(tag, "Alias") {
                push_unique_alias(&mut aliases, &mut seen_aliases, &alias_raw);
            }
        }
    }

    (app_id, manifest_exe, aliases)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn collect_windows_execution_alias_candidates(
    local_app_data: &Path,
    exe_path: &Path,
    manifest_aliases: &[String],
) -> Vec<PathBuf> {
    let win_apps_dir = local_app_data.join("Microsoft").join("WindowsApps");
    let excluded_key = normalize_win_path_key(&exe_path.to_string_lossy());
    let mut candidates = Vec::new();
    let mut seen_names = std::collections::HashSet::new();

    let mut try_push = |raw_name: &str| {
        let Some(name) = windows_path_file_name(raw_name) else {
            return;
        };
        if !seen_names.insert(name.to_ascii_lowercase()) {
            return;
        }
        let candidate = win_apps_dir.join(name);
        if normalize_win_path_key(&candidate.to_string_lossy()) == excluded_key {
            return;
        }
        candidates.push(candidate);
    };

    for alias in manifest_aliases {
        try_push(alias);
    }
    let exe_str = exe_path.to_string_lossy();
    if let Some(exe_name) = windows_path_file_name(&exe_str) {
        try_push(exe_name);
    }
    try_push("Codex.exe");
    try_push("ChatGPT.exe");

    candidates
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn join_windows_args(args: &[String]) -> String {
    let mut out = String::new();
    for (idx, arg) in args.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let needs_quotes = arg.is_empty()
            || arg
                .chars()
                .any(|c| c == ' ' || c == '\t' || c == '\n' || c == '\x0b' || c == '"');
        if !needs_quotes {
            out.push_str(arg);
            continue;
        }
        out.push('"');
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            if ch == '\\' {
                backslashes += 1;
            } else if ch == '"' {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            } else {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                out.push(ch);
                backslashes = 0;
            }
        }
        for _ in 0..(backslashes * 2) {
            out.push('\\');
        }
        out.push('"');
    }
    out
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn is_excluded_windows_path(lower_path: &str) -> bool {
    lower_path.contains("\\.codex\\plugins")
        || lower_path.contains("chatgpt for chrome")
        || lower_path.contains("oioi")
}

/// 纯函数：解析 Windows PowerShell `Get-CimInstance Win32_Process` 输出
/// （每行格式 `<ProcessId>|<ExecutablePath>|<CommandLine>`），排除 `--type=` 子进程与 Chrome 插件宿主。
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn parse_windows_codex_processes(
    output: &str,
    expected_exe: Option<&Path>,
) -> Vec<(u32, Option<u16>)> {
    let expected_lower = expected_exe.map(|p| normalize_win_path_key(&p.to_string_lossy()));
    let allow_msix_windowsapps = expected_lower
        .as_deref()
        .is_some_and(|p| p.contains("\\windowsapps\\"));

    let mut matched = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(3, '|');
        let Some(pid_str) = parts.next() else {
            continue;
        };
        let Some(exe_path) = parts.next() else {
            continue;
        };
        let cmd_line = parts.next().unwrap_or_default();

        let Ok(pid) = pid_str.trim().parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        if is_chromium_helper_args(cmd_line) {
            continue;
        }

        let exe_norm = normalize_win_path_key(exe_path);
        if exe_norm.is_empty() || is_excluded_windows_path(&exe_norm) {
            continue;
        }

        let path_matches = match expected_lower.as_deref() {
            Some(expected) => {
                exe_norm == expected
                    || (allow_msix_windowsapps
                        && exe_norm.contains("\\windowsapps\\openai.codex_")
                        && (exe_norm.ends_with("\\codex.exe")
                            || exe_norm.ends_with("\\chatgpt.exe")))
            }
            None => {
                (exe_norm.ends_with("\\codex.exe") || exe_norm.ends_with("\\chatgpt.exe"))
                    && (exe_norm.contains("openai")
                        || exe_norm.contains("\\codex\\")
                        || exe_norm.contains("\\windowsapps\\openai.codex_"))
            }
        };

        if !path_matches {
            continue;
        }

        matched.push((pid, extract_cdp_port_from_args(cmd_line)));
    }
    matched
}

#[cfg(target_os = "windows")]
fn run_powershell_hidden(script: &str) -> Result<String, AppError> {
    use std::os::windows::process::CommandExt;

    let full_script = format!("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; {script}");
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &full_script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| AppError::Message(format!("执行 PowerShell 失败: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Message(format!(
            "PowerShell 命令失败 ({}): {}",
            output.status,
            stderr.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(target_os = "windows")]
fn windows_path_exists_or_reparse(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok() || path.exists()
}

#[cfg(target_os = "windows")]
fn discover_windows_msix_codex() -> Option<DiscoveredCodexApp> {
    let stdout = run_powershell_hidden(
        r#"Get-AppxPackage -Name 'OpenAI.Codex' -ErrorAction SilentlyContinue | ForEach-Object { $loc = $_.InstallLocation; $pfn = $_.PackageFamilyName; $appId = ''; $exe = ''; $aliases = @(); try { $m = Get-AppxPackageManifest -Package $_.PackageFullName -ErrorAction SilentlyContinue; if ($m -and $m.Package -and $m.Package.Applications -and $m.Package.Applications.Application) { $app = @($m.Package.Applications.Application)[0]; if ($app) { $appId = [string]$app.Id; $exe = [string]$app.Executable } }; if ($m) { $nodes = $m.SelectNodes("//*[local-name()='ExecutionAlias']/@Alias"); if ($nodes) { $aliases = @($nodes | ForEach-Object { [string]$_.Value } | Where-Object { $_ }) } } } catch {}; "$loc|$pfn|$appId|$exe|$($aliases -join ',')" }"#,
    )
    .ok()?;

    for mut pkg in parse_windows_msix_discovery_output(&stdout) {
        if pkg.app_id.is_none()
            || pkg.manifest_executable.is_none()
            || pkg.execution_aliases.is_empty()
        {
            if let Ok(xml) = std::fs::read_to_string(pkg.install_location.join("AppxManifest.xml"))
            {
                let (parsed_app_id, parsed_exe, parsed_aliases) = parse_appx_manifest_metadata(&xml);
                if pkg.app_id.is_none() {
                    pkg.app_id = parsed_app_id;
                }
                if pkg.manifest_executable.is_none() {
                    pkg.manifest_executable = parsed_exe;
                }
                if pkg.execution_aliases.is_empty() {
                    pkg.execution_aliases = parsed_aliases;
                }
            }
        }

        let aumid = pkg.aumid();
        let exe = resolve_windows_app_from_install_dir(&pkg.install_location)
            .or_else(|| {
                pkg.manifest_executable
                    .as_deref()
                    .map(|rel| pkg.install_location.join(rel.replace('/', "\\")))
            })
            .or_else(|| {
                (!pkg.package_family_name.trim().is_empty())
                    .then(|| pkg.install_location.join("app").join("Codex.exe"))
            });

        if let Some(exe) = exe {
            return Some(DiscoveredCodexApp {
                display_path: exe.clone(),
                executable_path: exe,
                is_msix: true,
                msix_aumid: aumid,
                msix_execution_aliases: pkg.execution_aliases,
            });
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn discover_windows_uninstall_registry() -> Option<DiscoveredCodexApp> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    for (hive, subkey) in [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ] {
        let Ok(parent) = RegKey::predef(hive).open_subkey(subkey) else {
            continue;
        };
        for key in parent.enum_keys().flatten() {
            let Ok(item) = parent.open_subkey(&key) else {
                continue;
            };
            let Ok(display_name) = item.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let publisher = item.get_value::<String, _>("Publisher").ok();
            if !is_official_windows_uninstall_entry(&display_name, publisher.as_deref()) {
                continue;
            }
            if let Ok(install_loc) = item.get_value::<String, _>("InstallLocation") {
                let loc = PathBuf::from(install_loc.trim().trim_matches('"'));
                if let Some(exe) = resolve_windows_app_from_install_dir(&loc) {
                    let is_msix =
                        normalize_win_path_key(&exe.to_string_lossy()).contains("\\windowsapps\\");
                    return Some(DiscoveredCodexApp {
                        display_path: exe.clone(),
                        executable_path: exe,
                        is_msix,
                        msix_aumid: None,
                        msix_execution_aliases: Vec::new(),
                    });
                }
            }
            if let Ok(display_icon) = item.get_value::<String, _>("DisplayIcon") {
                if let Some(exe) = parse_display_icon_exe(&display_icon) {
                    if exe.is_file() {
                        let is_msix = normalize_win_path_key(&exe.to_string_lossy())
                            .contains("\\windowsapps\\");
                        return Some(DiscoveredCodexApp {
                            display_path: exe.clone(),
                            executable_path: exe,
                            is_msix,
                            msix_aumid: None,
                            msix_execution_aliases: Vec::new(),
                        });
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn discover_official_codex() -> Option<DiscoveredCodexApp> {
    if let Some(app) = discover_windows_msix_codex() {
        return Some(app);
    }

    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local_app_data);
        let program_candidates = [
            base.join("Programs").join("Codex").join("Codex.exe"),
            base.join("Programs").join("OpenAI Codex").join("Codex.exe"),
            base.join("Programs").join("Codex").join("ChatGPT.exe"),
            base.join("Programs")
                .join("OpenAI Codex")
                .join("ChatGPT.exe"),
        ];
        for exe in program_candidates {
            if exe.is_file() {
                return Some(DiscoveredCodexApp {
                    display_path: exe.clone(),
                    executable_path: exe,
                    is_msix: false,
                    msix_aumid: None,
                    msix_execution_aliases: Vec::new(),
                });
            }
        }

        let windows_apps_alias = base.join("Microsoft").join("WindowsApps").join("Codex.exe");
        if windows_path_exists_or_reparse(&windows_apps_alias) {
            return Some(DiscoveredCodexApp {
                display_path: windows_apps_alias.clone(),
                executable_path: windows_apps_alias,
                is_msix: true,
                msix_aumid: None,
                msix_execution_aliases: Vec::new(),
            });
        }
    }

    discover_windows_uninstall_registry()
}

#[cfg(target_os = "windows")]
fn find_running_codex_processes(
    app: &DiscoveredCodexApp,
) -> Result<Vec<(u32, Option<u16>)>, AppError> {
    let stdout = run_powershell_hidden(
        "Get-CimInstance Win32_Process | Where-Object { $_.Name -in @('Codex.exe', 'ChatGPT.exe') } | ForEach-Object { \"$($_.ProcessId)|$($_.ExecutablePath)|$($_.CommandLine)\" }",
    )?;
    Ok(parse_windows_codex_processes(
        &stdout,
        Some(&app.executable_path),
    ))
}

#[cfg(target_os = "windows")]
fn stop_codex_processes_blocking(app: &DiscoveredCodexApp) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;

    let initial = find_running_codex_processes(app)?;
    if initial.is_empty() {
        return Ok(());
    }

    // 1. 先尝试温和关闭主窗口（不带 /F）。
    for (pid, _) in &initial {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let graceful_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let alive = find_running_codex_processes(app)?;
        if alive.is_empty() {
            return Ok(());
        }
        if Instant::now() >= graceful_deadline {
            // 2. 强制结束进程树。
            for (pid, _) in &alive {
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    let kill_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let alive = find_running_codex_processes(app)?;
        if alive.is_empty() {
            return Ok(());
        }
        if Instant::now() >= kill_deadline {
            let pids: Vec<String> = alive.iter().map(|(pid, _)| pid.to_string()).collect();
            return Err(AppError::Message(format!(
                "停止 Codex 超时，仍有进程存活: {}",
                pids.join(", ")
            )));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
struct ComInitGuard {
    should_uninitialize: bool,
}

#[cfg(target_os = "windows")]
impl ComInitGuard {
    fn new() -> Result<Self, String> {
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        match hr.ok() {
            Ok(()) => Ok(Self {
                should_uninitialize: true,
            }),
            Err(_) if hr == RPC_E_CHANGED_MODE => Ok(Self {
                should_uninitialize: false,
            }),
            Err(err) => Err(format!("CoInitializeEx 失败: {err}")),
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn activate_msix_app_via_com(aumid: &str, args: &[String]) -> Result<u32, String> {
    use windows::core::{IUnknown, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, IApplicationActivationManager, AO_NONE,
    };

    let _com_guard = ComInitGuard::new()?;
    let manager: IApplicationActivationManager =
        unsafe { CoCreateInstance(&ApplicationActivationManager, None::<&IUnknown>, CLSCTX_ALL) }
            .map_err(|e| format!("创建 IApplicationActivationManager 失败: {e}"))?;

    let aumid_h = HSTRING::from(aumid);
    let joined_args = join_windows_args(args);
    let args_h = (!joined_args.is_empty()).then(|| HSTRING::from(joined_args.as_str()));

    let pid = unsafe {
        match args_h.as_ref() {
            Some(arg_str) => manager.ActivateApplication(&aumid_h, arg_str, AO_NONE),
            None => manager.ActivateApplication(&aumid_h, PCWSTR::null(), AO_NONE),
        }
    }
    .map_err(|e| format!("ActivateApplication({aumid}) 失败: {e}"))?;

    Ok(pid)
}

#[cfg(target_os = "windows")]
fn spawn_via_shell_execute(
    target: &str,
    args: &[String],
    working_dir: Option<&Path>,
) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op_wide = to_wide_null("open");
    let target_wide = to_wide_null(target);
    let joined_args = join_windows_args(args);
    let args_wide = (!joined_args.is_empty()).then(|| to_wide_null(&joined_args));
    let dir_wide = working_dir.map(|dir| to_wide_null(&dir.to_string_lossy()));

    let hinst = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op_wide.as_ptr(),
            target_wide.as_ptr(),
            args_wide.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            dir_wide.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            SW_SHOWNORMAL,
        )
    };

    let code = hinst as isize;
    if code > 32 {
        Ok(())
    } else {
        let os_err = std::io::Error::last_os_error();
        Err(format!("ShellExecuteW 返回 {code} ({os_err})"))
    }
}

#[cfg(target_os = "windows")]
fn spawn_windows_command_raw(program: &Path, args: &[String]) -> Result<(), std::io::Error> {
    use std::os::windows::process::CommandExt;

    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

#[cfg(target_os = "windows")]
fn spawn_windows_msix_codex_blocking(
    app: &DiscoveredCodexApp,
    args: &[String],
) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;

    let mut attempts = Vec::new();

    // 1. 首选官方 MSIX COM 激活：无需直接访问受保护 WindowsApps 文件，且原生支持传递命令行参数。
    if let Some(aumid) = app.msix_aumid.as_deref() {
        match activate_msix_app_via_com(aumid, args) {
            Ok(pid) => {
                log::debug!(
                    "已通过 IApplicationActivationManager 启动 Codex (AUMID={aumid}, pid={pid})"
                );
                return Ok(());
            }
            Err(err) => {
                log::warn!("COM 激活 Codex 失败 (AUMID={aumid}): {err}");
                attempts.push(format!("COM激活({aumid}): {err}"));
            }
        }
    }

    // 2. 尝试 %LOCALAPPDATA%\Microsoft\WindowsApps 下的执行别名。
    let mut alias_candidates = Vec::new();
    let mut seen_alias_keys = std::collections::HashSet::new();
    let mut push_alias_candidate = |path: PathBuf| {
        let key = normalize_win_path_key(&path.to_string_lossy());
        if seen_alias_keys.insert(key) {
            alias_candidates.push(path);
        }
    };

    if normalize_win_path_key(&app.executable_path.to_string_lossy())
        .contains("\\microsoft\\windowsapps\\")
    {
        push_alias_candidate(app.executable_path.clone());
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        for candidate in collect_windows_execution_alias_candidates(
            Path::new(&local_app_data),
            &app.executable_path,
            &app.msix_execution_aliases,
        ) {
            push_alias_candidate(candidate);
        }
    }

    for alias in alias_candidates {
        if !windows_path_exists_or_reparse(&alias) {
            continue;
        }
        match spawn_windows_command_raw(&alias, args) {
            Ok(()) => return Ok(()),
            Err(err) => attempts.push(format!("执行别名({}): {err}", alias.display())),
        }
        match spawn_via_shell_execute(&alias.to_string_lossy(), args, alias.parent()) {
            Ok(()) => return Ok(()),
            Err(err) => attempts.push(format!("ShellExecute别名({}): {err}", alias.display())),
        }
    }

    // 3. 兜底通过 shell:AppsFolder\<AUMID> 拉起。
    if let Some(aumid) = app.msix_aumid.as_deref() {
        let apps_folder_target = format!("shell:AppsFolder\\{aumid}");
        match spawn_via_shell_execute(&apps_folder_target, args, None) {
            Ok(()) => return Ok(()),
            Err(err) => attempts.push(format!("ShellExecute(AppsFolder): {err}")),
        }

        match Command::new("explorer.exe")
            .arg(&apps_folder_target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(_) => {
                if !args.is_empty() {
                    log::warn!(
                        "已通过 explorer.exe shell:AppsFolder 兜底启动 Codex，启动参数未能透传: {}",
                        join_windows_args(args)
                    );
                }
                return Ok(());
            }
            Err(err) => attempts.push(format!("explorer(AppsFolder): {err}")),
        }
    }

    // 4. 仅当路径不在受保护 Program Files\WindowsApps 下时，尝试直接启动原路径。
    let exe_key = normalize_win_path_key(&app.executable_path.to_string_lossy());
    if !exe_key.contains("\\program files\\windowsapps\\") {
        match spawn_via_shell_execute(
            &app.executable_path.to_string_lossy(),
            args,
            app.executable_path.parent(),
        ) {
            Ok(()) => return Ok(()),
            Err(err) => attempts.push(format!("ShellExecute({}): {err}", app.executable_path.display())),
        }
        match spawn_windows_command_raw(&app.executable_path, args) {
            Ok(()) => return Ok(()),
            Err(err) => attempts.push(format!("直接启动({}): {err}", app.executable_path.display())),
        }
    }

    let detail = if attempts.is_empty() {
        "未找到可用的 MSIX 激活入口或执行别名".to_string()
    } else {
        attempts.join("; ")
    };
    Err(AppError::Message(format!(
        "启动 Codex 失败（MSIX 激活均未成功）: {detail}"
    )))
}

#[cfg(target_os = "windows")]
fn spawn_codex_process_blocking(
    app: &DiscoveredCodexApp,
    cdp_port: Option<u16>,
    chinese_ui: bool,
) -> Result<(), AppError> {
    let args = build_windows_launch_args(cdp_port, chinese_ui);

    if app.is_msix {
        return spawn_windows_msix_codex_blocking(app, &args);
    }

    match spawn_windows_command_raw(&app.executable_path, &args) {
        Ok(()) => Ok(()),
        Err(spawn_err) => {
            match spawn_via_shell_execute(
                &app.executable_path.to_string_lossy(),
                &args,
                app.executable_path.parent(),
            ) {
                Ok(()) => Ok(()),
                Err(shell_err) => Err(AppError::Message(format!(
                    "启动 Codex 失败: {spawn_err}；ShellExecute 回退也失败: {shell_err}"
                ))),
            }
        }
    }
}

// ===== 非 macOS / Windows 平台兜底 =====

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn discover_official_codex() -> Option<DiscoveredCodexApp> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn find_running_codex_processes(
    _app: &DiscoveredCodexApp,
) -> Result<Vec<(u32, Option<u16>)>, AppError> {
    Ok(Vec::new())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn stop_codex_processes_blocking(_app: &DiscoveredCodexApp) -> Result<(), AppError> {
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn spawn_codex_process_blocking(
    _app: &DiscoveredCodexApp,
    _cdp_port: Option<u16>,
    _chinese_ui: bool,
) -> Result<(), AppError> {
    Err(AppError::localized(
        "codex_desktop.unsupported_os",
        "当前操作系统暂不支持托管官方 Codex 桌面端",
        "Managing the official Codex desktop app is only supported on macOS and Windows.",
    ))
}

fn wait_for_codex_startup_blocking(
    app: &DiscoveredCodexApp,
    timeout: Duration,
) -> Result<Vec<(u32, Option<u16>)>, AppError> {
    let deadline = Instant::now() + timeout;
    loop {
        let procs = find_running_codex_processes(app)?;
        if !procs.is_empty() || Instant::now() >= deadline {
            return Ok(procs);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_info_plist(bundle_dir: &Path, bundle_id: &str, executable: &str) {
        let contents = bundle_dir.join("Contents");
        let macos = contents.join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleIdentifier</key>
            <string>nested.should.be.ignored</string>
        </dict>
    </array>
    <key>CFBundleIdentifier</key>
    <string>{bundle_id}</string>
    <key>CFBundleExecutable</key>
    <string>{executable}</string>
</dict>
</plist>"#
        );
        std::fs::write(contents.join("Info.plist"), plist).unwrap();
        std::fs::write(macos.join(executable), b"#!/bin/sh\n").unwrap();
    }

    #[test]
    fn macos_info_plist_extracts_top_level_bundle_id_and_executable_ignoring_nested_dicts() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <!-- <key>CFBundleIdentifier</key><string>fake.comment</string> -->
    <key>Nested</key>
    <dict>
        <key>CFBundleIdentifier</key>
        <string>nested.wrong.id</string>
        <key>CFBundleExecutable</key>
        <string>WrongExec</string>
    </dict>
    <key>CFBundleIdentifier</key>
    <string>com.openai.codex</string>
    <key>CFBundleExecutable</key>
    <string>ChatGPT &amp; Codex</string>
</dict>
</plist>"#;

        assert_eq!(
            extract_plist_top_level_string(xml, "CFBundleIdentifier").as_deref(),
            Some("com.openai.codex")
        );
        assert_eq!(
            extract_plist_top_level_string(xml, "CFBundleExecutable").as_deref(),
            Some("ChatGPT & Codex")
        );
        assert_eq!(extract_plist_top_level_string(xml, "MissingKey"), None);
    }

    #[test]
    fn macos_discovery_picks_official_codex_and_ignores_third_party_forks() {
        let temp = tempfile::tempdir().unwrap();
        let sys_apps = temp.path().join("Applications");
        let user_apps = temp.path().join("UserApplications");
        std::fs::create_dir_all(&sys_apps).unwrap();
        std::fs::create_dir_all(&user_apps).unwrap();

        // 第三方 fork 必须忽略
        write_info_plist(
            &sys_apps.join("OiOi-Codex.app"),
            "com.oioibot.codex",
            "Codex",
        );
        // 有 plist 但缺少可执行文件也必须忽略
        let broken = sys_apps.join("BrokenCodex.app/Contents");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(
            broken.join("Info.plist"),
            "<plist><dict><key>CFBundleIdentifier</key><string>com.openai.codex</string><key>CFBundleExecutable</key><string>Missing</string></dict></plist>",
        )
        .unwrap();

        // 放入 ~/Applications 的官方 ChatGPT.app（com.openai.codex）
        write_info_plist(
            &user_apps.join("ChatGPT.app"),
            "com.openai.codex",
            "ChatGPT",
        );

        let found = discover_macos_codex_in_dirs(&[sys_apps.clone(), user_apps.clone()]).unwrap();
        assert_eq!(found.display_path, user_apps.join("ChatGPT.app"));
        assert_eq!(
            found.executable_path,
            user_apps.join("ChatGPT.app/Contents/MacOS/ChatGPT")
        );

        // 若系统 Applications 里存在 Codex.app（com.openai.codex），优先命中 Codex.app
        write_info_plist(&sys_apps.join("Codex.app"), "com.openai.codex", "Codex");
        let preferred = discover_macos_codex_in_dirs(&[sys_apps.clone(), user_apps]).unwrap();
        assert_eq!(preferred.display_path, sys_apps.join("Codex.app"));
    }

    #[test]
    fn macos_process_matching_excludes_chrome_plugin_helpers_and_forks() {
        let exe = Path::new("/Applications/ChatGPT.app/Contents/MacOS/ChatGPT");
        let ps_output = "\
 5580 /Users/arlen/.codex/plugins/cache/openai-bundled/chrome/latest/extension-host/macos/arm64/ChatGPT for Chrome chrome-extension://hehggadaopoacecdllhhajmbjkdcmajg/
 1201 /Applications/ChatGPT.app/Contents/Frameworks/ChatGPT Helper (Renderer).app/Contents/MacOS/ChatGPT Helper (Renderer) --type=renderer --enable-crashpad
 1202 /Applications/ChatGPT.app/Contents/MacOS/ChatGPT --type=gpu-process --no-sandbox
 1203 /Applications/OiOi-Codex.app/Contents/MacOS/Codex --remote-debugging-port=9222
 1204 /Applications/ChatGPT.app/Contents/MacOS/ChatGPT Helper --flag
 1205 zsh -c grep /Applications/ChatGPT.app/Contents/MacOS/ChatGPT
 1206 /Applications/ChatGPT.app/Contents/MacOS/ChatGPT --remote-debugging-port=9222 --remote-debugging-address=127.0.0.1 --lang=zh-CN
 1207 /Applications/ChatGPT.app/Contents/MacOS/ChatGPT
";

        let procs = parse_macos_codex_processes(ps_output, exe);
        assert_eq!(procs, vec![(1206, Some(9222)), (1207, None)]);
        assert_eq!(parse_macos_codex_pids(ps_output, exe), vec![1206, 1207]);
    }

    #[test]
    fn windows_process_matching_excludes_helpers_and_chrome_plugin() {
        let expected = Path::new(r"C:\Users\alice\AppData\Local\Programs\Codex\Codex.exe");
        let output = "\
100|C:\\Users\\alice\\.codex\\plugins\\cache\\chrome\\ChatGPT for Chrome.exe|ChatGPT for Chrome.exe
101|C:\\Users\\alice\\AppData\\Local\\Programs\\Codex\\Codex.exe|\"C:\\Users\\alice\\AppData\\Local\\Programs\\Codex\\Codex.exe\" --type=renderer --lang=zh-CN
102|C:\\Users\\alice\\AppData\\Local\\Programs\\OiOi\\Codex.exe|Codex.exe
103|C:\\Users\\alice\\AppData\\Local\\Programs\\Codex\\Codex.exe|\"C:\\Users\\alice\\AppData\\Local\\Programs\\Codex\\Codex.exe\" --remote-debugging-port=9333 --lang=zh-CN
";
        let procs = parse_windows_codex_processes(output, Some(expected));
        assert_eq!(procs, vec![(103, Some(9333))]);

        // MSIX WindowsApps 执行别名场景：expected 是 WindowsApps\Codex.exe，实际进程是 Program Files\WindowsApps\OpenAI.Codex_...\app\Codex.exe
        let msix_alias = Path::new(r"C:\Users\alice\AppData\Local\Microsoft\WindowsApps\Codex.exe");
        let msix_output = "\
201|C:\\Program Files\\WindowsApps\\OpenAI.Codex_1.2.3.0_x64__abc\\app\\Codex.exe|Codex.exe --type=utility
202|C:\\Program Files\\WindowsApps\\OpenAI.Codex_1.2.3.0_x64__abc\\app\\Codex.exe|Codex.exe --remote-debugging-port=9222
";
        let msix_procs = parse_windows_codex_processes(msix_output, Some(msix_alias));
        assert_eq!(msix_procs, vec![(202, Some(9222))]);
    }

    #[test]
    fn windows_uninstall_matching_and_display_icon_parsing() {
        assert!(is_official_windows_uninstall_entry("Codex", Some("OpenAI")));
        assert!(is_official_windows_uninstall_entry(
            "OpenAI Codex 1.4.2",
            None
        ));
        assert!(is_official_windows_uninstall_entry(
            "ChatGPT",
            Some("OpenAI, L.L.C.")
        ));
        assert!(!is_official_windows_uninstall_entry(
            "OiOi-Codex 1.0",
            Some("OiOi")
        ));
        assert!(!is_official_windows_uninstall_entry(
            "ChatGPT",
            Some("Random Fork")
        ));

        assert_eq!(
            parse_display_icon_exe(r#""C:\Program Files\Codex\Codex.exe",0"#),
            Some(PathBuf::from(r"C:\Program Files\Codex\Codex.exe"))
        );
        assert_eq!(
            parse_display_icon_exe(r"C:\Apps\Codex.exe,-1"),
            Some(PathBuf::from(r"C:\Apps\Codex.exe"))
        );

        let install_root = tempfile::tempdir().unwrap();
        let app_dir = install_root.path().join("app");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(install_root.path().join("Codex.exe"), b"").unwrap();
        assert_eq!(
            resolve_windows_app_from_install_dir(install_root.path()),
            Some(install_root.path().join("Codex.exe"))
        );
        std::fs::write(app_dir.join("ChatGPT.exe"), b"").unwrap();
        assert_eq!(
            resolve_windows_app_from_install_dir(install_root.path()),
            Some(app_dir.join("ChatGPT.exe"))
        );
        std::fs::write(app_dir.join("Codex.exe"), b"").unwrap();
        assert_eq!(
            resolve_windows_app_from_install_dir(install_root.path()),
            Some(app_dir.join("Codex.exe"))
        );
    }

    #[test]
    fn launch_args_builders_include_cdp_and_locale_flags_only_when_enabled() {
        let bundle = Path::new("/Applications/ChatGPT.app");
        assert_eq!(
            build_macos_open_args(bundle, None, false),
            vec!["-n", "-a", "/Applications/ChatGPT.app"]
        );
        assert_eq!(
            build_macos_open_args(bundle, Some(9222), true),
            vec![
                "-n",
                "-a",
                "/Applications/ChatGPT.app",
                "--env",
                "LANG=zh_CN.UTF-8",
                "--env",
                "LC_ALL=zh_CN.UTF-8",
                "--args",
                "--remote-debugging-port=9222",
                "--remote-debugging-address=127.0.0.1",
                "--lang=zh-CN",
                "-AppleLanguages",
                "(zh-Hans-CN)",
            ]
        );

        assert!(build_windows_launch_args(None, false).is_empty());
        assert_eq!(
            build_windows_launch_args(Some(9225), true),
            vec![
                "--remote-debugging-port=9225",
                "--remote-debugging-address=127.0.0.1",
                "--lang=zh-CN",
            ]
        );
    }

    #[test]
    fn pick_cdp_port_returns_valid_ephemeral_fallback_when_9222_busy() {
        let occupied = std::net::TcpListener::bind(("127.0.0.1", PREFERRED_CDP_PORT)).ok();
        let port = pick_cdp_port().unwrap();
        assert_ne!(port, 0);
        if occupied.is_some() {
            assert_ne!(port, PREFERRED_CDP_PORT);
        }
        drop(occupied);
    }

    #[test]
    fn windows_msix_discovery_and_manifest_parsing() {
        let output = "\n  \n|OpenAI.Codex_missingloc|App|app\\Codex.exe|\nC:\\Program Files\\WindowsApps\\OpenAI.Codex_1.0.0_x64__2p2nqsd0c76g0|OpenAI.Codex_2p2nqsd0c76g0||app\\Codex.exe|Codex.exe, dir\\codex.exe, ChatGPT.exe\n";
        let pkgs = parse_windows_msix_discovery_output(output);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(
            pkgs[0].install_location,
            PathBuf::from(r"C:\Program Files\WindowsApps\OpenAI.Codex_1.0.0_x64__2p2nqsd0c76g0")
        );
        assert_eq!(pkgs[0].package_family_name, "OpenAI.Codex_2p2nqsd0c76g0");
        assert_eq!(pkgs[0].app_id, None);
        assert_eq!(
            pkgs[0].manifest_executable.as_deref(),
            Some(r"app\Codex.exe")
        );
        assert_eq!(
            pkgs[0].execution_aliases,
            vec!["Codex.exe".to_string(), "ChatGPT.exe".to_string()]
        );
        assert_eq!(
            pkgs[0].aumid().as_deref(),
            Some("OpenAI.Codex_2p2nqsd0c76g0!App")
        );

        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap5="http://schemas.microsoft.com/appx/manifest/uap/windows10/5">
  <!-- <Applications><Application Id="CommentedOut" Executable="bad.exe"/></Applications> -->
  <Applications>
    <Application Id='CodexMain' Executable="app\Codex.exe" EntryPoint="Windows.FullTrustApplication">
      <Extensions>
        <uap5:Extension Category="windows.appExecutionAlias">
          <uap5:AppExecutionAlias>
            <uap5:ExecutionAlias Alias="sub\CodexAlias.exe" />
            <ExecutionAlias Alias="codexalias.exe"/>
          </uap5:AppExecutionAlias>
        </uap5:Extension>
        <desktop:ExecutionAlias Alias='ChatGPT &amp; Codex.exe' />
      </Extensions>
    </Application>
    <Application Id="SecondaryApp" Executable="app\Other.exe" />
  </Applications>
</Package>"#;

        let (app_id, manifest_exe, aliases) = parse_appx_manifest_metadata(xml);
        assert_eq!(app_id.as_deref(), Some("CodexMain"));
        assert_eq!(manifest_exe.as_deref(), Some(r"app\Codex.exe"));
        assert_eq!(
            aliases,
            vec![
                "CodexAlias.exe".to_string(),
                "ChatGPT & Codex.exe".to_string()
            ]
        );
    }

    #[test]
    fn windows_execution_alias_candidates_and_arg_joining() {
        let local_app_data = Path::new("/Users/test/AppData/Local");
        let exe_in_windows_apps = Path::new(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_1.0.0_x64__2p2nqsd0c76g0\app\Codex.exe",
        );
        let candidates = collect_windows_execution_alias_candidates(
            local_app_data,
            exe_in_windows_apps,
            &[
                r"..\..\evil\CustomCodex.exe".to_string(),
                "customcodex.exe".to_string(),
            ],
        );
        let win_apps_dir = local_app_data.join("Microsoft").join("WindowsApps");
        assert_eq!(
            candidates,
            vec![
                win_apps_dir.join("CustomCodex.exe"),
                win_apps_dir.join("Codex.exe"),
                win_apps_dir.join("ChatGPT.exe"),
            ]
        );

        // 若传入的 exe_path 本身就是执行别名路径，应从候选中排除避免重复尝试
        let self_alias = win_apps_dir.join("Codex.exe");
        let filtered = collect_windows_execution_alias_candidates(
            local_app_data,
            &self_alias,
            &["Codex.exe".to_string(), "ChatGPT.exe".to_string()],
        );
        assert_eq!(filtered, vec![win_apps_dir.join("ChatGPT.exe")]);

        assert_eq!(join_windows_args(&[]), "");
        assert_eq!(
            join_windows_args(&[
                "--remote-debugging-port=9222".to_string(),
                "--remote-debugging-address=127.0.0.1".to_string(),
                "--lang=zh-CN".to_string(),
            ]),
            "--remote-debugging-port=9222 --remote-debugging-address=127.0.0.1 --lang=zh-CN"
        );
        assert_eq!(
            join_windows_args(&[
                "plain".to_string(),
                "".to_string(),
                "with space".to_string(),
                r#"say "hi"\"#.to_string(),
            ]),
            r#"plain "" "with space" "say \"hi\"\\""#
        );
    }
}
