//! 原生 stdio 图片生成 / 编辑 MCP 服务器（`jimu-now --mcp-image`）。
//!
//! 设计为在 `main()` 最早期直接运行：不初始化 Tauri、GUI 或托盘，
//! 也不将任何日志写入 `stdout`（`stdout` 仅承载 JSON-RPC 帧；诊断日志仅输出到 `stderr`）。

pub mod api;
pub mod config;
pub mod preview;
pub mod protocol;

#[cfg(test)]
mod tests;

/// 启动原生 stdio MCP 服务器进程入口。
pub fn run_stdio_server() -> i32 {
    // 独立子进程路径不经过 `lib::run()` 的 Tauri setup，需要自行安装 rustls 加密后端。
    let _ = rustls::crypto::ring::default_provider().install_default();

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("[jimu-image] Failed to initialize tokio runtime: {err}");
            return 1;
        }
    };

    match runtime.block_on(protocol::serve_stdio()) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("[jimu-image] Server exited with error: {err}");
            1
        }
    }
}
