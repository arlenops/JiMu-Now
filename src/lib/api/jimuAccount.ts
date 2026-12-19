import { invoke } from "@tauri-apps/api/core";
import type { Provider } from "@/types";

export const JIMU_PRIMARY_CODEX_BASE_URL = "https://api.jimu88.com/v1";
export const JIMU_LARGE_TRAFFIC_CODEX_BASE_URL = "https://api2.jimu88.com/v1";

export function isAllowedJimuBaseUrl(rawUrl?: string | null): boolean {
  if (!rawUrl) return false;
  try {
    const parsed = new URL(rawUrl.trim());
    const host = parsed.hostname.toLowerCase();
    return (
      parsed.protocol === "https:" &&
      (host === "api.jimu88.com" || host === "api2.jimu88.com")
    );
  } catch {
    return false;
  }
}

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

export interface JimuPublicSettings {
  registrationEnabled: boolean;
  emailVerifyEnabled: boolean;
  registrationEmailSuffixWhitelist: string[];
  invitationCodeEnabled: boolean;
  promoCodeEnabled: boolean;
  requiresCaptcha: boolean;
}

export interface JimuSendVerifyCodeResult {
  message?: string | null;
  countdown: number;
}

export interface JimuRegisterParams {
  email: string;
  password: string;
  verifyCode?: string;
  invitationCode?: string;
  promoCode?: string;
}

export interface JimuPaymentMethod {
  type: string;
  displayName: string;
  available: boolean;
  feeRate: number;
  singleMin: number;
  singleMax: number;
  currency: string;
}

export interface JimuRechargeBonusTier {
  minAmount: number;
  bonusPercent: number;
}

export interface JimuPaymentCheckoutInfo {
  balanceDisabled: boolean;
  methods: JimuPaymentMethod[];
  globalMin: number;
  globalMax: number;
  balanceRechargeMultiplier: number;
  rechargeFeeRate: number;
  rechargeBonusMode: "bonus" | "discount" | string;
  rechargeBonusNotice: string;
  rechargeBonusTiers: JimuRechargeBonusTier[];
  alipayForceQrcode: boolean;
  helpText: string;
}

export interface JimuPaymentOrder {
  orderId: number;
  outTradeNo?: string | null;
  amount: number;
  payAmount?: number | null;
  currency: string;
  status: string;
  paymentType: string;
  paymentMode: string;
  qrCode?: string | null;
  payUrl?: string | null;
  expiresAt?: string | null;
  requiresHostedWeb: boolean;
}

export interface JimuPaymentOrderStatus {
  id: number;
  outTradeNo?: string | null;
  status: string;
  amount: number;
  payAmount?: number | null;
  bonusAmount?: number | null;
  currency: string;
  expiresAt?: string | null;
}

export const jimuAccountApi = {
  async getStatus(refresh = true): Promise<JimuAccountStatus> {
    return await invoke<JimuAccountStatus>("jimu_account_status", { refresh });
  },

  async getPublicSettings(): Promise<JimuPublicSettings> {
    return await invoke<JimuPublicSettings>("jimu_account_public_settings");
  },

  async sendVerifyCode(email: string): Promise<JimuSendVerifyCodeResult> {
    return await invoke<JimuSendVerifyCodeResult>(
      "jimu_account_send_verify_code",
      { email },
    );
  },

  async register(params: JimuRegisterParams): Promise<JimuAccountStatus> {
    return await invoke<JimuAccountStatus>("jimu_account_register", {
      email: params.email,
      password: params.password,
      verifyCode: params.verifyCode ?? null,
      invitationCode: params.invitationCode ?? null,
      promoCode: params.promoCode ?? null,
    });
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

  async upsertProvider(
    keyId: number,
    model?: string,
    baseUrl?: string,
  ): Promise<Provider> {
    return await invoke<Provider>("jimu_account_upsert_provider", {
      keyId,
      model: model ?? null,
      baseUrl: baseUrl ?? null,
    });
  },

  async getPaymentCheckoutInfo(): Promise<JimuPaymentCheckoutInfo> {
    return await invoke<JimuPaymentCheckoutInfo>(
      "jimu_account_payment_checkout_info",
    );
  },

  async createPaymentOrder(
    amount: number,
    paymentType: string,
  ): Promise<JimuPaymentOrder> {
    return await invoke<JimuPaymentOrder>("jimu_account_create_payment_order", {
      amount,
      paymentType,
    });
  },

  async getPaymentOrder(orderId: number): Promise<JimuPaymentOrderStatus> {
    return await invoke<JimuPaymentOrderStatus>(
      "jimu_account_get_payment_order",
      { orderId },
    );
  },

  async verifyPaymentOrder(
    outTradeNo: string,
  ): Promise<JimuPaymentOrderStatus> {
    return await invoke<JimuPaymentOrderStatus>(
      "jimu_account_verify_payment_order",
      { outTradeNo },
    );
  },

  async cancelPaymentOrder(orderId: number): Promise<void> {
    return await invoke("jimu_account_cancel_payment_order", { orderId });
  },
};
