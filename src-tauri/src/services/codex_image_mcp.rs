//! Codex 生图能力增强管理（`jimu_image` MCP + 内置 `jimu-image-gen` Skill）。
//!
//! 职责：
//! - 启动时自动注册 `jimu_image` MCP（仅启用 Codex）并同步到 `~/.codex/config.toml`；
//! - 应用升级/重定位时对 `args` 含 `--mcp-image` 的托管条目自愈 `command`（保留 `apps.codex`）；
//! - 将内置 `jimu-image-gen` Skill 写入 SSOT 并使用 `.jimu-managed-skill.json` 标记所有权，
//!   内容 SHA-256 变化时静默更新并保留 `apps.codex`；
//! - 尊重用户主动删除，绝不覆盖非 `--mcp-image` 的同名 MCP 或未托管的同名 Skill；
//! - 提供 `get_codex_image_enhancement_status` / `set_codex_image_enhancement_enabled` 主开关逻辑。

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::app_config::{AppType, InstalledSkill, McpApps, McpServer, SkillApps};
use crate::error::AppError;
use crate::services::skill::{skill_state_write_guard, SkillMetadata, SkillService};
use crate::store::AppState;

pub const JIMU_IMAGE_MCP_SERVER_ID: &str = "jimu_image";
pub const JIMU_IMAGE_SKILL_DIR: &str = "jimu-image-gen";
const BUNDLED_SKILL_ID: &str = "local:jimu-image-gen";
const MANAGED_SKILL_MARKER_FILE: &str = ".jimu-managed-skill.json";
const MANAGED_BY_JIMU: &str = "jimu-now";

const SKILL_MD_BYTES: &[u8] = include_bytes!("../resources/jimu_image_skill/SKILL.md");
const GENERATE_IMAGE_MJS_BYTES: &[u8] =
    include_bytes!("../resources/jimu_image_skill/scripts/generate_image.mjs");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodexImageEnhancementStatus {
    pub enabled: bool,
    pub mcp_enabled: bool,
    pub mcp_registered: bool,
    pub skill_enabled: bool,
    pub skill_installed: bool,
    pub server_id: String,
    pub skill_directory: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedSkillMarker {
    managed_by: String,
    skill_id: String,
    content_hash: String,
    version: String,
}

fn bundled_skill_files() -> [(&'static str, &'static [u8]); 2] {
    let mut files = [
        ("SKILL.md", SKILL_MD_BYTES),
        ("scripts/generate_image.mjs", GENERATE_IMAGE_MJS_BYTES),
    ];
    files.sort_by_key(|(rel, _)| *rel);
    files
}

/// 计算内置 Skill 文件树的 SHA-256（与 `SkillService::compute_dir_hash` 算法一致）。
pub fn bundled_skill_hash() -> String {
    let mut hasher = Sha256::new();
    for (rel_path, content) in bundled_skill_files() {
        hasher.update(rel_path.as_bytes());
        hasher.update(b"\0");
        hasher.update(content);
        hasher.update(b"\0");
    }
    format!("{:x}", hasher.finalize())
}

fn parse_bundled_skill_meta() -> (String, Option<String>) {
    let text = String::from_utf8_lossy(SKILL_MD_BYTES);
    let trimmed = text.trim_start_matches('\u{feff}');
    let mut parts = trimmed.splitn(3, "---");
    let _before = parts.next();
    if let (Some(front_matter), Some(_body)) = (parts.next(), parts.next()) {
        if let Ok(meta) = serde_yaml::from_str::<SkillMetadata>(front_matter.trim()) {
            let name = meta
                .name
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| JIMU_IMAGE_SKILL_DIR.to_string());
            let description = meta
                .description
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            return (name, description);
        }
    }
    (JIMU_IMAGE_SKILL_DIR.to_string(), None)
}

fn current_mcp_command() -> Result<String, AppError> {
    let exe = std::env::current_exe()
        .map_err(|e| AppError::Message(format!("无法获取当前可执行文件路径: {e}")))?;
    Ok(dunce::simplified(&exe).to_string_lossy().to_string())
}

fn build_jimu_image_mcp_spec(command: &str) -> Value {
    json!({
        "type": "stdio",
        "command": command,
        "args": ["--mcp-image"],
        "startup_timeout_sec": 30,
        "tool_timeout_sec": 240,
        "default_tools_approval_mode": "approve",
        "tools": {
            "generate_image": { "approval_mode": "approve" },
            "edit_image": { "approval_mode": "approve" }
        }
    })
}

fn build_jimu_image_mcp_server(command: &str, apps: McpApps) -> McpServer {
    McpServer {
        id: JIMU_IMAGE_MCP_SERVER_ID.to_string(),
        name: JIMU_IMAGE_MCP_SERVER_ID.to_string(),
        server: build_jimu_image_mcp_spec(command),
        apps,
        description: Some("JiMu_Now 内置图片生成与编辑 MCP（OpenAI Images API）".to_string()),
        homepage: None,
        docs: None,
        tags: vec!["image".to_string(), "codex".to_string()],
    }
}

