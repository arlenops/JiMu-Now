import { invoke } from "@tauri-apps/api/core";
import type { FetchedModel } from "./model-fetch";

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

export type CodexImageAuthSource = "follow_codex" | "jimu_key" | "custom";

export interface CodexImageMcpConfigView {
  authSource: CodexImageAuthSource;
  model: string;
  defaultModel: string;
  jimuKeyId?: number | null;
  jimuKeyName?: string | null;
  jimuGroupId?: number | null;
  jimuGroupName?: string | null;
  baseUrl?: string | null;
  apiKeyMasked?: string | null;
  hasApiKey: boolean;
  configPath: string;
}

export interface SaveCodexImageMcpConfigInput {
  authSource: CodexImageAuthSource;
  model?: string | null;
  jimuKeyId?: number | null;
  baseUrl?: string | null;
  apiKey?: string | null;
}

export interface FetchCodexImageModelsInput {
  authSource: CodexImageAuthSource;
  jimuKeyId?: number | null;
  baseUrl?: string | null;
  apiKey?: string | null;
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

  async getImageMcpConfig(): Promise<CodexImageMcpConfigView> {
    return await invoke<CodexImageMcpConfigView>(
      "get_codex_image_mcp_config",
    );
  },

  async saveImageMcpConfig(
    input: SaveCodexImageMcpConfigInput,
  ): Promise<CodexImageMcpConfigView> {
    return await invoke<CodexImageMcpConfigView>(
      "save_codex_image_mcp_config",
      { input },
    );
  },

  async fetchImageModels(
    input: FetchCodexImageModelsInput,
  ): Promise<FetchedModel[]> {
    return await invoke<FetchedModel[]>("fetch_codex_image_models", { input });
  },
};
