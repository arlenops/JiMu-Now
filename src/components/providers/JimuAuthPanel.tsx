import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  AlertCircle,
  ExternalLink,
  Eye,
  EyeOff,
  Loader2,
  MailCheck,
  RotateCw,
} from "lucide-react";
import { toast } from "@/lib/toast";
import type { Provider } from "@/types";
import {
  jimuAccountApi,
  type JimuAccountStatus,
  type JimuPublicSettings,
} from "@/lib/api";
import { extractErrorMessage } from "@/utils/errorUtils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

const JIMU_SITE_URL = "https://api.jimu88.com";
const JIMU_REGISTER_URL = "https://api.jimu88.com/register";

type AuthMode = "login" | "register";

export function isEmailAllowedByWhitelist(
  email: string,
  whitelist: string[],
): boolean {
  const rules = whitelist
    .map((item) => item.trim().toLowerCase())
    .filter(Boolean);
  if (rules.length === 0) {
    return true;
  }

  const trimmed = email.trim().toLowerCase();
  const parts = trimmed.split("@");
  if (parts.length !== 2 || !parts[0] || !parts[1]) {
    return false;
  }
  const domain = parts[1];

  return rules.some((rule) => {
    if (rule.startsWith("*.")) {
      const suffix = rule.slice(2);
      return Boolean(
        suffix && (domain === suffix || domain.endsWith(`.${suffix}`)),
      );
    }
    const target = rule.startsWith("@") ? rule.slice(1) : rule;
    return Boolean(target && domain === target);
  });
}

function isValidEmailFormat(email: string): boolean {
  const trimmed = email.trim();
  const parts = trimmed.split("@");
  return parts.length === 2 && Boolean(parts[0]) && parts[1].includes(".");
}

function getEmailPlaceholder(whitelist: string[]): string {
  const first = whitelist[0]?.trim();
  if (!first) return "例如 name@qq.com";
  if (first.startsWith("*.")) {
    return `例如 name@mail.${first.slice(2)}`;
  }
  const suffix = first.startsWith("@") ? first : `@${first}`;
  return `例如 name${suffix}`;
}

export interface JimuAuthPanelProps {
  isJimuLoading: boolean;
  jimuStatusError: unknown;
  jimuProvider?: Provider;
  isJimuActive: boolean;
  onSwitch: (provider: Provider) => unknown;
  onOpenWebsite: (url: string) => void;
  onOpenModelsDialog: () => void;
  onAuthSuccess: (nextStatus?: JimuAccountStatus | null) => Promise<void>;
  /** 嵌入到紧凑新版设置卡内时收窄左右边距以对齐卡片边界 */
  embedded?: boolean;
}

