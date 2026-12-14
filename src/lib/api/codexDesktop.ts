import { invoke } from "@tauri-apps/api/core";

export interface CodexDesktopStatus {
  installed: boolean;
  running: boolean;
  appPath?: string | null;
  cdpPort?: number | null;
  chineseUiEnabled: boolean;
  chineseAppliedInSession: boolean;
  lastError?: string | null;
}

export interface CodexImageEnhancementStatus {
  enabled: boolean;
  mcpEnabled: boolean;
  mcpRegistered: boolean;
  skillEnabled: boolean;
  skillInstalled: boolean;
  serverId: string;
  skillDirectory: string;
}

export const codexDesktopApi = {
  async getStatus(): Promise<CodexDesktopStatus> {
    return await invoke<CodexDesktopStatus>("get_codex_desktop_status");
  },

  async launch(): Promise<CodexDesktopStatus> {
    return await invoke<CodexDesktopStatus>("launch_codex_desktop");
  },

  async restart(): Promise<CodexDesktopStatus> {
    return await invoke<CodexDesktopStatus>("restart_codex_desktop");
  },

  async stop(): Promise<CodexDesktopStatus> {
    return await invoke<CodexDesktopStatus>("stop_codex_desktop");
  },

  async setChineseUiEnabled(enabled: boolean): Promise<CodexDesktopStatus> {
    return await invoke<CodexDesktopStatus>("set_codex_chinese_ui_enabled", {
      enabled,
    });
  },

  async getImageEnhancementStatus(): Promise<CodexImageEnhancementStatus> {
    return await invoke<CodexImageEnhancementStatus>(
      "get_codex_image_enhancement_status",
    );
  },

  async setImageEnhancementEnabled(
    enabled: boolean,
  ): Promise<CodexImageEnhancementStatus> {
    return await invoke<CodexImageEnhancementStatus>(
      "set_codex_image_enhancement_enabled",
      { enabled },
    );
  },
};