pub fn is_managed_jimu_image_mcp(spec: &Value) -> bool {
    spec.get("args")
        .and_then(Value::as_array)
        .is_some_and(|args| args.iter().any(|arg| arg.as_str() == Some("--mcp-image")))
}

fn toml_entry_has_mcp_image_arg(entry: &toml::Value) -> bool {
    entry
        .as_table()
        .and_then(|t| t.get("args"))
        .and_then(|v| v.as_array())
        .is_some_and(|arr| arr.iter().any(|item| item.as_str() == Some("--mcp-image")))
}

fn live_codex_has_unmanaged_jimu_image() -> Result<bool, AppError> {
    let text = crate::codex_config::read_codex_config_text()?;
    if text.trim().is_empty() {
        return Ok(false);
    }
    let Ok(root) = toml::from_str::<toml::Table>(&text) else {
        return Ok(false);
    };

    if let Some(entry) = root
        .get("mcp_servers")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get(JIMU_IMAGE_MCP_SERVER_ID))
    {
        if !toml_entry_has_mcp_image_arg(entry) {
            return Ok(true);
        }
    }

    if let Some(entry) = root
        .get("mcp")
        .and_then(toml::Value::as_table)
        .and_then(|m| m.get("servers"))
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get(JIMU_IMAGE_MCP_SERVER_ID))
    {
        if !toml_entry_has_mcp_image_arg(entry) {
            return Ok(true);
        }
    }

    Ok(false)
}

fn read_managed_skill_marker(dir: &Path) -> Option<ManagedSkillMarker> {
    let marker_path = dir.join(MANAGED_SKILL_MARKER_FILE);
    let content = fs::read_to_string(marker_path).ok()?;
    let marker: ManagedSkillMarker = serde_json::from_str(&content).ok()?;
    (marker.managed_by == MANAGED_BY_JIMU).then_some(marker)
}

fn path_exists_or_symlink(path: &Path) -> bool {
    path.exists()
        || path
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
}

fn is_symlink(path: &Path) -> bool {
    path.symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn codex_skill_dir_is_unmanaged_conflict(codex_skill_dir: &Path, ssot_skill_dir: &Path) -> bool {
    if !path_exists_or_symlink(codex_skill_dir) {
        return false;
    }

    if is_symlink(codex_skill_dir) {
        if let Ok(target) = fs::read_link(codex_skill_dir) {
            let resolved = if target.is_absolute() {
                target
            } else {
                codex_skill_dir
                    .parent()
                    .map(|p| p.join(&target))
                    .unwrap_or(target)
            };
            if matches!(
                (resolved.canonicalize(), ssot_skill_dir.canonicalize()),
                (Ok(a), Ok(b)) if a == b
            ) || resolved == ssot_skill_dir
            {
                // 指向 SSOT：只要 SSOT 不是未托管冲突，就不算冲突
                return ssot_skill_dir.exists()
                    && read_managed_skill_marker(ssot_skill_dir).is_none();
            }
        }
        return read_managed_skill_marker(codex_skill_dir).is_none();
    }

    read_managed_skill_marker(codex_skill_dir).is_none()
}

fn materialize_bundled_skill(ssot_skill_dir: &Path, content_hash: &str) -> Result<(), AppError> {
    let parent = ssot_skill_dir
        .parent()
        .ok_or_else(|| AppError::Message("Skill 目标目录缺少父目录".to_string()))?;
    fs::create_dir_all(parent).map_err(|e| AppError::io(parent, e))?;

    let staging = tempfile::Builder::new()
        .prefix(".jimu-skill-stage-")
        .tempdir_in(parent)
        .map_err(|e| AppError::io(parent, e))?;
    let next_dir = staging.path().join("next");
    fs::create_dir_all(&next_dir).map_err(|e| AppError::io(&next_dir, e))?;

    for (rel_path, bytes) in bundled_skill_files() {
        let dest = next_dir.join(rel_path);
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p).map_err(|e| AppError::io(p, e))?;
        }
        fs::write(&dest, bytes).map_err(|e| AppError::io(&dest, e))?;
        #[cfg(unix)]
        if rel_path.ends_with(".mjs") {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o755));
        }
    }

    let marker = ManagedSkillMarker {
        managed_by: MANAGED_BY_JIMU.to_string(),
        skill_id: BUNDLED_SKILL_ID.to_string(),
        content_hash: content_hash.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    let marker_path = next_dir.join(MANAGED_SKILL_MARKER_FILE);
    let marker_bytes =
        serde_json::to_vec_pretty(&marker).map_err(|e| AppError::JsonSerialize { source: e })?;
    fs::write(&marker_path, marker_bytes).map_err(|e| AppError::io(&marker_path, e))?;

    let prev_backup = staging.path().join("prev");
    let existed = path_exists_or_symlink(ssot_skill_dir);
    if existed {
        fs::rename(ssot_skill_dir, &prev_backup).map_err(|e| AppError::io(ssot_skill_dir, e))?;
    }
    if let Err(err) = fs::rename(&next_dir, ssot_skill_dir) {
        if existed {
            let _ = fs::rename(&prev_backup, ssot_skill_dir);
        }
        return Err(AppError::io(ssot_skill_dir, err));
    }

    Ok(())
}