export function JimuAuthPanel({
  isJimuLoading,
  jimuStatusError,
  jimuProvider,
  isJimuActive,
  onSwitch,
  onOpenWebsite,
  onOpenModelsDialog,
  onAuthSuccess,
  embedded = false,
}: JimuAuthPanelProps) {
  const padX = embedded ? "px-[18px]" : "px-6";
  const [authMode, setAuthMode] = useState<AuthMode>("login");

  // ── 登录状态 ──
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [requires2fa, setRequires2fa] = useState(false);
  const [tempToken, setTempToken] = useState("");
  const [userEmailMasked, setUserEmailMasked] = useState("");
  const [totpCode, setTotpCode] = useState("");
  const [isLoggingIn, setIsLoggingIn] = useState(false);

  // ── 注册状态 ──
  const [regEmail, setRegEmail] = useState("");
  const [verifyCode, setVerifyCode] = useState("");
  const [regPassword, setRegPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [showRegPassword, setShowRegPassword] = useState(false);
  const [showConfirmPassword, setShowConfirmPassword] = useState(false);
  const [invitationCode, setInvitationCode] = useState("");
  const [promoCode, setPromoCode] = useState("");
  const [countdown, setCountdown] = useState(0);
  const [isSendingCode, setIsSendingCode] = useState(false);
  const [isRegistering, setIsRegistering] = useState(false);

  const [authError, setAuthError] = useState<string | null>(null);

  const {
    data: publicSettings,
    isLoading: isLoadingSettings,
    isFetching: isFetchingSettings,
    error: publicSettingsError,
    refetch: refetchPublicSettings,
  } = useQuery<JimuPublicSettings>({
    queryKey: ["jimu-public-settings"],
    queryFn: () => jimuAccountApi.getPublicSettings(),
    enabled: authMode === "register",
    staleTime: 60_000,
    retry: 1,
  });

  useEffect(() => {
    if (countdown <= 0) return;
    const timer = window.setTimeout(() => {
      setCountdown((prev) => Math.max(0, prev - 1));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [countdown]);

  const switchMode = (nextMode: AuthMode) => {
    setAuthMode(nextMode);
    setAuthError(null);
    if (nextMode === "login") {
      setRequires2fa(false);
    }
  };

  const handleLoginSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setAuthError(null);
    setIsLoggingIn(true);
    try {
      if (requires2fa) {
        const nextStatus = await jimuAccountApi.login2fa(tempToken, totpCode);
        await onAuthSuccess(nextStatus);
        setPassword("");
        setTotpCode("");
        setRequires2fa(false);
        setTempToken("");
        toast.success("JiMu 账号登录成功，已拉取密钥", { closeButton: true });
      } else {
        const res = await jimuAccountApi.login(email, password);
        if (res.requires2fa && res.tempToken) {
          setRequires2fa(true);
          setTempToken(res.tempToken);
          setUserEmailMasked(res.userEmailMasked || email);
          return;
        }
        await onAuthSuccess(res.status ?? null);
        setPassword("");
        toast.success("JiMu 账号登录成功，已拉取密钥", { closeButton: true });
      }
    } catch (err) {
      setAuthError(extractErrorMessage(err) || "登录失败，请检查邮箱和密码");
    } finally {
      setIsLoggingIn(false);
    }
  };

  const whitelist = publicSettings?.registrationEmailSuffixWhitelist ?? [];

  const handleSendVerifyCode = async () => {
    setAuthError(null);
    const trimmed = regEmail.trim();
    if (!isValidEmailFormat(trimmed)) {
      setAuthError("请输入有效的邮箱地址后再发送验证码");
      return;
    }
    if (!isEmailAllowedByWhitelist(trimmed, whitelist)) {
      setAuthError(`仅支持使用 ${whitelist.join(" / ")} 邮箱注册`);
      return;
    }

    setIsSendingCode(true);
    try {
      const res = await jimuAccountApi.sendVerifyCode(trimmed);
      setCountdown(res.countdown > 0 ? res.countdown : 60);
      toast.success(res.message || "验证码已发送，请查收邮箱", {
        closeButton: true,
      });
    } catch (err) {
      setAuthError(extractErrorMessage(err) || "发送验证码失败，请稍后重试");
    } finally {
      setIsSendingCode(false);
    }
  };

  const handleRegisterSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setAuthError(null);

    const trimmedEmail = regEmail.trim();
    if (!isValidEmailFormat(trimmedEmail)) {
      setAuthError("请输入有效的邮箱地址");
      return;
    }
    if (!isEmailAllowedByWhitelist(trimmedEmail, whitelist)) {
      setAuthError(`仅支持使用 ${whitelist.join(" / ")} 邮箱注册`);
      return;
    }
    if (publicSettings?.emailVerifyEnabled && !verifyCode.trim()) {
      setAuthError("请输入邮箱验证码");
      return;
    }
    if (regPassword.length < 6) {
      setAuthError("密码长度至少需要 6 位");
      return;
    }
    if (regPassword !== confirmPassword) {
      setAuthError("两次输入的密码不一致");
      return;
    }
    if (publicSettings?.invitationCodeEnabled && !invitationCode.trim()) {
      setAuthError("请输入邀请码");
      return;
    }

    setIsRegistering(true);
    try {
      const nextStatus = await jimuAccountApi.register({
        email: trimmedEmail,
        password: regPassword,
        verifyCode: publicSettings?.emailVerifyEnabled
          ? verifyCode.trim()
          : undefined,
        invitationCode: publicSettings?.invitationCodeEnabled
          ? invitationCode.trim()
          : undefined,
        promoCode: publicSettings?.promoCodeEnabled
          ? promoCode.trim() || undefined
          : undefined,
      });
      await onAuthSuccess(nextStatus);
      setRegPassword("");
      setConfirmPassword("");
      setVerifyCode("");
      toast.success("注册成功，已自动登录 JiMu 账号", { closeButton: true });
    } catch (err) {
      setAuthError(extractErrorMessage(err) || "注册失败，请检查填写信息");
    } finally {
      setIsRegistering(false);
    }
  };

  const commonFooterLinks = (
    <>
      {jimuProvider && !isJimuActive && (
        <button
          type="button"
          onClick={() => void onSwitch(jimuProvider)}
          className="font-medium text-fg-1 underline-offset-2 hover:underline"
        >
          使用本地已有配置
        </button>
      )}
      {jimuProvider && (
        <button
          type="button"
          onClick={onOpenModelsDialog}
          className="hover:text-fg-1 hover:underline"
        >
          管理模型
        </button>
      )}
    </>
  );

  const renderModeBar = () => (
    <div
      className={cn(
        "flex flex-wrap items-center justify-between gap-2 border-t border-border/70 pt-4",
        padX,
      )}
    >
      <div
        role="tablist"
        aria-label="JiMu 账号操作模式"
        className="inline-flex rounded-[10px] bg-subtle p-1"
      >
        <button
          type="button"
          role="tab"
          aria-selected={authMode === "login"}
          onClick={() => switchMode("login")}
          className={cn(
            "rounded-[8px] px-3 py-1 text-[12.5px] font-medium transition-colors",
            authMode === "login"
              ? "bg-surface text-fg-1 shadow-sm"
              : "text-fg-2 hover:text-fg-1",
          )}
        >
          账号登录
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={authMode === "register"}
          onClick={() => switchMode("register")}
          className={cn(
            "rounded-[8px] px-3 py-1 text-[12.5px] font-medium transition-colors",
            authMode === "register"
              ? "bg-surface text-fg-1 shadow-sm"
              : "text-fg-2 hover:text-fg-1",
          )}
        >
          注册新账号
        </button>
      </div>
      <span className="text-[12px] text-fg-3">
        {authMode === "login"
          ? "登录后自动拉取并管理 JiMu API 密钥"
          : "注册后将自动登录并可立即创建 Codex 密钥"}
      </span>
    </div>
  );

  if (authMode === "login") {
    return (
      <div>
        {renderModeBar()}
        <form onSubmit={(e) => void handleLoginSubmit(e)}>
          <div className={cn("space-y-4 pb-5 pt-4", padX)}>
            {!requires2fa ? (
              <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                <div className="space-y-1.5">
                  <Label htmlFor="jimu-login-email" className="text-[12px]">
                    JiMu 账号邮箱
                  </Label>
                  <Input
                    id="jimu-login-email"
                    type="email"
                    placeholder="例如 name@qq.com"
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    disabled={isLoggingIn}
                    className="h-10 rounded-[10px]"
                    required
                  />
                </div>
                <div className="space-y-1.5">
                  <Label htmlFor="jimu-login-password" className="text-[12px]">
                    登录密码
                  </Label>
                  <div className="relative">
                    <Input
                      id="jimu-login-password"
                      type={showPassword ? "text" : "password"}
                      placeholder="输入 JiMu-API 账号密码"
                      className="h-10 rounded-[10px] pe-9"
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                      disabled={isLoggingIn}
                      required
                    />
                    <button
                      type="button"
                      onClick={() => setShowPassword((prev) => !prev)}
                      className="absolute right-2.5 top-1/2 -translate-y-1/2 text-fg-3 hover:text-fg-1"
                      aria-label={showPassword ? "隐藏密码" : "显示密码"}
                    >
                      {showPassword ? (
                        <EyeOff className="h-4 w-4" />
                      ) : (
                        <Eye className="h-4 w-4" />
                      )}
                    </button>
                  </div>
                </div>
              </div>
            ) : (
              <div className="space-y-2.5">
                <p className="m-0 text-[13px] text-fg-2">
                  账号{" "}
                  <span className="font-medium text-fg-1">
                    {userEmailMasked}
                  </span>{" "}
                  开启了两步验证，请输入动态验证码：
                </p>
                <div className="flex flex-wrap items-center gap-3">
                  <Input
                    type="text"
                    inputMode="numeric"
                    placeholder="6 位两步验证码"
                    value={totpCode}
                    onChange={(e) => setTotpCode(e.target.value)}
                    disabled={isLoggingIn}
                    className="h-10 max-w-xs rounded-[10px] font-mono"
                    required
                  />
                  <button
                    type="button"
                    onClick={() => {
                      setRequires2fa(false);
                      setTotpCode("");
                      setAuthError(null);
                    }}
                    className="text-[13px] text-fg-2 underline-offset-2 hover:text-fg-1 hover:underline"
                  >
                    返回重新输入账号密码
                  </button>
                </div>
              </div>
            )}

            {(authError || Boolean(jimuStatusError)) && (
              <p className="m-0 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
                {authError ||
                  extractErrorMessage(jimuStatusError) ||
                  "读取登录状态失败"}
              </p>
            )}
          </div>

          <div
            className={cn(
              "flex flex-wrap items-center justify-between gap-3 border-t border-border/70 bg-muted/45 py-3.5",
              padX,
            )}
          >
            <div className="flex flex-wrap items-center gap-4 text-[13px] text-fg-2">
              <button
                type="button"
                onClick={() => switchMode("register")}
                className="font-medium text-fg-1 hover:underline"
              >
                没有账号？立即注册
              </button>
              <button
                type="button"
                onClick={() => onOpenWebsite(JIMU_SITE_URL)}
                className="hover:text-fg-1 hover:underline"
              >
                注册 / 充值
              </button>
              {commonFooterLinks}
            </div>

            <Button
              type="submit"
              size="sm"
              disabled={isLoggingIn || isJimuLoading}
              className="h-9 gap-1.5 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
            >
              {isLoggingIn ? (
                <>
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  正在登录并拉取密钥...
                </>
              ) : requires2fa ? (
                "验证并登录"
              ) : (
                "登录 JiMu 账号并自动拉取密钥"
              )}
            </Button>
          </div>
        </form>
      </div>
    );
  }

  return (
    <div>
      {renderModeBar()}

      {isLoadingSettings ? (
        <div
          className={cn("flex items-center gap-2 py-6 text-[13px] text-fg-2", padX)}
        >
          <Loader2 className="h-4 w-4 animate-spin" />
          正在读取站点注册规则...
        </div>
      ) : publicSettingsError && !publicSettings ? (
        <div className={cn("space-y-3 py-5", padX)}>
          <p className="m-0 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
            {extractErrorMessage(publicSettingsError) || "读取站点注册规则失败"}
          </p>
          <div className="flex flex-wrap items-center gap-2.5">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={isFetchingSettings}
              onClick={() => void refetchPublicSettings()}
              className="h-9 gap-1.5 rounded-[10px]"
            >
              <RotateCw
                className={cn(
                  "h-3.5 w-3.5",
                  isFetchingSettings && "animate-spin",
                )}
              />
              重新获取规则
            </Button>
            <Button
              type="button"
              size="sm"
              onClick={() => onOpenWebsite(JIMU_REGISTER_URL)}
              className="h-9 gap-1.5 rounded-[10px] bg-inverse text-inverse-fg hover:bg-inverse-hover"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              前往官网注册
            </Button>
          </div>
        </div>
      ) : publicSettings && !publicSettings.registrationEnabled ? (
        <div className={cn("space-y-3 py-5", padX)}>
          <div className="flex items-center gap-2.5 rounded-[12px] border border-border bg-subtle p-3.5 text-[13px] text-fg-2">
            <AlertCircle className="h-4 w-4 shrink-0 text-fg-2" />
            <span>当前站点暂未开放新账号注册，请使用已有账号登录或联系管理员。</span>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => switchMode("login")}
            className="h-9 rounded-[10px]"
          >
            返回登录
          </Button>
        </div>
      ) : publicSettings?.requiresCaptcha ? (
        <div className={cn("space-y-3 py-5", padX)}>
          <div className="flex items-start gap-2.5 rounded-[12px] border border-amber-200 bg-amber-50 p-3.5 text-[13px] text-amber-900 dark:border-amber-800 dark:bg-amber-950 dark:text-amber-100">
            <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
            <span>
              当前站点已开启人机校验，请在浏览器中完成注册后返回此处直接登录。
            </span>
          </div>
          <div className="flex flex-wrap items-center gap-2.5">
            <Button
              type="button"
              size="sm"
              onClick={() => onOpenWebsite(JIMU_REGISTER_URL)}
              className="h-9 gap-1.5 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              前往官网注册
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => switchMode("login")}
              className="h-9 rounded-[10px]"
            >
              返回登录
            </Button>
          </div>
        </div>
      ) : (
        <form noValidate onSubmit={(e) => void handleRegisterSubmit(e)}>
          <div className={cn("space-y-4 pb-5 pt-4", padX)}>
            <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <Label htmlFor="jimu-register-email" className="text-[12px]">
                    注册邮箱
                  </Label>
                  {whitelist.length > 0 && (
                    <span className="text-[11px] text-fg-3">
                      仅支持 {whitelist.join(" / ")}
                    </span>
                  )}
                </div>
                <Input
                  id="jimu-register-email"
                  type="email"
                  placeholder={getEmailPlaceholder(whitelist)}
                  value={regEmail}
                  onChange={(e) => setRegEmail(e.target.value)}
                  disabled={isRegistering}
                  className="h-10 rounded-[10px]"
                  required
                />
              </div>

              {publicSettings?.emailVerifyEnabled && (
                <div className="space-y-1.5">
                  <Label
                    htmlFor="jimu-register-verify-code"
                    className="text-[12px]"
                  >
                    邮箱验证码
                  </Label>
                  <div className="flex items-center gap-2">
                    <Input
                      id="jimu-register-verify-code"
                      type="text"
                      inputMode="numeric"
                      placeholder="输入邮箱验证码"
                      value={verifyCode}
                      onChange={(e) => setVerifyCode(e.target.value)}
                      disabled={isRegistering}
                      className="h-10 flex-1 rounded-[10px] font-mono"
                      required
                    />
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={isSendingCode || countdown > 0 || isRegistering}
                      onClick={() => void handleSendVerifyCode()}
                      className="h-10 shrink-0 gap-1.5 rounded-[10px] px-3 text-[12.5px] font-medium"
                    >
                      {isSendingCode ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <MailCheck className="h-3.5 w-3.5" />
                      )}
                      {countdown > 0 ? `${countdown}s 后重发` : "发送验证码"}
                    </Button>
                  </div>
                </div>
              )}

              <div className="space-y-1.5">
                <Label
                  htmlFor="jimu-register-password"
                  className="text-[12px]"
                >
                  设置密码
                </Label>
                <div className="relative">
                  <Input
                    id="jimu-register-password"
                    type={showRegPassword ? "text" : "password"}
                    placeholder="至少 6 位密码"
                    value={regPassword}
                    onChange={(e) => setRegPassword(e.target.value)}
                    disabled={isRegistering}
                    className="h-10 rounded-[10px] pe-9"
                    required
                  />
                  <button
                    type="button"
                    onClick={() => setShowRegPassword((prev) => !prev)}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 text-fg-3 hover:text-fg-1"
                    aria-label={showRegPassword ? "隐藏密码" : "显示密码"}
                  >
                    {showRegPassword ? (
                      <EyeOff className="h-4 w-4" />
                    ) : (
                      <Eye className="h-4 w-4" />
                    )}
                  </button>
                </div>
              </div>

              <div className="space-y-1.5">
                <Label
                  htmlFor="jimu-register-confirm-password"
                  className="text-[12px]"
                >
                  确认密码
                </Label>
                <div className="relative">
                  <Input
                    id="jimu-register-confirm-password"
                    type={showConfirmPassword ? "text" : "password"}
                    placeholder="再次输入密码"
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    disabled={isRegistering}
                    className="h-10 rounded-[10px] pe-9"
                    required
                  />
                  <button
                    type="button"
                    onClick={() => setShowConfirmPassword((prev) => !prev)}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 text-fg-3 hover:text-fg-1"
                    aria-label={
                      showConfirmPassword ? "隐藏确认密码" : "显示确认密码"
                    }
                  >
                    {showConfirmPassword ? (
                      <EyeOff className="h-4 w-4" />
                    ) : (
                      <Eye className="h-4 w-4" />
                    )}
                  </button>
                </div>
              </div>

              {publicSettings?.invitationCodeEnabled && (
                <div className="space-y-1.5">
                  <Label
                    htmlFor="jimu-register-invitation-code"
                    className="text-[12px]"
                  >
                    邀请码
                  </Label>
                  <Input
                    id="jimu-register-invitation-code"
                    type="text"
                    placeholder="请输入邀请码"
                    value={invitationCode}
                    onChange={(e) => setInvitationCode(e.target.value)}
                    disabled={isRegistering}
                    className="h-10 rounded-[10px]"
                    required
                  />
                </div>
              )}

              {publicSettings?.promoCodeEnabled && (
                <div className="space-y-1.5">
                  <Label
                    htmlFor="jimu-register-promo-code"
                    className="text-[12px]"
                  >
                    优惠码（选填）
                  </Label>
                  <Input
                    id="jimu-register-promo-code"
                    type="text"
                    placeholder="如有优惠码可填写"
                    value={promoCode}
                    onChange={(e) => setPromoCode(e.target.value)}
                    disabled={isRegistering}
                    className="h-10 rounded-[10px]"
                  />
                </div>
              )}
            </div>

            {authError && (
              <p className="m-0 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
                {authError}
              </p>
            )}
          </div>

          <div
            className={cn(
              "flex flex-wrap items-center justify-between gap-3 border-t border-border/70 bg-muted/45 py-3.5",
              padX,
            )}
          >
            <div className="flex flex-wrap items-center gap-4 text-[13px] text-fg-2">
              <button
                type="button"
                onClick={() => switchMode("login")}
                className="font-medium text-fg-1 hover:underline"
              >
                已有账号？返回登录
              </button>
              <button
                type="button"
                onClick={() => onOpenWebsite(JIMU_REGISTER_URL)}
                className="hover:text-fg-1 hover:underline"
              >
                官网注册
              </button>
              {commonFooterLinks}
            </div>

            <Button
              type="submit"
              size="sm"
              disabled={isRegistering}
              className="h-9 gap-1.5 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
            >
              {isRegistering ? (
                <>
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  正在注册并登录...
                </>
              ) : (
                "注册并自动登录"
              )}
            </Button>
          </div>
        </form>
      )}
    </div>
  );
}
