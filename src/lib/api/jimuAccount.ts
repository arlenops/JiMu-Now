import { invoke } from "@tauri-apps/api/core";
import type { Provider } from "@/types";

export interface JimuUser {
  id: number;
  email: string;
  username?: string | null;
  balance: number;
  status?: string | null;
  role?: string | null;
}

export interface JimuGroup {
  id: number;
  name: string;
  description?: string | null;
  platform: string;
  rateMultiplier?: number | null;
  subscriptionType?: string | null;
}

export interface JimuApiKeySummary {
  id: number;
  name: string;
  keyMasked: string;
  status: string;
  groupId?: number | null;
  groupName?: string | null;
  platform?: string | null;
  rateMultiplier?: number | null;
  quota?: number | null;
  quotaUsed?: number | null;
}

export interface JimuAccountStatus {
  loggedIn: boolean;
  user?: JimuUser | null;
  keys: JimuApiKeySummary[];
  groups: JimuGroup[];
  selectedKeyId?: number | null;
  appliedKeyId?: number | null;
  appliedKeyMasked?: string | null;
}

export interface JimuLoginResult {
  requires2fa: boolean;
  tempToken?: string | null;
  userEmailMasked?: string | null;
  status?: JimuAccountStatus | null;
}

export const jimuAccountApi = {
  async getStatus(refresh = true): Promise<JimuAccountStatus> {
    return await invoke<JimuAccountStatus>("jimu_account_status", { refresh });
  },

  async login(email: string, password: string): Promise<JimuLoginResult> {
    return await invoke<JimuLoginResult>("jimu_account_login", {
      email,
      password,
    });
  },

  async login2fa(
    tempToken: string,
    totpCode: string,
  ): Promise<JimuAccountStatus> {
    return await invoke<JimuAccountStatus>("jimu_account_login_2fa", {
      tempToken,
      totpCode,
    });
  },

  async logout(): Promise<void> {
    return await invoke("jimu_account_logout");
  },

  async createKey(
    name?: string,
    groupId?: number,
  ): Promise<JimuApiKeySummary> {
    return await invoke<JimuApiKeySummary>("jimu_account_create_key", {
      name: name ?? null,
      groupId: groupId ?? null,
    });
  },

  async upsertProvider(keyId: number, model?: string): Promise<Provider> {
    return await invoke<Provider>("jimu_account_upsert_provider", {
      keyId,
      model: model ?? null,
    });
  },
};