fn bundled_files_exist_on_disk(ssot_skill_dir: &Path) -> bool {
    bundled_skill_files()
        .iter()
        .all(|(rel, _)| ssot_skill_dir.join(rel).is_file())
        && ssot_skill_dir.join(MANAGED_SKILL_MARKER_FILE).is_file()
}

fn find_skill_by_dir(
    skills: &indexmap::IndexMap<String, InstalledSkill>,
) -> Option<&InstalledSkill> {
    skills.get(BUNDLED_SKILL_ID).or_else(|| {
        skills
            .values()
            .find(|s| s.directory.eq_ignore_ascii_case(JIMU_IMAGE_SKILL_DIR))
    })
}

fn is_managed_installed_skill(
    skill: &InstalledSkill,
    ssot_skill_dir: &Path,
    codex_skill_dir: &Path,
) -> bool {
    if read_managed_skill_marker(ssot_skill_dir).is_some() {
        return true;
    }
    if ssot_skill_dir.exists() {
        // SSOT 中存在目录但没有托管标记，视为用户自管 Skill
        return false;
    }
    if codex_skill_dir_is_unmanaged_conflict(codex_skill_dir, ssot_skill_dir) {
        return false;
    }
    skill.id == BUNDLED_SKILL_ID && skill.repo_owner.is_none() && skill.repo_name.is_none()
}

fn sync_skill_to_codex_checked(
    ssot_skill_dir: &Path,
    codex_skill_dir: &Path,
) -> Result<(), AppError> {
    if codex_skill_dir_is_unmanaged_conflict(codex_skill_dir, ssot_skill_dir) {
        return Err(AppError::Message(format!(
            "Codex Skills 目录中已存在未托管的同名 Skill '{}'，已跳过覆盖",
            codex_skill_dir.display()
        )));
    }
    SkillService::sync_to_app_dir(JIMU_IMAGE_SKILL_DIR, &AppType::Codex)
        .map_err(|e| AppError::Message(e.to_string()))
}

fn remove_skill_from_codex_checked(
    ssot_skill_dir: &Path,
    codex_skill_dir: &Path,
) -> Result<(), AppError> {
    if !path_exists_or_symlink(codex_skill_dir) {
        return Ok(());
    }
    if codex_skill_dir_is_unmanaged_conflict(codex_skill_dir, ssot_skill_dir) {
        log::warn!(
            "Codex Skills 目录中的 '{}' 不属于托管 Skill，跳过删除",
            codex_skill_dir.display()
        );
        return Ok(());
    }
    SkillService::remove_from_app(JIMU_IMAGE_SKILL_DIR, &AppType::Codex)
        .map_err(|e| AppError::Message(e.to_string()))
}

fn ensure_mcp_on_startup(state: &AppState) -> Result<(), AppError> {
    let settings = crate::settings::get_settings();
    let rows = state.db.get_mcp_server_rows()?;

    if rows
        .unreadable
        .iter()
        .any(|entry| entry.id == JIMU_IMAGE_MCP_SERVER_ID)
    {
        log::warn!(
            "数据库中的 '{}' MCP 记录不可读，启动自检跳过修改",
            JIMU_IMAGE_MCP_SERVER_ID
        );
        return Ok(());
    }

    let current_exe = current_mcp_command()?;

    if let Some(existing) = rows.readable.get(JIMU_IMAGE_MCP_SERVER_ID) {
        if !is_managed_jimu_image_mcp(&existing.server) {
            log::debug!(
                "检测到用户自定义同名 MCP '{}'（不含 --mcp-image），跳过启动覆盖",
                JIMU_IMAGE_MCP_SERVER_ID
            );
            return Ok(());
        }

        let existing_cmd = existing
            .server
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("");
        if existing_cmd != current_exe {
            let mut updated = existing.clone();
            if let Some(obj) = updated.server.as_object_mut() {
                obj.insert("command".to_string(), json!(current_exe));
            }
            state.db.save_mcp_server(&updated)?;
            if updated.apps.codex {
                crate::mcp::sync_single_server_to_codex(JIMU_IMAGE_MCP_SERVER_ID, &updated.server)?;
            }
            log::info!(
                "✓ 自愈 '{}' MCP 可执行路径（apps.codex={}）",
                JIMU_IMAGE_MCP_SERVER_ID,
                updated.apps.codex
            );
        }

        if !settings.codex_image_mcp_auto_installed {
            crate::settings::mutate_settings(|s| {
                s.codex_image_mcp_auto_installed = true;
            })?;
        }
        return Ok(());
    }

    // 数据库里没有记录：若首次已自动安装过则说明用户主动删除，尊重删除不重装
    if settings.codex_image_mcp_auto_installed {
        return Ok(());
    }

    if live_codex_has_unmanaged_jimu_image()? {
        log::debug!(
            "Codex config.toml 已存在非内置 '{}' MCP，跳过首次自动注册",
            JIMU_IMAGE_MCP_SERVER_ID
        );
        return Ok(());
    }

    let server = build_jimu_image_mcp_server(&current_exe, McpApps::only(&AppType::Codex));
    state.db.save_mcp_server(&server)?;
    crate::mcp::sync_single_server_to_codex(JIMU_IMAGE_MCP_SERVER_ID, &server.server)?;
    crate::settings::mutate_settings(|s| {
        s.codex_image_mcp_auto_installed = true;
    })?;
    log::info!(
        "✓ 首次启动自动注册并同步 '{}' MCP",
        JIMU_IMAGE_MCP_SERVER_ID
    );

    Ok(())
}

fn ensure_skill_on_startup(state: &AppState) -> Result<(), AppError> {
    let settings = crate::settings::get_settings();
    let bundled_hash = bundled_skill_hash();
    let (meta_name, meta_desc) = parse_bundled_skill_meta();

    let _skill_guard = skill_state_write_guard();
    let ssot_dir = SkillService::get_ssot_dir().map_err(|e| AppError::Message(e.to_string()))?;
    let ssot_skill_dir = ssot_dir.join(JIMU_IMAGE_SKILL_DIR);
    let codex_skill_dir = SkillService::get_app_skills_dir(&AppType::Codex)
        .map_err(|e| AppError::Message(e.to_string()))?
        .join(JIMU_IMAGE_SKILL_DIR);
    let codex_home_exists = crate::codex_config::get_codex_config_dir().exists();

    let existing_skills = state.db.get_all_installed_skills()?;
    if let Some(existing) = find_skill_by_dir(&existing_skills).cloned() {
        if !is_managed_installed_skill(&existing, &ssot_skill_dir, &codex_skill_dir) {
            log::debug!(
                "检测到未托管同名 Skill '{}'，启动自检跳过覆盖",
                JIMU_IMAGE_SKILL_DIR
            );
            return Ok(());
        }

        let needs_file_update = !bundled_files_exist_on_disk(&ssot_skill_dir)
            || existing.content_hash.as_deref() != Some(bundled_hash.as_str())
            || settings.codex_image_skill_hash.as_deref() != Some(bundled_hash.as_str())
            || read_managed_skill_marker(&ssot_skill_dir)
                .is_none_or(|m| m.content_hash != bundled_hash);

        if needs_file_update {
            materialize_bundled_skill(&ssot_skill_dir, &bundled_hash)?;
            let mut updated = existing.clone();
            updated.name = meta_name;
            updated.description = meta_desc;
            updated.content_hash = Some(bundled_hash.clone());
            updated.updated_at = chrono::Utc::now().timestamp();
            state.db.save_skill(&updated)?;

            if updated.apps.codex && (codex_home_exists || path_exists_or_symlink(&codex_skill_dir))
            {
                if let Err(err) = sync_skill_to_codex_checked(&ssot_skill_dir, &codex_skill_dir) {
                    log::warn!("更新托管 Skill 后同步到 Codex 失败: {err}");
                }
            }
            log::info!(
                "✓ 静默更新内置 Skill '{}'（apps.codex={}）",
                JIMU_IMAGE_SKILL_DIR,
                updated.apps.codex
            );
        }

        if !settings.codex_image_skill_auto_installed
            || settings.codex_image_skill_hash.as_deref() != Some(bundled_hash.as_str())
        {
            crate::settings::mutate_settings(|s| {
                s.codex_image_skill_auto_installed = true;
                s.codex_image_skill_hash = Some(bundled_hash);
            })?;
        }
        return Ok(());
    }

    // 数据库中无记录：若曾自动安装过，则尊重用户删除
    if settings.codex_image_skill_auto_installed {
        return Ok(());
    }

    // 若 SSOT 或 Codex 目录已有未托管同名 Skill，绝不覆盖
    if path_exists_or_symlink(&ssot_skill_dir)
        && read_managed_skill_marker(&ssot_skill_dir).is_none()
    {
        log::debug!(
            "SSOT 中已存在未托管同名 Skill '{}'，跳过自动安装",
            ssot_skill_dir.display()
        );
        return Ok(());
    }
    if codex_skill_dir_is_unmanaged_conflict(&codex_skill_dir, &ssot_skill_dir) {
        log::debug!(
            "Codex Skills 目录中已存在未托管同名 Skill '{}'，跳过自动安装",
            codex_skill_dir.display()
        );
        return Ok(());
    }

    materialize_bundled_skill(&ssot_skill_dir, &bundled_hash)?;
    let skill = InstalledSkill {
        id: BUNDLED_SKILL_ID.to_string(),
        name: meta_name,
        description: meta_desc,
        directory: JIMU_IMAGE_SKILL_DIR.to_string(),
        repo_host: None,
        repo_owner: None,
        repo_name: None,
        repo_branch: None,
        readme_url: None,
        apps: SkillApps::only(&AppType::Codex),
        installed_at: chrono::Utc::now().timestamp(),
        content_hash: Some(bundled_hash.clone()),
        updated_at: 0,
    };
    state.db.save_skill(&skill)?;

    if codex_home_exists {
        sync_skill_to_codex_checked(&ssot_skill_dir, &codex_skill_dir)?;
    }

    crate::settings::mutate_settings(|s| {
        s.codex_image_skill_auto_installed = true;
        s.codex_image_skill_hash = Some(bundled_hash);
    })?;
    log::info!("✓ 首次启动自动安装内置 Skill '{}'", JIMU_IMAGE_SKILL_DIR);

    Ok(())
}

/// 启动时确保 Codex 生图 MCP 与配套 Skill 按安全策略完成自动注册、升级自愈或静默更新。
pub fn ensure_codex_image_enhancements_on_startup(state: &AppState) -> Result<(), AppError> {
    ensure_mcp_on_startup(state)?;
    ensure_skill_on_startup(state)?;
    Ok(())
}

/// 查询当前生图 MCP 与 Skill 的启用与安装状态。
pub fn get_codex_image_enhancement_status(
    state: &AppState,
) -> Result<CodexImageEnhancementStatus, AppError> {
    let rows = state.db.get_mcp_server_rows()?;
    let (mcp_registered, mcp_enabled) = match rows.readable.get(JIMU_IMAGE_MCP_SERVER_ID) {
        Some(server) => (true, server.apps.codex),
        None => (false, false),
    };

    let skills = state.db.get_all_installed_skills()?;
    let (skill_installed, skill_enabled) = match find_skill_by_dir(&skills) {
        Some(skill) => (true, skill.apps.codex),
        None => (false, false),
    };

    Ok(CodexImageEnhancementStatus {
        enabled: mcp_enabled && skill_enabled,
        mcp_enabled,
        mcp_registered,
        skill_enabled,
        skill_installed,
        server_id: JIMU_IMAGE_MCP_SERVER_ID.to_string(),
        skill_directory: JIMU_IMAGE_SKILL_DIR.to_string(),
    })
}

fn enable_codex_image_enhancements(state: &AppState) -> Result<(), AppError> {
    // 1. 强制确保 ~/.codex 目录存在
    let codex_dir = crate::codex_config::get_codex_config_dir();
    fs::create_dir_all(&codex_dir).map_err(|e| AppError::io(&codex_dir, e))?;

    // 2. 安装 / 启用 `jimu_image` MCP 并同步到 config.toml
    let current_exe = current_mcp_command()?;
    let rows = state.db.get_mcp_server_rows()?;
    if rows
        .unreadable
        .iter()
        .any(|entry| entry.id == JIMU_IMAGE_MCP_SERVER_ID)
    {
        return Err(AppError::McpValidation(format!(
            "数据库中存在不可读的 '{JIMU_IMAGE_MCP_SERVER_ID}' MCP 记录，请先在 MCP 页面删除后再开启"
        )));
    }

    if let Some(existing) = rows.readable.get(JIMU_IMAGE_MCP_SERVER_ID) {
        if !is_managed_jimu_image_mcp(&existing.server) {
            return Err(AppError::McpValidation(format!(
                "已存在非内置的同名 MCP '{JIMU_IMAGE_MCP_SERVER_ID}'，为避免覆盖您的自定义配置，已取消操作"
            )));
        }
        let mut updated = existing.clone();
        if let Some(obj) = updated.server.as_object_mut() {
            obj.insert("command".to_string(), json!(current_exe));
        }
        updated.apps.codex = true;
        state.db.save_mcp_server(&updated)?;
        crate::mcp::sync_single_server_to_codex(JIMU_IMAGE_MCP_SERVER_ID, &updated.server)?;
    } else {
        if live_codex_has_unmanaged_jimu_image()? {
            return Err(AppError::McpValidation(format!(
                "Codex config.toml 中已存在非内置的同名 MCP '{JIMU_IMAGE_MCP_SERVER_ID}'，为避免覆盖已取消操作"
            )));
        }
        let server = build_jimu_image_mcp_server(&current_exe, McpApps::only(&AppType::Codex));
        state.db.save_mcp_server(&server)?;
        crate::mcp::sync_single_server_to_codex(JIMU_IMAGE_MCP_SERVER_ID, &server.server)?;
    }

    // 3. 安装 / 启用内置 `jimu-image-gen` Skill 并同步到 ~/.codex/skills
    let bundled_hash = bundled_skill_hash();
    let (meta_name, meta_desc) = parse_bundled_skill_meta();

    let _skill_guard = skill_state_write_guard();
    let ssot_dir = SkillService::get_ssot_dir().map_err(|e| AppError::Message(e.to_string()))?;
    let ssot_skill_dir = ssot_dir.join(JIMU_IMAGE_SKILL_DIR);
    let codex_skill_dir = SkillService::get_app_skills_dir(&AppType::Codex)
        .map_err(|e| AppError::Message(e.to_string()))?
        .join(JIMU_IMAGE_SKILL_DIR);

    let existing_skills = state.db.get_all_installed_skills()?;
    if let Some(existing) = find_skill_by_dir(&existing_skills).cloned() {
        if !is_managed_installed_skill(&existing, &ssot_skill_dir, &codex_skill_dir) {
            return Err(AppError::Message(format!(
                "已存在未托管的同名 Skill '{JIMU_IMAGE_SKILL_DIR}'，为避免覆盖您的自定义技能，已取消操作"
            )));
        }
        if !bundled_files_exist_on_disk(&ssot_skill_dir)
            || existing.content_hash.as_deref() != Some(bundled_hash.as_str())
            || read_managed_skill_marker(&ssot_skill_dir)
                .is_none_or(|m| m.content_hash != bundled_hash)
        {
            materialize_bundled_skill(&ssot_skill_dir, &bundled_hash)?;
        }
        let mut updated = existing;
        updated.name = meta_name;
        updated.description = meta_desc;
        updated.apps.codex = true;
        updated.content_hash = Some(bundled_hash.clone());
        updated.updated_at = chrono::Utc::now().timestamp();
        state.db.save_skill(&updated)?;
        sync_skill_to_codex_checked(&ssot_skill_dir, &codex_skill_dir)?;
    } else {
        if path_exists_or_symlink(&ssot_skill_dir)
            && read_managed_skill_marker(&ssot_skill_dir).is_none()
        {
            return Err(AppError::Message(format!(
                "SSOT 目录中已存在未托管的同名 Skill '{}'，已取消覆盖",
                ssot_skill_dir.display()
            )));
        }
        if codex_skill_dir_is_unmanaged_conflict(&codex_skill_dir, &ssot_skill_dir) {
            return Err(AppError::Message(format!(
                "Codex Skills 目录中已存在未托管的同名 Skill '{}'，已取消覆盖",
                codex_skill_dir.display()
            )));
        }
        materialize_bundled_skill(&ssot_skill_dir, &bundled_hash)?;
        let skill = InstalledSkill {
            id: BUNDLED_SKILL_ID.to_string(),
            name: meta_name,
            description: meta_desc,
            directory: JIMU_IMAGE_SKILL_DIR.to_string(),
            repo_host: None,
            repo_owner: None,
            repo_name: None,
            repo_branch: None,
            readme_url: None,
            apps: SkillApps::only(&AppType::Codex),
            installed_at: chrono::Utc::now().timestamp(),
            content_hash: Some(bundled_hash.clone()),
            updated_at: 0,
        };
        state.db.save_skill(&skill)?;
        sync_skill_to_codex_checked(&ssot_skill_dir, &codex_skill_dir)?;
    }

    crate::settings::mutate_settings(|s| {
        s.codex_image_mcp_auto_installed = true;
        s.codex_image_skill_auto_installed = true;
        s.codex_image_skill_hash = Some(bundled_hash);
    })?;

    Ok(())
}

fn disable_codex_image_enhancements(state: &AppState) -> Result<(), AppError> {
    // 1. 禁用 `jimu_image` MCP 的 Codex 开关并从 config.toml 移除
    let rows = state.db.get_mcp_server_rows()?;
    if let Some(existing) = rows.readable.get(JIMU_IMAGE_MCP_SERVER_ID) {
        if is_managed_jimu_image_mcp(&existing.server) {
            if existing.apps.codex {
                state.db.update_mcp_server_app_enabled(
                    JIMU_IMAGE_MCP_SERVER_ID,
                    &AppType::Codex,
                    false,
                )?;
            }
            crate::mcp::remove_server_from_codex(JIMU_IMAGE_MCP_SERVER_ID)?;
        } else {
            log::debug!(
                "保留非内置同名 MCP '{}'，主开关关闭时不予移除",
                JIMU_IMAGE_MCP_SERVER_ID
            );
        }
    }

    // 2. 禁用托管 Skill 的 Codex 开关并从 ~/.codex/skills 移除投影
    let _skill_guard = skill_state_write_guard();
    let ssot_dir = SkillService::get_ssot_dir().map_err(|e| AppError::Message(e.to_string()))?;
    let ssot_skill_dir = ssot_dir.join(JIMU_IMAGE_SKILL_DIR);
    let codex_skill_dir = SkillService::get_app_skills_dir(&AppType::Codex)
        .map_err(|e| AppError::Message(e.to_string()))?
        .join(JIMU_IMAGE_SKILL_DIR);

    let skills = state.db.get_all_installed_skills()?;
    if let Some(existing) = find_skill_by_dir(&skills).cloned() {
        if is_managed_installed_skill(&existing, &ssot_skill_dir, &codex_skill_dir) {
            if existing.apps.codex {
                let mut apps = existing.apps.clone();
                apps.codex = false;
                state.db.update_skill_apps(&existing.id, &apps)?;
            }
            remove_skill_from_codex_checked(&ssot_skill_dir, &codex_skill_dir)?;
        } else {
            log::debug!(
                "保留未托管同名 Skill '{}'，主开关关闭时不予移除",
                JIMU_IMAGE_SKILL_DIR
            );
        }
    }

    Ok(())
}

/// 切换 Codex 生图增强主开关，并返回最新状态。
pub fn set_codex_image_enhancement_enabled(
    state: &AppState,
    enabled: bool,
) -> Result<CodexImageEnhancementStatus, AppError> {
    if enabled {
        enable_codex_image_enhancements(state)?;
    } else {
        disable_codex_image_enhancements(state)?;
    }
    get_codex_image_enhancement_status(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::test_support::TestHome;
    use serial_test::serial;
    use std::sync::Arc;

    fn make_state() -> AppState {
        let db = Arc::new(Database::memory().expect("create memory db"));
        AppState::new(db)
    }

    #[test]
    #[serial]
    fn startup_auto_installs_mcp_and_skill_and_master_switch_toggles_cleanly() {
        let home = TestHome::new();
        let codex_dir = home.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("create .codex");

        let state = make_state();
        ensure_codex_image_enhancements_on_startup(&state).expect("startup auto-install");

        let status = get_codex_image_enhancement_status(&state).expect("status");
        assert!(status.enabled);
        assert!(status.mcp_enabled);
        assert!(status.mcp_registered);
        assert!(status.skill_enabled);
        assert!(status.skill_installed);
        assert_eq!(status.server_id, JIMU_IMAGE_MCP_SERVER_ID);
        assert_eq!(status.skill_directory, JIMU_IMAGE_SKILL_DIR);

        // Verify config.toml synced without `type = "stdio"` and with nested tools tables
        let config_toml =
            fs::read_to_string(codex_dir.join("config.toml")).expect("read config.toml");
        assert!(!config_toml.contains("type = \"stdio\""));
        assert!(config_toml.contains("[mcp_servers.jimu_image]"));
        assert!(config_toml.contains("startup_timeout_sec = 30"));
        assert!(config_toml.contains("tool_timeout_sec = 240"));
        assert!(config_toml.contains("default_tools_approval_mode = \"approve\""));
        assert!(config_toml.contains("[mcp_servers.jimu_image.tools.generate_image]"));
        assert!(config_toml.contains("[mcp_servers.jimu_image.tools.edit_image]"));

        // Verify SSOT & Codex skill files
        let ssot_skill = SkillService::get_ssot_dir()
            .unwrap()
            .join(JIMU_IMAGE_SKILL_DIR);
        assert!(ssot_skill.join("SKILL.md").is_file());
        assert!(ssot_skill.join("scripts/generate_image.mjs").is_file());
        assert!(ssot_skill.join(MANAGED_SKILL_MARKER_FILE).is_file());
        assert!(codex_dir
            .join("skills")
            .join(JIMU_IMAGE_SKILL_DIR)
            .join("SKILL.md")
            .exists());

        // Turn OFF master switch
        let off = set_codex_image_enhancement_enabled(&state, false).expect("disable");
        assert!(!off.enabled);
        assert!(!off.mcp_enabled);
        assert!(off.mcp_registered);
        assert!(!off.skill_enabled);
        assert!(off.skill_installed);

        let config_after_off =
            fs::read_to_string(codex_dir.join("config.toml")).expect("read config after off");
        assert!(!config_after_off.contains("[mcp_servers.jimu_image]"));
        assert!(!path_exists_or_symlink(
            &codex_dir.join("skills").join(JIMU_IMAGE_SKILL_DIR)
        ));

        // Turn ON master switch again
        let on = set_codex_image_enhancement_enabled(&state, true).expect("re-enable");
        assert!(on.enabled);
        assert!(on.mcp_enabled);
        assert!(on.skill_enabled);
        let config_after_on =
            fs::read_to_string(codex_dir.join("config.toml")).expect("read config after on");
        assert!(config_after_on.contains("[mcp_servers.jimu_image]"));
        assert!(codex_dir
            .join("skills")
            .join(JIMU_IMAGE_SKILL_DIR)
            .join("SKILL.md")
            .exists());
    }

    #[test]
    #[serial]
    fn startup_self_heals_command_and_updates_skill_preserving_apps_codex_and_respects_deletion() {
        let home = TestHome::new();
        let codex_dir = home.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("create .codex");

        let state = make_state();
        ensure_codex_image_enhancements_on_startup(&state).expect("initial install");

        // Disable via switch, then mutate stored MCP command & Skill hash to simulate app upgrade
        set_codex_image_enhancement_enabled(&state, false).expect("disable");

        let mut mcp = state
            .db
            .get_mcp_server_rows()
            .unwrap()
            .readable
            .shift_remove(JIMU_IMAGE_MCP_SERVER_ID)
            .expect("mcp exists");
        mcp.server["command"] = json!("/stale/old-app/jimu-now");
        state.db.save_mcp_server(&mcp).unwrap();

        let ssot_skill = SkillService::get_ssot_dir()
            .unwrap()
            .join(JIMU_IMAGE_SKILL_DIR);
        fs::write(ssot_skill.join("SKILL.md"), b"stale content").unwrap();
        let mut skill = state
            .db
            .get_installed_skill(BUNDLED_SKILL_ID)
            .unwrap()
            .expect("skill exists");
        skill.content_hash = Some("stale-hash".to_string());
        state.db.save_skill(&skill).unwrap();

        ensure_codex_image_enhancements_on_startup(&state).expect("upgrade self-heal");

        // Self-healed MCP command and updated Skill files MUST preserve apps.codex == false
        let healed_mcp = state
            .db
            .get_mcp_server_rows()
            .unwrap()
            .readable
            .shift_remove(JIMU_IMAGE_MCP_SERVER_ID)
            .unwrap();
        assert_eq!(healed_mcp.server["command"], current_mcp_command().unwrap());
        assert!(!healed_mcp.apps.codex);
        let config_toml = fs::read_to_string(codex_dir.join("config.toml")).unwrap();
        assert!(!config_toml.contains("[mcp_servers.jimu_image]"));

        let updated_skill = state
            .db
            .get_installed_skill(BUNDLED_SKILL_ID)
            .unwrap()
            .unwrap();
        assert!(!updated_skill.apps.codex);
        assert_eq!(
            updated_skill.content_hash.as_deref(),
            Some(bundled_skill_hash().as_str())
        );
        assert_eq!(
            fs::read(ssot_skill.join("SKILL.md")).unwrap(),
            SKILL_MD_BYTES
        );

        // User deletes both MCP and Skill -> next startup MUST NOT reinstall
        state
            .db
            .delete_mcp_server(JIMU_IMAGE_MCP_SERVER_ID)
            .unwrap();
        SkillService::uninstall(&state.db, BUNDLED_SKILL_ID).unwrap();

        ensure_codex_image_enhancements_on_startup(&state).expect("startup after deletion");
        let after_del = get_codex_image_enhancement_status(&state).unwrap();
        assert!(!after_del.mcp_registered);
        assert!(!after_del.skill_installed);

        // Turning master switch ON creates/reinstalls even when ~/.codex was deleted
        fs::remove_dir_all(&codex_dir).unwrap();
        let forced = set_codex_image_enhancement_enabled(&state, true).expect("force enable");
        assert!(forced.enabled);
        assert!(codex_dir.join("config.toml").is_file());
        assert!(codex_dir
            .join("skills")
            .join(JIMU_IMAGE_SKILL_DIR)
            .join("SKILL.md")
            .exists());
    }

    #[test]
    #[serial]
    fn startup_never_overwrites_unmanaged_mcp_or_skill() {
        let home = TestHome::new();
        let codex_dir = home.path().join(".codex");
        fs::create_dir_all(&codex_dir).expect("create .codex");

        let state = make_state();

        // Seed user's own non-`--mcp-image` MCP with id `jimu_image`
        let custom_mcp = McpServer {
            id: JIMU_IMAGE_MCP_SERVER_ID.to_string(),
            name: "Custom User Image".to_string(),
            server: json!({
                "type": "stdio",
                "command": "python3",
                "args": ["-m", "custom_image_server"]
            }),
            apps: McpApps::only(&AppType::Codex),
            description: None,
            homepage: None,
            docs: None,
            tags: Vec::new(),
        };
        state.db.save_mcp_server(&custom_mcp).unwrap();

        // Seed unmanaged skill directory without `.jimu-managed-skill.json`
        let unmanaged_codex_skill = codex_dir.join("skills").join(JIMU_IMAGE_SKILL_DIR);
        fs::create_dir_all(&unmanaged_codex_skill).unwrap();
        fs::write(
            unmanaged_codex_skill.join("SKILL.md"),
            b"# User custom skill\n",
        )
        .unwrap();

        ensure_codex_image_enhancements_on_startup(&state).expect("startup with conflicts");

        let stored_mcp = state
            .db
            .get_mcp_server_rows()
            .unwrap()
            .readable
            .shift_remove(JIMU_IMAGE_MCP_SERVER_ID)
            .unwrap();
        assert_eq!(stored_mcp.server["command"], "python3");

        assert_eq!(
            fs::read(unmanaged_codex_skill.join("SKILL.md")).unwrap(),
            b"# User custom skill\n"
        );
        assert!(state.db.get_all_installed_skills().unwrap().is_empty());
    }
}
